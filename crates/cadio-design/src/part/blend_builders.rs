//! Fluent [`Part`] builders for rolling-ball face-to-face blends and mixed-valence vertex setbacks.

use super::*;

impl Part {
    /// Apply a strict rolling-ball face-to-face fillet between `face_a` and `face_b` at `radius`
    /// (`doc.fillet_face_to_face`).
    #[track_caller]
    pub fn fillet_face_to_face(
        self,
        id: &str,
        target: &str,
        face_a: u64,
        face_b: u64,
        radius: impl IntoMm,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::FilletFaceToFace(FilletFaceToFaceParams {
                id: qualified,
                face_a,
                face_b,
                radius: radius.into_mm(),
                name: None,
            }),
        )
    }

    /// Apply a mixed-valence `N >= 3` vertex setback blend at `vertex` with uniform `radius` and
    /// `setback` (`setback > radius`) (`doc.fillet_vertex_setback`).
    #[track_caller]
    pub fn fillet_vertex_setback(
        self,
        id: &str,
        target: &str,
        vertex: u64,
        radius: impl IntoMm,
        setback: impl IntoMm,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::FilletVertexSetback(FilletVertexSetbackParams {
                id: qualified,
                vertex,
                radius: radius.into_mm(),
                setback: setback.into_mm(),
                edge_setbacks: Vec::new(),
                name: None,
            }),
        )
    }

    /// Apply a mixed-valence `N >= 3` vertex setback blend at `vertex` with explicit per-edge radii
    /// and setbacks (`doc.fillet_vertex_setback`).
    #[track_caller]
    pub fn fillet_vertex_setback_per_edge(
        self,
        id: &str,
        target: &str,
        vertex: u64,
        edge_setbacks: impl IntoIterator<Item = VertexEdgeSetbackParam>,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::FilletVertexSetback(FilletVertexSetbackParams {
                id: qualified,
                vertex,
                radius: 0.0,
                setback: 0.0,
                edge_setbacks: edge_setbacks.into_iter().collect(),
                name: None,
            }),
        )
    }
}
