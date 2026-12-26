//! Typed Rust DSL builders and evaluation helpers for Wave 4A Class-A variational fairing,
//! G1/G2/G3 surface continuity matching, and Catmull-Clark Sub-D <-> NURBS surfacing.
//!
//! All builders validate inputs upfront before emitting `.cadio` document records, refusing
//! invalid parameters (non-positive `delta_max`, empty/non-manifold `SubdCage`, etc.) with
//! [`SurfacingDesignError`] naming the feature and offending parameter.

use std::collections::BTreeMap;
use std::fmt;

use cadio_kernel::fairing::{
    FairCurveOptions, FairSurfaceOptions, MatchReference, MatchSurfaceRequest, curve_to_wire_body,
    fair_body_face, fair_curve, fair_surface, match_body_faces, match_surface_continuity,
};
use cadio_kernel::shell::sheet_body_from_surfaces;
use cadio_kernel::subd::{
    SubdToNurbsOptions, nurbs_to_subd_cage, subd_cage_to_wire_body, subd_to_nurbs_body,
};
use cadio_model::commands::{
    AnalyticMatchSurfaceSpec, FAIR_CURVE, FAIR_SURFACE, FairCurveParams, FairSurfaceParams,
    MATCH_SURFACE, MatchReferenceSpec, MatchSurfaceParams, NURBS_TO_SUBD, NurbsCurveSpec,
    NurbsSurfaceSpec, NurbsToSubdParams, SUBD_TO_NURBS, SubdCageSpec, SubdCreaseSpec,
    SubdToNurbsParams, validate_record,
};
use cadio_model::{
    Body, FairingBoundaryConstraint, SubdCage, SurfaceBoundarySide, SurfaceContinuityOrder,
    Tolerance,
};

use crate::part::{Feature, Part};

/// Typed error returned when a Class-A surfacing or Sub-D DSL declaration fails validation
/// before lowering to document commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfacingDesignError {
    pub feature: String,
    pub parameter: String,
    pub message: String,
}

impl SurfacingDesignError {
    pub fn new(
        feature: impl Into<String>,
        parameter: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            feature: feature.into(),
            parameter: parameter.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for SurfacingDesignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "surfacing feature `{}` ({}): {}",
            self.feature, self.parameter, self.message
        )
    }
}

impl std::error::Error for SurfacingDesignError {}

/// Fluent Rust DSL builder for a Catmull-Clark quad [`SubdCage`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubdCageBuilder {
    pub vertices: Vec<[f64; 3]>,
    pub quads: Vec<[usize; 4]>,
    pub creases: Vec<SubdCreaseSpec>,
}

impl SubdCageBuilder {
    /// Start an empty quad control cage builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct from an existing command-schema [`SubdCageSpec`].
    pub fn from_spec(spec: SubdCageSpec) -> Self {
        Self {
            vertices: spec.vertices,
            quads: spec.quads,
            creases: spec.creases,
        }
    }

    /// Append one 3D vertex `[x, y, z]`.
    pub fn vertex(mut self, point: [f64; 3]) -> Self {
        self.vertices.push(point);
        self
    }

    /// Append multiple 3D vertices in order.
    pub fn vertices(mut self, points: impl IntoIterator<Item = [f64; 3]>) -> Self {
        self.vertices.extend(points);
        self
    }

    /// Append one oriented quad face `[v0, v1, v2, v3]`.
    pub fn quad(mut self, quad: [usize; 4]) -> Self {
        self.quads.push(quad);
        self
    }

    /// Append multiple oriented quad faces in order.
    pub fn quads(mut self, quads: impl IntoIterator<Item = [usize; 4]>) -> Self {
        self.quads.extend(quads);
        self
    }

    /// Declare an edge crease weight in `[0.0, 1.0]` between vertices `a` and `b`.
    pub fn crease(mut self, a: usize, b: usize, weight: f64) -> Self {
        let (u, v) = SubdCage::canonical_edge(a, b);
        self.creases.push(SubdCreaseSpec {
            edge: [u, v],
            weight,
        });
        self
    }

    /// Convenience closed cube control cage spanning `[-half, +half]^3`.
    pub fn cube(half: f64) -> Self {
        Self {
            vertices: vec![
                [-half, -half, -half],
                [half, -half, -half],
                [half, half, -half],
                [-half, half, -half],
                [-half, -half, half],
                [half, -half, half],
                [half, half, half],
                [-half, half, half],
            ],
            quads: vec![
                [0, 3, 2, 1],
                [4, 5, 6, 7],
                [0, 1, 5, 4],
                [2, 3, 7, 6],
                [0, 4, 7, 3],
                [1, 2, 6, 5],
            ],
            creases: Vec::new(),
        }
    }

    /// Convenience closed all-regular quad torus control cage (`major_segs x minor_segs`).
    pub fn torus(major_segs: usize, minor_segs: usize, major_r: f64, minor_r: f64) -> Self {
        if major_segs < 3 || minor_segs < 3 {
            return Self::new();
        }
        let mut vertices = Vec::with_capacity(major_segs * minor_segs);
        for i in 0..major_segs {
            let u = std::f64::consts::TAU * (i as f64) / (major_segs as f64);
            let (su, cu) = u.sin_cos();
            for j in 0..minor_segs {
                let v = std::f64::consts::TAU * (j as f64) / (minor_segs as f64);
                let (sv, cv) = v.sin_cos();
                let r = major_r + minor_r * cv;
                vertices.push([r * cu, r * su, minor_r * sv]);
            }
        }
        let idx = |i: usize, j: usize| (i % major_segs) * minor_segs + (j % minor_segs);
        let mut quads = Vec::with_capacity(major_segs * minor_segs);
        for i in 0..major_segs {
            for j in 0..minor_segs {
                quads.push([idx(i, j), idx(i + 1, j), idx(i + 1, j + 1), idx(i, j + 1)]);
            }
        }
        Self {
            vertices,
            quads,
            creases: Vec::new(),
        }
    }

    /// Validate and convert into a neutral [`SubdCageSpec`].
    pub fn to_spec(&self, feature: &str) -> Result<SubdCageSpec, SurfacingDesignError> {
        let spec = SubdCageSpec {
            vertices: self.vertices.clone(),
            quads: self.quads.clone(),
            creases: self.creases.clone(),
        };
        spec.to_subd_cage()
            .map_err(|msg| SurfacingDesignError::new(feature, "cage", msg))?;
        Ok(spec)
    }

    /// Validate and build a [`SubdCage`].
    pub fn build(&self, feature: &str) -> Result<SubdCage, SurfacingDesignError> {
        self.to_spec(feature)?
            .to_subd_cage()
            .map_err(|msg| SurfacingDesignError::new(feature, "cage", msg))
    }
}

/// Fluent Rust DSL builder for a rational B-spline curve (`NurbsCurveSpec`).
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsCurveBuilder {
    pub degree: usize,
    pub control: Vec<[f64; 3]>,
    pub weights: Option<Vec<f64>>,
    pub knots: Option<Vec<f64>>,
}

impl NurbsCurveBuilder {
    /// Start a NURBS curve builder of polynomial `degree`.
    pub fn new(degree: usize) -> Self {
        Self {
            degree,
            control: Vec::new(),
            weights: None,
            knots: None,
        }
    }

    /// Construct from an existing [`NurbsCurveSpec`].
    pub fn from_spec(spec: NurbsCurveSpec) -> Self {
        Self {
            degree: spec.degree,
            control: spec.control,
            weights: Some(spec.weights),
            knots: Some(spec.knots),
        }
    }

    /// Set or append control points.
    pub fn control(mut self, pts: impl IntoIterator<Item = [f64; 3]>) -> Self {
        self.control.extend(pts);
        self
    }

    /// Set explicit positive rational weights (defaults to all `1.0`).
    pub fn weights(mut self, weights: impl IntoIterator<Item = f64>) -> Self {
        self.weights = Some(weights.into_iter().collect());
        self
    }

    /// Set an explicit clamped knot vector (defaults to clamped uniform `[0, 1]`).
    pub fn knots(mut self, knots: impl IntoIterator<Item = f64>) -> Self {
        self.knots = Some(knots.into_iter().collect());
        self
    }

    /// Validate and convert into a [`NurbsCurveSpec`].
    pub fn to_spec(&self, feature: &str) -> Result<NurbsCurveSpec, SurfacingDesignError> {
        let n = self.control.len();
        let weights = self.weights.clone().unwrap_or_else(|| vec![1.0; n]);
        let knots = match &self.knots {
            Some(k) => k.clone(),
            None => crate::part::clamped_uniform_knots(self.degree, n),
        };
        let spec = NurbsCurveSpec {
            degree: self.degree,
            control: self.control.clone(),
            weights,
            knots,
        };
        spec.to_nurbs_curve()
            .map_err(|msg| SurfacingDesignError::new(feature, "curve", msg))?;
        Ok(spec)
    }
}

/// Fluent Rust DSL builder for a tensor-product rational B-spline surface (`NurbsSurfaceSpec`).
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsSurfaceBuilder {
    pub degree_u: usize,
    pub degree_v: usize,
    pub control: Vec<Vec<[f64; 3]>>,
    pub weights: Option<Vec<Vec<f64>>>,
    pub knots_u: Option<Vec<f64>>,
    pub knots_v: Option<Vec<f64>>,
}

impl NurbsSurfaceBuilder {
    /// Start a NURBS surface builder of degrees `(degree_u, degree_v)`.
    pub fn new(degree_u: usize, degree_v: usize) -> Self {
        Self {
            degree_u,
            degree_v,
            control: Vec::new(),
            weights: None,
            knots_u: None,
            knots_v: None,
        }
    }

    /// Construct from an existing [`NurbsSurfaceSpec`].
    pub fn from_spec(spec: NurbsSurfaceSpec) -> Self {
        Self {
            degree_u: spec.degree_u,
            degree_v: spec.degree_v,
            control: spec.control,
            weights: Some(spec.weights),
            knots_u: Some(spec.knots_u),
            knots_v: Some(spec.knots_v),
        }
    }

    /// Append one `u`-row of control points (along `v`).
    pub fn row(mut self, row: impl IntoIterator<Item = [f64; 3]>) -> Self {
        self.control.push(row.into_iter().collect());
        self
    }

    /// Set the full rectangular grid of control points.
    pub fn control(mut self, rows: Vec<Vec<[f64; 3]>>) -> Self {
        self.control = rows;
        self
    }

    /// Set explicit positive rational weights matching `control` shape.
    pub fn weights(mut self, weights: Vec<Vec<f64>>) -> Self {
        self.weights = Some(weights);
        self
    }

    /// Set explicit clamped `u` knot vector (defaults to clamped uniform `[0, 1]`).
    pub fn knots_u(mut self, knots: impl IntoIterator<Item = f64>) -> Self {
        self.knots_u = Some(knots.into_iter().collect());
        self
    }

    /// Set explicit clamped `v` knot vector (defaults to clamped uniform `[0, 1]`).
    pub fn knots_v(mut self, knots: impl IntoIterator<Item = f64>) -> Self {
        self.knots_v = Some(knots.into_iter().collect());
        self
    }

    /// Validate and convert into a [`NurbsSurfaceSpec`].
    pub fn to_spec(&self, feature: &str) -> Result<NurbsSurfaceSpec, SurfacingDesignError> {
        let nu = self.control.len();
        let nv = self.control.first().map(Vec::len).unwrap_or(0);
        let weights = self
            .weights
            .clone()
            .unwrap_or_else(|| vec![vec![1.0; nv]; nu]);
        let knots_u = match &self.knots_u {
            Some(k) => k.clone(),
            None => crate::part::clamped_uniform_knots(self.degree_u, nu),
        };
        let knots_v = match &self.knots_v {
            Some(k) => k.clone(),
            None => crate::part::clamped_uniform_knots(self.degree_v, nv),
        };
        let spec = NurbsSurfaceSpec {
            degree_u: self.degree_u,
            degree_v: self.degree_v,
            control: self.control.clone(),
            weights,
            knots_u,
            knots_v,
        };
        spec.to_nurbs_surface()
            .map_err(|msg| SurfacingDesignError::new(feature, "surface", msg))?;
        Ok(spec)
    }
}

/// Typed Rust DSL builder for inline continuity-matching references (`MatchReferenceSpec`).
#[derive(Clone, Debug, PartialEq)]
pub struct MatchReferenceBuilder {
    pub spec: MatchReferenceSpec,
}

impl MatchReferenceBuilder {
    /// Planar analytic reference surface.
    pub fn plane(origin: [f64; 3], normal: [f64; 3]) -> Self {
        Self {
            spec: MatchReferenceSpec::Analytic {
                surface: AnalyticMatchSurfaceSpec::Plane { origin, normal },
            },
        }
    }

    /// Cylindrical analytic reference surface.
    pub fn cylinder(origin: [f64; 3], axis: [f64; 3], radius: f64) -> Self {
        Self {
            spec: MatchReferenceSpec::Analytic {
                surface: AnalyticMatchSurfaceSpec::Cylinder {
                    origin,
                    axis,
                    radius,
                },
            },
        }
    }

    /// Conical analytic reference surface.
    pub fn cone(apex: [f64; 3], axis: [f64; 3], slope: f64) -> Self {
        Self {
            spec: MatchReferenceSpec::Analytic {
                surface: AnalyticMatchSurfaceSpec::Cone { apex, axis, slope },
            },
        }
    }

    /// Spherical analytic reference surface.
    pub fn sphere(centre: [f64; 3], radius: f64) -> Self {
        Self {
            spec: MatchReferenceSpec::Analytic {
                surface: AnalyticMatchSurfaceSpec::Sphere { centre, radius },
            },
        }
    }

    /// Toroidal analytic reference surface.
    pub fn torus(centre: [f64; 3], axis: [f64; 3], major_radius: f64, minor_radius: f64) -> Self {
        Self {
            spec: MatchReferenceSpec::Analytic {
                surface: AnalyticMatchSurfaceSpec::Torus {
                    centre,
                    axis,
                    major_radius,
                    minor_radius,
                },
            },
        }
    }

    /// NURBS reference surface matched along `side`.
    pub fn try_nurbs(
        surface: &NurbsSurfaceBuilder,
        side: SurfaceBoundarySide,
        feature: &str,
    ) -> Result<Self, SurfacingDesignError> {
        let spec = surface.to_spec(feature)?;
        Ok(Self {
            spec: MatchReferenceSpec::Nurbs {
                surface: spec,
                side,
            },
        })
    }

    /// NURBS reference surface matched along `side` (panics if malformed).
    pub fn nurbs(surface: NurbsSurfaceBuilder, side: SurfaceBoundarySide) -> Self {
        Self::try_nurbs(&surface, side, "match_reference").unwrap_or_else(|e| panic!("{e}"))
    }
}

impl Part {
    /// Convert a Catmull-Clark quad Sub-D cage into a watertight validated NURBS B-Rep body
    /// (`doc.subd_to_nurbs`), refusing invalid cages upfront before lowering.
    #[track_caller]
    pub fn try_subd_to_nurbs(
        self,
        id: &str,
        cage: &SubdCageBuilder,
        subdivision_levels: Option<usize>,
    ) -> Result<Self, SurfacingDesignError> {
        let cage_spec = cage.to_spec(id)?;
        let params = SubdToNurbsParams {
            cage: cage_spec,
            subdivision_levels,
            name: None,
        };
        params
            .validate()
            .map_err(|msg| SurfacingDesignError::new(id, "cage", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| SurfacingDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, SUBD_TO_NURBS, val, None)
            .map_err(|e| SurfacingDesignError::new(id, "id", e.to_string()))
    }

    /// Convert a Catmull-Clark quad Sub-D cage into a watertight validated NURBS B-Rep body.
    #[track_caller]
    pub fn subd_to_nurbs(self, id: &str, cage: SubdCageBuilder) -> Self {
        self.try_subd_to_nurbs(id, &cage, None)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Convert a Catmull-Clark quad Sub-D cage with explicit subdivision levels (`0..=3`).
    #[track_caller]
    pub fn subd_to_nurbs_levels(self, id: &str, cage: SubdCageBuilder, levels: usize) -> Self {
        self.try_subd_to_nurbs(id, &cage, Some(levels))
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Extract a conforming quad Sub-D cage from an existing NURBS/quad-patch feature (`doc.nurbs_to_subd`).
    #[track_caller]
    pub fn try_nurbs_to_subd(self, id: &str, target: &str) -> Result<Self, SurfacingDesignError> {
        let resolved_target = self.resolve_qualified(target);
        let params = NurbsToSubdParams {
            id: resolved_target,
            name: None,
        };
        params
            .validate()
            .map_err(|msg| SurfacingDesignError::new(id, "target", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| SurfacingDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, NURBS_TO_SUBD, val, None)
            .map_err(|e| SurfacingDesignError::new(id, "id", e.to_string()))
    }

    /// Extract a conforming quad Sub-D cage from an existing NURBS/quad-patch feature.
    #[track_caller]
    pub fn nurbs_to_subd(self, id: &str, target: &str) -> Self {
        self.try_nurbs_to_subd(id, target)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Fair an inline NURBS curve minimizing bending energy under `boundary` and `delta_max`
    /// (`doc.fair_curve`), refusing invalid parameters before lowering.
    #[track_caller]
    pub fn try_fair_curve(
        self,
        id: &str,
        curve: &NurbsCurveBuilder,
        boundary: FairingBoundaryConstraint,
        delta_max: f64,
    ) -> Result<Self, SurfacingDesignError> {
        if !delta_max.is_finite() || delta_max <= 0.0 {
            return Err(SurfacingDesignError::new(
                id,
                "delta_max",
                format!("delta_max is {delta_max}; expected finite positive value"),
            ));
        }
        let spec = curve.to_spec(id)?;
        let params = FairCurveParams {
            curve: Some(spec),
            id: None,
            edge: None,
            boundary,
            delta_max,
            smoothing_weight: None,
            name: None,
        };
        params
            .validate()
            .map_err(|msg| SurfacingDesignError::new(id, "fair_curve", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| SurfacingDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, FAIR_CURVE, val, None)
            .map_err(|e| SurfacingDesignError::new(id, "id", e.to_string()))
    }

    /// Fair an inline NURBS curve minimizing bending energy (`doc.fair_curve`).
    #[track_caller]
    pub fn fair_curve(
        self,
        id: &str,
        curve: NurbsCurveBuilder,
        boundary: FairingBoundaryConstraint,
        delta_max: f64,
    ) -> Self {
        self.try_fair_curve(id, &curve, boundary, delta_max)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Fair an inline NURBS surface minimizing thin-plate energy under `boundary` and `delta_max`
    /// (`doc.fair_surface`), refusing invalid parameters before lowering.
    #[track_caller]
    pub fn try_fair_surface(
        self,
        id: &str,
        surface: &NurbsSurfaceBuilder,
        boundary: FairingBoundaryConstraint,
        delta_max: f64,
    ) -> Result<Self, SurfacingDesignError> {
        if !delta_max.is_finite() || delta_max <= 0.0 {
            return Err(SurfacingDesignError::new(
                id,
                "delta_max",
                format!("delta_max is {delta_max}; expected finite positive value"),
            ));
        }
        let spec = surface.to_spec(id)?;
        let params = FairSurfaceParams {
            surface: Some(spec),
            id: None,
            face: None,
            boundary,
            delta_max,
            smoothing_weight: None,
            name: None,
        };
        params
            .validate()
            .map_err(|msg| SurfacingDesignError::new(id, "fair_surface", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| SurfacingDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, FAIR_SURFACE, val, None)
            .map_err(|e| SurfacingDesignError::new(id, "id", e.to_string()))
    }

    /// Fair an inline NURBS surface minimizing thin-plate energy (`doc.fair_surface`).
    #[track_caller]
    pub fn fair_surface(
        self,
        id: &str,
        surface: NurbsSurfaceBuilder,
        boundary: FairingBoundaryConstraint,
        delta_max: f64,
    ) -> Self {
        self.try_fair_surface(id, &surface, boundary, delta_max)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Fair a NURBS face on an existing body feature in place (`doc.fair_surface`).
    #[track_caller]
    pub fn try_fair_face(
        self,
        id: &str,
        target: &str,
        face: u64,
        boundary: FairingBoundaryConstraint,
        delta_max: f64,
    ) -> Result<Self, SurfacingDesignError> {
        if !delta_max.is_finite() || delta_max <= 0.0 {
            return Err(SurfacingDesignError::new(
                id,
                "delta_max",
                format!("delta_max is {delta_max}; expected finite positive value"),
            ));
        }
        let resolved_target = self.resolve_qualified(target);
        let params = FairSurfaceParams {
            surface: None,
            id: Some(resolved_target.clone()),
            face: Some(face),
            boundary,
            delta_max,
            smoothing_weight: None,
            name: None,
        };
        params
            .validate()
            .map_err(|msg| SurfacingDesignError::new(id, "fair_surface", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| SurfacingDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, FAIR_SURFACE, val, Some(resolved_target))
            .map_err(|e| SurfacingDesignError::new(id, "id", e.to_string()))
    }

    /// Fair a NURBS face on an existing body feature in place (`doc.fair_surface`).
    #[track_caller]
    pub fn fair_face(
        self,
        id: &str,
        target: &str,
        face: u64,
        boundary: FairingBoundaryConstraint,
        delta_max: f64,
    ) -> Self {
        self.try_fair_face(id, target, face, boundary, delta_max)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Match an inline NURBS surface boundary to an analytic or NURBS reference up to `G1`/`G2`/`G3`
    /// (`doc.match_surface`).
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub fn try_match_surface(
        self,
        id: &str,
        target_surface: &NurbsSurfaceBuilder,
        target_side: SurfaceBoundarySide,
        reference: &MatchReferenceBuilder,
        order: SurfaceContinuityOrder,
        preserve_opposite: FairingBoundaryConstraint,
        c0_tolerance: f64,
    ) -> Result<Self, SurfacingDesignError> {
        let target_spec = target_surface.to_spec(id)?;
        let params = MatchSurfaceParams {
            id: None,
            target_face: None,
            reference_id: None,
            reference_face: None,
            target_surface: Some(target_spec),
            target_side: Some(target_side),
            reference: Some(reference.spec.clone()),
            order,
            preserve_opposite,
            c0_tolerance: Some(c0_tolerance),
            name: None,
        };
        params
            .validate()
            .map_err(|msg| SurfacingDesignError::new(id, "match_surface", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| SurfacingDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, MATCH_SURFACE, val, None)
            .map_err(|e| SurfacingDesignError::new(id, "id", e.to_string()))
    }

    /// Match an inline NURBS surface boundary to an analytic or NURBS reference with explicit
    /// opposite-side constraint and C0 gap tolerance (`doc.match_surface`).
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub fn match_surface_with(
        self,
        id: &str,
        target_surface: NurbsSurfaceBuilder,
        target_side: SurfaceBoundarySide,
        reference: MatchReferenceBuilder,
        order: SurfaceContinuityOrder,
        preserve_opposite: FairingBoundaryConstraint,
        c0_tolerance: f64,
    ) -> Self {
        self.try_match_surface(
            id,
            &target_surface,
            target_side,
            &reference,
            order,
            preserve_opposite,
            c0_tolerance,
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Match an inline NURBS surface boundary to an analytic or NURBS reference (`doc.match_surface`).
    #[track_caller]
    pub fn match_surface(
        self,
        id: &str,
        target_surface: NurbsSurfaceBuilder,
        target_side: SurfaceBoundarySide,
        reference: MatchReferenceBuilder,
        order: SurfaceContinuityOrder,
    ) -> Self {
        self.try_match_surface(
            id,
            &target_surface,
            target_side,
            &reference,
            order,
            FairingBoundaryConstraint::C0,
            1e-3,
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Match a NURBS face on an existing body feature against an adjacent reference face (`doc.match_surface`).
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub fn try_match_face(
        self,
        id: &str,
        target: &str,
        target_face: u64,
        reference_face: u64,
        order: SurfaceContinuityOrder,
        preserve_opposite: FairingBoundaryConstraint,
        c0_tolerance: f64,
    ) -> Result<Self, SurfacingDesignError> {
        self.try_match_face_inner(
            id,
            target,
            target_face,
            None,
            reference_face,
            order,
            preserve_opposite,
            c0_tolerance,
        )
    }

    /// Match a specific boundary `target_side` of a NURBS face on an existing body feature against
    /// an adjacent reference face (`doc.match_surface`).
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub fn try_match_face_side(
        self,
        id: &str,
        target: &str,
        target_face: u64,
        target_side: SurfaceBoundarySide,
        reference_face: u64,
        order: SurfaceContinuityOrder,
        preserve_opposite: FairingBoundaryConstraint,
        c0_tolerance: f64,
    ) -> Result<Self, SurfacingDesignError> {
        self.try_match_face_inner(
            id,
            target,
            target_face,
            Some(target_side),
            reference_face,
            order,
            preserve_opposite,
            c0_tolerance,
        )
    }

    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    fn try_match_face_inner(
        self,
        id: &str,
        target: &str,
        target_face: u64,
        target_side: Option<SurfaceBoundarySide>,
        reference_face: u64,
        order: SurfaceContinuityOrder,
        preserve_opposite: FairingBoundaryConstraint,
        c0_tolerance: f64,
    ) -> Result<Self, SurfacingDesignError> {
        let resolved_target = self.resolve_qualified(target);
        let params = MatchSurfaceParams {
            id: Some(resolved_target.clone()),
            target_face: Some(target_face),
            reference_id: None,
            reference_face: Some(reference_face),
            target_surface: None,
            target_side,
            reference: None,
            order,
            preserve_opposite,
            c0_tolerance: Some(c0_tolerance),
            name: None,
        };
        params
            .validate()
            .map_err(|msg| SurfacingDesignError::new(id, "match_surface", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| SurfacingDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, MATCH_SURFACE, val, Some(resolved_target))
            .map_err(|e| SurfacingDesignError::new(id, "id", e.to_string()))
    }

    /// Match a specific boundary `target_side` of a NURBS face on an existing body feature against
    /// an adjacent reference face (`doc.match_surface`).
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub fn match_face_side(
        self,
        id: &str,
        target: &str,
        target_face: u64,
        target_side: SurfaceBoundarySide,
        reference_face: u64,
        order: SurfaceContinuityOrder,
        preserve_opposite: FairingBoundaryConstraint,
        c0_tolerance: f64,
    ) -> Self {
        self.try_match_face_side(
            id,
            target,
            target_face,
            target_side,
            reference_face,
            order,
            preserve_opposite,
            c0_tolerance,
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Match a NURBS face on an existing body feature against an adjacent reference face with
    /// explicit opposite-side constraint and C0 gap tolerance (`doc.match_surface`).
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub fn match_face_with(
        self,
        id: &str,
        target: &str,
        target_face: u64,
        reference_face: u64,
        order: SurfaceContinuityOrder,
        preserve_opposite: FairingBoundaryConstraint,
        c0_tolerance: f64,
    ) -> Self {
        self.try_match_face(
            id,
            target,
            target_face,
            reference_face,
            order,
            preserve_opposite,
            c0_tolerance,
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Match a NURBS face on an existing body feature against an adjacent reference face (`doc.match_surface`).
    #[track_caller]
    pub fn match_face(
        self,
        id: &str,
        target: &str,
        target_face: u64,
        reference_face: u64,
        order: SurfaceContinuityOrder,
    ) -> Self {
        self.try_match_face(
            id,
            target,
            target_face,
            reference_face,
            order,
            FairingBoundaryConstraint::C0,
            1e-3,
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }
}

/// Evaluate a Wave 4A surfacing feature (`doc.fair_curve`, `doc.fair_surface`, `doc.match_surface`,
/// `doc.subd_to_nurbs`, `doc.nurbs_to_subd`) inside `Part::eval`.
pub(crate) fn eval_surfacing_feature(
    part: &Part,
    feature: &Feature,
    built: &BTreeMap<String, (Body, u64)>,
) -> Result<Body, crate::rules::Refusal> {
    let refuse = |reason: String| part.refusal(&feature.command, feature, reason);
    validate_record(&feature.command, &feature.params).map_err(refuse)?;
    let tol = Tolerance::default();

    match feature.command.as_str() {
        FAIR_CURVE => {
            let params: FairCurveParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| refuse(e.to_string()))?;
            let curve_spec = params.curve.as_ref().ok_or_else(|| {
                refuse("fair_curve in design eval requires inline `curve`".to_owned())
            })?;
            let curve = curve_spec.to_nurbs_curve().map_err(refuse)?;
            let mut opts = FairCurveOptions::new(params.boundary, params.delta_max);
            if let Some(w) = params.smoothing_weight {
                opts.smoothing_weight = w;
            }
            let report = fair_curve(&curve, &opts).map_err(|e| refuse(e.to_string()))?;
            curve_to_wire_body(&report.curve, tol).map_err(|e| refuse(e.to_string()))
        }
        FAIR_SURFACE => {
            let params: FairSurfaceParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| refuse(e.to_string()))?;
            let mut opts = FairSurfaceOptions::new(params.boundary, params.delta_max);
            if let Some(w) = params.smoothing_weight {
                opts.smoothing_weight = w;
            }
            if let Some(surf_spec) = &params.surface {
                let surf = surf_spec.to_nurbs_surface().map_err(refuse)?;
                let report = fair_surface(&surf, &opts).map_err(|e| refuse(e.to_string()))?;
                sheet_body_from_surfaces(&[report.surface], tol).map_err(refuse)
            } else {
                let target_id = params
                    .id
                    .as_deref()
                    .ok_or_else(|| refuse("fair_surface missing target id".to_owned()))?;
                let target = part.built_body(built, feature, target_id)?;
                let face_sel = params.face.unwrap_or(0);
                let (updated, _) =
                    fair_body_face(target, face_sel, &opts).map_err(|e| refuse(e.to_string()))?;
                Ok(updated)
            }
        }
        MATCH_SURFACE => {
            let params: MatchSurfaceParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| refuse(e.to_string()))?;
            let c0_tol = params.c0_tolerance.unwrap_or(1e-3);
            if let Some(target_spec) = &params.target_surface {
                let target_surf = target_spec.to_nurbs_surface().map_err(refuse)?;
                let side = params.target_side.ok_or_else(|| {
                    refuse("match_surface inline mode requires target_side".to_owned())
                })?;
                let ref_spec = params.reference.as_ref().ok_or_else(|| {
                    refuse("match_surface inline mode requires reference".to_owned())
                })?;
                let reference = convert_match_reference(ref_spec).map_err(refuse)?;
                let res = match_surface_continuity(
                    &target_surf,
                    &MatchSurfaceRequest {
                        target_side: side,
                        reference,
                        order: params.order,
                        preserve_opposite: params.preserve_opposite,
                        c0_tolerance: c0_tol,
                    },
                )
                .map_err(|e| refuse(e.to_string()))?;
                sheet_body_from_surfaces(&[res.surface], tol).map_err(refuse)
            } else {
                let target_id = params
                    .id
                    .as_deref()
                    .ok_or_else(|| refuse("match_surface missing target id".to_owned()))?;
                let target_body = part.built_body(built, feature, target_id)?;
                let ref_body = match params.reference_id.as_deref() {
                    Some(rid) => Some(part.built_body(built, feature, rid)?),
                    None => None,
                };
                let inline_ref = match &params.reference {
                    Some(spec) => Some(convert_match_reference(spec).map_err(refuse)?),
                    None => None,
                };
                let target_face = params
                    .target_face
                    .ok_or_else(|| refuse("match_surface missing target_face".to_owned()))?;
                let (updated, _) = match_body_faces(
                    target_body,
                    target_face,
                    ref_body,
                    params.reference_face,
                    params.target_side,
                    inline_ref,
                    params.order,
                    params.preserve_opposite,
                    c0_tol,
                )
                .map_err(|e| refuse(e.to_string()))?;
                Ok(updated)
            }
        }
        SUBD_TO_NURBS => {
            let params: SubdToNurbsParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| refuse(e.to_string()))?;
            let cage = params.cage.to_subd_cage().map_err(refuse)?;
            let rep = subd_to_nurbs_body(
                &cage,
                SubdToNurbsOptions {
                    subdivision_levels: params.subdivision_levels,
                },
                tol,
            )
            .map_err(|e| refuse(e.to_string()))?;
            Ok(rep.body)
        }
        NURBS_TO_SUBD => {
            let params: NurbsToSubdParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| refuse(e.to_string()))?;
            let target = part.built_body(built, feature, &params.id)?;
            let rep = nurbs_to_subd_cage(target).map_err(|e| refuse(e.to_string()))?;
            subd_cage_to_wire_body(&rep.cage, tol).map_err(|e| refuse(e.to_string()))
        }
        other => Err(refuse(format!("unexpected surfacing command `{other}`"))),
    }
}

fn convert_match_reference(spec: &MatchReferenceSpec) -> Result<MatchReference, String> {
    match spec {
        MatchReferenceSpec::Nurbs { surface, side } => Ok(MatchReference::Nurbs {
            surface: surface.to_nurbs_surface()?,
            side: *side,
        }),
        MatchReferenceSpec::Analytic { surface } => {
            Ok(MatchReference::Analytic(surface.to_surface_def()?))
        }
    }
}
