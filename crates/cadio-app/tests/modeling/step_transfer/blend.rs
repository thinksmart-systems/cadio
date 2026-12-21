use super::check_transfer;
use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn opposing_rib_fillets_stop_at_contact_and_leave_no_flat_face_there() {
    let dir = TempDirGuard::new("rib-land");
    let source = dir.path("ribs.cadio");
    let file = dir.path("ribs.step");
    let points = [
        [-12, -4],
        [12, -4],
        [12, 0],
        [7, 0],
        [7, 8],
        [3, 8],
        [3, 0],
        [-3, 0],
        [-3, 8],
        [-7, 8],
        [-7, 0],
        [-12, 0],
    ];
    for together in [true, false] {
        let mut driver = Driver::new();
        driver
            .call(
                "doc.create_profile",
                json!({"points":points,"above":5,"below":5}),
            )
            .unwrap();
        let body = driver.session().features()[0].body.as_ref().unwrap();
        let edges: Vec<_> = body
            .edges
            .iter()
            .filter(|edge| {
                let [a, b] = edge.vertices.map(|id| body.vertex(id).unwrap().point);
                a.x.abs() == 3. && a.y == 0. && a.x == b.x && a.y == b.y && a.z != b.z
            })
            .map(|edge| edge.id.value())
            .collect();
        assert_eq!(edges.len(), 2);
        let round = |radius: f64| json!({"id":"f1","edge_ids":edges,"radius":radius});
        let before = (driver.session().revision(), driver.session().undo_depth());
        driver
            .call("doc.fillet", round(3.01))
            .expect_err("contact lines cross");
        assert_eq!(
            before,
            (driver.session().revision(), driver.session().undo_depth())
        );
        if together {
            driver.call("doc.fillet", round(3.)).unwrap();
        } else {
            for edge in edges {
                driver
                    .call(
                        "doc.fillet",
                        json!({"id":"f1","edge_ids":[edge],"radius":3.}),
                    )
                    .unwrap();
            }
        }
        driver.call("doc.save", json!({"path":source})).unwrap();
        driver.call("doc.open", json!({"path":source})).unwrap();
        driver
            .call("doc.export_step", json!({"path":file}))
            .unwrap();
        let expected = 1600. + 20. * (1. - std::f64::consts::FRAC_PI_4) * 9.;
        let restored = cadio_exchange::read_step(&file).unwrap().0;
        assert_eq!(restored.face_count(), 15);
        assert!((cadio_kernel::mass::try_volume(&restored).unwrap() - expected).abs() < 1e-6);
        check_transfer(&file, &["15", &expected.to_string()]);
    }
}
