//! Cancel one shared seam without reordering either face's remaining boundary.

use super::*;
use std::collections::BTreeSet;

/// Walk a rim from the shared edge, leaving that edge last.
fn rim(loops: &mut Vec<Loop>, edge: EntityId) -> Option<Loop> {
    let index = loops
        .iter()
        .position(|l| l.coedges.iter().any(|c| c.edge == edge))?;
    let mut rim = loops.remove(index);
    if rim.split.is_some() {
        return None;
    }
    let at = rim.coedges.iter().position(|c| c.edge == edge)?;
    rim.coedges.rotate_left(at + 1);
    Some(rim)
}

/// Cancel the contiguous chain common to the two rims. Each cancelled
/// coedge must run the other way on its neighbouring face.
fn trim<'a, 'b>(mut a: &'a [Coedge], mut b: &'b [Coedge]) -> (&'a [Coedge], &'b [Coedge]) {
    while let ([head, rest @ ..], [prefix @ .., tail]) = (a, b)
        && head.edge == tail.edge
        && head.sense != tail.sense
    {
        a = rest;
        b = prefix;
    }
    (a, b)
}

pub(super) fn join(body: &Body, first: &Face, second: &Face, edge: EntityId) -> Option<Vec<Loop>> {
    let mut left = first.loops.clone();
    let mut right = second.loops.clone();
    if body.surface(first.surface) != body.surface(second.surface) {
        for c in right.iter_mut().flat_map(|l| &mut l.coedges) {
            c.pcurve = None;
        }
    }
    let one = rim(&mut left, edge)?;
    let other = rim(&mut right, edge)?;
    let (a, a_end) = one.coedges.split_last()?;
    let (b, b_end) = other.coedges.split_last()?;
    if a.sense == b.sense {
        return None;
    }
    let (a, b) = trim(a_end, b_end);
    let (b, a) = trim(b, a);
    if a.is_empty() && b.is_empty() {
        // A complete shared rim disappears when its disc fills a planar hole.
        if one.internal == other.internal
            || !matches!(body.surface(first.surface), Some(SurfaceDef::Plane { .. }))
        {
            return None;
        }
        if other.internal {
            std::mem::swap(&mut left, &mut right);
        }
    } else {
        if one.internal || other.internal || a.is_empty() || b.is_empty() {
            return None;
        }
        let joined = [b, a].concat();
        if !simple_boundary(body, first, &joined) {
            return None;
        }
        left.insert(0, Loop::outer(joined));
    }
    left.extend(right);
    // A second, disjoint seam would leave the same edge on the face twice.
    let mut seen = BTreeSet::new();
    if left.is_empty()
        || !left
            .iter()
            .flat_map(|l| &l.coedges)
            .all(|c| seen.insert(c.edge))
    {
        return None;
    }
    Some(left)
}

fn simple_boundary(body: &Body, face: &Face, joined: &[Coedge]) -> bool {
    let mut corners = BTreeSet::new();
    let mut points = Vec::with_capacity(joined.len());
    for coedge in joined {
        let Some((corner, _)) = coedge_ends(body, coedge) else {
            return false;
        };
        let Some(vertex) = body.vertex(corner) else {
            return false;
        };
        if !corners.insert(corner) {
            return false;
        }
        points.push(vertex.point);
    }
    match body.surface(face.surface) {
        Some(SurfaceDef::Plane { .. }) => {
            let Some(outward) = outward_direction(body, face) else {
                return false;
            };
            let ring = Polygon { points };
            let facing = csg::orientation(&ring, outward);
            simple_ring(&ring, outward) && facing.is_finite() && facing > 0.0
        }
        // A cylinder's circular rim cannot be tested as a planar polygon.
        Some(SurfaceDef::Cylinder { .. }) => true,
        _ => false,
    }
}
