use super::{Overlay, Phase};
use gtk::{
    gdk::{Key, ModifierType},
    glib,
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use textlens_core::{CopyFormat, Selection};

pub(super) struct Tools {
    bar: gtk::Box,
    search: gtk::Entry,
    count: gtk::Label,
    editor: gtk::TextView,
    pub matches: RefCell<Vec<Selection>>,
    index: Cell<usize>,
}

impl Tools {
    pub fn new(layer: &gtk::Overlay) -> Self {
        let bar = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .margin_top(24)
            .visible(false)
            .build();
        bar.add_css_class("background");
        bar.add_css_class("frame");
        layer.add_overlay(&bar);
        let search = gtk::Entry::builder()
            .placeholder_text("Buscar en la captura")
            .width_chars(28)
            .build();
        let count = gtk::Label::new(None);
        let editor = gtk::TextView::builder()
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(12)
            .right_margin(12)
            .top_margin(10)
            .bottom_margin(10)
            .build();
        Self {
            bar,
            search,
            count,
            editor,
            matches: RefCell::default(),
            index: Cell::new(0),
        }
    }

    pub fn visible(&self) -> bool {
        self.bar.is_visible()
    }
}

impl Overlay {
    pub(super) fn dismiss(&self) {
        if self.tools.visible() {
            self.tools.bar.set_visible(false);
            self.tools.matches.borrow_mut().clear();
            self.canvas.queue_draw();
        }
        self.canvas.grab_focus();
    }

    fn panel(&self) -> gtk::Box {
        self.help.set_active(false);
        let bar = &self.tools.bar;
        while let Some(child) = bar.first_child() {
            bar.remove(&child)
        }
        self.tools.matches.borrow_mut().clear();
        self.message("");
        bar.set_visible(true);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.set_margin_start(8);
        row.set_margin_end(8);
        row.set_margin_top(8);
        row.set_margin_bottom(8);
        bar.append(&row);
        row
    }

    fn button(
        self: &Rc<Self>,
        row: &gtk::Box,
        label: &str,
        callback: impl Fn(&Rc<Self>) + 'static,
    ) {
        let button = gtk::Button::with_label(label);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                callback(&ui)
            }
        });
        row.append(&button);
    }

    pub(super) fn find(self: &Rc<Self>) {
        let row = self.panel();
        row.append(&self.tools.search);
        row.append(&self.tools.count);
        self.button(&row, "Anterior", |ui| ui.navigate(-1));
        self.button(&row, "Siguiente", |ui| ui.navigate(1));
        self.button(&row, "Copiar", |ui| ui.copy(false, false));
        self.button(&row, "Cerrar", |ui| ui.dismiss());
        self.tools.search.grab_focus();
        self.search();
    }

    fn search(&self) {
        let entries = self.document.borrow().search(&self.tools.search.text());
        self.tools.matches.replace(entries);
        self.tools.index.set(0);
        self.navigate(0);
    }

    fn navigate(&self, step: isize) {
        let matches = self.tools.matches.borrow();
        if matches.is_empty() {
            self.tools.count.set_text("0 / 0");
            self.selection.replace(Selection::Empty);
        } else {
            let i = (self.tools.index.get() as isize + step).rem_euclid(matches.len() as isize)
                as usize;
            self.tools.index.set(i);
            self.tools
                .count
                .set_text(&format!("{} / {}", i + 1, matches.len()));
            self.selection.replace(matches[i].clone());
        }
        self.canvas.queue_draw();
    }

    pub(super) fn edit(self: &Rc<Self>) {
        let text = self.selection.borrow().text(
            &self.document.borrow(),
            self.request.config.selection.copy_format,
        );
        if text.is_empty() {
            self.message("Selecciona el texto que quieras editar");
            return;
        }
        self.show_editor(&text);
    }

    pub(super) fn read_code(self: &Rc<Self>) {
        self.phase.set(Phase::Processing);
        self.message("Buscando QR o código de barras…");
        let pixels = self.pixels.clone();
        let region = self.region.get();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gtk::gio::spawn_blocking(move || {
                let gray = if let Some(r) = region {
                    let (x, y) = (r.x.max(0.) as u32, r.y.max(0.) as u32);
                    let crop = image::imageops::crop_imm(&*pixels, x, y, r.w as u32, r.h as u32);
                    image::imageops::grayscale(&*crop)
                } else {
                    image::imageops::grayscale(&*pixels)
                };
                rxing::helpers::detect_in_luma_slice(
                    gray.as_raw(),
                    gray.width(),
                    gray.height(),
                    None,
                )
                .ok()
                .map(|code| code.getText().to_owned())
            })
            .await;
            let Some(ui) = weak.upgrade() else { return };
            if ui.phase.get() != Phase::Processing {
                return;
            }
            ui.phase.set(Phase::Interactive);
            // El contenido se presenta como texto literal y requiere copia explícita.
            match result {
                Ok(Some(data)) if !data.contains('\0') => ui.show_editor(&data),
                Ok(Some(_)) => ui.message("Código con datos binarios"),
                _ => ui.message("No se detectó ningún código legible"),
            }
        });
    }

    fn show_editor(self: &Rc<Self>, text: &str) {
        let row = self.panel();
        let editor = &self.tools.editor;
        editor.buffer().set_text(text);
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_width(440)
            .min_content_height(160)
            .child(editor)
            .build();
        self.tools.bar.prepend(&scroll);
        self.button(&row, "Copiar edición · Ctrl+Intro", |ui| ui.copy_edit());
        self.button(&row, "Cancelar", |ui| ui.dismiss());
        editor.grab_focus();
    }

    fn copy_edit(&self) {
        let buffer = self.tools.editor.buffer();
        let (a, b) = buffer.bounds();
        self.copy_value(&buffer.text(&a, &b, false));
    }

    fn copy_value(&self, value: &str) {
        if let Some(window) = self.window.upgrade() {
            match self.runtime.copy(&window, value) {
                Ok(()) if self.request.config.general.close_after_copy => window.close(),
                Ok(()) => {
                    self.dismiss();
                    self.message("Texto copiado")
                }
                Err(e) => self.message(&e.to_string()),
            }
        }
    }

    fn menu(self: &Rc<Self>, x: f64, y: f64) {
        if self.phase.get() != Phase::Interactive {
            return;
        }
        let doc = self.document.borrow();
        if *self.selection.borrow() == Selection::Empty
            && let Some(i) = doc.hit(self.transform().inverse((x, y)), 6.)
        {
            self.selection.replace(doc.group(i, false));
            self.canvas.queue_draw();
        }
        let row = self.panel();
        for (label, format) in [
            ("Original", CopyFormat::Raw),
            ("Párrafo", CopyFormat::Smart),
            ("Una línea", CopyFormat::SingleLine),
            ("Código", CopyFormat::Code),
            ("TSV", CopyFormat::Table),
        ] {
            self.button(&row, label, move |ui| {
                ui.copy_value(&ui.selection.borrow().text(&ui.document.borrow(), format))
            });
        }
        self.button(&row, "Editar", |ui| ui.edit());
        self.button(&row, "Buscar", |ui| ui.find());
        self.button(&row, "Cerrar", |ui| ui.dismiss());
        let raw = self.selection.borrow().text(&doc, CopyFormat::Raw);
        if let Some(entity) = textlens_core::identify(&raw) {
            let value = entity.value.to_owned();
            self.button(
                &self.tools.bar,
                &format!("Copiar {}", entity.kind),
                move |ui| ui.copy_value(&value),
            );
        }
    }

    pub(super) fn bind_tools(self: &Rc<Self>) {
        let ui = self;
        let right = gtk::GestureClick::new();
        right.set_button(3);
        right.connect_pressed(glib::clone!(
            #[weak]
            ui,
            move |_, _, x, y| ui.menu(x, y)
        ));
        self.canvas.add_controller(right);
        self.tools.search.connect_changed(glib::clone!(
            #[weak]
            ui,
            move |_| ui.search()
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let action = ui
                    .keys
                    .get(&(key.to_lower(), state & crate::shortcuts::MODS))
                    .copied();
                if ui.handle_help(action, key) {
                    return glib::Propagation::Stop;
                }
                let ctrl = state.contains(ModifierType::CONTROL_MASK);
                let search = ui.tools.search.is_mapped();
                match key.to_lower() {
                    Key::Escape => ui.dismiss(),
                    Key::Return | Key::KP_Enter | Key::F3 if search => {
                        ui.navigate(if state.contains(ModifierType::SHIFT_MASK) {
                            -1
                        } else {
                            1
                        })
                    }
                    Key::Return | Key::KP_Enter if ctrl && ui.tools.editor.is_mapped() => {
                        ui.copy_edit()
                    }
                    Key::c if ctrl && search => ui.copy(false, false),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        self.tools.bar.add_controller(keys);
    }
}
