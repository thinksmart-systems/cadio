//! Headless GPU verification of real-time Zebra reflection stripes (`view.zebra`)
//! and exact `SurfaceEval` 3D Curvature Comb overlays (`view.curvature_comb`).

use cadio_app::gpu::Renderer;
use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
use cadio_viewer::{CameraState, NamedView, Projection, Viewport};
use serde_json::{Value, json};

fn call_ok(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
        .result
}

/// Count high-contrast light/dark luminance polarity crossings along the middle horizontal
/// scanline of opaque foreground pixels (`alpha == 255`) in a BGRA8 GPU readback frame.
fn horizontal_stripe_crossings(frame: &[u8], width: u32, height: u32) -> (usize, u8, u8) {
    let y = height / 2;
    let mut lums = Vec::new();
    for x in 0..width {
        let idx = ((y * width + x) * 4) as usize;
        let b = frame[idx] as f32;
        let g = frame[idx + 1] as f32;
        let r = frame[idx + 2] as f32;
        let a = frame[idx + 3];
        if a >= 250 {
            let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).round() as u8;
            lums.push(luma);
        }
    }
    if lums.len() < 8 {
        return (0, 0, 0);
    }
    // Trim 4 silhouette edge pixels on each side to exclude anti-aliased outline edges.
    let interior = &lums[4..lums.len() - 4];
    let min_l = interior.iter().copied().min().unwrap_or(0);
    let max_l = interior.iter().copied().max().unwrap_or(0);
    let mid = ((u16::from(min_l) + u16::from(max_l)) / 2) as u8;
    // Hysteresis around midpoint avoids counting 1-LSB noise as a stripe crossing.
    let lo = mid.saturating_sub(20);
    let hi = mid.saturating_add(20);
    let mut state: Option<bool> = None;
    let mut crossings = 0usize;
    for &l in interior {
        let next = if l >= hi {
            Some(true)
        } else if l <= lo {
            Some(false)
        } else {
            None
        };
        if let Some(side) = next {
            if let Some(prev) = state
                && prev != side
            {
                crossings += 1;
            }
            state = Some(side);
        }
    }
    (crossings, min_l, max_l)
}

fn frame_diff_pixels(a: &[u8], b: &[u8], threshold: u32) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(p0, p1)| {
            let dr = p0[2].abs_diff(p1[2]) as u32;
            let dg = p0[1].abs_diff(p1[1]) as u32;
            let db = p0[0].abs_diff(p1[0]) as u32;
            dr + dg + db > threshold
        })
        .count()
}

#[test]
fn gpu_zebra_renders_alternating_stripes_on_cylinder_and_uniform_on_flat_plane() {
    let (width, height) = (320, 240);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("skipping gpu zebra test: no wgpu adapter available");
        return;
    };

    let registry = Registry::new(builtin());
    let mut cyl_session = Session::new();
    call_ok(
        &registry,
        &mut cyl_session,
        "doc.create_cylinder",
        json!({ "radius": 10.0, "height": 24.0 }),
    );
    let rev_before = cyl_session.revision();
    let undo_before = cyl_session.undo_depth();

    let zebra_on = call_ok(
        &registry,
        &mut cyl_session,
        "view.zebra",
        json!({ "enabled": true, "stripe_count": 16, "orientation_deg": 0.0, "axis": "view" }),
    );
    assert_eq!(zebra_on["enabled"], json!(true));
    assert_eq!(zebra_on["stripe_count"], json!(16));
    assert_eq!(cyl_session.revision(), rev_before);
    assert_eq!(cyl_session.undo_depth(), undo_before);

    let scene = cyl_session.scene();
    let vp = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::default();
    camera.set_z_up(true);
    camera.set_projection(Projection::Orthographic);
    camera.set_named_view(NamedView::Front);
    camera.fit(cyl_session.scene_bounds().expect("cylinder bounds"), vp);
    let matrix = camera.view_projection(vp).expect("view projection");

    let mesh = renderer.upload(&scene, &camera, vp);
    renderer.set_studio_backdrop(false);
    renderer.set_parts(true, false);
    renderer.set_camera(&camera);

    // 1. Zebra with 16 stripes on curved cylinder produces multiple high-contrast crossings.
    renderer.set_zebra(cyl_session.view().zebra());
    let frame_16 = renderer.render(&mesh, matrix);
    let (crossings_16, min_16, max_16) = horizontal_stripe_crossings(&frame_16, width, height);
    assert!(
        crossings_16 >= 4,
        "expected alternating reflection stripes across cylinder wall, got {crossings_16} crossings (min={min_16}, max={max_16})"
    );
    assert!(
        max_16.saturating_sub(min_16) >= 140,
        "zebra stripes must exhibit high light/dark contrast (min={min_16}, max={max_16})"
    );

    // 2. Increasing stripe_count to 32 updates rendered bands on the next frame with more crossings.
    call_ok(
        &registry,
        &mut cyl_session,
        "view.zebra",
        json!({ "enabled": true, "stripe_count": 32, "orientation_deg": 0.0, "axis": "view" }),
    );
    renderer.set_zebra(cyl_session.view().zebra());
    let frame_32 = renderer.render(&mesh, matrix);
    let (crossings_32, _, _) = horizontal_stripe_crossings(&frame_32, width, height);
    assert!(
        crossings_32 > crossings_16,
        "increasing stripe_count 16->32 must increase stripe crossings ({crossings_32} vs {crossings_16})"
    );
    assert!(frame_diff_pixels(&frame_16, &frame_32, 30) > 200);

    // 3. Rotating orientation_deg updates the rendered bands on the next frame.
    call_ok(
        &registry,
        &mut cyl_session,
        "view.zebra",
        json!({ "enabled": true, "stripe_count": 16, "orientation_deg": 45.0, "axis": "view" }),
    );
    renderer.set_zebra(cyl_session.view().zebra());
    let frame_rot = renderer.render(&mesh, matrix);
    assert!(
        frame_diff_pixels(&frame_16, &frame_rot, 30) > 200,
        "changing orientation_deg must rotate rendered zebra bands"
    );
    assert_eq!(cyl_session.revision(), rev_before);
    assert_eq!(cyl_session.undo_depth(), undo_before);

    // 4. Flat planar box under orthographic front view renders uniform luminance (0 crossings).
    let mut box_session = Session::new();
    call_ok(
        &registry,
        &mut box_session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    );
    call_ok(
        &registry,
        &mut box_session,
        "view.zebra",
        json!({ "enabled": true, "stripe_count": 16, "orientation_deg": 0.0, "axis": "view" }),
    );
    let box_scene = box_session.scene();
    let mut box_cam = CameraState::default();
    box_cam.set_z_up(true);
    box_cam.set_projection(Projection::Orthographic);
    box_cam.set_named_view(NamedView::Front);
    box_cam.fit(box_session.scene_bounds().expect("box bounds"), vp);
    let box_matrix = box_cam.view_projection(vp).expect("box matrix");
    let box_mesh = renderer.upload(&box_scene, &box_cam, vp);
    renderer.set_camera(&box_cam);
    renderer.set_zebra(box_session.view().zebra());
    let box_frame = renderer.render(&box_mesh, box_matrix);
    let (box_crossings, box_min, box_max) = horizontal_stripe_crossings(&box_frame, width, height);
    assert_eq!(
        box_crossings, 0,
        "flat planar face must render uniform zebra colour with 0 stripe crossings (min={box_min}, max={box_max})"
    );
    assert!(
        box_max.saturating_sub(box_min) <= 8,
        "flat planar face luminance must be uniform (min={box_min}, max={box_max})"
    );

    // 5. Filleted solid in Iso view renders distinct alternating zebra bands across curved fillets.
    let mut fillet_session = Session::new();
    let f_id = call_ok(
        &registry,
        &mut fillet_session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )["id"]
        .as_str()
        .expect("fillet body id")
        .to_owned();
    call_ok(
        &registry,
        &mut fillet_session,
        "doc.fillet",
        json!({ "id": f_id, "radius": 4.0 }),
    );
    call_ok(
        &registry,
        &mut fillet_session,
        "view.zebra",
        json!({ "enabled": true, "stripe_count": 16, "orientation_deg": 0.0, "axis": "view" }),
    );
    let f_scene = fillet_session.scene();
    let mut f_cam = CameraState::default();
    f_cam.set_z_up(true);
    f_cam.set_named_view(NamedView::Iso);
    f_cam.fit(fillet_session.scene_bounds().expect("fillet bounds"), vp);
    let f_matrix = f_cam.view_projection(vp).expect("fillet matrix");
    let f_mesh = renderer.upload(&f_scene, &f_cam, vp);
    renderer.set_camera(&f_cam);
    renderer.set_zebra(fillet_session.view().zebra());
    let f_frame = renderer.render(&f_mesh, f_matrix);
    let (f_crossings, f_min, f_max) = horizontal_stripe_crossings(&f_frame, width, height);
    assert!(
        f_crossings >= 2 && f_max.saturating_sub(f_min) >= 120,
        "filleted solid must show alternating high-contrast zebra bands (crossings={f_crossings}, min={f_min}, max={f_max})"
    );
}

#[test]
fn gpu_curvature_comb_uploads_exact_quills_and_refreshes_on_radius_edit() {
    let (width, height) = (320, 240);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("skipping gpu curvature comb test: no wgpu adapter available");
        return;
    };

    let registry = Registry::new(builtin());
    let mut session = Session::new();
    let cyl_id = call_ok(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 10.0, "height": 20.0 }),
    )["id"]
        .as_str()
        .expect("cylinder id")
        .to_owned();

    let rev_before = session.revision();
    let undo_before = session.undo_depth();

    let comb_res = call_ok(
        &registry,
        &mut session,
        "view.curvature_comb",
        json!({ "enabled": true, "metric": "mean", "scale": 10.0, "samples": 24 }),
    );
    assert_eq!(comb_res["enabled"], json!(true));
    assert_eq!(comb_res["metric"], json!("mean"));
    assert!(comb_res["non_zero_quill_count"].as_u64().unwrap_or(0) > 0);
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);

    let overlay_r10 = session
        .resolve_curvature_comb()
        .expect("resolved comb overlay");
    let mut non_zero_lengths = Vec::new();
    let mut zero_count = 0usize;
    for strand in &overlay_r10.strands {
        for sample in &strand.samples {
            let len = sample.length();
            if len > 1e-4 {
                non_zero_lengths.push(len);
            } else {
                zero_count += 1;
            }
        }
    }
    assert!(
        !non_zero_lengths.is_empty(),
        "cylindrical wall must emit non-zero quills"
    );
    assert!(
        zero_count > 0,
        "planar cylinder caps must emit zero-length quills"
    );
    // For R = 10.0, |H| = 1 / (2R) = 0.05; with scale = 10.0 -> quill length == 0.5.
    for len in &non_zero_lengths {
        assert!(
            (*len - 0.5_f32).abs() <= 1e-3,
            "cylinder wall quill length {len} did not match |1/(2R)| * scale = 0.5"
        );
    }

    let scene = session.scene();
    let vp = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::default();
    camera.set_named_view(NamedView::Iso);
    camera.fit(session.scene_bounds().expect("bounds"), vp);
    let matrix = camera.view_projection(vp).expect("matrix");
    let mesh = renderer.upload(&scene, &camera, vp);
    renderer.set_studio_backdrop(false);
    renderer.set_camera(&camera);

    renderer.set_curvature_comb(None);
    assert_eq!(renderer.curvature_comb_vertex_count(), 0);
    let plain_frame = renderer.render(&mesh, matrix);

    renderer.set_curvature_comb(Some(&overlay_r10));
    let verts_r10 = renderer.curvature_comb_vertex_count();
    assert!(
        verts_r10 > 0,
        "curvature comb GPU pass must upload non-zero line vertices"
    );
    assert_eq!(
        renderer.curvature_comb_key(),
        Some((overlay_r10.generation, rev_before))
    );
    let comb_frame = renderer.render(&mesh, matrix);
    let changed = frame_diff_pixels(&plain_frame, &comb_frame, 20);
    assert!(
        changed > 40,
        "curvature comb line overlay must visibly draw quills/envelopes (changed={changed})"
    );

    // Edit cylinder radius from 10.0 -> 5.0: revision advances, stale cache invalidates,
    // and resolving refreshes quills to |1 / (2 * 5.0)| * 10.0 == 1.0 automatically.
    call_ok(
        &registry,
        &mut session,
        "doc.set_params",
        json!({ "id": cyl_id, "params": { "radius": 5.0 } }),
    );
    let rev_after = session.revision();
    assert!(rev_after > rev_before);
    assert!(
        session.view().active_curvature_comb(rev_after).is_none(),
        "stale curvature comb cache must invalidate automatically on revision change"
    );

    let overlay_r5 = session
        .resolve_curvature_comb()
        .expect("auto-refreshed comb overlay");
    assert_eq!(overlay_r5.document_revision, rev_after);
    assert!(overlay_r5.generation > overlay_r10.generation);
    assert_eq!(session.revision(), rev_after);

    let r5_non_zero: Vec<f32> = overlay_r5
        .strands
        .iter()
        .flat_map(|s| &s.samples)
        .map(|sample| sample.length())
        .filter(|&len| len > 1e-4)
        .collect();
    assert!(!r5_non_zero.is_empty());
    for len in &r5_non_zero {
        assert!(
            (*len - 1.0_f32).abs() <= 1e-3,
            "updated R=5 cylinder quill length {len} did not match |1/(2R)| * scale = 1.0"
        );
    }

    renderer.set_curvature_comb(Some(&overlay_r5));
    assert_eq!(
        renderer.curvature_comb_key(),
        Some((overlay_r5.generation, rev_after))
    );

    // Pure planar box uploads zero curvature comb line vertices.
    let mut box_session = Session::new();
    call_ok(
        &registry,
        &mut box_session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    call_ok(
        &registry,
        &mut box_session,
        "view.curvature_comb",
        json!({ "enabled": true, "metric": "mean", "scale": 10.0, "samples": 16 }),
    );
    let box_overlay = box_session.resolve_curvature_comb().expect("box comb");
    assert_eq!(box_overlay.non_zero_quill_count, 0);
    renderer.set_curvature_comb(Some(&box_overlay));
    assert_eq!(
        renderer.curvature_comb_vertex_count(),
        0,
        "planar-only body must upload zero non-zero comb line vertices"
    );
}
