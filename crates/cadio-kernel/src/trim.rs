//! A sampled closed loop splitting a planar face in two.
//!
//! A boolean that meets a free-form face has a **sampled** curve where the two cross, and the first
//! thing an assembly needs from it is that the face it cuts is in two pieces: the part the curve
//! encloses and the part it does not. Both pieces are the same surface, they share the loop's edges —
//! one walks them forwards and the other backwards, so the solid stays closed — and neither knows
//! yet which one the boolean will keep. Splitting is therefore a step that changes no volume, which
//! is what makes it checkable on its own.

use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Tolerance,
    Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

/// `face` split in two by `cut`, a closed loop of points on the face's own plane.
pub fn split_face_with_loop(
    body: &Body,
    face: EntityId,
    cut: &[Point3],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let refuse = |reason: String| {
        KernelError::unsupported(
            Capability::Boolean(crate::capability::BooleanOperation::Union),
            reason,
        )
    };
    let mut points: Vec<Point3> = Vec::new();
    for point in cut {
        let last = points.last();
        let repeated = last.is_some_and(|last: &Point3| {
            (last.x - point.x).abs() <= 1e-12
                && (last.y - point.y).abs() <= 1e-12
                && (last.z - point.z).abs() <= 1e-12
        });
        if !repeated {
            points.push(*point);
        }
    }
    while points.len() > 1 {
        let first = points[0];
        let last = points[points.len() - 1];
        let same = (last.x - first.x).abs() <= 1e-12
            && (last.y - first.y).abs() <= 1e-12
            && (last.z - first.z).abs() <= 1e-12;
        if same {
            points.pop();
        } else {
            break;
        }
    }
    if points.len() < 3 {
        return Err(refuse(
            "the sampled loop is not a closed boundary: fewer than three distinct points"
                .to_owned(),
        ));
    }
    let Some((shell, index)) = body.shells.iter().enumerate().find_map(|(shell, faces)| {
        faces
            .faces
            .iter()
            .position(|face_| face_.id == face)
            .map(|index| (shell, index))
    }) else {
        return Err(refuse("the body has no such face".to_owned()));
    };
    let trimmed = &body.shells[shell].faces[index];
    let Some(cadio_model::SurfaceDef::Plane { origin, normal }) = body.surface(trimmed.surface)
    else {
        return Err(refuse(
            "the face a sampled loop splits must be a plane: a free-form face is cut by its own \
             parameter domain"
                .to_owned(),
        ));
    };
    let outward = if trimmed.sense == Sense::Forward {
        *normal
    } else {
        *normal * -1.0
    };
    for point in &points {
        let distance = (Vector3::from(*point) - Vector3::from(*origin)).dot(outward);
        if distance.abs() > tolerance.linear() {
            return Err(refuse(
                "the sampled loop is not on the face's plane, so it cannot split that face"
                    .to_owned(),
            ));
        }
    }
    let mut split = body.clone();
    // New edges, curves and vertices for the loop, shared by both pieces.
    let mut next = split
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(split.edges.iter().map(|edge| edge.id.value()))
        .chain(
            split
                .curves
                .iter()
                .enumerate()
                .map(|(index, _)| index as u64),
        )
        .max()
        .unwrap_or(0)
        + 1;
    let mut ids: Vec<EntityId> = Vec::new();
    for point in &points {
        let id = EntityId::new(next);
        next += 1;
        split.vertices.push(Vertex {
            id,
            point: *point,
            tolerance: body.tolerance,
        });
        ids.push(id);
    }
    let mut edges: Vec<EntityId> = Vec::new();
    for step in 0..points.len() {
        let from = points[step];
        let to = points[(step + 1) % points.len()];
        let delta = Vector3::from(to) - Vector3::from(from);
        let length = delta.length();
        if length <= 1e-12 {
            continue;
        }
        split.curves.push(CurveDef::Line {
            origin: from,
            direction: delta * (1.0 / length),
            length,
        });
        let id = EntityId::new(next);
        next += 1;
        split.edges.push(Edge {
            id,
            curve: CurveRef(split.curves.len() - 1),
            vertices: [ids[step], ids[(step + 1) % points.len()]],
            tolerance: body.tolerance,
        });
        edges.push(id);
    }
    if edges.len() < 3 {
        return Err(refuse(
            "the sampled loop collapses to fewer than three edges".to_owned(),
        ));
    }
    // Reversing a loop is reversing the **order** of its coedges as well as each coedge's own direction:
    // flipping the senses alone walks every edge backwards while still walking the chain forwards, which
    // leaves a loop whose first coedge ends at the second coedge's predecessor. That is a hole no validation
    // could ever call closed, and the volume it produced was the volume of a boundary that does not exist.
    let walk = |sense: Sense| {
        let mut ordered = edges.clone();
        if matches!(sense, Sense::Reversed) {
            ordered.reverse();
        }
        Loop {
            internal: false,
            split: None,
            coedges: ordered
                .into_iter()
                .map(|edge| Coedge {
                    pcurve: None,
                    edge,
                    sense,
                })
                .collect(),
        }
    };
    // The original face keeps the loop as a hole, and a new face is the loop's inside.
    let surface = trimmed.surface;
    let sense = trimmed.sense;
    let mut outer = trimmed.clone();
    outer.loops.push(walk(Sense::Reversed));
    split.shells[shell].faces[index] = outer;
    split.shells[shell].faces.push(Face {
        domain: None,
        id: EntityId::new(next),
        surface,
        sense,
        loops: vec![walk(Sense::Forward)],
        tolerance: body.tolerance,
    });
    crate::pcurve::fill_pcurves(&mut split);
    Ok(split)
}

/// Whether the loop `cut` lies in the material of `face`: inside its outer boundary and outside its
/// holes.
///
/// This is the decision a boolean makes per cell before it keeps a side: a sampled curve splits a
/// face in two, and the piece the curve encloses is material exactly when the curve is inside the
/// face. The loop's own centroid is the witness — a closed curve on a plane is inside a boundary
/// when its centroid is, for any loop that does not cross that boundary, which is what a trim is.
pub fn loop_holds_material(
    body: &Body,
    face: EntityId,
    cut: &[Point3],
    tolerance: Tolerance,
) -> Result<bool, KernelError> {
    let refuse = |reason: String| {
        KernelError::unsupported(
            Capability::Boolean(crate::capability::BooleanOperation::Union),
            reason,
        )
    };
    let Some(trimmed) = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face_| face_.id == face)
    else {
        return Err(refuse("the body has no such face".to_owned()));
    };
    let Some(cadio_model::SurfaceDef::Plane { origin, normal }) = body.surface(trimmed.surface)
    else {
        return Err(refuse(
            "the face must be a plane for a sampled loop to be inside or outside it".to_owned(),
        ));
    };
    let outward = if trimmed.sense == Sense::Forward {
        *normal
    } else {
        *normal * -1.0
    };
    let (right, up) = plane_axes(outward);
    let flat = |point: &Point3| {
        let offset = Vector3::from(*point) - Vector3::from(*origin);
        (offset.dot(right), offset.dot(up), offset.dot(outward))
    };
    let mut centre = Vector3::new(0.0, 0.0, 0.0);
    for point in cut {
        centre = centre + Vector3::from(*point);
    }
    let centroid = centre * (1.0 / cut.len().max(1) as f64);
    let witness = flat(&Point3::new(centroid.x, centroid.y, centroid.z));
    if witness.2.abs() > tolerance.linear() {
        return Err(refuse(
            "the sampled loop is not on the face's plane, so it cannot be inside it".to_owned(),
        ));
    }
    // The loop does not cross the boundary, so a winding test at the centroid answers for all of it.
    for (index, loop_) in trimmed.loops.iter().enumerate() {
        let ring = crate::tessellate::ring_of_loop(body, loop_, tolerance);
        let polygon: Vec<(f64, f64)> = ring
            .iter()
            .map(|point| {
                let (x, y, _) = flat(point);
                (x, y)
            })
            .collect();
        if polygon.len() < 3 {
            continue;
        }
        let inside = winding(&polygon, (witness.0, witness.1));
        // The outer boundary is the first loop: inside it is material, inside a hole is not.
        if index == 0 && !inside {
            return Ok(false);
        }
        if index > 0 && inside {
            return Ok(false);
        }
    }
    Ok(true)
}

fn plane_axes(outward: Vector3) -> (Vector3, Vector3) {
    let helper = if outward.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let right = outward.cross(helper).normalized().unwrap_or(helper);
    (right, outward.cross(right))
}

/// The crossing number of a ray from `point`: odd inside, even outside.
fn winding(polygon: &[(f64, f64)], point: (f64, f64)) -> bool {
    let mut inside = false;
    let mut previous = polygon[polygon.len() - 1];
    for current in polygon {
        let crosses = (current.1 > point.1) != (previous.1 > point.1);
        if crosses {
            let where_ = (previous.0 - current.0) * (point.1 - current.1)
                / (previous.1 - current.1)
                + current.0;
            if point.0 < where_ {
                inside = !inside;
            }
        }
        previous = *current;
    }
    inside
}
