//! Independent qualification of a complete product with repeated subassemblies.
use serde_json::{Value, json};

use super::super::support::TempDirGuard;
use super::run_plan;

#[test]
fn the_radial_engine_transfers_every_occurrence_after_reopen() {
    let tmp = TempDirGuard::new("radial-engine");
    let doc = tmp.path("engine.cadio");
    let step = tmp.path("engine.step");
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/showcase/radial_5_aircraft_engine.rs"
    ));
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":source}},
            {"id":"observe.bom","params":{}},
            {"id":"observe.document","params":{}},
            {"id":"doc.save","params":{"path":doc}},
            {"id":"doc.open","params":{"path":doc}},
            {"id":"observe.bom","params":{}},
            {"id":"observe.document","params":{}},
            {"id":"doc.export_step","params":{"path":step}}
        ]),
    );
    let steps = &result["steps"];
    let bom = &steps[1]["result"];
    let features = &steps[2]["result"]["features"];
    // 33 driven joint bindings (crank_drive + cam_idler_drive + cam_ring_drive + 10 valves + 10 rockers + 10 pushrods) + 13 parameterized anchor bindings
    assert_eq!(steps[0]["result"]["bindings"], 46);
    assert_eq!(bom, &steps[5]["result"]);
    assert!(
        features == &steps[6]["result"]["features"],
        "features changed on reopen"
    );
    assert_eq!(steps[7]["result"]["definitions"], 109);
    assert_eq!(steps[7]["result"]["instances"], 619);
    // A transfer can agree with the wrong design. Each symmetric port boss
    // must add the same amount of material before the bores are machined.
    let volume = |id: &str| {
        features
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == id)
            .unwrap()["volume"]
            .as_f64()
            .unwrap()
    };
    let first = volume("cyl_head_dome/u1") - volume("cyl_head_dome/outer");
    let second = volume("cyl_head_dome/u2") - volume("cyl_head_dome/u1");
    assert!(
        first > 0. && (first - second).abs() < 1e-5,
        "boss volumes {first}, {second}"
    );
    let parts: Vec<_> = features
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["hidden"] == false && f["suppressed"] == false)
        .collect();
    assert_eq!(parts.len(), 619);
    let rows = bom.as_array().unwrap();
    assert_eq!(rows.len(), 109);
    let mut remaining = parts.clone();
    for row in rows {
        let (group, rest): (Vec<_>, Vec<_>) = remaining
            .into_iter()
            .partition(|f| f["name"] == row["name"]);
        remaining = rest;
        assert!(!group.is_empty(), "missing BOM row {row}");
        assert_eq!(row["quantity"], group.len());
        for field in ["volume", "area"] {
            let sum = group
                .iter()
                .map(|f| f[field].as_f64().unwrap())
                .sum::<f64>();
            assert!((row[field].as_f64().unwrap() - sum).abs() < 1e-7);
        }
    }

    assert!(remaining.is_empty());

    // The STEP qualification job also verifies each transferred solid.
    let Some(mut solids) = super::measure_solids(&step) else {
        return;
    };
    assert_eq!(solids.len(), parts.len());
    for part in parts {
        let index = solids
            .iter()
            .position(|solid| matches_occurrence(part, solid))
            .unwrap_or_else(|| panic!("no matching transferred solid for {}", part["id"]));
        solids.swap_remove(index);
    }
}

// OCCT supplies the world transform, volume, area, world centroid and local inertia.
// Compare locations independently of the order in which the reader returns solids.
fn matches_occurrence(part: &Value, solid: &[f64; 26]) -> bool {
    let pose = &part["placement"];
    let angle = |name: &str| pose[name].as_f64().unwrap().to_radians().sin_cos();
    let (sz, cz) = angle("spin");
    let (sx, cx) = angle("tilt");
    let (sy, cy) = angle("roll");
    // Ry(roll) Rx(tilt) Rz(spin)
    let rotation = [
        [cy * cz + sy * sx * sz, -cy * sz + sy * sx * cz, sy * cx],
        [cx * sz, cx * cz, -sx],
        [-sy * cz + cy * sx * sz, sy * sz + cy * sx * cz, cy * cx],
    ];
    for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
        let origin = pose[axis].as_f64().unwrap();
        let mut center = origin;
        for (j, coef) in rotation[i].iter().enumerate() {
            if (solid[4 * i + j] - coef).abs() > 1e-9 {
                return false;
            }
            center += coef * part["centroid"][j].as_f64().unwrap();
        }
        // Curved NURBS swept pipes compute centroid from tessellation (~0.05 mm chord error on
        // the 80 mm 3D intake runners). Keep the frame check independent.
        if (solid[4 * i + 3] - origin).abs() > 1e-8 || (solid[14 + i] - center).abs() > 0.1 {
            return false;
        }
    }
    // Normalize the tensor error by the largest component. Individual
    // off-diagonal entries can be zero for a symmetric part.
    let inertia = &solid[17..];
    let scale = inertia.iter().map(|x| x.abs()).fold(0.0, f64::max);
    let moments_match = inertia.iter().enumerate().all(|(k, value)| {
        (part["inertia"][k / 3][k % 3].as_f64().unwrap() - value).abs() < 1e-2 * scale
    });
    moments_match
        && (part["volume"].as_f64().unwrap() - solid[12]).abs() < 1e-5
        && (part["area"].as_f64().unwrap() - solid[13]).abs() < 1e-4
}
