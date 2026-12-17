//! Draft (taper) faces: tilt selected faces about their neutral plane.
//!
//! A draft is a *direct* edit: the body keeps its topology and its carrier surfaces are replaced.
//! A planar face tilts about the **hinge line** where it meets the neutral plane, so the
//! cross-section on that plane does not move; a cylindrical face whose axis runs along the pull
//! direction becomes an exact [`SurfaceDef::Cone`], because a taper about a straight axis *is* a
//! cone. Neighbouring vertices, edge curves, pcurves and face domains are re-intersected and the
//! result is validated, or the request is refused by name.
//!
//! The sign is stated once: a positive `angle` tilts a face's outward normal toward
//! `pull_direction`, which tapers its material **in** along that direction; a negative angle tilts
//! the normal away from it and expands the material out.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::FRAC_PI_2;

use cadio_model::{
    Body, BodyKind, EntityId, Face, Plane, Point3, Sense, SurfaceDef, SurfaceRef, Tolerance,
    TopologyJournal, Vector3,
};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;

/// A body with the selected faces drafted, and the journal of what the edit did to its identities.
#[derive(Clone, Debug, PartialEq)]
pub struct DraftResult {
    pub body: Body,
    pub journal: TopologyJournal,
}

/// Tilt the selected faces by `angle` about their intersection with `neutral_plane`, tapering them
/// along `pull_direction`.
///
/// The neutral cross-section of every drafted face stays where it is. A positive angle turns each
/// face's outward normal toward the pull direction (the material narrows along it); a negative angle
/// turns it away (the material widens). Planar faces tilt about their hinge line; cylindrical faces
/// whose axis runs along the pull direction become cones. Anything else is refused by name.
pub fn draft_faces(
    body: &Body,
    faces: &[EntityId],
    neutral_plane: Plane,
    pull_direction: Vector3,
    angle: f64,
    tolerance: Tolerance,
) -> Result<DraftResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(unsupported("drafting requires a solid body"));
    }
    if body.shells.is_empty() || body.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "solid body has no faces",
        });
    }
    if faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "no faces were selected for drafting",
        });
    }
    let pull = pull_direction.normalized().ok_or(KernelError::Degenerate {
        what: "the pull direction must be finite and non-zero",
    })?;
    let neutral_normal = neutral_plane
        .normal
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "the neutral plane's normal must be finite and non-zero",
        })?;
    if !finite_point(neutral_plane.origin) {
        return Err(KernelError::Degenerate {
            what: "the neutral plane's origin must be finite",
        });
    }
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "the drafting tolerance must be positive and finite",
        });
    }
    if !angle.is_finite() {
        return Err(KernelError::Degenerate {
            what: "the draft angle must be finite",
        });
    }
    if angle.abs() <= tolerance.angular() {
        return Err(KernelError::Degenerate {
            what: "the draft angle is inside the angular tolerance",
        });
    }
    if angle.abs() >= FRAC_PI_2 - tolerance.angular() {
        return Err(KernelError::Degenerate {
            what: "the draft angle reaches a right angle, which is no draft at all",
        });
    }

    let (working_body, preserved) =
        crate::direct::prepare_fillet_preserving_edit(body, faces, tolerance)?;

    let mut edits: BTreeMap<EntityId, SurfaceDef> = BTreeMap::new();
    for id in faces {
        if edits.contains_key(id) {
            continue;
        }
        let face = find_face(&working_body, *id)?;
        let surface = working_body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        let drafted = draft_surface(
            &working_body,
            face,
            surface,
            neutral_plane.origin,
            neutral_normal,
            pull,
            angle,
            tolerance,
        )?;
        edits.insert(*id, drafted);
    }

    let out = apply_edits(&working_body, &edits, tolerance)?;
    if preserved.is_empty() {
        Ok(DraftResult {
            body: out,
            journal: TopologyJournal::default(),
        })
    } else {
        let (re_filleted, journal) =
            crate::direct::reapply_preserved_fillets(body, out, &preserved, tolerance)?;
        Ok(DraftResult {
            body: re_filleted,
            journal,
        })
    }
}

// -------------------------------------------------------------------------------------------------
// The drafted carrier surface
// -------------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draft_surface(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    neutral_origin: Point3,
    neutral_normal: Vector3,
    pull: Vector3,
    angle: f64,
    tolerance: Tolerance,
) -> Result<SurfaceDef, KernelError> {
    let sense_sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let angular = tolerance.angular().max(1e-9);
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let unit = normal.normalized().ok_or(KernelError::Degenerate {
                what: "the face's plane normal is zero",
            })?;
            let outward = unit * sense_sign;
            // The neutral cap of a boss, or the top face of a prism, faces the pull direction: its
            // "hinge" would be the whole face, so there is no draft to take.
            if outward.cross(pull).length() <= angular {
                return Err(KernelError::Degenerate {
                    what: "a face whose outward normal is parallel to the pull direction has no draft to take",
                });
            }
            let hinge = outward.cross(neutral_normal);
            if hinge.length() <= angular {
                return Err(KernelError::Degenerate {
                    what: "a face parallel to the neutral plane has no hinge line",
                });
            }
            let Some(hinge_unit) = hinge.normalized() else {
                return Err(KernelError::Degenerate {
                    what: "a face parallel to the neutral plane has no hinge line",
                });
            };
            let hinge_point = two_plane_point(*origin, outward, neutral_origin, neutral_normal)?;
            // The direction in the face that tilts: perpendicular to the hinge, so the hinge line
            // itself is the axis of the turn.
            let mut in_plane =
                hinge_unit
                    .cross(outward)
                    .normalized()
                    .ok_or(KernelError::Degenerate {
                        what: "the hinge direction and the face normal do not define a tilt",
                    })?;
            if in_plane.dot(pull).abs() <= angular {
                return Err(KernelError::Degenerate {
                    what: "the pull direction is perpendicular to the way the face tilts",
                });
            }
            if in_plane.dot(pull) < 0.0 {
                in_plane = in_plane * -1.0;
            }
            let (sin, cos) = angle.sin_cos();
            let tilted =
                (outward * cos + in_plane * sin)
                    .normalized()
                    .ok_or(KernelError::Degenerate {
                        what: "the drafted normal has no direction",
                    })?;
            Ok(SurfaceDef::plane(hinge_point, tilted * sense_sign))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "the face's cylinder axis is zero",
            })?;
            if ax.cross(pull).length() > angular.max(1e-6) {
                return Err(unsupported(
                    "drafting a cylindrical face needs its axis to run along the pull direction",
                ));
            }
            if neutral_normal.cross(pull).length() > angular.max(1e-6) {
                return Err(unsupported(
                    "drafting a cylindrical face needs the neutral plane's normal to run along the \
                     pull direction",
                ));
            }
            if !radius.is_finite() || *radius <= tolerance.linear() {
                return Err(KernelError::Degenerate {
                    what: "the face's cylinder radius is inside the linear tolerance",
                });
            }
            let slope = -sense_sign * angle.tan();
            if !slope.is_finite() || slope.abs() <= 1e-12 {
                return Err(KernelError::Degenerate {
                    what: "the draft leaves the cylindrical face a cylinder",
                });
            }
            let denominator = pull.dot(neutral_normal);
            if denominator.abs() <= angular {
                return Err(KernelError::Degenerate {
                    what: "the pull direction lies in the neutral plane",
                });
            }
            // The wall keeps its neutral circle: the cone is placed so the taper crosses the
            // cylinder's own radius on the neutral plane.
            let neutral_centre =
                *origin + pull * ((neutral_origin - *origin).dot(neutral_normal) / denominator);
            let reach = pull * (*radius / slope);
            let apex = Point3::new(
                neutral_centre.x - reach.x,
                neutral_centre.y - reach.y,
                neutral_centre.z - reach.z,
            );
            let cone = SurfaceDef::cone(apex, pull, slope);
            let points = face_vertex_points(body, face);
            check_cone_side(&points, slope, apex, pull, tolerance.linear().max(1e-9))?;
            Ok(cone)
        }
        _ => Err(unsupported(
            "drafting supports planar and cylindrical faces",
        )),
    }
}

/// The point of two planes' intersection line that is nearest the world origin, which lies on both.
fn two_plane_point(
    first_origin: Point3,
    first_normal: Vector3,
    second_origin: Point3,
    second_normal: Vector3,
) -> Result<Point3, KernelError> {
    let both = first_normal.dot(second_normal);
    let denominator = 1.0 - both * both;
    if !denominator.is_finite() || denominator <= 1e-12 {
        return Err(KernelError::Degenerate {
            what: "the face plane and the neutral plane do not meet in a line",
        });
    }
    let first = first_normal.dot(Vector3::from(first_origin));
    let second = second_normal.dot(Vector3::from(second_origin));
    let alpha = (first - both * second) / denominator;
    let beta = (second - both * first) / denominator;
    let point = first_normal * alpha + second_normal * beta;
    Ok(Point3::new(point.x, point.y, point.z))
}

/// A cone states one nappe per side of its apex; a face that has crossed it collapses to nothing.
fn check_cone_side(
    points: &[Point3],
    slope: f64,
    apex: Point3,
    axis: Vector3,
    slack: f64,
) -> Result<(), KernelError> {
    for point in points {
        if slope * (*point - apex).dot(axis) <= slack {
            return Err(KernelError::Degenerate {
                what: "the draft collapses the face past the cone's apex",
            });
        }
    }
    Ok(())
}

/// The points of the face's own corners, once each, in the face's loop order.
fn face_vertex_points(body: &Body, face: &Face) -> Vec<Point3> {
    let mut points: Vec<Point3> = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            for id in edge.vertices {
                if let Some(vertex) = body.vertex(id)
                    && !points.contains(&vertex.point)
                {
                    points.push(vertex.point);
                }
            }
        }
    }
    points
}

// -------------------------------------------------------------------------------------------------
// Applying the new surfaces to the body
// -------------------------------------------------------------------------------------------------

fn apply_edits(
    body: &Body,
    edits: &BTreeMap<EntityId, SurfaceDef>,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut out = body.clone();
    out.sweep = None;

    // 1. A drafted face gets its own surface entry: a shared reference would change its neighbour too.
    for (face_id, surface) in edits {
        let reference = SurfaceRef(out.surfaces.len());
        out.surfaces.push(surface.clone());
        let mut found = false;
        for shell in &mut out.shells {
            for face in &mut shell.faces {
                if face.id == *face_id {
                    face.surface = reference;
                    found = true;
                }
            }
        }
        if !found {
            return Err(KernelError::InvalidTopology {
                check: "selected face not found",
            });
        }
    }

    let edited_ids: BTreeSet<EntityId> = edits.keys().copied().collect();
    let evolved = crate::direct::evolve_topology_after_surface_edits(
        body,
        out,
        &edited_ids,
        None,
        None,
        tolerance,
    )?;

    // A cone has two sides of its apex; a solved corner on the other one is a collapse, not an edit.
    for (face_id, surface) in edits {
        let SurfaceDef::Cone { apex, axis, slope } = surface else {
            continue;
        };
        if let Ok(face) = find_face(&evolved, *face_id) {
            let points = face_vertex_points(&evolved, face);
            check_cone_side(&points, *slope, *apex, *axis, tolerance.linear().max(1e-9))?;
        }
    }

    Ok(evolved)
}

fn find_face(body: &Body, id: EntityId) -> Result<&Face, KernelError> {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| face.id == id)
        .ok_or(KernelError::Degenerate {
            what: "selected face not found in body",
        })
}

fn unsupported(reason: &'static str) -> KernelError {
    KernelError::unsupported(Capability::Boolean(BooleanOperation::Removal), reason)
}

fn finite_point(point: Point3) -> bool {
    point.x.is_finite() && point.y.is_finite() && point.z.is_finite()
}
