//! Typed command payloads for Wave 4A Class-A variational fairing, G1/G2/G3 surface continuity
//! matching, and Catmull-Clark Sub-D <-> NURBS conversion:
//! - `doc.fair_curve`
//! - `doc.fair_surface`
//! - `doc.match_surface`
//! - `doc.subd_to_nurbs`
//! - `doc.nurbs_to_subd`
//! - `observe.surface_continuity`

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::direct::{NurbsCurveSpec, NurbsSurfaceSpec};
use super::validation::{validate_finite_vec3, validate_nonzero_vec3, validate_optional_name};
use crate::subd::{
    FairingBoundaryConstraint, SubdCage, SurfaceBoundarySide, SurfaceContinuityOrder,
};
use crate::{Point3, SurfaceDef};

/// One creased edge specification in a [`SubdCageSpec`].
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SubdCreaseSpec {
    /// Endpoint vertex indices `[a, b]` of the creased cage edge.
    pub edge: [usize; 2],
    /// Sharpness weight in `[0.0, 1.0]` (`0.0` smooth, `1.0` sharp).
    pub weight: f64,
}

/// Command-schema representation of a Catmull-Clark quad [`SubdCage`].
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SubdCageSpec {
    /// Indexed 3D control vertex positions `[x, y, z]`.
    pub vertices: Vec<[f64; 3]>,
    /// Oriented quad face vertex index quadruples `[v0, v1, v2, v3]`.
    pub quads: Vec<[usize; 4]>,
    /// Optional edge crease sharpness weights in `[0.0, 1.0]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creases: Vec<SubdCreaseSpec>,
}

impl SubdCageSpec {
    /// Validate and convert into a [`SubdCage`].
    pub fn to_subd_cage(&self) -> Result<SubdCage, String> {
        let vertices = self
            .vertices
            .iter()
            .map(|[x, y, z]| Point3::new(*x, *y, *z))
            .collect();
        let mut creases = BTreeMap::new();
        for c in &self.creases {
            if c.edge[0] == c.edge[1]
                || c.edge[0] >= self.vertices.len()
                || c.edge[1] >= self.vertices.len()
            {
                return Err(format!(
                    "Sub-D crease edge ({}, {}) references an invalid vertex (vertex count {})",
                    c.edge[0],
                    c.edge[1],
                    self.vertices.len()
                ));
            }
            let key = SubdCage::canonical_edge(c.edge[0], c.edge[1]);
            creases.insert(key, c.weight);
        }
        SubdCage::with_creases(vertices, self.quads.clone(), creases).map_err(|e| e.to_string())
    }

    /// Construct from a [`SubdCage`].
    pub fn from_subd_cage(cage: &SubdCage) -> Self {
        Self {
            vertices: cage.vertices.iter().map(|p| [p.x, p.y, p.z]).collect(),
            quads: cage.quads.clone(),
            creases: cage
                .creases
                .iter()
                .map(|(&(a, b), &weight)| SubdCreaseSpec {
                    edge: [a, b],
                    weight,
                })
                .collect(),
        }
    }
}

/// Analytic reference surface accepted by `doc.match_surface` and `observe.surface_continuity`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AnalyticMatchSurfaceSpec {
    /// A plane through `origin` with non-zero `normal`.
    Plane { origin: [f64; 3], normal: [f64; 3] },
    /// A cylinder about `axis` through `origin` with positive `radius`.
    Cylinder {
        origin: [f64; 3],
        axis: [f64; 3],
        radius: f64,
    },
    /// A cone with apex at `apex`, about `axis`, with non-zero `slope`.
    Cone {
        apex: [f64; 3],
        axis: [f64; 3],
        slope: f64,
    },
    /// A sphere of positive `radius` about `centre`.
    Sphere { centre: [f64; 3], radius: f64 },
    /// A torus about `axis` through `centre` with positive `major_radius` and `minor_radius`.
    Torus {
        centre: [f64; 3],
        axis: [f64; 3],
        major_radius: f64,
        minor_radius: f64,
    },
}

impl AnalyticMatchSurfaceSpec {
    /// Validate and convert into a [`SurfaceDef`].
    pub fn to_surface_def(&self) -> Result<SurfaceDef, String> {
        match self {
            Self::Plane { origin, normal } => {
                validate_finite_vec3("analytic plane origin", *origin)?;
                let n = validate_nonzero_vec3("analytic plane normal", *normal)?;
                Ok(SurfaceDef::plane(
                    Point3::new(origin[0], origin[1], origin[2]),
                    n,
                ))
            }
            Self::Cylinder {
                origin,
                axis,
                radius,
            } => {
                validate_finite_vec3("analytic cylinder origin", *origin)?;
                let ax = validate_nonzero_vec3("analytic cylinder axis", *axis)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "analytic cylinder `radius` is {radius}; expected finite positive value"
                    ));
                }
                Ok(SurfaceDef::cylinder(
                    Point3::new(origin[0], origin[1], origin[2]),
                    ax,
                    *radius,
                ))
            }
            Self::Cone { apex, axis, slope } => {
                validate_finite_vec3("analytic cone apex", *apex)?;
                let ax = validate_nonzero_vec3("analytic cone axis", *axis)?;
                if !slope.is_finite() || slope.abs() <= 1e-12 {
                    return Err(format!(
                        "analytic cone `slope` is {slope}; expected finite non-zero value"
                    ));
                }
                Ok(SurfaceDef::cone(
                    Point3::new(apex[0], apex[1], apex[2]),
                    ax,
                    *slope,
                ))
            }
            Self::Sphere { centre, radius } => {
                validate_finite_vec3("analytic sphere centre", *centre)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "analytic sphere `radius` is {radius}; expected finite positive value"
                    ));
                }
                Ok(SurfaceDef::sphere(
                    Point3::new(centre[0], centre[1], centre[2]),
                    *radius,
                ))
            }
            Self::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            } => {
                validate_finite_vec3("analytic torus centre", *centre)?;
                let ax = validate_nonzero_vec3("analytic torus axis", *axis)?;
                if !major_radius.is_finite() || *major_radius <= 0.0 {
                    return Err(format!(
                        "analytic torus `major_radius` is {major_radius}; expected finite positive value"
                    ));
                }
                if !minor_radius.is_finite() || *minor_radius <= 0.0 {
                    return Err(format!(
                        "analytic torus `minor_radius` is {minor_radius}; expected finite positive value"
                    ));
                }
                Ok(SurfaceDef::torus(
                    Point3::new(centre[0], centre[1], centre[2]),
                    ax,
                    *major_radius,
                    *minor_radius,
                ))
            }
        }
    }

    /// Construct from an analytic [`SurfaceDef`].
    pub fn from_surface_def(surface: &SurfaceDef) -> Result<Self, String> {
        match surface {
            SurfaceDef::Plane { origin, normal } => Ok(Self::Plane {
                origin: [origin.x, origin.y, origin.z],
                normal: [normal.x, normal.y, normal.z],
            }),
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => Ok(Self::Cylinder {
                origin: [origin.x, origin.y, origin.z],
                axis: [axis.x, axis.y, axis.z],
                radius: *radius,
            }),
            SurfaceDef::Cone { apex, axis, slope } => Ok(Self::Cone {
                apex: [apex.x, apex.y, apex.z],
                axis: [axis.x, axis.y, axis.z],
                slope: *slope,
            }),
            SurfaceDef::Sphere { centre, radius } => Ok(Self::Sphere {
                centre: [centre.x, centre.y, centre.z],
                radius: *radius,
            }),
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            } => Ok(Self::Torus {
                centre: [centre.x, centre.y, centre.z],
                axis: [axis.x, axis.y, axis.z],
                major_radius: *major_radius,
                minor_radius: *minor_radius,
            }),
            _ => Err(
                "analytic match reference requires Plane, Cylinder, Cone, Sphere, or Torus"
                    .to_owned(),
            ),
        }
    }
}

/// Inline reference surface for `doc.match_surface` and `observe.surface_continuity`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MatchReferenceSpec {
    /// Another NURBS surface matched along `side`.
    Nurbs {
        surface: NurbsSurfaceSpec,
        side: SurfaceBoundarySide,
    },
    /// An analytic carrier surface (`plane`, `cylinder`, `cone`, `sphere`, or `torus`).
    Analytic { surface: AnalyticMatchSurfaceSpec },
}

impl MatchReferenceSpec {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Nurbs { surface, .. } => surface.to_nurbs_surface().map(|_| ()),
            Self::Analytic { surface } => surface.to_surface_def().map(|_| ()),
        }
    }
}

/// Variational NURBS curve fairing (`doc.fair_curve`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FairCurveParams {
    /// Inline NURBS curve to fair into a wire body feature (mutually exclusive with `id`/`edge`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<NurbsCurveSpec>,
    /// Existing body feature ID containing a NURBS edge to fair in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Target edge entity ID (`EntityId::value()`) or 0-based edge index when `id` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<u64>,
    /// Boundary continuity lock (`free`, `c0`, `g1`, or `g2`).
    #[serde(default)]
    pub boundary: FairingBoundaryConstraint,
    /// Strict maximum point-wise Euclidean deviation bound in model units (`> 0.0`).
    pub delta_max: f64,
    /// Optional fidelity damping weight (`>= 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing_weight: Option<f64>,
    /// Optional feature name for inline fairing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl FairCurveParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_optional_name("fair_curve", self.name.as_deref())?;
        validate_delta_max("fair_curve", self.delta_max)?;
        validate_smoothing_weight("fair_curve", self.smoothing_weight)?;
        match (&self.curve, &self.id) {
            (Some(spec), None) => {
                if self.edge.is_some() {
                    return Err("fair_curve cannot combine inline `curve` with `edge`".to_owned());
                }
                let curve = spec.to_nurbs_curve()?;
                if curve.degree < 2 {
                    return Err("fair_curve requires a NURBS curve of degree at least 2".to_owned());
                }
                if curve.control.len() < self.boundary.min_control_points() {
                    return Err(format!(
                        "fair_curve `{}` boundary lock requires at least {} control points (got {})",
                        self.boundary.as_str(),
                        self.boundary.min_control_points(),
                        curve.control.len()
                    ));
                }
                Ok(())
            }
            (None, Some(id)) => {
                if id.trim().is_empty() {
                    return Err("fair_curve `id` must not be empty".to_owned());
                }
                Ok(())
            }
            (Some(_), Some(_)) => Err(
                "fair_curve accepts either inline `curve` or target feature `id`, not both"
                    .to_owned(),
            ),
            (None, None) => {
                Err("fair_curve requires either inline `curve` or target feature `id`".to_owned())
            }
        }
    }
}

/// Variational NURBS surface thin-plate fairing (`doc.fair_surface`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FairSurfaceParams {
    /// Inline NURBS surface to fair into a sheet body feature (mutually exclusive with `id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<NurbsSurfaceSpec>,
    /// Existing body feature ID containing a NURBS face to fair in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Target face entity ID (`EntityId::value()`) or 0-based face index when `id` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<u64>,
    /// Boundary continuity lock (`free`, `c0`, `g1`, or `g2`).
    #[serde(default)]
    pub boundary: FairingBoundaryConstraint,
    /// Strict maximum point-wise Euclidean deviation bound in model units (`> 0.0`).
    pub delta_max: f64,
    /// Optional fidelity damping weight (`>= 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing_weight: Option<f64>,
    /// Optional feature name for inline fairing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl FairSurfaceParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_optional_name("fair_surface", self.name.as_deref())?;
        validate_delta_max("fair_surface", self.delta_max)?;
        validate_smoothing_weight("fair_surface", self.smoothing_weight)?;
        match (&self.surface, &self.id) {
            (Some(spec), None) => {
                if self.face.is_some() {
                    return Err(
                        "fair_surface cannot combine inline `surface` with `face`".to_owned()
                    );
                }
                let surf = spec.to_nurbs_surface()?;
                if surf.degree_u < 2 && surf.degree_v < 2 {
                    return Err(
                        "fair_surface requires a NURBS surface with degree at least 2 in u or v"
                            .to_owned(),
                    );
                }
                let min_cp = self.boundary.min_control_points();
                if surf.control.len() < min_cp || surf.control[0].len() < min_cp {
                    return Err(format!(
                        "fair_surface `{}` boundary lock requires at least {min_cp}x{min_cp} control points (got {}x{})",
                        self.boundary.as_str(),
                        surf.control.len(),
                        surf.control[0].len()
                    ));
                }
                Ok(())
            }
            (None, Some(id)) => {
                if id.trim().is_empty() {
                    return Err("fair_surface `id` must not be empty".to_owned());
                }
                Ok(())
            }
            (Some(_), Some(_)) => Err(
                "fair_surface accepts either inline `surface` or target feature `id`, not both"
                    .to_owned(),
            ),
            (None, None) => Err(
                "fair_surface requires either inline `surface` or target feature `id`".to_owned(),
            ),
        }
    }
}

/// G1/G2/G3 surface continuity matching (`doc.match_surface`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MatchSurfaceParams {
    /// Existing target body feature ID whose NURBS face is adjusted in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Target NURBS face entity ID (`EntityId::value()`) or 0-based face index on `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_face: Option<u64>,
    /// Optional reference body feature ID (defaults to `id` when matching faces within one body).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_id: Option<String>,
    /// Reference face entity ID (`EntityId::value()`) or 0-based face index on `reference_id`/`id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_face: Option<u64>,
    /// Inline target NURBS surface to match into a new sheet body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_surface: Option<NurbsSurfaceSpec>,
    /// Target boundary side to match (required for inline `target_surface`; auto-detected for adjacent faces if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_side: Option<SurfaceBoundarySide>,
    /// Inline reference surface (analytic or NURBS) when matching `target_surface` inline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<MatchReferenceSpec>,
    /// Desired boundary continuity order (`g1`, `g2`, or `g3`).
    #[serde(default)]
    pub order: SurfaceContinuityOrder,
    /// Continuity constraint preserved on the opposite side of the target surface (`free`, `c0`, `g1`, or `g2`).
    #[serde(default)]
    pub preserve_opposite: FairingBoundaryConstraint,
    /// Optional maximum allowed C0 positional gap along the seam (`> 0.0`, default `1e-3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c0_tolerance: Option<f64>,
    /// Optional feature name for inline matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl MatchSurfaceParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_optional_name("match_surface", self.name.as_deref())?;
        if let Some(tol) = self.c0_tolerance
            && (!tol.is_finite() || tol <= 0.0)
        {
            return Err(format!(
                "match_surface `c0_tolerance` is {tol}; expected finite positive value"
            ));
        }
        match (&self.target_surface, &self.id) {
            (Some(target), None) => {
                target.to_nurbs_surface()?;
                if self.target_side.is_none() {
                    return Err(
                        "match_surface inline mode requires `target_side` (`low_u`, `high_u`, `low_v`, or `high_v`)"
                            .to_owned(),
                    );
                }
                let reference = self.reference.as_ref().ok_or_else(|| {
                    "match_surface inline mode requires `reference` surface".to_owned()
                })?;
                reference.validate()?;
                Ok(())
            }
            (None, Some(id)) => {
                if id.trim().is_empty() {
                    return Err("match_surface `id` must not be empty".to_owned());
                }
                if self.target_face.is_none() {
                    return Err("match_surface body mode requires `target_face`".to_owned());
                }
                if self.reference_face.is_none() && self.reference.is_none() {
                    return Err(
                        "match_surface body mode requires `reference_face` or inline `reference`"
                            .to_owned(),
                    );
                }
                if let Some(ref_spec) = &self.reference {
                    ref_spec.validate()?;
                }
                Ok(())
            }
            (Some(_), Some(_)) => Err(
                "match_surface accepts either inline `target_surface` or target feature `id`, not both"
                    .to_owned(),
            ),
            (None, None) => Err(
                "match_surface requires either inline `target_surface` or target feature `id`"
                    .to_owned(),
            ),
        }
    }
}

/// Convert a Catmull-Clark quad [`SubdCage`] into a watertight validated NURBS B-Rep body
/// (`doc.subd_to_nurbs`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SubdToNurbsParams {
    /// Quad control cage with optional crease weights.
    pub cage: SubdCageSpec,
    /// Optional explicit Catmull-Clark refinement levels (`0..=3`); defaults to adaptive (`0` for
    /// all-regular cages, `1` when extraordinary vertices are present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdivision_levels: Option<usize>,
    /// Optional name for the resulting B-Rep body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl SubdToNurbsParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_optional_name("subd_to_nurbs", self.name.as_deref())?;
        if let Some(levels) = self.subdivision_levels
            && levels > 3
        {
            return Err(format!(
                "subd_to_nurbs `subdivision_levels` is {levels}; maximum supported is 3"
            ));
        }
        self.cage.to_subd_cage().map(|_| ())
    }
}

/// Extract a conforming quad [`SubdCage`] from a NURBS or quad-patch B-Rep body (`doc.nurbs_to_subd`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NurbsToSubdParams {
    /// Existing B-Rep body feature ID to extract a quad Sub-D control cage from.
    pub id: String,
    /// Optional name for the extracted Sub-D cage feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl NurbsToSubdParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_optional_name("nurbs_to_subd", self.name.as_deref())?;
        if self.id.trim().is_empty() {
            return Err("nurbs_to_subd `id` must not be empty".to_owned());
        }
        Ok(())
    }
}

/// Read-only G0/G1/G2/G3 continuity diagnostic query (`observe.surface_continuity`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ObserveSurfaceContinuityParams {
    /// Target body feature ID (when inspecting faces in the live session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// First face entity ID or 0-based index on `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_a: Option<u64>,
    /// Optional second body feature ID (defaults to `id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_id: Option<String>,
    /// Second face entity ID or 0-based index on `reference_id`/`id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_b: Option<u64>,
    /// Inline NURBS surface `A` (mutually exclusive with `id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_a: Option<NurbsSurfaceSpec>,
    /// Boundary side of inline `surface_a` to evaluate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_a: Option<SurfaceBoundarySide>,
    /// Inline reference surface `B` when inspecting inline `surface_a` or body `face_a`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<MatchReferenceSpec>,
    /// Optional number of boundary sample stations (`2..=256`, default `17`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samples: Option<usize>,
}

impl ObserveSurfaceContinuityParams {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(samples) = self.samples
            && !(2..=256).contains(&samples)
        {
            return Err(format!(
                "observe.surface_continuity `samples` is {samples}; expected value in 2..=256"
            ));
        }
        match (&self.surface_a, &self.id) {
            (Some(surf_a), None) => {
                surf_a.to_nurbs_surface()?;
                if self.side_a.is_none() {
                    return Err(
                        "observe.surface_continuity inline mode requires `side_a`".to_owned()
                    );
                }
                let reference = self.reference.as_ref().ok_or_else(|| {
                    "observe.surface_continuity inline mode requires `reference`".to_owned()
                })?;
                reference.validate()?;
                Ok(())
            }
            (None, Some(id)) => {
                if id.trim().is_empty() {
                    return Err("observe.surface_continuity `id` must not be empty".to_owned());
                }
                if self.face_a.is_none() {
                    return Err("observe.surface_continuity body mode requires `face_a`".to_owned());
                }
                match (&self.face_b, &self.reference) {
                    (Some(_), Some(_)) => Err(
                        "observe.surface_continuity body mode accepts either `face_b` or inline `reference`, not both"
                            .to_owned(),
                    ),
                    (None, None) => Err(
                        "observe.surface_continuity body mode requires either `face_b` or inline `reference`"
                            .to_owned(),
                    ),
                    (Some(_), None) => {
                        if let Some(ref ref_id) = self.reference_id
                            && ref_id.trim().is_empty()
                        {
                            return Err(
                                "observe.surface_continuity `reference_id` must not be empty"
                                    .to_owned(),
                            );
                        }
                        Ok(())
                    }
                    (None, Some(reference)) => {
                        if self.reference_id.is_some() {
                            return Err(
                                "observe.surface_continuity accepts either `reference_id` or inline `reference`, not both"
                                    .to_owned(),
                            );
                        }
                        reference.validate()
                    }
                }
            }
            (Some(_), Some(_)) => Err(
                "observe.surface_continuity accepts either `id` or inline `surface_a`, not both"
                    .to_owned(),
            ),
            (None, None) => Err(
                "observe.surface_continuity requires either `id` or inline `surface_a`".to_owned(),
            ),
        }
    }
}

fn validate_delta_max(op: &str, delta_max: f64) -> Result<(), String> {
    if !delta_max.is_finite() || delta_max <= 0.0 {
        return Err(format!(
            "{op} `delta_max` is {delta_max}; expected a finite positive deviation bound"
        ));
    }
    Ok(())
}

fn validate_smoothing_weight(op: &str, weight: Option<f64>) -> Result<(), String> {
    if let Some(w) = weight
        && (!w.is_finite() || w < 0.0)
    {
        return Err(format!(
            "{op} `smoothing_weight` is {w}; expected finite non-negative value"
        ));
    }
    Ok(())
}
