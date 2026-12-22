//! Orbit & motion performance regression tests and 477-body radial engine benchmark.

use std::time::Instant;

use cadio_app::gpu::Renderer;
use cadio_app::session::driver::Driver;
use cadio_viewer::{NamedView, SceneBand, Vec3, Viewport};

fn load_radial_engine() -> Driver {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/showcase/radial_5_aircraft_engine.rs"
    ));
    let mut driver = Driver::new();
    driver
        .call(
            "doc.apply_rust_dsl",
            serde_json::json!({ "source": source }),
        )
        .expect("radial_5_aircraft_engine.rs must evaluate");
    driver
}

#[test]
fn gpu_band_segments_scale_with_screen_size_instead_of_forcing_360_chords() {
    let viewport = Viewport::new(1280.0, 800.0);
    let mut camera = cadio_viewer::CameraState::new(Vec3::ZERO, 300.0);
    camera.set_named_view(NamedView::Iso);

    let tiny_bolt = SceneBand {
        low: Vec3::new(0.0, 0.0, 0.0),
        low_radius: 1.8,
        high: Vec3::new(0.0, 0.0, 2.0),
        high_radius: 1.8,
        normal: Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span: std::f32::consts::TAU,
        outward: true,
    };
    let large_case = SceneBand {
        low_radius: 60.0,
        high_radius: 60.0,
        ..tiny_bolt
    };

    // CPU flat-shaded path still keeps 360 chords for full turn, while GPU smooth-shaded path
    // uses sub-pixel screen-space tessellation (24 chords for a tiny bolt, finer for large case).
    assert_eq!(tiny_bolt.segments(&camera, viewport), 360);
    let bolt_gpu = tiny_bolt.gpu_segments(&camera, viewport);
    let case_gpu = large_case.gpu_segments(&camera, viewport);
    assert!(
        (16..=32).contains(&bolt_gpu),
        "tiny bolt should use compact GPU tessellation, got {bolt_gpu}"
    );
    assert!(
        case_gpu > bolt_gpu,
        "larger cylinder must tessellate finer than tiny bolt ({case_gpu} vs {bolt_gpu})"
    );
    assert!(case_gpu <= 256);
}

#[test]
fn cached_gpu_mesh_and_shadow_map_render_cleanly_across_orbit_frames() {
    let Some(renderer) = Renderer::new(320, 240) else {
        return;
    };
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "above": 8.0, "below": 4.0 }),
        )
        .expect("create body");
    let viewport = Viewport::new(320.0, 240.0);
    let bounds = driver.session().scene_bounds().expect("bounds");
    {
        let cam = driver.session_mut().view_mut().camera_mut();
        cam.set_named_view(NamedView::Iso);
        cam.fit(bounds, viewport);
    }
    let scene = driver.session().scene();
    let cam0 = *driver.session().view().camera();
    let mesh = renderer.upload(&scene, &cam0, viewport);
    assert!(mesh.vertex_count() > 0);
    renderer.set_parts(true, true);
    renderer.set_ground_shadow(true);
    let materials = driver.session().entity_materials().clone();

    for _ in 0..8 {
        driver
            .session_mut()
            .view_mut()
            .camera_mut()
            .orbit(0.25, 0.05);
        let cam = *driver.session().view().camera();
        let matrix = cam.view_projection(viewport).expect("vp");
        renderer.set_camera(&cam);
        renderer.apply_entity_materials(&scene, &materials);
        let pixels = renderer.render(&mesh, matrix);
        assert!(
            pixels.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
            "orbited frame must remain visible"
        );
    }
}

/// Full 477-body `radial_5_aircraft_engine.rs` orbit & motion benchmark.
/// Run with: `cargo test --release --offline --locked -p cadio-app --test gpu_display radial_engine_orbit_and_motion_profile -- --ignored --nocapture`
#[test]
#[ignore = "heavy 477-body release benchmark"]
fn radial_engine_orbit_and_motion_profile() {
    let Some(renderer) = Renderer::new(1280, 800) else {
        return;
    };
    let t_load = Instant::now();
    let mut driver = load_radial_engine();
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;

    let viewport = Viewport::new(1280.0, 800.0);
    let bounds = driver.session().scene_bounds().expect("scene bounds");
    {
        let cam = driver.session_mut().view_mut().camera_mut();
        cam.set_named_view(NamedView::Iso);
        cam.fit(bounds, viewport);
    }

    let t_scene = Instant::now();
    let scene = driver.session().scene_shared();
    let scene_ms = t_scene.elapsed().as_secs_f64() * 1000.0;
    let drawn_count = scene.iter().filter(|e| cadio_app::gpu::drawn(e)).count();
    let face_count: usize = scene.iter().map(|e| e.faces.len()).sum();
    let band_count: usize = scene.iter().map(|e| e.bands.len()).sum();
    let edge_count: usize = scene.iter().map(|e| e.edges.len()).sum();
    let flat_scene: Vec<cadio_viewer::SceneEntity> = scene.iter().map(|e| (**e).clone()).collect();

    let camera = *driver.session().view().camera();
    let t_upload = Instant::now();
    let mut mesh = renderer.upload_studio_shared(&scene, &camera, viewport, false);
    let initial_upload_ms = t_upload.elapsed().as_secs_f64() * 1000.0;

    renderer.set_parts(true, true);
    renderer.set_ground_shadow(true);
    renderer.set_camera(&camera);
    let entity_materials = driver.session().entity_materials().clone();
    renderer.apply_entity_materials(&flat_scene, &entity_materials);

    let lod_key = |c: &cadio_viewer::CameraState, vp: Viewport| {
        (
            (c.distance().max(1.0e-4).log2() * 2.0).round() as i32,
            vp.width.max(vp.height).round() as u32 / 64,
            c.projection() == cadio_viewer::Projection::Orthographic,
        )
    };
    let mut cached_lod = lod_key(&camera, viewport);
    let mut prev_density = Renderer::density_shared(&scene, &camera, viewport);
    let mut prev_edge_density = Renderer::edge_density_shared(&scene, &camera, viewport);
    let mut density_rebuilds = 0usize;
    let mut density_ms_total = 0.0;
    let mut upload_ms_total = 0.0;
    let mut mat_ms_total = 0.0;
    let mut render_ms_total = 0.0;

    for step in 0..30 {
        driver
            .session_mut()
            .view_mut()
            .camera_mut()
            .orbit(0.08, if step % 2 == 0 { 0.02 } else { -0.01 });
        let cam = *driver.session().view().camera();
        let matrix = cam.view_projection(viewport).expect("vp matrix");

        let t0 = Instant::now();
        let lod = lod_key(&cam, viewport);
        let rebuild = if lod != cached_lod {
            cached_lod = lod;
            let d = Renderer::density_shared(&scene, &cam, viewport);
            let ed = Renderer::edge_density_shared(&scene, &cam, viewport);
            let changed = d != prev_density || ed != prev_edge_density;
            prev_density = d;
            prev_edge_density = ed;
            changed
        } else {
            false
        };
        density_ms_total += t0.elapsed().as_secs_f64() * 1000.0;

        if rebuild {
            density_rebuilds += 1;
            let tu = Instant::now();
            mesh = renderer.upload_studio_shared(&scene, &cam, viewport, false);
            upload_ms_total += tu.elapsed().as_secs_f64() * 1000.0;
        }

        let tm = Instant::now();
        renderer.set_camera(&cam);
        renderer.apply_entity_materials(&flat_scene, &entity_materials);
        mat_ms_total += tm.elapsed().as_secs_f64() * 1000.0;

        let tr = Instant::now();
        let _pixels = renderer.render(&mesh, matrix);
        render_ms_total += tr.elapsed().as_secs_f64() * 1000.0;
    }

    let mut param_ms_total = 0.0;
    let mut motion_scene_ms_total = 0.0;
    let mut motion_upload_ms_total = 0.0;
    let mut motion_render_ms_total = 0.0;
    let mut incremental_hits = 0usize;
    let mut prev_scene = scene;
    let motion_frames = 10usize;
    for step in 1..=motion_frames {
        let angle = (step as f64) * 15.0;
        let tp = Instant::now();
        let fast = driver
            .session_mut()
            .try_set_motion_parameter("crank_deg", angle)
            .expect("set crank_deg");
        assert!(fast, "crank_deg motion update must take fast path");
        param_ms_total += tp.elapsed().as_secs_f64() * 1000.0;

        let ts = Instant::now();
        let motion_scene = driver.session().scene_shared();
        motion_scene_ms_total += ts.elapsed().as_secs_f64() * 1000.0;

        let cam = *driver.session().view().camera();
        let matrix = cam.view_projection(viewport).expect("vp matrix");
        let tu = Instant::now();
        let updated = renderer.update_studio_shared(
            &mut mesh,
            &prev_scene,
            &motion_scene,
            &cam,
            viewport,
            false,
        );
        if updated {
            incremental_hits += 1;
        } else {
            mesh = renderer.upload_studio_shared(&motion_scene, &cam, viewport, false);
        }
        motion_upload_ms_total += tu.elapsed().as_secs_f64() * 1000.0;

        let tr = Instant::now();
        let _pixels = renderer.render(&mesh, matrix);
        motion_render_ms_total += tr.elapsed().as_secs_f64() * 1000.0;
        prev_scene = motion_scene;
    }

    let cpu_motion_ms =
        (param_ms_total + motion_scene_ms_total + motion_upload_ms_total) / (motion_frames as f64);
    let motion_avg_total = cpu_motion_ms + motion_render_ms_total / (motion_frames as f64);
    eprintln!(
        "=== RADIAL ENGINE PROFILE (1280x800, {} entities, {} faces, {} bands, {} edges, {} verts, {} edge_segs) ===\n\
         load={:.1}ms, initial_scene={:.1}ms, initial_upload={:.1}ms\n\
         ORBIT (30 frames): density_rebuilds={}/30, density={:.2}ms/f, upload={:.2}ms/f, mat_sync={:.2}ms/f, gpu_render+readback={:.2}ms/f, total={:.2}ms/f\n\
         MOTION ({} frames, incremental={}/{}): set_param={:.2}ms/f, scene={:.2}ms/f, upload={:.2}ms/f, cpu_update={:.2}ms/f, gpu_render+readback={:.2}ms/f, total={:.2}ms/f",
        drawn_count,
        face_count,
        band_count,
        edge_count,
        mesh.vertex_count(),
        mesh.edge_segments(),
        load_ms,
        scene_ms,
        initial_upload_ms,
        density_rebuilds,
        density_ms_total / 30.0,
        upload_ms_total / 30.0,
        mat_ms_total / 30.0,
        render_ms_total / 30.0,
        (density_ms_total + upload_ms_total + mat_ms_total + render_ms_total) / 30.0,
        motion_frames,
        incremental_hits,
        motion_frames,
        param_ms_total / (motion_frames as f64),
        motion_scene_ms_total / (motion_frames as f64),
        motion_upload_ms_total / (motion_frames as f64),
        cpu_motion_ms,
        motion_render_ms_total / (motion_frames as f64),
        motion_avg_total,
    );
    assert_eq!(
        density_rebuilds, 0,
        "pure camera orbit must not rebuild GPU mesh"
    );
    assert_eq!(
        incremental_hits, motion_frames,
        "all motion frames must take incremental GPU update path"
    );
    assert!(
        motion_upload_ms_total / (motion_frames as f64) < initial_upload_ms,
        "incremental motion upload ({:.2} ms/f) must beat full initial upload ({:.2} ms)",
        motion_upload_ms_total / (motion_frames as f64),
        initial_upload_ms
    );
}

#[test]
fn incremental_gpu_mesh_update_matches_full_upload_across_motion_steps() {
    let Some(renderer) = Renderer::new(320, 240) else {
        return;
    };
    let mut driver = Driver::new();
    let def_a = driver
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 10.0, "above": 10.0 }),
        )
        .unwrap()
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let def_b = driver
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 30.0, "height": 6.0, "above": 6.0 }),
        )
        .unwrap()
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ_a = driver
        .call(
            cadio_model::commands::OCCURRENCE,
            serde_json::json!({ "definition": def_a, "x": 0.0, "y": 0.0, "z": 0.0 }),
        )
        .unwrap()
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ_b = driver
        .call(
            cadio_model::commands::OCCURRENCE,
            serde_json::json!({ "definition": def_b, "x": 0.0, "y": 0.0, "z": 0.0 }),
        )
        .unwrap()
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    driver
        .call(
            cadio_model::commands::MATE,
            serde_json::json!({
                "id": "rev",
                "parent": { "entity": occ_a, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                "child": { "entity": occ_b, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                "kind": { "kind": "revolute", "angle": 0.0 }
            }),
        )
        .unwrap();
    let mate_rec = driver
        .session()
        .program()
        .iter()
        .find(|r| r.command == cadio_model::commands::MATE)
        .unwrap()
        .id
        .clone();
    driver
        .call(
            "doc.set_parameter",
            serde_json::json!({ "name": "crank_deg", "expr": "0" }),
        )
        .unwrap();
    driver
        .call(
            "doc.bind_parameter",
            serde_json::json!({ "target": format!("{mate_rec}.kind.angle"), "expr": "crank_deg" }),
        )
        .unwrap();

    let viewport = Viewport::new(320.0, 240.0);
    let bounds = driver.session().scene_bounds().expect("bounds");
    {
        let cam = driver.session_mut().view_mut().camera_mut();
        cam.set_named_view(NamedView::Iso);
        cam.fit(bounds, viewport);
    }
    let cam = *driver.session().view().camera();
    let matrix = cam.view_projection(viewport).expect("vp");
    let mut prev_scene = driver.session().scene();
    let mut mesh = renderer.upload(&prev_scene, &cam, viewport);
    renderer.set_parts(true, true);
    renderer.set_ground_shadow(true);
    renderer.set_camera(&cam);

    for step in 1..=5 {
        let angle = (step as f64) * 30.0;
        let fast = driver
            .session_mut()
            .try_set_motion_parameter("crank_deg", angle)
            .expect("fast motion param");
        assert!(fast);
        let next_scene = driver.session().scene();
        let updated =
            renderer.update_studio(&mut mesh, &prev_scene, &next_scene, &cam, viewport, false);
        assert!(updated, "incremental update must succeed");
        let inc_pixels = renderer.render(&mesh, matrix);
        let full_mesh = renderer.upload(&next_scene, &cam, viewport);
        let full_pixels = renderer.render(&full_mesh, matrix);
        assert_eq!(
            inc_pixels, full_pixels,
            "incremental GPU mesh update must match full upload pixel-for-pixel at step {step}"
        );
        prev_scene = next_scene;
    }
}
