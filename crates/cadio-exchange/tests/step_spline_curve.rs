//! A polynomial B-spline edge in a file is read as a spline curve, and the body it bounds is unchanged.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::path::Path;

use cadio_exchange::{read_step, step_text};
use cadio_kernel::Limit;
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::mass;
use cadio_kernel::validate::validate;
use cadio_model::{CurveDef, Plane, Profile, Tolerance, Unit};

fn plate() -> cadio_model::Body {
    extrude_on(
        &Profile::rectangle(20.0, 10.0),
        Plane::xy(),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

fn read(text: &str, tag: &str) -> cadio_model::Body {
    try_read(text, tag).expect("it reads")
}

fn try_read(text: &str, tag: &str) -> Result<cadio_model::Body, cadio_exchange::StepError> {
    // A path of its own: two tests in one process running in parallel shared one file and read each other
    // half-written.
    let path = std::env::temp_dir().join(format!("cadio-spline-{}-{tag}.step", std::process::id()));
    std::fs::write(&path, text).expect("the file");
    let result = read_step(Path::new(&path));
    let _ = std::fs::remove_file(&path);
    result.map(|(body, _)| body)
}

/// The `EDGE_CURVE` that bounds one curve, through a `SURFACE_CURVE` wrapper when the writer put the
/// curve in space inside one (it does that as soon as a coedge states a pcurve).
fn edge_of(text: &str, number: &str) -> String {
    let direct = text
        .lines()
        .find(|line| line.contains("=EDGE_CURVE(") && line.contains(&format!("#{number},")));
    if let Some(line) = direct {
        return line.to_owned();
    }
    let wrapper = text
        .lines()
        .find(|line| line.contains("=SURFACE_CURVE(") && line.contains(&format!(",#{number},")))
        .and_then(|line| line.strip_prefix('#'))
        .and_then(|rest| rest.split('=').next())
        .expect("the wrapper on the curve's line");
    text.lines()
        .find(|line| line.contains("=EDGE_CURVE(") && line.contains(&format!("#{wrapper},")))
        .expect("the edge on that line")
        .to_owned()
}

#[test]
fn a_degree_one_spline_edge_reads_and_bounds_the_same_body() {
    // The geometry is unchanged on purpose: the spline is the straight edge the file already states, written as
    // a degree-one B-spline through the same two corners. What the test measures is the *reader* — the entity's
    // field order, the knot multiplicities expanded into a knot vector, and the body that still weighs the same.
    let round = plate();
    let text = step_text(&round, Unit::Millimetre).expect("it writes");
    let line = text
        .lines()
        .find(|line| line.contains("=LINE('',#"))
        .expect("a line")
        .to_owned();
    let number = line
        .strip_prefix('#')
        .and_then(|rest| rest.split('=').next())
        .expect("an id")
        .to_owned();
    let edge = edge_of(&text, &number);
    // `#n=EDGE_CURVE('',#a,#b,#curve,.T.);` — the two vertices bound it.
    let refs: Vec<String> = edge
        .split('#')
        .skip(1)
        .filter_map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            (!digits.is_empty()).then_some(digits)
        })
        .collect();
    let corners: Vec<String> = refs[1..3]
        .iter()
        .map(|vertex| {
            let vertex_line = text
                .lines()
                .find(|line| line.starts_with(&format!("#{vertex}=")))
                .expect("the vertex");
            vertex_line
                .split('#')
                .nth(2)
                .and_then(|rest| rest.split(')').next())
                .expect("its point")
                .to_owned()
        })
        .collect();
    let spline = format!(
        "#{number}=B_SPLINE_CURVE_WITH_KNOTS('',1,(#{},#{}),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);",
        corners[0], corners[1]
    );
    let rewritten = text.replace(&line, &spline);
    assert_ne!(rewritten, text, "the line became a spline");

    let back = read(&rewritten, "reads");
    let splines = back
        .curves
        .iter()
        .filter(|curve| matches!(curve, CurveDef::Nurbs(_)))
        .count();
    assert_eq!(splines, 1, "the file's spline is a spline in the body");
    assert!(
        (mass::volume(&back) - mass::volume(&round)).abs() <= 1e-9 * mass::volume(&round),
        "a straight edge written as a spline bounds the same body"
    );
    validate(&back).expect("and the body still validates");
}

#[test]
fn a_spline_edge_round_trips_through_the_writer_it_was_read_from() {
    // Read, write, read again: the writer states the entity the reader reads, so the pair is what proves
    // itself. Nothing is fitted or approximated — the control points, the degree and the knot vector travel.
    let round = plate();
    let text = step_text(&round, Unit::Millimetre).expect("it writes");
    let line = text
        .lines()
        .find(|line| line.contains("=LINE('',#"))
        .expect("a line")
        .to_owned();
    let number = line
        .strip_prefix('#')
        .and_then(|rest| rest.split('=').next())
        .expect("an id")
        .to_owned();
    let edge = edge_of(&text, &number);
    let refs: Vec<String> = edge
        .split('#')
        .skip(1)
        .filter_map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            (!digits.is_empty()).then_some(digits)
        })
        .collect();
    let corners: Vec<String> = refs[1..3]
        .iter()
        .map(|vertex| {
            text.lines()
                .find(|line| line.starts_with(&format!("#{vertex}=")))
                .expect("the vertex")
                .split('#')
                .nth(2)
                .and_then(|rest| rest.split(')').next())
                .expect("its point")
                .to_owned()
        })
        .collect();
    let spline = format!(
        "#{number}=B_SPLINE_CURVE_WITH_KNOTS('',1,(#{},#{}),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);",
        corners[0], corners[1]
    );
    let read_once = read(&text.replace(&line, &spline), "once");

    let written = step_text(&read_once, Unit::Millimetre).expect("a spline is written now");
    assert!(
        written.contains("B_SPLINE_CURVE_WITH_KNOTS"),
        "the file states the curve it read"
    );
    let read_twice = read(&written, "twice");
    assert_eq!(
        read_twice
            .curves
            .iter()
            .filter(|curve| matches!(curve, CurveDef::Nurbs(_)))
            .count(),
        1,
        "one spline in, one spline out"
    );
    assert!(
        (mass::volume(&read_twice) - mass::volume(&round)).abs() <= 1e-9 * mass::volume(&round),
        "and the body still weighs what it weighed"
    );
}

#[test]
fn a_multi_span_spline_writes_its_knots_as_real_numbers() {
    // A knot of 0.25 is written `0.25`: the writer formats reals through the same `real()` the rest of the file
    // uses, so the old `format!("{knot}.")` — which emitted `0.25.` — cannot come back. The curve is five
    // collinear control points with interior knots, which is the straight edge the file already had.
    let round = plate();
    let text = step_text(&round, Unit::Millimetre).expect("it writes");
    let line = text
        .lines()
        .find(|line| line.contains("=LINE('',#"))
        .expect("a line")
        .to_owned();
    let number = line
        .strip_prefix('#')
        .and_then(|rest| rest.split('=').next())
        .expect("an id")
        .to_owned();
    let edge = edge_of(&text, &number);
    let refs: Vec<String> = edge
        .split('#')
        .skip(1)
        .filter_map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            (!digits.is_empty()).then_some(digits)
        })
        .collect();
    let corners: Vec<String> = refs[1..3]
        .iter()
        .map(|vertex| {
            text.lines()
                .find(|line| line.starts_with(&format!("#{vertex}=")))
                .expect("the vertex")
                .split('#')
                .nth(2)
                .and_then(|rest| rest.split(')').next())
                .expect("its point")
                .to_owned()
        })
        .collect();
    // The two corners' coordinates, so three interior control points can be placed along the edge.
    let point_of = |reference: &str| -> [f64; 3] {
        let line = text
            .lines()
            .find(|line| line.starts_with(&format!("#{reference}=")))
            .expect("the point");
        let numbers: Vec<f64> = line
            .split(['(', ')', ','])
            .filter_map(|part| part.trim().parse::<f64>().ok())
            .collect();
        [numbers[0], numbers[1], numbers[2]]
    };
    let (from, to) = (point_of(&corners[0]), point_of(&corners[1]));
    let along = |fraction: f64| {
        [
            from[0] + (to[0] - from[0]) * fraction,
            from[1] + (to[1] - from[1]) * fraction,
            from[2] + (to[2] - from[2]) * fraction,
        ]
    };
    let extra: Vec<String> = [0.25, 0.5, 0.75]
        .iter()
        .enumerate()
        .map(|(index, fraction)| {
            let point = along(*fraction);
            format!(
                "#{} =CARTESIAN_POINT('',({}, {}, {}));",
                900_000 + index,
                point[0],
                point[1],
                point[2]
            )
        })
        .collect();
    let controls = format!("#{},#900000,#900001,#900002,#{}", corners[0], corners[1]);
    let spline = format!(
        "#{number}=B_SPLINE_CURVE_WITH_KNOTS('',1,({controls}),.UNSPECIFIED.,.F.,.F.,(2,1,1,1,2),(0.,0.25,0.5,0.75,1.),.UNSPECIFIED.);"
    );
    let replaced = text.replace(&line, &spline);
    // The three interior control points go in just before the file's closing `ENDSEC`.
    let closed = replaced.replace(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!("{}\nENDSEC;\nEND-ISO-10303-21;", extra.join("\n")),
    );
    assert_ne!(
        closed, replaced,
        "the extra points were written into the file"
    );
    let once = read(&closed, "multi-span");

    let written = step_text(&once, Unit::Millimetre).expect("the multi-span spline writes");
    assert!(
        written.contains("0.25") && written.contains("0.75"),
        "the interior knots travel as the reals they are"
    );
    assert!(
        !written.contains("0.25.") && !written.contains("0.75."),
        "a knot is not written with a trailing dot: {}",
        written
            .lines()
            .find(|line| line.contains("B_SPLINE_CURVE_WITH_KNOTS"))
            .unwrap_or("no spline")
    );
    let twice = read(&written, "multi-span-again");
    assert!(
        (mass::volume(&twice) - mass::volume(&round)).abs() <= 1e-9 * mass::volume(&round),
        "and the body still weighs what it weighed"
    );
}

fn vertex_at<'a>(text: &'a str, coordinates: &str) -> &'a str {
    let reference = |suffix: &str| {
        text.lines()
            .find(|l| l.ends_with(suffix))
            .expect("STEP record")
            .split_once('=')
            .expect("entity assignment")
            .0
    };
    let point = reference(&format!("=CARTESIAN_POINT('',({coordinates}));"));
    reference(&format!("=VERTEX_POINT('',{point});"))
}

#[test]
fn adjacent_edges_bound_distinct_intervals_of_one_extended_spline() {
    let text = step_text(&plate(), Unit::Millimetre).unwrap();
    // Replace two consecutive edges on the bottom rim. Both end vertices
    // lie inside the basis curve. The corner is an interior knot.
    let vertices =
        ["-10.0,-5.0,-5.0", "10.0,-5.0,-5.0", "10.0,5.0,-5.0"].map(|xyz| vertex_at(&text, xyz));
    for (sense, controls) in [
        ("T", "#900001,#900002,#900003"),
        ("F", "#900003,#900002,#900001"),
    ] {
        let mut input = text.clone();
        for pair in vertices.windows(2) {
            let prefix = format!("=EDGE_CURVE('',{},{},", pair[0], pair[1]);
            let edge = text.lines().find(|l| l.contains(&prefix)).unwrap();
            let id = edge.split_once('=').unwrap().0;
            input = input.replace(edge, &format!("{id}{prefix}#900004,.{sense}.);"));
        }
        let input = input.replace("DATA;", &format!("DATA;
#900001=CARTESIAN_POINT('',(-12.,-5.,-5.));
#900002=CARTESIAN_POINT('',(10.,-5.,-5.));
#900003=CARTESIAN_POINT('',(10.,7.,-5.));
#900004=B_SPLINE_CURVE_WITH_KNOTS('',1,({controls}),.UNSPECIFIED.,.F.,.F.,(2,1,2),(2.,3.,8.),.UNSPECIFIED.);"));
        let detached = input.replace("(-12.,-5.,-5.)", "(-12.,-5.,-6.)");
        let err = try_read(&detached, "detached").unwrap_err();
        assert!(err.to_string().contains("EDGE_CURVE"), "{err}");
        // The same basis with contradictory endpoints outside this
        // solid's topology must not affect the referenced edges.
        let input = input.replace(
            "DATA;",
            &format!(
                "DATA;\n#900005=EDGE_CURVE('',{},{},#900004,.{sense}.);",
                vertices[2], vertices[0]
            ),
        );
        let body = read(&input, "bounded");
        for b in [
            &body,
            &read(&step_text(&body, Unit::Millimetre).unwrap(), "reopened"),
        ] {
            validate(b).unwrap();
            let mut count = 0;
            for e in &b.edges {
                let curve = b.curve(e.curve).unwrap();
                if !matches!(curve, CurveDef::Nurbs(_)) {
                    continue;
                }
                count += 1;
                for (i, id) in e.vertices.iter().enumerate() {
                    assert!(
                        curve
                            .point_at(i as f64)
                            .distance(b.vertex(*id).unwrap().point)
                            < 1e-8
                    );
                }
            }
            assert_eq!(count, 2);
            assert!((mass::try_volume(b).unwrap() - 2000.).abs() < 1e-7);
        }
    }
}

/// A fitted edge can end slightly off its vertex. The nearest parameter
/// can be one rounding step inside the endpoint, too close to form
/// another knot. A real overhang still has to be trimmed.
#[test]
fn spline_edges_keep_incident_ends_but_trim_distinct_overhangs() {
    // State the extended basis curve in the input, not in a malformed output body.
    let text = step_text(&plate(), Unit::Millimetre).expect("writes");
    let low = vertex_at(&text, "-10.0,-5.0,-5.0");
    let high = vertex_at(&text, "-10.0,-5.0,5.0");
    let prefix = format!("=EDGE_CURVE('',{low},{high},");
    let edge = text
        .lines()
        .find(|line| line.contains(&prefix))
        .expect("vertical");
    let id = edge.split_once('=').unwrap().0;
    for (tag, extra) in [
        ("roundoff", f64::EPSILON),
        ("overhang", 0.001),
        ("short", -0.02),
    ] {
        let z = 5. + 10. * extra;
        let mid = -5. + 0.75 * (z + 5.);
        let text = text.replace(edge, &format!("{id}{prefix}#900004,.T.);
#900001=CARTESIAN_POINT('',(-10.,-5.,-5.));
#900002=CARTESIAN_POINT('',(-9.9999999999625,-5.,{mid:?}));
#900003=CARTESIAN_POINT('',(-9.99999999995,-5.,{z:?}));
#900004=B_SPLINE_CURVE_WITH_KNOTS('',1,(#900001,#900002,#900003),.UNSPECIFIED.,.F.,.F.,(2,1,2),(0.,0.75,1.),.UNSPECIFIED.);"));
        if extra < 0. {
            assert!(try_read(&text, tag).is_err(), "a curve missing its vertex");
            continue;
        }
        let read = read(&text, tag);
        validate(&read).expect("closed");
        let edge = read
            .curves
            .iter()
            .find(|c| matches!(c, CurveDef::Nurbs(_)))
            .expect("spline edge");
        let p = edge.point_at(1.);
        assert!((p.z.abs() - 5.).abs() < 1e-12, "{p:?}");
    }
}
