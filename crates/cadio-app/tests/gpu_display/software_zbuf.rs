//! Pixel-level regression tests for the Z-buffered software viewport fallback,
//! reproducing the `Mounting Gusset` bolt-hole occlusion, multi-body intersection,
//! selection accent tinting, transparent background, and Move Gizmo overlay ordering.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use cadio_app::shell_nsh::state::Workbench;
use cadio_viewer::software_render::{SoftwareStyleOverrides, render_scene_styled};
use cadio_viewer::{
    CameraState, Projection, SceneCurve, SoftwareRenderOptions, SoftwareView, Vec3, Viewport,
};
use nsh_core::{
    ApproxTextEngine, Core, MountItem, NodeId,
    element::{JsEvent, Root},
    prelude::*,
};
use serde_json::{Value, json};

const MOTOR_PLATE_CADIO: &str = include_str!("../../../../examples/gallery/motor_plate.cadio");

#[test]
fn mounting_gusset_front_face_occludes_inner_bolt_holes_and_back_edges_in_software_zbuf() {
    let mut wb = Workbench::new();
    wb.session_mut().view_mut().set_viewport(512.0, 384.0);
    wb.call(
        "doc.apply_custom_feature",
        json!({
            "type_id": "cadio.dsl/mounting_gusset",
            "id": "gusset_1",
            "params": {}
        }),
    )
    .expect("apply mounting_gusset");
    wb.call("view.named", json!({ "name": "iso" })).unwrap();
    wb.call("view.fit", json!({})).unwrap();

    let scene = wb.session().scene();
    let visible: Vec<_> = scene.iter().filter(|e| e.visible).collect();
    assert_eq!(
        visible.len(),
        1,
        "expected single visible mounting_gusset entity"
    );
    let gusset = visible[0];
    let vp = Viewport::new(512.0, 384.0);
    let camera = *wb.session().view().camera();

    let mut styles = SoftwareStyleOverrides {
        transparent_background: true,
        ..Default::default()
    };
    // Color all exterior walls crisp blue, then tag every inner cylindrical hole wall magenta
    // and every bottom-surface bolt-hole circular rim (z ≈ 0) vivid green.
    styles
        .entity_colors
        .insert(gusset.id.clone(), [40, 120, 230]);

    let mut tagged_hole_faces = 0usize;
    for (band_idx, band) in gusset.bands.iter().enumerate() {
        if !band.outward {
            let face_idx = gusset
                .band_owners
                .get(band_idx)
                .copied()
                .unwrap_or(band_idx);
            styles
                .face_colors
                .insert((gusset.id.clone(), face_idx), [255, 0, 255]);
            tagged_hole_faces += 1;
        }
    }
    for (piece, axis) in gusset.face_axes.iter().enumerate() {
        if axis.is_some() {
            let face_idx = gusset.face_owners.get(piece).copied().unwrap_or(piece);
            styles
                .face_colors
                .insert((gusset.id.clone(), face_idx), [255, 0, 255]);
            tagged_hole_faces += 1;
        }
    }
    assert!(
        tagged_hole_faces > 0,
        "mounting_gusset must contain cylindrical bolt-hole walls"
    );

    let mut tagged_bottom_rims = 0usize;
    for (edge_idx, curve) in gusset.edges.iter().enumerate() {
        if let SceneCurve::Arc { centre, .. } = *curve
            && centre.z.abs() < 0.25
        {
            styles
                .edge_colors
                .insert((gusset.id.clone(), edge_idx), [0, 255, 0]);
            tagged_bottom_rims += 1;
        }
    }
    assert!(
        tagged_bottom_rims >= 2,
        "mounting_gusset must contain bottom base bolt-hole circular rims, found {tagged_bottom_rims}"
    );

    let img = render_scene_styled(
        &scene,
        &camera,
        SoftwareRenderOptions {
            width: 512,
            height: 384,
            view: SoftwareView::Current,
            edge_color: [24, 26, 30],
            ..Default::default()
        },
        Some(&styles),
    )
    .expect("render mounting_gusset");

    // Outside geometry must remain completely transparent.
    assert_eq!(img.pixel(0, 0), Some([0, 0, 0, 0]));
    assert_eq!(img.pixel(511, 383), Some([0, 0, 0, 0]));

    // Sample solid front/side exterior flange walls directly in front of the base bolt hole at
    // (x=47, y=+11.5, z=0..6) from the default Iso eye in (+X, +Y, +Z): both the +Y exterior
    // side wall at (47, +16, 3) and the +X front flange end at (52, +11.5, 3) sit solidly
    // between the camera and the inner bolt hole.
    for (label, world_pt) in [
        (
            "side wall in front of base bolt hole",
            Vec3::new(47.0, 16.0, 3.0),
        ),
        (
            "front flange end in front of base bolt hole",
            Vec3::new(52.0, 11.5, 3.0),
        ),
        (
            "solid vertical front-corner wall",
            Vec3::new(3.0, 16.0, 20.0),
        ),
    ] {
        let proj = camera
            .project(world_pt, vp)
            .expect("front exterior wall point projects into viewport");
        let cx = proj.screen.x.floor() as i32;
        let cy = proj.screen.y.floor() as i32;
        let mut blue_hits = 0usize;
        for dy in -2..=2 {
            for dx in -2..=2 {
                let px = img
                    .pixel((cx + dx) as u32, (cy + dy) as u32)
                    .expect("sample in bounds");
                assert_eq!(px[3], 255, "{label}: exterior wall pixel must be opaque");
                let is_magenta = px[0] > 140 && px[2] > 140 && px[1] < 60;
                let is_green = px[1] > 170 && px[0] < 50 && px[2] < 50;
                assert!(
                    !is_magenta,
                    "{label}: inner bolt-hole wall bled through solid front face at ({}, {}): {px:?}",
                    cx + dx,
                    cy + dy
                );
                assert!(
                    !is_green,
                    "{label}: hidden bottom bolt-hole rim bled through solid front face at ({}, {}): {px:?}",
                    cx + dx,
                    cy + dy
                );
                if px[2] > px[0].saturating_add(40) {
                    blue_hits += 1;
                }
            }
        }
        assert!(
            blue_hits >= 15,
            "{label}: expected blue exterior face pixels around ({cx},{cy}), got {blue_hits}/25"
        );
    }

    // Also test from the opposite Iso angle looking straight at the x=0 exterior vertical wall
    // (where the central rib + base bolt holes lie behind the solid x=0 wall).
    let mut back_iso = CameraState::default();
    back_iso.set_z_up(true);
    back_iso.set_projection(Projection::Perspective);
    back_iso.set_orbit(2.35, 0.35);
    back_iso.fit(gusset.bounds().expect("gusset bounds"), vp);
    let back_img = render_scene_styled(
        &scene,
        &back_iso,
        SoftwareRenderOptions {
            width: 512,
            height: 384,
            view: SoftwareView::Current,
            edge_color: [24, 26, 30],
            ..Default::default()
        },
        Some(&styles),
    )
    .expect("render back-iso mounting_gusset");

    // Solid x=0 vertical wall at (0, 0, 20) sits directly in front of the stiffening rib and
    // base holes — zero magenta or green bleed may appear on the solid wall below the wall hole.
    let wall_pt = back_iso
        .project(Vec3::new(0.0, 0.0, 20.0), vp)
        .expect("x=0 wall projects");
    let wx = wall_pt.screen.x.floor() as i32;
    let wy = wall_pt.screen.y.floor() as i32;
    for dy in -4..=4 {
        for dx in -4..=4 {
            let px = back_img
                .pixel((wx + dx) as u32, (wy + dy) as u32)
                .expect("wall sample");
            assert_eq!(px[3], 255);
            assert!(
                !(px[0] > 140 && px[2] > 140 && px[1] < 60),
                "inner bolt hole bled through solid x=0 vertical wall: {px:?}"
            );
            assert!(
                !(px[1] > 170 && px[0] < 50 && px[2] < 50),
                "bottom bolt rim bled through solid x=0 vertical wall: {px:?}"
            );
        }
    }
}

#[test]
fn mounting_gusset_and_motor_plate_multi_body_intersection_depth_tests_per_pixel() {
    let mut wb = Workbench::new();
    wb.session_mut().view_mut().set_viewport(512.0, 384.0);
    wb.call("doc.load_text", json!({ "text": MOTOR_PLATE_CADIO }))
        .expect("load motor_plate");
    wb.call(
        "doc.apply_custom_feature",
        json!({
            "type_id": "cadio.dsl/mounting_gusset",
            "id": "gusset_1",
            "params": {}
        }),
    )
    .expect("apply mounting_gusset");
    wb.call("view.named", json!({ "name": "iso" })).unwrap();
    wb.call("view.fit", json!({})).unwrap();

    let scene = wb.session().scene();
    let visible: Vec<_> = scene.iter().filter(|e| e.visible).collect();
    assert_eq!(
        visible.len(),
        2,
        "expected visible motor_plate + mounting_gusset bodies"
    );
    let gusset = visible
        .iter()
        .copied()
        .find(|e| e.id.as_str().contains("gusset"))
        .expect("gusset entity");
    let plate = visible
        .iter()
        .copied()
        .find(|e| e.id != gusset.id)
        .expect("motor plate entity");
    let plate_bounds = plate.bounds().expect("plate bounds");
    let gusset_bounds = gusset.bounds().expect("gusset bounds");

    let vp = Viewport::new(512.0, 384.0);
    let camera = *wb.session().view().camera();

    let mut styles = SoftwareStyleOverrides {
        transparent_background: true,
        ..Default::default()
    };
    styles
        .entity_colors
        .insert(gusset.id.clone(), [235, 60, 40]);
    styles
        .entity_colors
        .insert(plate.id.clone(), [40, 105, 235]);

    let img = render_scene_styled(
        &scene,
        &camera,
        SoftwareRenderOptions {
            width: 512,
            height: 384,
            view: SoftwareView::Current,
            draw_edges: false,
            ..Default::default()
        },
        Some(&styles),
    )
    .expect("render multi-body intersection");

    let sample = |p: Vec3| -> [u8; 4] {
        let proj = camera.project(p, vp).expect("world point projects");
        img.pixel(proj.screen.x.floor() as u32, proj.screen.y.floor() as u32)
            .expect("pixel in bounds")
    };

    // Tall vertical wall of Mounting Gusset rises cleanly above Motor plate -> red wins.
    let gusset_upper = sample(Vec3::new(
        gusset_bounds.min.x + 3.0,
        0.0,
        gusset_bounds.max.z - 16.0,
    ));
    assert!(
        gusset_upper[0] > gusset_upper[2].saturating_add(60) && gusset_upper[3] == 255,
        "Mounting Gusset upper wall must render red above Motor plate, got {gusset_upper:?}"
    );

    // Motor plate protruding +Y front flange (y=+20 > gusset y=+16) sits closer to the (+X,+Y,+Z)
    // Iso eye than Mounting Gusset's vertical wall behind it -> blue wins.
    let plate_front_flange = sample(Vec3::new(4.0, plate_bounds.max.y - 3.0, plate_bounds.max.z));
    assert!(
        plate_front_flange[2] > plate_front_flange[0].saturating_add(60)
            && plate_front_flange[3] == 255,
        "Motor plate protruding +Y front flange must render blue in front of Gusset, got {plate_front_flange:?}"
    );

    // Motor plate's far (-X, -Y) corner lies behind Mounting Gusset's tall vertical wall from the
    // (+X, +Y, +Z) Iso eye -> red wins (mutual per-pixel occlusion impossible for per-body sort).
    let gusset_occludes_plate = sample(Vec3::new(
        plate_bounds.min.x + 4.0,
        plate_bounds.min.y + 4.0,
        plate_bounds.max.z,
    ));
    assert!(
        gusset_occludes_plate[0] > gusset_occludes_plate[2].saturating_add(60)
            && gusset_occludes_plate[3] == 255,
        "Mounting Gusset vertical wall must occlude Motor plate behind it, got {gusset_occludes_plate:?}"
    );

    // Mounting Gusset base pad protruding past +X edge of Motor plate -> red wins.
    let gusset_front_pad = sample(Vec3::new(
        gusset_bounds.max.x - 12.0,
        0.0,
        gusset_bounds.min.z + 6.0,
    ));
    assert!(
        gusset_front_pad[0] > gusset_front_pad[2].saturating_add(60) && gusset_front_pad[3] == 255,
        "Mounting Gusset +X flange pad must render red in front of Motor plate, got {gusset_front_pad:?}"
    );
}

thread_local! {
    static SW_TEST_WORKBENCH: RefCell<Option<Rc<RefCell<Workbench>>>> = const { RefCell::new(None) };
}

#[component]
fn SoftwareViewportRoot() -> impl IntoElement {
    let _registry = nsh_ui_sdk::use_agent_root();
    let w = SW_TEST_WORKBENCH.with(|s| s.borrow().as_ref().unwrap().clone());
    let changed = signal(0);
    on_host_event("test.refresh", move |_| changed.update(|n| *n += 1));
    cadio_app::shell_nsh::native_workbench(w, changed)
}

#[test]
fn live_software_viewport_renders_zbuffered_rgba_image_below_move_gizmo_overlay() {
    let mut wb = Workbench::new();
    wb.call("doc.load_text", json!({ "text": MOTOR_PLATE_CADIO }))
        .expect("load motor_plate");
    wb.call(
        "doc.apply_custom_feature",
        json!({
            "type_id": "cadio.dsl/mounting_gusset",
            "id": "gusset_1",
            "params": {}
        }),
    )
    .expect("apply mounting_gusset");
    let gusset_id = wb
        .session()
        .scene()
        .iter()
        .find(|e| e.visible && e.id.as_str().contains("gusset"))
        .expect("visible gusset entity")
        .id
        .to_string();
    wb.call("select.entity", json!({ "entity": gusset_id }))
        .expect("select gusset");
    wb.call("ui.gizmo_mode", json!({ "mode": "move" }))
        .expect("enable move gizmo");
    wb.call("view.named", json!({ "name": "iso" })).unwrap();
    wb.call("view.fit", json!({})).unwrap();

    let state = Rc::new(RefCell::new(wb));
    SW_TEST_WORKBENCH.with(|slot| *slot.borrow_mut() = Some(state.clone()));

    let mut core = Core::new(ApproxTextEngine, size(px(1100.0), px(700.0)));
    core.set_environment(nsh_core::element::Environment {
        window: size(px(1100.0), px(700.0)),
        os: nsh_core::platform::Os::Linux,
        idiom: nsh_core::platform::Idiom::Desktop,
        pixel_ratio: 1.0,
        ..Default::default()
    });
    core.set_tokens(cadio_app::theme::nsh::default_tokens());
    core.mount_root(
        &Root::new::<SoftwareViewportRoot>(|| ()).tokens(cadio_app::theme::nsh::default_tokens()),
    );

    let mut ids: BTreeMap<String, NodeId> = BTreeMap::new();
    let mut children: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    let mut parents: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    let mut images: BTreeMap<NodeId, (u32, u32, Vec<u8>)> = BTreeMap::new();
    let mut canvas_commands: BTreeMap<NodeId, usize> = BTreeMap::new();

    let mut pump = |core: &mut Core<ApproxTextEngine>| {
        for _ in 0..8 {
            core.run_component_tasks();
            if let Some(batch) = core.commit() {
                for item in &batch.items {
                    match item {
                        MountItem::Insert {
                            parent,
                            child,
                            before,
                        } => {
                            if let Some(old_parent) = parents.insert(*child, *parent)
                                && let Some(list) = children.get_mut(&old_parent)
                            {
                                list.retain(|n| n != child);
                            }
                            let list = children.entry(*parent).or_default();
                            list.retain(|n| n != child);
                            if let Some(pos) =
                                before.and_then(|b| list.iter().position(|n| *n == b))
                            {
                                list.insert(pos, *child);
                            } else {
                                list.push(*child);
                            }
                        }
                        MountItem::Remove { id } => {
                            if let Some(parent) = parents.remove(id)
                                && let Some(list) = children.get_mut(&parent)
                            {
                                list.retain(|n| n != id);
                            }
                        }
                        MountItem::ViewProps { id, props } => {
                            if let Some(test_id) = &props.test_id {
                                ids.insert(test_id.to_string(), *id);
                            }
                        }
                        MountItem::Image { id, source, .. } => {
                            if let Some(src) = source
                                && let Some(data) = &src.data
                                && let Some((w, h, px_bytes)) = data.rgba()
                            {
                                images.insert(*id, (w, h, px_bytes.to_vec()));
                            }
                        }
                        MountItem::Canvas { id, drawing } => {
                            canvas_commands.insert(*id, drawing.ops.len());
                        }
                        _ => {}
                    }
                }
            }
            let mut events = Vec::new();
            core.take_events(&mut events);
            for e in events {
                match e {
                    JsEvent::Event(id, k, data) => {
                        core.component_event(id, k, &data);
                    }
                    JsEvent::LayoutListener {
                        host,
                        id,
                        listener,
                        frame,
                    } => core.component_layout(host, id, &listener, frame),
                    _ => {}
                }
            }
        }
    };

    pump(&mut core);

    // Frame the camera once layout has established the exact viewport bounds.
    state
        .borrow_mut()
        .call("view.named", json!({ "name": "iso" }))
        .unwrap();
    state.borrow_mut().call("view.fit", json!({})).unwrap();
    core.host_event("test.refresh", &Value::Null);
    pump(&mut core);

    // Wait past the real 3s GPU_DEVICE_OPEN_TIMEOUT so the viewport enters live Software fallback
    // via the exact same path as a browser without WebGPU.
    std::thread::sleep(Duration::from_millis(3100));
    core.host_event("test.refresh", &Value::Null);
    pump(&mut core);

    let sw_node = *ids
        .get("viewport:software")
        .expect("viewport:software image node must be mounted");
    let gpu_node = *ids
        .get("viewport")
        .expect("viewport gpu node must be mounted");
    let overlay_node = *ids
        .get("viewport:overlay")
        .expect("viewport:overlay gizmo canvas must be mounted");

    // Verify exact sibling stacking order:
    // background dot-grid < viewport:software (Z-buffered model) < viewport (gpu/input) < viewport:overlay (Move Gizmo)
    let parent = parents[&gpu_node];
    assert_eq!(parents[&sw_node], parent);
    assert_eq!(parents[&overlay_node], parent);
    let siblings = &children[&parent];
    let sw_pos = siblings.iter().position(|n| *n == sw_node).unwrap();
    let gpu_pos = siblings.iter().position(|n| *n == gpu_node).unwrap();
    let overlay_pos = siblings.iter().position(|n| *n == overlay_node).unwrap();
    assert!(
        sw_pos > 0 && sw_pos < gpu_pos && gpu_pos < overlay_pos,
        "expected grid(0) < software({sw_pos}) < gpu({gpu_pos}) < overlay({overlay_pos}) in {siblings:?}"
    );

    // Verify Move Gizmo hit targets exist and overlay canvas painted non-empty strokes above the model.
    assert!(
        ids.contains_key("gizmo:move:x"),
        "gizmo:move:x handle missing"
    );
    assert!(
        ids.contains_key("gizmo:move:y"),
        "gizmo:move:y handle missing"
    );
    assert!(
        ids.contains_key("gizmo:move:z"),
        "gizmo:move:z handle missing"
    );
    let overlay_ops = canvas_commands.get(&overlay_node).copied().unwrap_or(0);
    assert!(
        overlay_ops > 0,
        "viewport:overlay must paint Move Gizmo strokes strictly above software_layer, got 0 ops"
    );

    // Inspect the actual RGBA8 frame emitted by viewport:software.
    let (w, h, rgba) = images
        .get(&sw_node)
        .expect("viewport:software must emit a Z-buffered ImageSrc::rgba frame in fallback mode");
    assert!(*w >= 400 && *h >= 300, "unexpected raster size {w}x{h}");
    assert_eq!(rgba.len(), (*w as usize) * (*h as usize) * 4);

    let pixel_at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y as usize) * (*w as usize) + (x as usize)) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };

    // Unwritten viewport corners must be transparent so the Focus dot-grid shines through.
    assert_eq!(
        pixel_at(0, 0),
        [0, 0, 0, 0],
        "top-left viewport corner must remain transparent"
    );
    assert_eq!(
        pixel_at(*w - 1, *h - 1),
        [0, 0, 0, 0],
        "bottom-right viewport corner must remain transparent"
    );

    // Selected Mounting Gusset must show warm accent orange pixels while unselected Motor plate
    // shows neutral cool-gray pixels.
    let mut accent_orange = 0usize;
    let mut neutral_gray = 0usize;
    for px in rgba.as_chunks::<4>().0 {
        if px[3] != 255 {
            continue;
        }
        if px[0] > px[2].saturating_add(60) {
            accent_orange += 1;
        } else if px[0].abs_diff(px[2]) <= 20 && px[0] >= 70 {
            neutral_gray += 1;
        }
    }
    assert!(
        accent_orange > 2000,
        "selected Mounting Gusset must render with warm accent orange tint, found {accent_orange} px"
    );
    assert!(
        neutral_gray > 2000,
        "unselected Motor plate must render with neutral body_face shading, found {neutral_gray} px"
    );
}

#[test]
fn top_view_annulus_plate_and_front_clash_boxes_stay_uniform_in_software_zbuf() {
    let mut wb = Workbench::new();
    wb.session_mut().view_mut().set_viewport(900.0, 600.0);
    wb.call(
        "doc.create_body",
        json!({ "width": 24.0, "height": 24.0, "above": 3.0, "below": 3.0, "name": "Plate" }),
    )
    .unwrap();
    wb.call("doc.cut_hole", json!({ "id": "f1", "radius": 5.0 }))
        .unwrap();
    wb.session_mut().view_mut().camera_mut().set_z_up(true);
    wb.call("view.named", json!({ "name": "top" })).unwrap();
    wb.call("view.fit", json!({})).unwrap();

    let scene = wb.session().scene();
    let camera = *wb.session().view().camera();
    let vp = Viewport::new(900.0, 600.0);
    let t = cadio_app::theme::tokens(false);
    let to_rgb = |c: nsh_core::Rgba| {
        [
            (c.r * 255.0).round() as u8,
            (c.g * 255.0).round() as u8,
            (c.b * 255.0).round() as u8,
        ]
    };
    let styles = SoftwareStyleOverrides {
        transparent_background: true,
        ..Default::default()
    };
    let img = render_scene_styled(
        &scene,
        &camera,
        SoftwareRenderOptions {
            width: 900,
            height: 600,
            view: SoftwareView::Current,
            surface_color: to_rgb(t.body_face),
            edge_color: to_rgb(t.body_edge),
            ..Default::default()
        },
        Some(&styles),
    )
    .expect("render annulus top view");

    // Bore aperture at center must remain transparent (shows viewport background).
    assert_eq!(img.pixel(450, 300), Some([0, 0, 0, 0]));
    let ref_proj = camera.project(Vec3::new(8.0, 2.0, 3.0), vp).unwrap();
    let ref_px = img
        .pixel(
            ref_proj.screen.x.round() as u32,
            ref_proj.screen.y.round() as u32,
        )
        .unwrap();
    assert_eq!(ref_px[3], 255);
    let bg_rgb = to_rgb(t.viewport);
    let bg_diff: u32 = (0..3)
        .map(|i| u32::from(ref_px[i].abs_diff(bg_rgb[i])))
        .sum();
    assert!(
        bg_diff > 30,
        "light-theme cap {ref_px:?} must contrast cleanly against viewport {bg_rgb:?}"
    );
    // 720-point ring around the flat annulus cap must have zero visible tessellation seams.
    let mut max_variation = 0u32;
    for step in 0..720 {
        let a = (step as f32) * std::f32::consts::PI / 360.0;
        let proj = camera
            .project(Vec3::new(8.0 * a.cos(), 8.0 * a.sin(), 3.0), vp)
            .unwrap();
        let px = img
            .pixel(proj.screen.x.round() as u32, proj.screen.y.round() as u32)
            .unwrap();
        assert_eq!(px[3], 255);
        let diff: u32 = (0..3).map(|i| u32::from(px[i].abs_diff(ref_px[i]))).sum();
        max_variation = max_variation.max(diff);
    }
    assert_eq!(
        max_variation, 0,
        "flat annulus top cap must have zero RGB variation across triangulated faces"
    );
}
