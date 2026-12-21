//! Indicadores de captura superpuestos a la textura, fuera de la imagen que recibe el OCR.

use gtk::{Align, DrawingArea, cairo, glib, prelude::*};
use std::{
    cell::Cell,
    f64::consts::{FRAC_PI_2, PI},
    rc::Rc,
    time::Instant,
};

pub(super) struct Scan {
    layer: gtk::Overlay,
    top: gtk::Box,
    hint: gtk::Label,
    sweep: DrawingArea,
    position: Rc<Cell<f64>>,
    tick: Cell<Option<gtk::TickCallbackId>>,
}

impl Scan {
    pub fn new(parent: &gtk::Overlay) -> Self {
        let layer = gtk::Overlay::builder()
            .can_target(false)
            .visible(false)
            .build();
        let frame = DrawingArea::builder().hexpand(true).vexpand(true).build();
        frame.set_draw_func(|_, ctx, w, h| draw_frame(ctx, w as f64, h as f64));
        layer.set_child(Some(&frame));
        let sweep = DrawingArea::builder().hexpand(true).vexpand(true).build();
        let position = Rc::new(Cell::new(0.5));
        let y = position.clone();
        sweep.set_draw_func(move |_, ctx, w, h| draw_beam(ctx, w as f64, h as f64 * y.get()));
        layer.add_overlay(&sweep);
        let (top, _) = pill("Buscando texto…", Align::Start);
        let (bottom, hint) = pill("", Align::End);
        layer.add_overlay(&top);
        layer.add_overlay(&bottom);
        parent.add_overlay(&layer);
        Self {
            layer,
            top,
            hint,
            sweep,
            position,
            tick: Cell::new(None),
        }
    }

    pub fn begin(&self, refine: &str) {
        self.hide();
        self.hint.set_text(&format!(
            "Haz clic en el texto · {refine} para elegir una región"
        ));
        self.top.set_visible(true);
        self.sweep.set_visible(true);
        self.layer.set_visible(true);
        let start = Instant::now();
        let last = Cell::new(0);
        let position = self.position.clone();
        position.set(0.5);
        self.tick
            .set(Some(self.sweep.add_tick_callback(move |area, _| {
                // Evita repintar toda la pantalla a 60–144 Hz mientras trabaja el OCR.
                let elapsed = start.elapsed();
                let frame = elapsed.as_millis() * 24 / 1000;
                if last.replace(frame) != frame {
                    position.set(0.5 + 0.41 * (elapsed.as_secs_f64() * 1.8).sin());
                    area.queue_draw();
                }
                glib::ControlFlow::Continue
            })));
    }

    pub fn guide(&self, text: &str) {
        self.hide();
        self.top.set_visible(false);
        self.sweep.set_visible(false);
        self.hint.set_text(text);
        self.layer.set_visible(true);
    }

    pub fn hide(&self) {
        if let Some(tick) = self.tick.take() {
            tick.remove()
        }
        self.layer.set_visible(false);
    }
}

fn pill(text: &str, align: Align) -> (gtk::Box, gtk::Label) {
    let row = gtk::Box::builder()
        .spacing(8)
        .halign(Align::Center)
        .valign(align)
        .margin_top(60)
        .margin_bottom(28)
        .build();
    let style = gtk::CssProvider::new();
    style.load_from_data(
        "box {
        color: #faf9ff; background: rgba(22,20,33,0.85);
        border: 1px solid rgba(230,220,255,0.25); border-radius: 32px;
        padding: 9px 16px; box-shadow: 0 3px 12px rgba(0,0,0,0.27);
        font-size: 14px; font-weight: 500;
    }",
    );
    row.style_context()
        .add_provider(&style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let icon = DrawingArea::builder()
        .content_width(16)
        .content_height(16)
        .valign(Align::Center)
        .build();
    icon.set_draw_func(|_, ctx, _, _| {
        ctx.set_source_rgb(0.97, 0.95, 1.);
        ctx.set_line_width(1.4);
        ctx.set_line_cap(cairo::LineCap::Round);
        corners(ctx, 1.5, 1.5, 14.5, 14.5, 3.6, 2.);
        ctx.arc(8., 8., 2.8, 0., PI * 2.);
        let _ = ctx.stroke();
    });
    let label = gtk::Label::new(Some(text));
    row.append(&icon);
    row.append(&label);
    (row, label)
}

fn corners(
    ctx: &cairo::Context,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    arm: f64,
    radius: f64,
) {
    for (x, y, sx, sy) in [
        (left, top, 1., 1.),
        (right, top, -1., 1.),
        (left, bottom, 1., -1.),
        (right, bottom, -1., -1.),
    ] {
        let _ = ctx.save();
        ctx.translate(x, y);
        ctx.scale(sx, sy);
        ctx.move_to(0., arm);
        ctx.arc(radius, radius, radius, PI, PI + FRAC_PI_2);
        ctx.line_to(arm, 0.);
        let _ = ctx.stroke();
        let _ = ctx.restore();
    }
}

fn draw_frame(ctx: &cairo::Context, w: f64, h: f64) {
    let edge = cairo::RadialGradient::new(0.5, 0.5, 0.35, 0.5, 0.5, 0.71);
    edge.add_color_stop_rgba(0., 0.04, 0.02, 0.10, 0.);
    edge.add_color_stop_rgba(1., 0.04, 0.02, 0.10, 0.42);
    let _ = ctx.save();
    ctx.scale(w.max(1.), h.max(1.));
    let _ = ctx.set_source(&edge);
    let _ = ctx.paint();
    let _ = ctx.restore();
    let pad = (w.min(h) * 0.038).clamp(12., 36.);
    let arm = (pad * 1.8).min(64.);
    ctx.set_source_rgba(0.89, 0.84, 1., 0.85);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_width(1.6);
    corners(
        ctx,
        pad,
        60_f64.min(h * 0.10),
        w - pad,
        h - pad,
        arm,
        arm * 0.33,
    );
}

fn draw_beam(ctx: &cairo::Context, w: f64, y: f64) {
    let glow = cairo::LinearGradient::new(0., y - 12., 0., y + 12.);
    for (stop, opacity) in [(0., 0.), (0.42, 0.13), (0.5, 0.31), (0.58, 0.13), (1., 0.)] {
        glow.add_color_stop_rgba(stop, 0.67, 0.55, 1., opacity);
    }
    let _ = ctx.set_source(&glow);
    ctx.rectangle(0., y - 12., w, 24.);
    let _ = ctx.fill();
    let line = cairo::LinearGradient::new(0., 0., w, 0.);
    for (stop, opacity) in [(0., 0.), (0.2, 0.56), (0.5, 0.92), (0.8, 0.56), (1., 0.)] {
        line.add_color_stop_rgba(stop, 0.86, 0.80, 1., opacity);
    }
    let _ = ctx.set_source(&line);
    ctx.rectangle(0., y.floor(), w, 1.5);
    let _ = ctx.fill();
}
