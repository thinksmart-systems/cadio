//! Typed command payloads for Constrained 3D Sketch (`doc.create_sketch_3d`,
//! `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`,
//! `observe.sketch_3d`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::features::PlaneRef;
use super::validation::{
    validate_finite_vec3, validate_optional_name, validate_plane_ref, validate_unit,
};
use crate::Point3;
use crate::sketch3d::{Axis3D, compute_arc3d_geometry};

/// Create a new named 3D sketch container (`doc.create_sketch_3d`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateSketch3DParams {
    /// Optional human-readable name for the 3D sketch feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional initial 3D points `[x, y, z]` seeded with sequential IDs `0..N`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 3]>,
    /// Optional unit for initial coordinates (`mm`, `cm`, `m`, `in`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

impl CreateSketch3DParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_optional_name("sketch_3d", self.name.as_deref())?;
        for point in &self.points {
            validate_finite_vec3("sketch_3d initial point", *point)?;
        }
        validate_unit(self.unit.as_deref())
    }
}

/// Add a 3D straight line segment (`sketch3d.add_line`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DAddLineParams {
    /// Feature ID of the target `Sketch3D`.
    pub id: String,
    /// Start point coordinates `[x, y, z]` (allocates a new point; mutually exclusive with `start_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<[f64; 3]>,
    /// End point coordinates `[x, y, z]` (allocates a new point; mutually exclusive with `end_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<[f64; 3]>,
    /// Existing start point ID in the 3D sketch (mutually exclusive with `start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_id: Option<usize>,
    /// Existing end point ID in the 3D sketch (mutually exclusive with `end`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_id: Option<usize>,
}

impl Sketch3DAddLineParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_sketch3d_id("sketch3d.add_line", &self.id)?;
        validate_endpoint_spec("sketch3d.add_line", "start", self.start, self.start_id)?;
        validate_endpoint_spec("sketch3d.add_line", "end", self.end, self.end_id)?;
        if let (Some(a), Some(b)) = (self.start_id, self.end_id)
            && a == b
        {
            return Err(format!(
                "sketch3d.add_line `start_id` and `end_id` must be distinct (got `{a}`)"
            ));
        }
        if let (Some(a), Some(b)) = (self.start, self.end) {
            let p0 = Point3::new(a[0], a[1], a[2]);
            let p1 = Point3::new(b[0], b[1], b[2]);
            if p0.distance(p1) <= 1e-12 {
                return Err(
                    "sketch3d.add_line `start` and `end` must be distinct points".to_owned(),
                );
            }
        }
        Ok(())
    }
}

/// Add a 3-point 3D circular arc (`sketch3d.add_arc`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DAddArcParams {
    /// Feature ID of the target `Sketch3D`.
    pub id: String,
    /// Start point coordinates `[x, y, z]` (mutually exclusive with `start_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<[f64; 3]>,
    /// Intermediate point coordinates `[x, y, z]` (mutually exclusive with `mid_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid: Option<[f64; 3]>,
    /// End point coordinates `[x, y, z]` (mutually exclusive with `end_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<[f64; 3]>,
    /// Existing start point ID in the 3D sketch (mutually exclusive with `start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_id: Option<usize>,
    /// Existing mid point ID in the 3D sketch (mutually exclusive with `mid`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid_id: Option<usize>,
    /// Existing end point ID in the 3D sketch (mutually exclusive with `end`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_id: Option<usize>,
}

impl Sketch3DAddArcParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_sketch3d_id("sketch3d.add_arc", &self.id)?;
        validate_endpoint_spec("sketch3d.add_arc", "start", self.start, self.start_id)?;
        validate_endpoint_spec("sketch3d.add_arc", "mid", self.mid, self.mid_id)?;
        validate_endpoint_spec("sketch3d.add_arc", "end", self.end, self.end_id)?;
        if let (Some(a), Some(b)) = (self.start_id, self.mid_id)
            && a == b
        {
            return Err("sketch3d.add_arc `start_id` and `mid_id` must be distinct".to_owned());
        }
        if let (Some(a), Some(b)) = (self.mid_id, self.end_id)
            && a == b
        {
            return Err("sketch3d.add_arc `mid_id` and `end_id` must be distinct".to_owned());
        }
        if let (Some(a), Some(b)) = (self.start_id, self.end_id)
            && a == b
        {
            return Err("sketch3d.add_arc `start_id` and `end_id` must be distinct".to_owned());
        }
        if let (Some(a), Some(m), Some(b)) = (self.start, self.mid, self.end) {
            compute_arc3d_geometry(
                Point3::new(a[0], a[1], a[2]),
                Point3::new(m[0], m[1], m[2]),
                Point3::new(b[0], b[1], b[2]),
            )
            .map_err(|err| err.to_string())?;
        }
        Ok(())
    }
}

/// Add a 3D B-spline curve (`sketch3d.add_spline`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DAddSplineParams {
    /// Feature ID of the target `Sketch3D`.
    pub id: String,
    /// Inline control point coordinates `[x, y, z]` (mutually exclusive with `point_ids`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 3]>>,
    /// Existing point IDs in order (mutually exclusive with `points`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point_ids: Option<Vec<usize>>,
    /// Optional existing point ID prepended before inline `points` to share a join vertex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_id: Option<usize>,
    /// Optional existing point ID appended after inline `points` to share a join vertex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_id: Option<usize>,
    /// Polynomial degree (defaults to `min(3, count - 1)` when omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degree: Option<usize>,
    /// Whether the spline closes periodically.
    #[serde(default)]
    pub closed: bool,
}

impl Sketch3DAddSplineParams {
    pub fn validate(&self) -> Result<(), String> {
        validate_sketch3d_id("sketch3d.add_spline", &self.id)?;
        let count = match (&self.points, &self.point_ids) {
            (Some(_), Some(_)) => {
                return Err(
                    "sketch3d.add_spline cannot specify both `points` and `point_ids`".to_owned(),
                );
            }
            (None, None) => {
                return Err(
                    "sketch3d.add_spline requires either `points` or `point_ids`".to_owned(),
                );
            }
            (Some(pts), None) => {
                for pt in pts {
                    validate_finite_vec3("sketch3d.add_spline control point", *pt)?;
                }
                pts.len()
                    + usize::from(self.start_id.is_some())
                    + usize::from(self.end_id.is_some())
            }
            (None, Some(ids)) => {
                if self.start_id.is_some() || self.end_id.is_some() {
                    return Err(
                        "sketch3d.add_spline cannot combine `point_ids` with `start_id`/`end_id`"
                            .to_owned(),
                    );
                }
                ids.len()
            }
        };
        if count < 2 {
            return Err("sketch3d.add_spline requires at least 2 control points".to_owned());
        }
        if self.closed && count < 3 {
            return Err("closed sketch3d.add_spline requires at least 3 control points".to_owned());
        }
        let degree = self.degree.unwrap_or_else(|| (count - 1).min(3));
        if degree == 0 || degree >= count {
            return Err(format!(
                "sketch3d.add_spline degree `{degree}` must be in 1..{count}"
            ));
        }
        Ok(())
    }
}

/// JSON-schema representation of one 3D sketch constraint for `sketch3d.constrain`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sketch3DConstraintSpec {
    Fixed { point: usize, target: [f64; 3] },
    Coincident { a: usize, b: usize },
    AlongAxis { line: usize, axis: Axis3D },
    Distance { a: usize, b: usize, value: f64 },
    Parallel { a: usize, b: usize },
    Perpendicular { a: usize, b: usize },
    Tangent { a: usize, b: usize, at: usize },
    EqualLength { a: usize, b: usize },
    OnPlane { point: usize, plane: PlaneRef },
    Angle { a: usize, b: usize, degrees: f64 },
}

impl Sketch3DConstraintSpec {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Sketch3DConstraintSpec::Fixed { target, .. } => {
                validate_finite_vec3("sketch3d fixed target", *target)?;
            }
            Sketch3DConstraintSpec::Coincident { a, b } => {
                if a == b {
                    return Err(format!(
                        "sketch3d coincident constraint requires two distinct point IDs, got `{a}`"
                    ));
                }
            }
            Sketch3DConstraintSpec::AlongAxis { axis, .. } => {
                axis.unit_vector().map_err(|e| e.to_string())?;
            }
            Sketch3DConstraintSpec::Distance { a, b, value } => {
                if a == b {
                    return Err(format!(
                        "sketch3d distance constraint requires two distinct point IDs, got `{a}`"
                    ));
                }
                if !value.is_finite() || *value <= 0.0 {
                    return Err(format!(
                        "sketch3d distance `value` must be finite and positive, got {value}"
                    ));
                }
            }
            Sketch3DConstraintSpec::Parallel { a, b }
            | Sketch3DConstraintSpec::Perpendicular { a, b }
            | Sketch3DConstraintSpec::EqualLength { a, b } => {
                if a == b {
                    return Err(format!(
                        "sketch3d constraint requires two distinct entity IDs, got `{a}`"
                    ));
                }
            }
            Sketch3DConstraintSpec::Tangent { a, b, .. } => {
                if a == b {
                    return Err(format!(
                        "sketch3d tangent constraint requires two distinct entity IDs, got `{a}`"
                    ));
                }
            }
            Sketch3DConstraintSpec::OnPlane { plane, .. } => {
                validate_plane_ref("sketch3d on_plane", plane)?;
            }
            Sketch3DConstraintSpec::Angle { a, b, degrees } => {
                if a == b {
                    return Err(format!(
                        "sketch3d angle constraint requires two distinct entity IDs, got `{a}`"
                    ));
                }
                if !degrees.is_finite() || *degrees <= 0.0 || *degrees >= 180.0 {
                    return Err(format!(
                        "sketch3d angle `degrees` must lie strictly inside (0, 180), got {degrees}"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Apply one or more 3D geometric constraints and solve atomically (`sketch3d.constrain`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DConstrainParams {
    /// Feature ID of the target `Sketch3D`.
    pub id: String,
    /// Single constraint to apply (may be combined with or replaced by `constraints`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint: Option<Sketch3DConstraintSpec>,
    /// Batch of constraints to apply atomically in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<Sketch3DConstraintSpec>,
}

impl Sketch3DConstrainParams {
    /// All constraints specified in this request in deterministic application order.
    pub fn all_constraints(&self) -> Vec<&Sketch3DConstraintSpec> {
        let mut out =
            Vec::with_capacity(usize::from(self.constraint.is_some()) + self.constraints.len());
        if let Some(c) = &self.constraint {
            out.push(c);
        }
        out.extend(self.constraints.iter());
        out
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_sketch3d_id("sketch3d.constrain", &self.id)?;
        let all = self.all_constraints();
        if all.is_empty() {
            return Err(
                "sketch3d.constrain requires `constraint` or a non-empty `constraints` list"
                    .to_owned(),
            );
        }
        for spec in all {
            spec.validate()?;
        }
        Ok(())
    }
}

/// Read-only inspection parameters for `observe.sketch_3d`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ObserveSketch3DParams {
    /// Optional 3D sketch feature ID (defaults to the most recently created `Sketch3D` if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl ObserveSketch3DParams {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(id) = self.id.as_deref()
            && id.trim().is_empty()
        {
            return Err("observe.sketch_3d `id` must not be empty when provided".to_owned());
        }
        Ok(())
    }
}

fn validate_sketch3d_id(cmd: &str, id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err(format!("{cmd} requires a non-empty 3D sketch feature `id`"));
    }
    Ok(())
}

fn validate_endpoint_spec(
    cmd: &str,
    field: &str,
    coords: Option<[f64; 3]>,
    point_id: Option<usize>,
) -> Result<(), String> {
    match (coords, point_id) {
        (Some(pt), None) => validate_finite_vec3(&format!("{cmd} {field}"), pt),
        (None, Some(_)) => Ok(()),
        (Some(_), Some(_)) => Err(format!(
            "{cmd} cannot specify both `{field}` and `{field}_id`"
        )),
        (None, None) => Err(format!("{cmd} requires either `{field}` or `{field}_id`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sketch3d_command_payloads_roundtrip_and_refuse_invalid() {
        let create = CreateSketch3DParams {
            name: Some("tube_path".to_owned()),
            points: vec![[0.0, 0.0, 0.0]],
            unit: Some("mm".to_owned()),
        };
        create.validate().expect("valid create");
        let back: CreateSketch3DParams =
            serde_json::from_str(&serde_json::to_string(&create).unwrap()).unwrap();
        assert_eq!(create, back);

        let bad_line = Sketch3DAddLineParams {
            id: "s1".to_owned(),
            start: Some([0.0, 0.0, 0.0]),
            end: Some([0.0, 0.0, 0.0]),
            start_id: None,
            end_id: None,
        };
        assert!(bad_line.validate().is_err());

        let bad_arc = Sketch3DAddArcParams {
            id: "s1".to_owned(),
            start: Some([0.0, 0.0, 0.0]),
            mid: Some([5.0, 0.0, 0.0]),
            end: Some([10.0, 0.0, 0.0]),
            ..Default::default()
        };
        assert!(bad_arc.validate().is_err());

        let constrain = Sketch3DConstrainParams {
            id: "s1".to_owned(),
            constraint: Some(Sketch3DConstraintSpec::AlongAxis {
                line: 0,
                axis: Axis3D::Z,
            }),
            constraints: vec![Sketch3DConstraintSpec::Distance {
                a: 0,
                b: 1,
                value: 25.0,
            }],
        };
        constrain.validate().expect("valid constrain");
        let back_c: Sketch3DConstrainParams =
            serde_json::from_str(&serde_json::to_string(&constrain).unwrap()).unwrap();
        assert_eq!(constrain, back_c);

        let bad_constrain = Sketch3DConstrainParams {
            id: "s1".to_owned(),
            constraint: Some(Sketch3DConstraintSpec::Angle {
                a: 0,
                b: 1,
                degrees: 0.0,
            }),
            constraints: Vec::new(),
        };
        assert!(bad_constrain.validate().is_err());
    }
}
