//! Prepared surface data for faces that may hide projected geometry.

use std::cell::OnceCell;

use cadio_model::{Body, Face, SurfaceDef, Tolerance};

use crate::classify::{PreparedFaceTrim, PreparedRayFace};

pub(super) struct OccludingFace<'a> {
    pub(super) body_index: usize,
    body: &'a Body,
    pub(super) face: &'a Face,
    pub(super) surface: &'a SurfaceDef,
    pub(super) is_planar: bool,
    pub(super) min_2d: [f64; 2],
    pub(super) max_2d: [f64; 2],
    pub(super) min_depth: f64,
    tol: Tolerance,
    ray_face: OnceCell<Option<PreparedRayFace<'a>>>,
    analytic_trim: OnceCell<Option<PreparedFaceTrim<'a>>>,
}

impl<'a> OccludingFace<'a> {
    pub(super) fn new(
        body_index: usize,
        body: &'a Body,
        face: &'a Face,
        surface: &'a SurfaceDef,
        (min_2d, max_2d, min_depth): ([f64; 2], [f64; 2], f64),
        tol: Tolerance,
    ) -> Self {
        Self {
            body_index,
            body,
            face,
            surface,
            is_planar: matches!(surface, SurfaceDef::Plane { .. }),
            min_2d,
            max_2d,
            min_depth,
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

    pub(super) fn contains_uv(&self, uv: (f64, f64), tol: Tolerance) -> bool {
        self.analytic_trim
            .get_or_init(|| PreparedFaceTrim::new(self.body, self.face, tol))
            .as_ref()
            .is_some_and(|trim| trim.contains_uv(uv))
    }
}
