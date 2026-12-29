//! First launch keeps the example, import and open paths distinct.
use super::*;
use crate::theme::type_scale;
use nsh_core::element::{ImageSrc, image};

fn cover(w: Window, width: f32) -> View {
    let t = w.colors();
    let height = width * 0.72;
    let inset = width * 0.06;
    let dark = w.read(|s| s.dark);
    let bytes: &[u8] = if dark {
        include_bytes!("../../../assets/start-dark.jpg")
    } else {
        include_bytes!("../../../assets/start-light.jpg")
    };
    let mut tile = col()
        .relative()
        .w(px(width))
        .h(px(height))
        .overflow_hidden()
        .bg(crate::theme::nsh::background);
    if let Ok(photo) = ::image::load_from_memory(bytes) {
        let bitmap = photo.to_rgba8();
        let src = ImageSrc::rgba(bitmap.width(), bitmap.height(), bitmap.into_raw());
        let img_width = height * 16. / 9.;
        tile = tile.child(
            image(src)
                .absolute()
                .left(px(if dark { 0. } else { (width - img_width) * 0.5 }))
                .top(px(0.))
                .w(px(img_width))
                .h(px(height)),
        );
    }
    let params = json!({"text":include_str!("../../../../../examples/gallery/motor_plate.cadio")});
    let action = use_button_parts(ButtonPartsConfig::new(
        "cadio.start:plate",
        "Open motor plate",
        {
            let p = params.clone();
            move || w.run("doc.load_text", p.clone())
        },
    ));
    tile = tile.child(
        col()
            .absolute()
            .left(px(inset))
            .top(px(inset))
            .bottom(px(inset))
            .items_start()
            .child(
                text("01    /    PARAMETRIC PART")
                    .text_size(px(t.text_caption))
                    .font_family("monospace")
                    .text_color(crate::theme::nsh::dim),
            )
            .child(
                text("Motor plate")
                    .mt(px(inset * 0.58))
                    .text_size(px(type_scale::COVER.min(width * 0.065)))
                    .font_weight(FontWeight::BOLD)
                    .text_color(crate::theme::nsh::foreground),
            )
            .child(
                text("46 × 46 × 6 mm")
                    .font_family("monospace")
                    .text_size(px(t.text_ui))
                    .text_color(crate::theme::nsh::foreground),
            )
            .child(view().flex_1())
            .child(
                row()
                    .h(px(42.))
                    .px(px(15.))
                    .bg(crate::theme::nsh::primary)
                    .child(
                        text("Open example      ↗")
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(t.text_ui))
                            .text_color(crate::theme::nsh::primary_foreground),
                    ),
            ),
    );
    named(
        w,
        "start:plate".into(),
        Some("doc.load_text".into()),
        Some(params),
        action.bind_trigger(tile),
    )
}

pub(super) fn page(w: Window) -> View {
    let t = w.colors();
    let width = w.read(|s| s.window_width);
    let room = (width * 0.882).clamp(280., 1270.);
    let narrow = width < 850.;
    let right = if narrow { room.min(550.) } else { room * 0.63 };
    let section = |title| {
        text(title)
            .mt(px(36.))
            .mb(px(12.))
            .text_size(px(type_scale::TITLE))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(crate::theme::nsh::foreground)
    };
    let entry = |item: View, hint: &str| {
        item.w_full()
            .h(px(47.))
            .overflow_hidden()
            .justify_start()
            .gap(px(10.))
            .px(px(5.))
            .bg(crate::theme::nsh::card)
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(view().flex_1().min_w(px(0.)))
            .child(
                text(format!("{hint}    ›"))
                    .flex_shrink_0()
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::dim),
            )
    };
    let recent_entry = |i: usize, name: &str, path: &str| {
        let handle_name = format!("start:recent:{i}");
        let params = json!({"path": path});
        let action = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{handle_name}"),
            name.to_owned(),
            {
                let p = params.clone();
                move || w.run("ui.open_tab", p.clone())
            },
        ));
        let item = row()
            .w_full()
            .h(px(47.))
            .overflow_hidden()
            .items_center()
            .gap(px(10.))
            .px(px(5.))
            .bg(crate::theme::nsh::card)
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .hover(|v| v.bg(crate::theme::nsh::secondary))
            .tooltip(tooltip_text(t, path.to_owned()))
            .child(
                text(name.to_owned())
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(t.text_body))
                    .text_color(crate::theme::nsh::foreground),
            )
            .child(
                text("›")
                    .flex_shrink_0()
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::dim),
            );
        named(
            w,
            handle_name,
            Some("ui.open_tab".into()),
            Some(params),
            action.bind_trigger(item),
        )
    };
    let new_doc_entry = {
        let params = json!({"name": "workspace:new"});
        let action = use_button_parts(ButtonPartsConfig::new(
            "cadio.workspace:new",
            "New document",
            move || {
                w.workbench_event(|s| {
                    s.workspace_action("workspace:new");
                    Ok(())
                });
                Ok(())
            },
        ));
        let item = row()
            .w_full()
            .h(px(47.))
            .overflow_hidden()
            .items_center()
            .gap(px(10.))
            .px(px(5.))
            .bg(crate::theme::nsh::card)
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .hover(|v| v.bg(crate::theme::nsh::secondary))
            .child(ribbon::glyph(&t, crate::icons::CadioIcon::Plus, true, 15.))
            .child(
                text("New document")
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(t.text_body))
                    .text_color(crate::theme::nsh::foreground),
            )
            .child(
                text(format!("{}    ›", super::super::shortcuts::label("ctrl-n")))
                    .flex_shrink_0()
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::dim),
            );
        named(
            w,
            "workspace:new".into(),
            Some("system.press".into()),
            Some(params),
            action.bind_trigger(item),
        )
    };
    let mut list = col()
        .w(px(if narrow { right } else { room * 0.30 }))
        .flex_shrink_0()
        .overflow_hidden()
        .child(
            text("Start")
                .text_size(px(if narrow {
                    type_scale::COVER
                } else {
                    type_scale::START
                }))
                .font_weight(FontWeight::BOLD)
                .text_color(crate::theme::nsh::foreground)
                .mb(px(24.)),
        )
        .child(new_doc_entry)
        .child(entry(
            button(w, "start:open", "Open file…", "ui.picker", json!({})),
            &super::super::shortcuts::label("ctrl-o"),
        ))
        .child(entry(
            button(w, "start:import", "Import STEP", "ui.picker", json!({})),
            "",
        ));
    let paths: Vec<String> = crate::session::program::recent_paths()
        .into_iter()
        .filter(|p| std::path::Path::new(p).is_file())
        .collect();
    if !paths.is_empty() {
        list = list.child(section("Recent"));
    }
    for (i, path) in paths.iter().take(4).enumerate() {
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|p| p.to_str())
            .unwrap_or(path);
        list = list.child(recent_entry(i, name, path));
    }
    list = list.child(section("Examples")).child(entry(
        button(
            w,
            "start:example",
            "Motor plate",
            "doc.load_text",
            json!({"text":include_str!("../../../../../examples/gallery/motor_plate.cadio")}),
        ),
        "CADIO",
    ));
    #[cfg(target_arch = "wasm32")]
    {
        for example in super::super::web::WEB_EXAMPLES
            .iter()
            .filter(|e| e.id != "motor_plate")
            .take(3)
        {
            let id = example.id;
            let handle_name = format!("start:example:{id}");
            let label = example.title;
            let action = use_button_parts(ButtonPartsConfig::new(
                format!("cadio.{handle_name}"),
                label.to_owned(),
                move || {
                    w.workbench_event(|s| {
                        super::super::web::open_embedded_example(s, id)
                            .map(|_| ())
                            .map_err(crate::session::CommandError::Refused)
                    });
                    Ok(())
                },
            ));
            let item = row()
                .w_full()
                .h(px(47.))
                .overflow_hidden()
                .items_center()
                .gap(px(10.))
                .px(px(5.))
                .bg(crate::theme::nsh::card)
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(
                    text(label)
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(t.text_body))
                        .text_color(crate::theme::nsh::foreground),
                );
            list = list.child(entry(
                named(
                    w,
                    handle_name,
                    Some("system.press".into()),
                    None,
                    action.bind_trigger(item),
                ),
                example.format.badge(),
            ));
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let step = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/exchange/assembly-two-plates.step");
        if step.is_file() {
            list = list.child(entry(
                button(
                    w,
                    "start:assembly",
                    "Two plates",
                    "ui.open_tab",
                    json!({"path":step}),
                ),
                "STEP",
            ));
        }
    }
    let content = if narrow {
        col().gap(px(24.)).items_center()
    } else {
        row().items_start().justify_between()
    };
    pane(
        w,
        "start:page",
        col()
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .bg(crate::theme::nsh::card)
            .child(
                scroll().flex_1().min_h(px(0.)).child(
                    col()
                        .w_full()
                        .items_center()
                        .pt(px(if narrow {
                            24.
                        } else {
                            (width * 0.073).min(106.)
                        }))
                        .child(content.w(px(room)).child(list).child(cover(w, right)))
                        .pb(px(20.)),
                ),
            )
            .child(
                row()
                    .w_full()
                    .h(px(if narrow { 56. } else { 90. }))
                    .flex_shrink_0()
                    .justify_center()
                    .child(chrome::wordmark(w, 106.)),
            ),
    )
}
