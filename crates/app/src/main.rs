mod config;
mod diagnostics;
mod overlay;
mod runtime;
mod shortcuts;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, Subcommand};
use config::Config;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use textlens_capture::{Frame, x11::Screen};
use textlens_core::CopyFormat;
use textlens_ocr::Profile;

#[derive(Parser)]
#[command(
    version,
    about = "Selecciona y copia texto de la pantalla con OCR local"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Comprueba el entorno sin capturar la pantalla
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Mide el OCR en una imagen sintética de 1920×1080
    Benchmark {
        /// Incluye una captura real del monitor, solo en memoria
        #[arg(long)]
        capture: bool,
    },
    /// Mantiene el motor preparado y registra los atajos globales
    Daemon,
    /// Consulta el estado de la instancia
    Status,
    /// Cierra la instancia y libera sus atajos
    Stop,
    /// Congela el escritorio para seleccionar texto
    Capture(Options),
    /// Reconoce una imagen local
    Open {
        image: PathBuf,
        #[command(flatten)]
        options: Options,
    },
    /// Consulta o crea la configuración XDG
    Config {
        #[arg(long)]
        init: bool,
    },
    /// Genera autocompletado para la shell
    Completions { shell: clap_complete::Shell },
}

#[derive(clap::Args, Default)]
struct Options {
    /// Selecciona una región antes de reconocer
    #[arg(long, conflicts_with = "quick")]
    region: bool,
    /// Copia la región y cierra la ventana
    #[arg(long)]
    quick: bool,
    #[arg(long)]
    monitor: Option<usize>,
    #[arg(long,value_parser=parse_profile,value_name="fast|balanced|accurate|code")]
    profile: Option<Profile>,
    #[arg(long, value_delimiter = '+', value_name = "spa+eng")]
    language: Vec<String>,
}

fn parse_profile(value: &str) -> Result<Profile, String> {
    serde_json::from_value(value.into()).map_err(|_| "Perfil no válido".into())
}

#[derive(Clone, Serialize, Deserialize)]
struct Request {
    config: Config,
    image: Option<PathBuf>,
    region: bool,
    quick: bool,
}

impl Request {
    fn frame(&self) -> Result<Frame> {
        if let Some(path) = &self.image {
            let mut reader = image::ImageReader::open(path)
                .context("No se pudo abrir la imagen")?
                .with_guessed_format()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(16384);
            limits.max_image_height = Some(16384);
            limits.max_alloc = Some(256 * 1024 * 1024);
            reader.limits(limits);
            let image = reader
                .decode()
                .context("Imagen dañada o formato no admitido")?;
            if image.width() as u64 * image.height() as u64 > 64_000_000 {
                bail!("Imagen demasiado grande")
            }
            return Ok(Frame {
                pixels: image.into_rgb8(),
                monitor: None,
            });
        }
        if self.config.wayland()? {
            return Ok(textlens_capture::wayland::capture()?);
        }
        Ok(Screen::connect()?.capture(
            self.config.target()?,
            self.config.capture.prefer_shared_memory,
        )?)
    }
}

fn main() -> Result<()> {
    let command = Cli::parse()
        .command
        .unwrap_or_else(|| Command::Capture(Options::default()));
    let daemon = matches!(command, Command::Daemon);
    let (options, image) = match command {
        Command::Doctor { json } => return diagnostics::doctor(json),
        Command::Benchmark { capture } => return diagnostics::benchmark(capture),
        Command::Status => return runtime::run("status"),
        Command::Stop => return runtime::run("stop"),
        Command::Daemon => (Options::default(), None),
        Command::Config { init } => {
            if init {
                Config::init()?;
            }
            println!(
                "{}\n{}",
                config::path()?.display(),
                toml::to_string_pretty(&Config::load()?)?
            );
            return Ok(());
        }
        Command::Completions { shell } => {
            clap_complete::generate(
                shell,
                &mut Cli::command(),
                "textlens",
                &mut std::io::stdout(),
            );
            return Ok(());
        }
        Command::Open { image, options } => (
            options,
            Some(image.canonicalize().context("Imagen no disponible")?),
        ),
        Command::Capture(opts) => (opts, None),
    };
    let mut config = Config::load()?;
    if let Some(i) = options.monitor {
        config.capture.monitor = i.to_string();
    }
    if let Some(profile) = options.profile {
        config.ocr.profile = profile;
    }
    if config.ocr.profile == Profile::Code {
        config.selection.copy_format = CopyFormat::Code;
    }
    if !options.language.is_empty() {
        config.ocr.languages = options.language;
    }
    config.validate()?;
    tracing_subscriber::fmt()
        .with_max_level(config.logging.level.parse::<tracing::Level>()?)
        .with_writer(std::io::stderr)
        .init();
    let request = Request {
        config,
        image,
        region: options.region || options.quick,
        quick: options.quick,
    };
    runtime::run(&format!(
        "{}:{}",
        if daemon { "daemon" } else { "capture" },
        serde_json::to_string(&request)?
    ))
}
