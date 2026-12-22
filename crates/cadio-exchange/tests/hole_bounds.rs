//! A face's holes travel through the file as bounds, in either order — and a band's rims are not holes.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::Path;

use cadio_exchange::{read_step, step_text};
use cadio_kernel::Limit;
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::mass;
use cadio_kernel::revolve;
use cadio_model::{
    Axis, Body, Plane, Point2, Point3, Profile, Segment, SurfaceDef, Tolerance, Unit, Vector3,
};

fn ring_of(radius: f64, sides: usize) -> Vec<Segment> {
    (0..sides)
        .map(|index| {
            let angle = |step: usize| {
                let turn = step as f64 / sides as f64 * std::f64::consts::TAU;
                Point2::new(radius * turn.cos(), radius * turn.sin())
            };
            // A hole is written the other way round, and the chain still has to run.
            Segment::Line {
                from: angle(sides - index),
                to: angle(sides - index - 1),
            }
        })
        .collect()
}

fn plate_with_a_hole() -> Body {
    let profile = Profile::rectangle(20.0, 20.0).with_holes(vec![ring_of(5.0, 16)]);
    extrude_on(
        &profile,
        Plane::xy(),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate with a hole")
}

/// A hollow cylinder: the profile is a rectangle 1 to 3 out from the axis, 0 to 4 along it.
fn washer() -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let segments = [(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]
        .iter()
        .enumerate()
        .map(|(index, from)| {
            let points = [(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)];
            let to = points[(index + 1) % points.len()];
            Segment::Line {
                from: Point2::new(from.0, from.1),
                to: Point2::new(to.0, to.1),
            }
        })
        .collect();
    let profile = Profile::from_segments(segments);
    revolve(&profile, plane, Axis::Z, Tolerance::default()).expect("a washer")
}

fn read(text: &str, tag: &str) -> Body {
    // A path of its own: two tests in one process sharing one file read each other half-written.
    let path = std::env::temp_dir().join(format!("cadio-hole-{}-{tag}.step", std::process::id()));
    std::fs::write(&path, text).expect("the file");
    let (body, _) = read_step(Path::new(&path)).expect("it reads");
    let _ = std::fs::remove_file(&path);
    body
}

/// Planar faces with two loops, each stating exactly one hole; returns how many there were.
fn planar_caps_state_one_hole(body: &Body) -> usize {
    let mut stated = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        if !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
            continue;
        }
        if face.loops.len() < 2 {
            continue;
        }
        assert!(face.states_holes(), "the cap says it has a hole");
        assert_eq!(
            face.loops.iter().filter(|loop_| loop_.internal).count(),
            1,
            "and exactly one of its loops is it"
        );
        assert!(
            !face.outer_loop().expect("a boundary").internal,
            "the boundary is not the hole"
        );
        stated += 1;
    }
    stated
}

/// Curved faces with two loops: a band's rims are both boundary, so it states no hole.
fn curved_bands_state_no_hole(body: &Body) -> usize {
    let mut bands = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        if matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
            continue;
        }
        if face.loops.len() < 2 {
            continue;
        }
        bands += 1;
        assert!(
            !face.states_holes(),
            "a band has no holes: its loops are both its boundary"
        );
        assert_eq!(
            face.loops.iter().filter(|loop_| loop_.internal).count(),
            0,
            "and no loop is marked as one"
        );
    }
    bands
}

#[test]
fn a_plate_with_a_hole_round_trips_through_the_file_stating_it() {
    let round = plate_with_a_hole();
    let text = step_text(&round, Unit::Millimetre).expect("it writes");
    let back = read(&text, "round-trip");
    assert_eq!(
        planar_caps_state_one_hole(&back),
        2,
        "both caps state the hole"
    );
    assert!(
        (mass::volume(&back) - mass::volume(&round)).abs() <= 1e-9 * mass::volume(&round),
        "the volume survives the file"
    );
}

#[test]
fn a_washer_keeps_its_caps_holes_and_its_bands_whole() {
    // The case that a bound name alone cannot express: a revolved ring is two planar annuli and two
    // cylindrical bands, and writing "first bound outer, second a hole" for the bands would read back as a
    // wall with a hole through it.
    let round = washer();
    let text = step_text(&round, Unit::Millimetre).expect("it writes");
    let back = read(&text, "washer");
    assert_eq!(
        planar_caps_state_one_hole(&back),
        2,
        "both caps state their hole"
    );
    assert_eq!(
        curved_bands_state_no_hole(&back),
        2,
        "both bands stay whole"
    );
    assert!(
        (mass::volume(&back) - mass::volume(&round)).abs() <= 1e-9 * mass::volume(&round),
        "the volume survives the file"
    );
}

#[test]
fn a_face_bound_written_before_its_outer_bound_still_reads() {
    // The file's order stops mattering once a bound says what it is: this text lists a cap's hole **before** its
    // outer bound, which the reader used to refuse because it took the first loop as the outer one. The body is
    // unchanged — same volume, same boundary — which is the only thing that makes the reading trustworthy.
    let round = plate_with_a_hole();
    let text = step_text(&round, Unit::Millimetre).expect("it writes");
    let mut cap = None;
    for line in text.lines() {
        if !line.contains("=ADVANCED_FACE(") {
            continue;
        }
        let Some((head, tail)) = line.split_once("(#") else {
            continue;
        };
        let Some((list, after)) = tail.split_once(')') else {
            continue;
        };
        let bounds: Vec<&str> = list
            .split(',')
            .map(|bound| bound.trim_start_matches('#'))
            .collect();
        if bounds.len() == 2 {
            cap = Some((line.to_owned(), head.to_owned(), bounds, after.to_owned()));
            break;
        }
    }
    let (line, head, bounds, after) = cap.expect("a cap with two bounds");
    let rebuilt = format!("{head}(#{},#{}){after}", bounds[1], bounds[0]);
    let reordered = text.replace(&line, &rebuilt);

    assert_ne!(reordered, text, "the bounds really swapped places");

    let back = read(&reordered, "reordered");
    let original = mass::volume(&round);
    assert!(
        (mass::volume(&back) - original).abs() <= 1e-9 * original,
        "reading an out-of-order bound keeps the plate: {} against {original}",
        mass::volume(&back)
    );
    assert_eq!(
        planar_caps_state_one_hole(&back),
        2,
        "and both caps still say which loop is the hole"
    );
}

#[test]
fn inverted_inner_hole_loop_heals_manifold_winding_for_step_export() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/exchange/bored-bspline-cap.step");
    let (body, report) =
        cadio_exchange::read_step_with_report(&fixture).expect("bored-bspline-cap reads");
    cadio_kernel::validate::validate(&body).expect("healed body validates");
    assert!(
        report
            .diagnostic
            .warnings
            .iter()
            .any(|w| w.contains("reversed inverted inner hole loop")),
        "expected inverted inner hole loop healing warning, got {:?}",
        report.diagnostic.warnings
    );

    let reexported = step_text(&body, Unit::Millimetre).expect("healed body exports to STEP");
    let path = std::env::temp_dir().join(format!("cadio-hole-healed-{}.step", std::process::id()));
    std::fs::write(&path, &reexported).expect("write reexported STEP");
    let (round_tripped, rt_report) =
        cadio_exchange::read_step_with_report(&path).expect("reexported STEP reads back");
    cadio_kernel::validate::validate(&round_tripped).expect("round-tripped body validates");
    assert!(
        !rt_report
            .diagnostic
            .warnings
            .iter()
            .any(|w| w.contains("reversed inverted inner hole loop")),
        "reexported STEP must no longer carry an inverted inner hole loop: {:?}",
        rt_report.diagnostic.warnings
    );
    let expected_vol = 20.0 * 10.0 * 10.0 - std::f64::consts::PI * 9.0 * 10.0;
    assert!(
        (mass::volume(&round_tripped) - expected_vol).abs() < 1e-2,
        "healed volume must match closed form: {} vs {expected_vol}",
        mass::volume(&round_tripped)
    );
    if let Ok(reader) = std::env::var("CADIO_STEP_READER") {
        let out = std::process::Command::new(reader)
            .arg(&path)
            .arg("--measure-solids")
            .output()
            .expect("invoke OCCT reader");
        assert!(
            out.status.success(),
            "OCCT must accept the healed STEP solid: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_spline_cap_needs_a_support_plane_to_reverse_a_hole_rim() {
    let mut body = read(
        include_str!("../../../fixtures/exchange/bored-bspline-cap.step"),
        "spline-cap",
    );
    let canonical = step_text(&body, Unit::Millimetre).expect("canonical plate");
    let cap = body.shells[0]
        .faces
        .iter()
        .find(|face| matches!(body.surface(face.surface), Some(SurfaceDef::Nurbs(_))))
        .expect("spline cap");
    let support = cap.surface;
    let rim = cap.loops.iter().find(|l| l.internal).expect("hole").coedges[0].edge;
    // Reverse both uses of the same full circle so the edge stays paired.
    for face in &mut body.shells[0].faces {
        for coedge in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
            if coedge.edge == rim {
                coedge.sense = coedge.sense.flipped();
            }
        }
    }

    let mut bent = body.clone();
    let SurfaceDef::Nurbs(spline) = &mut bent.surfaces[support.0] else {
        unreachable!()
    };
    spline.control[0][0].z += 0.5;
    assert!(cadio_kernel::heal::heal_inverted_inner_loops(&mut bent).is_empty());
    assert_eq!(bent.shells, body.shells);

    assert_eq!(
        cadio_kernel::heal::heal_inverted_inner_loops(&mut body).len(),
        1
    );
    assert_eq!(
        step_text(&body, Unit::Millimetre).expect("healed plate"),
        canonical
    );
    assert!(cadio_kernel::heal::heal_inverted_inner_loops(&mut body).is_empty());
}
