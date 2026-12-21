use crate::shortcuts::{self, Action};
use crate::{Request, overlay::Overlay};
use anyhow::{Result, bail};
use gtk::{gio, glib, prelude::*};
use image::RgbImage;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use textlens_core::{Document, Rect};
use textlens_ocr::{OcrEngine, Profile, Tesseract};

pub struct Job {
    pub pixels: Arc<RgbImage>,
    pub region: Option<Rect>,
    pub profile: Profile,
    pub filter: textlens_ocr::Preprocessing,
    pub languages: String,
    pub cancel: Arc<AtomicBool>,
    pub reply: async_channel::Sender<Result<Document>>,
}

enum Work {
    Warm(String),
    Recognize(Job),
    Release,
}

pub(crate) fn configure_ocr_thread() {
    // libgomp lee el entorno antes de main. Limita solo el hilo dedicado al OCR,
    // incluso si Tesseract pide explícitamente varios hilos para cada línea.
    // Las compilaciones sin OpenMP no exportan esta función.
    let process = libloading::os::unix::Library::this();
    // La firma es la de omp_set_max_active_levels(int) de OpenMP 3.0.
    unsafe {
        if let Ok(set_levels) =
            process.get::<unsafe extern "C" fn(i32)>(b"omp_set_max_active_levels\0")
        {
            set_levels(0);
        }
    }
}

fn worker() -> async_channel::Sender<Work> {
    let (tx, rx) = async_channel::bounded::<Work>(4);
    std::thread::spawn(move || {
        configure_ocr_thread();
        let mut current = None;
        let mut models = String::new();
        while let Ok(work) = rx.recv_blocking() {
            let job = match work {
                Work::Release => {
                    current = None;
                    continue;
                }
                Work::Warm(langs) => {
                    match Tesseract::new(&langs) {
                        Ok(engine) => {
                            current = Some(engine);
                            models = langs;
                        }
                        Err(e) => tracing::error!(%e,"Error al preparar OCR"),
                    }
                    continue;
                }
                Work::Recognize(job) => job,
            };
            if job.cancel.load(Ordering::Relaxed) {
                continue;
            }
            let result = (|| {
                if models != job.languages || current.is_none() {
                    current = Some(Tesseract::new(&job.languages)?);
                    models = job.languages;
                }
                let Some(engine) = &mut current else {
                    bail!("Motor no disponible")
                };
                engine.set_preprocessing(job.filter);
                Ok(engine.recognize(&job.pixels, job.region, job.profile, &job.cancel)?)
            })();
            let _ = job.reply.try_send(result);
        }
    });
    tx
}

#[derive(Default)]
pub struct Runtime {
    active: Cell<Option<u64>>,
    sequence: Cell<u64>,
    failed: Cell<bool>,
    worker: std::cell::OnceCell<async_channel::Sender<Work>>,
    active_job: RefCell<std::sync::Weak<AtomicBool>>,
    recovery: std::cell::OnceCell<async_channel::Sender<Work>>,
    resident: RefCell<Option<gio::ApplicationHoldGuard>>,
    clipboard: RefCell<Option<gio::ApplicationHoldGuard>>,
}

impl Runtime {
    pub fn submit(&self, job: Job) -> Result<()> {
        // Tesseract consulta la cancelación entre palabras, no durante el análisis
        // inicial. Una región urgente no debe esperar detrás del trabajo cancelado.
        let busy = self
            .active_job
            .borrow()
            .upgrade()
            .is_some_and(|flag| flag.load(Ordering::Relaxed));
        let queue = if busy {
            self.recovery.get_or_init(worker)
        } else {
            self.active_job.replace(Arc::downgrade(&job.cancel));
            self.worker.get_or_init(worker)
        };
        queue
            .try_send(Work::Recognize(job))
            .map_err(|_| anyhow::anyhow!("OCR ocupado, vuelve a intentarlo"))
    }

    pub fn finish(&self, id: u64) {
        if self.active.get() == Some(id) {
            self.active.set(None);
            if let Some(worker) = self.recovery.get() {
                let _ = worker.try_send(Work::Release);
            }
            if self.resident.borrow().is_none()
                && let Some(worker) = self.worker.get()
            {
                let _ = worker.try_send(Work::Release);
            }
        }
    }

    fn start(self: &Rc<Self>, app: &gtk::Application, config: crate::Config) -> Result<()> {
        if self.resident.borrow().is_some() {
            return Ok(());
        }
        let bindings = shortcuts::parse(&config.shortcuts)?;
        let wl = config.wayland()?;
        self.resident.replace(Some(app.hold()));
        let _ = self
            .worker
            .get_or_init(worker)
            .try_send(Work::Warm(config.ocr.languages.join("+")));
        let (tx, rx) = async_channel::bounded(8);
        std::thread::spawn(move || {
            let result = if wl {
                futures_lite::future::block_on(shortcuts::portal(bindings, tx))
            } else {
                shortcuts::listen(bindings, tx)
            };
            if let Err(e) = result {
                tracing::warn!(%e,"Atajos globales no disponibles. Asigna «textlens capture» desde el escritorio")
            }
        });
        let app = app.clone();
        let runtime = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(action) = rx.recv().await {
                if action == Action::ScreenChanged {
                    if let Some(window) = app.active_window() {
                        window.close()
                    } else {
                        runtime.active.set(None)
                    }
                    continue;
                }
                runtime.launch(
                    &app,
                    Request {
                        config: config.clone(),
                        image: None,
                        region: action != Action::Capture,
                        quick: action == Action::Quick,
                    },
                    None,
                );
            }
        });
        Ok(())
    }

    pub fn copy(&self, window: &gtk::ApplicationWindow, text: &str) -> Result<()> {
        if text.is_empty() {
            bail!("Selecciona texto antes de copiar")
        }
        let clipboard = window.clipboard();
        clipboard.set_text(text);
        if !clipboard.is_local() {
            bail!("No se pudo adquirir el portapapeles")
        }
        if let Some(app) = window.application() {
            // X11 solicita el contenido al propietario incluso tras cerrar la ventana.
            self.clipboard.replace(Some(app.hold()));
        }
        Ok(())
    }

    fn launch(
        self: &Rc<Self>,
        app: &gtk::Application,
        request: Request,
        line: Option<gio::ApplicationCommandLine>,
    ) {
        if self.active.get().is_some() {
            if let Some(window) = app.active_window() {
                window.present()
            }
            return;
        }
        let start = Instant::now();
        let id = self.sequence.get().wrapping_add(1);
        self.sequence.set(id);
        self.active.set(Some(id));
        let runtime = self.clone();
        let app = app.clone();
        let guard = app.hold();
        glib::spawn_future_local(async move {
            let _guard = guard;
            let result = gio::spawn_blocking(move || (request.frame(), request)).await;
            if runtime.active.get() != Some(id) {
                return;
            }
            match result {
                Ok((Ok(frame), request)) => Overlay::show(&app, runtime, id, request, frame, start),
                error => {
                    runtime.finish(id);
                    let message = match error {
                        Ok((Err(e), _)) => format!("TextLens: {e:#}"),
                        _ => "Error del hilo de captura".into(),
                    };
                    // Mantener la invocación hasta recibir el frame permite devolver
                    // el fallo al cliente incluso cuando el residente sigue activo.
                    if let Some(line) = line {
                        line.printerr_literal(&format!("{message}\n"));
                        line.set_exit_code(glib::ExitCode::FAILURE);
                        if !line.is_remote() {
                            runtime.failed.set(true)
                        }
                    } else {
                        eprintln!("{message}");
                    }
                }
            }
        });
    }
}

pub fn run(payload: &str) -> Result<()> {
    let app = gtk::Application::builder()
        .application_id("io.github.textlens.TextLens")
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let runtime = Rc::new(Runtime::default());
    let weak = Rc::downgrade(&runtime);
    app.connect_startup(move |_| {
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().connect_changed(glib::clone!(
                #[strong]
                weak,
                move |clipboard| {
                    if !clipboard.is_local()
                        && let Some(runtime) = weak.upgrade()
                    {
                        runtime.clipboard.borrow_mut().take();
                    }
                }
            ));
        }
    });
    let state = runtime.clone();
    app.connect_command_line(move |app, line| {
        let args = line.arguments();
        let Some(payload) = args.get(1).and_then(|a| a.to_str()) else {
            return glib::ExitCode::FAILURE;
        };
        if payload == "status" {
            let status = if runtime.resident.borrow().is_some() {
                "residente"
            } else if runtime.active.get().is_some() {
                "capturando"
            } else if runtime.clipboard.borrow().is_some() {
                "portapapeles"
            } else {
                "inactivo"
            };
            line.print_literal(&format!("{status}\n"));
            return glib::ExitCode::SUCCESS;
        }
        if payload == "stop" {
            if let Some(window) = app.active_window() {
                window.close()
            }
            app.quit();
            return glib::ExitCode::SUCCESS;
        }
        let Some((command, json)) = payload.split_once(':') else {
            return glib::ExitCode::FAILURE;
        };
        let Ok(req) = serde_json::from_str::<Request>(json) else {
            return glib::ExitCode::FAILURE;
        };
        if req.config.validate().is_err() {
            return glib::ExitCode::FAILURE;
        }
        if (command == "daemon" || req.config.general.resident)
            && let Err(e) = runtime.start(app, req.config.clone())
        {
            line.printerr_literal(&format!("{e}\n"));
            return glib::ExitCode::FAILURE;
        }
        if command == "capture" {
            runtime.launch(app, req, Some(line.clone()));
        }
        glib::ExitCode::SUCCESS
    });
    let code = app.run_with_args(&["textlens", payload]);
    if code != glib::ExitCode::SUCCESS || state.failed.get() {
        bail!("No se pudo iniciar TextLens")
    }
    Ok(())
}
