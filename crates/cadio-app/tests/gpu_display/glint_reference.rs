//! Small real-device controls for the raw linear reference, independent of presentation.
use cadio_app::agent::{Host, Request};
use cadio_app::gpu::pathtrace::reference::{Evidence, Region, Rig, Shot, integrate};
use cadio_app::session::{CaptureStyle, MaterialPreset};
use cadio_viewer::{CameraState, NamedView, RenderMode, Viewport};
use serde_json::json;
use sha2::{Digest, Sha256};

#[test]
fn glint_reference_disjoint_replay_controls_and_evidence() {
    let mut host = Host::new();
    let made = host.call(Request {
        id: "doc.create_body".into(),
        params: json!({"width":20,"height":12,"below":5,"above":5}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(made.ok, "{made:?}");
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Front);
    camera.set_z_up(true);
    camera.set_projection(cadio_viewer::Projection::Orthographic);
    camera.fit(
        host.session().scene_bounds().unwrap(),
        Viewport::new(8., 8.),
    );
    let style = CaptureStyle {
        material: MaterialPreset::Aluminum,
        render_mode: RenderMode::StudioRt,
        ground_shadow: false,
        ..Default::default()
    };
    let scene = host.session().rt_scene_shared();
    let mut shot = Shot {
        scene: &scene,
        camera: &camera,
        size: [8, 8],
        background: [255; 3],
        style: &style,
        rig: Rig::Studio,
    };
    let sky = Region {
        pixels: &[0, 1],
        control: None,
    };
    let plate = Region {
        pixels: &[27, 28, 35, 36],
        control: None,
    };
    assert!(integrate(&shot, &[sky], 256).is_err());
    assert!(
        integrate(
            &shot,
            &[Region {
                pixels: &[64],
                ..sky
            }],
            512
        )
        .is_err()
    );
    // A missing or collapsed part must not qualify as converged sky.
    let mut bad = scene.as_ref().clone();
    let mut transform = bad.instances[0].transform;
    for k in [3, 7, 11] {
        transform[k] = 1.0e12; // f32 translation erases the complete plate
    }
    for matrix in [[0.; 12], transform] {
        bad.instances[0].transform = matrix;
        assert!(
            integrate(
                &Shot {
                    scene: &bad,
                    ..shot
                },
                &[sky],
                512
            )
            .is_err()
        );
    }
    bad.instances.clear();
    assert!(
        integrate(
            &Shot {
                scene: &bad,
                ..shot
            },
            &[sky],
            512
        )
        .is_err()
    );

    let a = integrate(&shot, &[sky], 512).unwrap();
    let b = integrate(&shot, &[sky], 512).unwrap();
    assert_eq!(a.batches(), b.batches());
    let [short, full, other] = a.batches();
    assert_eq!([short.spp, full.spp, other.spp], [256, 512, 512]);
    assert!(short.seed + short.spp <= full.seed && full.seed + full.spp <= other.seed);
    assert_ne!(full.rgb, other.rgb);
    assert_eq!(
        a.reference().unwrap()[27][0],
        (full.rgb[27][0] + other.rgb[27][0]) * 0.5
    );
    verify_bundle(&a, &[sky]);

    // A small, noisy foreground mask must not be diluted by the deterministic backdrop.
    let irregular = Region {
        pixels: &[0, 7, 27, 28, 36, 55],
        control: None,
    };
    let regions = [sky, plate, irregular];
    let noisy = integrate(&shot, &regions, 1024).unwrap();
    verify_bundle(&noisy, &regions);
    assert_eq!(noisy.batches()[1].spp, 1024);
    assert!(noisy.scores()[0].passed && !noisy.scores()[1].passed);
    assert!(noisy.reference().is_none());
    assert_ne!(
        noisy.batches()[1].rgb,
        full.rgb,
        "doubling must extend the counter range"
    );
    let mut glass = style.clone();
    glass.material_override = Some("missing_pack".into());
    assert!(
        integrate(
            &Shot {
                style: &glass,
                ..shot
            },
            &[sky],
            512
        )
        .is_err()
    );
    glass
        .entity_materials
        .insert(scene.instances[0].entity_id.clone(), "tinted_glass".into());
    let tint = integrate(
        &Shot {
            style: &glass,
            ..shot
        },
        &[sky],
        512,
    )
    .unwrap();
    let [r, g, b] = tint.reference().unwrap()[27];
    assert!(
        g > r && b > r,
        "tinted glass must absorb red: {:?}",
        [r, g, b]
    );
    shot.rig = Rig::DiffuseFurnace { radiance: 1.0 };
    let unit = Region {
        control: Some(([1.; 3], 0.01)),
        ..plate
    };
    assert!(
        integrate(&shot, &[unit], 512)
            .unwrap()
            .reference()
            .is_some()
    );
    // A constant gain error can agree across A, B and C and still fail the analytic control.
    shot.rig = Rig::DiffuseFurnace { radiance: 32.0 };
    let biased = integrate(&shot, &[unit], 512).unwrap();
    assert!(biased.batches()[1].rgb[27][0] > 31.9);
    assert!(biased.scores()[0].b_vs_c <= 0.002 && biased.scores()[0].a_vs_bc <= 0.002);
    assert!(biased.reference().is_none());
    shot.rig = Rig::DiffuseFurnace {
        radiance: f32::INFINITY,
    };
    assert!(integrate(&shot, &[unit], 512).is_err());
    // Front view is normal to the 12-mm slab. Isolate internal transmission with equal IOR.
    shot.rig = Rig::AbsorptionSlab {
        color: [0.25, 0.5, 0.75],
        distance: 6.0,
    };
    let beer = Region {
        control: Some(([0.25_f32, 0.5, 0.75].map(|c| c.powf(12.0 / 6.0)), 0.01)),
        ..plate
    };
    // The analytic rig replaces the original opaque preset before support checks.
    let inside = CameraState::new(cadio_viewer::Vec3::ZERO, 1.);
    assert!(
        integrate(
            &Shot {
                camera: &inside,
                ..shot
            },
            &[sky],
            512
        )
        .is_err()
    );
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":6,"height":4,"above":1,"below":1}),
        ),
        ("doc.place", json!({"id":"f2","x":0,"y":0,"z":0})),
    ] {
        let response = host.call(Request {
            id: id.into(),
            params,
            token: String::new(),
            if_revision: None,
            allow_paths: Vec::new(),
        });
        assert!(response.ok, "{response:?}");
    }
    let nested = host.session().rt_scene_shared();
    let mut media = style.clone();
    media.entity_materials.insert("f1".into(), "glass".into());
    media
        .entity_materials
        .insert("f2".into(), "clear_acrylic".into());
    let two_media = Shot {
        scene: &nested,
        style: &media,
        rig: Rig::Studio,
        ..shot
    };
    assert_eq!(
        integrate(&two_media, &[sky], 512).err(),
        Some("reference supports only one volumetric dielectric")
    );
    let slab = integrate(&shot, &[beer], 512).unwrap();
    assert!(
        slab.reference().is_some(),
        "{:?}",
        slab.batches()[1].rgb[27]
    );
    // Optional export includes a passing analytic control and a failed studio foreground.
    if let Some(path) = std::env::var_os("CADIO_GLINT_REFERENCE_OUT") {
        let path = std::path::Path::new(&path);
        std::fs::create_dir(path).unwrap();
        noisy.write_bundle(&path.join("studio")).unwrap();
        slab.write_bundle(&path.join("slab")).unwrap();
    }
}

fn verify_bundle(evidence: &Evidence, regions: &[Region<'_>]) {
    let dir = std::env::temp_dir().join(format!("cadio-glint-ref-{}", std::process::id()));
    evidence.write_bundle(&dir).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    let mut images = Vec::<Vec<f64>>::new();
    for (i, name) in ["A", "B", "C"].iter().enumerate() {
        let bytes = std::fs::read(dir.join(format!("{name}.rgb32f"))).unwrap();
        assert_eq!(bytes.len(), 8 * 8 * 3 * 4);
        assert_eq!(
            manifest["batches"][i]["sha256"],
            format!("{:x}", Sha256::digest(&bytes))
        );
        images.push(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f64::from(f32::from_le_bytes(*b)))
                .collect(),
        );
    }
    let masks = manifest["setup"]["masks"].as_array().unwrap();
    assert_eq!(masks.len(), regions.len());
    for (i, mask) in masks.iter().enumerate() {
        let file = mask["file"].as_str().unwrap();
        assert_eq!(file, format!("mask-{i}.u32le"));
        let bytes = std::fs::read(dir.join(file)).unwrap();
        assert_eq!(mask["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        assert_eq!(bytes.len(), 4 * mask["count"].as_u64().unwrap() as usize);
        let pixels: Vec<_> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        assert_eq!(pixels, regions[i].pixels);

        // Recompute both scores solely from the exported mask and linear RGB files.
        let (mut bc, mut a_bc) = (0., 0.);
        for &pixel in &pixels {
            for ch in 0..3 {
                let j = pixel as usize * 3 + ch;
                let (a, b, c) = (images[0][j], images[1][j], images[2][j]);
                bc += (b - c).abs();
                a_bc += (a - (b + c) / 2.).abs();
            }
        }
        let n = (pixels.len() * 3) as f64;
        assert_eq!(manifest["regions"][i]["b_vs_c"], bc / n);
        assert_eq!(manifest["regions"][i]["a_vs_bc"], a_bc / n);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
