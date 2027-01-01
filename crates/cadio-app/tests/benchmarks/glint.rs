use cadio_app::{gpu::MaterialPreset, session::driver::Driver};
use cadio_model::SurfaceDef;
use serde_json::json;
use std::path::Path;

fn fixture(name: &str) -> Driver {
    let mut d = Driver::new();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/glint")
        .join(name);
    d.call("doc.open", json!({"path":path})).unwrap();
    d
}

#[test]
fn calibration_bore_and_opposed_tapers() {
    let d = fixture("calibration.cadio");
    let features = d.session().features();
    let panel = features[0].body.as_deref().unwrap();
    assert!(
        (cadio_kernel::mass::try_volume(panel).unwrap()
            - 4. * (80. * 40. - 16. * std::f64::consts::PI))
            .abs()
            < 1e-6
    );
    for (i, dz) in [(1, 1.), (2, -1.)] {
        let body = features[i].body.as_deref().unwrap();
        let normal_z = body
            .surfaces
            .iter()
            .find_map(|s| match s {
                SurfaceDef::Cone { slope, axis, .. } => {
                    Some(-axis.z * slope / (1. + slope * slope).sqrt())
                }
                _ => None,
            })
            .unwrap();
        assert!((normal_z - dz / 2f64.sqrt()).abs() < 1e-7);
    }
}

#[test]
fn enclosure_material_controls() {
    let d = fixture("enclosure.cadio");
    assert_eq!(d.session().entity_materials()["f7"], "chrome_steel");
    for (mat, ior, transmission) in [
        (MaterialPreset::Glass, 1.52, 0.98),
        (MaterialPreset::ClearAcrylic, 1.49, 0.95),
        (MaterialPreset::FrostedAcrylic, 1.49, 0.92),
        (MaterialPreset::Slate, 1.50, 0.),
    ] {
        let p = mat.dielectric_params();
        assert_eq!((p.ior, p.transmission), (ior, transmission));
    }
}

#[test]
fn trajectory_pick_targets_are_real_displayed_occurrences() {
    let spec: serde_json::Value =
        serde_json::from_str(include_str!("../../../../scripts/glint/manifest.json")).unwrap();
    for case in ["engine", "coilover", "joint", "calibration", "enclosure"] {
        let test = &spec["cases"][case];
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(test["file"].as_str().unwrap());
        let mut d = Driver::new();
        if path.extension().unwrap() == "rs" {
            let source = std::fs::read_to_string(path).unwrap();
            d.call("doc.apply_rust_dsl", json!({"source":source}))
                .unwrap();
        } else {
            d.call("doc.open", json!({"path":path})).unwrap();
        }
        let pick = &test["pick"];
        let id = pick[0].as_str().unwrap();
        assert!(
            d.session()
                .rt_scene_shared()
                .instances
                .iter()
                .any(|i| i.entity_id == id),
            "{id} absent"
        );
        let scene = d.session().scene_shared();
        let entity = scene.iter().find(|e| e.id.as_str() == id).unwrap();
        let face = usize::try_from(pick[1].as_u64().unwrap()).unwrap();
        assert!(
            entity.visible
                && (entity.face_owners.contains(&face)
                    || entity.band_owners.contains(&face)
                    || (entity.face_owners.is_empty() && face < entity.faces.len())),
            "{id} face {face} missing"
        );
    }
}
