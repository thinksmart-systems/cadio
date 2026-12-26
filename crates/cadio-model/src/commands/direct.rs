//! Extrude-to-limit, tritangent fillet, direct face edits, defeaturing, healing, NURBS surfacing, and cellular partition parameters.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::validation::{validate_finite_vec3, validate_nonzero_vec3};
use super::{PlaneRef, ProfileArc, is_false, is_zero_f64};
use crate::nurbs::{NurbsCurve, NurbsSurface};
use crate::{Point3, Sense, SurfaceDef};

/// Termination rule for a limit-based extrusion (`doc.extrude_to_limit`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    /// Extrude to a fixed distance from the profile plane (`offset`).
    #[default]
    Offset,
    /// Extrude until intersecting the target body's next surface along the axis (`next`).
    Next,
    /// Extrude through the entire target body along the axis (`through_all`).
    ThroughAll,
    /// Extrude to the farthest surface intersection on the target body (`last`).
    Last,
    /// Extrude until a named target body (`until_geometry`).
    UntilGeometry,
}

/// Extrude a 2D profile or inline contour with solid or thin-wall cross-section to a geometric limit (`doc.extrude_to_limit`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExtrudeToLimitParams {
    /// Existing profile/sketch feature ID to extrude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Inline 2D closed loop points `[x, y]` in the section plane's coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 2]>>,
    /// Inline circular arcs along the profile loop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<ProfileArc>,
    /// Inline interior hole loops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Plane reference (`xy`, `xz`, `yz`, a datum plane name, or explicit `{ origin, normal }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<PlaneRef>,
    /// Signed offset along the profile plane's normal (`0.0` by default).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "At", range(min = -500.0, max = 500.0))]
    pub at: f64,
    /// Termination rule (`offset`, `next`, `through_all`, `last`, or `until_geometry`).
    #[serde(default)]
    pub limit: LimitKind,
    /// Distance along the primary extrusion axis (`> 0.0` when `limit == offset`).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Offset", range(min = 0.0, max = 500.0))]
    pub offset: f64,
    /// Distance extruded in the opposite normal direction (`>= 0.0`).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Below", range(min = 0.0, max = 500.0))]
    pub below: f64,
    /// Extrude in the opposite normal direction (`-plane.normal`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub reversed: bool,
    /// Thin-wall thickness (`> 0.0` produces a hollow thin-wall profile; `0.0` extrudes a solid).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Thickness", range(min = 0.0, max = 100.0))]
    pub thickness: f64,
    /// Target body feature ID required for `next`, `through_all`, `last`, and `until_geometry`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional unit for explicit dimensions (`plane.origin`, `at`, `offset`, `below`, `thickness`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A constant-radius fillet tangent to two side faces while removing an intermediate face (`doc.fillet_tritangent`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FilletTritangentParams {
    /// Target body or feature identity.
    pub id: String,
    /// First bounding face entity ID or 0-based face index.
    pub face_a: u64,
    /// Second bounding face entity ID or 0-based face index.
    pub face_b: u64,
    /// Intermediate face entity ID or 0-based face index to remove and replace with the fillet.
    pub face_c_remove: u64,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A constant-radius rolling-ball fillet between two faces (`doc.fillet_face_to_face`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FilletFaceToFaceParams {
    /// Target body or feature identity.
    pub id: String,
    /// First support face entity ID or 0-based face index.
    pub face_a: u64,
    /// Second support face entity ID or 0-based face index.
    pub face_b: u64,
    /// Strict rolling-ball fillet radius (`> 0.0`).
    #[schemars(title = "Radius", range(min = 0.01, max = 100.0))]
    pub radius: f64,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Per-edge radius and setback specification for `doc.fillet_vertex_setback`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VertexEdgeSetbackParam {
    /// Incident edge entity ID (`EntityId::value()`) or 0-based edge index.
    pub edge: u64,
    /// Rolling-ball fillet radius along this edge (`> 0.0`).
    pub radius: f64,
    /// Setback distance from the vertex along this edge (`> radius`).
    pub setback: f64,
}

/// A mixed-valence `N >= 3` vertex setback corner blend (`doc.fillet_vertex_setback`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FilletVertexSetbackParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target vertex entity ID (`EntityId::value()`) or 0-based vertex index.
    pub vertex: u64,
    /// Uniform fillet radius (`> 0.0`, used when `edge_setbacks` is empty).
    #[serde(default)]
    #[schemars(title = "Radius", range(min = 0.0, max = 100.0))]
    pub radius: f64,
    /// Uniform setback distance from the vertex (`> radius`, used when `edge_setbacks` is empty).
    #[serde(default)]
    #[schemars(title = "Setback", range(min = 0.0, max = 200.0))]
    pub setback: f64,
    /// Optional per-edge radii and setbacks (overrides uniform `radius`/`setback` when non-empty).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edge_setbacks: Vec<VertexEdgeSetbackParam>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Selected faces pushed or pulled along their outward surface normals (`doc.offset_faces`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OffsetFacesParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity IDs or 0-based face indices on the body.
    pub faces: Vec<u64>,
    /// Signed offset distance along each face's outward normal.
    pub distance: f64,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Selected faces rigidly translated in 3D (`doc.move_faces`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MoveFacesParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity IDs or 0-based face indices on the body.
    pub faces: Vec<u64>,
    /// Rigid translation vector `[dx, dy, dz]` in the document's unit.
    pub translation: [f64; 3],
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Analytic carrier surface supported by `doc.replace_face`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReplaceSurface {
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
}

impl Default for ReplaceSurface {
    fn default() -> Self {
        Self::Plane {
            origin: [0.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        }
    }
}

impl ReplaceSurface {
    /// Validate and convert this replacement surface specification into a [`SurfaceDef`].
    pub fn to_surface_def(&self) -> Result<SurfaceDef, String> {
        match self {
            ReplaceSurface::Plane { origin, normal } => {
                validate_finite_vec3("replace_face plane origin", *origin)?;
                let normal_vec = validate_nonzero_vec3("replace_face plane normal", *normal)?;
                Ok(SurfaceDef::plane(
                    Point3::new(origin[0], origin[1], origin[2]),
                    normal_vec,
                ))
            }
            ReplaceSurface::Cylinder {
                origin,
                axis,
                radius,
            } => {
                validate_finite_vec3("replace_face cylinder origin", *origin)?;
                let axis_vec = validate_nonzero_vec3("replace_face cylinder axis", *axis)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "`radius` is {radius}; replace_face cylinder radius must be finite and positive"
                    ));
                }
                Ok(SurfaceDef::cylinder(
                    Point3::new(origin[0], origin[1], origin[2]),
                    axis_vec,
                    *radius,
                ))
            }
            ReplaceSurface::Cone { apex, axis, slope } => {
                validate_finite_vec3("replace_face cone apex", *apex)?;
                let axis_vec = validate_nonzero_vec3("replace_face cone axis", *axis)?;
                if !slope.is_finite() || slope.abs() <= 1e-12 {
                    return Err(format!(
                        "`slope` is {slope}; replace_face cone slope must be finite and non-zero"
                    ));
                }
                Ok(SurfaceDef::cone(
                    Point3::new(apex[0], apex[1], apex[2]),
                    axis_vec,
                    *slope,
                ))
            }
            ReplaceSurface::Sphere { centre, radius } => {
                validate_finite_vec3("replace_face sphere centre", *centre)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "`radius` is {radius}; replace_face sphere radius must be finite and positive"
                    ));
                }
                Ok(SurfaceDef::sphere(
                    Point3::new(centre[0], centre[1], centre[2]),
                    *radius,
                ))
            }
        }
    }

    /// Convert an analytic [`SurfaceDef`] into a [`ReplaceSurface`].
    pub fn from_surface_def(surface: &SurfaceDef) -> Result<Self, String> {
        match surface {
            SurfaceDef::Plane { origin, normal } => Ok(ReplaceSurface::Plane {
                origin: [origin.x, origin.y, origin.z],
                normal: [normal.x, normal.y, normal.z],
            }),
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => Ok(ReplaceSurface::Cylinder {
                origin: [origin.x, origin.y, origin.z],
                axis: [axis.x, axis.y, axis.z],
                radius: *radius,
            }),
            SurfaceDef::Cone { apex, axis, slope } => Ok(ReplaceSurface::Cone {
                apex: [apex.x, apex.y, apex.z],
                axis: [axis.x, axis.y, axis.z],
                slope: *slope,
            }),
            SurfaceDef::Sphere { centre, radius } => Ok(ReplaceSurface::Sphere {
                centre: [centre.x, centre.y, centre.z],
                radius: *radius,
            }),
            _ => Err(
                "replace_face supports only analytic Plane, Cylinder, Cone, or Sphere surfaces"
                    .to_owned(),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ReplaceSense {
    Forward,
    Reversed,
}

mod sense_serde {
    use super::ReplaceSense;
    use crate::Sense;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(sense: &Sense, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let word = match sense {
            Sense::Forward => "forward",
            Sense::Reversed => "reversed",
        };
        serializer.serialize_str(word)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Sense, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Input {
            Lower(ReplaceSense),
            Compat(Sense),
        }
        match Input::deserialize(deserializer) {
            Ok(Input::Lower(ReplaceSense::Forward)) | Ok(Input::Compat(Sense::Forward)) => {
                Ok(Sense::Forward)
            }
            Ok(Input::Lower(ReplaceSense::Reversed)) | Ok(Input::Compat(Sense::Reversed)) => {
                Ok(Sense::Reversed)
            }
            Err(_) => Err(serde::de::Error::custom(
                "invalid sense; expected `forward` or `reversed`",
            )),
        }
    }
}

/// Replace a single face's carrier surface and orientation (`doc.replace_face`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReplaceFaceParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity ID or 0-based face index on the body.
    pub face: u64,
    /// Replacement analytic carrier surface (`plane`, `cylinder`, `cone`, or `sphere`).
    pub surface: ReplaceSurface,
    /// Material side orientation relative to the replacement surface normal (`forward` or `reversed`).
    #[serde(default, with = "sense_serde")]
    #[schemars(with = "ReplaceSense")]
    pub sense: Sense,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Delete selected faces and close the resulting boundary gap (`doc.delete_faces`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DeleteFacesParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity IDs or 0-based face indices on the body.
    pub faces: Vec<u64>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Feature class or explicit face selection targeted by `doc.defeature`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DefeatureMode {
    #[default]
    Holes,
    Chamfers,
    Pockets,
    Faces,
}

/// Remove recognized manufacturing features or explicit faces from a solid (`doc.defeature`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DefeatureParams {
    /// Target body or feature identity.
    pub id: String,
    /// Defeaturing mode (`holes`, `chamfers`, `pockets`, or `faces`).
    pub mode: DefeatureMode,
    /// Target face entity IDs or 0-based face indices (required non-empty when `mode == faces`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<u64>,
    /// Optional linear tolerance override (must be finite and non-negative when present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_tolerance: Option<f64>,
    /// Optional angular tolerance override in radians (must be finite and non-negative when present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angular_tolerance: Option<f64>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Default sewing tolerance for `doc.heal`.
pub fn default_sew_tolerance() -> f64 {
    1e-3
}

/// Default minimum edge length below which micro edges collapse in `doc.heal`.
pub fn default_min_edge_length() -> f64 {
    1e-6
}

fn default_true() -> bool {
    true
}

/// Explicit tolerance-bounded B-Rep topology repair (`doc.heal`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HealParams {
    /// Target body or feature identity.
    pub id: String,
    /// Maximum gap between free rims that may be sewn into a shared edge.
    #[serde(default = "default_sew_tolerance")]
    pub sew_tolerance: f64,
    /// Edges shorter than this threshold are collapsed and dropped.
    #[serde(default = "default_min_edge_length")]
    pub min_edge_length: f64,
    /// Whether missing or out-of-sync coedge pcurves are restated from 3D curves.
    #[serde(default = "default_true")]
    pub resync_pcurves: bool,
    /// Whether face orientations are reconciled against neighbors and enclosed volume.
    #[serde(default = "default_true")]
    pub fix_orientation: bool,
    /// Optional repair preset (`"default"` or `"industrial"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for HealParams {
    fn default() -> Self {
        Self {
            id: String::new(),
            sew_tolerance: default_sew_tolerance(),
            min_edge_length: default_min_edge_length(),
            resync_pcurves: true,
            fix_orientation: true,
            preset: None,
            name: None,
        }
    }
}

fn default_g1_continuity() -> String {
    "G1".to_owned()
}

/// Command-schema representation of a rational B-spline surface (`NurbsSurface`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NurbsSurfaceSpec {
    pub degree_u: usize,
    pub degree_v: usize,
    /// Control points `control[i][j]` as `[x, y, z]`.
    pub control: Vec<Vec<[f64; 3]>>,
    /// Strictly positive weights matching `control` dimensions.
    pub weights: Vec<Vec<f64>>,
    /// Knot vector along `u`.
    pub knots_u: Vec<f64>,
    /// Knot vector along `v`.
    pub knots_v: Vec<f64>,
}

impl NurbsSurfaceSpec {
    /// Convert into a validated [`NurbsSurface`].
    pub fn to_nurbs_surface(&self) -> Result<NurbsSurface, String> {
        let control = self
            .control
            .iter()
            .map(|row| {
                row.iter()
                    .map(|[x, y, z]| Point3::new(*x, *y, *z))
                    .collect()
            })
            .collect();
        NurbsSurface::new(
            self.degree_u,
            self.degree_v,
            control,
            self.weights.clone(),
            self.knots_u.clone(),
            self.knots_v.clone(),
        )
        .map_err(|error| error.to_string())
    }

    /// Construct from an existing [`NurbsSurface`].
    pub fn from_nurbs_surface(surface: &NurbsSurface) -> Self {
        Self {
            degree_u: surface.degree_u,
            degree_v: surface.degree_v,
            control: surface
                .control
                .iter()
                .map(|row| row.iter().map(|p| [p.x, p.y, p.z]).collect())
                .collect(),
            weights: surface.weights.clone(),
            knots_u: surface.knots_u.clone(),
            knots_v: surface.knots_v.clone(),
        }
    }
}

/// Command-schema representation of a rational B-spline curve (`NurbsCurve`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NurbsCurveSpec {
    pub degree: usize,
    /// Control points as `[x, y, z]`.
    pub control: Vec<[f64; 3]>,
    /// Strictly positive weights matching `control.len()`.
    pub weights: Vec<f64>,
    /// Knot vector.
    pub knots: Vec<f64>,
}

impl NurbsCurveSpec {
    /// Convert into a validated [`NurbsCurve`].
    pub fn to_nurbs_curve(&self) -> Result<NurbsCurve, String> {
        let control = self
            .control
            .iter()
            .map(|[x, y, z]| Point3::new(*x, *y, *z))
            .collect();
        NurbsCurve::new(
            self.degree,
            control,
            self.weights.clone(),
            self.knots.clone(),
        )
        .map_err(|error| error.to_string())
    }

    /// Construct from an existing [`NurbsCurve`].
    pub fn from_nurbs_curve(curve: &NurbsCurve) -> Self {
        Self {
            degree: curve.degree,
            control: curve.control.iter().map(|p| [p.x, p.y, p.z]).collect(),
            weights: curve.weights.clone(),
            knots: curve.knots.clone(),
        }
    }
}

/// Concatenate multiple NURBS surface patches along `u` with `G1` or `G2` continuity (`doc.concatenate_surfaces`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ConcatenateSurfacesParams {
    /// Ordered NURBS surface patches to concatenate along `u`.
    pub patches: Vec<NurbsSurfaceSpec>,
    /// Continuity at every join: `"G1"` or `"G2"`.
    #[serde(default = "default_g1_continuity")]
    pub continuity: String,
    /// Optional positional tolerance (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Optional name for the resulting sheet body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Fill an N-sided boundary loop (`N >= 3`) with `G1` NURBS Coons/Gregory patches (`doc.fill_n_sided`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FillNSidedParams {
    /// Ordered boundary curves forming a closed loop (`len >= 3`).
    pub curves: Vec<NurbsCurveSpec>,
    /// Inward cross-boundary tangent vectors, one per boundary curve.
    pub tangents: Vec<[f64; 3]>,
    /// Optional positional tolerance (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Optional name for the resulting sheet body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Which cells to retain from a cellular partition (`doc.partition`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PartitionKeepMode {
    /// Keep all solid volume cells (default).
    #[default]
    AllVolumes,
    /// Keep only solid volume cells (excluding sheets and wires).
    OnlyVolumes,
    /// Keep sheet cells.
    Sheets,
    /// Keep wire cells.
    Wires,
    /// Keep cells originating from the given input body indices.
    KeepOrigins { indices: Vec<usize> },
    /// Exclude cells originating from the given input body indices.
    ExcludeOrigins { indices: Vec<usize> },
}

/// Parameters for `doc.partition`: cellular decomposition and selective cell retention.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PartitionParams {
    /// Feature IDs of the bodies to partition (at least one, non-empty, unique).
    pub bodies: Vec<String>,
    /// Cell retention rule.
    #[serde(default)]
    pub keep: PartitionKeepMode,
    /// Optional fuzzy tolerance passed to the cellular partitioner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuzzy_tolerance: Option<f64>,
    /// When true, emit each surviving cell as a separate feature instead of merging.
    #[serde(default)]
    pub split_cells: bool,
}
