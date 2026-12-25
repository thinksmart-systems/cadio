use cadio_model::{Body, EntityId};

/// A synthetic change to the curve's parameterization invalidates its old 2D traces.
pub fn forget_edge_pcurves(body: &mut Body, edge: EntityId) {
    for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for coedge in face.loops.iter_mut().flat_map(|rim| &mut rim.coedges) {
            if coedge.edge == edge {
                coedge.pcurve = None;
            }
        }
    }
}
