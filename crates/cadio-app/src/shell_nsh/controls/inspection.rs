//! Present the active operation before general document controls.
use super::super::state::studio::bore_face;
use super::*;
use crate::{session::Session, theme::type_scale};

use crate::icons::CadioIcon;
mod step;

pub(super) const LINK: &str = "M9 7H7a5 5 0 0 0 0 10h2m6 0h2a5 5 0 0 0 0-10h-2M8 12h8";
pub(super) const JUMP: &str = "M6 18 18 6M8 6h10v10";
const EDIT: &str = "M3 21l4-1L21 6q1-1 0-2l-1-1q-1-1-2 0L4 17zM15 6l3 3M8 13 2 7l5-5 6 6M16 11l6 6-5 5-6-6M6 10l2-2m7 11 2-2";
const BORE: &str = "M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM9 15l6-6";
const WARNING: &str = "M10 4q2-3 4 0l8 14q1 3-2 3H4q-3 0-2-3zM12 9v4m0 3v.3";
const CHECK: &str = "M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM7 12l3 3 7-7";

pub(super) fn mark(ink: Rgba, path: &str) -> View {
    let svg_path = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{}" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#,
        crate::theme::rgba_hex(ink)
    );
    view()
        .w(px(15.))
        .h(px(15.))
        .flex_shrink_0()
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(&svg_path))
                .w_full()
                .h_full(),
        )
}

pub(super) fn press(w: Window, name: &str, label: &str, body: View) -> View {
    let t = w.colors();
    let args = json!({"name":name});
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label.to_owned(),
        move || w.run("system.press", args.clone()),
    ));
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(json!({"name":name})),
        parts.bind_trigger(
            body.hover(move |v| v.bg(crate::theme::nsh::secondary))
                .tooltip(tooltip_text(t, label.into())),
        ),
    )
}

pub(super) fn section(w: Window, title: &str, meta: &str, open: bool) -> View {
    let t = w.colors();
    row()
        .h(px(25.))
        .mx(px(-t.card_padding))
        .pl(px(9.))
        .pr(px(10.))
        .gap(px(6.))
        .bg(crate::theme::nsh::muted)
        .border_t(px(1.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(ribbon::glyph(
            &t,
            if open {
                CadioIcon::ChevronDown
            } else {
                CadioIcon::ChevronRight
            },
            false,
            11.,
        ))
        .child(
            text(title.to_owned())
                .flex_1()
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::foreground),
        )
        .child(
            text(meta.to_owned())
                .font_family("monospace")
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
}

fn fold(w: Window, name: &str, title: &str, meta: &str, open: bool) -> View {
    let label = format!("{} {title}", if open { "Collapse" } else { "Expand" });
    press(w, name, &label, section(w, title, meta, open))
}

fn edit_button(w: Window, key: &str, field: ElementRef) -> View {
    let name = format!("dimension:{key}:edit");
    let target = name.clone();
    let seen = std::cell::Cell::new(w.read(|s| s.panels().dimension_focus.0));
    effect(move || {
        w.changed.get();
        let requested = w.read(|s| {
            let (seq, control) = &s.panels().dimension_focus;
            seen.replace(*seq) != *seq && control == &target
        });
        if requested {
            field.focus();
            field.select_all();
        }
    });
    press(
        w,
        &name,
        &format!("Edit {key}"),
        row()
            .w(px(22.))
            .h(px(22.))
            .justify_end()
            .child(mark(w.colors().dim, EDIT)),
    )
}

fn literal(doc: &Session, key: &str) -> bool {
    doc.active_configuration().is_none()
        && doc.authored_rust_source().is_none()
        && doc
            .parameters()
            .get(key)
            .is_some_and(|s| s.trim().parse::<f64>().is_ok())
}

fn submit(w: Window, raw: &str, command: impl FnOnce(f64) -> (&'static str, Value)) {
    if let Ok(number) = raw.trim().parse::<f64>()
        && number.is_finite()
        && number > 0.
    {
        let (id, args) = command(number);
        let _ = w.run(id, args);
    } else {
        w.workbench_event(|_| {
            Err(crate::session::CommandError::Refused(
                "Enter a positive dimension".into(),
            ))
        })
    }
}

fn blank_row(w: Window, doc: &Session, id: &str, title: &str, value: f64) -> View {
    let t = w.colors();
    let key = title.to_lowercase();
    let unit = doc.unit().as_str();
    let reading = decimal(value);
    // Only edit a total thickness through a single symmetric source. Never
    // overwrite a derived expression or move just one side of the blank.
    let source = if key == "thickness" {
        let Some(driver) = half_driver(doc, id, "above")
            .filter(|&d| Some(d) == half_driver(doc, id, "below") && literal(doc, d.1))
        else {
            return pair(w, title, format!("{reading} {unit}"));
        };
        Some(driver.1.to_owned())
    } else {
        if doc.binding_for_feature_param(id, &key).is_some()
            || doc.authored_rust_source().is_some()
            || doc.active_configuration().is_some()
        {
            return pair(w, title, format!("{reading} {unit}"));
        }
        None
    };
    let field = element_ref();
    let edit = edit_button(w, &key, field);
    let id = id.to_owned();
    row()
        .h(px(24.))
        .px(px(5.))
        .child(
            text(title.to_owned())
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(t.text_body))
                .text_color(crate::theme::nsh::foreground)
                .flex_1(),
        )
        .child(
            input()
                .test_id(&format!("dimension:{key}:input"))
                .element_ref(&field)
                .font_family("monospace")
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground)
                .w(px((reading.len() as f32 * 7.2).clamp(22., 90.)))
                .h(px(22.))
                .value(move || reading.clone())
                .select_text_on_focus(true)
                .on_submit(move |raw: &str| {
                    submit(w, raw, |v| match &source {
                        Some(name) => (
                            "doc.set_parameter",
                            json!({"name":name,"expr":v.to_string()}),
                        ),
                        None => (
                            "doc.set_params",
                            json!({"id":id,"params":{(key.clone()):v}}),
                        ),
                    })
                }),
        )
        .child(
            text(unit)
                .ml(px(3.))
                .font_family("monospace")
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
        )
        .child(edit)
}

fn decimal(value: f64) -> String {
    let s = value.to_string();
    if s.contains(['.', 'e']) {
        s
    } else {
        format!("{s}.0")
    }
}

fn heading(w: Window, title: &str, detail: &str) -> View {
    let t = w.colors();
    row()
        .w_full()
        .h(px(t.row_height))
        .px(px(5.))
        .bg(crate::theme::nsh::card)
        .border_t(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text(title.to_owned())
                .flex_1()
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::foreground),
        )
        .child(
            text(detail.to_owned())
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
}

pub(super) fn pair(w: Window, label: &str, value: String) -> View {
    let t = w.colors();
    row()
        .px(px(5.))
        .h(px(t.row_height - 2.))
        .child(
            text(label.to_owned())
                .text_size(px(t.text_body))
                .text_color(crate::theme::nsh::dim)
                .flex_1(),
        )
        .child(
            text(value)
                .font_family("monospace")
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        )
}

pub(super) fn driver<'a>(doc: &'a Session, id: &str) -> Option<(&'a str, &'a str)> {
    half_driver(doc, id, "radius")
}

fn half_driver<'a>(doc: &'a Session, id: &str, key: &str) -> Option<(&'a str, &'a str)> {
    let (param, expr) = doc.binding_for_feature_param(id, key)?;
    let owner = param.split('.').next()?;
    let value = doc.document_feature(id)?.recipe.as_ref()?.params[key].as_f64()?;
    // A later override can shadow a binding even when their current values coincide.
    if doc.evaluated_bindings().get(param) != Some(&value)
        || doc
            .program()
            .iter()
            .rev()
            .take_while(|r| r.id != owner)
            .any(|r| {
                r.command == "doc.set_params"
                    && r.params["id"] == id
                    && r.params["params"].get(key).is_some()
            })
    {
        return None;
    }
    let (key, divisor) = expr.split_once('/')?;
    (divisor.trim().parse::<f64>() == Ok(2.) && doc.evaluated_parameters().contains_key(key.trim()))
        .then_some((owner, key.trim()))
}
pub(super) fn tree(w: Window) -> View {
    let t = w.colors();
    let mut list = col().gap(px(2.));
    w.read(|s| {
        let d = s.session();
        for f in d.computed_features() {
            if let Some(face) = bore_face(f) {
                let record = driver(d, &f.id).map_or("", |x| x.0);
                let chosen = s.bore_selected() && d.selected_feature_id() == Some(&f.id);
                list = list.child(
                    button(
                        w,
                        format!("tree:bore:{}", f.id),
                        format!("    ⌀   Bore       {record}"),
                        "select.face",
                        json!({"entity":f.id,"index":face}),
                    )
                    .h(px(t.row_height))
                    .border_l(px(3.))
                    .border_color(move || {
                        if chosen {
                            crate::theme::nsh::accent()
                        } else {
                            crate::theme::nsh::card()
                        }
                    })
                    .bg(move || {
                        if chosen {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::card()
                        }
                    }),
                );
            }
        }
        let drivers = d
            .computed_features()
            .iter()
            .filter_map(|f| driver(d, &f.id).map(|(_, key)| (f, key)))
            .collect::<Vec<_>>();
        if !drivers.is_empty() {
            list = list.child(heading(w, "Parameters", &drivers.len().to_string()));
            for (f, key) in drivers {
                if let Some(face) = bore_face(f) {
                    list = list.child(
                        button(
                            w,
                            format!("tree:driver:{}", f.id),
                            format!(
                                "    {}      {:.1} {}",
                                key,
                                d.evaluated_parameters()[key],
                                d.unit().as_str()
                            ),
                            "select.face",
                            json!({"entity":f.id,"index":face}),
                        )
                        .h(px(t.row_height))
                        .bg(crate::theme::nsh::card),
                    )
                }
            }
        }
        if s.motor_available() {
            list = list
                .child(heading(w, "References", "1"))
                .child(workspace::action(
                    w,
                    "workspace:motor",
                    if s.panels().motor {
                        "Motor      REF    ◉"
                    } else {
                        "Motor      REF    ○"
                    },
                    false,
                ));
        }
        if d.features().iter().any(|f| f.occurrence().is_some()) {
            list = list.child(heading(w, "Bill of materials", ""));
            for r in d.bom() {
                list = list.child(pair(w, &r.name, format!("× {}", r.quantity)))
            }
        }
        list.child(heading(w, "Source", ""))
            .child(
                button(
                    w,
                    "inspector:mode:rust",
                    "    Rust DSL",
                    "ui.source_mode",
                    json!({"mode":"rust"}),
                )
                .bg(crate::theme::nsh::card),
            )
            .child(
                button(
                    w,
                    "inspector:mode:program",
                    format!("    Program      {}", d.program().len()),
                    "ui.source_mode",
                    json!({"mode":"program"}),
                )
                .bg(crate::theme::nsh::card),
            )
    })
}

// A mixed document can contain editable native features alongside a STEP
// import. Keep the native inspector when working on those features.
pub(super) fn inspect_step(s: &Workbench) -> bool {
    s.imported_workspace()
        && (s.panels().measure
            || s.session().computed_features().iter().all(|f| {
                f.recipe.as_ref().is_some_and(|r| {
                    matches!(
                        r.command.as_str(),
                        "doc.import_step" | "doc.import_assembly" | "doc.occurrence"
                    )
                })
            }))
}

pub(super) fn panel(w: Window) -> impl IntoElement {
    let identity = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.panels().measure,
                s.sketch_open(),
                s.task.is_some() || s.typed.active().is_some(),
                s.session().pending().is_some(),
                s.session().view().isolated().is_some(),
                s.face_count(),
                s.reports().clash(s.session()),
                !s.panels().fit_collapsed,
                !s.panels().blank_collapsed,
            )
        })
    });
    dynamic(move || {
        w.command_context.get();
        let (measure, sketch, task, pending, _, _, clash, fit, blank) = identity.get();
        let t = w.colors();
        let mut group = col().gap(px(1.));
        if task || pending || sketch {
            return group;
        }
        w.read(|s| {
            let d = s.session();
            let unit = d.unit().as_str();
            let imported = inspect_step(s);
            if imported {
                group = step::summary(w, d);
                if let Some(hit) = clash {
                    group = group.child(pair(
                        w,
                        "Interference",
                        if hit { "Detected" } else { "None" }.into(),
                    ));
                }
            }
            if measure {
                let m = d.measure_selection();
                let (label, value) = metrics::centroid_distance(s).map_or_else(
                    || (m.primary_label.to_string(), m.formatted.to_string()),
                    |distance| ("Centre distance".into(), format!("{distance:.2} {unit}")),
                );
                group = group
                    .child(
                        heading(w, "Measure", "")
                            .mx(px(4.))
                            .px(px(0.))
                            .mt(px(10.))
                            .pt(px(3.))
                            .h(px(29.)),
                    )
                    .child(
                        text(label)
                            .px(px(5.))
                            .text_color(crate::theme::nsh::dim)
                            .text_size(px(t.text_body)),
                    )
                    .child(
                        text(value)
                            .px(px(4.))
                            .mt(px(8.))
                            .letter_spacing(px(-1.))
                            .text_size(px(type_scale::DIMENSION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::foreground),
                    );
            }
            if imported {
                return group.child(step::actions(w, d));
            }
            if measure {
                return group;
            }
            let Some(id) = d.selected_feature_id() else {
                return group;
            };
            let Some(f) = d.document_feature(id) else {
                return group;
            };
            let Some(recipe) = &f.recipe else {
                return group;
            };
            if recipe.command != "doc.cut_hole" {
                return group.child(heading(w, &f.name, id));
            }
            let Some(radius) = recipe.params["radius"].as_f64() else {
                return group;
            };
            let drive = driver(d, id);
            let record = drive.map_or(id, |x| x.0);
            let diameter = radius * 2.;
            let reading = decimal(diameter);
            // Leave room for wide digits in the proportional display face.
            let reading_width = (reading.len() as f32 * 17. - 8.).clamp(43., 140.);
            group = group.child(
                row()
                    .px(px(5.))
                    .pt(px(4.))
                    .gap(px(7.))
                    .h(px(t.row_height))
                    .child(mark(t.ink, BORE))
                    .child(
                        text("Bore")
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::foreground)
                            .text_size(px(type_scale::PANEL_TITLE)),
                    )
                    .child(
                        text(format!("{record}  /  Through all"))
                            .font_family("monospace")
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::dim),
                    ),
            );
            let mut field = row().px(px(4.)).h(px(39.)).child(
                text("Ø")
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(crate::theme::nsh::foreground)
                    .text_size(px(type_scale::DIMENSION)),
            );
            let editable = drive.filter(|(_, key)| literal(d, key));
            let diameter_field = element_ref();
            if let Some((_, key)) = editable {
                let key = key.to_owned();
                field = field.child(
                    input()
                        .test_id("dimension:diameter:input")
                        .element_ref(&diameter_field)
                        .value(move || reading.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .letter_spacing(px(-1.))
                        .text_size(px(type_scale::DIMENSION))
                        .text_color(crate::theme::nsh::foreground)
                        .w(px(reading_width))
                        .h(px(39.))
                        .select_text_on_focus(true)
                        .on_submit(move |raw: &str| {
                            submit(w, raw, |v| {
                                (
                                    "doc.set_parameter",
                                    json!({"name":key,"expr":v.to_string()}),
                                )
                            })
                        }),
                );
            } else {
                field = field.child(
                    text(reading)
                        .font_weight(FontWeight::SEMIBOLD)
                        .letter_spacing(px(-1.))
                        .text_color(crate::theme::nsh::foreground)
                        .text_size(px(type_scale::DIMENSION)),
                )
            }
            field = field.child(
                text(unit)
                    .ml(px(if editable.is_some() { 0. } else { 3. }))
                    .pt(px(12.))
                    .text_size(px(t.text_body))
                    .text_color(crate::theme::nsh::dim),
            );
            if editable.is_some() {
                field =
                    field
                        .child(view().flex_1())
                        .child(edit_button(w, "diameter", diameter_field));
            }
            group = group.child(field);
            if let Some((_, key)) = editable
                && s.motor_available()
            {
                group = group.child(slider(w, key.to_owned(), diameter));
            }
            if drive.is_some()
                && let Some((_, expr)) = d.binding_for_feature_param(id, "radius")
            {
                group = group.child(
                    button(
                        w,
                        "bore:source",
                        format!("radius = {expr}"),
                        "ui.source_mode",
                        json!({"mode":"rust"}),
                    )
                    .justify_center()
                    .mx(px(4.))
                    .mt(px(3.))
                    .h(px(25.))
                    .bg(crate::theme::nsh::muted),
                );
            }
            group = group.child(pair(
                w,
                if drive.is_some() {
                    "Driven radius"
                } else {
                    "Radius"
                },
                format!("{radius:.2} {unit}"),
            ));
            if s.motor_available() {
                let pilot = d.evaluated_parameters()["pilot"];
                let clearance = (diameter - pilot) / 2.;
                group = group.child(
                    fold(w, "inspector:fit", "Pilot fit", "", fit)
                        .mt(px(6.))
                        .mb(px(2.)),
                );
                if fit {
                    let (status, glyph, ink, text_ink): (&str, &str, Rgba, fn() -> AdaptiveColor) =
                        if clearance < 0. {
                            (
                                "Interference",
                                WARNING,
                                t.warning,
                                crate::theme::nsh::warning,
                            )
                        } else if clearance > 0. {
                            ("Clearance", CHECK, t.ok, crate::theme::nsh::ok)
                        } else {
                            ("Line to line", CHECK, t.ok, crate::theme::nsh::ok)
                        };
                    group = group
                        .child(pair(w, "Reference", format!("Ø{pilot:.2} {unit}")))
                        .child(pair(
                            w,
                            "Radial clearance",
                            format!("{clearance:+.2} {unit}"),
                        ))
                        .child(
                            row()
                                .px(px(5.))
                                .gap(px(5.))
                                .h(px(t.row_height))
                                .child(mark(ink, glyph))
                                .child(
                                    text(status)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_size(px(t.text_body))
                                        .text_color(text_ink),
                                ),
                        );
                }
            }
            group = group.child(
                fold(w, "inspector:blank", "Plate blank", id, blank)
                    .mt(px(4.))
                    .mb(px(3.)),
            );
            if !blank {
                return group;
            }
            for (title, v) in [
                ("Width", recipe.params["width"].as_f64()),
                ("Height", recipe.params["height"].as_f64()),
                (
                    "Thickness",
                    recipe.params["above"]
                        .as_f64()
                        .zip(recipe.params["below"].as_f64())
                        .map(|(a, b)| a + b),
                ),
            ] {
                if let Some(v) = v {
                    group = group.child(blank_row(w, d, id, title, v))
                }
            }
            group
        })
    })
}

fn slider(w: Window, key: String, value: f64) -> View {
    let t = w.colors();
    let width = signal(220_f32);
    let start = signal(None::<f32>);
    let preview = signal(value);
    let driver = key.clone();
    let track = view()
        .h(px(20.))
        .w_full()
        .relative()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0.max(1.)))
        .child(
            view()
                .absolute()
                .top(px(9.))
                .w_full()
                .h(px(2.))
                .bg(crate::theme::nsh::foreground),
        )
        .child(
            view()
                .absolute()
                .top(px(3.))
                .left(move || {
                    px(((preview.get() as f32 - 18.) / 8.).clamp(0., 1.) * (width.get() - 8.))
                })
                .w(px(8.))
                .h(px(14.))
                .bg(crate::theme::nsh::accent),
        )
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |e: &ResponderEvent| start.set(Some(e.page.x.0)))
        .on_responder_move(move |e: &ResponderEvent| {
            if let Some(x) = start.get_untracked() {
                preview.set(
                    ((value + f64::from((e.page.x.0 - x) / width.get_untracked()) * 8.) * 100.)
                        .round()
                        .clamp(1800., 2600.)
                        / 100.,
                )
            }
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            start.set(None);
            preview.set(value);
        })
        .on_responder_release(move |_: &ResponderEvent| {
            let next = preview.get_untracked();
            if start.get_untracked().is_some() && next != value {
                let _ = w.run(
                    "doc.set_parameter",
                    json!({"name":driver,"expr":next.to_string()}),
                );
            }
            start.set(None);
            preview.set(value);
        });
    col()
        .px(px(5.))
        .child(pane(w, "dimension:slider", track))
        .child(
            row()
                .justify_between()
                .child(
                    text("18")
                        .font_family("monospace")
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::dim),
                )
                .child(dynamic(move || {
                    if start.get().is_some() {
                        view().child(
                            text(format!("Ø{:.2}", preview.get()))
                                .text_color(crate::theme::nsh::foreground),
                        )
                    } else {
                        button(
                            w,
                            "dimension:try",
                            "Try 22.4",
                            "doc.set_parameter",
                            json!({"name":key,"expr":"22.4"}),
                        )
                        .px(px(0.))
                        .w(px(56.))
                        .h(px(22.))
                        .justify_center()
                        .bg(crate::theme::nsh::card)
                    }
                }))
                .child(
                    text("26.0")
                        .font_family("monospace")
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::dim),
                ),
        )
}

pub(super) fn annotation(w: Window) -> View {
    let theme = computed(move || {
        w.changed.get();
        w.read(|s| s.dark)
    });
    let t = w.colors();
    let outline = computed(move || {
        w.changed.get();
        w.read(|s| {
            let radius = s.comparison_bore()?.1 * 0.5;
            w.camera_rev.get();
            let d = s.session();
            let v = d.view();
            let z = *d.evaluated_parameters().get("thickness")? as f32 * 0.5;
            (0..=96)
                .map(|i| {
                    let (y, x) = (std::f32::consts::TAU * i as f32 / 96.).sin_cos();
                    v.camera()
                        .project(
                            cadio_viewer::Vec3::new(x * radius, y * radius, z),
                            v.viewport(),
                        )
                        .map(|p| p.screen)
                })
                .collect::<Option<Vec<_>>>()
        })
    });
    let points = computed(move || {
        w.changed.get();
        w.read(|s| {
            if !s.panels().measure {
                return None;
            }
            w.camera_rev.get();
            let d = s.session();
            let [a, b] = metrics::centres(s)?;
            let v = d.view();
            let project = |p: cadio_model::Point3| {
                v.camera()
                    .project(
                        cadio_viewer::Vec3::new(p.x as f32, p.y as f32, p.z as f32),
                        v.viewport(),
                    )
                    .map(|p| p.screen)
            };
            Some((
                project(a)?,
                project(b)?,
                format!("{:.2} {}", a.distance(b), d.unit().as_str()),
            ))
        })
    });
    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .w_full()
        .h_full()
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            canvas(move || {
                let t = crate::theme::tokens(theme.get());
                let mut p = Painter::new();
                if let Some(ring) = outline.get() {
                    p = p
                        .begin_path()
                        .line_dash(&[px(3.), px(3.)])
                        .line_width(1.2)
                        .stroke_color(color!(t, ink))
                        .move_to(ring[0].x, ring[0].y);
                    for pt in &ring[1..] {
                        p = p.line_to(pt.x, pt.y);
                    }
                    p = p.stroke();
                }
                if let Some((a, b, _)) = points.get() {
                    p = p
                        .begin_path()
                        .line_dash(&[px(4.), px(3.)])
                        .line_width(1.4)
                        .stroke_color(color!(t, ink))
                        .move_to(a.x, a.y)
                        .line_to(b.x, b.y)
                        .stroke()
                        .line_dash(&[]);
                    for pt in [a, b] {
                        p = p
                            .begin_path()
                            .arc(pt.x, pt.y, 3.8, 0., std::f32::consts::TAU)
                            .fill_color(color!(t, accent))
                            .fill()
                            .stroke();
                    }
                    p
                } else {
                    p
                }
            })
            .w_full()
            .h_full(),
        )
        .child(dynamic(move || {
            let Some((a, b, label)) = points.get() else {
                return view();
            };
            row()
                .absolute()
                .left(px((a.x + b.x) * 0.5 - 40.))
                .top(px((a.y + b.y) * 0.5 - 13.))
                .bg(crate::theme::nsh::accent)
                .px(px(9.))
                .h(px(26.))
                .child(
                    text(label)
                        .font_family("monospace")
                        .text_size(px(t.text_ui))
                        .text_color(crate::theme::nsh::accent_foreground),
                )
        }))
}
