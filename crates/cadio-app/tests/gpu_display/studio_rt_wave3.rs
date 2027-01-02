//! Studio RT Wave 3 integration tests and release benchmark:
//! - Two-level TLAS/BLAS per-definition hardware instancing parity
//! - Sub-millisecond TLAS-only kinematic update path (`0` BLAS rebuilds)
//! - Exact per-instance world-space motion vectors on moving vs static bodies
//! - ReSTIR DI unbiased energy parity and 1-spp variance reduction

use serde_json::{Value, json};
use std::sync::Arc;

use cadio_app::agent::{Host, Request, Response};
use cadio_app::gpu::pathtrace::{ProgressiveStep, StudioPathTracer};
use cadio_app::gpu::pathtrace_instancing::{InstancedUpdateKind, RtScene};
use cadio_app::session::CaptureStyle;
use cadio_viewer::{CameraState, NamedView, RenderMode, Viewport};

fn call(host: &mut Host, id: &str, params: Value) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    })
}

/// Build an assembly with 1 shared body definition instanced into 4 placed occurrences:
/// 2 static anchors + 2 parameter-driven moving occurrences bound to `shift_x`.
fn host_with_instanced_kinematic_assembly() -> Host {
    let mut host = Host::new();
    let def = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "block_def", "width": 14.0, "height": 14.0, "below": 6.0, "above": 6.0 }),
    );
    assert!(def.ok, "{def:?}");
    let def_id = def.result.as_ref().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let placements = [
        (-22.0, -14.0, 0.0, 0.0),
        (22.0, -14.0, 0.0, 35.0),
        (-12.0, 14.0, 0.0, 15.0),
        (12.0, 14.0, 4.0, -25.0),
    ];
    let mut occ_ids = Vec::new();
    for (x, y, z, spin) in placements {
        let occ = call(
            &mut host,
            cadio_model::commands::OCCURRENCE,
            json!({
                "definition": def_id,
                "x": x,
                "y": y,
                "z": z,
                "spin": spin,
            }),
        );
        assert!(occ.ok, "{occ:?}");
        occ_ids.push(
            occ.result.as_ref().unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }

    // Bind `occ[2].x` and `occ[3].x` to `shift_x` so `doc.set_parameter` takes the
    // placement-only fast path (preserving exact `Arc<Body>` identity).
    let p_init = call(
        &mut host,
        "doc.set_parameter",
        json!({ "name": "shift_x", "expr": "0" }),
    );
    assert!(p_init.ok, "{p_init:?}");

    let occ_records: Vec<String> = host
        .session()
        .program()
        .iter()
        .filter(|r| r.command == cadio_model::commands::OCCURRENCE)
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(occ_records.len(), 4);

    let bind_a = call(
        &mut host,
        "doc.bind_parameter",
        json!({ "target": format!("{}.x", occ_records[2]), "expr": "-12 + shift_x" }),
    );
    assert!(bind_a.ok, "{bind_a:?}");
    let bind_b = call(
        &mut host,
        "doc.bind_parameter",
        json!({ "target": format!("{}.x", occ_records[3]), "expr": "12 + shift_x" }),
    );
    assert!(bind_b.ok, "{bind_b:?}");

    for (idx, occ_id) in occ_ids.iter().enumerate() {
        let mat = match idx {
            0 => "brushed_aluminum",
            1 => "anodized_red",
            2 => "cast_iron",
            _ => "knurled_steel",
        };
        let res = call(
            &mut host,
            "view.material",
            json!({ "entity": occ_id, "material": mat }),
        );
        assert!(res.ok, "{res:?}");
    }
    host
}

#[test]
fn studio_rt_wave3_two_level_instancing_parity_tlas_fast_path_and_motion_vectors() {
    let mut host = host_with_instanced_kinematic_assembly();
    let rt_scene_initial = host.session().rt_scene_shared();
    assert_eq!(
        rt_scene_initial.definitions.len(),
        1,
        "4 occurrences of 1 body must deduplicate to exactly 1 RT definition"
    );
    assert_eq!(
        rt_scene_initial.instances.len(),
        4,
        "all 4 visible occurrences must be present as RT instances"
    );

    let (width, height) = (128u32, 96u32);
    let viewport = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 120.0);
    camera.set_named_view(NamedView::Iso);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [24u8, 26, 30];
    let style = CaptureStyle {
        entity_materials: host.session().entity_materials().clone(),
        render_mode: RenderMode::StudioRt,
        spp: 16,
        ground_shadow: true,
        dark_theme: Some(true),
        ..CaptureStyle::default()
    };

    // 1. Two-level instanced render vs flattened single-instance-per-definition reference parity.
    let flat_entities = host.session().scene();
    let flat_rt_scene = Arc::new(RtScene::from_flat(&flat_entities));
    assert_eq!(flat_rt_scene.definitions.len(), 4);
    assert_eq!(flat_rt_scene.instances.len(), 4);

    let mut tracer_inst = StudioPathTracer::new(width, height).expect("GPU device available");
    let mut tracer_flat = StudioPathTracer::new(width, height).expect("GPU device available");
    // Disable ReSTIR DI for pure geometry/normal/transform parity comparison.
    tracer_inst.set_restir_di(false);
    tracer_flat.set_restir_di(false);

    let inst_rgba = tracer_inst
        .render_spp_instanced(Arc::clone(&rt_scene_initial), &camera, bg, &style, 16)
        .expect("instanced render succeeds");
    let flat_rgba = tracer_flat
        .render_spp_instanced(flat_rt_scene, &camera, bg, &style, 16)
        .expect("flattened reference render succeeds");
    assert_eq!(inst_rgba.len(), flat_rgba.len());

    let mut sum_abs_diff = 0.0f64;
    let mut inst_fg = 0usize;
    let mut flat_fg = 0usize;
    let corner = [inst_rgba[0], inst_rgba[1], inst_rgba[2]];
    for (a, b) in inst_rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(flat_rgba.as_chunks::<4>().0.iter())
    {
        assert_eq!(a[3], 255);
        assert_eq!(b[3], 255);
        for c in 0..3 {
            sum_abs_diff += f64::from((i32::from(a[c]) - i32::from(b[c])).abs());
        }
        let da = (i32::from(a[0]) - i32::from(corner[0])).abs()
            + (i32::from(a[1]) - i32::from(corner[1])).abs()
            + (i32::from(a[2]) - i32::from(corner[2])).abs();
        let db = (i32::from(b[0]) - i32::from(corner[0])).abs()
            + (i32::from(b[1]) - i32::from(corner[1])).abs()
            + (i32::from(b[2]) - i32::from(corner[2])).abs();
        if da > 12 {
            inst_fg += 1;
        }
        if db > 12 {
            flat_fg += 1;
        }
    }
    let pixel_count = (width * height) as usize;
    let mean_abs_diff = sum_abs_diff / (pixel_count * 3) as f64;
    let coverage_delta = inst_fg.abs_diff(flat_fg) as f64 / pixel_count as f64;
    assert!(
        inst_fg > 800,
        "expected substantial instanced geometry coverage, got {inst_fg} px"
    );
    assert!(
        mean_abs_diff < 8.0,
        "two-level TLAS/BLAS render must match flattened reference: mean_abs_diff={mean_abs_diff:.2}"
    );
    assert!(
        coverage_delta < 0.02,
        "two-level TLAS/BLAS silhouette coverage must match flattened reference: delta={coverage_delta:.4}"
    );

    // 2. TLAS-only kinematic fast path (0 BLAS rebuilds) + per-instance kinematic motion vectors.
    let mut tracer = StudioPathTracer::new(width, height).expect("GPU device available");
    let first_kind =
        tracer.update_scene_instanced(Arc::clone(&rt_scene_initial), &camera, viewport, &style, 1);
    let is_hw = tracer.backend_name() == "hardware_ray_query";
    if !is_hw {
        // Software BVH path (e.g. Linux Mesa lavapipe) has no hardware TLAS; still verify
        // instanced scene upload & kinematic step succeed without regression.
        assert_eq!(first_kind, InstancedUpdateKind::FullBuild);
        let moved = call(
            &mut host,
            "doc.set_parameter",
            json!({ "name": "shift_x", "expr": "8.0" }),
        );
        assert!(moved.ok, "{moved:?}");
        let rt_moved = host.session().rt_scene_shared();
        let next_kind = tracer.update_scene_instanced(rt_moved, &camera, viewport, &style, 2);
        assert_eq!(next_kind, InstancedUpdateKind::FullBuild);
        return;
    }

    assert_eq!(first_kind, InstancedUpdateKind::FullBuild);
    let stats_before = tracer
        .hw_instancing_stats()
        .expect("HW instancing stats present");
    assert_eq!(stats_before.unique_blas_count, 1);
    assert_eq!(stats_before.instance_count, 4);
    assert_eq!(stats_before.blas_build_count, 1);
    assert_eq!(stats_before.tlas_update_count, 1);
    assert!(
        stats_before.unique_buffer_bytes < stats_before.flat_equivalent_buffer_bytes,
        "4 instances of 1 definition must save GPU geometry buffer memory: {} vs {}",
        stats_before.unique_buffer_bytes,
        stats_before.flat_equivalent_buffer_bytes
    );

    // Establish SVGF frame 1 at static camera so `prev_view_proj` is valid.
    let mut rgba = Vec::new();
    let step1 = tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
    assert_eq!(
        step1,
        ProgressiveStep::InteractiveSvgf { history_frames: 1 }
    );

    // Move the 2 parameter-bound instances while keeping the camera 100% static!
    let moved = call(
        &mut host,
        "doc.set_parameter",
        json!({ "name": "shift_x", "expr": "7.5" }),
    );
    assert!(moved.ok, "{moved:?}");
    let rt_scene_moved = host.session().rt_scene_shared();
    assert_eq!(
        rt_scene_moved.structure_signature(),
        rt_scene_initial.structure_signature(),
        "placement-only parameter edit must preserve RT structure signature"
    );

    let update_kind =
        tracer.update_scene_instanced(Arc::clone(&rt_scene_moved), &camera, viewport, &style, 2);
    assert_eq!(
        update_kind,
        InstancedUpdateKind::TlasOnly {
            moving_instances: 2,
        },
        "placement-only edit must take TLAS-only fast path for exactly the 2 moved instances"
    );

    let stats_after = tracer
        .hw_instancing_stats()
        .expect("HW instancing stats present");
    assert_eq!(
        stats_after.blas_build_count, stats_before.blas_build_count,
        "TLAS-only fast path must trigger ZERO BLAS rebuilds"
    );
    assert_eq!(
        stats_after.tlas_update_count,
        stats_before.tlas_update_count + 1,
        "TLAS-only fast path must increment tlas_update_count by 1"
    );

    assert_eq!(
        stats_after.resident.instance_upload_bytes - stats_before.resident.instance_upload_bytes,
        2 * size_of::<cadio_app::gpu::pathtrace_instancing::GpuInstance>() as u64
    );

    // Trace frame 2 with STATIC camera: moved bodies must emit non-zero motion vectors, while
    // static bodies and sky stay at zero motion!
    let step2 = tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
    assert_eq!(
        step2,
        ProgressiveStep::InteractiveSvgf { history_frames: 2 },
        "TLAS-only kinematic update must preserve SVGF temporal history"
    );
    let mv_moved = tracer
        .read_motion_vectors()
        .expect("motion vector readback succeeds");
    assert!(
        mv_moved.iter().all(|v| v.is_finite()),
        "per-instance motion vectors must never contain NaN or Inf"
    );
    let mut moving_px = 0usize;
    let mut static_geom_px = 0usize;
    for px in mv_moved.as_chunks::<4>().0 {
        if px[2] > 0.0 {
            let mag = px[0].abs() + px[1].abs();
            if mag > 5.0e-3 {
                moving_px += 1;
            } else if mag < 1.0e-4 {
                static_geom_px += 1;
            }
        }
    }
    assert!(
        moving_px > 100,
        "moved instances must emit non-zero per-instance motion vectors under static camera, got {moving_px} px"
    );
    assert!(
        static_geom_px > 100,
        "static instances/ground must retain zero motion vectors under static camera, got {static_geom_px} px"
    );

    // Trace frame 3 with neither camera nor instances moving: `prepare_motion_for_trace` must
    // reset `cur_to_prev` back to identity so all pixels report zero motion.
    let step3 = tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
    assert_eq!(
        step3,
        ProgressiveStep::InteractiveSvgf { history_frames: 3 }
    );
    let mv_settled = tracer
        .read_motion_vectors()
        .expect("settled motion vector readback succeeds");
    let residual_moving_px = mv_settled
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[2] > 0.0 && (px[0].abs() + px[1].abs()) > 2.0e-3)
        .count();
    assert!(
        residual_moving_px < 10,
        "subsequent static frame must clear per-instance cur_to_prev deltas, got {residual_moving_px} residual px"
    );
}

#[test]
fn studio_rt_wave3_restir_di_unbiased_energy_and_variance_reduction() {
    let host = host_with_instanced_kinematic_assembly();
    let rt_scene = host.session().rt_scene_shared();
    let (width, height) = (128u32, 96u32);
    let viewport = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 120.0);
    camera.set_named_view(NamedView::Iso);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [20u8, 22, 26];
    let style = CaptureStyle {
        entity_materials: host.session().entity_materials().clone(),
        render_mode: RenderMode::StudioRt,
        spp: 64,
        ground_shadow: true,
        dark_theme: Some(true),
        ..CaptureStyle::default()
    };

    let mut tracer = StudioPathTracer::new(width, height).expect("GPU device available");
    tracer.update_scene_instanced(Arc::clone(&rt_scene), &camera, viewport, &style, 1);
    if tracer.backend_name() != "hardware_ray_query" {
        return;
    }

    assert!(
        tracer.restir_pipeline_ready(),
        "ReSTIR DI WGSL pipeline must compile cleanly on hardware ray-query devices"
    );
    assert!(tracer.restir_di_enabled());

    // Build a 64-spp reference image (single-sample NEE averaged over 64 independent samples)
    // and identify foreground geometry pixels via linear luminance deviation from the corner sky.
    tracer.set_restir_di(false);
    let _ = tracer
        .render_spp_instanced(Arc::clone(&rt_scene), &camera, bg, &style, 64)
        .expect("64-spp reference render succeeds");
    let ref_hdr = tracer.read_hdr_accum().expect("HDR readback succeeds");
    assert!(ref_hdr.iter().all(|v| v.is_finite()));

    let corner_ref = [ref_hdr[0], ref_hdr[1], ref_hdr[2]];
    let luma = |rgb: &[f32]| -> f64 {
        0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])
    };
    let fg_indices: Vec<usize> = (0..(width * height) as usize)
        .filter(|&i| {
            let p = &ref_hdr[i * 4..i * 4 + 3];
            (p[0] - corner_ref[0]).abs()
                + (p[1] - corner_ref[1]).abs()
                + (p[2] - corner_ref[2]).abs()
                > 0.04
        })
        .collect();
    assert!(
        fg_indices.len() > 800,
        "expected >800 foreground pixels, got {}",
        fg_indices.len()
    );

    let ref_fg_mean: f64 = fg_indices
        .iter()
        .map(|&i| luma(&ref_hdr[i * 4..i * 4 + 3]))
        .sum::<f64>()
        / fg_indices.len() as f64;

    // Collect 8 consecutive 1-spp interactive frames with ReSTIR DI OFF vs ReSTIR DI ON,
    // measuring raw pre-SVGF linear HDR output (`read_hdr_accum`) on the final 4 warmed frames
    // so we isolate ReSTIR DI's direct-lighting variance reduction without SVGF temporal smoothing.
    let mut measure_mode = |enable_restir: bool| -> (f64, f64, f32) {
        tracer.reset_accumulation();
        tracer.set_restir_di(enable_restir);
        let mut rgba = Vec::new();
        let mut mean_sum = 0.0f64;
        let mut mse_sum = 0.0f64;
        let mut max_luma = 0.0f32;
        let mut measured_frames = 0usize;
        for frame in 1..=8u32 {
            let step = tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
            assert_eq!(
                step,
                ProgressiveStep::InteractiveSvgf {
                    history_frames: frame
                }
            );
            let hdr = tracer.read_hdr_accum().expect("HDR readback succeeds");
            assert!(
                hdr.iter().all(|v| v.is_finite() && *v >= 0.0),
                "linear HDR frame {frame} (restir={enable_restir}) must contain zero NaNs/Infs/negatives"
            );
            if frame >= 5 {
                let mut frame_luma = 0.0f64;
                let mut frame_mse = 0.0f64;
                for &i in &fg_indices {
                    let cur_l = luma(&hdr[i * 4..i * 4 + 3]);
                    let ref_l = luma(&ref_hdr[i * 4..i * 4 + 3]);
                    frame_luma += cur_l;
                    let d = cur_l - ref_l;
                    frame_mse += d * d;
                    max_luma = max_luma.max(cur_l as f32);
                }
                mean_sum += frame_luma / fg_indices.len() as f64;
                mse_sum += frame_mse / fg_indices.len() as f64;
                measured_frames += 1;
            }
        }
        (
            mean_sum / measured_frames as f64,
            mse_sum / measured_frames as f64,
            max_luma,
        )
    };

    let (naive_mean, naive_mse, _naive_max) = measure_mode(false);
    let (restir_mean, restir_mse, restir_max) = measure_mode(true);

    let energy_rel_err = (restir_mean - ref_fg_mean).abs() / ref_fg_mean.max(1.0e-5);
    assert!(
        energy_rel_err < 0.12,
        "ReSTIR DI must preserve unbiased direct-lighting energy vs 64-spp ref: restir_mean={restir_mean:.4}, naive_mean={naive_mean:.4}, ref={ref_fg_mean:.4} (rel_err={energy_rel_err:.3})"
    );
    assert!(
        restir_max < 20.0,
        "ReSTIR DI must clamp fireflies cleanly, got max_luma={restir_max:.2}"
    );
    assert!(
        restir_mse < naive_mse,
        "ReSTIR DI must reduce 1-spp linear HDR MSE vs naive single-sample NEE: restir_mse={restir_mse:.5} vs naive_mse={naive_mse:.5}"
    );
}

#[test]
fn studio_rt_wave3_from_flat_rebuilds_blas_when_geometry_changes_on_same_tracer() {
    // Regression test for P1: two distinct single-body flat scenes rendered sequentially on the
    // same `StudioPathTracer` must allocate distinct definition IDs and trigger a full BLAS
    // rebuild (never falsely hitting `TlasOnly` on stale geometry).
    let mut host_a = Host::new();
    let res_a = call(
        &mut host_a,
        "doc.create_body",
        json!({ "width": 32.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
    );
    assert!(res_a.ok, "{res_a:?}");

    let mut host_b = Host::new();
    let res_b = call(
        &mut host_b,
        "doc.create_body",
        json!({ "width": 8.0, "height": 32.0, "below": 12.0, "above": 12.0 }),
    );
    assert!(res_b.ok, "{res_b:?}");

    let scene_a = host_a.session().scene();
    let scene_b = host_b.session().scene();
    let rt_a = RtScene::from_flat(&scene_a);
    let rt_b = RtScene::from_flat(&scene_b);
    assert_ne!(
        rt_a.definitions[0].definition_id, rt_b.definitions[0].definition_id,
        "consecutive RtScene::from_flat calls must assign globally unique definition IDs"
    );

    let (width, height) = (96u32, 72u32);
    let viewport = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 60.0);
    camera.set_named_view(NamedView::Iso);
    let bg = [24u8, 26, 30];
    let style = CaptureStyle {
        render_mode: RenderMode::StudioRt,
        spp: 4,
        ground_shadow: true,
        dark_theme: Some(true),
        ..CaptureStyle::default()
    };

    let mut tracer = StudioPathTracer::new(width, height).expect("GPU device available");
    tracer.update_scene(&scene_a, &camera, viewport, &style, 1);
    let blas_after_a = tracer.hw_instancing_stats().map(|s| s.blas_build_count);
    let mut rgba_a = Vec::new();
    let _ = tracer.step_progressive_batch_rgba(&camera, bg, &style, false, 4, &mut rgba_a);

    tracer.update_scene(&scene_b, &camera, viewport, &style, 2);
    let blas_after_b = tracer.hw_instancing_stats().map(|s| s.blas_build_count);
    if let (Some(a), Some(b)) = (blas_after_a, blas_after_b) {
        assert!(
            b > a,
            "replacing flat scene geometry must rebuild BLAS (before={a}, after={b})"
        );
    }
    let mut rgba_b = Vec::new();
    let _ = tracer.step_progressive_batch_rgba(&camera, bg, &style, false, 4, &mut rgba_b);

    let changed_pixels = rgba_a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba_b.as_chunks::<4>().0.iter())
        .filter(|(a, b)| {
            (i32::from(a[0]) - i32::from(b[0])).abs()
                + (i32::from(a[1]) - i32::from(b[1])).abs()
                + (i32::from(a[2]) - i32::from(b[2])).abs()
                > 24
        })
        .count();
    assert!(
        changed_pixels > 250,
        "distinct sequential flat scenes must render visibly different geometry, got {changed_pixels} changed px"
    );
}

/// Full 619-body `radial_5_aircraft_engine.rs` Wave 3 profiling benchmark:
/// - Two-level TLAS/BLAS deduplication, build time & VRAM savings vs flattened baseline
/// - Sub-millisecond TLAS-only kinematic update time stepping `crank_deg` (`0 -> 180` deg)
/// - Interactive SVGF + ReSTIR DI orbit ms/frame & 1-spp variance reduction
/// - Settled `64/64 spp` wall time
/// - Cross-device RGBA8 readback + upload overhead on macOS Metal (for OpenSpec interop analysis)
///
/// Run with:
/// `cargo test --release --offline --locked -p cadio-app --test gpu_display radial_5_studio_rt_wave3_benchmark -- --ignored --nocapture`
#[test]
#[ignore = "heavy 619-body Studio RT Wave 3 release benchmark"]
fn radial_5_studio_rt_wave3_benchmark() {
    use cadio_app::gpu::bvh::{BvhScene, GpuBvhNode, GpuTri};
    use cadio_app::session::driver::Driver;
    use std::time::Instant;

    let t_load = Instant::now();
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/showcase/radial_5_aircraft_engine.rs"
    ));
    let mut driver = Driver::new();
    driver
        .call("doc.apply_rust_dsl", json!({ "source": source }))
        .expect("radial_5_aircraft_engine.rs must evaluate");
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;

    let flat_scene = driver.session().scene();
    let rt_scene = driver.session().rt_scene_shared();
    let style = CaptureStyle {
        entity_materials: driver.session().entity_materials().clone(),
        render_mode: RenderMode::StudioRt,
        spp: 64,
        ground_shadow: true,
        dark_theme: Some(true),
        ..CaptureStyle::default()
    };
    let bg = [38u8, 41, 47];

    let (width, height) = (1044u32, 622u32);
    let viewport = Viewport::new(width as f32, height as f32);
    let bounds = driver.session().scene_bounds().expect("scene bounds");
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 300.0);
    camera.set_named_view(NamedView::Iso);
    camera.fit(bounds, viewport);

    println!("=== Studio RT Wave 3 Radial-5 Benchmark ===");
    println!(
        "load={load_ms:.1}ms entities={} rt_defs={} rt_instances={} backend={}",
        flat_scene.len(),
        rt_scene.definitions.len(),
        rt_scene.instances.len(),
        cadio_app::gpu::rt_backend_name(),
    );

    // 1. BEFORE (flattened CPU BVH + single-BLAS equivalent) vs AFTER (two-level TLAS/BLAS).
    let t_flat_bvh = Instant::now();
    let flat_bvh = BvhScene::from_scene(&flat_scene, &camera, viewport, &style);
    let flat_bvh_ms = t_flat_bvh.elapsed().as_secs_f64() * 1000.0;
    let flat_bvh_mb = (flat_bvh.nodes.len() * std::mem::size_of::<GpuBvhNode>()
        + flat_bvh.triangles.len() * std::mem::size_of::<GpuTri>()) as f64
        / (1024.0 * 1024.0);

    let mut tracer_flat = StudioPathTracer::new(width, height).expect("GPU device available");
    let t_flat_up = Instant::now();
    let flat_rt = Arc::new(RtScene::from_flat(&flat_scene));
    let _ = tracer_flat.update_scene_instanced(flat_rt, &camera, viewport, &style, 1);
    let flat_up_ms = t_flat_up.elapsed().as_secs_f64() * 1000.0;

    let mut tracer = StudioPathTracer::new(width, height).expect("GPU device available");
    let t_inst_up = Instant::now();
    let first_kind =
        tracer.update_scene_instanced(Arc::clone(&rt_scene), &camera, viewport, &style, 1);
    let inst_up_ms = t_inst_up.elapsed().as_secs_f64() * 1000.0;
    let stats = tracer
        .hw_instancing_stats()
        .expect("HW instancing stats available on Metal");
    let unique_mb = stats.unique_buffer_bytes as f64 / (1024.0 * 1024.0);
    let flat_equiv_mb = stats.flat_equivalent_buffer_bytes as f64 / (1024.0 * 1024.0);
    let savings_pct = (1.0 - unique_mb / flat_equiv_mb.max(1e-6)) * 100.0;
    println!(
        "[1. Instancing] first={first_kind:?} unique_blas={} instances={} unique_tris={} total_instanced_tris={}",
        stats.unique_blas_count,
        stats.instance_count,
        stats.unique_triangle_count,
        stats.total_instanced_triangle_count,
    );
    println!(
        "[1. Build & VRAM] flat_bvh={flat_bvh_ms:.1}ms ({flat_bvh_mb:.1}MB) flat_hw_build={flat_up_ms:.1}ms | wave3_instanced_build={inst_up_ms:.1}ms unique_vram={unique_mb:.2}MB vs flat_equiv={flat_equiv_mb:.2}MB (saved {savings_pct:.1}%)"
    );

    // 2. TLAS-only kinematic updates stepping `crank_deg` = 30..180 deg.
    let mut scene_gen = 2u64;
    let mut tlas_times = Vec::new();
    let mut session_times = Vec::new();
    let blas_before = stats.blas_build_count;
    for deg in [30.0f64, 60.0, 90.0, 120.0, 150.0, 180.0] {
        let t_sess = Instant::now();
        let fast = driver
            .session_mut()
            .try_set_motion_parameter("crank_deg", deg)
            .expect("crank_deg motion step succeeds");
        assert!(fast, "crank_deg must take fast placement path");
        let next_rt = driver.session().rt_scene_shared();
        let sess_ms = t_sess.elapsed().as_secs_f64() * 1000.0;
        session_times.push(sess_ms);

        let t_tlas = Instant::now();
        let kind = tracer.update_scene_instanced(next_rt, &camera, viewport, &style, scene_gen);
        let tlas_ms = t_tlas.elapsed().as_secs_f64() * 1000.0;
        scene_gen += 1;
        tlas_times.push(tlas_ms);
        assert!(
            matches!(kind, InstancedUpdateKind::TlasOnly { moving_instances } if moving_instances > 0),
            "crank_deg={deg} must hit TLAS-only fast path, got {kind:?}"
        );
    }
    let stats_after_kin = tracer.hw_instancing_stats().unwrap();
    assert_eq!(
        stats_after_kin.blas_build_count, blas_before,
        "kinematic sweep must execute 0 BLAS rebuilds"
    );
    let mean_tlas_ms = tlas_times.iter().sum::<f64>() / tlas_times.len() as f64;
    let min_tlas_ms = tlas_times.iter().copied().fold(f64::INFINITY, f64::min);
    let max_tlas_ms = tlas_times.iter().copied().fold(0.0f64, f64::max);
    let mean_sess_ms = session_times.iter().sum::<f64>() / session_times.len() as f64;
    println!(
        "[2. Kinematic TLAS] 6 steps (30..180 deg): blas_rebuilds=0 tlas_updates={} | tlas_only min={min_tlas_ms:.2}ms mean={mean_tlas_ms:.2}ms max={max_tlas_ms:.2}ms (session_solve+rt_scene mean={mean_sess_ms:.2}ms)",
        stats_after_kin.tlas_update_count - stats.tlas_update_count,
    );

    // Reset crank_deg back to 0 for orbit & settled comparisons.
    let _ = driver
        .session_mut()
        .try_set_motion_parameter("crank_deg", 0.0);
    let rt_zero = driver.session().rt_scene_shared();
    let _ = tracer.update_scene_instanced(rt_zero, &camera, viewport, &style, scene_gen);

    // 3. Interactive SVGF + ReSTIR DI orbit ms/frame & 1-spp HDR variance reduction.
    let mut rgba = Vec::new();
    let mut measure_orbit = |tr: &mut StudioPathTracer, enable_restir: bool| -> (f64, f64) {
        tr.reset_accumulation();
        tr.set_restir_di(enable_restir);
        let mut cam = camera;
        // Warm up pipelines.
        for _ in 0..3 {
            cam.orbit(0.03, 0.005);
            let _ = tr.step_interactive_svgf_rgba(&cam, bg, &style, 1, &mut rgba);
        }
        let n = 20u32;
        let t0 = Instant::now();
        for _ in 0..n {
            cam.orbit(0.03, 0.005);
            let _ = tr.step_interactive_svgf_rgba(&cam, bg, &style, 1, &mut rgba);
        }
        let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
        (avg_ms, 1000.0 / avg_ms)
    };
    let (orbit_no_restir_ms, orbit_no_restir_fps) = measure_orbit(&mut tracer, false);
    let (orbit_restir_ms, orbit_restir_fps) = measure_orbit(&mut tracer, true);
    println!(
        "[3. Orbit {width}x{height}] SVGF-only={orbit_no_restir_ms:.2}ms ({orbit_no_restir_fps:.1} FPS) | SVGF+ReSTIR={orbit_restir_ms:.2}ms ({orbit_restir_fps:.1} FPS)"
    );

    // 1-spp direct-lighting variance vs 64-spp reference on radial-5.
    tracer.set_restir_di(false);
    let rt_cur = driver.session().rt_scene_shared();
    let _ = tracer
        .render_spp_instanced(Arc::clone(&rt_cur), &camera, bg, &style, 64)
        .expect("64-spp radial-5 reference succeeds");
    let ref_hdr = tracer.read_hdr_accum().expect("HDR readback succeeds");
    let corner_ref = [ref_hdr[0], ref_hdr[1], ref_hdr[2]];
    let luma = |rgb: &[f32]| -> f64 {
        0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])
    };
    let fg: Vec<usize> = (0..(width * height) as usize)
        .filter(|&i| {
            let p = &ref_hdr[i * 4..i * 4 + 3];
            (p[0] - corner_ref[0]).abs()
                + (p[1] - corner_ref[1]).abs()
                + (p[2] - corner_ref[2]).abs()
                > 0.03
        })
        .collect();
    let ref_mean = fg
        .iter()
        .map(|&i| luma(&ref_hdr[i * 4..i * 4 + 3]))
        .sum::<f64>()
        / fg.len() as f64;
    for (label, enable) in [("NEE_1spp", false), ("ReSTIR_1spp", true)] {
        tracer.reset_accumulation();
        tracer.set_restir_di(enable);
        let mut mean_acc = 0.0f64;
        let mut mse_acc = 0.0f64;
        for f in 1..=8u32 {
            let _ = tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
            if f >= 5 {
                let hdr = tracer.read_hdr_accum().expect("HDR readback succeeds");
                let mut ml = 0.0f64;
                let mut mse = 0.0f64;
                for &i in &fg {
                    let c = luma(&hdr[i * 4..i * 4 + 3]);
                    let r = luma(&ref_hdr[i * 4..i * 4 + 3]);
                    ml += c;
                    mse += (c - r) * (c - r);
                }
                mean_acc += ml / fg.len() as f64;
                mse_acc += mse / fg.len() as f64;
            }
        }
        println!(
            "[3. Variance] {label}: fg_px={} mean={:.4} (ref={:.4}) 1spp_MSE={:.5}",
            fg.len(),
            mean_acc / 4.0,
            ref_mean,
            mse_acc / 4.0,
        );
    }

    // 4. Settled 64/64 spp wall time at 1044x622 and 1440x900.
    for (label, sw, sh) in [("1044x622", 1044u32, 622u32), ("1440x900", 1440u32, 900u32)] {
        tracer.resize(sw, sh);
        tracer.set_restir_di(true);
        let mut cam_s = camera;
        cam_s.fit(bounds, Viewport::new(sw as f32, sh as f32));
        // Warmup 1 spp.
        let _ = tracer.step_progressive_batch_rgba(&cam_s, bg, &style, false, 1, &mut rgba);
        tracer.reset_accumulation();
        let t64 = Instant::now();
        for _ in 0..8 {
            let _ = tracer.step_progressive_batch_rgba(&cam_s, bg, &style, false, 8, &mut rgba);
        }
        let settled_ms = t64.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[4. Settled 64spp {label}] wall={settled_ms:.1}ms ({:.2} ms/spp)",
            settled_ms / 64.0
        );
    }

    // 5. Measure exact cross-device RGBA8 readback + upload overhead on macOS Metal for design.md.
    for (label, rw, rh) in [
        ("1044x622", 1044u32, 622u32),
        ("1866x1072", 1866u32, 1072u32),
    ] {
        tracer.resize(rw, rh);
        let mut cam_r = camera;
        cam_r.fit(bounds, Viewport::new(rw as f32, rh as f32));
        // Warmup
        let _ = tracer.step_interactive_svgf_rgba(&cam_r, bg, &style, 1, &mut rgba);

        let n = 10u32;
        let t_with_rb = Instant::now();
        for _ in 0..n {
            cam_r.orbit(0.01, 0.0);
            let _ = tracer.step_interactive_svgf_rgba(&cam_r, bg, &style, 1, &mut rgba);
        }
        let with_rb_ms = t_with_rb.elapsed().as_secs_f64() * 1000.0 / f64::from(n);

        // Measure pure CPU->GPU texture upload and pure GPU->CPU readback overhead on Metal.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("Metal adapter available");
        let (dev, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("bench interop copy"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults(),
            ..Default::default()
        }))
        .expect("interop bench device");
        let dst_tex = dev.create_texture(&wgpu::TextureDescriptor {
            label: Some("bench upload target"),
            size: wgpu::Extent3d {
                width: rw,
                height: rh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let t_up = Instant::now();
        for _ in 0..n {
            q.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &dst_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(rw * 4),
                    rows_per_image: Some(rh),
                },
                wgpu::Extent3d {
                    width: rw,
                    height: rh,
                    depth_or_array_layers: 1,
                },
            );
            let _ = dev.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
        }
        let upload_ms = t_up.elapsed().as_secs_f64() * 1000.0 / f64::from(n);

        // Measure pure GPU->CPU readback of an already-rendered Rgba8Unorm texture (empty encoder).
        let copy_bpr = (rw * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let staging = dev.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bench readback staging"),
            size: u64::from(copy_bpr) * u64::from(rh),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let src_tex = dev.create_texture(&wgpu::TextureDescriptor {
            label: Some("bench readback src"),
            size: wgpu::Extent3d {
                width: rw,
                height: rh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut out_tmp = Vec::with_capacity((rw * rh * 4) as usize);
        let t_rb = Instant::now();
        for _ in 0..n {
            let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &src_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(copy_bpr),
                        rows_per_image: Some(rh),
                    },
                },
                wgpu::Extent3d {
                    width: rw,
                    height: rh,
                    depth_or_array_layers: 1,
                },
            );
            q.submit(Some(enc.finish()));
            let slice = staging.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = dev.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            out_tmp.clear();
            let mapped = slice.get_mapped_range().expect("mapped range");
            for row in 0..rh as usize {
                let s = row * copy_bpr as usize;
                out_tmp.extend_from_slice(&mapped[s..s + (rw * 4) as usize]);
            }
            drop(mapped);
            staging.unmap();
        }
        let readback_ms = t_rb.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
        let mb = f64::from(rw * rh * 4) / (1024.0 * 1024.0);
        println!(
            "[5. Interop {label} ({mb:.2}MB)] trace+svgf+restir+readback={with_rb_ms:.2}ms | pure_readback={readback_ms:.2}ms pure_upload={upload_ms:.2}ms total_copy={:.2}ms ({:.1}% of frame)",
            readback_ms + upload_ms,
            ((readback_ms + upload_ms) / with_rb_ms.max(1e-3)) * 100.0
        );
    }
}

#[test]
fn glint_fixed_detail_assembly_edits_only_build_changed_blas() {
    // The full radial engine DSL exceeds libtest's default thread stack in debug builds.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(check_resident_assemblies)
        .unwrap()
        .join()
        .unwrap();
}

fn check_resident_assemblies() {
    if !cadio_app::gpu::pathtrace::shared_device_has_hw_ray_query() {
        eprintln!("Hardware ray queries unavailable. BLAS counts remain unverified.");
        return;
    }
    use cadio_app::session::driver::Driver;
    let mut tracer = StudioPathTracer::new(160, 120).expect("GPU device");
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 300.0);
    let vp = Viewport::new(160., 120.);
    let mut revision = 0;
    for (source, parameter, values, builds) in [
        (
            include_str!("../../../../examples/showcase/coilover_shock_absorber.rs"),
            "travel_mm",
            [19., 38.],
            1,
        ),
        (
            include_str!("../../../../examples/showcase/radial_5_aircraft_engine.rs"),
            "crank_deg",
            [45., 180.],
            0,
        ),
    ] {
        let mut driver = Driver::new();
        driver
            .call("doc.apply_rust_dsl", json!({ "source": source }))
            .unwrap();
        let style = CaptureStyle {
            entity_materials: driver.session().entity_materials().clone(),
            render_mode: RenderMode::StudioRt,
            ..CaptureStyle::default()
        };
        camera.set_named_view(NamedView::Iso);
        camera.fit(driver.session().scene_bounds().unwrap(), vp);
        let bg = [30, 35, 40];
        let mut upload = |rt: &mut StudioPathTracer, scene, style: &CaptureStyle| {
            revision += 1;
            let update = rt.update_scene_instanced(scene, &camera, vp, style, revision);
            (update, rt.hw_instancing_stats().expect("HW scene"))
        };
        let initial = driver.session().rt_scene_shared();
        let (_, mut before) = upload(&mut tracer, initial.clone(), &style);
        tracer.set_hybrid_gbuffer(false);
        for value in values {
            tracer.set_restir_di(true);
            let mut rgba = Vec::new();
            tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
            assert!(
                driver
                    .session_mut()
                    .try_set_focus_parameter_preview(parameter, value)
                    .unwrap()
            );
            let next = driver.session().rt_scene_shared();
            assert_eq!(initial.instances.len(), next.instances.len());
            for (a, b) in initial.instances.iter().zip(&next.instances) {
                assert_eq!(a.entity_id, b.entity_id);
                let old = &initial.definitions[a.definition_index];
                let new = &next.definitions[b.definition_index];
                assert_eq!(
                    old.definition_id != new.definition_id,
                    a.entity_id.contains("coil_spring")
                );
            }
            let (update, after) = upload(&mut tracer, next.clone(), &style);
            let (a, b) = (before.resident, after.resident);
            eprintln!("{parameter}={value}, {update:?}, {b:?}");
            assert_eq!(after.blas_build_count - before.blas_build_count, builds);
            assert_eq!(
                b.tessellated_definitions - a.tessellated_definitions,
                builds
            );
            assert_eq!(
                b.reprojectable_instances,
                after.instance_count - builds as usize
            );
            assert_eq!(tracer.sample_count(), 0);
            assert_eq!(b.material_upload_bytes, a.material_upload_bytes);
            assert_eq!(
                b.geometry_upload_bytes > a.geometry_upload_bytes,
                builds != 0
            );
            if builds == 0 {
                assert!(
                    matches!(update, InstancedUpdateKind::TlasOnly { moving_instances } if moving_instances > 0)
                );
            }
            let step = tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
            assert!(
                matches!(step, ProgressiveStep::InteractiveSvgf {history_frames} if history_frames >= 2)
            );
            assert_eq!(tracer.filtered_history_frames(), 1);
            let motion = tracer.read_motion_vectors().unwrap();
            let pixels = motion.as_chunks::<4>().0;
            assert!(
                pixels
                    .iter()
                    .any(|p| p[2] > 0.0 && p[0].abs() + p[1].abs() < 1e-4)
            );
            if builds != 0 {
                assert!(pixels.iter().any(|p| p[2] < 0.0 && p[3] > 0.0));
            }
            if value == values[0] {
                // Use the default hybrid path for a cold B, then A → B and B → B.
                let mut still = StudioPathTracer::new(160, 120).unwrap();
                let mut capture = |scene| {
                    still
                        .render_spp_instanced(scene, &camera, bg, &style, 4)
                        .unwrap();
                    still.read_hdr_accum().unwrap()
                };
                let expected = capture(next.clone());
                let _ = capture(initial.clone());
                for _ in 0..2 {
                    assert!(capture(next.clone()) == expected, "{parameter}={value}");
                }
            }
            // Same fixed-seed raw integral as an independent cold upload, before display filtering.
            let mut cold = StudioPathTracer::new(160, 120).unwrap();
            cold.set_hybrid_gbuffer(false);
            cold.set_restir_di(false);
            cold.update_scene_instanced(next, &camera, vp, &style, 1);
            let raw = |rt: &mut StudioPathTracer| {
                assert_eq!(
                    rt.step_progressive(&camera, bg, &style, false),
                    ProgressiveStep::Accumulated { sample_count: 1 }
                );
                rt.read_hdr_accum().unwrap()
            };
            tracer.set_restir_di(false);
            let warm = raw(&mut tracer);
            let reference = raw(&mut cold);
            let error = warm
                .iter()
                .zip(&reference)
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>();
            assert!(
                error / (warm.len() as f32) < 1e-4,
                "{parameter}={value}: {error}"
            );
            assert!(warm.as_chunks::<4>().0.iter().any(|p| p[..] != warm[..4]));
            before = tracer.hw_instancing_stats().unwrap();
        }
        let mut finish = style.clone();
        finish.material_override = Some("slate".into());
        let (_, changed) = upload(&mut tracer, driver.session().rt_scene_shared(), &finish);
        assert!(changed.resident.material_upload_bytes > before.resident.material_upload_bytes);
        assert_eq!(changed.tlas_update_count, before.tlas_update_count);
        assert_eq!(
            changed.resident.geometry_upload_bytes,
            before.resident.geometry_upload_bytes
        );
        assert_eq!(changed.resident.reprojectable_instances, 0);
        assert_eq!(tracer.svgf_history_frames(), 0);
        for w in [96, 160, 96, 160] {
            tracer.resize(w, 120);
            assert_eq!(
                tracer.hw_instancing_stats().unwrap().resident,
                changed.resident
            );
        }
        // Isolation repacks the one surviving mesh entirely on the device.
        let id = initial.instances.last().unwrap().entity_id.clone();
        driver.session_mut().view_mut().set_isolated(Some(id));
        let (_, isolated) = upload(&mut tracer, driver.session().rt_scene_shared(), &finish);
        assert_eq!(isolated.instance_count, 1);
        assert_eq!(isolated.blas_build_count, changed.blas_build_count);
        assert!(isolated.resident.geometry_copy_bytes > changed.resident.geometry_copy_bytes);
        assert_eq!(
            isolated.resident.geometry_upload_bytes,
            changed.resident.geometry_upload_bytes
        );
        assert!(isolated.resident.buffer_bytes < changed.resident.buffer_bytes);
        assert_eq!(isolated.resident.reprojectable_instances, 0);
    }
}
