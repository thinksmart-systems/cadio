//! Fillets: rounding the vertical edges of a prism.
//!
//! The reference measured this case first (a 20 × 10 × 10 box with its four vertical
//! edges filleted at 2 mm gives 10 faces, 24 edges, 16 vertices, volume 1965.6637 and
//! area 958.7963), and the closed form agrees with it, so the closure is stated exactly
//! as wide as the arithmetic reaches: an equal-radius fillet on a **convex straight edge
//! between two planar faces**, which for a prism is a corner of its profile.
//!
//! A fillet of such an edge *is* a rounded corner of the profile: the fillet face is the
//! arc swept, the two neighbouring planes are the trimmed flats, and the tangent edges
//! are where they meet. So the operation rounds the profile and rebuilds — exact mass
//! properties come for free, and nothing is tessellated.

use cadio_model::{
    Body, CurveDef, EntityId, Point2, Profile, Segment, Sense, Sweep, Turn, Vector3,
};

use crate::capability::{Capability, Limit};
use crate::error::KernelError;
use crate::extrude::extrude_on;

/// Where a corner is: the point the two segments meet at, and the turn through it.
struct Corner {
    point: Point2,
    /// Signed turn from the incoming direction to the outgoing one: positive is convex
    /// for a counter-clockwise loop.
    turn: f64,
}

/// Round the given edges of a prism, all at one radius.
///
/// The edges must be the vertical edges of a prism whose lateral faces are planes: the
/// fillet is a corner of the profile, so an edge next to a curved face is outside this
/// closure and is refused by name rather than approximated.
pub fn fillet_vertical_edges(
    body: &Body,
    edges: &[EntityId],
    radius: f64,
) -> Result<Body, KernelError> {
    if !(radius.is_finite() && radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a fillet needs a positive radius",
        });
    }
    let (profile, sweep) = verified_sweep_profile(body, body.sweep)?;
    let corners = corners_of(&profile)?;

    // Which corner each selected edge names: the seam at corner i stands at the point
    // where segment i begins.
    let mut picked: Vec<usize> = Vec::with_capacity(edges.len());
    for &id in edges {
        let Some(edge) = body.edge(id) else {
            return Err(KernelError::Degenerate {
                what: "the fillet names an edge this body does not have",
            });
        };
        let (Some(a), Some(b)) = (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
        else {
            return Err(KernelError::Degenerate {
                what: "the fillet names an edge without both ends",
            });
        };
        // Along the sweep means *parallel* to the sweep axis, not merely having a
        // difference along it: a diagonal edge differs too, and rounding its corner would
        // rebuild a different solid.
        let d = Vector3::new(
            b.point.x - a.point.x,
            b.point.y - a.point.y,
            b.point.z - a.point.z,
        );
        let length = d.length();
        let cos = if length > 0.0 {
            d.dot(sweep.plane.normal) / length
        } else {
            0.0
        };
        if (cos.abs() - 1.0).abs() > 1e-9 {
            return Err(KernelError::unsupported(
                Capability::FilletVerticalEdges,
                "only an edge running along the sweep is filleted",
            ));
        }
        let at = sweep.plane.to_2d(a.point);
        let index = corners
            .iter()
            .position(|corner| {
                (corner.point.x - at.x).abs() <= 1e-9 && (corner.point.y - at.y).abs() <= 1e-9
            })
            .ok_or(KernelError::Degenerate {
                what: "the fillet names an edge that is not a corner of the profile",
            })?;
        if !picked.contains(&index) {
            picked.push(index);
        }
    }

    if picked.is_empty() {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            "this body has no vertical edge to fillet",
        ));
    }

    let rounded = round(&profile, &corners, &picked, radius)?;
    // The body it came from says how deep it is and which way it was swept; the rounded
    // profile is swept the same way.
    extrude_on(
        &rounded,
        sweep.plane,
        Limit::offset(sweep.below),
        Limit::offset(sweep.above),
        body.tolerance,
    )
}

/// Recover a straight-edged profile only when its sweep reproduces the evaluated body.
pub(crate) fn verified_sweep_profile(
    body: &Body,
    candidate: Option<Sweep>,
) -> Result<(Profile, Sweep), KernelError> {
    let (profile, sweep) = profile_of(body, candidate)?;
    // The reconstruction must be the *same* body, or the profile was read from the wrong
    // faces. Counts alone are not enough — a four-sided prism has a box's 6 / 12 / 8 — so
    // the vertices are compared too.
    let rebuilt = extrude_on(
        &profile,
        sweep.plane,
        Limit::offset(sweep.below),
        Limit::offset(sweep.above),
        body.tolerance,
    )?;
    if rebuilt.face_count() != body.face_count()
        || rebuilt.edges.len() != body.edges.len()
        || rebuilt.vertices.len() != body.vertices.len()
        || !same_vertices(&rebuilt, body)
    {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            "this body's profile cannot be read back from its own sweep",
        ));
    }

    Ok((profile, sweep))
}

/// The profile a prism was swept from, and how far it runs below and above the plane.
fn profile_of(body: &Body, candidate: Option<Sweep>) -> Result<(Profile, Sweep), KernelError> {
    // Use the recorded plane. Guessing from face normals can turn a slot into a box.
    let Some(sweep) = candidate else {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            "this body was not swept from a profile — a boolean rebuilt it — so it has no \
             profile to round",
        ));
    };
    let axis = sweep.plane.normal;

    // Caps are the two faces whose normal is the sweep axis, one on each side; everything
    // else must be a plane. Two passes, so the message a person reads names the real reason.
    let mut caps = 0usize;
    let mut bottom: Option<(f64, Vec<Segment>)> = None;
    let mut top: Option<f64> = None;
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(cadio_model::SurfaceDef::Plane { origin, normal }) =
                body.surface(face.surface)
            else {
                continue;
            };
            let along = normal.dot(axis).abs();
            if (along - 1.0).abs() > 1e-9 {
                continue;
            }
            caps += 1;
            let offset = sweep.plane.offset_of(*origin);
            if normal.dot(axis) < 0.0 {
                bottom = Some((offset, cap_segments(body, &sweep.plane, face)?));
            } else {
                top = Some(offset);
            }
        }
    }
    for shell in &body.shells {
        for face in &shell.faces {
            match body.surface(face.surface) {
                Some(cadio_model::SurfaceDef::Plane { .. }) => {}
                Some(_) => {
                    return Err(KernelError::unsupported(
                        Capability::FilletVerticalEdges,
                        "a lateral face is curved; the fillet's closure is a prism whose \
                         lateral faces are planes",
                    ));
                }
                None => {}
            }
        }
    }
    if caps != 2 {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            "the fillet needs a prism: exactly two faces may face along its sweep",
        ));
    }
    let (bottom_offset, segments) = bottom.ok_or(KernelError::unsupported(
        Capability::FilletVerticalEdges,
        "the fillet needs a prism, with a cap at the far end of the sweep",
    ))?;
    let top_offset = top.ok_or(KernelError::unsupported(
        Capability::FilletVerticalEdges,
        "the fillet needs a prism, with a cap at the near end of the sweep",
    ))?;
    // The sweep takes a positive distance each way from the profile's plane.
    let below = -bottom_offset;
    let above = top_offset;
    // The lower cap of a cellular solid is oriented outwards. A profile
    // winds counter-clockwise when viewed along the positive sweep axis.
    let mut profile = Profile::from_segments(segments);
    if profile.signed_area() < 0.0 {
        profile = Profile::from_segments(
            profile
                .segments()
                .iter()
                .rev()
                .map(|s| Segment::Line {
                    from: s.end(),
                    to: s.start(),
                })
                .collect(),
        );
    }
    Ok((
        profile,
        Sweep {
            plane: sweep.plane,
            below,
            above,
        },
    ))
}

/// Match vertices one-to-one within the model tolerance. Sorting by x, y,
/// z pairs unrelated corners as soon as a trimmed edge shifts by an ulp.
fn same_vertices(a: &Body, b: &Body) -> bool {
    use crate::spatial::{Aabb3, Bvh};

    let tolerance = a.tolerance.linear().max(b.tolerance.linear());
    let vertices: Vec<_> = a
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| (i, Aabb3::new(v.point, v.point)))
        .collect();
    let index = Bvh::build(&vertices);
    let mut used = vec![false; vertices.len()];
    b.vertices.iter().all(|v| {
        let bounds = Aabb3::new(v.point, v.point).expanded(tolerance);
        // The box is a broad phase. A short diagonal can put both
        // endpoints in the box while only one is within linear tolerance.
        let closest = index
            .query_aabb(bounds)
            .into_iter()
            .filter(|&i| !used[i])
            .map(|i| (i, a.vertices[i].point.distance(v.point)))
            .filter(|&(_, distance)| distance <= tolerance)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let Some((i, _)) = closest else {
            return false;
        };
        used[i] = true;
        true
    })
}

/// One cap's boundary as profile segments, in loop order.
fn cap_segments(
    body: &Body,
    plane: &cadio_model::Plane,
    face: &cadio_model::Face,
) -> Result<Vec<Segment>, KernelError> {
    if face.loops.len() > 1 {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            "a cap with an inner loop is outside this closure: a hole, whether a boolean \
             cut it or the profile swept it",
        ));
    }
    let mut segments = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            if !matches!(body.curve(edge.curve), Some(CurveDef::Line { .. })) {
                return Err(KernelError::unsupported(
                    Capability::FilletVerticalEdges,
                    "a cap with a curved boundary is outside this closure",
                ));
            }
            // The edge is trimmed. Its carrier can run past either vertex.
            let [Some(a), Some(b)] = edge.vertices.map(|id| body.vertex(id)) else {
                return Err(KernelError::Degenerate {
                    what: "a cap edge has no endpoints",
                });
            };
            let (from, to) = match coedge.sense {
                Sense::Forward => (a.point, b.point),
                Sense::Reversed => (b.point, a.point),
            };
            segments.push(Segment::Line {
                from: plane.to_2d(from),
                to: plane.to_2d(to),
            });
        }
    }
    if segments.is_empty() {
        return Err(KernelError::Degenerate {
            what: "the cap has no boundary",
        });
    }
    Ok(segments)
}

/// Every corner of a profile, with the turn through it.
fn corners_of(profile: &Profile) -> Result<Vec<Corner>, KernelError> {
    let segments = profile.segments();
    let mut corners = Vec::with_capacity(segments.len());
    for (i, segment) in segments.iter().enumerate() {
        let previous = &segments[(i + segments.len() - 1) % segments.len()];
        let (Some(incoming), Some(outgoing)) = (direction(previous), direction(segment)) else {
            return Err(KernelError::unsupported(
                Capability::FilletVerticalEdges,
                "a profile with an arc is outside this closure",
            ));
        };
        // Signed turn from the incoming direction to the outgoing one: positive is a
        // convex corner of a counter-clockwise loop.
        let cross = incoming.x * outgoing.y - incoming.y * outgoing.x;
        let dot = incoming.x * outgoing.x + incoming.y * outgoing.y;
        corners.push(Corner {
            point: segment.start(),
            turn: cross.atan2(dot),
        });
    }
    Ok(corners)
}

fn direction(segment: &Segment) -> Option<Vector3> {
    match *segment {
        Segment::Line { from, to } => Some(Vector3::new(to.x - from.x, to.y - from.y, 0.0)),
        Segment::Arc { .. } => None,
    }
}

/// The profile with the chosen corners rounded.
fn round(
    profile: &Profile,
    corners: &[Corner],
    picked: &[usize],
    radius: f64,
) -> Result<Profile, KernelError> {
    let segments = profile.segments().to_vec();
    let count = segments.len();
    let mut out: Vec<Segment> = Vec::with_capacity(count + picked.len());

    for (i, segment) in segments.iter().enumerate() {
        let (Segment::Line { from, to }, Some(outgoing)) = (*segment, direction(segment)) else {
            return Err(KernelError::unsupported(
                Capability::FilletVerticalEdges,
                "a profile with an arc is outside this closure",
            ));
        };
        let at_end = picked.contains(&((i + 1) % count));
        let at_start = picked.contains(&i);

        // How far back each end moves: the tangent point of the fillet at that corner.
        let inset_at = |corner: &Corner| -> Result<f64, KernelError> {
            if corner.turn <= 0.0 {
                return Err(KernelError::unsupported(
                    Capability::FilletVerticalEdges,
                    "a concave edge is not filleted by this closure",
                ));
            }
            if corner.turn >= std::f64::consts::PI - 1e-9 {
                return Err(KernelError::unsupported(
                    Capability::FilletVerticalEdges,
                    "a zero-width corner cannot carry a fillet",
                ));
            }
            Ok(radius * (corner.turn * 0.5).tan())
        };

        let length = (to.x - from.x).hypot(to.y - from.y);
        let start_inset = if at_start {
            inset_at(&corners[i])?
        } else {
            0.0
        };
        let end_inset = if at_end {
            inset_at(&corners[(i + 1) % count])?
        } else {
            0.0
        };
        // The tangent insets are `r·tan(θ/2)`, so an exact fit lands a hair off the length
        // (2·tan(π/4) is 1.9999999999999998, not 2). Comparing with a tolerance is what
        // makes the *touching* case - a fully rounded end - the named refusal, instead of
        // leaving a segment a few ulps long to fail later as "zero length".
        let fit = 1e-9 * length.max(1.0);
        if start_inset + end_inset >= length - fit {
            return Err(KernelError::unsupported(
                Capability::FilletVerticalEdges,
                "the radius is too large for the faces it would trim, or two fillets would meet",
            ));
        }

        let start_point = if at_start {
            let t = start_inset;
            let d = Vector3::new(to.x - from.x, to.y - from.y, 0.0);
            let unit = d.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            Point2::new(from.x + unit.x * t, from.y + unit.y * t)
        } else {
            from
        };

        let end_point = if at_end {
            let t = end_inset;
            let d = Vector3::new(to.x - from.x, to.y - from.y, 0.0);
            let unit = d.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            Point2::new(to.x - unit.x * t, to.y - unit.y * t)
        } else {
            to
        };
        let _ = outgoing;

        out.push(Segment::Line {
            from: start_point,
            to: end_point,
        });

        if at_end {
            // The arc that rounds this corner, from this segment's tangent point to the
            // next segment's.
            let corner_index = (i + 1) % count;
            let corner = &corners[corner_index];
            let t = radius * (corner.turn * 0.5).tan();
            let next = &segments[corner_index];
            let next_direction = direction(next).unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            let next_unit = next_direction
                .normalized()
                .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            let tangent_in = end_point;
            let tangent_out = Point2::new(
                corner.point.x + next_unit.x * t,
                corner.point.y + next_unit.y * t,
            );
            // The centre lies one radius to the left of the *incoming* direction, which
            // for a counter-clockwise loop is inside the material.
            let incoming_unit = direction(segment)
                .and_then(|d| d.normalized())
                .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            let left = Vector3::new(-incoming_unit.y, incoming_unit.x, 0.0);
            let centre = Point2::new(
                tangent_in.x + left.x * radius,
                tangent_in.y + left.y * radius,
            );
            out.push(Segment::Arc {
                centre,
                radius,
                from: tangent_in,
                to: tangent_out,
                // The boundary keeps the corner's own handedness: a convex corner of a
                // counter-clockwise loop is traversed counter-clockwise, and the arc that
                // rounds it is the short way round, bulging into the material.
                turn: Turn::Ccw,
            });
        }
    }

    let rounded = Profile::from_segments(out);
    rounded.check().map_err(|problem| KernelError::Degenerate {
        what: problem.words(),
    })?;
    Ok(rounded)
}

/// The vertical edges of a prism whose corner is convex.
///
/// A whole-body fillet rounds these: a concave corner is a notch, and rounding one fills
/// material in rather than taking it away, which is a different operation with its own
/// closed form. Picking a concave edge by hand is still refused by name.
pub fn convex_vertical_edges(body: &Body) -> Vec<EntityId> {
    let Ok((profile, sweep)) = profile_of(body, body.sweep) else {
        return Vec::new();
    };
    let Ok(corners) = corners_of(&profile) else {
        return Vec::new();
    };
    let turns: Vec<f64> = corners.iter().map(|corner| corner.turn).collect();
    vertical_edges(body)
        .into_iter()
        .filter(|id| {
            let Some(edge) = body.edge(*id) else {
                return false;
            };
            let Some(a) = body.vertex(edge.vertices[0]) else {
                return false;
            };
            let at = sweep.plane.to_2d(a.point);
            corners
                .iter()
                .position(|corner| {
                    (corner.point.x - at.x).abs() <= 1e-9 && (corner.point.y - at.y).abs() <= 1e-9
                })
                .map(|index| turns[index] > 0.0)
                .unwrap_or(false)
        })
        .collect()
}

/// The edges of a prism that run along its own sweep, so a caller need not guess.
///
/// A body with no recorded sweep has no such edges: there is nothing to ask.
pub fn vertical_edges(body: &Body) -> Vec<EntityId> {
    let Some(sweep) = body.sweep else {
        return Vec::new();
    };
    parallel_edges(body, sweep.plane.normal)
}

fn parallel_edges(body: &Body, axis: Vector3) -> Vec<EntityId> {
    body.edges
        .iter()
        .filter(|edge| {
            let (Some(a), Some(b)) = (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                return false;
            };
            let d = Vector3::new(
                b.point.x - a.point.x,
                b.point.y - a.point.y,
                b.point.z - a.point.z,
            );
            let length = d.length();
            length > 1e-9 && (d.dot(axis) / length).abs() >= 1.0 - 1e-9
        })
        .map(|edge| edge.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::same_vertices;
    use crate::capability::Limit;
    use crate::extrude::extrude_on;
    use cadio_model::{Plane, Profile, Tolerance};

    fn boxed(width: f64, depth: f64, height: f64) -> cadio_model::Body {
        extrude_on(
            &Profile::rectangle(width, depth),
            Plane::xy(),
            Limit::offset(height),
            Limit::offset(height),
            Tolerance::default(),
        )
        .expect("a box")
    }

    #[test]
    fn a_box_hit_outside_the_linear_radius_cannot_certify_a_sweep() {
        let one = boxed(20., 4., 6.);
        let shift = 0.8 * one.tolerance.linear();
        assert!(!same_vertices(&one, &one.translated([shift, shift, 0.])));
    }

    #[test]
    fn the_reconstruction_guard_compares_geometry_not_counts() {
        // Two boxes have the same 6 / 12 / 8 and different geometry: the counts the guard
        // used to compare cannot tell them apart, and the vertices can.
        let one = boxed(20.0, 4.0, 6.0);
        let other = boxed(20.0, 6.0, 4.0);
        assert_eq!(one.face_count(), other.face_count());
        assert_eq!(one.edges.len(), other.edges.len());
        assert_eq!(one.vertices.len(), other.vertices.len());
        assert!(
            !same_vertices(&one, &other),
            "a transposed box is not the same box"
        );
        assert!(same_vertices(&one, &boxed(20.0, 4.0, 6.0)));
    }
}
