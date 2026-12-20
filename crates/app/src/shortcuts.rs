use crate::config::Shortcuts;
use anyhow::{Result, bail, ensure};
use std::collections::HashMap;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        randr::{ConnectionExt as _, NotifyMask},
        xproto::{ConnectionExt as _, GrabMode, ModMask},
    },
    rust_connection::RustConnection,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Capture,
    Region,
    Quick,
    ScreenChanged,
}

#[derive(Clone, Debug)]
pub struct Binding {
    pub mask: u16,
    pub key: u8,
    pub action: Action,
}

pub fn parse(settings: &Shortcuts) -> Result<Vec<Binding>> {
    let mut bindings = Vec::<Binding>::new();
    for (shortcut, action) in [
        (&settings.capture, Action::Capture),
        (&settings.region, Action::Region),
        (&settings.quick_copy, Action::Quick),
    ] {
        if shortcut.is_empty() {
            continue;
        }
        let mut parts = shortcut.split('+');
        let key = parts.next_back().unwrap_or_default();
        ensure!(
            key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric(),
            "Tecla no válida: {shortcut}"
        );
        let key = key.as_bytes()[0].to_ascii_lowercase();
        let mut mask = 0_u16;
        for part in parts {
            mask |= u16::from(match part.to_ascii_lowercase().as_str() {
                "super" => ModMask::M4,
                "alt" => ModMask::M1,
                "ctrl" => ModMask::CONTROL,
                "shift" => ModMask::SHIFT,
                _ => bail!("Modificador no válido: {part}"),
            });
        }
        ensure!(
            mask > 1,
            "El atajo debe incluir Ctrl, Alt o Super: {shortcut}"
        );
        ensure!(
            !bindings.iter().any(|b| b.key == key && b.mask == mask),
            "Atajo duplicado: {shortcut}"
        );
        bindings.push(Binding { key, mask, action });
    }
    Ok(bindings)
}

type Keys = HashMap<(u8, u16), Action>;

fn register(conn: &RustConnection, root: u32, bindings: &[Binding]) -> Result<Keys> {
    let setup = conn.setup();
    let mapping = conn
        .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)?
        .reply()?;
    let code = |symbol: u32| {
        mapping
            .keysyms
            .chunks(mapping.keysyms_per_keycode.max(1) as usize)
            .position(|syms| syms.first() == Some(&symbol))
            .map(|offset| setup.min_keycode + offset as u8)
    };
    let modifiers = conn.get_modifier_mapping()?.reply()?;
    let num = code(0xff7f)
        .and_then(|key| {
            modifiers
                .keycodes
                .chunks(modifiers.keycodes_per_modifier().max(1) as usize)
                .position(|row| row.contains(&key))
        })
        .map_or(0, |i| 1u16 << i);
    let lock = u16::from(ModMask::LOCK);
    let mut keys = Keys::new();
    for binding in bindings {
        let Some(key) = code(binding.key.into()) else {
            tracing::warn!(?binding, "Tecla no disponible");
            continue;
        };
        for extra in [0, lock, num, num | lock] {
            let mask = binding.mask | extra;
            if keys.contains_key(&(key, mask)) {
                continue;
            }
            match conn
                .grab_key(
                    false,
                    root,
                    mask.into(),
                    key,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )?
                .check()
            {
                Ok(()) => {
                    keys.insert((key, mask), binding.action);
                }
                Err(e) => tracing::warn!(?binding,%e,"Conflicto de atajo X11"),
            }
        }
    }
    Ok(keys)
}

pub fn listen(bindings: Vec<Binding>, tx: async_channel::Sender<Action>) -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let mut keys = register(&conn, root, &bindings)?;
    if let Ok(cookie) = conn.randr_select_input(
        root,
        NotifyMask::SCREEN_CHANGE | NotifyMask::OUTPUT_CHANGE | NotifyMask::CRTC_CHANGE,
    ) {
        let _ = cookie.check();
    }
    // La conexión solo recibe los atajos registrados y eventos de configuración.
    loop {
        let action = match conn.wait_for_event()? {
            Event::MappingNotify(_) => {
                for (code, mask) in keys.keys() {
                    conn.ungrab_key(*code, root, (*mask).into())?.check()?;
                }
                keys = register(&conn, root, &bindings)?;
                continue;
            }
            Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => {
                Some(Action::ScreenChanged)
            }
            Event::KeyPress(e) => keys.get(&(e.detail, u16::from(e.state) & 0xff)).copied(),
            _ => None,
        };
        if let Some(action) = action
            && tx.send_blocking(action).is_err()
        {
            return Ok(());
        }
    }
}

#[test]
fn reject_conflicts() {
    let mut keys = Shortcuts {
        capture: "Shift+super+r".into(),
        ..Default::default()
    };
    assert!(parse(&keys).is_err());
    keys.capture = "t".into();
    assert!(parse(&keys).is_err());
}
