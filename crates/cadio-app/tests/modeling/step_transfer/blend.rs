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

fn miter_edges(body: &cadio_model::Body) -> Vec<u64> {
    let edges: Vec<_> = body
        .edges
        .iter()
        .filter(|edge| {
            let [a, b] = edge.vertices.map(|id| body.vertex(id).unwrap().point);
            a.y == 5. && b.y == 5. && ((a.x == 5. && b.x == 5.) || (a.z == 5. && b.z == 5.))
        })
        .map(|edge| edge.id.value())
        .collect();
    assert_eq!(edges.len(), 2);
    edges
}

#[test]
fn two_meeting_rolls_preserve_their_common_section_after_reopen_and_export() {
    let dir = TempDirGuard::new("two-rolls");
    let source = dir.path("corner.cadio");
    let step = dir.path("corner.step");
    let mesh = dir.path("corner.3mf");
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_profile",
            json!({"points":[[-5,-5],[5,-5],[5,5],[-5,5]],"above":5,"below":5}),
        )
        .unwrap();
    let edges = miter_edges(driver.session().features()[0].body.as_ref().unwrap());
    let before = driver.call("observe.document", json!({})).unwrap().result;
    assert!(
        driver
            .call(
                "doc.fillet_variable",
                json!({
                    "id":"f1","edge_ids":edges,"r0":1.0,"r1":2.0,"continuity":"g2"
                })
            )
            .is_err()
    );
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver
        .call(
            "doc.fillet_variable",
            json!({"id":"f1","edge_ids":edges,"r0":1.0,"r1":2.0}),
        )
        .unwrap();
    driver.call("doc.save", json!({"path":source})).unwrap();
    driver.call("doc.open", json!({"path":source})).unwrap();
    driver
        .call("doc.export_step", json!({"path":step}))
        .unwrap();
    driver.call("doc.export_3mf", json!({"path":mesh})).unwrap();

    // Integrate the two varying quarter-circle losses and add their
    // overlap once (the section integral in blend_multi_ribbon).
    let expected = 990.308342319700;
    let reopened = driver.session().features()[0].body.as_ref().unwrap();
    assert!((cadio_kernel::mass::try_volume(reopened).unwrap() - expected).abs() < 1e-5);
    check_transfer(&step, &["8", &expected.to_string()]);
}

#[test]
fn a_variable_miter_checks_the_spherical_void_beyond_its_equator() {
    use std::f64::consts::SQRT_2;

    let dir = TempDirGuard::new("miter-void");
    let ball = dir.path("ball.step");
    let source = dir.path("corner.cadio");
    let step = dir.path("corner.step");
    std::fs::write(&ball, super::sphere::BALL_STEP.replace("10.0", "0.5")).unwrap();
    for offset in [3.75, 3.7654] {
        // R(z) = 3 + 0.4z. Both equators clear the vertical roll, but the
        // minimum over the sphere is +0.01831 and -0.00347 mm respectively.
        let k = 0.4 * (SQRT_2 - 1.);
        let gap = 3. - SQRT_2 * (offset - 2.) - 0.5 * k.hypot(1.);
        for reverse in [false, true] {
            let mut driver = Driver::new();
            driver
                .call(
                    "doc.create_body",
                    json!({"width":10,"height":10,"above":5,"below":5}),
                )
                .unwrap();
            driver
                .call("doc.import_step", json!({"path":ball}))
                .unwrap();
            driver
                .call("doc.place", json!({"id":"f2","x":offset,"y":offset,"z":0}))
                .unwrap();
            driver
                .call(
                    "doc.combine",
                    json!({"a":"f1","b":"f2","operation":"difference"}),
                )
                .unwrap();
            let mut edges = miter_edges(driver.session().features()[2].body.as_ref().unwrap());
            if reverse {
                edges.reverse();
            }
            let before = driver.session().revision();
            let result = driver.call("doc.fillet_variable", json!({
                "id":"f3","edge_ids":edges,"law":{"kind":"table","samples":[[0,1],[0.5,5],[1,1]]}
            }));
            if gap < 0. {
                result.expect_err("the roll penetrates the void above its equator");
                assert_eq!(driver.session().revision(), before);
                continue;
            }
            result.expect("the entire spherical void clears the roll");
            driver.call("doc.save", json!({"path":source})).unwrap();
            driver.call("doc.open", json!({"path":source})).unwrap();
            driver
                .call("doc.export_step", json!({"path":step}))
                .unwrap();
            let restored = cadio_exchange::read_step(&step).unwrap().0;
            assert_eq!(restored.shells.len(), 2);
            // Integrate the two quarter-circle losses, add back their
            // overlap once and subtract the sphere's volume (π/6).
            let expected = 964.3462597353903;
            assert!((cadio_kernel::mass::try_volume(&restored).unwrap() - expected).abs() < 1e-5);
            check_transfer(&step, &["10", &expected.to_string()]);
        }
    }
}
