//! M3 half 1: exact UV imprinting and parameter-space face splitting.
//!
//! Every test here is a claim with a number behind it: the pieces a split makes are the pieces that
//! were asked for, they still add up to the face they came from, they satisfy the structural rules
//! the kernel promises, and two runs make the same body. The fixtures are hand-stated sheets
//! because a sheet is exactly what a face split produces: one face of a few curves, with no other
//! face in the way.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::TAU;

use cadio_kernel::face_split::{FaceSplitError, SplitCurve, split_face};
use cadio_kernel::mass;
use cadio_kernel::pcurve;
use cadio_kernel::ssi::{SsiOutcome, intersect_surfaces};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::validate::validate;
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Point2, Point3,
    Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, TopologyChange, Vector3, Vertex,
};

/// A sheet whose one face is bounded by `loops`, each a chain of curves that closes on itself.
///
/// The chains are the fixtures' responsibility: each curve ends where the next begins, so the
/// vertices are shared and the loops are the chains the model states.
fn sheet(surface: SurfaceDef, loops: Vec<Vec<CurveDef>>) -> (Body, EntityId) {
    let tolerance = Tolerance::default();
    let mut body = Body {
        id: EntityId::new(0),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance,
    };
    let mut faces = Vec::new();
    let mut next = 1_u64;
    for curves in loops {
        let count = curves.len();
        let mut corners = Vec::with_capacity(count);
        for curve in &curves {
            let id = EntityId::new(next);
            next += 1;
            body.vertices.push(Vertex {
                id,
                point: curve.point_at(0.0),
                tolerance,
            });
            corners.push(id);
        }
        let mut coedges = Vec::new();
        for (index, curve) in curves.into_iter().enumerate() {
            let id = EntityId::new(next);
            next += 1;
            body.curves.push(curve);
            body.edges.push(Edge {
                id,
                curve: CurveRef(body.curves.len() - 1),
                vertices: [corners[index], corners[(index + 1) % count]],
                tolerance,
            });
            coedges.push(Coedge {
                edge: id,
                sense: Sense::Forward,
                pcurve: None,
            });
        }
        faces.push(Face {
            id: EntityId::new(next),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance,
        });
        next += 1;
    }
    body.shells.push(Shell::new(faces));
    let face = body.shells[0].faces[0].id;
    pcurve::fill_pcurves(&mut body);
    (body, face)
}

/// The cut a surface states for a curve, as both halves of one statement.
fn cut(surface: &SurfaceDef, curve: CurveDef, closed: bool) -> SplitCurve {
    let pcurve = pcurve::curve_on(surface, &curve).expect("the cut lies on the face's surface");
    SplitCurve::new(curve, pcurve, closed)
}

/// The same pcurve moved by whole periods in its first parameter: one statement of one cut in
/// another turn of a periodic chart.
fn shifted_u(pcurve: &cadio_model::PCurve, by: f64) -> cadio_model::PCurve {
    match pcurve {
        cadio_model::PCurve::Line2 { from, to } => cadio_model::PCurve::Line2 {
            from: Point2::new(from.x + by, from.y),
            to: Point2::new(to.x + by, to.y),
        },
        other => other.clone(),
    }
}

/// A 20 x 20 plate at `z = 0`.
fn plate() -> (Body, EntityId, SurfaceDef) {
    let surface = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let corners = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        Point3::new(20.0, 20.0, 0.0),
        Point3::new(0.0, 20.0, 0.0),
    ];
    let curves = (0..4)
        .map(|index| CurveDef::line(corners[index], corners[(index + 1) % 4]))
        .collect();
    let (body, face) = sheet(surface.clone(), vec![curves]);
    (body, face, surface)
}

fn face_count(body: &Body) -> usize {
    body.shells.iter().map(|shell| shell.faces.len()).sum()
}

/// The `Split` entry a journal states for a face.
fn split_lineage(journal: &cadio_model::TopologyJournal, face: EntityId) -> Option<Vec<EntityId>> {
    journal.changes().iter().find_map(|change| match change {
        TopologyChange::Split { from, into } if *from == face => Some(into.clone()),
        _ => None,
    })
}

/// A diagonal chord splits a square plate into two triangles: the areas still add up, the sheet
/// validates, and the journal says which face became which.
#[test]
fn a_diagonal_chord_splits_a_plate_in_two() {
    let (body, face, surface) = plate();
    let before = mass::area(&body);
    let diagonal = cut(
        &surface,
        CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(20.0, 20.0, 0.0)),
        false,
    );
    let result =
        split_face(&body, face, &[diagonal], Tolerance::default()).expect("the plate splits");

    assert_eq!(result.sheet.kind, BodyKind::Sheet);
    assert_eq!(result.face_ids.len(), 2, "one face became two");
    assert_eq!(face_count(&result.sheet), 2);
    assert_eq!(
        split_lineage(&result.journal, face),
        Some(result.face_ids.clone()),
        "the journal states the lineage"
    );
    match validate(&result.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the split sheet must validate: {error:?}"),
    }
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-12,
        "the pieces weigh {area} against {before}"
    );
}

/// Close cuts may share an imprint or meet a corner. The resulting rim
/// still spans the full width and a resolvable gap remains a separate edge.
#[test]
fn neighboring_imprints_preserve_the_whole_rim() {
    let (body, face, surface) = plate();
    let chord = |x, end| {
        cut(
            &surface,
            CurveDef::line(Point3::new(x, 0.0, 0.0), Point3::new(end, 20.0, 0.0)),
            false,
        )
    };
    let check = |cuts: &[SplitCurve], pieces| {
        let result = split_face(&body, face, cuts, Tolerance::for_scale(20.0))
            .expect("the cuts split the plate");
        let sheet = &result.sheet;
        validate(sheet).expect("a valid sheet");
        assert_eq!(face_count(sheet), cuts.len() + 1);
        for corner in &body.vertices {
            assert!(
                sheet.vertices.iter().any(|v| v.point == corner.point),
                "missing corner {:?}",
                corner.point
            );
        }
        let widths: Vec<_> = sheet
            .curves
            .iter()
            .filter_map(|curve| {
                let a = curve.point_at(0.0);
                let b = curve.point_at(1.0);
                (a.y == 20.0 && b.y == 20.0).then_some((b.x - a.x).abs())
            })
            .collect();
        assert_eq!(widths.len(), pieces);
        assert!(
            (widths.iter().sum::<f64>() - 20.0).abs() < 1e-10,
            "widths {widths:?}"
        );
        assert!((mass::area(sheet) - 400.0).abs() < 1e-10);
    };
    for (gap, pieces) in [(0.0, 1), (1e-6, 1), (1e-3, 2)] {
        let mut cuts = [chord(0.0, 10.0), chord(20.0, 10.0 + gap)];
        check(&cuts, pieces + 1);
        cuts.reverse();
        check(&cuts, pieces + 1);
        check(&[chord(0.0, 20.0 - gap)], pieces);
        check(&[chord(20.0, gap)], pieces);
    }
}

#[test]
fn an_extended_cut_stops_at_the_rim_in_both_directions() {
    let (body, face, surface) = plate();
    let a = Point3::new(10., -0.0001, 0.);
    let b = Point3::new(10., 20.0001, 0.);
    for (start, end) in [(a, b), (b, a)] {
        let chord = cut(&surface, CurveDef::line(start, end), false);
        let result = split_face(&body, face, &[chord], Tolerance::for_scale(20.)).unwrap();
        let sheet = &result.sheet;
        validate(sheet).unwrap();
        assert_eq!(face_count(sheet), 2);
        let section = sheet
            .curves
            .iter()
            .find(|curve| (curve.point_at(0.5).x - 10.).abs() < 1e-10)
            .expect("vertical split edge");
        let mut ys = [section.point_at(0.).y, section.point_at(1.).y];
        ys.sort_by(f64::total_cmp);
        assert!(ys[0].abs() < 1e-10 && (ys[1] - 20.).abs() < 1e-10, "{ys:?}");
    }
}

/// Corner tolerances stay on the original corners. A cut in the middle of
/// the same rim uses the face and edge tolerances at its new vertex.
#[test]
fn splitting_a_rim_keeps_tolerance_local_to_each_vertex() {
    let (mut body, face, surface) = plate();
    let tolerance = Tolerance::for_scale(20.0);
    let corner = Tolerance::for_scale(200.0);
    for vertex in &mut body.vertices {
        vertex.tolerance = corner;
    }
    let chord = cut(
        &surface,
        CurveDef::line(Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 20.0, 0.0)),
        false,
    );
    let split = split_face(&body, face, &[chord], tolerance).expect("the chord splits the plate");
    assert_eq!(split.sheet.vertices.len(), 6);
    for vertex in &split.sheet.vertices {
        let expected = if vertex.point.x == 10.0 {
            tolerance
        } else {
            corner
        };
        assert_eq!(vertex.tolerance.linear(), expected.linear());
    }
}

/// A 2 x 2 cross cuts the square four times over, and the four pieces are the square again. The
/// cuts cross each other as well as the rims, so this is the imprint of both kinds in one test.
#[test]
fn a_cross_splits_a_plate_into_four() {
    let (body, face, surface) = plate();
    let before = mass::area(&body);
    let vertical = cut(
        &surface,
        CurveDef::line(Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 20.0, 0.0)),
        false,
    );
    let horizontal = cut(
        &surface,
        CurveDef::line(Point3::new(0.0, 10.0, 0.0), Point3::new(20.0, 10.0, 0.0)),
        false,
    );
    let result = split_face(&body, face, &[vertical, horizontal], Tolerance::default())
        .expect("the plate splits");

    assert_eq!(result.face_ids.len(), 4, "two cuts make four pieces");
    assert_eq!(face_count(&result.sheet), 4);
    match validate(&result.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the split sheet must validate: {error:?}"),
    }
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-12,
        "the pieces weigh {area} against {before}"
    );
    // The middle of the cross is one vertex shared by all four pieces, and each cut's two halves
    // are interior edges used once each way. A vertex nobody shares would be four vertices.
    let shared = result
        .sheet
        .vertices
        .iter()
        .filter(|vertex| {
            result
                .sheet
                .shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .filter(|face| {
                    face.loops
                        .iter()
                        .flat_map(|loop_| &loop_.coedges)
                        .any(|coedge| {
                            result
                                .sheet
                                .edge(coedge.edge)
                                .is_some_and(|edge| edge.vertices.contains(&vertex.id))
                        })
                })
                .count()
                >= 4
        })
        .count();
    assert_eq!(shared, 1, "the crossing is one vertex");
}

/// A circle punched out of the plate's interior makes an annulus and a disc. The annulus states its
/// hole, and the two faces share the circle's edges in opposite senses, so the sheet is one surface.
#[test]
fn a_closed_circle_punches_a_disc_out_of_a_plate() {
    let (body, face, surface) = plate();
    let before = mass::area(&body);
    let circle = cut(
        &surface,
        CurveDef::circle(
            Point3::new(10.0, 10.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            3.0,
        ),
        true,
    );
    let result =
        split_face(&body, face, &[circle], Tolerance::default()).expect("the plate splits");

    assert_eq!(result.face_ids.len(), 2, "an annulus and a disc");
    match validate(&result.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the split sheet must validate: {error:?}"),
    }
    let faces = &result.sheet.shells[0].faces;
    let holed = faces
        .iter()
        .find(|face| face.loops.len() == 2)
        .expect("the annulus states a hole");
    assert!(
        holed.loops.iter().any(|loop_| loop_.internal),
        "the hole is stated as internal"
    );
    let disc = faces
        .iter()
        .find(|face| face.loops.len() == 1)
        .expect("the disc is one loop");
    let rim: Vec<EntityId> = disc.loops[0]
        .coedges
        .iter()
        .map(|coedge| coedge.edge)
        .collect();
    assert_eq!(rim.len(), 2, "the circle is cut in two at one imprint");
    for edge in rim {
        let mut forward = 0;
        let mut reversed = 0;
        for face in faces {
            for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
                if coedge.edge == edge {
                    match coedge.sense {
                        Sense::Forward => forward += 1,
                        Sense::Reversed => reversed += 1,
                    }
                }
            }
        }
        assert_eq!(
            (forward, reversed),
            (1, 1),
            "the rim is shared once each way, so the sheet stays one surface"
        );
    }
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-9,
        "the pieces weigh {area} against {before}"
    );
}

/// An elliptical face split by a chord through its own vertices: the arcs keep their kind, so the
/// two halves are stated as exactly as the ellipse was.
#[test]
fn an_elliptical_face_splits_along_a_chord() {
    let surface = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let ellipse = CurveDef::ellipse(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        10.0,
        5.0,
    );
    let (body, face) = sheet(surface.clone(), vec![vec![ellipse.clone()]]);
    let before = mass::area(&body);
    let chord = cut(
        &surface,
        CurveDef::line(ellipse.point_at(0.0), ellipse.point_at(0.5)),
        false,
    );
    let result =
        split_face(&body, face, &[chord], Tolerance::default()).expect("the ellipse splits");
    assert_eq!(result.face_ids.len(), 2, "the chord halves the ellipse");
    match validate(&result.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the split sheet must validate: {error:?}"),
    }
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-12,
        "the halves weigh {area} against {before}"
    );
}

/// A half-cylinder wall: `u` from `0` to `2.5` radians about the axis, `h` from `0` to `10`.
fn wall() -> (Body, EntityId, SurfaceDef) {
    let surface = SurfaceDef::Cylinder {
        origin: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        radius: 5.0,
    };
    let at = |u: f64, v: f64| surface.eval(u, v).point;
    let span = 2.5;
    let height = 10.0;
    let curves = vec![
        CurveDef::arc(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            5.0,
            0.0,
            span,
        ),
        CurveDef::line(at(span, 0.0), at(span, height)),
        CurveDef::arc(
            Point3::new(0.0, 0.0, height),
            Vector3::new(0.0, 0.0, 1.0),
            5.0,
            span,
            -span,
        ),
        CurveDef::line(at(0.0, height), at(0.0, 0.0)),
    ];
    let (body, face) = sheet(surface.clone(), vec![curves]);
    (body, face, surface)
}

/// An axial and a circumferential cut on a cylinder wall: the chart's `u` is an angle, so the cut
/// stated one whole turn away is the same cut, and the four pieces are the wall again.
#[test]
fn a_cylinder_wall_splits_along_its_own_parameters() {
    let (body, face, surface) = wall();
    let before = mass::area(&body);
    let at = |u: f64, v: f64| surface.eval(u, v).point;
    let axial = cut(
        &surface,
        CurveDef::line(at(1.25, 0.0), at(1.25, 10.0)),
        false,
    );
    let circumferential = cut(
        &surface,
        CurveDef::arc(
            Point3::new(0.0, 0.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            5.0,
            0.0,
            2.5,
        ),
        false,
    );
    let result = split_face(
        &body,
        face,
        &[axial.clone(), circumferential.clone()],
        Tolerance::default(),
    )
    .expect("the wall splits");
    assert_eq!(result.face_ids.len(), 4, "two cuts make four pieces");
    match validate(&result.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the split sheet must validate: {error:?}"),
    }
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-12,
        "the pieces weigh {area} against {before}"
    );

    // The same cut, stated a whole period earlier, is the same cut: the chart has to align it
    // before anything is crossed. Without that the two curves never meet and nothing splits.
    let away = SplitCurve::new(
        circumferential.curve_3d.clone(),
        shifted_u(&circumferential.pcurve, -TAU),
        circumferential.closed,
    );
    let wrapped = split_face(&body, face, &[axial, away], Tolerance::default())
        .expect("a cut stated in another period is the same cut");
    assert_eq!(wrapped.face_ids.len(), 4);
    match validate(&wrapped.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the wrapped split sheet must validate: {error:?}"),
    }
}

/// A four-sided patch of a sphere: `u` from `0.4` to `2.6`, `v` from `-0.7` to `0.7`.
fn spherical_patch() -> (Body, EntityId, SurfaceDef, Domain) {
    let radius = 5.0;
    let surface = SurfaceDef::Sphere {
        centre: Point3::new(0.0, 0.0, 0.0),
        radius,
    };
    let domain = Domain::new(0.4, 2.6, -0.7, 0.7);
    let at = |u: f64, v: f64| surface.eval(u, v).point;
    let (u0, u1, v0, v1) = (domain.u0, domain.u1, domain.v0, domain.v1);
    let meridian = |u: f64| Vector3::new(-u.sin(), u.cos(), 0.0);
    let arc =
        |centre: Point3, normal: Vector3, radius: f64, from: Point3, middle: Point3, to: Point3| {
            for ccw in [true, false] {
                let curve = CurveDef::arc_between(centre, normal, radius, from, to, ccw);
                if curve.point_at(0.5).distance(middle) <= 1e-9 {
                    return curve;
                }
            }
            panic!("no arc of that circle passes through the middle point");
        };
    let equatorial = (u0 + u1) * 0.5;
    let curves = vec![
        arc(
            Point3::new(0.0, 0.0, radius * v0.sin()),
            Vector3::new(0.0, 0.0, 1.0),
            radius * v0.cos(),
            at(u0, v0),
            at(equatorial, v0),
            at(u1, v0),
        ),
        arc(
            Point3::new(0.0, 0.0, 0.0),
            meridian(u1),
            radius,
            at(u1, v0),
            at(u1, (v0 + v1) * 0.5),
            at(u1, v1),
        ),
        arc(
            Point3::new(0.0, 0.0, radius * v1.sin()),
            Vector3::new(0.0, 0.0, 1.0),
            radius * v1.cos(),
            at(u1, v1),
            at(equatorial, v1),
            at(u0, v1),
        ),
        arc(
            Point3::new(0.0, 0.0, 0.0),
            meridian(u0),
            radius,
            at(u0, v1),
            at(u0, (v0 + v1) * 0.5),
            at(u0, v0),
        ),
    ];
    let (body, face) = sheet(surface.clone(), vec![curves]);
    (body, face, surface, domain)
}

/// A patch of a sphere cut by a real surface–surface intersection: the branch the sphere and a plane
/// through its axis state, lifted onto the patch's own curve and pcurve.
#[test]
fn a_spherical_patch_splits_along_an_ssi_branch() {
    let (body, face, surface, patch) = spherical_patch();
    let normal = Vector3::new(-1.5_f64.sin(), 1.5_f64.cos(), 0.0);
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal,
    };
    let tolerance = Tolerance::for_scale(20.0);
    let outcome = intersect_surfaces(
        &plane,
        Domain::new(-10.0, 10.0, -10.0, 10.0),
        &surface,
        patch,
        tolerance,
    )
    .expect("a plane through the axis crosses the patch");
    let SsiOutcome::Transverse { branches } = outcome else {
        panic!("the pair is transverse, not {outcome:?}");
    };
    assert_eq!(branches.len(), 1, "one meridian lies on the patch");
    let branch = &branches[0];
    let cut = SplitCurve::from_ssi_b(branch);
    assert_eq!(cut.curve_3d, CurveDef::Nurbs(branch.curve_3d.clone()));

    let result = split_face(&body, face, &[cut], tolerance).expect("the patch splits in two");
    assert_eq!(result.face_ids.len(), 2, "the meridian divides the patch");
    match validate(&result.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the split sheet must validate: {error:?}"),
    }
    // The branch is on the sphere and on the patch: it ends on both parallels.
    assert!(
        branch.max_error <= tolerance.linear(),
        "the branch reports its own error: {:e}",
        branch.max_error
    );
}

/// K0: the same input twice makes the same body and the same journal, to the byte.
#[test]
fn two_runs_make_the_same_split() {
    let (body, face, surface) = plate();
    let vertical = cut(
        &surface,
        CurveDef::line(Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 20.0, 0.0)),
        false,
    );
    let horizontal = cut(
        &surface,
        CurveDef::line(Point3::new(0.0, 10.0, 0.0), Point3::new(20.0, 10.0, 0.0)),
        false,
    );
    let one = split_face(
        &body,
        face,
        &[vertical.clone(), horizontal.clone()],
        Tolerance::default(),
    )
    .expect("the plate splits");
    let other = split_face(&body, face, &[vertical, horizontal], Tolerance::default())
        .expect("the plate splits again");
    assert_eq!(one.journal, other.journal);
    assert_eq!(one.face_ids, other.face_ids);
    assert_eq!(one.sheet, other.sheet);
    let one_text = serde_json::to_string(&one.sheet).expect("a sheet serialises");
    let other_text = serde_json::to_string(&other.sheet).expect("a sheet serialises");
    assert_eq!(one_text, other_text, "the sheet is byte-identical");
}

/// Refusals name their reason: no tolerance, no face, nothing to cut with.
#[test]
fn refusals_are_named() {
    let (body, face, surface) = plate();
    let diagonal = cut(
        &surface,
        CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(20.0, 20.0, 0.0)),
        false,
    );
    assert!(
        Tolerance::default().with_linear(0.0).is_none(),
        "zero linear tolerance is refused at construction"
    );
    assert_eq!(
        split_face(&body, face, &[], Tolerance::default()),
        Err(FaceSplitError::NoOpSplit)
    );
    assert_eq!(
        split_face(
            &body,
            EntityId::new(9_999),
            std::slice::from_ref(&diagonal),
            Tolerance::default()
        ),
        Err(FaceSplitError::FaceNotFound {
            face: EntityId::new(9_999)
        })
    );
}

/// The arc of one circle from `from` to `to` that passes through `middle`.
fn arc_through(
    centre: Point3,
    normal: Vector3,
    radius: f64,
    from: Point3,
    middle: Point3,
    to: Point3,
) -> CurveDef {
    for ccw in [true, false] {
        let curve = CurveDef::arc_between(centre, normal, radius, from, to, ccw);
        if curve.point_at(0.5).distance(middle) <= 1e-9 {
            return curve;
        }
    }
    panic!("no arc of that circle passes through the middle point");
}

/// A rectangular plate of the given size at `z = 0`, its loop counter-clockwise in the chart.
fn plate_of(width: f64, height: f64) -> (Body, EntityId, SurfaceDef) {
    let surface = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let corners = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(width, 0.0, 0.0),
        Point3::new(width, height, 0.0),
        Point3::new(0.0, height, 0.0),
    ];
    let curves = (0..4)
        .map(|index| CurveDef::line(corners[index], corners[(index + 1) % 4]))
        .collect();
    let (body, face) = sheet(surface.clone(), vec![curves]);
    (body, face, surface)
}

/// The signed area a loop encloses in its face's parameters, walked as its coedges state it.
fn loop_chart_area(loop_: &Loop) -> f64 {
    let mut points: Vec<Point2> = Vec::new();
    for coedge in &loop_.coedges {
        let pcurve = coedge.pcurve.as_ref().expect("a stated rim");
        for step in 0..8 {
            let along = step as f64 / 8.0;
            let t = if coedge.sense == Sense::Forward {
                along
            } else {
                1.0 - along
            };
            points.push(pcurve.point_at(t));
        }
    }
    let mut total = 0.0;
    let mut previous = points[points.len() - 1];
    for point in &points {
        total += previous.x * point.y - point.x * previous.y;
        previous = *point;
    }
    total * 0.5
}

/// One face's area, measured by the model's own closed forms.
fn face_area_of(body: &Body, face: &Face) -> f64 {
    let one = Body {
        shells: vec![Shell {
            boundary: None,
            faces: vec![face.clone()],
        }],
        ..body.clone()
    };
    mass::area(&one)
}

fn valid(result: &cadio_kernel::face_split::FaceSplitResult) {
    match validate(&result.sheet) {
        Ok(()) => {}
        Err(error) => panic!("the split sheet must validate: {error:?}"),
    }
}

/// Two equal circles crossing: the imprint is a curve–curve meeting where a straight chord would
/// never be, so a Newton step that walks the wrong way along the first curve shows up as a corner
/// that does not stand on the cut.
#[test]
fn an_intersecting_arc_imprints_on_a_circular_face() {
    let surface = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let rim = CurveDef::circle(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        10.0,
    );
    let (body, face) = sheet(surface.clone(), vec![vec![rim]]);
    let before = mass::area(&body);
    let lift = (100.0_f64 - 25.0).sqrt();
    let upper = Point3::new(5.0, lift, 0.0);
    let lower = Point3::new(5.0, -lift, 0.0);
    let arc = cut(
        &surface,
        arc_through(
            Point3::new(10.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            10.0,
            upper,
            Point3::new(0.0, 0.0, 0.0),
            lower,
        ),
        false,
    );
    let result = split_face(&body, face, &[arc], Tolerance::default()).expect("the disc splits");

    assert_eq!(result.face_ids.len(), 2, "the arc halves the disc");
    valid(&result);
    // Every corner stands on every curve that ends in it: that is what an exact imprint means, and
    // a Newton step solved with the wrong sign cannot land there.
    for vertex in &result.sheet.vertices {
        for edge in &result.sheet.edges {
            if !edge.vertices.contains(&vertex.id) {
                continue;
            }
            let curve = result.sheet.curve(edge.curve).expect("a stated curve");
            let distance = cadio_kernel::validate::distance_to_curve(curve, vertex.point);
            assert!(
                distance <= 1e-11,
                "corner {} stands {distance:e} from its curve",
                vertex.id
            );
        }
    }
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-9,
        "the pieces weigh {area} against {before}"
    );
}

/// A shallow chord cuts a 30-degree cap off a disc, so the remaining 330-degree arc meets the chord
/// at 15 degrees. The quarter-span chord of that arc stands forty degrees away from the direction
/// the arc actually leaves in, and no fifteen-degree wedge at the corner survives that.
#[test]
fn a_shallow_chord_keeps_the_corner_order() {
    let surface = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let rim = CurveDef::circle(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        10.0,
    );
    let (body, face) = sheet(surface.clone(), vec![vec![rim]]);
    let before = mass::area(&body);
    let at = |degrees: f64| {
        let angle: f64 = degrees.to_radians();
        Point3::new(10.0 * angle.cos(), 10.0 * angle.sin(), 0.0)
    };
    // The cap sits at 285..315 degrees: the chord meets the rim at 15 degrees on each side, and
    // the quarter-span chord of the 330-degree remainder points into the wrong wedge entirely.
    let chord = cut(&surface, CurveDef::line(at(285.0), at(315.0)), false);
    let result =
        split_face(&body, face, &[chord], Tolerance::default()).expect("the cap comes off");

    assert_eq!(result.face_ids.len(), 2, "a cap and the rest of the disc");
    valid(&result);
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-12,
        "the pieces weigh {area} against {before}"
    );
    // The cap is a 30-degree circular segment, and the model integrates it exactly.
    let cap = 50.0 * (std::f64::consts::PI / 6.0 - 0.5);
    let smallest = result
        .sheet
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face_area_of(&result.sheet, face))
        .fold(f64::INFINITY, f64::min);
    assert!(
        (smallest - cap).abs() <= cap * 1e-9,
        "the cap weighs {smallest} against {cap}"
    );
}

/// The same plate stated the other way round — clockwise in the chart, with the face saying it is
/// the reversed side of its surface, as a bore's wall or a cap on the far side does. Its pieces have
/// to be stated the same way round.
#[test]
fn a_reversed_face_splits_in_its_own_winding() {
    let surface = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let corners = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 20.0, 0.0),
        Point3::new(20.0, 20.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
    ];
    let curves = (0..4)
        .map(|index| CurveDef::line(corners[index], corners[(index + 1) % 4]))
        .collect();
    let (mut body, face) = sheet(surface.clone(), vec![curves]);
    body.shells[0].faces[0].sense = Sense::Reversed;
    let before = mass::area(&body);
    assert!(
        loop_chart_area(&body.shells[0].faces[0].loops[0]) < 0.0,
        "the fixture winds clockwise in the chart"
    );
    let diagonal = cut(
        &surface,
        CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(20.0, 20.0, 0.0)),
        false,
    );
    let result = split_face(&body, face, &[diagonal], Tolerance::default())
        .expect("the reversed plate splits");

    assert_eq!(result.face_ids.len(), 2, "the diagonal halves it");
    valid(&result);
    for face in &result.sheet.shells[0].faces {
        for loop_ in &face.loops {
            let area = loop_chart_area(loop_);
            assert!(
                area < 0.0,
                "a reversed face's loop keeps its own winding, not {area}"
            );
        }
    }
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-12,
        "the pieces weigh {area} against {before}"
    );
}

/// An elongated plate punched by a tiny circle near one end. The witness a cycle is judged by has to
/// be its own size: a thousandth of the plate is wider than the hole and lands outside the plate
/// altogether, which loses the disc and, with it, the split.
#[test]
fn a_small_hole_in_a_long_plate_keeps_its_witness() {
    let (body, face, surface) = plate_of(10.0, 1000.0);
    let before = mass::area(&body);
    let hole = cut(
        &surface,
        CurveDef::circle(Point3::new(5.0, 0.4, 0.0), Vector3::new(0.0, 0.0, 1.0), 0.3),
        true,
    );
    let result = split_face(&body, face, &[hole], Tolerance::default())
        .expect("the tiny hole still punches a disc");

    assert_eq!(result.face_ids.len(), 2, "an annulus and a disc");
    valid(&result);
    let holed = result.sheet.shells[0]
        .faces
        .iter()
        .find(|face| face.loops.len() == 2)
        .expect("the annulus states its hole");
    assert!(holed.loops.iter().any(|loop_| loop_.internal));
    let area = mass::area(&result.sheet);
    assert!(
        (area - before).abs() <= before * 1e-9,
        "the pieces weigh {area} against {before}"
    );
}

#[test]
fn a_cut_ending_inside_a_cell_is_not_an_out_and_back_boundary() {
    let (body, face, surface) = plate();
    let segment = |x0, y0, x1, y1| {
        cut(
            &surface,
            CurveDef::line(Point3::new(x0, y0, 0.), Point3::new(x1, y1, 0.)),
            false,
        )
    };
    let split = split_face(
        &body,
        face,
        &[
            segment(10., 0., 10., 20.),
            segment(10., 10., 12., 10.),
            segment(12., 10., 13., 12.),
        ],
        Tolerance::default(),
    )
    .expect("a through cut with an open branch");
    assert_eq!(split.face_ids.len(), 2);
    assert!((mass::area(&body) - mass::area(&split.sheet)).abs() < 1e-8);
    for face in split.sheet.shells.iter().flat_map(|s| &s.faces) {
        for rim in &face.loops {
            let mut seen = std::collections::BTreeSet::new();
            assert!(rim.coedges.iter().all(|c| seen.insert(c.edge)));
        }
    }
}
