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
    let tab_space = signal(480_f32);
    let geometry = ribbon::ScrollGeometry::default();
    let sampled = geometry.clone();
    let compact = w.read(|s| s.window_width < 1050.);
    let insets = nsh_core::element::desktop::title_bar();
    let home = w.read(|s| s.start && !s.recovery_offered());
    let multiple = w.read(|s| s.tabs().tabs.len() > 1);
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
    let focus_mode = w.read(Workbench::focus_mode);
    let mut bar = row()
        .w_full()
        .h(px(t.app_bar_height))
        .flex_shrink_0()
        .gap(px(if compact { 2. } else { t.gap }))
        .pl(px(if focus_mode { 10. } else { 6. } + insets.left.0))
        .pr(px(6. + insets.right.0))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card);
    if !focus_mode {
        bar = bar
            .child(
                row()
                    .px(px(8.))
                    .style_when(compact, |v| v.hidden())
                    .flex_shrink_0()
                    .child(wordmark(w, 92.)),
            )
            .child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border));
    }
    let theme = || button(w, "appbar:theme", "Theme", "ui.toggle_theme", json!({}));
    // Keep the workspaces anchored as tabs open, until the documents need
    // the space. The left group includes the host caption inset and wordmark.
    let tab_room = w.read(|s| s.window_width * 0.5) - 245. - insets.left.0;
    let centered =
        !compact && (!multiple || tab_room >= 166. + 76. * w.read(|s| s.tabs().tabs.len()) as f32);
    if multiple && !focus_mode {
        bar = bar.child(
            scroll()
                .horizontal()
                .flex_1()
                .min_w(px(0.))
                .style_when(centered, |v| v.max_w(px(tab_room)))
                .h(px(24.))
                .test_id("appbar:tab_scroll")
                .on_layout(move |b: &Bounds<Points>| tab_space.set(b.size.width.0))
                .on_scroll(move |e: &ScrollEvent| geometry.scroll(w, e.offset.x.0))
                .child(dynamic(move || {
                    provide_context(sampled.clone());
                    let tabs = tabs.get();
                    let cap = match tabs.len() {
                        1..=3 => 168.,
                        4..=5 => 136.,
                        count => (720. / count.max(1) as f32).clamp(52., 108.),
                    };
                    let available = (tab_space.get() - 134.) / tabs.len().max(1) as f32;
                    let cap = cap.min(available.max(52.));
                    let mut list = row().gap(px(4.)).h(px(24.));
                    for tab in tabs {
                        list = list.child(document_tab(w, tab, cap));
                    }
                    list.child(button(w, "appbar:new_tab", "New", "ui.new_tab", json!({})))
                        .child(button(
                            w,
                            "appbar:switcher",
                            "Documents",
                            "ui.switcher",
                            json!({}),
                        ))
                        .child(super::super::design::open(w))
                })),
        );
    } else {
        bar = bar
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
                if focus_mode {
                    focus_document_switcher(w, name, dirty, compact)
                } else {
                    button(
                        w,
                        "appbar:switcher",
                        format!("{}{}   ⌄", name, if dirty { " •" } else { "" }),
                        "ui.switcher",
                        json!({}),
                    )
                    .max_w(px(if compact { 115. } else { 205. }))
                    .overflow_hidden()
                }
            }))
            .child(view().flex_1().min_w_0().window_drag(true).h_full());
    }
    if focus_mode {
        let focus_switch = super::super::focus::mode_switch(w, false);
        let focus_centered = centered && w.read(|s| s.window_width >= 1180.);
        if focus_centered {
            bar = bar.child(
                view()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(px(0.))
                    .h(px(t.app_bar_height))
                    .z_index(2)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .pointer_events(nsh_core::PointerEvents::BoxNone)
                    .child(
                        focus_switch
                            .pointer_events(nsh_core::PointerEvents::Auto)
                            .window_drag(false),
                    ),
            );
        } else {
            bar = bar
                .child(focus_switch)
                .child(view().flex_1().min_w_0().window_drag(true).h_full());
        }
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
        return bar.child(cluster);
    }
    let mode = workspace::modes(w);
    if centered {
        if multiple {
            bar = bar.child(view().flex_1().min_w_0().window_drag(true).h_full());
        }
        bar = bar.child(
            view()
                .absolute()
                .top(px(0.))
                .left(move || px(w.read(|s| s.window_width) * 0.5 - 97.5))
                .child(mode),
        );
    } else {
        bar = bar.child(mode);
        if !multiple {
            bar = bar.child(view().flex_1().min_w_0().window_drag(true).h_full());
        }
    }
    bar = bar
        .child(super::super::focus::mode_switch(w, true))
        .child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border));
    let show_top_bar_share = w.read(|s| s.window_width >= 760.);
    if show_top_bar_share {
        bar = bar
            .child(ribbon::menu_button(
                w,
                crate::ribbon::RibbonMenu::Export,
                "appbar:topbar_export",
                "Export ▾",
            ))
            .child(
                view()
                    .h(px(16.))
                    .child(ely_nsh_base::divider().variant(ely_nsh_base::DividerVariant::Vertical)),
            )
            .child(super::super::share::trigger(w));
    }
    bar.child(button(
        w,
        "appbar:palette",
        "Commands",
        "ui.palette",
        json!({}),
    ))
    .child(button(
        w,
        "appbar:agent",
        "⌖   Agent",
        "ui.toggle_agent",
        json!({}),
    ))
    .child(workspace::action(
        w,
        "workspace:system",
        "Auto",
        w.read(|s| s.follow_system),
    ))
    .child(theme())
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

#[allow(dead_code)]
pub(super) fn file_tools(w: Window) -> View {
    let show_top_bar_share = w.read(|s| s.window_width >= 760.);
    let tools = row()
        .child(button(w, "appbar:open", "Open…", "ui.picker", json!({})))
        .child(button(w, "appbar:save", "Save", "doc.save", json!({})))
        .child(ribbon::menu_button(
            w,
            crate::ribbon::RibbonMenu::Export,
            "appbar:export",
            "Export ▾",
        ));
    if !show_top_bar_share {
        tools.child(super::super::share::trigger(w))
    } else {
        tools
    }
}

fn document_tab(w: Window, tab: crate::session::builtin::TabSummaryInfo, cap: f32) -> View {
    let t = w.colors();
    let active = tab.active;
    let index = tab.index;
    let display_name = if active {
        w.read(|s| display_document_name(s.session()))
    } else {
        tab.name
    };
    let label = if tab.dirty {
        format!("{display_name}*")
    } else {
        display_name
    };
    let name = format!("appbar:tab:{index}");
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label.clone(),
        move || w.run("ui.switch_tab", json!({"index":index})),
    ));
    let mut title = row()
        .gap(px(5.))
        .h(px(22.))
        .min_w(px(28.))
        .max_w(px(cap - 21.))
        .pl(px(if active { 6. } else { 8. }))
        .pr(px(4.))
        .overflow_hidden()
        .tooltip(tooltip_text(t, tab.title));
    if active {
        title = title.child(
            view()
                .w(px(2.))
                .h(px(10.))
                .rounded(px(1.))
                .bg(crate::theme::nsh::accent)
                .flex_shrink_0(),
        );
    }
    title = title.child(
        text(label)
            .text_size(px(t.text_caption))
            .truncate()
            .text_color(move || {
                if active {
                    crate::theme::nsh::foreground()
                } else {
                    crate::theme::nsh::dim()
                }
            }),
    );
    row()
        .min_w(px(52.))
        .h(px(24.))
        .flex_shrink_0()
        .rounded(px(t.radius_control))
        .border(px(1.))
        .border_color(move || {
            if active {
                crate::theme::nsh::border()
            } else {
                crate::theme::nsh::card()
            }
        })
        .bg(move || {
            if active {
                crate::theme::nsh::secondary()
            } else {
                crate::theme::nsh::card()
            }
        })
        .child(named(
            w,
            name,
            Some("ui.switch_tab".into()),
            Some(json!({"index":index})),
            parts.bind_trigger(title),
        ))
        .child(
            button(
                w,
                format!("appbar:tab:close:{index}"),
                "Close tab",
                "ui.close_tab",
                json!({"index":index}),
            )
            .mr(px(3.))
            .bg(move || {
                if active {
                    crate::theme::nsh::secondary()
                } else {
                    crate::theme::nsh::card()
                }
            }),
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
