//! Follow stock edges through the face history of a cellular operation.
use super::{Adjacency, BTreeSet, Body, EntityId, KernelError, unsupported};
use crate::fuse::FuseResult;

/// Map each edge of the left operand to the unique shared edge of its two
/// surviving supports. Never infer identity from a reused ID or edge order.
pub fn follow_edges(
    stock: &Body,
    result: &FuseResult,
    edges: &[EntityId],
) -> Result<Vec<EntityId>, KernelError> {
    let before = Adjacency::build(stock);
    let after = Adjacency::build(&result.body);
    let mut used = BTreeSet::new();
    let mut mapped = Vec::with_capacity(edges.len());
    for edge in edges {
        let Some([a, b]) = before.edge_faces.get(edge).map(Vec::as_slice) else {
            return Err(unsupported("the selected edge needs two distinct supports"));
        };
        if before
            .edge_faces
            .values()
            .filter(|pair| pair.len() == 2 && pair.contains(a) && pair.contains(b))
            .count()
            != 1
        {
            return Err(unsupported("the source supports share several edges"));
        }
        let left = result.journal.descendants(&[*a]);
        let right = result.journal.descendants(&[*b]);
        let mut candidates = after.edge_faces.iter().filter_map(|(&id, faces)| {
            let [x, y] = faces.as_slice() else {
                return None;
            };
            ((left.contains(x) && right.contains(y)) || (left.contains(y) && right.contains(x)))
                .then_some(id)
        });
        let Some(id) = candidates.next() else {
            return Err(unsupported("the selected edge did not survive machining"));
        };
        if candidates.next().is_some() || !used.insert(id) || !left.is_disjoint(&right) {
            return Err(unsupported("machining made the edge selection ambiguous"));
        }
        mapped.push(id);
    }
    Ok(mapped)
}
