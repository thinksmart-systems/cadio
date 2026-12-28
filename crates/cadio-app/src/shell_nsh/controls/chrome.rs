//! Document bar, host caption insets and file actions.
use super::*;

/// Prefer the root assembly namespace (e.g. `radial5`) or file stem when an assembly is loaded
/// and `session.name()` still reflects the first placed part definition (`crankcase_half`).
pub(in crate::shell_nsh) fn display_document_name(session: &crate::session::Session) -> String {
    let raw = session.name();
    let mut asm_prefix: Option<&str> = None;
    let mut multi_prefix = false;
    for feature in session.features() {
        if feature.occurrence().is_none() {
            continue;
        }
        let Some((prefix, _)) = feature.id.split_once('/') else {
            continue;
        };
        if prefix.is_empty() {
            continue;
        }
        match asm_prefix {
            None => asm_prefix = Some(prefix),
            Some(existing) if existing == prefix => {}
            Some(_) => {
                multi_prefix = true;
                break;
            }
        }
    }
    if !multi_prefix
        && let Some(prefix) = asm_prefix
        && prefix != raw
    {
        return prefix.to_owned();
    }
    if let Some(stem) = session
        .path()
        .and_then(|p| std::path::Path::new(p).file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        && (raw.is_empty()
            || raw == "Untitled"
            || session
                .features()
                .iter()
                .any(|f| f.id.starts_with(&format!("{raw}/"))))
    {
        return stem.to_owned();
    }
    raw.to_owned()
}

pub(super) fn app_bar(w: Window) -> View {
    provide_context(hover_warmup::HoverGroup::new());
    let t = w.colors();
    let tabs = computed(move || {
        w.changed.get();
        w.read(|s| s.tabs().tabs)
    });
    let compact = w.read(|s| s.window_width < 1050.);
    let insets = nsh_core::element::desktop::title_bar();
    let home = w.read(|s| s.start && !s.recovery_offered());
    if home {
        let auto = w.read(|s| s.follow_system);
        let dark = w.read(|s| s.dark);
        let system = workspace::action(
            w,
            "workspace:system",
            if auto { "✓   System" } else { "System" },
            auto,
        )
        .h(px(30.))
        .w(px(90.))
        .px(px(8.))
        .tooltip(tooltip_text(t, "Follow system appearance".into()));
        let toggle = button(
            w,
            "appbar:theme",
            if dark {
                "Light appearance"
            } else {
                "Dark appearance"
            },
            "ui.toggle_theme",
            json!({}),
        )
        .h(px(30.))
        .w(px(34.))
        .justify_center()
        .bg(move || {
            if auto {
                crate::theme::nsh::card()
            } else {
                crate::theme::nsh::secondary()
            }
        });
        return row()
            .w_full()
            .h(px(66.))
            .flex_shrink_0()
            .window_drag(true)
            .pr(px(28. + insets.right.0))
            .bg(crate::theme::nsh::card)
            .child(view().flex_1().h_full().window_drag(true))
            .child(
                row()
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(system)
                    .child(view().h(px(30.)).w(px(1.)).bg(crate::theme::nsh::border))
                    .child(toggle),
            );
    }
    let bar = row()
        .w_full()
        .h(px(t.app_bar_height))
        .flex_shrink_0()
        .gap(px(if compact { 2. } else { t.gap }))
        .pl(px(10. + insets.left.0))
        .pr(px(6. + insets.right.0))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card)
        .child(dynamic(move || {
            let (fallback_name, dirty) = tabs
                .get()
                .into_iter()
                .find(|tab| tab.active)
                .or_else(|| tabs.get().into_iter().next())
                .map(|tab| (tab.name, tab.dirty))
                .unwrap_or_else(|| ("Untitled".to_owned(), false));
            let name = w.read(|s| {
                let display = display_document_name(s.session());
                if display.is_empty() {
                    fallback_name
                } else {
                    display
                }
            });
            focus_document_switcher(w, name, dirty, compact)
        }))
        .child(view().flex_1().min_w_0().window_drag(true).h_full());
    let commands_btn = focus_commands_button(w);
    let export_btn = focus_export_button(w);
    let theme_btn = focus_theme_button(w);
    let vdiv = || view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border);
    let mut cluster = row().gap(px(3.)).flex_shrink_0().window_drag(false);
    if w.read(|s| s.window_width >= 760.) {
        cluster = cluster
            .child(super::super::focus_panels::parts_toggle(w))
            .child(super::super::focus_panels::history_toggle(w))
            .child(super::super::focus::parameters_toggle(w))
            .child(super::super::focus_dock::code_toggle(w))
            .child(view().px(px(4.)).child(vdiv()))
            .child(export_btn)
            .child(super::super::share::trigger(w))
            .child(view().px(px(4.)).child(vdiv()))
            .child(commands_btn)
            .child(theme_btn);
    } else {
        cluster = cluster
            .child(super::super::focus_panels::parts_toggle(w))
            .child(super::super::focus_panels::history_toggle(w))
            .child(super::super::focus::parameters_toggle(w))
            .child(super::super::focus_dock::code_toggle(w))
            .child(commands_btn)
            .child(theme_btn);
    }
    bar.child(cluster)
}

fn focus_document_switcher(w: Window, name: String, dirty: bool, compact: bool) -> View {
    let t = w.colors();
    let label = format!("{name}{}", if dirty { " •" } else { "" });
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.appbar:switcher",
        label.clone(),
        move || w.run("ui.switcher", json!({})),
    ));
    let body = row()
        .h(px(26.))
        .px(px(6.))
        .gap(px(5.))
        .max_w(px(if compact { 120. } else { 210. }))
        .overflow_hidden()
        .window_drag(false)
        .cursor(Cursor::Pointer)
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .child(
            text(label)
                .truncate()
                .min_w_0()
                .text_size(px(crate::theme::type_scale::PANEL_TITLE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::foreground),
        )
        .child(super::super::focus::focus_icon(
            crate::icons::FocusIcon::ChevronDown,
            t.muted,
            12.,
        ));
    named(
        w,
        "appbar:switcher".into(),
        Some("ui.switcher".into()),
        Some(json!({})),
        parts.bind_trigger(body),
    )
}

fn focus_commands_button(w: Window) -> View {
    let t = w.colors();
    let shortcut = if nsh_core::element::apple_keys() {
        "⌘K"
    } else {
        "Ctrl+K"
    };
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.appbar:palette",
        "Commands",
        move || w.run("ui.palette", json!({})),
    ));
    let body = row()
        .h(px(26.))
        .px(px(8.))
        .gap(px(8.))
        .flex_shrink_0()
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::muted)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .cursor(Cursor::Pointer)
        .child(
            text("Commands")
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        )
        .child(
            text(shortcut)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    named(
        w,
        "appbar:palette".into(),
        Some("ui.palette".into()),
        Some(json!({})),
        parts.bind_trigger(body),
    )
}

fn focus_export_button(w: Window) -> View {
    let t = w.colors();
    let open = computed(move || {
        w.changed.get();
        w.read(|s| s.ribbon_menu == Some(crate::ribbon::RibbonMenu::Export))
    });
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.appbar:topbar_export",
        "Export",
        move || {
            w.workbench_event(|s| {
                s.toggle_ribbon_menu(crate::ribbon::RibbonMenu::Export);
                Ok(())
            });
            Ok(())
        },
    ));
    let body = row()
        .h(px(26.))
        .px(px(9.))
        .justify_center()
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(move || {
            if open.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if open.get() {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .child(
            text("Export")
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if open.get() {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    named(
        w,
        "appbar:topbar_export".into(),
        Some("system.press".into()),
        Some(json!({"name": "appbar:topbar_export"})),
        parts.bind_trigger(body),
    )
}

fn focus_theme_button(w: Window) -> View {
    let t = w.colors();
    let dark = w.read(|s| s.dark);
    let icon = if dark {
        crate::icons::FocusIcon::Sun
    } else {
        crate::icons::FocusIcon::Moon
    };
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.appbar:theme",
        "Theme",
        move || w.run("ui.toggle_theme", json!({})),
    ));
    let body = row()
        .h(px(26.))
        .w(px(26.))
        .justify_center()
        .flex_shrink_0()
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .cursor(Cursor::Pointer)
        .child(super::super::focus::focus_icon(icon, t.dim, 14.));
    named(
        w,
        "appbar:theme".into(),
        Some("ui.toggle_theme".into()),
        Some(json!({})),
        parts.bind_trigger(body),
    )
}

pub(super) fn wordmark(w: Window, width: f32) -> View {
    let t = w.colors();
    pane(w, "appbar:brand", {
        let ink = t.app_bar_ink;
        let svg_text = include_str!("../../../assets/wordmark.svg").replace(
            "currentColor",
            &format!(
                "rgb({},{},{})",
                (ink.r * 255.).round() as u8,
                (ink.g * 255.).round() as u8,
                (ink.b * 255.).round() as u8
            ),
        );
        view().w(px(width)).h(px(width * 28. / 139.)).child(
            svg(nsh_core::element::ImageSrc::svg_markup(&svg_text))
                .w_full()
                .h_full(),
        )
    })
}
