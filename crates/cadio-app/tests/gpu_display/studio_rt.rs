//! Studio RT progressive GPU path-tracer integration tests.

use serde_json::{Value, json};

use cadio_app::agent::{Host, Request, Response};
use cadio_app::gpu::pathtrace::{ProgressiveStep, StudioPathTracer, render_studio_rt};
use cadio_app::session::{CaptureStyle, MaterialPreset};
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

fn unbase64(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let index = |byte: u8| {
        alphabet
            .iter()
            .position(|candidate| *candidate == byte)
            .expect("valid base64 character") as u32
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let mut packed = 0u32;
        let mut padding = 0;
        for (place, byte) in chunk.iter().enumerate() {
            if *byte == b'=' {
                padding += 1;
                packed <<= 6;
            } else {
                packed |= index(*byte) << (18 - 6 * place);
            }
        }
        out.push((packed >> 16) as u8);
        if padding < 2 {
            out.push((packed >> 8) as u8);
        }
        if padding < 1 {
            out.push(packed as u8);
        }
    }
    out
}

fn host_with_plate() -> Host {
    let mut host = Host::new();
    let made = call(
        &mut host,
        "doc.create_body",
        json!({ "width": 20.0, "height": 12.0, "below": 5.0, "above": 5.0 }),
    );
    assert!(made.ok, "{made:?}");
    let mat = call(
        &mut host,
        "view.material",
        json!({ "material": "aluminum" }),
    );
    assert!(mat.ok, "{mat:?}");
    host
}

#[test]
fn view_render_mode_switches_and_toggles() {
    let mut host = host_with_plate();

    let to_rt = call(&mut host, "view.render_mode", json!({ "mode": "rt" }));
    assert!(to_rt.ok, "{to_rt:?}");
    let res = to_rt.result.expect("render_mode result");
    assert_eq!(res["mode"], json!("studio_rt"));
    assert_eq!(res["changed"], json!(true));

    // Setting the same mode again reports changed: false.
    let same = call(
        &mut host,
        "view.render_mode",
        json!({ "mode": "studio_rt" }),
    );
    assert!(same.ok, "{same:?}");
    assert_eq!(same.result.expect("result")["changed"], json!(false));

    // Omitting `mode` toggles back to interactive.
    let toggled = call(&mut host, "view.render_mode", json!({}));
    assert!(toggled.ok, "{toggled:?}");
    let res = toggled.result.expect("toggle result");
    assert_eq!(res["mode"], json!("interactive"));
    assert_eq!(res["changed"], json!(true));
}

#[test]
fn studio_rt_capture_produces_shaded_pixels_and_ground_shadow() {
    let mut host = host_with_plate();
    let bg = [210u8, 214u8, 220u8];
    let captured = call(
        &mut host,
        "view.capture",
        json!({
            "width": 256,
            "height": 192,
            "backend": "gpu",
            "render_mode": "rt",
            "spp": 16,
            "background": bg,
        }),
    );
    assert!(captured.ok, "studio_rt capture failed: {captured:?}");
    let result = captured.result.expect("capture result");
    assert_eq!(result["mime"], json!("image/png"));
    assert_eq!(result["width"], json!(256));
    assert_eq!(result["height"], json!(192));

    let png = unbase64(result["data"].as_str().expect("base64 png"));
    let img = image::load_from_memory(&png)
        .expect("decode png")
        .to_rgba8();
    assert_eq!(img.dimensions(), (256, 192));

    // Measure shaded foreground coverage, luminance diversity (highlights/reflections),
    // and ground shadow pixels below the background luminance.
    let corner = img.get_pixel(2, 2).0;
    let bg_luma = 0.2126 * f32::from(corner[0])
        + 0.7152 * f32::from(corner[1])
        + 0.0722 * f32::from(corner[2]);

    let mut non_bg_pixels = 0usize;
    let mut shadow_pixels = 0usize;
    let mut min_luma = 255.0f32;
    let mut max_luma = 0.0f32;

    for pixel in img.pixels() {
        let [r, g, b, a] = pixel.0;
        assert_eq!(a, 255, "studio_rt output must be opaque");
        let diff = (i32::from(r) - i32::from(corner[0])).abs()
            + (i32::from(g) - i32::from(corner[1])).abs()
            + (i32::from(b) - i32::from(corner[2])).abs();
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        if diff > 10 {
            non_bg_pixels += 1;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
            if luma < bg_luma - 12.0 {
                shadow_pixels += 1;
            }
        }
    }

    assert!(
        non_bg_pixels > 2_000,
        "expected substantial shaded model + shadow coverage, got {non_bg_pixels} pixels"
    );
    assert!(
        max_luma - min_luma > 30.0,
        "expected rich studio shading/reflection dynamic range, got {min_luma:.1}..{max_luma:.1}"
    );
    assert!(
        shadow_pixels > 100,
        "expected ground shadow-catcher or shaded dark facets, got {shadow_pixels} pixels"
    );
}

#[test]
fn studio_rt_progressive_accumulation_resets_and_converges_deterministically() {
    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(128.0, 96.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }

    let style = CaptureStyle {
        material: MaterialPreset::Aluminum,
        render_mode: RenderMode::StudioRt,
        spp: 8,
        ground_shadow: true,
        ..CaptureStyle::default()
    };
    let bg = [24, 26, 30];

    // 1. Deterministic headless capture: identical inputs yield identical PNG bytes.
    let cap_a = render_studio_rt(&scene, &camera, 128, 96, bg, &style, 8)
        .expect("GPU path tracer should render");
    let cap_b = render_studio_rt(&scene, &camera, 128, 96, bg, &style, 8)
        .expect("GPU path tracer should render deterministically");
    assert_eq!(
        cap_a.png, cap_b.png,
        "headless studio_rt capture must be deterministic"
    );

    // 2. Dual-mode progressive accumulation contract: idle accumulates, explicit fallback returns
    //    InteractiveFallback, and camera change resets settled sample count.
    let mut tracer = StudioPathTracer::new(128, 96).expect("GPU device available");
    tracer.update_scene(&scene, &camera, viewport, &style, 1);

    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, false),
        ProgressiveStep::Accumulated { sample_count: 1 }
    );
    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, false),
        ProgressiveStep::Accumulated { sample_count: 2 }
    );
    tracer.set_interactive_svgf(false);
    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, true),
        ProgressiveStep::InteractiveFallback
    );
    assert_eq!(tracer.sample_count(), 0);
    tracer.set_interactive_svgf(true);

    // Accumulate again, then orbit camera to verify automatic reset.
    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, false),
        ProgressiveStep::Accumulated { sample_count: 1 }
    );
    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, false),
        ProgressiveStep::Accumulated { sample_count: 2 }
    );
    camera.orbit(0.25, 0.05);
    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, false),
        ProgressiveStep::Accumulated { sample_count: 1 }
    );
}

#[test]
fn studio_rt_micro_surfaces_and_adaptive_denoiser_render_sharply() {
    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [20, 22, 26];

    // Exercise 1-pass tight denoiser (spp >= 32) across procedural triplanar micro-surfaces.
    for preset_name in [
        "brushed_aluminum",
        "carbon_fiber",
        "cast_iron",
        "knurled_steel",
    ] {
        let style = CaptureStyle {
            material_override: Some(preset_name.to_owned()),
            render_mode: RenderMode::StudioRt,
            spp: 32,
            ground_shadow: true,
            dark_theme: Some(true),
            ..CaptureStyle::default()
        };
        let cap = render_studio_rt(&scene, &camera, 96, 72, bg, &style, 32)
            .expect("GPU path tracer should render micro-surface preset");
        let img = image::load_from_memory(&cap.png)
            .expect("decode png")
            .to_rgba8();
        assert_eq!(img.dimensions(), (96, 72));
        assert!(img.pixels().all(|p| p.0[3] == 255));
    }

    // Exercise high-spp denoised Monte Carlo path (spp >= 128).
    let raw_style = CaptureStyle {
        material_override: Some("anodized_red".to_owned()),
        render_mode: RenderMode::StudioRt,
        spp: 128,
        ground_shadow: true,
        dark_theme: Some(true),
        ..CaptureStyle::default()
    };
    let cap_raw = render_studio_rt(&scene, &camera, 48, 36, bg, &raw_style, 128)
        .expect("GPU path tracer should render 128-spp raw path");
    let img_raw = image::load_from_memory(&cap_raw.png)
        .expect("decode png")
        .to_rgba8();
    assert_eq!(img_raw.dimensions(), (48, 36));
    assert!(img_raw.pixels().all(|p| p.0[3] == 255));
}

#[test]
fn studio_rt_batched_render_spp_is_deterministic_and_energy_sane() {
    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [24, 26, 30];
    let style = CaptureStyle {
        material: MaterialPreset::Aluminum,
        render_mode: RenderMode::StudioRt,
        spp: 13,
        ground_shadow: true,
        ..CaptureStyle::default()
    };

    // 13 spp exercises a full 8-spp batch plus a 5-spp remainder batch.
    let cap_a = render_studio_rt(&scene, &camera, 96, 72, bg, &style, 13)
        .expect("GPU path tracer should render batched spp");
    let cap_b = render_studio_rt(&scene, &camera, 96, 72, bg, &style, 13)
        .expect("GPU path tracer should render batched spp deterministically");
    assert_eq!(
        cap_a.png, cap_b.png,
        "batched render_spp must remain deterministic"
    );

    let img = image::load_from_memory(&cap_a.png)
        .expect("decode png")
        .to_rgba8();
    assert_eq!(img.dimensions(), (96, 72));

    let corner = img.get_pixel(1, 1).0;
    let mut sum_luma = 0.0f64;
    let mut non_bg = 0usize;
    let mut min_luma = 255.0f32;
    let mut max_luma = 0.0f32;
    for pixel in img.pixels() {
        let [r, g, b, a] = pixel.0;
        assert_eq!(a, 255, "batched studio_rt output must be opaque");
        let diff = (i32::from(r) - i32::from(corner[0])).abs()
            + (i32::from(g) - i32::from(corner[1])).abs()
            + (i32::from(b) - i32::from(corner[2])).abs();
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        sum_luma += f64::from(luma);
        if diff > 10 {
            non_bg += 1;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
        }
    }
    let mean_luma = sum_luma / f64::from(96 * 72);
    assert!(
        non_bg > 500,
        "expected shaded geometry coverage, got {non_bg}"
    );
    assert!(
        mean_luma > 5.0 && mean_luma < 245.0,
        "expected finite non-degenerate image energy, got mean luma {mean_luma:.1}"
    );
    assert!(
        max_luma - min_luma > 20.0,
        "expected shading dynamic range, got {min_luma:.1}..{max_luma:.1}"
    );
}

#[test]
fn studio_rt_reports_valid_backend_and_falls_back_cleanly() {
    let global_backend = cadio_app::gpu::rt_backend_name();
    assert!(
        matches!(global_backend, "hardware_ray_query" | "software_bvh"),
        "unexpected rt backend `{global_backend}`"
    );

    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [24, 26, 30];

    let mut tracer = StudioPathTracer::new(96, 72).expect("GPU device available");
    let backend = tracer.backend_name();
    assert!(
        matches!(backend, "hardware_ray_query" | "software_bvh"),
        "unexpected tracer backend `{backend}`"
    );

    let style = CaptureStyle {
        material: MaterialPreset::Aluminum,
        render_mode: RenderMode::StudioRt,
        spp: 4,
        ground_shadow: true,
        ..CaptureStyle::default()
    };
    tracer.update_scene(&scene, &camera, viewport, &style, 1);
    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, false),
        ProgressiveStep::Accumulated { sample_count: 1 }
    );

    // A live section plane is routed to the software BVH path on hardware-capable devices too.
    let clipped_style = CaptureStyle {
        section_plane: [1.0, 0.0, 0.0, 0.0],
        ..style
    };
    let clipped = render_studio_rt(&scene, &camera, 64, 48, bg, &clipped_style, 4)
        .expect("section-clipped studio RT capture should render");
    let clipped_img = image::load_from_memory(&clipped.png)
        .expect("decode clipped png")
        .to_rgba8();
    assert_eq!(clipped_img.dimensions(), (64, 48));
    assert!(clipped_img.pixels().all(|pixel| pixel.0[3] == 255));
}

#[test]
fn studio_rt_empty_scene_renders_backdrop_without_hardware_blas() {
    let camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    let style = CaptureStyle {
        render_mode: RenderMode::StudioRt,
        spp: 1,
        ground_shadow: false,
        ..CaptureStyle::default()
    };
    let cap = render_studio_rt(&[], &camera, 48, 36, [24, 26, 30], &style, 1)
        .expect("empty studio RT scene should render its sky backdrop");
    let img = image::load_from_memory(&cap.png)
        .expect("decode empty scene png")
        .to_rgba8();
    assert_eq!(img.dimensions(), (48, 36));
    assert!(img.pixels().all(|pixel| pixel.0[3] == 255));
}

#[test]
fn studio_rt_hybrid_gbuffer_matches_pure_rt_primary_shading() {
    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [24, 26, 30];
    let style = CaptureStyle {
        material: MaterialPreset::Aluminum,
        render_mode: RenderMode::StudioRt,
        spp: 8,
        ground_shadow: true,
        ..CaptureStyle::default()
    };
    let width = 96u32;
    let height = 72u32;
    let mut tracer = StudioPathTracer::new(width, height).expect("GPU device available");
    assert!(tracer.hybrid_gbuffer_enabled());

    tracer.set_hybrid_gbuffer(false);
    let pure = tracer
        .render_spp(&scene, &camera, bg, &style, 8)
        .expect("pure primary-ray RT render");
    tracer.set_hybrid_gbuffer(true);
    let hybrid = tracer
        .render_spp(&scene, &camera, bg, &style, 8)
        .expect("hybrid G-buffer RT render");
    assert_eq!(pure.len(), (width * height * 4) as usize);
    assert_eq!(hybrid.len(), pure.len());

    let pixel_count = (width * height) as usize;
    let mut sum_abs_diff = 0.0f64;
    let mut hybrid_non_bg = 0usize;
    let mut pure_non_bg = 0usize;
    let mut hybrid_min = 255.0f32;
    let mut hybrid_max = 0.0f32;
    let mut hybrid_cx = 0.0f64;
    let mut hybrid_cy = 0.0f64;
    let mut pure_cx = 0.0f64;
    let mut pure_cy = 0.0f64;
    let mut hybrid_edges = 0usize;
    let corner = [f32::from(pure[0]), f32::from(pure[1]), f32::from(pure[2])];
    for y in 0..height {
        for x in 0..width {
            let idx = ((y * width + x) * 4) as usize;
            let p = &pure[idx..idx + 4];
            let h = &hybrid[idx..idx + 4];
            assert_eq!(h[3], 255, "hybrid RT output must be opaque");
            for c in 0..3 {
                sum_abs_diff += f64::from((i32::from(p[c]) - i32::from(h[c])).abs());
            }
            let diffs = [
                (f32::from(h[0]) - corner[0]).abs(),
                (f32::from(h[1]) - corner[1]).abs(),
                (f32::from(h[2]) - corner[2]).abs(),
            ];
            let hybrid_luma =
                0.2126 * f32::from(h[0]) + 0.7152 * f32::from(h[1]) + 0.0722 * f32::from(h[2]);
            if diffs.iter().sum::<f32>() > 10.0 {
                hybrid_non_bg += 1;
                hybrid_min = hybrid_min.min(hybrid_luma);
                hybrid_max = hybrid_max.max(hybrid_luma);
                hybrid_cx += f64::from(x);
                hybrid_cy += f64::from(y);
            }
            let p_diffs = [
                (f32::from(p[0]) - corner[0]).abs(),
                (f32::from(p[1]) - corner[1]).abs(),
                (f32::from(p[2]) - corner[2]).abs(),
            ];
            if p_diffs.iter().sum::<f32>() > 10.0 {
                pure_non_bg += 1;
                pure_cx += f64::from(x);
                pure_cy += f64::from(y);
            }
            if x + 1 < width {
                let right = idx + 4;
                let right_luma = 0.2126 * f32::from(hybrid[right])
                    + 0.7152 * f32::from(hybrid[right + 1])
                    + 0.0722 * f32::from(hybrid[right + 2]);
                if (hybrid_luma - right_luma).abs() > 20.0 {
                    hybrid_edges += 1;
                }
            }
        }
    }
    let mean_abs_diff = sum_abs_diff / (pixel_count * 3) as f64;
    assert!(
        hybrid_non_bg > 1_000,
        "hybrid G-buffer path must shade the model, got {hybrid_non_bg} foreground pixels"
    );
    assert!(
        hybrid_max - hybrid_min > 30.0,
        "hybrid path must preserve shading dynamic range, got {hybrid_min:.1}..{hybrid_max:.1}"
    );
    assert!(
        mean_abs_diff < 10.0,
        "hybrid G-buffer shading must match pure RT, mean abs channel diff {mean_abs_diff:.2}"
    );
    let coverage_delta = hybrid_non_bg.abs_diff(pure_non_bg) as f64 / pixel_count as f64;
    assert!(
        coverage_delta < 0.03,
        "hybrid G-buffer coverage must match pure RT, delta {coverage_delta:.3}"
    );
    let hybrid_centroid = (
        hybrid_cx / hybrid_non_bg as f64,
        hybrid_cy / hybrid_non_bg as f64,
    );
    let pure_centroid = (pure_cx / pure_non_bg as f64, pure_cy / pure_non_bg as f64);
    let centroid_shift = ((hybrid_centroid.0 - pure_centroid.0).powi(2)
        + (hybrid_centroid.1 - pure_centroid.1).powi(2))
    .sqrt();
    assert!(
        centroid_shift < 1.0,
        "hybrid G-buffer must not shift projection, centroid shift {centroid_shift:.2}px"
    );
    assert!(
        hybrid_edges > 80,
        "hybrid G-buffer must preserve crisp shading edges, got {hybrid_edges} edge pixels"
    );
}

#[test]
fn studio_rt_oidn_pfm_roundtrip_and_aces_tonemap() {
    use cadio_app::gpu::pathtrace_oidn::{read_pfm, tonemap_hdr_rgb_to_rgba8, write_pfm};
    let width = 3u32;
    let height = 2u32;
    let data = vec![
        0.0f32, 0.25, 1.0, 2.5, 4.0, 0.125, 20.0, 0.5, 0.75, 0.01, 0.02, 0.03, 1.5, 2.0, 3.0, 0.6,
        0.7, 0.8,
    ];
    let path = std::env::temp_dir().join(format!("cadio-oidn-pfm-{}.pfm", std::process::id()));
    write_pfm(&path, width, height, &data).expect("write PFM");
    let (out_w, out_h, roundtrip) = read_pfm(&path).expect("read PFM");
    let _ = std::fs::remove_file(&path);
    assert_eq!((out_w, out_h), (width, height));
    assert_eq!(roundtrip.len(), data.len());
    for (a, b) in data.iter().zip(roundtrip.iter()) {
        assert!((a - b).abs() <= 1.0e-6, "PFM roundtrip {a} vs {b}");
    }

    let rgba = tonemap_hdr_rgb_to_rgba8(width, height, &data, 1.05);
    assert_eq!(rgba.len(), (width * height * 4) as usize);
    assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
    // Black stays black; values above 1 tonemap into a finite sRGB range.
    let black = tonemap_hdr_rgb_to_rgba8(1, 1, &[0.0, 0.0, 0.0], 1.05);
    assert_eq!(black, vec![0, 0, 0, 255]);
    let bright = tonemap_hdr_rgb_to_rgba8(1, 1, &[8.0, 8.0, 8.0], 1.05);
    assert!(bright[0] > 180);
    let finite = tonemap_hdr_rgb_to_rgba8(1, 1, &[f32::NAN, -2.0, f32::INFINITY], 1.05);
    assert_eq!(finite, vec![0, 0, 0, 255]);
}

#[test]
fn studio_rt_oidn_gpu_unet_weights_and_default_render_are_clean() {
    use cadio_app::gpu::pathtrace_unet::{
        embedded_tza_archive, f16_to_f32, packed_unet_weights, pu_forward_raw, pu_inverse_raw,
        pu_norm_scale, pu_rcp_norm_scale,
    };

    let archive = embedded_tza_archive().expect("embedded rt_hdr_alb_nrm_small.tza parses");
    assert_eq!(archive.tensors.len(), 32);
    assert!(
        archive
            .tensors
            .iter()
            .all(|t| t.values.iter().all(|v| v.is_finite()))
    );
    let tensor = |name: &str| {
        archive
            .tensors
            .iter()
            .find(|t| t.name == name)
            .expect("OIDN tensor present")
    };
    assert_eq!(tensor("enc_conv0.weight").dims, vec![32, 9, 3, 3]);
    assert_eq!(tensor("dec_conv1a.weight").dims, vec![32, 41, 3, 3]);
    assert_eq!(tensor("dec_conv0.weight").dims, vec![3, 32, 3, 3]);
    assert_eq!(tensor("dec_conv0.bias").dims, vec![3]);

    let packed = packed_unet_weights().expect("OIDN weights pack");
    assert_eq!(packed.layers.len(), 16);
    assert_eq!(packed.layers[0].in_c, 9);
    assert_eq!(packed.layers[13].in_c, 41);
    assert_eq!(packed.layers[15].out_c, 3);
    assert!(packed.data.iter().all(|v| v.is_finite()));

    assert_eq!(f16_to_f32(0x3c00), 1.0);
    assert_eq!(f16_to_f32(0x0001), 2.0f32.powi(-24));
    assert!(f16_to_f32(0x7e00).is_nan());
    let x_max = pu_rcp_norm_scale();
    for y in [0.0f32, 1.0e-5, 0.02, 0.5, 1.0, 8.0, 100.0, 65504.0] {
        let encoded = pu_forward_raw(y) * pu_norm_scale();
        let decoded = pu_inverse_raw(encoded * x_max);
        assert!(
            (decoded - y).abs() <= (y * 2.0e-3).max(1.0e-7),
            "PU roundtrip {y} -> {decoded}"
        );
    }

    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let style = CaptureStyle {
        material: MaterialPreset::Aluminum,
        render_mode: RenderMode::StudioRt,
        spp: 13,
        ground_shadow: true,
        ..CaptureStyle::default()
    };
    let bg = [210u8, 214u8, 220u8];
    let cap = render_studio_rt(&scene, &camera, 96, 72, bg, &style, 13)
        .expect("default oidn_gpu render succeeds");
    let env_mode = std::env::var("CADIO_RT_DENOISER").unwrap_or_default();
    if env_mode.trim().is_empty()
        || env_mode.trim().eq_ignore_ascii_case("auto")
        || env_mode.trim().eq_ignore_ascii_case("oidn_gpu")
    {
        assert_eq!(cadio_app::gpu::rt_denoiser_name(), "oidn_gpu");
    }

    let img = image::load_from_memory(&cap.png)
        .expect("decode oidn_gpu png")
        .to_rgba8();
    assert_eq!(img.dimensions(), (96, 72));
    assert!(img.pixels().all(|p| p.0[3] == 255));
    let corner = img.get_pixel(1, 1).0;
    let corner_r = img.get_pixel(94, 1).0;
    let corner_luma = 0.2126 * f32::from(corner[0])
        + 0.7152 * f32::from(corner[1])
        + 0.0722 * f32::from(corner[2]);
    let right_luma = 0.2126 * f32::from(corner_r[0])
        + 0.7152 * f32::from(corner_r[1])
        + 0.0722 * f32::from(corner_r[2]);
    assert!(
        corner_luma > 110.0 && corner_luma < 252.0,
        "studio backdrop should stay cleanly exposed, got luma {corner_luma:.1}"
    );
    assert!(
        (corner_luma - right_luma).abs() < 20.0,
        "studio backdrop gradient should stay smooth, got {corner_luma:.1} vs {right_luma:.1}"
    );
    let mut non_bg = 0usize;
    let mut min_luma = 255.0f32;
    let mut max_luma = 0.0f32;
    let mut sum_luma = 0.0f64;
    for pixel in img.pixels() {
        let [r, g, b, _] = pixel.0;
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        sum_luma += f64::from(luma);
        let diff = (i32::from(r) - i32::from(corner[0])).abs()
            + (i32::from(g) - i32::from(corner[1])).abs()
            + (i32::from(b) - i32::from(corner[2])).abs();
        if diff > 10 {
            non_bg += 1;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
        }
    }
    let mean_luma = sum_luma / f64::from(96 * 72);
    assert!(
        non_bg > 400,
        "expected shaded geometry, got {non_bg} pixels"
    );
    assert!(
        max_luma - min_luma > 25.0,
        "expected shaded dynamic range, got {min_luma:.1}..{max_luma:.1}"
    );
    assert!(
        mean_luma > 30.0 && mean_luma < 250.0,
        "expected finite non-blown image energy, got mean luma {mean_luma:.1}"
    );
}

fn host_with_panel_and_interior_core(panel_material: &str) -> Host {
    let mut host = Host::new();
    // 6mm thick dielectric cover panel elevated along +Z above the interior core.
    let panel = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "panel", "width": 44.0, "height": 34.0, "below": 3.0, "above": 3.0 }),
    );
    assert!(panel.ok, "{panel:?}");
    let panel_id = panel
        .result
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str)
        .expect("panel id")
        .to_owned();
    let placed_panel = call(
        &mut host,
        "doc.place",
        json!({ "id": panel_id, "x": 0.0, "y": 0.0, "z": 14.0 }),
    );
    assert!(placed_panel.ok, "{placed_panel:?}");

    // Interior anodized-red core positioned directly beneath the panel at the origin.
    let core = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "core", "width": 18.0, "height": 16.0, "below": 6.0, "above": 6.0 }),
    );
    assert!(core.ok, "{core:?}");
    let core_id = core
        .result
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str)
        .expect("core id")
        .to_owned();
    let placed_core = call(
        &mut host,
        "doc.place",
        json!({ "id": core_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
    );
    assert!(placed_core.ok, "{placed_core:?}");

    let set_panel = call(
        &mut host,
        "view.material",
        json!({ "entity": panel_id, "material": panel_material }),
    );
    assert!(set_panel.ok, "set panel material failed: {set_panel:?}");
    let set_core = call(
        &mut host,
        "view.material",
        json!({ "entity": core_id, "material": "anodized_red" }),
    );
    assert!(set_core.ok, "set core material failed: {set_core:?}");
    host
}

#[test]
fn studio_rt_openpbr_transparent_presets_transmit_and_tint_cleanly() {
    use cadio_app::gpu::MaterialPreset as GpuPreset;

    // 1. Verify all 5 new/upgraded transparent presets parse, advertise transmission, and render.
    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [210u8, 214u8, 220u8];

    for (name, hyphen_alias) in [
        ("glass", "glass"),
        ("frosted_glass", "frosted-glass"),
        ("tinted_glass", "tinted-glass"),
        ("clear_acrylic", "clear-acrylic"),
        ("frosted_acrylic", "frosted-acrylic"),
    ] {
        let preset = GpuPreset::parse(name).expect("preset parses");
        assert_eq!(GpuPreset::parse(hyphen_alias), Some(preset));
        assert!(preset.is_transmissive(), "{name} must be transmissive");
        let mat = cadio_app::gpu::bvh::GpuMaterial::from_preset(preset);
        assert!(
            mat.transmission > 0.85,
            "{name} transmission={}",
            mat.transmission
        );

        let style = CaptureStyle {
            material_override: Some(name.to_owned()),
            render_mode: RenderMode::StudioRt,
            spp: 8,
            ground_shadow: true,
            ..CaptureStyle::default()
        };
        let cap = render_studio_rt(&scene, &camera, 96, 72, bg, &style, 8)
            .expect("transparent preset should render cleanly");
        let img = image::load_from_memory(&cap.png)
            .expect("decode png")
            .to_rgba8();
        assert_eq!(img.dimensions(), (96, 72));
        assert!(img.pixels().all(|p| p.0[3] == 255));
    }

    // 2. Verify light transmits through a Glass panel onto the red interior core behind it,
    //    and Beer-Lambert volumetric absorption visibly tints TintedGlass green/teal vs clear Glass.
    let render_center_rgb = |panel_mat: &str| -> [f64; 3] {
        let h = host_with_panel_and_interior_core(panel_mat);
        let sc = h.session().scene();
        let mut cam = CameraState::new(cadio_viewer::Vec3::new(0.0, 0.0, 6.0), 75.0);
        cam.set_named_view(NamedView::Front);
        if let Some(bounds) = h.session().scene_bounds() {
            cam.fit(bounds, Viewport::new(96.0, 72.0));
        }
        let style = CaptureStyle {
            entity_materials: h.session().entity_materials().clone(),
            render_mode: RenderMode::StudioRt,
            spp: 16,
            ground_shadow: false,
            ..CaptureStyle::default()
        };
        let cap = render_studio_rt(&sc, &cam, 96, 72, [220, 224, 230], &style, 16)
            .expect("panel + core render succeeds");
        let img = image::load_from_memory(&cap.png)
            .expect("decode png")
            .to_rgba8();
        let mut sum = [0.0f64; 3];
        let mut count = 0.0f64;
        for y in 28..44 {
            for x in 40..56 {
                let px = img.get_pixel(x, y).0;
                sum[0] += f64::from(px[0]);
                sum[1] += f64::from(px[1]);
                sum[2] += f64::from(px[2]);
                count += 1.0;
            }
        }
        [sum[0] / count, sum[1] / count, sum[2] / count]
    };

    let opaque_rgb = render_center_rgb("slate");
    let glass_rgb = render_center_rgb("glass");
    let tinted_rgb = render_center_rgb("tinted_glass");

    // Behind clear Glass, the anodized_red interior core shines through (red significantly
    // stronger than blue, and noticeably redder than behind an opaque Slate barrier).
    let glass_red_excess = glass_rgb[0] - glass_rgb[2];
    let opaque_red_excess = opaque_rgb[0] - opaque_rgb[2];
    assert!(
        glass_red_excess > opaque_red_excess + 15.0,
        "expected red interior core to transmit through Glass: glass={glass_rgb:?}, opaque={opaque_rgb:?}"
    );

    // TintedGlass absorbs red via Beer-Lambert (`attenuation_color = [0.18, 0.62, 0.54]`),
    // shifting the transmitted green/red balance strongly toward green/teal compared to clear Glass.
    let glass_g_minus_r = glass_rgb[1] - glass_rgb[0];
    let tinted_g_minus_r = tinted_rgb[1] - tinted_rgb[0];
    assert!(
        tinted_g_minus_r > glass_g_minus_r + 12.0,
        "expected Beer-Lambert green/teal absorption on TintedGlass: tinted={tinted_rgb:?}, glass={glass_rgb:?}"
    );
}

#[test]
fn studio_rt_progressive_batch_rgba_accumulates_and_resizes_cleanly() {
    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [24, 26, 30];
    let style = CaptureStyle {
        material: MaterialPreset::BrushedAluminum,
        render_mode: RenderMode::StudioRt,
        spp: 8,
        ground_shadow: true,
        ..CaptureStyle::default()
    };

    let mut tracer = StudioPathTracer::new(96, 72).expect("GPU device available");
    tracer.update_scene(&scene, &camera, viewport, &style, 1);

    let mut rgba = Vec::new();
    let step1 = tracer.step_progressive_batch_rgba(&camera, bg, &style, false, 1, &mut rgba);
    assert_eq!(step1, ProgressiveStep::Accumulated { sample_count: 1 });
    assert_eq!(rgba.len(), 96 * 72 * 4);
    assert!(rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255));

    // Second batch reuses the staging buffer and advances accumulation cleanly.
    let step2 = tracer.step_progressive_batch_rgba(&camera, bg, &style, false, 3, &mut rgba);
    assert_eq!(step2, ProgressiveStep::Accumulated { sample_count: 4 });
    assert_eq!(rgba.len(), 96 * 72 * 4);
    let shaded_pixels = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| {
            (i32::from(px[0]) - i32::from(rgba[0])).abs() > 10
                || (i32::from(px[1]) - i32::from(rgba[1])).abs() > 10
                || (i32::from(px[2]) - i32::from(rgba[2])).abs() > 10
        })
        .count();
    assert!(
        shaded_pixels > 100,
        "progressive batch RGBA readback should shade visible geometry (got {shaded_pixels} px)"
    );

    // Resizing invalidates the cached readback buffer and resets accumulation cleanly.
    tracer.resize(64, 48);
    let step3 = tracer.step_progressive_batch_rgba(&camera, bg, &style, false, 2, &mut rgba);
    assert_eq!(step3, ProgressiveStep::Accumulated { sample_count: 2 });
    assert_eq!(rgba.len(), 64 * 48 * 4);
    assert!(rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
}

#[test]
fn studio_rt_svgf_orbit_sequence_has_zero_nans_and_reduces_variance() {
    let host = host_with_panel_and_interior_core("brushed_aluminum");
    let scene = host.session().scene();
    let (width, height) = (128u32, 96u32);
    let viewport = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::new(cadio_viewer::Vec3::new(0.0, 0.0, 6.0), 75.0);
    camera.set_named_view(NamedView::Iso);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [24, 26, 30];
    let style = CaptureStyle {
        entity_materials: host.session().entity_materials().clone(),
        render_mode: RenderMode::StudioRt,
        spp: 64,
        ground_shadow: true,
        dark_theme: Some(true),
        ..CaptureStyle::default()
    };

    let mut tracer = StudioPathTracer::new(width, height).expect("GPU device available");
    tracer.update_scene(&scene, &camera, viewport, &style, 1);

    let mut rgba = Vec::new();
    for frame in 1..=8u32 {
        if frame > 1 {
            camera.orbit(0.035, 0.008);
        }
        let step = tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut rgba);
        assert_eq!(
            step,
            ProgressiveStep::InteractiveSvgf {
                history_frames: frame
            }
        );
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        assert!(
            rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255),
            "SVGF orbit frame {frame} must be opaque"
        );
        if frame == 2 {
            let motion = tracer
                .read_motion_vectors()
                .expect("motion vector texture readback succeeds");
            assert_eq!(motion.len(), (width * height * 4) as usize);
            assert!(
                motion.iter().all(|v| v.is_finite()),
                "motion vectors must never contain NaN/Inf"
            );
            let mut nonzero_geom_mv = 0usize;
            for px in motion.as_chunks::<4>().0 {
                if px[2] > 0.0 && (px[0].abs() + px[1].abs()) > 1.0e-4 {
                    nonzero_geom_mv += 1;
                }
            }
            assert!(
                nonzero_geom_mv > 200,
                "expected non-zero reprojected motion vectors on orbiting geometry, got {nonzero_geom_mv}"
            );
            // Corner sky pixel stays at zero motion so sky never smears or ghosts.
            assert_eq!(motion[0], 0.0);
            assert_eq!(motion[1], 0.0);
            assert_eq!(motion[2], 0.0);
        }
    }

    // Compare frame-to-frame temporal MSE on raw 1-spp (history reset each frame) vs converged
    // SVGF temporal accumulation at the final orbited camera pose.
    let frame_mse = |a: &[u8], b: &[u8]| -> f64 {
        let mut sum = 0.0f64;
        let pixels = a.len() / 4;
        for i in 0..pixels {
            let la = 0.2126 * f64::from(a[i * 4])
                + 0.7152 * f64::from(a[i * 4 + 1])
                + 0.0722 * f64::from(a[i * 4 + 2]);
            let lb = 0.2126 * f64::from(b[i * 4])
                + 0.7152 * f64::from(b[i * 4 + 1])
                + 0.0722 * f64::from(b[i * 4 + 2]);
            let d = la - lb;
            sum += d * d;
        }
        sum / pixels.max(1) as f64
    };

    let mut raw_a = Vec::new();
    let mut raw_b = Vec::new();
    tracer.reset_accumulation();
    assert_eq!(
        tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut raw_a),
        ProgressiveStep::InteractiveSvgf { history_frames: 1 }
    );
    tracer.reset_accumulation();
    assert_eq!(
        tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut raw_b),
        ProgressiveStep::InteractiveSvgf { history_frames: 1 }
    );
    let raw_mse = frame_mse(&raw_a, &raw_b);

    tracer.reset_accumulation();
    let mut svgf_prev = Vec::new();
    let mut svgf_curr = Vec::new();
    for frame in 1..=8u32 {
        std::mem::swap(&mut svgf_prev, &mut svgf_curr);
        assert_eq!(
            tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut svgf_curr),
            ProgressiveStep::InteractiveSvgf {
                history_frames: frame
            }
        );
    }
    let svgf_mse = frame_mse(&svgf_prev, &svgf_curr);
    assert!(
        svgf_mse < raw_mse,
        "SVGF temporal reprojection must reduce frame-to-frame variance vs raw 1-spp: svgf_mse={svgf_mse:.4} raw_mse={raw_mse:.4}"
    );
}

#[test]
fn studio_rt_interactive_orbit_stays_in_rt_on_hw_and_falls_back_on_sw() {
    let host = host_with_plate();
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(96.0, 72.0);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let bg = [24, 26, 30];
    let style = CaptureStyle {
        material: MaterialPreset::BrushedAluminum,
        render_mode: RenderMode::StudioRt,
        spp: 16,
        ground_shadow: true,
        ..CaptureStyle::default()
    };

    let mut tracer = StudioPathTracer::new(96, 72).expect("GPU device available");
    tracer.update_scene(&scene, &camera, viewport, &style, 1);

    let hw_expected = tracer.backend_name() == "hardware_ray_query"
        && !cadio_app::gpu::is_software_adapter()
        && std::env::var("CADIO_RT_INTERACTIVE_RASTER").as_deref() != Ok("1");
    assert_eq!(tracer.supports_interactive_svgf(&style), hw_expected);

    let step1 = tracer.step_progressive(&camera, bg, &style, true);
    if hw_expected {
        assert_eq!(
            step1,
            ProgressiveStep::InteractiveSvgf { history_frames: 1 }
        );
        camera.orbit(0.06, 0.02);
        assert_eq!(
            tracer.step_progressive(&camera, bg, &style, true),
            ProgressiveStep::InteractiveSvgf { history_frames: 2 }
        );
        assert_eq!(tracer.svgf_history_frames(), 2);

        // Motion settle transitions seamlessly to unbiased progressive accumulation.
        assert_eq!(
            tracer.step_progressive(&camera, bg, &style, false),
            ProgressiveStep::Accumulated { sample_count: 1 }
        );
        assert_eq!(
            tracer.step_progressive(&camera, bg, &style, false),
            ProgressiveStep::Accumulated { sample_count: 2 }
        );
    } else {
        assert_eq!(step1, ProgressiveStep::InteractiveFallback);
    }

    // Active section clipping (software BVH path) and explicit opt-out always preserve fallback.
    let clipped = CaptureStyle {
        section_plane: [1.0, 0.0, 0.0, 0.0],
        ..style.clone()
    };
    assert!(!tracer.supports_interactive_svgf(&clipped));
    assert_eq!(
        tracer.step_progressive(&camera, bg, &clipped, true),
        ProgressiveStep::InteractiveFallback
    );

    tracer.set_interactive_svgf(false);
    assert!(!tracer.supports_interactive_svgf(&style));
    assert_eq!(
        tracer.step_progressive(&camera, bg, &style, true),
        ProgressiveStep::InteractiveFallback
    );
}

/// Full 522-body `radial_5_aircraft_engine.rs` Studio RT profiling benchmark.
/// Run with:
/// `cargo test --release --offline --locked -p cadio-app --test gpu_display radial_5_studio_rt_profile -- --ignored --nocapture`
#[test]
#[ignore = "heavy 522-body Studio RT release benchmark"]
fn radial_5_studio_rt_profile() {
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

    let scene = driver.session().scene();
    let drawn_count = scene.iter().filter(|e| cadio_app::gpu::drawn(e)).count();
    let face_rings: usize = scene
        .iter()
        .filter(|e| cadio_app::gpu::drawn(e))
        .map(|e| e.faces.len())
        .sum();
    let band_count: usize = scene
        .iter()
        .filter(|e| cadio_app::gpu::drawn(e))
        .map(|e| e.bands.len())
        .sum();
    let style = CaptureStyle {
        entity_materials: driver.session().entity_materials().clone(),
        render_mode: RenderMode::StudioRt,
        spp: 64,
        ground_shadow: true,
        dark_theme: Some(true),
        ..CaptureStyle::default()
    };
    let bg = [38u8, 41, 47];

    println!("=== Studio RT Radial-5 Profile ===");
    println!(
        "load={load_ms:.1}ms drawn={drawn_count}/{} face_rings={face_rings} bands={band_count} backend={}",
        scene.len(),
        cadio_app::gpu::rt_backend_name(),
    );

    for (label, width, height) in [
        ("1440x900", 1440u32, 900u32),
        ("2880x1800", 2880u32, 1800u32),
    ] {
        let viewport = Viewport::new(width as f32, height as f32);
        let bounds = driver.session().scene_bounds().expect("scene bounds");
        let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 300.0);
        camera.set_named_view(NamedView::Iso);
        camera.fit(bounds, viewport);

        let t_bvh = Instant::now();
        let bvh = BvhScene::from_scene(&scene, &camera, viewport, &style);
        let bvh_ms = t_bvh.elapsed().as_secs_f64() * 1000.0;
        let mem_mb = (bvh.nodes.len() * std::mem::size_of::<GpuBvhNode>()
            + bvh.triangles.len() * std::mem::size_of::<GpuTri>()) as f64
            / (1024.0 * 1024.0);

        let mut tracer = StudioPathTracer::new(width, height).expect("GPU device available");
        let t_up = Instant::now();
        tracer.update_scene(&scene, &camera, viewport, &style, 1);
        let update_ms = t_up.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[{label}] bvh_build={bvh_ms:.1}ms update_scene={update_ms:.1}ms tris={} nodes={} mats={} mem={mem_mb:.1}MB tracer_backend={}",
            bvh.triangle_count,
            bvh.nodes.len(),
            bvh.materials.len(),
            tracer.backend_name(),
        );

        // Warm up once, then measure 2 spp vs 10 spp so cold pipeline compile doesn't skew ms/spp.
        let _ = tracer
            .render_spp(&scene, &camera, bg, &style, 1)
            .expect("warmup render_spp succeeds");
        let mut times = Vec::new();
        for spp in [2u32, 10] {
            let t0 = Instant::now();
            let rgba = tracer
                .render_spp(&scene, &camera, bg, &style, spp)
                .expect("render_spp succeeds");
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(rgba.len(), (width * height * 4) as usize);
            times.push((spp, ms));
            println!("  [{label}] render_spp({spp})={ms:.1}ms");
        }
        let ms_per_spp = (times[1].1 - times[0].1) / 8.0;
        println!("  [{label}] hw_gpu_ms_per_spp={ms_per_spp:.1}ms (delta 10spp-2spp)");

        // Also exercise the software Compute BVH path (used by NSH desktop viewports without
        // experimental ray-query) using a non-clipping far section plane to force `software_bvh`.
        let sw_style = CaptureStyle {
            section_plane: [0.0, 0.0, 1.0, 1.0e5],
            ..style.clone()
        };
        let _ = tracer
            .render_spp(&scene, &camera, bg, &sw_style, 1)
            .expect("sw warmup succeeds");
        let t_sw2 = Instant::now();
        let _ = tracer
            .render_spp(&scene, &camera, bg, &sw_style, 2)
            .expect("sw 2spp succeeds");
        let sw2_ms = t_sw2.elapsed().as_secs_f64() * 1000.0;
        let t_sw10 = Instant::now();
        let _ = tracer
            .render_spp(&scene, &camera, bg, &sw_style, 10)
            .expect("sw 10spp succeeds");
        let sw10_ms = t_sw10.elapsed().as_secs_f64() * 1000.0;
        println!(
            "  [{label}] sw_bvh({}): render_spp(2)={sw2_ms:.1}ms render_spp(10)={sw10_ms:.1}ms sw_gpu_ms_per_spp={:.1}ms",
            tracer.backend_name(),
            (sw10_ms - sw2_ms) / 8.0
        );
    }
}
