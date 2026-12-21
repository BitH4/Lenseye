use crate::shortcuts::{self, Local, LocalKeys};
use crate::{
    Request,
    runtime::{Job, Runtime},
};
use gtk::{gdk, glib, prelude::*};
use image::RgbImage;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use textlens_capture::{Area, Frame};
use textlens_core::{CopyFormat, Document, Point, Rect, Selection, Transform};
use textlens_ocr::Profile;

mod help;
mod scan;
mod tools;
use scan::Scan;
use tools::Tools;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Region,
    Recognizing,
    Processing,
    Interactive,
    Copying,
    Error,
    Closed,
}

#[derive(Clone, Copy)]
enum Pending {
    All,
    Pointer {
        origin: Point,
        end: Option<Point>,
        count: i32,
        state: gdk::ModifierType,
    },
}

#[derive(Clone, Copy)]
enum Drag {
    Region(Point),
    Rectangle(Point),
    Text { anchor: usize, origin: Point },
}

struct Pixels(Arc<RgbImage>);
impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        self.0.as_raw()
    }
}

pub struct Overlay {
    window: glib::WeakRef<gtk::ApplicationWindow>,
    canvas: gtk::DrawingArea,
    status: gtk::Label,
    scan: Option<Scan>,
    help: gtk::ToggleButton,
    tools: Tools,
    keys: LocalKeys,
    pixels: Arc<RgbImage>,
    request: Request,
    runtime: Rc<Runtime>,
    id: u64,
    start: Instant,
    phase: Cell<Phase>,
    cancel: RefCell<Option<Arc<AtomicBool>>>,
    pending: Cell<Option<Pending>>,
    pending_copy: Cell<Option<Local>>,
    document: RefCell<Document>,
    selection: RefCell<Selection>,
    drag: Cell<Option<Drag>>,
    region: Cell<Option<Rect>>,
}

impl Overlay {
    pub fn show(
        app: &gtk::Application,
        runtime: Rc<Runtime>,
        id: u64,
        request: Request,
        frame: Frame,
        start: Instant,
    ) {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("TextLens")
            .decorated(false)
            .build();
        let layer = gtk::Overlay::new();
        let pixels = Arc::new(frame.pixels);
        let bytes = glib::Bytes::from_owned(Pixels(pixels.clone()));
        let texture = gdk::MemoryTexture::new(
            pixels.width() as i32,
            pixels.height() as i32,
            gdk::MemoryFormat::R8g8b8,
            &bytes,
            pixels.width() as usize * 3,
        );
        let picture = gtk::Picture::for_paintable(&texture);
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        layer.set_child(Some(&picture));
        let canvas = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .focusable(true)
            .build();
        layer.add_overlay(&canvas);
        let scan = (request.image.is_none()
            && gtk::prelude::WidgetExt::display(&window).type_().name() == "GdkX11Display")
            .then(|| Scan::new(&layer));
        let status = gtk::Label::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .margin_bottom(32)
            .can_target(false)
            .visible(false)
            .build();
        let css = gtk::CssProvider::new();
        css.load_from_data(&format!("window {{ background: {}; }} label {{ background: rgba(20,22,30,0.92); color: white; border-radius: 14px; padding: 8px 16px; }}",request.config.appearance.background_color));
        for style in [window.style_context(), status.style_context()] {
            style.add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
        layer.add_overlay(&status);
        let tools = Tools::new(&layer);
        let help = help::install(&layer, &request.config.keys);
        window.set_child(Some(&layer));
        let Ok(keys) = shortcuts::local(&request.config.keys) else {
            runtime.finish(id);
            window.close();
            return;
        };
        let ui = Rc::new(Self {
            keys,
            window: window.downgrade(),
            canvas,
            scan,
            help,
            status,
            tools,
            pixels,
            request,
            runtime,
            id,
            start,
            phase: Cell::new(Phase::Region),
            cancel: RefCell::default(),
            pending: Cell::default(),
            pending_copy: Cell::default(),
            document: RefCell::default(),
            selection: RefCell::default(),
            drag: Cell::new(None),
            region: Cell::new(None),
        });
        ui.bind(&window);
        ui.bind_tools();
        if let Some(area) = frame.monitor
            && let Some(monitor) = source_monitor(&window, area)
        {
            window.fullscreen_on_monitor(&monitor);
            // Cierra también en modo bajo demanda, donde no hay escucha de atajos RandR.
            monitor.connect_closure(
                "invalidate",
                false,
                glib::closure_local!(
                    #[watch]
                    window,
                    move |_: gdk::Monitor| window.close()
                ),
            );
            monitor.connect_closure(
                "notify::geometry",
                false,
                glib::closure_local!(
                    #[watch]
                    window,
                    move |_: gdk::Monitor, _: glib::ParamSpec| window.close()
                ),
            );
        } else {
            window.fullscreen();
        }
        window.present();
        ui.canvas.grab_focus();
        if ui.request.region {
            ui.message("Arrastra para seleccionar una región · Esc para cancelar");
        } else {
            ui.process(ui.request.config.ocr.profile);
        }
    }

    fn message(&self, text: &str) {
        if let Some(scan) = &self.scan {
            scan.guide(if text.is_empty() {
                "Haz clic o arrastra para seleccionar texto"
            } else {
                text
            });
        } else {
            self.status.set_text(text);
            self.status.set_visible(!text.is_empty());
        }
    }

    fn transform(&self) -> Transform {
        Transform::fit(
            (self.pixels.width() as f64, self.pixels.height() as f64),
            (
                self.canvas.width().max(1) as f64,
                self.canvas.height().max(1) as f64,
            ),
        )
    }

    fn process(self: &Rc<Self>, profile: Profile) {
        if let Some(window) = self.window.upgrade() {
            window.set_title(Some("TextLens"))
        }
        self.phase.set(Phase::Recognizing);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel.replace(Some(cancel.clone()));
        self.pending.set(self.region.get().map(|_| Pending::All));
        self.pending_copy.set(None);
        if let Some(scan) = &self.scan {
            self.status.set_visible(false);
            scan.begin(&self.request.config.keys.refine);
        } else {
            self.message("Reconociendo texto…")
        }
        self.selection.replace(Selection::Empty);
        self.drag.set(None);
        self.canvas.queue_draw();
        let (reply, rx) = async_channel::bounded(1);
        let job = Job {
            pixels: self.pixels.clone(),
            region: self.region.get(),
            profile,
            filter: self.request.config.ocr.preprocessing,
            languages: self.request.config.ocr.languages.join("+"),
            cancel: cancel.clone(),
            reply,
        };
        if let Err(e) = self.runtime.submit(job) {
            self.cancel_ocr();
            self.error(&e.to_string());
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = glib::future_with_timeout(Duration::from_secs(3), rx.recv()).await;
            let Some(ui) = weak.upgrade() else { return };
            // Un resultado tardío nunca debe reemplazar el de una región nueva.
            if cancel.load(Ordering::Relaxed) || ui.phase.get() != Phase::Recognizing {
                return;
            }
            let Ok(result) = result else {
                ui.choose_region(&format!(
                    "Arrastra sobre una zona más pequeña · {} para copiar",
                    ui.request.config.keys.copy
                ));
                return;
            };
            ui.cancel.take();
            match result {
                Ok(Ok(doc)) => {
                    tracing::info!(
                        ms = ui.start.elapsed().as_millis(),
                        "primera selección disponible"
                    );
                    ui.phase.set(Phase::Interactive);
                    if doc.units().is_empty() {
                        ui.message("Sin texto · R para elegir otra región · Esc para salir");
                    } else {
                        ui.message("");
                    }
                    ui.document.replace(doc);
                    if let Some(window) = ui.window.upgrade() {
                        window.set_title(Some("TextLens · Selección"))
                    }
                    if !ui.document.borrow().units().is_empty() {
                        ui.apply_pending();
                    }
                    ui.canvas.queue_draw();
                }
                Ok(Err(e)) => ui.error(&e.to_string()),
                Err(_) => ui.error("El motor OCR se interrumpió"),
            }
        });
    }

    fn cancel_ocr(&self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.pending.set(None);
        self.pending_copy.set(None);
    }

    fn choose_region(&self, hint: &str) {
        self.cancel_ocr();
        self.phase.set(Phase::Region);
        self.selection.replace(Selection::Empty);
        self.drag.set(None);
        self.region.set(None);
        if let Some(window) = self.window.upgrade() {
            window.set_title(Some("TextLens · Región"));
        }
        self.message(hint);
        self.canvas.queue_draw();
    }

    fn apply_pending(&self) {
        if self.request.quick {
            self.selection.replace(self.document.borrow().all());
            self.copy(false, true);
            return;
        }
        match self.pending.take() {
            Some(Pending::All) => {
                self.selection.replace(self.document.borrow().all());
            }
            Some(Pending::Pointer {
                origin,
                end,
                count,
                state,
            }) => {
                self.press(origin, count, state);
                if let Some(end) = end {
                    self.motion(end);
                    self.drag.set(None);
                }
            }
            None => return,
        }
        if let Some(action) = self.pending_copy.take() {
            self.copy(action == Local::Raw, action == Local::Accept);
        }
    }

    fn error(&self, text: &str) {
        self.phase.set(Phase::Error);
        self.message(text);
    }

    fn copy(&self, raw: bool, close: bool) {
        let format = if raw {
            CopyFormat::Raw
        } else {
            self.request.config.selection.copy_format
        };
        let text = self
            .selection
            .borrow()
            .text(&self.document.borrow(), format);
        if let Some(window) = self.window.upgrade() {
            self.phase.set(Phase::Copying);
            let result = self.runtime.copy(&window, &text);
            self.phase.set(Phase::Interactive);
            match result {
                Ok(()) if close => window.close(),
                Ok(()) => self.message("Texto copiado"),
                Err(e) => self.message(&e.to_string()),
            }
        }
    }

    fn bind(self: &Rc<Self>, window: &gtk::ApplicationWindow) {
        let ui = self.clone();
        window.connect_close_request(move |_| {
            ui.phase.set(Phase::Closed);
            if let Some(scan) = &ui.scan {
                scan.stop()
            }
            ui.cancel_ocr();
            ui.runtime.finish(ui.id);
            glib::Propagation::Proceed
        });
        let ui = self;
        window.connect_is_active_notify(glib::clone!(
            #[weak]
            ui,
            move |window| {
                if !window.is_active() {
                    ui.pending_copy.set(None);
                }
            }
        ));
        self.canvas.add_tick_callback(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move |_, _| {
                tracing::info!(
                    ms = ui.start.elapsed().as_millis(),
                    "primer frame del overlay"
                );
                glib::ControlFlow::Break
            }
        ));
        self.canvas.set_draw_func(glib::clone!(
            #[weak]
            ui,
            move |_, ctx, _, _| ui.draw(ctx)
        ));
        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.connect_pressed(glib::clone!(
            #[weak]
            ui,
            move |c, count, x, y| {
                ui.press(
                    ui.transform().inverse((x, y)),
                    count,
                    c.current_event_state(),
                );
            }
        ));
        click.connect_cancel(glib::clone!(
            #[weak]
            ui,
            move |_, _| ui.drag.set(None)
        ));
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak]
            ui,
            move |controller, x, y| {
                // Un cambio de foco puede consumir la liberación del botón.
                if !controller
                    .current_event_state()
                    .contains(gdk::ModifierType::BUTTON1_MASK)
                {
                    ui.drag.set(None);
                }
                ui.motion(ui.transform().inverse((x, y)))
            }
        ));
        click.connect_released(glib::clone!(
            #[weak]
            ui,
            move |_, _, x, y| {
                let p = ui.transform().inverse((x, y));
                if ui.phase.get() == Phase::Recognizing {
                    if let Some(Pending::Pointer {
                        origin,
                        count,
                        state,
                        ..
                    }) = ui.pending.get()
                    {
                        ui.pending.set(Some(Pending::Pointer {
                            origin,
                            count,
                            state,
                            end: Some(p),
                        }));
                    }
                    return;
                }
                ui.motion(p);
                if let Some(Drag::Region(_)) = ui.drag.take()
                    && let Some(r) = ui.region.get()
                    && r.w >= 3.
                    && r.h >= 3.
                {
                    ui.process(if ui.document.borrow().units().is_empty() {
                        ui.request.config.ocr.profile
                    } else {
                        Profile::Accurate
                    });
                }
            }
        ));
        self.canvas.add_controller(click);
        self.canvas.add_controller(motion);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                ui.key(key, state);
                glib::Propagation::Stop
            }
        ));
        self.canvas.add_controller(keys);
    }

    fn press(&self, p: Point, count: i32, state: gdk::ModifierType) {
        self.help.set_active(false);
        if self.phase.get() == Phase::Recognizing {
            self.pending.set(Some(Pending::Pointer {
                origin: p,
                end: None,
                count,
                state,
            }));
            self.pending_copy.set(None);
            self.message("Reconociendo la selección…");
            return;
        }
        self.dismiss();
        self.drag.set(None);
        if self.phase.get() == Phase::Region {
            self.drag.set(Some(Drag::Region(p)));
            return;
        }
        if self.phase.get() != Phase::Interactive {
            return;
        }
        if !self.document.borrow().units().is_empty() {
            self.message("");
        }
        let doc = self.document.borrow();
        let mut selection = self.selection.borrow_mut();
        if state.contains(gdk::ModifierType::ALT_MASK)
            || self.request.config.selection.mode == "rectangle"
        {
            self.drag.set(Some(Drag::Rectangle(p)));
        } else if let Some(i) = doc.hit(p, 4.) {
            *selection = if count >= 2 {
                doc.group(i, count >= 3)
            } else if state.contains(gdk::ModifierType::SHIFT_MASK) {
                selection.extend(i)
            } else {
                doc.phrase(i)
            };
            if count == 1 {
                let anchor = if state.contains(gdk::ModifierType::SHIFT_MASK)
                    && let Selection::Range { anchor, .. } = *selection
                {
                    anchor
                } else {
                    i
                };
                self.drag.set(Some(Drag::Text { anchor, origin: p }))
            }
        } else {
            *selection = Selection::Empty
        }
        self.canvas.queue_draw();
    }

    fn motion(&self, p: Point) {
        let doc = self.document.borrow();
        let hit = doc.hit(p, 5.);
        match self.drag.get() {
            Some(Drag::Region(a)) => self.region.set(Some(Rect::between(a, p))),
            Some(Drag::Rectangle(a)) => {
                self.selection
                    .replace(Selection::Rectangle(Rect::between(a, p)));
            }
            Some(Drag::Text { anchor, origin }) => {
                if (p.0 - origin.0).hypot(p.1 - origin.1) * self.transform().scale < 3. {
                    return;
                }
                if let Some(i) = hit.or_else(|| doc.hit(p, 36.)) {
                    self.selection.replace(Selection::range(anchor, i));
                }
            }
            None => {
                self.canvas
                    .set_cursor_from_name(Some(if self.phase.get() == Phase::Region {
                        "crosshair"
                    } else if hit.is_some() {
                        "text"
                    } else {
                        "default"
                    }));
                return;
            }
        }
        self.canvas.queue_draw();
    }

    fn key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) {
        use gdk::Key;
        let key = if key == Key::KP_Enter {
            Key::Return
        } else {
            key.to_lower()
        };
        let action = self.keys.get(&(key, state & shortcuts::MODS)).copied();
        if self.handle_help(action, key) {
            return;
        }
        if action == Some(Local::Cancel) || key == Key::Escape {
            if self.tools.visible() {
                self.dismiss();
                return;
            }
            if let Some(window) = self.window.upgrade() {
                window.close()
            }
            return;
        }
        if self.phase.get() == Phase::Recognizing {
            match action {
                Some(Local::Refine) => {
                    self.choose_region("Arrastra sobre el texto para reconocer solo esa zona")
                }
                Some(Local::All) => {
                    self.pending.set(Some(Pending::All));
                    self.pending_copy.set(None);
                }
                Some(Local::Copy | Local::Raw | Local::Accept) if self.pending.get().is_some() => {
                    self.pending_copy.set(action);
                    self.message("Copiando la selección…");
                }
                _ => (),
            }
            return;
        }
        if self.phase.get() != Phase::Interactive {
            return;
        }
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        let doc = self.document.borrow();
        match action {
            Some(Local::Barcode) => self.read_code(),
            Some(Local::Search) => self.find(),
            Some(Local::Edit) => self.edit(),
            Some(Local::All) => {
                self.selection.replace(doc.all());
            }
            Some(Local::Copy) => self.copy(false, false),
            Some(Local::Raw) => self.copy(true, false),
            Some(Local::Accept) => self.copy(false, true),
            Some(Local::Refine) => {
                self.choose_region("Selecciona una región para reconocer con mayor precisión");
            }
            None if matches!(key, Key::Left | Key::Right | Key::Up | Key::Down)
                && !doc.units().is_empty() =>
            {
                let mut selection = self.selection.borrow_mut();
                let Some(current) = selection.focus() else {
                    *selection = Selection::range(0, 0);
                    self.canvas.queue_draw();
                    return;
                };
                let i = match key {
                    Key::Left => current.saturating_sub(1),
                    Key::Right => (current + 1).min(doc.units().len() - 1),
                    _ => doc.adjacent(current, key == Key::Down).unwrap_or(current),
                };
                *selection = if shift {
                    selection.extend(i)
                } else {
                    Selection::range(i, i)
                };
            }
            _ => return,
        }
        self.canvas.queue_draw();
    }

    fn handle_help(&self, action: Option<Local>, key: gdk::Key) -> bool {
        if action == Some(Local::Help) {
            self.help.set_active(!self.help.is_active());
            return true;
        }
        if self.help.is_active() && (action == Some(Local::Cancel) || key == gdk::Key::Escape) {
            self.help.set_active(false);
            return true;
        }
        false
    }

    fn draw(&self, ctx: &gtk::cairo::Context) {
        let map = self.transform();
        let appearance = &self.request.config.appearance;
        let color = gdk::RGBA::parse(&appearance.selection_color).unwrap_or(gdk::RGBA::BLUE);
        let add = |r: Rect| {
            let r = map.map(r);
            ctx.rectangle(
                r.x.floor(),
                r.y.floor(),
                (r.x + r.w).ceil() - r.x.floor(),
                (r.y + r.h).ceil() - r.y.floor(),
            );
        };
        if self.phase.get() == Phase::Region
            && let Some(r) = self.region.get()
        {
            add(r);
            ctx.set_source_rgba(
                color.red().into(),
                color.green().into(),
                color.blue().into(),
                0.25,
            );
            let _ = ctx.fill();
        }
        let doc = self.document.borrow();
        for found in self.tools.matches.borrow().iter() {
            found.highlights(&doc).for_each(add);
        }
        ctx.set_source_rgba(1., 0.71, 0.08, 0.32);
        let _ = ctx.fill();
        // Un solo relleno evita sumar opacidades donde coinciden dos cajas.
        self.selection.borrow().highlights(&doc).for_each(add);
        ctx.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            appearance.selection_opacity,
        );
        let _ = ctx.fill();
    }
}

fn source_monitor(window: &gtk::ApplicationWindow, area: Area) -> Option<gdk::Monitor> {
    // El orden de las listas de GDK y RandR no tiene por qué coincidir.
    let monitors = gtk::prelude::WidgetExt::display(window).monitors();
    (0..monitors.n_items())
        .filter_map(|i| monitors.item(i)?.downcast::<gdk::Monitor>().ok())
        .find(|monitor| matches_geometry(area, monitor.geometry(), monitor.scale_factor()))
}

fn matches_geometry(area: Area, rect: gdk::Rectangle, scale: i32) -> bool {
    [
        (area.x as i32, rect.x()),
        (area.y as i32, rect.y()),
        (area.width as i32, rect.width()),
        (area.height as i32, rect.height()),
    ]
    .into_iter()
    .all(|(physical, logical)| physical.abs_diff(logical * scale) < scale as u32)
}

#[test]
fn match_hidpi_monitor() {
    let area = Area {
        x: -3840,
        y: 0,
        width: 3840,
        height: 2160,
    };
    let rect = gdk::Rectangle::new(-1920, 0, 1920, 1080);
    assert!(matches_geometry(area, rect, 2));
    assert!(!matches_geometry(area, rect, 1));
    assert!(!matches_geometry(Area { x: 0, ..area }, rect, 2));
}
