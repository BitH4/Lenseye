//! Atajos de la sesión. El botón no toma el foco del lienzo ni del editor.
use crate::config::Keys;
use gtk::{Align, Orientation, prelude::*};

pub(super) fn install(layer: &gtk::Overlay, keys: &Keys) -> gtk::ToggleButton {
    let toggle = gtk::ToggleButton::builder()
        .halign(Align::End)
        .valign(Align::Start)
        .margin_top(14)
        .margin_end(26)
        .focusable(false)
        .tooltip_text(format!("Atajos de TextLens ({})", keys.help))
        .build();
    let title = gtk::Box::new(Orientation::Horizontal, 7);
    let keyboard = gtk::DrawingArea::builder()
        .content_width(18)
        .content_height(16)
        .valign(Align::Center)
        .build();
    keyboard.set_draw_func(|_, ctx, _, _| {
        ctx.set_source_rgb(0.88, 0.84, 1.);
        ctx.set_line_width(1.3);
        ctx.rectangle(1., 2.5, 16., 11.);
        let _ = ctx.stroke();
        for x in [4., 7., 10., 13.] {
            for y in [5., 7.5] {
                ctx.rectangle(x, y, 1.5, 1.5);
            }
        }
        ctx.rectangle(5., 10., 8., 1.5);
        let _ = ctx.fill();
    });
    title.append(&keyboard);
    title.append(&gtk::Label::new(Some("Atajos")));
    toggle.set_child(Some(&title));
    layer.add_overlay(&toggle);

    let panel = gtk::Grid::builder()
        .halign(Align::End)
        .valign(Align::Start)
        .margin_top(58)
        .margin_end(26)
        .column_spacing(22)
        .row_spacing(2)
        .visible(false)
        .build();
    let style = gtk::CssProvider::new();
    style.load_from_data(
        "
        button, grid {
            background: rgba(22,20,33,0.96); color: #faf9ff;
            border: 1px solid rgba(230,220,255,0.29);
            box-shadow: 0 3px 12px rgba(0,0,0,0.25);
            font-size: 13px; border-radius: 16px;
        }
        button { padding: 5px 13px; transition: none; }
        button:hover, button:checked { background: #423858; border-color: #c6b3f7; }
        grid { padding: 10px 16px; }
        label { background: #39334c; color: #e4d9ff; font-weight: 600;
                border-radius: 5px; padding: 1px 6px; font-size: 12px; }
    ",
    );
    for context in [toggle.style_context(), panel.style_context()] {
        context.add_provider(&style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    for (row, (action, binding)) in [
        ("Seleccionar frase", "Clic"),
        ("Seleccionar palabra", "Doble clic"),
        ("Seleccionar línea", "Triple clic"),
        ("Rectángulo", "Alt + arrastrar"),
        ("Seleccionar todo", keys.select_all.as_str()),
        ("Copiar", &keys.copy),
        ("Copiar original", &keys.copy_raw),
        ("Copiar y salir", &keys.accept),
        ("Capturar región", &keys.refine),
        ("Buscar", &keys.search),
        ("Editar", &keys.edit),
        ("Leer QR o barras", &keys.barcode),
        ("Mostrar atajos", &keys.help),
        ("Salir", &keys.cancel),
    ]
    .into_iter()
    .enumerate()
    {
        let label = gtk::Label::new(Some(action));
        label.set_halign(Align::Start);
        let key = gtk::Label::new(Some(match binding {
            "Return" => "Intro",
            "Escape" => "Esc",
            other => other,
        }));
        key.set_halign(Align::End);
        key.style_context()
            .add_provider(&style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        panel.attach(&label, 0, row as i32, 1, 1);
        panel.attach(&key, 1, row as i32, 1, 1);
    }
    layer.add_overlay(&panel);
    toggle
        .bind_property("active", &panel, "visible")
        .sync_create()
        .build();
    toggle
}
