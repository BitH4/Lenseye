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
    pub languages: String,
    pub cancel: Arc<AtomicBool>,
    pub reply: async_channel::Sender<Result<Document>>,
}

fn worker() -> async_channel::Sender<Job> {
    let (tx, rx) = async_channel::bounded::<Job>(2);
    std::thread::spawn(move || {
        let mut current = None;
        let mut models = String::new();
        while let Ok(job) = rx.recv_blocking() {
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
    worker: RefCell<Option<async_channel::Sender<Job>>>,
    clipboard: RefCell<Option<gio::ApplicationHoldGuard>>,
}

impl Runtime {
    pub fn submit(&self, job: Job) -> Result<()> {
        self.worker
            .borrow_mut()
            .get_or_insert_with(worker)
            .try_send(job)
            .map_err(|_| anyhow::anyhow!("OCR ocupado, vuelve a intentarlo"))
    }

    pub fn finish(&self, id: u64) {
        if self.active.get() == Some(id) {
            self.active.set(None);
            self.worker.borrow_mut().take();
        }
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

    fn launch(self: &Rc<Self>, app: &gtk::Application, request: Request) {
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
                    if let Ok((Err(e), _)) = error {
                        eprintln!("TextLens: {e:#}")
                    } else {
                        eprintln!("Error del hilo de captura")
                    }
                }
            }
        });
    }
}

pub fn run(request: Request) -> Result<()> {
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
    app.connect_command_line(move |app, line| {
        let args = line.arguments();
        let Some(payload) = args.get(1).and_then(|a| a.to_str()) else {
            return glib::ExitCode::FAILURE;
        };
        let Ok(req) = serde_json::from_str::<Request>(payload) else {
            return glib::ExitCode::FAILURE;
        };
        runtime.launch(app, req);
        glib::ExitCode::SUCCESS
    });
    let payload = serde_json::to_string(&request)?;
    let code = app.run_with_args(&["textlens", &payload]);
    if code != glib::ExitCode::SUCCESS {
        bail!("No se pudo iniciar TextLens")
    }
    Ok(())
}
