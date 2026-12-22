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
