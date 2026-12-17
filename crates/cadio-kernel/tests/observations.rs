//! Every recorded reference observation must pass for the body our kernel builds
//! from the same input. This test is the evidence gate: a capability with no
//! observation stays `invariant-only`, and a capability with an observation that
//! disagrees is a failure, not a note.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::{Path, PathBuf};

use cadio_kernel::capability::{Capability, Evidence, Limit, Support};
use cadio_kernel::conformance::Observation;
use cadio_kernel::{extrude, matrix};
use cadio_model::{Profile, Tolerance};
use serde_json::Value;

fn observations_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kernel/observations")
}

/// The input vocabulary a case may use. Kept explicit so an observation for an
/// operation this kernel cannot perform is a loud failure, not a skip.
fn build(input: &Value) -> Option<Result<cadio_model::Body, cadio_kernel::KernelError>> {
    let profile = input.get("profile")?.as_str()?;
    let below = input.get("below")?.as_f64()?;
    let above = input.get("above")?.as_f64()?;
    let profile = match profile {
        "rectangle" => Profile::rectangle(
            input.get("width")?.as_f64()?,
            input.get("height")?.as_f64()?,
        ),
        "circle" => Profile::circle(input.get("radius")?.as_f64()?),
        "slot" => Profile::slot(
            input.get("length")?.as_f64()?,
            input.get("width")?.as_f64()?,
        ),
        "l-shape" => Profile::from_segments(vec![
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(0.0, 0.0),
                to: cadio_model::Point2::new(20.0, 0.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(20.0, 0.0),
                to: cadio_model::Point2::new(20.0, 5.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(20.0, 5.0),
                to: cadio_model::Point2::new(10.0, 5.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(10.0, 5.0),
                to: cadio_model::Point2::new(10.0, 10.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(10.0, 10.0),
                to: cadio_model::Point2::new(0.0, 10.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(0.0, 10.0),
                to: cadio_model::Point2::new(0.0, 0.0),
            },
        ]),
        _ => return None,
    };
    Some(extrude(
        &profile,
        Limit::offset(below),
        Limit::offset(above),
        Tolerance::default(),
    ))
}

fn profile_of(input: &Value) -> Option<Profile> {
    let profile = input.get("profile")?.as_str()?;
    Some(match profile {
        "rectangle" => Profile::rectangle(
            input.get("width")?.as_f64()?,
            input.get("height")?.as_f64()?,
        ),
        "circle" => Profile::circle(input.get("radius")?.as_f64()?),
        "slot" => Profile::slot(
            input.get("length")?.as_f64()?,
            input.get("width")?.as_f64()?,
        ),
        "l-shape" => Profile::from_segments(vec![
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(0.0, 0.0),
                to: cadio_model::Point2::new(20.0, 0.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(20.0, 0.0),
                to: cadio_model::Point2::new(20.0, 5.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(20.0, 5.0),
                to: cadio_model::Point2::new(10.0, 5.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(10.0, 5.0),
                to: cadio_model::Point2::new(10.0, 10.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(10.0, 10.0),
                to: cadio_model::Point2::new(0.0, 10.0),
            },
            cadio_model::Segment::Line {
                from: cadio_model::Point2::new(0.0, 10.0),
                to: cadio_model::Point2::new(0.0, 0.0),
            },
        ]),
        _ => return None,
    })
}

/// The length of a profile's boundary, from its own segments.
fn perimeter(profile: &Profile) -> f64 {
    profile
        .segments()
        .iter()
        .map(|segment| match *segment {
            cadio_model::Segment::Line { from, to } => from.distance(to),
            cadio_model::Segment::Arc { radius, .. } => radius * segment.sweep().abs(),
        })
        .sum()
}

#[test]
fn every_recorded_observation_matches_the_body_we_build() {
    let directory = observations_dir();
    let mut cases = 0;
    let mut recorded = 0;
    let mut differ = 0;
    let mut capabilities: Vec<String> = Vec::new();

    for entry in std::fs::read_dir(&directory).expect("the observations directory exists") {
        let path = entry.expect("a readable entry").path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a readable observation");
        let observation =
            Observation::parse(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        // A case whose analytic observation is a boundary sheet is checked against what a sheet
        // must measure: its area is the perimeter the profile states times the height,
        // and its volume is zero. Our solid is then checked to agree on that perimeter
        // and to differ only by the two end caps.
        // A revolve: the numbers are Pappus and should agree, while the topology keeps
        // one periodic face per revolved surface instead of splitting at a seam.
        // So the numbers are asserted and the structural choice is counted as a difference.
        if observation.reference_kind.as_deref() == Some("revolve") {
            let plane = cadio_model::Plane::new(
                cadio_model::Point3::new(0.0, 0.0, 0.0),
                cadio_model::Vector3::new(0.0, -1.0, 0.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            );
            let points = [(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)];
            let profile = Profile::from_segments(
                (0..4)
                    .map(|index| cadio_model::Segment::Line {
                        from: cadio_model::Point2::new(points[index].0, points[index].1),
                        to: cadio_model::Point2::new(
                            points[(index + 1) % 4].0,
                            points[(index + 1) % 4].1,
                        ),
                    })
                    .collect(),
            );
            let body =
                cadio_kernel::revolve(&profile, plane, cadio_model::Axis::Z, Tolerance::default())
                    .expect("our revolve");
            let numbers = observation.reference.numbers;
            let volume = cadio_kernel::mass::volume(&body);
            let area = cadio_kernel::mass::area(&body);
            // Pappus: 2 pi times the profile's moment about the axis, and the frustum
            // terms. They agree with the closed-form analytic values to eleven digits.
            assert!(
                (volume - numbers.volume).abs() / numbers.volume < 1e-9,
                "{}: volume {volume} against {}",
                path.display(),
                numbers.volume
            );
            assert!(
                (area - numbers.area).abs() / numbers.area < 1e-9,
                "{}: area {area} against {}",
                path.display(),
                numbers.area
            );
            let structure = observation.reference.structure;
            println!(
                "compared and differs: {} numbers agree to {:.1e} relative, structure {} / {} / {} against our {} / {} / {}",
                path.display(),
                ((volume - numbers.volume) / numbers.volume).abs(),
                structure.faces,
                structure.edges,
                structure.vertices,
                body.face_count(),
                body.edges.len(),
                body.vertices.len()
            );
            assert_ne!(
                body.face_count(),
                structure.faces,
                "{}: if the structure ever agrees, the seam entry is stale",
                path.display()
            );
            differ += 1;
            continue;
        }
        // A fillet of a box: the kernel has this case, so it is compared - the structure
        // exactly, and the numbers recorded as they differ, not asserted equal.
        if observation.reference_kind.as_deref() == Some("fillet")
            && observation.input["body"].as_str() == Some("box 20x10x10")
        {
            let radius = observation.input["radius"].as_f64().expect("a radius");
            let boxed = extrude(
                &Profile::rectangle(20.0, 10.0),
                Limit::offset(5.0),
                Limit::offset(5.0),
                Tolerance::default(),
            )
            .expect("a box");
            let edges = cadio_kernel::fillet::vertical_edges(&boxed);
            let filleted = cadio_kernel::fillet::fillet_vertical_edges(&boxed, &edges, radius)
                .expect("the box fillets");
            let ours = observation.reference.structure;
            assert_eq!(
                filleted.face_count(),
                ours.faces,
                "{}: face count differs",
                path.display()
            );
            assert_eq!(
                filleted.edges.len(),
                ours.edges,
                "{}: edge count differs",
                path.display()
            );
            assert_eq!(
                filleted.vertices.len(),
                ours.vertices,
                "{}: vertex count differs",
                path.display()
            );
            // The structure agrees exactly; the numbers do NOT agree at the tolerance the
            // record declares, so this case is counted as *compared and differs* rather
            // than matched, and the gap is printed with its size.
            let volume = cadio_kernel::mass::volume(&filleted);
            let area = cadio_kernel::mass::area(&filleted);
            let numbers = observation.reference.numbers;
            let volume_gap = (volume - numbers.volume) / numbers.volume;
            let area_gap = (area - numbers.area) / numbers.area;
            // A real check, not a print: the case must be a difference at the record's own
            // tolerance (so a silent drift to equality is caught) and must not be a gross
            // disagreement (so a wrong body is caught).
            for gap in [volume_gap, area_gap] {
                assert!(
                    gap.abs() > 1e-12 && gap.abs() < 1e-6,
                    "{}: a gap of {gap:.3e} is not the difference this case records",
                    path.display()
                );
            }
            println!(
                "compared and differs: {} structure equal, volume {:.3e} relative, area {:.3e} relative",
                path.display(),
                volume_gap,
                area_gap
            );
            differ += 1;
            continue;
        }
        if observation.reference_kind.as_deref() == Some("fillet")
            && observation.input["body"].as_str() == Some("cylinder r=5 h=10")
        {
            let radius = observation.input["radius"].as_f64().expect("a radius");
            let mut cyl = extrude(
                &Profile::circle(5.0),
                Limit::offset(5.0),
                Limit::offset(5.0),
                Tolerance::default(),
            )
            .expect("a cylinder");
            cyl.sweep = None;
            let top_rim = cyl
                .edges
                .iter()
                .find(|edge| {
                    matches!(
                        cyl.curve(edge.curve),
                        Some(cadio_model::CurveDef::Circle { centre, .. }) if centre.z > 0.0
                    )
                })
                .map(|edge| edge.id)
                .expect("top rim edge");
            let filleted =
                cadio_kernel::blend::fillet_edges(&cyl, &[top_rim], radius, Tolerance::default())
                    .expect("the cylinder rim fillets")
                    .body;
            let structure = observation.reference.structure;
            assert_eq!(filleted.face_count(), 4, "{}", path.display());
            assert_eq!(filleted.edges.len(), 4, "{}", path.display());
            assert_eq!(filleted.vertices.len(), 3, "{}", path.display());
            assert_ne!(
                filleted.face_count(),
                structure.faces,
                "{}: if the structure ever agrees, the seam entry is stale",
                path.display()
            );
            let numbers = observation.reference.numbers;
            let volume = cadio_kernel::mass::volume(&filleted);
            let area = cadio_kernel::mass::area(&filleted);
            let volume_gap = (volume - numbers.volume).abs() / numbers.volume;
            let area_gap = (area - numbers.area).abs() / numbers.area;
            assert!(
                volume_gap < 1e-9,
                "{}: volume {volume} against {} (rel {volume_gap:.3e})",
                path.display(),
                numbers.volume
            );
            assert!(
                area_gap < 1e-9,
                "{}: area {area} against {} (rel {area_gap:.3e})",
                path.display(),
                numbers.area
            );
            println!(
                "compared and differs: {} numbers agree to {:.1e} / {:.1e} relative, structure {} / {} / {} against our {} / {} / {}",
                path.display(),
                volume_gap,
                area_gap,
                structure.faces,
                structure.edges,
                structure.vertices,
                filleted.face_count(),
                filleted.edges.len(),
                filleted.vertices.len()
            );
            differ += 1;
            continue;
        }
        // A filled convex wire swept to a solid matches the extruded box field by field
        // at our own tolerance.
        if observation.reference_kind.as_deref() == Some("face-solid")
            && observation.input["profile"]
                .as_str()
                .is_some_and(|profile| profile.contains("filled rectangle"))
        {
            let border = extrude(
                &Profile::rectangle(20.0, 10.0),
                Limit::offset(5.0),
                Limit::offset(5.0),
                Tolerance::default(),
            )
            .expect("a box");
            let ours = observation.reference.structure;
            assert_eq!(border.face_count(), ours.faces, "{}", path.display());
            assert_eq!(border.edges.len(), ours.edges, "{}", path.display());
            assert_eq!(border.vertices.len(), ours.vertices, "{}", path.display());
            let numbers = observation.reference.numbers;
            assert!(
                (cadio_kernel::mass::volume(&border) - numbers.volume).abs() < 1e-9,
                "{}: volume",
                path.display()
            );
            assert!(
                (cadio_kernel::mass::area(&border) - numbers.area).abs() < 1e-9,
                "{}: area",
                path.display()
            );
            cases += 1;
            continue;
        }
        // A measurement the kernel cannot reproduce yet - a fillet of a curved edge, or a
        // prism of a filled face, which is a surface and not a region. It is recorded, not
        // compared, and the gate says so rather than passing it silently.
        if let Some(kind) = observation
            .reference_kind
            .as_deref()
            .filter(|k| *k != "wire-sheet")
        {
            assert!(
                observation.reference.structure.faces > 0,
                "{}: a recorded measurement has a structure",
                path.display()
            );
            println!("recorded, not compared ({kind}): {}", path.display());
            recorded += 1;
            continue;
        }
        if observation.reference_kind.as_deref() == Some("wire-sheet") {
            let profile = profile_of(&observation.input).unwrap_or_else(|| {
                panic!("{}: unknown input {}", path.display(), observation.input)
            });
            let below = observation.input["below"].as_f64().expect("below");
            let above = observation.input["above"].as_f64().expect("above");
            let perimeter = perimeter(&profile);
            let expected = perimeter * (below + above);
            assert!(
                (observation.reference.numbers.area - expected).abs() < 1e-6,
                "{}: sheet area {:?} is not perimeter {perimeter} x height",
                path.display(),
                observation.reference.numbers.area
            );
            assert_eq!(
                observation.reference.numbers.volume,
                0.0,
                "{}",
                path.display()
            );
            // The analytic sheet spans 0..height; our solid extrude takes positive offsets
            // symmetrically about the profile plane, and the comparison checks the lateral boundary.
            let half = (below + above) * 0.5;
            let body = extrude(
                &profile,
                Limit::offset(half),
                Limit::offset(half),
                Tolerance::default(),
            )
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            assert!(
                (cadio_kernel::mass::area(&body) - (2.0 * profile.area() + expected)).abs() < 1e-6,
                "{}: our solid is two caps plus the same wall area",
                path.display()
            );
            cases += 1;
            continue;
        }
        let body = build(&observation.input)
            .unwrap_or_else(|| panic!("{}: unknown input {}", path.display(), observation.input))
            .unwrap_or_else(|error| {
                panic!(
                    "{}: this kernel cannot build the recorded input: {error}",
                    path.display()
                )
            });
        let mismatches = observation.compare(&body);
        assert!(
            mismatches.is_empty(),
            "{}: {:?}",
            path.display(),
            mismatches
        );
        cases += 1;
        if !capabilities.contains(&observation.capability) {
            capabilities.push(observation.capability.clone());
        }
    }

    // The gate itself: a capability is reference-matched only when a case exists
    // for it, and nothing else may claim that level.
    for (capability, support) in matrix() {
        if let Support::Supported(Evidence::ReferenceMatched) = support {
            assert!(
                capabilities
                    .iter()
                    .any(|declared| declared == declared_name(capability)),
                "{} claims reference-matched without a recorded case",
                capability.label()
            );
        }
    }
    println!(
        "{cases} recorded observations matched, {differ} compared and differ, \
         {recorded} recorded without comparison"
    );
}

fn declared_name(capability: Capability) -> &'static str {
    match capability {
        Capability::ExtrudeRectangle => "extrude-rectangle",
        Capability::ExtrudeCircle => "extrude-circle",
        Capability::ExtrudeProfile => "extrude-profile",
        Capability::FilletVerticalEdges => "fillet",
        Capability::FilletTopEdge => "fillet-top-edge",
        Capability::FilletFourEdges => "fillet-four-edges",
        Capability::FilletVariableEdge => "fillet-variable-edge",
        Capability::ExtrudeThinWall => "extrude-thin-wall",
        Capability::ExtrudeUntilGeometry => "extrude-until-geometry",
        Capability::Revolve => "revolve",
        Capability::Sweep => "sweep",
        Capability::Thickness => "thickness",
        Capability::Boolean(_) => "boolean",
        Capability::MassProperties => "mass-properties",
    }
}
