use crate::config::Shortcuts;
use anyhow::{Result, bail, ensure};
use gtk::gdk::{Key, ModifierType as Mods};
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
            key != b'c' || mask != u16::from(ModMask::CONTROL),
            "Ctrl+C está reservado para la copia local"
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

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Local {
    Copy,
    Raw,
    All,
    Search,
    Edit,
    Refine,
    Barcode,
    Help,
    Accept,
    Cancel,
}

pub type LocalKeys = HashMap<(Key, Mods), Local>;
pub const MODS: Mods = Mods::CONTROL_MASK
    .union(Mods::SHIFT_MASK)
    .union(Mods::ALT_MASK)
    .union(Mods::SUPER_MASK);

pub fn local(keys: &crate::config::Keys) -> Result<LocalKeys> {
    let mut result = LocalKeys::new();
    for (binding, action) in [
        (&keys.copy, Local::Copy),
        (&keys.copy_raw, Local::Raw),
        (&keys.select_all, Local::All),
        (&keys.search, Local::Search),
        (&keys.edit, Local::Edit),
        (&keys.refine, Local::Refine),
        (&keys.barcode, Local::Barcode),
        (&keys.help, Local::Help),
        (&keys.accept, Local::Accept),
        (&keys.cancel, Local::Cancel),
    ] {
        let mut parts = binding.split('+');
        let key = Key::from_name(parts.next_back().unwrap_or_default())
            .ok_or_else(|| anyhow::anyhow!("Tecla no válida: {binding}"))?;
        let mut mods = Mods::empty();
        for part in parts {
            mods |= match part.to_ascii_lowercase().as_str() {
                "ctrl" => Mods::CONTROL_MASK,
                "shift" => Mods::SHIFT_MASK,
                "alt" => Mods::ALT_MASK,
                "super" => Mods::SUPER_MASK,
                _ => bail!("Modificador no válido: {part}"),
            };
        }
        ensure!(
            result.insert((key.to_lower(), mods), action).is_none(),
            "Atajo de sesión duplicado: {binding}"
        );
    }
    Ok(result)
}

#[test]
fn remap_copy() {
    let mut keys = crate::config::Keys {
        copy: "Alt+F4".into(),
        ..Default::default()
    };
    assert_eq!(
        local(&keys).unwrap()[&(Key::F4, Mods::ALT_MASK)],
        Local::Copy
    );
    keys.copy = "Ctrl+e".into();
    assert!(local(&keys).is_err());
}

fn trigger(binding: &Binding) -> String {
    let mut trigger = String::new();
    for (mask, name) in [
        (ModMask::M4, "LOGO+"),
        (ModMask::CONTROL, "CTRL+"),
        (ModMask::M1, "ALT+"),
        (ModMask::SHIFT, "SHIFT+"),
    ] {
        if binding.mask & u16::from(mask) != 0 {
            trigger.push_str(name)
        }
    }
    trigger.push(binding.key as char);
    trigger
}

pub async fn portal(bindings: Vec<Binding>, tx: async_channel::Sender<Action>) -> Result<()> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_lite::StreamExt;
    if bindings.is_empty() {
        return Ok(());
    }
    let proxy = GlobalShortcuts::new().await?;
    let session = proxy.create_session(Default::default()).await?;
    let handle = serde_json::to_value(&session)?;
    let mut events = proxy.receive_activated().await?;
    let mut requested = Vec::new();
    for binding in &bindings {
        let (id, label) = match binding.action {
            Action::Capture => ("capture", "Capturar pantalla"),
            Action::Region => ("region", "Seleccionar región"),
            Action::Quick => ("quick", "Copia rápida"),
            Action::ScreenChanged => continue,
        };
        requested.push(NewShortcut::new(id, label).preferred_trigger(trigger(binding).as_str()));
    }
    proxy
        .bind_shortcuts(&session, &requested, None, Default::default())
        .await?
        .response()?;
    while let Some(event) = events.next().await {
        // El portal multiplexa las señales de todas las sesiones del proceso.
        if handle.as_str() != Some(event.session_handle().as_str()) {
            continue;
        }
        let action = match event.shortcut_id() {
            "capture" => Action::Capture,
            "region" => Action::Region,
            "quick" => Action::Quick,
            _ => continue,
        };
        if tx.send(action).await.is_err() {
            break;
        }
    }
    session.close().await?;
    Ok(())
}

#[test]
fn portal_accelerator() {
    let bindings = parse(&Shortcuts::default()).unwrap();
    assert_eq!(trigger(&bindings[0]), "LOGO+SHIFT+t");
}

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
    keys.capture = "CTRL+C".into();
    assert!(parse(&keys).is_err());
}
