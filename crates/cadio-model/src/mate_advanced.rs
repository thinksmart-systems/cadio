//! Advanced mechanical assembly mate contracts (`Gear`, `RackAndPinion`, `CamFollower`,
//! `LimitDistance`, `LimitAngle`), planar [`CamProfile`] geometry, and validation refusals.
//!
//! All types in this module are pure neutral data contracts (`wasm32`-clean, zero `unsafe`,
//! `BTreeMap`/`BTreeSet`-only, closed JSON schemas). Geometric residuals and active-set solving
//! live in `cadio-kernel`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::geometry::Point2;
use crate::mate::{AssemblyMate, MateError, MateKind};
use crate::pcurve::NurbsCurve2;
use crate::sketch::{Profile, Segment, Turn};

/// Default contact sense (`+1.0` = external/outside contact) for [`MateKind::CamFollower`].
pub(crate) fn default_contact_sense() -> f64 {
    1.0
}

/// Serde skip helper for `#[serde(default, skip_serializing_if = "is_false")]` boolean flags.
pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

/// One directed segment of a closed 2D planar cam profile loop in the cam anchor's local
/// `(ref_axis, binormal)` plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "segment", rename_all = "snake_case", deny_unknown_fields)]
pub enum CamSegment {
    /// Straight segment from `start` to `end`.
    Line { start: [f64; 2], end: [f64; 2] },
    /// Circular arc defined by `start`, an interior `through` point, and `end`.
    Arc {
        start: [f64; 2],
        through: [f64; 2],
        end: [f64; 2],
    },
}

impl CamSegment {
    /// Starting point of this segment in 2D cam-anchor coordinates.
    pub fn start(&self) -> [f64; 2] {
        match *self {
            Self::Line { start, .. } | Self::Arc { start, .. } => start,
        }
    }

    /// Ending point of this segment in 2D cam-anchor coordinates.
    pub fn end(&self) -> [f64; 2] {
        match *self {
            Self::Line { end, .. } | Self::Arc { end, .. } => end,
        }
    }
}

/// Closed 2D planar cam profile expressed in the cam body's local anchor `(ref_axis, binormal)`
/// plane (with `normal` perpendicular to the cam plane).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "profile_kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CamProfile {
    /// Circular cam profile (supports eccentric circular cams via non-zero `center`).
    Circle {
        #[serde(default)]
        center: [f64; 2],
        radius: f64,
    },
    /// Elliptical cam profile centered at `center` with principal semi-axes and local rotation.
    Ellipse {
        #[serde(default)]
        center: [f64; 2],
        semi_major: f64,
        semi_minor: f64,
        #[serde(default)]
        rotation_deg: f64,
    },
    /// Closed piecewise line/arc contour loop.
    Profile { segments: Vec<CamSegment> },
    /// Closed planar rational B-spline (NURBS) curve loop.
    NurbsCurve {
        degree: usize,
        control: Vec<[f64; 2]>,
        weights: Vec<f64>,
        knots: Vec<f64>,
    },
}

impl CamProfile {
    /// Construct a circular cam profile (eccentric when `center != [0.0, 0.0]`).
    pub fn circle(center: [f64; 2], radius: f64) -> Self {
        Self::Circle { center, radius }
    }

    /// Construct an elliptical cam profile in the cam anchor plane.
    pub fn ellipse(center: [f64; 2], semi_major: f64, semi_minor: f64, rotation_deg: f64) -> Self {
        Self::Ellipse {
            center,
            semi_major,
            semi_minor,
            rotation_deg,
        }
    }

    /// Construct a closed piecewise line/arc cam profile.
    pub fn from_segments(segments: Vec<CamSegment>) -> Self {
        Self::Profile { segments }
    }

    /// Construct a closed planar NURBS cam profile.
    pub fn nurbs(
        degree: usize,
        control: Vec<[f64; 2]>,
        weights: Vec<f64>,
        knots: Vec<f64>,
    ) -> Self {
        Self::NurbsCurve {
            degree,
            control,
            weights,
            knots,
        }
    }

    /// Convert the outer closed loop of a [`Profile`] into a [`CamProfile`].
    pub fn from_profile(profile: &Profile) -> Result<Self, MateError> {
        let Some(outer) = profile.loops().first() else {
            return Err(invalid_param(
                "",
                "profile",
                "cam profile has no outer loop",
            ));
        };
        if let [
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                ..
            },
        ] = outer.as_slice()
            && from.distance(*to) <= 1e-9
        {
            let cam = Self::Circle {
                center: [centre.x, centre.y],
                radius: *radius,
            };
            cam.validate("")?;
            return Ok(cam);
        }
        let mut segments = Vec::with_capacity(outer.len());
        for seg in outer {
            match *seg {
                Segment::Line { from, to } => segments.push(CamSegment::Line {
                    start: [from.x, from.y],
                    end: [to.x, to.y],
                }),
                Segment::Arc {
                    centre,
                    radius,
                    from,
                    to,
                    turn,
                } => {
                    let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                    let a1 = (to.y - centre.y).atan2(to.x - centre.x);
                    let mut sweep = a1 - a0;
                    match turn {
                        Turn::Ccw => {
                            while sweep <= 0.0 {
                                sweep += std::f64::consts::TAU;
                            }
                        }
                        Turn::Cw => {
                            while sweep >= 0.0 {
                                sweep -= std::f64::consts::TAU;
                            }
                        }
                    }
                    let mid = a0 + 0.5 * sweep;
                    let through = [centre.x + radius * mid.cos(), centre.y + radius * mid.sin()];
                    segments.push(CamSegment::Arc {
                        start: [from.x, from.y],
                        through,
                        end: [to.x, to.y],
                    });
                }
            }
        }
        let cam = Self::Profile { segments };
        cam.validate("")?;
        Ok(cam)
    }

    /// Convert a closed 2D [`NurbsCurve2`] into a [`CamProfile::NurbsCurve`].
    pub fn from_nurbs(curve: &NurbsCurve2) -> Result<Self, MateError> {
        let cam = Self::NurbsCurve {
            degree: curve.degree,
            control: curve.control.iter().map(|p| [p.x, p.y]).collect(),
            weights: curve.weights.clone(),
            knots: curve.knots.clone(),
        };
        cam.validate("")?;
        Ok(cam)
    }

    /// Validate that this cam profile is finite, non-degenerate, and strictly closed.
    pub fn validate(&self, mate_id: &str) -> Result<(), MateError> {
        match self {
            Self::Circle { center, radius } => {
                check_finite_pair(mate_id, "profile.center", *center)?;
                if !radius.is_finite() {
                    return Err(invalid_param(
                        mate_id,
                        "profile.radius",
                        "cam circle radius must be finite",
                    ));
                }
                if *radius <= 0.0 {
                    return Err(invalid_param(
                        mate_id,
                        "profile.radius",
                        format!("cam circle radius must be positive, got {radius}"),
                    ));
                }
                Ok(())
            }
            Self::Ellipse {
                center,
                semi_major,
                semi_minor,
                rotation_deg,
            } => {
                check_finite_pair(mate_id, "profile.center", *center)?;
                if !semi_major.is_finite() || *semi_major <= 0.0 {
                    return Err(invalid_param(
                        mate_id,
                        "profile.semi_major",
                        format!("cam ellipse semi_major must be positive, got {semi_major}"),
                    ));
                }
                if !semi_minor.is_finite() || *semi_minor <= 0.0 {
                    return Err(invalid_param(
                        mate_id,
                        "profile.semi_minor",
                        format!("cam ellipse semi_minor must be positive, got {semi_minor}"),
                    ));
                }
                if !rotation_deg.is_finite() {
                    return Err(invalid_param(
                        mate_id,
                        "profile.rotation_deg",
                        "cam ellipse rotation_deg must be finite",
                    ));
                }
                Ok(())
            }
            Self::Profile { segments } => validate_profile_segments(mate_id, segments),
            Self::NurbsCurve {
                degree,
                control,
                weights,
                knots,
            } => validate_nurbs_profile(mate_id, *degree, control, weights, knots),
        }
    }
}

fn invalid_param(mate_id: &str, parameter: &str, reason: impl Into<String>) -> MateError {
    MateError::InvalidParameter {
        mate: mate_id.to_owned(),
        parameter: parameter.to_owned(),
        reason: reason.into(),
    }
}

fn check_finite_pair(mate_id: &str, parameter: &str, p: [f64; 2]) -> Result<(), MateError> {
    if p[0].is_finite() && p[1].is_finite() {
        Ok(())
    } else {
        Err(invalid_param(
            mate_id,
            parameter,
            "coordinates must be finite",
        ))
    }
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn validate_profile_segments(mate_id: &str, segments: &[CamSegment]) -> Result<(), MateError> {
    if segments.len() < 2 {
        return Err(invalid_param(
            mate_id,
            "profile.segments",
            "cam profile loop must contain at least 2 segments",
        ));
    }
    let mut area2 = 0.0;
    for (idx, seg) in segments.iter().enumerate() {
        match *seg {
            CamSegment::Line { start, end } => {
                check_finite_pair(mate_id, "profile.segments", start)?;
                check_finite_pair(mate_id, "profile.segments", end)?;
                if dist2(start, end) <= 1e-9 {
                    return Err(invalid_param(
                        mate_id,
                        "profile.segments",
                        format!("cam profile line segment[{idx}] has zero length"),
                    ));
                }
                area2 += start[0] * end[1] - end[0] * start[1];
            }
            CamSegment::Arc {
                start,
                through,
                end,
            } => {
                check_finite_pair(mate_id, "profile.segments", start)?;
                check_finite_pair(mate_id, "profile.segments", through)?;
                check_finite_pair(mate_id, "profile.segments", end)?;
                let cross = (through[0] - start[0]) * (end[1] - start[1])
                    - (through[1] - start[1]) * (end[0] - start[0]);
                if cross.abs() <= 1e-9 || dist2(start, end) <= 1e-9 {
                    return Err(invalid_param(
                        mate_id,
                        "profile.segments",
                        format!("cam profile arc segment[{idx}] is degenerate or collinear"),
                    ));
                }
                // Signed area of start -> through -> end chords contributes to non-degeneracy.
                area2 += start[0] * through[1] - through[0] * start[1];
                area2 += through[0] * end[1] - end[0] * through[1];
            }
        }
        let next = &segments[(idx + 1) % segments.len()];
        let gap = dist2(seg.end(), next.start());
        if gap > 1e-6 {
            return Err(invalid_param(
                mate_id,
                "profile.segments",
                format!(
                    "cam profile loop is open between segment[{idx}] end and segment[{}] start (gap {gap:.3e})",
                    (idx + 1) % segments.len()
                ),
            ));
        }
    }
    if area2.abs() <= 1e-9 {
        return Err(invalid_param(
            mate_id,
            "profile.segments",
            "cam profile loop has zero enclosed area (degenerate)",
        ));
    }
    Ok(())
}

fn validate_nurbs_profile(
    mate_id: &str,
    degree: usize,
    control: &[[f64; 2]],
    weights: &[f64],
    knots: &[f64],
) -> Result<(), MateError> {
    if control.len() < 3 {
        return Err(invalid_param(
            mate_id,
            "profile.control",
            "closed NURBS cam profile requires at least 3 control points",
        ));
    }
    for pt in control {
        check_finite_pair(mate_id, "profile.control", *pt)?;
    }
    let pts: Vec<Point2> = control.iter().map(|&[x, y]| Point2::new(x, y)).collect();
    let curve = NurbsCurve2::new(degree, pts, weights.to_vec(), knots.to_vec())
        .map_err(|err| invalid_param(mate_id, "profile", format!("invalid NURBS cam: {err}")))?;
    let [t0, t1] = curve.domain();
    let p0 = curve.point_at(t0);
    let p1 = curve.point_at(t1);
    let closure_gap = p0.distance(p1);
    if closure_gap > 1e-6 {
        return Err(invalid_param(
            mate_id,
            "profile",
            format!("NURBS cam profile is open (start-to-end gap {closure_gap:.3e})"),
        ));
    }
    let mut max_span = 0.0_f64;
    for pt in control {
        max_span = max_span.max(dist2(*pt, [p0.x, p0.y]));
    }
    if max_span <= 1e-6 {
        return Err(invalid_param(
            mate_id,
            "profile",
            "NURBS cam profile is degenerate (zero spatial extent)",
        ));
    }
    Ok(())
}

/// Validate an advanced [`MateKind`] variant, naming both `mate_id` and the offending parameter.
pub fn validate_advanced_mate_kind(mate_id: &str, kind: &MateKind) -> Result<(), MateError> {
    match kind {
        MateKind::Gear { ratio, .. } => {
            if !ratio.is_finite() {
                return Err(invalid_param(mate_id, "ratio", "gear ratio must be finite"));
            }
            if *ratio == 0.0 {
                return Err(invalid_param(mate_id, "ratio", "gear ratio cannot be zero"));
            }
            Ok(())
        }
        MateKind::RackAndPinion { pitch_radius, .. } => {
            if !pitch_radius.is_finite() {
                return Err(invalid_param(
                    mate_id,
                    "pitch_radius",
                    "rack-and-pinion pitch_radius must be finite",
                ));
            }
            if *pitch_radius <= 0.0 {
                return Err(invalid_param(
                    mate_id,
                    "pitch_radius",
                    format!("rack-and-pinion pitch_radius must be positive, got {pitch_radius}"),
                ));
            }
            Ok(())
        }
        MateKind::CamFollower {
            profile,
            follower_radius,
            contact_sense,
        } => {
            if !follower_radius.is_finite() {
                return Err(invalid_param(
                    mate_id,
                    "follower_radius",
                    "cam follower_radius must be finite",
                ));
            }
            if *follower_radius < 0.0 {
                return Err(invalid_param(
                    mate_id,
                    "follower_radius",
                    format!("cam follower_radius must be non-negative, got {follower_radius}"),
                ));
            }
            if !contact_sense.is_finite() || *contact_sense == 0.0 {
                return Err(invalid_param(
                    mate_id,
                    "contact_sense",
                    format!("cam contact_sense must be finite and non-zero, got {contact_sense}"),
                ));
            }
            profile.validate(mate_id)
        }
        MateKind::LimitDistance { min, max } => {
            if !min.is_finite() {
                return Err(invalid_param(
                    mate_id,
                    "min",
                    "limit_distance min must be finite",
                ));
            }
            if !max.is_finite() {
                return Err(invalid_param(
                    mate_id,
                    "max",
                    "limit_distance max must be finite",
                ));
            }
            if min > max {
                return Err(invalid_param(
                    mate_id,
                    "min..max",
                    format!("limit_distance min ({min}) exceeds max ({max})"),
                ));
            }
            Ok(())
        }
        MateKind::LimitAngle { min_deg, max_deg } => {
            if !min_deg.is_finite() {
                return Err(invalid_param(
                    mate_id,
                    "min_deg",
                    "limit_angle min_deg must be finite",
                ));
            }
            if !max_deg.is_finite() {
                return Err(invalid_param(
                    mate_id,
                    "max_deg",
                    "limit_angle max_deg must be finite",
                ));
            }
            if min_deg > max_deg {
                return Err(invalid_param(
                    mate_id,
                    "min_deg..max_deg",
                    format!("limit_angle min_deg ({min_deg}) exceeds max_deg ({max_deg})"),
                ));
            }
            if *min_deg < -360.0 || *max_deg > 360.0 || (*max_deg - *min_deg) > 360.0 {
                return Err(invalid_param(
                    mate_id,
                    "min_deg..max_deg",
                    format!(
                        "limit_angle [{min_deg}, {max_deg}] must lie within [-360, 360] with span <= 360 deg"
                    ),
                ));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Refusal error emitted when an advanced coupled mate is passed to the acyclic tree-only solver.
pub(crate) fn coupled_tree_refusal(mate: &AssemblyMate) -> MateError {
    MateError::Unsolvable {
        reason: format!(
            "mate `{}` (`{}`) requires the coupled kinematic assembly solver",
            mate.id,
            mate.kind.name()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{ImportSubassemblyParams, OccurrenceParams};
    use crate::mate::{AssemblyMate, TopologyAnchor};
    use crate::occurrence::{Occurrence, SubassemblyRef};

    fn anchor(entity: &str) -> TopologyAnchor {
        TopologyAnchor::new(
            entity,
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            "axis",
        )
    }

    fn mk_mate(id: &str, kind: MateKind) -> AssemblyMate {
        AssemblyMate {
            id: id.to_owned(),
            parent: anchor("a"),
            child: anchor("b"),
            kind,
        }
    }

    #[test]
    fn advanced_mates_round_trip_serde_and_validate() {
        let square = CamProfile::from_segments(vec![
            CamSegment::Line {
                start: [-10.0, -10.0],
                end: [10.0, -10.0],
            },
            CamSegment::Line {
                start: [10.0, -10.0],
                end: [10.0, 10.0],
            },
            CamSegment::Line {
                start: [10.0, 10.0],
                end: [-10.0, 10.0],
            },
            CamSegment::Line {
                start: [-10.0, 10.0],
                end: [-10.0, -10.0],
            },
        ]);
        let closed_nurbs = CamProfile::nurbs(
            1,
            vec![[10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], [10.0, 0.0]],
            vec![1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0],
        );

        let kinds = [
            MateKind::Gear {
                ratio: 2.0,
                reverse: true,
            },
            MateKind::RackAndPinion {
                pitch_radius: 15.0,
                reverse: false,
            },
            MateKind::CamFollower {
                profile: CamProfile::circle([5.0, 0.0], 20.0),
                follower_radius: 4.0,
                contact_sense: 1.0,
            },
            MateKind::CamFollower {
                profile: CamProfile::ellipse([0.0, 0.0], 25.0, 15.0, 30.0),
                follower_radius: 3.0,
                contact_sense: 1.0,
            },
            MateKind::CamFollower {
                profile: square,
                follower_radius: 2.0,
                contact_sense: 1.0,
            },
            MateKind::CamFollower {
                profile: closed_nurbs,
                follower_radius: 1.5,
                contact_sense: 1.0,
            },
            MateKind::LimitDistance {
                min: 10.0,
                max: 40.0,
            },
            MateKind::LimitAngle {
                min_deg: -45.0,
                max_deg: 45.0,
            },
        ];

        for (i, kind) in kinds.into_iter().enumerate() {
            let mate = mk_mate(&format!("m{i}"), kind);
            mate.validate().expect("valid advanced mate");
            let json = serde_json::to_string(&mate).expect("serialize");
            let back: AssemblyMate = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back, mate);
        }
    }

    #[test]
    fn invalid_advanced_mate_parameters_refuse_with_mate_and_param_name() {
        let cases: Vec<(&str, MateKind, &str)> = vec![
            (
                "gear_zero",
                MateKind::Gear {
                    ratio: 0.0,
                    reverse: true,
                },
                "ratio",
            ),
            (
                "gear_nan",
                MateKind::Gear {
                    ratio: f64::NAN,
                    reverse: false,
                },
                "ratio",
            ),
            (
                "rack_neg",
                MateKind::RackAndPinion {
                    pitch_radius: -5.0,
                    reverse: false,
                },
                "pitch_radius",
            ),
            (
                "cam_neg_rad",
                MateKind::CamFollower {
                    profile: CamProfile::circle([0.0, 0.0], 10.0),
                    follower_radius: -1.0,
                    contact_sense: 1.0,
                },
                "follower_radius",
            ),
            (
                "cam_open",
                MateKind::CamFollower {
                    profile: CamProfile::from_segments(vec![
                        CamSegment::Line {
                            start: [0.0, 0.0],
                            end: [10.0, 0.0],
                        },
                        CamSegment::Line {
                            start: [10.0, 0.0],
                            end: [10.0, 10.0],
                        },
                    ]),
                    follower_radius: 2.0,
                    contact_sense: 1.0,
                },
                "profile",
            ),
            (
                "cam_open_nurbs",
                MateKind::CamFollower {
                    profile: CamProfile::nurbs(
                        1,
                        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
                        vec![1.0, 1.0, 1.0],
                        vec![0.0, 0.0, 0.5, 1.0, 1.0],
                    ),
                    follower_radius: 2.0,
                    contact_sense: 1.0,
                },
                "profile",
            ),
            (
                "lim_dist_inverted",
                MateKind::LimitDistance {
                    min: 40.0,
                    max: 10.0,
                },
                "min",
            ),
            (
                "lim_ang_inverted",
                MateKind::LimitAngle {
                    min_deg: 60.0,
                    max_deg: -10.0,
                },
                "min_deg",
            ),
            (
                "lim_ang_range",
                MateKind::LimitAngle {
                    min_deg: -200.0,
                    max_deg: 200.0,
                },
                "min_deg",
            ),
        ];

        for (id, kind, expected_param) in cases {
            let err = mk_mate(id, kind)
                .validate()
                .expect_err("invalid mate must refuse");
            let msg = err.to_string();
            assert!(
                msg.contains(id) && msg.contains(expected_param),
                "expected error naming `{id}` and `{expected_param}`, got `{msg}`"
            );
        }
    }

    #[test]
    fn legacy_occurrences_default_flexible_to_false() {
        let occ_params: OccurrenceParams =
            serde_json::from_str(r#"{"definition":"box"}"#).expect("legacy occurrence");
        assert!(!occ_params.flexible);
        let json = serde_json::to_value(&occ_params).expect("serialize");
        assert!(
            json.get("flexible").is_none(),
            "flexible: false must be omitted for backward compatibility"
        );

        let occ = Occurrence::from_params(&serde_json::json!({"definition": "box"}))
            .expect("from_params");
        assert!(!occ.flexible);

        let sub = SubassemblyRef::new("sub", "sub.cadio", 2, "mm").expect("subref");
        assert!(!sub.flexible);
        let sub_json = serde_json::to_string(&sub).expect("serialize");
        assert!(!sub_json.contains("flexible"));
        let sub_back: SubassemblyRef = serde_json::from_str(&sub_json).expect("deserialize");
        assert!(!sub_back.flexible);

        let import_params: ImportSubassemblyParams =
            serde_json::from_str(r#"{"path":"sub.cadio"}"#).expect("legacy import");
        assert!(!import_params.flexible);
    }
}
