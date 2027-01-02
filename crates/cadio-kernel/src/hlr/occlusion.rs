//! Prepared view-independent surface data shared across HLR views and occlusion queries.

use std::cell::OnceCell;

use cadio_model::{Body, Face, SurfaceDef, Tolerance};

use crate::classify::{PreparedFaceTrim, PreparedRayFace};

/// View-independent prepared ray/trim state for one B-Rep face, lazily initialized once and
/// shared across all orthographic views and between silhouette trimming and occlusion.
pub(super) struct FacePrep<'a> {
    body: &'a Body,
    face: &'a Face,
    tol: Tolerance,
    ray_face: OnceCell<Option<PreparedRayFace<'a>>>,
    analytic_trim: OnceCell<Option<PreparedFaceTrim<'a>>>,
}

impl<'a> FacePrep<'a> {
    fn new(body: &'a Body, face: &'a Face, tol: Tolerance) -> Self {
        Self {
            body,
            face,
            tol,
            ray_face: OnceCell::new(),
            analytic_trim: OnceCell::new(),
        }
    }

    pub(super) fn ray_face(&self) -> Option<&PreparedRayFace<'a>> {
        self.ray_face
            .get_or_init(|| PreparedRayFace::new(self.body, self.face, self.tol))
            .as_ref()
    }

    pub(super) fn has_trim(&self) -> bool {
        if let Some(Some(_)) = self.ray_face.get() {
            return true;
        }
        self.analytic_trim
            .get_or_init(|| PreparedFaceTrim::new(self.body, self.face, self.tol))
            .is_some()
    }

    pub(super) fn contains_uv(&self, uv: (f64, f64)) -> bool {
        if let Some(Some(rf)) = self.ray_face.get() {
            return rf.contains_uv(uv);
        }
        self.analytic_trim
            .get_or_init(|| PreparedFaceTrim::new(self.body, self.face, self.tol))
            .as_ref()
            .is_some_and(|trim| trim.contains_uv(uv))
    }
}

/// Scene-wide lazy cache of [`FacePrep`] indexed by `(body_index, flat_face_index)`.
pub(super) struct SceneFaceCache<'a> {
    bodies: Vec<Vec<FacePrep<'a>>>,
}

impl<'a> SceneFaceCache<'a> {
    pub(super) fn new(bodies: &[(&str, &'a Body)], tol: Tolerance) -> Self {
        let mut per_body = Vec::with_capacity(bodies.len());
        for (_, body) in bodies {
            let total: usize = body.shells.iter().map(|s| s.faces.len()).sum();
            let mut faces = Vec::with_capacity(total);
            for shell in &body.shells {
                for face in &shell.faces {
                    faces.push(FacePrep::new(body, face, tol));
                }
            }
            per_body.push(faces);
        }
        Self { bodies: per_body }
    }

    pub(super) fn face(&self, body_index: usize, flat_face_index: usize) -> &FacePrep<'a> {
        &self.bodies[body_index][flat_face_index]
    }
}

pub(super) struct OccludingFace<'a, 'c> {
    pub(super) body_index: usize,
    pub(super) face: &'a Face,
    pub(super) surface: &'a SurfaceDef,
    pub(super) is_planar: bool,
    pub(super) min_2d: [f64; 2],
    pub(super) max_2d: [f64; 2],
    pub(super) min_depth: f64,
    prep: &'c FacePrep<'a>,
}

impl<'a, 'c> OccludingFace<'a, 'c> {
    pub(super) fn new(
        body_index: usize,
        face: &'a Face,
        surface: &'a SurfaceDef,
        (min_2d, max_2d, min_depth): ([f64; 2], [f64; 2], f64),
        prep: &'c FacePrep<'a>,
    ) -> Self {
        Self {
            body_index,
            face,
            surface,
            is_planar: matches!(surface, SurfaceDef::Plane { .. }),
            min_2d,
            max_2d,
            min_depth,
            prep,
        }
    }

    pub(super) fn ray_face(&self) -> Option<&PreparedRayFace<'a>> {
        self.prep.ray_face()
    }

    pub(super) fn contains_uv(&self, uv: (f64, f64)) -> bool {
        self.prep.contains_uv(uv)
    }
}
