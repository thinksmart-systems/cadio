//! Wave 26 Stage P2 integration tests:
//! 1. App Bar `Search commands…` (`Ctrl+K`) capsule (`appbar:palette`) layout & `ui.palette` trigger.
//! 2. Registry-driven Rich CAD Tooltips (`tooltip:card`) on enabled/disabled Ribbon & App Bar controls + unhover clear.
//! 3. View & Inspect zero horizontal overflow at `1280x720`, contextual `Sketch` & `Drawing` tabs, and `Export ▾` / `Boolean ▾` dropdowns.
//! 4. Automated Dark + Light Icon Contact Sheet PNG rasterizing every `CadioIcon` at 24px and 16px in both themes.

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, point, px, size};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_app::shell::icons::{CadioIcon, IconStyle, rasterize_icon};
use cadio_app::theme;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w26p2-{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    scale: f32,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::with_dark_and_recovery(true, false, window, cx)
    });
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(scale)));
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let res = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|err| err.to_json())
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    res
}

fn press(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    name: &str,
) -> Result<Value, Value> {
    call(cx, view, "system.press", json!({ "name": name }))
}

fn snapshot(cx: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    cx.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(all: &[HandleInfo], name: &str) -> HandleInfo {
    all.iter()
        .find(|h| h.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(all: &[HandleInfo], name: &str) -> bool {
    all.iter().any(|h| h.name == name)
}

fn click_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) {
    let all = snapshot(cx);
    let target = find_handle(&all, name);
    let pt = point(
        px(target.x + target.width * 0.5),
        px(target.y + target.height * 0.5),
    );
    let mods = Modifiers::default();
    cx.simulate_mouse_down(pt, MouseButton::Left, mods);
    cx.simulate_mouse_up(pt, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
}

fn hover_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) -> HandleInfo {
    let all = snapshot(cx);
    let target = find_handle(&all, name);
    let pt = point(
        px(target.x + target.width * 0.5),
        px(target.y + target.height * 0.5),
    );
    cx.simulate_mouse_move(pt, None, Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    target
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    let eps = 0.5;
    a.x + eps < b.x + b.width
        && b.x + eps < a.x + a.width
        && a.y + eps < b.y + b.height
        && b.y + eps < a.y + a.height
}

fn assert_ribbon_no_overflow(all: &[HandleInfo], width: f32, label: &str) {
    let viewport = all
        .iter()
        .find(|h| h.name == "viewport")
        .or_else(|| all.iter().find(|h| h.name == "sketch:add"))
        .or_else(|| all.iter().find(|h| h.name == "drawing:view"))
        .cloned()
        .expect("missing center pane handle");
    assert!(
        (viewport.y - 136.0).abs() <= 0.5,
        "[{label}] expected top chrome 136.0 -> got {}",
        viewport.y
    );

    let items: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| {
            h.name.starts_with("ribbon:tab:")
                || h.name.starts_with("ribbon:section:")
                || h.name.starts_with("toolbar:")
        })
        .collect();
    assert!(!items.is_empty(), "[{label}] ribbon has no items");

    for h in &items {
        assert!(
            h.width > 0.0 && h.height > 0.0,
            "[{label}] zero-sized ribbon item `{}`: {h:?}",
            h.name
        );
        assert!(
            h.x >= 0.0 && h.x + h.width <= width + 0.5,
            "[{label}] horizontal overflow on `{}` (win_w={width}): {h:?}",
            h.name
        );
        assert!(
            h.y >= 32.0 - 0.5 && h.y + h.height <= viewport.y + 0.5,
            "[{label}] vertical overflow on `{}` (viewport.y={}): {h:?}",
            h.name,
            viewport.y
        );
    }

    let toolbar_items: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| h.name.starts_with("toolbar:"))
        .collect();
    for (i, a) in toolbar_items.iter().enumerate() {
        for b in toolbar_items.iter().skip(i + 1) {
            assert!(
                !boxes_overlap(a, b),
                "[{label}] overlapping toolbar items `{}` and `{}`: {a:?} vs {b:?}",
                a.name,
                b.name
            );
        }
    }
}

#[gpui_kit::test]
fn appbar_search_capsule_layout_and_palette_trigger(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx, 1280.0, 720.0, 1.0);
    let all = snapshot(cx);

    let palette = find_handle(&all, "appbar:palette");
    let theme_btn = find_handle(&all, "appbar:theme");
    let tab0 = find_handle(&all, "appbar:tab:0");
    let close0 = find_handle(&all, "appbar:tab:close:0");
    let new_tab = find_handle(&all, "appbar:new_tab");

    assert!(
        !has_handle(&all, "appbar:source"),
        "appbar:source presence badge must be removed from App Bar"
    );
    assert_eq!(palette.command.as_deref(), Some("ui.palette"));
    assert!(palette.enabled, "appbar:palette must be enabled");
    assert!(
        palette.width >= 110.0,
        "Search commands… capsule should be wider than bare icon: {palette:?}"
    );
    assert!(
        palette.y >= 0.0 && palette.y + palette.height <= 32.5,
        "Search capsule must stay inside 32px App Bar: {palette:?}"
    );
    assert!(
        palette.x + palette.width <= 1280.5,
        "Search capsule must not overflow 1280px window: {palette:?}"
    );

    for other in [&tab0, &close0, &new_tab, &theme_btn] {
        assert!(
            !boxes_overlap(&palette, other),
            "appbar:palette must not overlap `{}`: {palette:?} vs {other:?}",
            other.name
        );
    }

    // Left-to-right ordering on App Bar: tab0 -> close0 -> new_tab -> theme -> palette
    assert!(tab0.x + tab0.width <= close0.x + 0.5);
    assert!(close0.x + close0.width < new_tab.x);
    assert!(new_tab.x + new_tab.width < theme_btn.x);
    assert!(theme_btn.x + theme_btn.width < palette.x);

    // Clicking the capsule opens the Command Palette (`picker`).
    click_handle(cx, "appbar:palette");
    assert!(
        has_handle(&snapshot(cx), "picker"),
        "clicking appbar:palette must open command palette"
    );
    call(cx, &view, "ui.escape", json!({})).expect("close palette");
    assert!(!has_handle(&snapshot(cx), "picker"));
}

#[gpui_kit::test]
fn rich_cad_tooltips_show_metadata_disabled_reason_and_clear_on_unhover(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx, 1280.0, 720.0, 1.0);

    // 1. Hover enabled Ribbon Hero tile (`toolbar:doc.create_body`).
    let body_tile = hover_handle(cx, "toolbar:doc.create_body");
    let snap = snapshot(cx);
    let card = find_handle(&snap, "tooltip:card");
    assert!(
        card.x >= 0.0
            && card.x + card.width <= 1280.5
            && card.y >= body_tile.y + body_tile.height
            && card.y + card.height <= 720.5,
        "tooltip:card must anchor cleanly below hovered tile and clamp inside 1280x720: {card:?}"
    );
    let tip = cx
        .update(|_, cx| view.read(cx).hovered_tooltip().cloned())
        .expect("hovered_tip populated");
    assert_eq!(tip.title, "Box");
    assert!(!tip.summary.is_empty(), "summary must be populated");
    assert!(
        tip.disabled_reason.is_none(),
        "enabled tile must have no disabled_reason: {tip:?}"
    );

    // 2. Hover App Bar search capsule (`appbar:palette`) -> shows Ctrl+K shortcut and clamps inside window right edge.
    let _ = hover_handle(cx, "appbar:palette");
    let snap = snapshot(cx);
    let card = find_handle(&snap, "tooltip:card");
    assert!(
        card.x + card.width <= 1280.5,
        "right-edge tooltip must clamp within 1280px window: {card:?}"
    );
    let tip = cx
        .update(|_, cx| view.read(cx).hovered_tooltip().cloned())
        .expect("appbar:palette tooltip");
    assert_eq!(tip.shortcut.as_deref(), Some("Ctrl+K"));
    assert!(tip.disabled_reason.is_none());

    // 3. Hover disabled Ribbon tile (`toolbar:doc.delete_features` on empty doc) -> shows unavailable reason.
    let _ = hover_handle(cx, "toolbar:doc.delete_features");
    assert!(has_handle(&snapshot(cx), "tooltip:card"));
    let tip = cx
        .update(|_, cx| view.read(cx).hovered_tooltip().cloned())
        .expect("disabled tile tooltip");
    assert_eq!(tip.title, "Delete");
    assert!(
        tip.disabled_reason
            .as_deref()
            .is_some_and(|r| r.contains("select")),
        "disabled tile must carry concrete unavailable reason: {tip:?}"
    );

    // 4. Hover disabled App Bar button (`appbar:undo` on empty doc) -> shows undo unavailable reason.
    let _ = hover_handle(cx, "appbar:undo");
    assert!(has_handle(&snapshot(cx), "tooltip:card"));
    let tip = cx
        .update(|_, cx| view.read(cx).hovered_tooltip().cloned())
        .expect("appbar:undo tooltip");
    assert_eq!(tip.shortcut.as_deref(), Some("Ctrl+Z"));
    assert_eq!(tip.disabled_reason.as_deref(), Some("nothing to undo"));

    // 5. Hover SplitHero caret (`toolbar:dropdown:boolean`) and Export button (`appbar:export`).
    let _ = hover_handle(cx, "toolbar:dropdown:boolean");
    assert!(has_handle(&snapshot(cx), "tooltip:card"));
    let _ = hover_handle(cx, "appbar:export");
    assert!(has_handle(&snapshot(cx), "tooltip:card"));

    // 6. Move pointer off controls into viewport -> tooltip clears cleanly.
    cx.simulate_mouse_move(point(px(400.0), px(400.0)), None, Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        cx.update(|_, cx| view.read(cx).hovered_tooltip().is_none()),
        "hovered_tip must clear on unhover"
    );
    assert!(
        !has_handle(&snapshot(cx), "tooltip:card"),
        "tooltip:card must disappear on unhover"
    );
}

#[gpui_kit::test]
fn view_inspect_contextual_tabs_and_dropdowns_1280x720(cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("ribbon");
    let (view, cx) = open_window(cx, 1280.0, 720.0, 1.0);

    // Zero horizontal overflow across Model, View, Inspect at 1280x720.
    for tab in ["Model", "View", "Inspect"] {
        call(cx, &view, "ui.tab", json!({ "tab": tab })).expect("switch tab");
        assert_ribbon_no_overflow(&snapshot(cx), 1280.0, tab);
    }

    // Export dropdown popover
    click_handle(cx, "appbar:export");
    assert!(has_handle(&snapshot(cx), "ribbon:menu:export"));
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create body");
    let doc_path = tmp.path("export_check.cadio");
    call(
        cx,
        &view,
        "doc.save",
        json!({ "path": doc_path.display().to_string() }),
    )
    .expect("save doc");
    click_handle(cx, "appbar:export");
    click_handle(cx, "toolbar:doc.export_step");
    assert!(!has_handle(&snapshot(cx), "ribbon:menu:export"));
    assert!(doc_path.with_extension("step").exists());

    // Boolean dropdown popover (switch back to Model tab first)
    call(cx, &view, "ui.tab", json!({ "tab": "Model" })).expect("Model tab");
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({ "points": [[2.0, 2.0], [12.0, 2.0], [12.0, 12.0], [2.0, 12.0]], "below": 2.0, "above": 8.0 }),
    )
    .expect("second body");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("sel f1");
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("sel f2");
    click_handle(cx, "toolbar:dropdown:boolean");
    assert!(has_handle(&snapshot(cx), "ribbon:menu:boolean"));
    click_handle(cx, "toolbar:doc.combine_union");
    assert!(!has_handle(&snapshot(cx), "ribbon:menu:boolean"));

    // Contextual Sketch tab
    call(cx, &view, "ui.tab", json!({ "tab": "View" })).expect("View tab");
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("enter sketch");
    let sketch_snap = snapshot(cx);
    assert!(has_handle(&sketch_snap, "ribbon:tab:Sketch"));
    assert_ribbon_no_overflow(&sketch_snap, 1280.0, "Sketch");
    press(cx, &view, "toolbar:sketch.cancel").expect("cancel sketch");
    assert!(!has_handle(&snapshot(cx), "ribbon:tab:Sketch"));

    // Contextual Drawing tab
    press(cx, &view, "toolbar:ui.drawing_view").expect("open drawing");
    let draw_snap = snapshot(cx);
    assert!(has_handle(&draw_snap, "ribbon:tab:Drawing"));
    assert!(has_handle(&draw_snap, "drawing:view"));
    press(cx, &view, "toolbar:drawing.close").expect("close drawing");
    assert!(!has_handle(&snapshot(cx), "ribbon:tab:Drawing"));
}

fn rgba_u8(c: gpui_kit::Rgba) -> [u8; 4] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn composite_bgra_over_tile(
    sheet: &mut RgbaImage,
    dst_x: u32,
    dst_y: u32,
    tile_bg: [u8; 4],
    src_w: u32,
    src_h: u32,
    bgra_bytes: &[u8],
) -> (usize, u8) {
    let mut non_empty = 0usize;
    let mut max_contrast = 0u8;
    for py in 0..src_h {
        for px in 0..src_w {
            let idx = ((py * src_w + px) * 4) as usize;
            let b = bgra_bytes[idx];
            let g = bgra_bytes[idx + 1];
            let r = bgra_bytes[idx + 2];
            let a = bgra_bytes[idx + 3];
            if a >= 128 {
                non_empty += 1;
            }
            let alpha = a as f32 / 255.0;
            // RenderImage uses premultiplied alpha BGRA; blend cleanly over tile_bg.
            let blend = |fg: u8, bg: u8| -> u8 {
                let fg_f = (fg as f32).min(a as f32);
                (fg_f + (bg as f32) * (1.0 - alpha))
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            let out_r = blend(r, tile_bg[0]);
            let out_g = blend(g, tile_bg[1]);
            let out_b = blend(b, tile_bg[2]);
            let delta = out_r
                .abs_diff(tile_bg[0])
                .max(out_g.abs_diff(tile_bg[1]))
                .max(out_b.abs_diff(tile_bg[2]));
            if delta > max_contrast {
                max_contrast = delta;
            }
            sheet.put_pixel(dst_x + px, dst_y + py, Rgba([out_r, out_g, out_b, 255]));
        }
    }
    (non_empty, max_contrast)
}

#[test]
fn dark_and_light_icon_contact_sheet_png() {
    let dark_tokens = theme::tokens(true);
    let light_tokens = theme::tokens(false);

    let cols = 12u32;
    let rows = (CadioIcon::ALL.len() as u32).div_ceil(cols);
    // Cell layout: Dark tile (48px @2x + gap + 32px @2x) | Light tile (48px @2x + gap + 32px @2x)
    let pad = 8u32;
    let half_w = pad + 48 + 8 + 32 + pad; // 104 px per theme half
    let cell_w = half_w * 2 + 2; // 210 px per icon cell
    let cell_h = pad + 48 + pad; // 64 px per row
    let sheet_w = cols * cell_w + pad * 2;
    let sheet_h = rows * cell_h + pad * 2;

    let sheet_bg = rgba_u8(dark_tokens.viewport);
    let mut sheet = RgbaImage::from_pixel(sheet_w, sheet_h, Rgba(sheet_bg));
    let dark_card = rgba_u8(dark_tokens.card);
    let light_card = rgba_u8(light_tokens.card);

    for (idx, &icon) in CadioIcon::ALL.iter().enumerate() {
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let cell_x = pad + col * cell_w;
        let cell_y = pad + row * cell_h;

        // Paint Dark and Light tile backgrounds
        for y in cell_y..(cell_y + cell_h - 2) {
            for x in cell_x..(cell_x + half_w) {
                sheet.put_pixel(x, y, Rgba(dark_card));
            }
            for x in (cell_x + half_w)..(cell_x + half_w * 2) {
                sheet.put_pixel(x, y, Rgba(light_card));
            }
        }

        for (dark, tokens, tile_bg, base_x) in [
            (true, &dark_tokens, dark_card, cell_x),
            (false, &light_tokens, light_card, cell_x + half_w),
        ] {
            for (size_px, offset_x, offset_y) in
                [(24.0_f32, pad, pad), (16.0_f32, pad + 48 + 8, pad + 8)]
            {
                let target_px = (size_px * 2.0) as u32;
                let image =
                    rasterize_icon(icon, size_px, dark, false, tokens).unwrap_or_else(|| {
                        panic!("{icon:?} failed rasterize dark={dark} size={size_px}")
                    });
                let bytes = image
                    .as_bytes(0)
                    .unwrap_or_else(|| panic!("{icon:?} missing bytes"));

                let (non_empty, max_contrast) = composite_bgra_over_tile(
                    &mut sheet,
                    base_x + offset_x,
                    cell_y + offset_y,
                    tile_bg,
                    target_px,
                    target_px,
                    bytes,
                );
                assert!(
                    non_empty >= 12,
                    "{icon:?} dark={dark} size={size_px} rendered too sparse ({non_empty} px)"
                );
                assert!(
                    max_contrast >= 40,
                    "{icon:?} dark={dark} size={size_px} contrast against card too low ({max_contrast})"
                );

                if icon.style() == IconStyle::Semantic {
                    let mut distinct_rgb = BTreeSet::new();
                    for &[b, g, r, a] in bytes.as_chunks::<4>().0 {
                        if a >= 200 {
                            distinct_rgb.insert((r, g, b));
                        }
                    }
                    assert!(
                        distinct_rgb.len() > 1,
                        "{icon:?} semantic icon must have >1 visible RGB tone at dark={dark} size={size_px}"
                    );
                }
            }
        }
    }

    let out_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&out_dir).expect("create contact sheet dir");
    let out_path = out_dir.join("wave26_icon_contact_sheet.png");
    sheet
        .save(&out_path)
        .unwrap_or_else(|err| panic!("save contact sheet to {}: {err}", out_path.display()));
    assert!(out_path.exists());

    let decoded = image::open(&out_path).expect("contact sheet PNG must decode cleanly");
    assert_eq!(decoded.width(), sheet_w);
    assert_eq!(decoded.height(), sheet_h);
    println!("CONTACT_SHEET_PATH={}", out_path.display());
}
