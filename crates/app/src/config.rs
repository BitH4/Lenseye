use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf};
use textlens_capture::Target;
use textlens_core::CopyFormat;
use textlens_ocr::Profile;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub general: General,
    pub capture: Capture,
    pub ocr: Ocr,
    pub selection: Selection,
    pub appearance: Appearance,
    pub shortcuts: Shortcuts,
    pub keys: Keys,
    pub logging: Logging,
}

macro_rules! settings {
    ($name:ident { $($key:ident:$ty:ty = $value:expr),+ $(,)? }) => {
        #[derive(Debug,Clone,Serialize,Deserialize)]
        #[serde(default,deny_unknown_fields)]
        pub struct $name { $(pub $key:$ty),+ }
        impl Default for $name {
            fn default() -> Self { Self { $($key:$value),+ } }
        }
    };
}

settings!(General {
    resident: bool = false,
    close_after_copy: bool = true,
    strict_privacy: bool = true,
    language: String = "es".into()
});
settings!(Capture {
    backend: String = "auto".into(),
    monitor: String = "cursor".into(),
    prefer_shared_memory: bool = false
});
settings!(Ocr {
    engine: String = "tesseract".into(),
    languages: Vec<String> = default_models(),
    profile: Profile = Profile::Balanced,
    preprocessing: textlens_ocr::Preprocessing = textlens_ocr::Preprocessing::Auto
});
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    pub mode: String,
    pub copy_format: CopyFormat,
    // Acepta configuraciones antiguas sin volver a activar el resaltado al pasar.
    #[serde(rename = "hover_highlight", skip_serializing)]
    _legacy_hover: Option<bool>,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            mode: "text".into(),
            copy_format: CopyFormat::Smart,
            _legacy_hover: None,
        }
    }
}
settings!(Appearance {
    selection_color: String = "#78ed9c".into(),
    selection_opacity: f64 = 0.35,
    background_color: String = "#1e1e2e".into()
});
settings!(Shortcuts {
    capture: String = "Super+Shift+T".into(),
    region: String = "Super+Shift+R".into(),
    quick_copy: String = "Super+Shift+C".into()
});
settings!(Logging {
    level: String = "warn".into()
});
settings!(Keys {
    copy: String = "Ctrl+C".into(),
    copy_raw: String = "Ctrl+Shift+C".into(),
    select_all: String = "Ctrl+A".into(),
    search: String = "Ctrl+F".into(),
    edit: String = "Ctrl+E".into(),
    refine: String = "R".into(),
    barcode: String = "Q".into(),
    help: String = "F1".into(),
    accept: String = "Return".into(),
    cancel: String = "Escape".into()
});

fn default_models() -> Vec<String> {
    let installed = textlens_ocr::languages();
    let mut names: Vec<String> = ["spa", "eng"]
        .into_iter()
        .filter(|s| installed.iter().any(|l| l == s))
        .map(String::from)
        .collect();
    if names.is_empty() {
        names.push(installed.into_iter().next().unwrap_or_else(|| "eng".into()));
    }
    names
}

pub fn path() -> Result<PathBuf> {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
        .context("Falta HOME o XDG_CONFIG_HOME")?;
    Ok(dir.join("textlens/config.toml"))
}

impl Config {
    pub fn init() -> Result<()> {
        let path = path()?;
        fs::create_dir_all(path.parent().context("Ruta de configuración no válida")?)?;
        let mut file = fs::File::create_new(&path).with_context(|| {
            format!(
                "No se puede crear {} sin sobrescribir archivos",
                path.display()
            )
        })?;
        file.write_all(toml::to_string_pretty(&Self::default())?.as_bytes())?;
        Ok(())
    }

    pub fn load() -> Result<Self> {
        let path = path()?;
        let config: Self = match fs::read_to_string(&path) {
            Ok(data) => toml::from_str(&data)
                .with_context(|| format!("Configuración inválida: {}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.capture.backend.as_str(), "auto" | "x11" | "wayland"),
            "Backend no válido"
        );
        ensure!(
            self.general.language == "es",
            "Idioma de interfaz disponible: es"
        );
        ensure!(
            self.ocr.engine == "tesseract",
            "El motor disponible es tesseract"
        );
        ensure!(
            !self.ocr.languages.is_empty()
                && self
                    .ocr
                    .languages
                    .iter()
                    .all(|l| !l.is_empty()
                        && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
            "Idiomas OCR no válidos"
        );
        ensure!(
            self.selection.mode == "text" || self.selection.mode == "rectangle",
            "Modo de selección no válido"
        );
        ensure!(
            (0.0..=1.).contains(&self.appearance.selection_opacity),
            "Opacidad fuera de rango"
        );
        for color in [
            &self.appearance.selection_color,
            &self.appearance.background_color,
        ] {
            ensure!(
                color.len() == 7
                    && color.starts_with('#')
                    && color[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                "Usa colores #RRGGBB"
            );
        }
        self.logging
            .level
            .parse::<tracing::Level>()
            .context("Nivel de registro no válido")?;
        self.target()?;
        crate::shortcuts::parse(&self.shortcuts)?;
        crate::shortcuts::local(&self.keys)?;
        Ok(())
    }

    pub fn target(&self) -> Result<Target> {
        Ok(match self.capture.monitor.as_str() {
            "cursor" => Target::Cursor,
            "desktop" => Target::Desktop,
            s => Target::Monitor(
                s.parse()
                    .context("Monitor no válido: usa cursor, desktop o un índice")?,
            ),
        })
    }

    pub fn wayland(&self) -> Result<bool> {
        let wl = std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland");
        if wl && self.capture.backend == "x11" {
            bail!("XWayland no permite capturar todo el escritorio. Usa el portal Wayland")
        }
        Ok(wl || self.capture.backend == "wayland")
    }
}

#[test]
fn validate_config() {
    let settings = Config::default();
    let encoded = toml::to_string(&settings).unwrap();
    toml::from_str::<Config>(&encoded)
        .unwrap()
        .validate()
        .unwrap();
    assert!(toml::from_str::<Config>("[general]\nstrict_privcy=false").is_err());
    let old = toml::from_str::<Config>("[selection]\nhover_highlight=true").unwrap();
    assert!(!toml::to_string(&old).unwrap().contains("hover_highlight"));
    assert!(
        toml::from_str::<Config>("[appearance]\nselection_opacity=1.5")
            .unwrap()
            .validate()
            .is_err()
    );
}
