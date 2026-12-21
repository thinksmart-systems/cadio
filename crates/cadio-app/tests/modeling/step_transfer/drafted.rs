use super::{measure_solids, run_plan};
use crate::support::TempDirGuard;
use serde_json::json;

#[test]
fn cutting_a_drafted_wall_exports_both_the_mesh_and_each_remaining_solid() {
    let tmp = TempDirGuard::new("drafted-wall");
    let saved = tmp.path("cut.cadio");
    let angle = (-1_f64 / 6.).atan().to_degrees();
    // The first cut opens a slot in the plate. In reverse, with the tool
    // further in, the plate separates the two ends of the tapered shaft.
    // Volumes from integrating the clipped disk at r(z) = 3 + z/6.
    for (x, a, b, count, expected) in [
        (9, "f1", "f2", 1, 2039.07684035),
        (7, "f2", "f1", 2, 182.08366259),
    ] {
        let step = tmp.path(&format!("cut-{x}.step"));
        let mesh = tmp.path(&format!("cut-{x}.3mf"));
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.create_body","params":{"width":20,"height":18,"below":3,"above":3}},
                {"id":"doc.create_cylinder","params":{"radius":3,"height":12}},
                {"id":"doc.draft","params":{"id":"f2","selector":{"kind":"sides"},
                    "neutral_plane":"xy","pull_direction":"z","angle_degrees":angle}},
                {"id":"doc.place","params":{"id":"f2","x":x}},
                {"id":"doc.combine","params":{"a":a,"b":b,"operation":"removal"}},
                {"id":"doc.save","params":{"path":saved}},
                {"id":"doc.open","params":{"path":saved}},
                {"id":"doc.export_step","params":{"path":step}},
                {"id":"doc.export_3mf","params":{"path":mesh}}
            ]),
        );
        assert!(mesh.metadata().unwrap().len() > 0);
        let body = cadio_exchange::read_step(&step).unwrap().0;
        assert_eq!(body.shells.len(), count);
        assert!((cadio_kernel::mass::try_volume(&body).unwrap() - expected).abs() < 2e-5);
        if let Some(solids) = measure_solids(&step) {
            assert_eq!(solids.len(), count);
            assert!((solids.iter().map(|solid| solid[12]).sum::<f64>() - expected).abs() < 2e-5);
        }
    }
}
