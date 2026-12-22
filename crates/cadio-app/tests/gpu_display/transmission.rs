use std::collections::BTreeMap;

use cadio_app::agent::{Host, Request, Response};
use cadio_app::gpu::{MaterialPreset as GpuPreset, Renderer, capture_styled};
use cadio_app::session::{CaptureStyle, DisplayStyle};
use cadio_viewer::{CameraState, NamedView, RenderMode, Viewport};
use serde_json::{Value, json};

fn call(host: &mut Host, id: &str, params: Value) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    })
}

fn create_placed_box(
    host: &mut Host,
    name: &str,
    size: [f64; 3],
    pos: [f64; 3],
    material: &str,
) -> String {
    let body = call(
        host,
        "doc.create_body",
        json!({ "name": name, "width": size[0], "height": size[1], "below": size[2], "above": size[2] }),
    );
    assert!(body.ok, "{body:?}");
    let id = body
        .result
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str)
        .expect("body id")
        .to_owned();
    let placed = call(
        host,
        "doc.place",
        json!({ "id": id, "x": pos[0], "y": pos[1], "z": pos[2] }),
    );
    assert!(placed.ok, "{placed:?}");
    let styled = call(
        host,
        "view.material",
        json!({ "entity": id, "material": material }),
    );
    assert!(styled.ok, "set material {material} failed: {styled:?}");
    id
}

#[test]
fn interactive_opaque_scene_skips_transmission_pass_with_zero_overhead() {
    let mut host = Host::new();
    let box_id = create_placed_box(
        &mut host,
        "plate",
        [30.0, 24.0, 4.0],
        [0.0, 0.0, 0.0],
        "aluminum",
    );
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 50.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let matrix = camera.view_projection(viewport).expect("projection");

    let renderer = Renderer::new_culling(96, 72).expect("GPU device available");
    renderer.set_camera(&camera);
    let mesh = renderer.upload(&scene, &camera, viewport);

    // Opaque scene must stay on the single-pass fast path (0 transmission passes).
    renderer.apply_entity_materials(&scene, host.session().entity_materials());
    let _ = renderer.render(&mesh, matrix);
    assert_eq!(
        renderer.transmission_passes(),
        0,
        "opaque scene must skip 2-pass transmission"
    );

    // Switching material dynamically to glass (without re-uploading Mesh) activates 2-pass transmission.
    let mut overrides = BTreeMap::new();
    overrides.insert(box_id.clone(), "glass".to_owned());
    renderer.apply_entity_materials(&scene, &overrides);
    let _ = renderer.render(&mesh, matrix);
    assert_eq!(
        renderer.transmission_passes(),
        1,
        "transmissive entity should trigger 2-pass transmission"
    );

    // Switching back to opaque returns immediately to the zero-overhead fast path.
    overrides.insert(box_id, "slate".to_owned());
    renderer.apply_entity_materials(&scene, &overrides);
    let _ = renderer.render(&mesh, matrix);
    assert_eq!(
        renderer.transmission_passes(),
        1,
        "returning to opaque must skip transmission pass again"
    );
}

#[test]
fn interactive_two_pass_transmission_transmits_refraction_and_tints_cleanly() {
    let render_panel_center_rgb = |panel_mat: &str| -> [f64; 3] {
        let mut host = Host::new();
        // Use Front view looking along -Z so the +Z panel sits directly in front of the Z=0 core.
        create_placed_box(
            &mut host,
            "panel",
            [44.0, 34.0, 2.0],
            [0.0, 0.0, 14.0],
            panel_mat,
        );
        create_placed_box(
            &mut host,
            "core",
            [22.0, 18.0, 6.0],
            [0.0, 0.0, 0.0],
            "anodized_red",
        );
        let scene = host.session().scene();
        let mut camera = CameraState::new(cadio_viewer::Vec3::new(0.0, 0.0, 6.0), 80.0);
        camera.set_named_view(NamedView::Front);
        let viewport = Viewport::new(128.0, 96.0);
        if let Some(bounds) = host.session().scene_bounds() {
            camera.fit(bounds, viewport);
        }
        let style = CaptureStyle {
            entity_materials: host.session().entity_materials().clone(),
            render_mode: RenderMode::Interactive,
            ground_shadow: true,
            ..CaptureStyle::default()
        };
        let cap = capture_styled(&scene, &camera, 128, 96, [24, 26, 30], style)
            .expect("interactive capture succeeds");
        let img = image::load_from_memory(&cap.png)
            .expect("decode png")
            .to_rgba8();
        assert_eq!(img.dimensions(), (128, 96));
        assert!(img.pixels().all(|p| p.0[3] == 255));

        let mut sum = [0.0f64; 3];
        let mut count = 0.0f64;
        for y in 40..56 {
            for x in 56..72 {
                let px = img.get_pixel(x, y).0;
                sum[0] += f64::from(px[0]);
                sum[1] += f64::from(px[1]);
                sum[2] += f64::from(px[2]);
                count += 1.0;
            }
        }
        [sum[0] / count, sum[1] / count, sum[2] / count]
    };

    // Every transparent preset must render cleanly in Interactive mode.
    for preset_name in [
        "glass",
        "frosted_glass",
        "tinted_glass",
        "acrylic",
        "clear_acrylic",
        "frosted_acrylic",
    ] {
        let preset = GpuPreset::parse(preset_name).expect("preset parses");
        assert!(
            preset.is_transmissive(),
            "{preset_name} must be transmissive"
        );
        let rgb = render_panel_center_rgb(preset_name);
        let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        assert!(
            luma > 5.0 && luma < 252.0,
            "{preset_name} produced degenerate center luma {luma:.1} (rgb={rgb:?})"
        );
    }

    let opaque_rgb = render_panel_center_rgb("slate");
    let glass_rgb = render_panel_center_rgb("glass");
    let tinted_rgb = render_panel_center_rgb("tinted_glass");

    // Behind clear Glass, the anodized_red core shines through strongly compared to opaque Slate.
    let glass_red_excess = glass_rgb[0] - glass_rgb[2];
    let opaque_red_excess = opaque_rgb[0] - opaque_rgb[2];
    assert!(
        glass_red_excess > opaque_red_excess + 20.0,
        "expected red core visible through interactive Glass: glass={glass_rgb:?}, opaque={opaque_rgb:?}"
    );

    // TintedGlass absorbs red via Beer-Lambert, shifting green/red balance toward teal vs clear Glass.
    let glass_g_minus_r = glass_rgb[1] - glass_rgb[0];
    let tinted_g_minus_r = tinted_rgb[1] - tinted_rgb[0];
    assert!(
        tinted_g_minus_r > glass_g_minus_r + 15.0,
        "expected Beer-Lambert green/teal tinting on interactive TintedGlass: tinted={tinted_rgb:?}, glass={glass_rgb:?}"
    );
}

#[test]
fn interactive_frosted_glass_mip_blur_softens_background_edges_vs_clear_glass() {
    let measure_seam_contrast = |panel_mat: &str| -> f64 {
        let mut host = Host::new();
        create_placed_box(
            &mut host,
            "panel",
            [52.0, 34.0, 2.0],
            [0.0, 0.0, 14.0],
            panel_mat,
        );
        // Two high-contrast opaque blocks side by side behind the glass panel (sharp vertical seam at x=0).
        create_placed_box(
            &mut host,
            "left_bright",
            [20.0, 22.0, 6.0],
            [-10.5, 0.0, 0.0],
            "chrome_steel",
        );
        create_placed_box(
            &mut host,
            "right_dark",
            [20.0, 22.0, 6.0],
            [10.5, 0.0, 0.0],
            "anodized_black",
        );
        let scene = host.session().scene();
        let mut camera = CameraState::new(cadio_viewer::Vec3::new(0.0, 0.0, 6.0), 90.0);
        camera.set_named_view(NamedView::Front);
        let viewport = Viewport::new(160.0, 120.0);
        if let Some(bounds) = host.session().scene_bounds() {
            camera.fit(bounds, viewport);
        }
        let style = CaptureStyle {
            entity_materials: host.session().entity_materials().clone(),
            render_mode: RenderMode::Interactive,
            ground_shadow: false,
            display: DisplayStyle::Shaded,
            ..CaptureStyle::default()
        };
        let cap = capture_styled(&scene, &camera, 160, 120, [24, 26, 30], style)
            .expect("interactive blur capture succeeds");
        let img = image::load_from_memory(&cap.png)
            .expect("decode png")
            .to_rgba8();

        // Measure peak horizontal luma gradient across the center seam behind the panel.
        let mut max_grad = 0.0f64;
        for y in 48..72 {
            for x in 68..92 {
                let a = img.get_pixel(x, y).0;
                let b = img.get_pixel(x + 1, y).0;
                let la =
                    0.2126 * f64::from(a[0]) + 0.7152 * f64::from(a[1]) + 0.0722 * f64::from(a[2]);
                let lb =
                    0.2126 * f64::from(b[0]) + 0.7152 * f64::from(b[1]) + 0.0722 * f64::from(b[2]);
                max_grad = max_grad.max((la - lb).abs());
            }
        }
        max_grad
    };

    let glass_grad = measure_seam_contrast("glass");
    let frosted_grad = measure_seam_contrast("frosted_glass");
    assert!(
        glass_grad > 25.0,
        "expected crisp background seam through clear Glass, got max_grad={glass_grad:.1}"
    );
    assert!(
        frosted_grad < glass_grad * 0.75,
        "expected FrostedGlass mip blur to soften background seam vs Glass: frosted={frosted_grad:.1}, glass={glass_grad:.1}"
    );
}

#[test]
fn interactive_transmission_supports_section_plane_and_picking() {
    let mut host = Host::new();
    create_placed_box(
        &mut host,
        "glass_block",
        [24.0, 24.0, 10.0],
        [0.0, 0.0, 0.0],
        "glass",
    );
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 60.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let matrix = camera.view_projection(viewport).expect("projection");

    let renderer = Renderer::new_culling(96, 72).expect("GPU device available");
    renderer.set_camera(&camera);
    renderer.apply_entity_materials(&scene, host.session().entity_materials());
    renderer.set_section_plane([1.0, 0.0, 0.0, 0.0]);
    let mesh = renderer.upload(&scene, &camera, viewport);
    let pixels = renderer.render(&mesh, matrix);
    assert_eq!(pixels.len(), 96 * 72 * 4);
    assert_eq!(renderer.transmission_passes(), 1);

    // Picking must still identify the transmissive body cleanly.
    renderer.set_section_plane([0.0; 4]);
    let picked = renderer.pick(&mesh, matrix, 48, 36);
    assert!(
        matches!(picked, Some((0, _))),
        "expected center pixel to pick glass body 0, got {picked:?}"
    );
}

#[test]
fn interactive_glass_showcase_renders_three_dielectric_panels_cleanly() {
    let mut host = Host::new();
    // Base brushed-aluminum plinth supporting three dielectric showcase panels + metallic cores.
    create_placed_box(
        &mut host,
        "plinth",
        [118.0, 44.0, 2.0],
        [0.0, -20.0, 0.0],
        "brushed_aluminum",
    );
    // Left: Clear Glass over Anodized Red core
    create_placed_box(
        &mut host,
        "glass_panel",
        [30.0, 30.0, 2.5],
        [-36.0, 0.0, 12.0],
        "glass",
    );
    create_placed_box(
        &mut host,
        "red_core",
        [14.0, 16.0, 6.0],
        [-36.0, -2.0, 0.0],
        "anodized_red",
    );
    // Center: Frosted Glass over Polished Brass core
    create_placed_box(
        &mut host,
        "frosted_panel",
        [30.0, 30.0, 2.5],
        [0.0, 0.0, 12.0],
        "frosted_glass",
    );
    create_placed_box(
        &mut host,
        "brass_core",
        [14.0, 16.0, 6.0],
        [0.0, -2.0, 0.0],
        "polished_brass",
    );
    // Right: Tinted Glass over Anodized Cobalt core
    create_placed_box(
        &mut host,
        "tinted_panel",
        [30.0, 30.0, 2.5],
        [36.0, 0.0, 12.0],
        "tinted_glass",
    );
    create_placed_box(
        &mut host,
        "cobalt_core",
        [14.0, 16.0, 6.0],
        [36.0, -2.0, 0.0],
        "anodized_cobalt",
    );

    let scene = host.session().scene();
    let (width, height) = if std::env::var_os("CADIO_WRITE_SHOWCASE_PNG").is_some() {
        (960u32, 640u32)
    } else {
        (192u32, 128u32)
    };
    let mut camera = CameraState::new(cadio_viewer::Vec3::new(0.0, -4.0, 4.0), 150.0);
    camera.set_named_view(NamedView::Front);
    camera.orbit(0.28, 0.22);
    let viewport = Viewport::new(width as f32, height as f32);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let style = CaptureStyle {
        entity_materials: host.session().entity_materials().clone(),
        render_mode: RenderMode::Interactive,
        ground_shadow: true,
        display: DisplayStyle::Shaded,
        ..CaptureStyle::default()
    };
    let cap = capture_styled(&scene, &camera, width, height, [22, 25, 30], style)
        .expect("interactive showcase capture succeeds");
    if let Ok(path) = std::env::var("CADIO_WRITE_SHOWCASE_PNG") {
        std::fs::write(&path, &cap.png).expect("write showcase PNG");
    }
    let img = image::load_from_memory(&cap.png)
        .expect("decode showcase png")
        .to_rgba8();
    assert_eq!(img.dimensions(), (width, height));
    assert!(img.pixels().all(|p| p.0[3] == 255));
}

#[test]
fn interactive_overlapping_glass_preserves_rear_tinted_pane() {
    let render_stacked_center_rgb = |rear_mat: &str| -> [f64; 3] {
        let mut host = Host::new();
        // Front clear glass pane overlapping a rear transmissive pane over an anodized red core.
        create_placed_box(
            &mut host,
            "front_glass",
            [44.0, 34.0, 1.5],
            [0.0, 0.0, 22.0],
            "glass",
        );
        create_placed_box(
            &mut host,
            "rear_pane",
            [44.0, 34.0, 1.5],
            [0.0, 0.0, 12.0],
            rear_mat,
        );
        create_placed_box(
            &mut host,
            "core",
            [22.0, 18.0, 6.0],
            [0.0, 0.0, 0.0],
            "anodized_red",
        );
        let scene = host.session().scene();
        let mut camera = CameraState::new(cadio_viewer::Vec3::new(0.0, 0.0, 8.0), 90.0);
        camera.set_named_view(NamedView::Front);
        let viewport = Viewport::new(128.0, 96.0);
        if let Some(bounds) = host.session().scene_bounds() {
            camera.fit(bounds, viewport);
        }
        let style = CaptureStyle {
            entity_materials: host.session().entity_materials().clone(),
            render_mode: RenderMode::Interactive,
            ground_shadow: false,
            display: DisplayStyle::Shaded,
            ..CaptureStyle::default()
        };
        let cap = capture_styled(&scene, &camera, 128, 96, [24, 26, 30], style)
            .expect("overlapping glass capture succeeds");
        let img = image::load_from_memory(&cap.png)
            .expect("decode png")
            .to_rgba8();
        let mut sum = [0.0f64; 3];
        let mut count = 0.0f64;
        for y in 40..56 {
            for x in 56..72 {
                let px = img.get_pixel(x, y).0;
                sum[0] += f64::from(px[0]);
                sum[1] += f64::from(px[1]);
                sum[2] += f64::from(px[2]);
                count += 1.0;
            }
        }
        [sum[0] / count, sum[1] / count, sum[2] / count]
    };

    let clear_rear = render_stacked_center_rgb("glass");
    let tinted_rear = render_stacked_center_rgb("tinted_glass");
    let clear_g_minus_r = clear_rear[1] - clear_rear[0];
    let tinted_g_minus_r = tinted_rear[1] - tinted_rear[0];
    assert!(
        tinted_g_minus_r > clear_g_minus_r + 12.0,
        "front Glass must preserve rear TintedGlass Beer-Lambert tint: tinted_rear={tinted_rear:?}, clear_rear={clear_rear:?}"
    );
}
