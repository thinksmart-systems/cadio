//! Measure the signed volume encoded by the STEP box loops before a reader can
//! repair their orientation. Both the box and its cavity are centred at zero.
use super::{BTreeMap, Path, fs, references};
use cadio_model::Vector3;

pub(super) fn check_boxes(file: &Path, expected: &[f64]) {
    let text = fs::read_to_string(file).unwrap();
    let records: BTreeMap<_, _> = text
        .lines()
        .filter_map(|line| line.strip_prefix('#')?.split_once('='))
        .collect();
    let target = |record: &str, n| records[references(record).nth(n).unwrap()];
    let point = |edge: &str| {
        let start = usize::from(edge.ends_with(".F.);"));
        let vertex = target(target(edge, 0), start);
        let xyz = target(vertex, 0)
            .rsplit_once('(')
            .unwrap()
            .1
            .trim_end_matches("));");
        let mut values = xyz.split(',').map(|s| s.parse::<f64>().unwrap());
        Vector3::new(
            values.next().unwrap(),
            values.next().unwrap(),
            values.next().unwrap(),
        )
    };
    let mut volumes = Vec::new();
    for shell in records.values().filter(|s| s.starts_with("CLOSED_SHELL(")) {
        let faces: Vec<_> = references(shell).map(|id| records[id]).collect();
        if faces.len() != 6 {
            continue;
        }
        let mut volume = 0.;
        for face in faces {
            let bound = target(face, 0);
            let ring: Vec<_> = references(target(bound, 0))
                .map(|id| point(records[id]))
                .collect();
            assert_eq!(ring.len(), 4);
            let sign = if bound.ends_with(".F.);") { -1. } else { 1. };
            for pair in ring[1..].windows(2) {
                let v = sign * ring[0].dot(pair[0].cross(pair[1])) / 6.;
                assert!(v > 0., "inward triangle in {face}: {v}");
                volume += v;
            }
        }
        // BREP_WITH_VOIDS reverses an outward CLOSED_SHELL exactly once.
        volumes.push(volume);
    }
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes.len(), expected.len());
    for (actual, wanted) in volumes.into_iter().zip(expected) {
        assert!((actual - wanted).abs() < 1e-8, "{actual} vs {wanted}");
    }
}

// The test reverses the stored 3D parameterization without changing the
// topological walk. Its original face traces now describe the opposite run.
fn restate_reversed_rims(body: &mut cadio_model::Body) {
    let err = cadio_exchange::step_text(body, cadio_model::Unit::Millimetre)
        .expect_err("out-of-sync face traces must block solid export");
    assert!(err.to_string().contains("3D and 2D disagree"), "{err}");
    for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for coedge in face.loops.iter_mut().flat_map(|rim| &mut rim.coedges) {
            coedge.pcurve = None;
        }
    }
    cadio_kernel::pcurve::fill_pcurves(body);
}

#[test]
fn the_box_walk_follows_the_edges_even_when_their_lines_run_backwards() {
    use cadio_kernel::{Limit, extrude};
    use cadio_model::{CurveDef, Profile, Tolerance, Unit};

    let half = Limit::offset(5.);
    let mut body = extrude(
        &Profile::rectangle(10., 10.),
        half,
        half,
        Tolerance::default(),
    )
    .unwrap();
    for curve in &mut body.curves {
        *curve = CurveDef::line(curve.point_at(1.), curve.point_at(0.));
    }
    restate_reversed_rims(&mut body);
    let tmp = super::super::support::TempDirGuard::new("step-reversed");
    let file = tmp.path("opposed.step");
    cadio_exchange::write_step(&file, &body, Unit::Millimetre).unwrap();
    check_boxes(&file, &[1000.]);
    super::check_transfer(&file, &["6", "1000"]);
}

#[test]
fn the_slot_keeps_its_caps_when_only_the_arcs_run_backwards() {
    use cadio_kernel::{Limit, extrude, mass};
    use cadio_model::{CurveDef, Profile, Tolerance, Unit};

    let half = Limit::offset(5.);
    let mut body = extrude(&Profile::slot(12., 10.), half, half, Tolerance::default()).unwrap();
    let expected = 10. * (20. + 25. * std::f64::consts::PI);
    for curve in &mut body.curves {
        if let CurveDef::Circle { start, span, .. } = curve {
            *start += *span;
            *span = -*span;
        }
    }
    restate_reversed_rims(&mut body);
    let tmp = super::super::support::TempDirGuard::new("step-arc-direction");
    let file = tmp.path("slot.step");
    cadio_exchange::write_step(&file, &body, Unit::Millimetre).unwrap();
    super::check_transfer(&file, &["6", &expected.to_string()]);
    let actual = mass::volume(&body);
    assert!((actual - expected).abs() < 1e-8, "{actual} vs {expected}");
}

#[test]
fn a_reopened_cap_keeps_its_bore_when_material_is_added_or_removed() {
    use super::{measure_solids, run_plan};
    use crate::support::TempDirGuard;
    use serde_json::json;

    let tmp = TempDirGuard::new("bored-cap");
    let source = tmp.path("plate.step");
    fs::write(
        &source,
        // Both ends of the bore require correction. The upper face uses
        // a flat spline surface, the lower face uses an explicit plane.
        include_str!("../../../../../fixtures/exchange/bored-bspline-cap.step")
            .replace(
                "#152=ORIENTED_EDGE('',*,*,#134,.F.",
                "#152=ORIENTED_EDGE('',*,*,#134,.T.",
            )
            .replace(
                "#157=ORIENTED_EDGE('',*,*,#134,.T.",
                "#157=ORIENTED_EDGE('',*,*,#134,.F.",
            ),
    )
    .unwrap();
    let stock = 2000. - 90. * std::f64::consts::PI;
    for (name, height, z, operation, change) in [
        (
            "boss",
            2,
            6,
            json!({"id":"doc.union","params":{"a":"f1","b":"f2"}}),
            48.,
        ),
        (
            "slot",
            10,
            0,
            json!({"id":"doc.cut","params":{"target":"f1","tool":"f2"}}),
            -160.,
        ),
    ] {
        let live = tmp.path(&format!("{name}-live.step"));
        let step = tmp.path(&format!("{name}.step"));
        let project = tmp.path(&format!("{name}.cadio"));
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.import_step","params":{"path":source}},
                {"id":"doc.create_body","params":{"width":4,"height":4,"above":height,"below":height}},
                {"id":"doc.place","params":{"id":"f2","x":7,"z":z}},
                operation,
                {"id":"doc.export_step","params":{"id":"f3","path":live}},
                {"id":"doc.save","params":{"path":project}},
                {"id":"doc.open","params":{"path":project}},
                {"id":"doc.export_step","params":{"id":"f3","path":step}}
            ]),
        );
        assert_eq!(fs::read(live).unwrap(), fs::read(&step).unwrap());
        let (body, _) = cadio_exchange::read_step(&step).unwrap();
        let expected = stock + change;
        assert!((cadio_kernel::mass::try_volume(&body).unwrap() - expected).abs() < 0.002);
        if let Some(solids) = measure_solids(&step) {
            assert_eq!(solids.len(), 1);
            assert!((solids[0][12] - expected).abs() < 0.002);
        }
    }
}

#[test]
fn a_diagnostic_import_cannot_replace_a_solid_or_enter_an_assembly() {
    use crate::support::TempDirGuard;
    use cadio_app::session::driver::Driver;
    use serde_json::json;

    let tmp = TempDirGuard::new("open-step");
    let cap = include_str!("../../../../../fixtures/exchange/bored-bspline-cap.step");
    // Neither fault leaves an open edge. The first uses one rim twice
    // in the same direction, the second moves a support off its boundary.
    for (fault, data) in [
        ("edge use", cap.replace("#133,.F.", "#133,.T.")),
        (
            "curve off surface",
            cap.replace(
                "#101=CARTESIAN_POINT('',(-10.0,-5.0,",
                "#101=CARTESIAN_POINT('',(-10.0,-5.2,",
            ),
        ),
    ] {
        let source = tmp.path("invalid.step");
        let output = tmp.path("delivery.step");
        fs::write(&source, data).unwrap();
        let mut driver = Driver::new();
        let report = driver
            .call("doc.import_step", json!({"path":source}))
            .unwrap()
            .result;
        assert_eq!(report["closed"], false);
        assert_eq!(report["open_edges"], 0);
        fs::write(&output, b"previous delivery").unwrap();
        let refuse = |driver: &mut Driver, params| {
            let err = driver.call("doc.export_step", params).unwrap_err();
            assert!(err.to_string().contains(fault), "{err}");
            assert_eq!(fs::read(&output).unwrap(), b"previous delivery");
        };
        refuse(&mut driver, json!({"id":"f1","path":output}));
        driver
            .call(
                "doc.create_body",
                json!({"width":10,"height":10,"above":2,"below":2}),
            )
            .unwrap();
        refuse(&mut driver, json!({"path":output}));
        driver
            .call("doc.export_step", json!({"id":"f2","path":output}))
            .unwrap();
        super::check_transfer(&output, &["6", "400"]);
    }
}
