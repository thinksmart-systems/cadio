//! Typed command payloads for structural weldment members, trimming, coping, and weld callouts.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ProfileArc;
use crate::weldment::WeldCallout;

/// Structural member swept along a straight 3D centerline from `start` to `end`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WeldMemberParams {
    /// Canonical structural profile specification string (e.g. `"SHS 40x40x3"`, `"CHS 25x2.5"`).
    pub profile_spec: String,
    /// Centerline start point in document units.
    pub start: [f64; 3],
    /// Centerline end point in document units.
    pub end: [f64; 3],
    /// Optional extra raw stock extension past `start` along `-spine_dir` (for miter trims).
    #[serde(default)]
    pub extend_start_mm: f64,
    /// Optional extra raw stock extension past `end` along `+spine_dir` (for miter trims).
    #[serde(default)]
    pub extend_end_mm: f64,
    /// Roll rotation of the 2D profile cross-section about the member spine, in degrees.
    #[serde(default)]
    pub roll_deg: f64,
    /// Optional explicit 2D profile `+X` axis in 3D world coordinates (projected perpendicular to spine).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
    /// True for plate/gusset/cap elements rather than linear structural stock members.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_plate: bool,
    /// Outer loop vertices for polygonal/rounded structural profiles (empty for circular/annular).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
    /// Circular arc segments on the outer loop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<ProfileArc>,
    /// Clockwise inner hole loops for hollow rectangular/square profiles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Outer radius for circular/round-tube profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub circle_radius: Option<f64>,
    /// Inner bore radius for hollow round-tube (annular) profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_radius: Option<f64>,
    /// Optional display name for the created structural member feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl WeldMemberParams {
    /// Validate structural member parameters.
    pub fn validate(&self) -> Result<(), String> {
        if self.profile_spec.trim().is_empty() {
            return Err("weld member `profile_spec` must not be empty".to_owned());
        }
        if self.start.iter().any(|v| !v.is_finite()) || self.end.iter().any(|v| !v.is_finite()) {
            return Err("weld member `start` and `end` must be finite 3D coordinates".to_owned());
        }
        let dx = self.end[0] - self.start[0];
        let dy = self.end[1] - self.start[1];
        let dz = self.end[2] - self.start[2];
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if !len.is_finite() || len <= 1e-6 {
            return Err("weld member `start` and `end` must be distinct points".to_owned());
        }
        if !self.extend_start_mm.is_finite()
            || self.extend_start_mm < 0.0
            || !self.extend_end_mm.is_finite()
            || self.extend_end_mm < 0.0
        {
            return Err(
                "weld member `extend_start_mm` and `extend_end_mm` must be finite and non-negative"
                    .to_owned(),
            );
        }
        if !self.roll_deg.is_finite() {
            return Err("weld member `roll_deg` must be finite".to_owned());
        }
        if let Some(ro) = self.circle_radius {
            if !ro.is_finite() || ro <= 0.0 {
                return Err("weld member `circle_radius` must be finite and positive".to_owned());
            }
            if let Some(ri) = self.inner_radius
                && (!ri.is_finite() || ri <= 0.0 || ri >= ro)
            {
                return Err(
                    "weld member `inner_radius` must satisfy 0 < inner_radius < circle_radius"
                        .to_owned(),
                );
            }
        } else if self.points.len() < 3 {
            return Err(
                "weld member requires either `circle_radius` or at least 3 profile `points`"
                    .to_owned(),
            );
        }
        Ok(())
    }
}

/// Planar trim joint kind for `doc.trim_member`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrimMemberKind {
    /// Bisecting miter cut between two coplanar members meeting at a shared corner.
    Miter,
    /// Planar butt cut trimming a secondary member flush against a primary member's outer face.
    Butt,
}

/// Parameters for `doc.trim_member` (planar miter or butt trim of a structural member).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrimMemberParams {
    /// Feature ID of the structural member to trim in place.
    pub member: String,
    /// Feature ID of the mating member (used to compute the miter bisecting plane or butt flush plane).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Planar trim kind (`miter` or `butt`).
    pub kind: TrimMemberKind,
    /// When `true` and `kind == Miter` with a `target`, trims both `member` and `target` at their
    /// shared bisecting plane. Defaults to `true` when `plane_origin` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_both: Option<bool>,
    /// Optional explicit trim plane origin in document units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane_origin: Option<[f64; 3]>,
    /// Optional explicit trim plane normal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane_normal: Option<[f64; 3]>,
    /// Optional explicit keep-anchor point inside the retained portion of `member`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_anchor: Option<[f64; 3]>,
}

impl TrimMemberParams {
    /// Validate `doc.trim_member` parameters.
    pub fn validate(&self) -> Result<(), String> {
        if self.member.trim().is_empty() {
            return Err("trim_member `member` must not be empty".to_owned());
        }
        if self.target.is_none() && (self.plane_origin.is_none() || self.plane_normal.is_none()) {
            return Err(
                "trim_member requires either `target` or both `plane_origin` and `plane_normal`"
                    .to_owned(),
            );
        }
        if let Some(target) = &self.target {
            if target.trim().is_empty() {
                return Err("trim_member `target` must not be empty".to_owned());
            }
            if target == &self.member {
                return Err("trim_member `member` and `target` must be distinct".to_owned());
            }
        }
        if let Some(origin) = self.plane_origin
            && origin.iter().any(|v| !v.is_finite())
        {
            return Err("trim_member `plane_origin` must be finite".to_owned());
        }
        if let Some(normal) = self.plane_normal {
            let len =
                (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            if !len.is_finite() || len <= 1e-12 {
                return Err("trim_member `plane_normal` must be finite and non-zero".to_owned());
            }
        }
        if let Some(anchor) = self.keep_anchor
            && anchor.iter().any(|v| !v.is_finite())
        {
            return Err("trim_member `keep_anchor` must be finite".to_owned());
        }
        Ok(())
    }
}

/// Parameters for `doc.cope_member` (exact B-Rep saddle coping against a curved primary body).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CopeMemberParams {
    /// Feature ID of the secondary structural member to cope in place.
    pub member: String,
    /// Feature ID of the primary curved/tubular body to cope against.
    pub target: String,
    /// Optional explicit keep-anchor point inside the retained portion of `member`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_anchor: Option<[f64; 3]>,
}

impl CopeMemberParams {
    /// Validate `doc.cope_member` parameters.
    pub fn validate(&self) -> Result<(), String> {
        if self.member.trim().is_empty() {
            return Err("cope_member `member` must not be empty".to_owned());
        }
        if self.target.trim().is_empty() {
            return Err("cope_member `target` must not be empty".to_owned());
        }
        if self.member == self.target {
            return Err("cope_member `member` and `target` must be distinct".to_owned());
        }
        if let Some(anchor) = self.keep_anchor
            && anchor.iter().any(|v| !v.is_finite())
        {
            return Err("cope_member `keep_anchor` must be finite".to_owned());
        }
        Ok(())
    }
}

/// Validate a `doc.weld_callout` payload.
pub fn validate_weld_callout(callout: &WeldCallout) -> Result<(), String> {
    callout.validate()
}
