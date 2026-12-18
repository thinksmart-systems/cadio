//! Remove shared coedges and walk the directed boundaries that remain.
use super::*;
use std::collections::BTreeSet;

fn rim(loops: &mut Vec<Loop>, edge: EdgeId) -> Option<Loop> {
    let index = loops
        .iter()
        .position(|l| l.coedges.iter().any(|c| c.edge_id() == edge))?;
    let rim = loops.remove(index);
    rim.split.is_none().then_some(rim)
}

pub(super) fn join(body: &Body, first: &Face, second: &Face, edge: EdgeId) -> Option<Vec<Loop>> {
    let mut left = first.loops.clone();
    let mut right = second.loops.clone();
    if body.surface(first.surface) != body.surface(second.surface) {
        for c in right.iter_mut().flat_map(|l| &mut l.coedges) {
            c.pcurve = None;
        }
    }
    let one = rim(&mut left, edge)?;
    let other = rim(&mut right, edge)?;
    let mut edges: BTreeMap<EdgeId, Coedge> = BTreeMap::new();
    for c in one.coedges {
        if edges.insert(c.edge_id(), c).is_some() {
            return None;
        }
    }
    let mut boundary = Vec::new();
    for c in other.coedges {
        match edges.remove(&c.edge_id()) {
            Some(opposite) if opposite.sense != c.sense => {}
            Some(_) => return None,
            None => boundary.push(c),
        }
    }
    boundary.extend(edges.into_values());
    let planar = matches!(body.surface(first.surface), Some(SurfaceDef::Plane { .. }));
    if boundary.is_empty() {
        // A complete shared rim disappears when its disc fills a planar hole.
        if one.internal == other.internal || !planar {
            return None;
        }
        if other.internal {
            std::mem::swap(&mut left, &mut right);
        }
    } else {
        if one.internal || other.internal {
            return None;
        }
        // Separated seams can surround holes. A pinched rim would admit
        // two successors at the same vertex, so leave that pair alone.
        let mut next: BTreeMap<VertexId, (VertexId, Coedge)> = BTreeMap::new();
        for c in boundary {
            let (start, end) = coedge_ends(body, &c)?;
            if next.insert(start, (end, c)).is_some() {
                return None;
            }
        }
        let mut outer = None;
        while let Some(&start) = next.keys().next() {
            let mut at = start;
            let mut coedges = Vec::new();
            let mut points = Vec::new();
            loop {
                let (end, c) = next.remove(&at)?;
                points.push(body.vertex_by_id(at)?.point);
                coedges.push(c);
                at = end;
                if at == start {
                    break;
                }
            }
            let mut ring = Loop::outer(coedges);
            if planar {
                let outward = outward_direction(body, first)?;
                let polygon = Polygon { points };
                let facing = csg::orientation(&polygon, outward);
                if !facing.is_finite() || facing == 0. || !simple_ring(&polygon, outward) {
                    return None;
                }
                ring.internal = facing < 0.;
            }
            if ring.internal {
                left.push(ring);
            } else if outer.replace(ring).is_some() {
                return None;
            }
        }
        left.insert(0, outer?);
    }
    left.extend(right);
    let mut seen: BTreeSet<EdgeId> = BTreeSet::new();
    if left.is_empty()
        || !left
            .iter()
            .flat_map(|l| &l.coedges)
            .all(|c| seen.insert(c.edge_id()))
    {
        return None;
    }
    Some(left)
}
