//! Same-name texture reload through the material command and GPU outputs.
use cadio_app::agent::{Host, Request};
use cadio_app::gpu::pathtrace::{
    ProgressiveStep, StudioPathTracer,
    reference::{Region, Rig, Shot, integrate},
};
use cadio_app::session::CaptureStyle;
use cadio_viewer::{CameraState, Projection, RenderMode, Viewport};
use serde_json::json;

fn check_finish(pixels: &[u8], blue: bool) -> [i32; 3] {
    let sample = |center: usize| {
        let mut sum = [0; 3];
        for y in 19..29 {
            for x in center - 5..center + 5 {
                for c in 0..3 {
                    sum[c] += i32::from(pixels[(96 * y + x) * 4 + c]);
                }
            }
        }
        sum.map(|v| v / 100)
    };
    let [r, _, b] = sample(25);
    let contrast = if blue { b - r } else { r - b };
    assert!(contrast > 35, "blue={blue}, R={r}, B={b}");
    sample(71)
}

#[test]
fn glint_physical_pack_reload_motion_settle_still_and_raw_reference() {
    let mut host = Host::new();
    let dir = std::env::temp_dir().join(format!("glint-physical-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let make = |id: &str, params| Request {
        id: id.into(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: vec![dir.clone()],
    };
    let body = host.call(make(
        "doc.create_body",
        json!({"width":20,"height":12,"below":5,"above":5}),
    ));
    assert!(body.ok, "{body:?}");
    let mut scene = host.session().rt_scene_shared().as_ref().clone();
    let mut control = scene.instances[0].clone();
    control.body_id = 2;
    control.entity_id = "control".into();
    control.transform[3] += 12.;
    scene.instances[0].transform[3] -= 12.;
    scene.instances.push(control);
    let scene = std::sync::Arc::new(scene);
    let mut camera = CameraState::new(host.session().scene_bounds().unwrap().center(), 40.);
    camera.set_projection(Projection::Orthographic);
    let viewport = Viewport::new(96., 48.);
    let mut tracer = StudioPathTracer::new(96, 48).unwrap();
    let bg = [30; 3];
    let mut controls = Vec::new();
    let mut material_key = None;
    for (blue, rgb, roughness) in [(false, [240, 8, 8], 32), (true, [8, 8, 240], 225)] {
        image::RgbImage::from_pixel(8, 8, image::Rgb(rgb))
            .save(dir.join("albedo.png"))
            .unwrap();
        image::GrayImage::from_pixel(8, 8, image::Luma([roughness]))
            .save(dir.join("roughness.png"))
            .unwrap();
        let loaded = host.call(make(
            "view.material",
            json!({
                "entity":scene.instances[0].entity_id,"material":"probe","pack_dir":dir,
            }),
        ));
        assert!(loaded.ok, "{loaded:?}");
        let style = CaptureStyle {
            entity_materials: host.session().entity_materials().clone(),
            pbr_packs: host.session().view().pbr_packs().clone(),
            render_mode: RenderMode::StudioRt,
            ground_shadow: false,
            ..Default::default()
        };
        // Deliberately hold the caller's generation and all scalar parameters constant.
        tracer.update_scene_instanced(scene.clone(), &camera, viewport, &style, 0);
        assert_eq!(tracer.sample_count(), 0);
        let mut pixels = vec![];
        assert_eq!(
            tracer.step_interactive_svgf_rgba(&camera, bg, &style, 1, &mut pixels),
            ProgressiveStep::InteractiveSvgf { history_frames: 1 }
        );
        if let Some(guide) = tracer.primary_guides() {
            assert_ne!(
                material_key.replace(guide.material_key),
                Some(guide.material_key)
            );
        }
        check_finish(&pixels, blue);
        assert_eq!(
            tracer.step_progressive_batch_rgba(&camera, bg, &style, false, 4, &mut pixels),
            ProgressiveStep::Accumulated { sample_count: 4 }
        );
        check_finish(&pixels, blue);
        let still = tracer
            .render_spp_instanced(scene.clone(), &camera, bg, &style, 8)
            .unwrap();
        controls.push(check_finish(&still, blue));
        let hdr = tracer.read_hdr_accum().unwrap();
        let mut dark = style.clone();
        dark.dark_theme = Some(false);
        tracer
            .render_spp_instanced(scene.clone(), &camera, bg, &dark, 8)
            .unwrap();
        let alternate = tracer.read_hdr_accum().unwrap();
        let center = 4 * (24 * 96 + 25);
        assert_eq!(hdr[center..center + 3], alternate[center..center + 3]);
        let shot = Shot {
            scene: &scene,
            camera: &camera,
            size: [16, 8],
            background: bg,
            style: &style,
            rig: Rig::Studio,
        };
        let region = Region {
            pixels: &[68],
            control: None,
        };
        let raw = integrate(&shot, &[region], 512).unwrap();
        for batch in raw.batches() {
            let [r, _, b] = batch.rgb[68];
            assert!(if blue { b > r * 2. } else { r > b * 2. }, "{r} {b}");
        }
        if !blue {
            continue;
        }
        // Isolate the two data maps: changing tint alone cannot pass these checks.
        for normal in [false, true] {
            let mut varied = style.clone();
            let pack =
                std::sync::Arc::make_mut(&mut varied.pbr_packs.get_mut("probe").unwrap().pack);
            if normal {
                for texel in pack.normal_mips.chunks_exact_mut(4) {
                    texel.copy_from_slice(&[70, 190, 218, 255]);
                }
            } else {
                for texel in pack.mra_mips.chunks_exact_mut(4) {
                    texel[0] = 32;
                }
            }
            tracer
                .render_spp_instanced(scene.clone(), &camera, bg, &varied, 8)
                .unwrap();
            let changed = tracer.read_hdr_accum().unwrap();
            let delta: f32 = (20..28)
                .flat_map(|y| (21..29).map(move |x| 4 * (96 * y + x) + 2))
                .map(|i: usize| (changed[i] - hdr[i]).abs())
                .sum();
            assert!(delta > 0.1, "normal={normal}, blue delta={delta}");
        }
        // Put a finite red area emitter outside the measured patch. A zero-emission
        // duplicate in the light path occludes it without covering the camera ray.
        let mut lit = style;
        std::sync::Arc::make_mut(&mut lit.pbr_packs.get_mut("probe").unwrap().pack).emission =
            [12., 0., 0.];
        let mut measure = |z, blocked| {
            let mut rig = scene.as_ref().clone();
            rig.instances[0].transform[3] += 9.;
            rig.instances[0].transform[11] += z;
            if blocked {
                let mut flag = rig.instances[1].clone();
                flag.entity_id = "flag".into();
                flag.body_id = 3;
                flag.transform[3] -= 13.;
                flag.transform[11] += 12.;
                rig.instances.push(flag);
            }
            tracer
                .render_spp_instanced(rig.into(), &camera, bg, &lit, 32)
                .unwrap();
            let image = tracer.read_hdr_accum().unwrap();
            (20..28)
                .flat_map(|y| (69..73).map(move |x| 4 * (96 * y + x)))
                .map(|i: usize| image[i] - image[i + 1])
                .sum::<f32>()
                / 32.
        };
        let near = measure(24., false);
        for reduced in [measure(84., false), measure(24., true)] {
            assert!(
                near > reduced + 0.1,
                "red spill: near={near}, reduced={reduced}"
            );
        }
    }
    for channel in 0..3 {
        assert!(
            (controls[0][channel] - controls[1][channel]).abs() <= 2,
            "{controls:?}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
