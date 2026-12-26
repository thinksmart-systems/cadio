//! Neutral engineering-model contracts for constant-thickness sheet metal parts.
//!
//! A sheet metal feature carries both its evaluated 3D closed manifold B-Rep solid and a
//! deterministic [`SheetMetalModel`] flange/bend graph describing the planar base flange,
//! ordered child edge bend flanges, corner relief cuts, and K-factor bend parameters.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Default neutral-axis K-factor for mild steel / aluminum air bending.
pub const DEFAULT_K_FACTOR: f64 = 0.40;

/// Default inside bend radius in millimetres when none is specified.
pub const DEFAULT_INSIDE_RADIUS_MM: f64 = 2.0;

/// Canonical default K-factor helper for serde deserialization.
pub fn default_k_factor() -> f64 {
    DEFAULT_K_FACTOR
}

/// Canonical default inside bend radius helper for serde deserialization.
pub fn default_inside_radius_mm() -> f64 {
    DEFAULT_INSIDE_RADIUS_MM
}

/// Bend folding direction relative to the parent flange's outward `+normal` face.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum BendDirection {
    /// Fold toward the parent flange's `+normal` face (DXF layer `BEND_UP`).
    #[default]
    Up,
    /// Fold toward the parent flange's `-normal` face (DXF layer `BEND_DOWN`).
    Down,
}

impl BendDirection {
    /// Canonical uppercase DXF layer name for this bend direction.
    pub const fn dxf_layer(self) -> &'static str {
        match self {
            Self::Up => "BEND_UP",
            Self::Down => "BEND_DOWN",
        }
    }

    /// Canonical short label used in bend tables and DXF callout annotations.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Up => "UP",
            Self::Down => "DOWN",
        }
    }

    /// Opposite folding direction.
    pub const fn flipped(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }
}

/// Corner bend relief cutout geometry kind.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CornerReliefKind {
    /// Square-cornered rectangular relief notch.
    #[default]
    Rectangular,
    /// Rounded G1 obround/filleted relief pocket.
    Obround,
    /// Minimal-clearance angled tear relief cut.
    Tear,
}

impl CornerReliefKind {
    /// Canonical lowercase label for diagnostics and summaries.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rectangular => "rectangular",
            Self::Obround => "obround",
            Self::Tear => "tear",
        }
    }
}

/// Which end(s) along a bend edge receive a corner relief cut.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ReliefEnd {
    /// Apply relief cutouts at both ends of the bend edge.
    #[default]
    Both,
    /// Apply relief only at the start vertex of the parent edge (CCW order).
    Start,
    /// Apply relief only at the end vertex of the parent edge (CCW order).
    End,
}

impl ReliefEnd {
    pub const fn includes_start(self) -> bool {
        matches!(self, Self::Both | Self::Start)
    }

    pub const fn includes_end(self) -> bool {
        matches!(self, Self::Both | Self::End)
    }
}

/// Specification for a corner bend relief cut.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CornerReliefSpec {
    /// Relief cutout shape (`rectangular`, `obround`, or `tear`).
    pub kind: CornerReliefKind,
    /// Relief slot width along the bend edge in millimetres.
    pub width_mm: f64,
    /// Relief slot depth into the parent flange past the bend tangent line in millimetres.
    pub depth_mm: f64,
    /// Which bend end(s) receive the relief cutout (`both`, `start`, or `end`).
    #[serde(default)]
    pub end: ReliefEnd,
}

impl CornerReliefSpec {
    /// Construct a corner relief spec applied to both ends of a bend.
    pub fn new(kind: CornerReliefKind, width_mm: f64, depth_mm: f64) -> Self {
        Self {
            kind,
            width_mm,
            depth_mm,
            end: ReliefEnd::Both,
        }
    }

    /// Construct default shop-standard relief dimensions for a given sheet thickness and inside radius.
    pub fn defaults_for(kind: CornerReliefKind, thickness_mm: f64, inside_radius_mm: f64) -> Self {
        match kind {
            CornerReliefKind::Rectangular | CornerReliefKind::Obround => Self {
                kind,
                width_mm: thickness_mm.max(0.5),
                depth_mm: (inside_radius_mm + thickness_mm).max(thickness_mm),
                end: ReliefEnd::Both,
            },
            CornerReliefKind::Tear => Self {
                kind,
                width_mm: (0.25 * thickness_mm).max(0.1),
                depth_mm: (0.5 * thickness_mm).max(0.2),
                end: ReliefEnd::Both,
            },
        }
    }

    /// Validate that relief dimensions are finite and positive/non-negative as required by `kind`.
    pub fn validate(&self) -> Result<(), String> {
        if !self.width_mm.is_finite() || !self.depth_mm.is_finite() {
            return Err("corner relief `width_mm` and `depth_mm` must be finite".to_owned());
        }
        match self.kind {
            CornerReliefKind::Rectangular | CornerReliefKind::Obround => {
                if self.width_mm <= 0.0 || self.depth_mm <= 0.0 {
                    return Err(format!(
                        "{} corner relief requires positive `width_mm` and `depth_mm` (got width={}, depth={})",
                        self.kind.as_str(),
                        self.width_mm,
                        self.depth_mm
                    ));
                }
            }
            CornerReliefKind::Tear => {
                if self.width_mm < 0.0 || self.depth_mm < 0.0 {
                    return Err(format!(
                        "tear corner relief requires non-negative `width_mm` and `depth_mm` (got width={}, depth={})",
                        self.width_mm, self.depth_mm
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Planar base flange contour definition in its local 2D plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BaseFlangeSpec {
    /// Rectangle width along local `+X` (used when `points` is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_mm: Option<f64>,
    /// Rectangle height along local `+Y` (used when `points` is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_mm: Option<f64>,
    /// Explicit CCW outer contour vertices in millimetres (overrides `width_mm`/`height_mm`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
    /// Optional CW interior cutout hole loops in millimetres.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Base flange plane (`xy` default, `xz`, or `yz`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<String>,
}

impl BaseFlangeSpec {
    /// Construct a centered rectangular base flange of `width_mm` × `height_mm` on XY.
    pub fn rectangle(width_mm: f64, height_mm: f64) -> Self {
        Self {
            width_mm: Some(width_mm),
            height_mm: Some(height_mm),
            points: Vec::new(),
            holes: Vec::new(),
            plane: None,
        }
    }

    /// Resolve the CCW outer loop vertices of this base flange.
    pub fn resolved_points(&self) -> Result<Vec<[f64; 2]>, String> {
        if !self.points.is_empty() {
            if self.points.len() < 3 {
                return Err("base flange `points` must contain at least 3 vertices".to_owned());
            }
            for pt in &self.points {
                if !pt[0].is_finite() || !pt[1].is_finite() {
                    return Err("base flange `points` must have finite coordinates".to_owned());
                }
            }
            return Ok(self.points.clone());
        }
        let w = self.width_mm.ok_or_else(|| {
            "base flange requires either `points` or both `width_mm` and `height_mm`".to_owned()
        })?;
        let h = self.height_mm.ok_or_else(|| {
            "base flange requires either `points` or both `width_mm` and `height_mm`".to_owned()
        })?;
        if !w.is_finite() || w <= 0.0 || !h.is_finite() || h <= 0.0 {
            return Err(format!(
                "base flange `width_mm` ({w}) and `height_mm` ({h}) must be finite and positive"
            ));
        }
        let hw = 0.5 * w;
        let hh = 0.5 * h;
        Ok(vec![[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]])
    }

    /// Validate base flange contour, holes, and optional plane selector.
    pub fn validate(&self) -> Result<(), String> {
        crate::commands::plane(self.plane.as_deref())?;
        let pts = self.resolved_points()?;
        let area2 = signed_area2(&pts);
        if !area2.is_finite() || area2 <= 1e-9 {
            return Err(
                "base flange outer loop must have positive counter-clockwise area".to_owned(),
            );
        }
        for (idx, hole) in self.holes.iter().enumerate() {
            if hole.len() < 3 {
                return Err(format!(
                    "base flange hole {idx} must contain at least 3 vertices"
                ));
            }
            if hole.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
                return Err(format!(
                    "base flange hole {idx} must have finite coordinates"
                ));
            }
            if signed_area2(hole).abs() <= 1e-9 {
                return Err(format!("base flange hole {idx} must have non-zero area"));
            }
        }
        Ok(())
    }
}

/// One edge bend flange attached to a parent flange in a [`SheetMetalModel`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BendSpec {
    /// Deterministic identifier of this bend and the child flange it creates.
    pub id: String,
    /// Parent flange identifier (`"base"` or an earlier [`BendSpec::id`]).
    pub parent_flange: String,
    /// Semantic edge selector on `parent_flange` (e.g. `"pos_x"`, `"neg_x"`, `"pos_y"`,
    /// `"neg_y"`, `"outer"`, `"start_side"`, `"end_side"`, or `"edge:<index>"`).
    pub edge_selector: String,
    /// Bend angle in degrees, strictly in `(0.0, 180.0)`.
    pub angle_deg: f64,
    /// Inside cylindrical bend radius in millimetres (`>= 0.0`).
    pub inside_radius_mm: f64,
    /// Outer mold-line leg length of the child flange in millimetres (`> 0.0`).
    pub flange_length_mm: f64,
    /// Neutral-axis K-factor, strictly in `(0.0, 1.0]`.
    pub k_factor: f64,
    /// Folding direction (`up` or `down`) relative to the parent flange normal.
    #[serde(default)]
    pub direction: BendDirection,
    /// Optional inset distance from the start end of the parent edge (for partial-width flanges).
    #[serde(default)]
    pub start_offset_mm: f64,
    /// Optional inset distance from the end vertex of the parent edge (for partial-width flanges).
    #[serde(default)]
    pub end_offset_mm: f64,
    /// Optional corner bend relief cut applied to this bend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relief: Option<CornerReliefSpec>,
}

impl BendSpec {
    /// Validate this bend specification's domain invariants.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("bend `id` must not be empty".to_owned());
        }
        if self.id == "base" {
            return Err("bend `id` cannot be reserved name `base`".to_owned());
        }
        if self.parent_flange.trim().is_empty() {
            return Err(format!(
                "bend `{}` `parent_flange` must not be empty",
                self.id
            ));
        }
        if self.edge_selector.trim().is_empty() {
            return Err(format!(
                "bend `{}` `edge_selector` must not be empty",
                self.id
            ));
        }
        if !self.angle_deg.is_finite() || self.angle_deg <= 0.0 || self.angle_deg >= 180.0 {
            return Err(format!(
                "bend `{}` `angle_deg` is {}; bend angle must be finite and strictly in (0, 180)",
                self.id, self.angle_deg
            ));
        }
        if !self.inside_radius_mm.is_finite() || self.inside_radius_mm < 0.0 {
            return Err(format!(
                "bend `{}` `inside_radius_mm` is {}; inside bend radius must be finite and >= 0",
                self.id, self.inside_radius_mm
            ));
        }
        if !self.flange_length_mm.is_finite() || self.flange_length_mm <= 0.0 {
            return Err(format!(
                "bend `{}` `flange_length_mm` is {}; flange length must be finite and > 0",
                self.id, self.flange_length_mm
            ));
        }
        if !self.k_factor.is_finite() || self.k_factor <= 0.0 || self.k_factor > 1.0 {
            return Err(format!(
                "bend `{}` `k_factor` is {}; K-factor must be finite and in (0, 1]",
                self.id, self.k_factor
            ));
        }
        if !self.start_offset_mm.is_finite()
            || self.start_offset_mm < 0.0
            || !self.end_offset_mm.is_finite()
            || self.end_offset_mm < 0.0
        {
            return Err(format!(
                "bend `{}` edge offsets must be finite and >= 0",
                self.id
            ));
        }
        if let Some(relief) = &self.relief {
            relief.validate()?;
        }
        Ok(())
    }
}

/// Complete parametric sheet metal model stored beside its evaluated 3D B-Rep [`crate::Body`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetMetalModel {
    /// Constant sheet thickness in millimetres (`> 0.0`).
    pub thickness_mm: f64,
    /// Default neutral-axis K-factor in `(0.0, 1.0]` (default `0.40`).
    #[serde(default = "default_k_factor")]
    pub default_k_factor: f64,
    /// Default inside bend radius in millimetres (`>= 0.0`).
    #[serde(default = "default_inside_radius_mm")]
    pub default_inside_radius_mm: f64,
    /// Planar base flange definition (`flange_id = "base"`).
    pub base: BaseFlangeSpec,
    /// Ordered flange/bend tree attached recursively to `"base"` and previously defined flanges.
    #[serde(default)]
    pub bends: Vec<BendSpec>,
}

impl SheetMetalModel {
    /// Construct a rectangular constant-thickness sheet metal base flange with default K-factor `0.40`.
    pub fn new_rectangle(width_mm: f64, height_mm: f64, thickness_mm: f64) -> Self {
        Self {
            thickness_mm,
            default_k_factor: DEFAULT_K_FACTOR,
            default_inside_radius_mm: DEFAULT_INSIDE_RADIUS_MM,
            base: BaseFlangeSpec::rectangle(width_mm, height_mm),
            bends: Vec::new(),
        }
    }

    /// Generate the next deterministic bend identifier (`b1`, `b2`, ...) unused in this model.
    pub fn next_bend_id(&self) -> String {
        let mut idx = self.bends.len() + 1;
        loop {
            let candidate = format!("b{idx}");
            if !self.bends.iter().any(|b| b.id == candidate) {
                return candidate;
            }
            idx += 1;
        }
    }

    /// Validate all sheet metal invariants (thickness, K-factor, base flange, acyclic bend tree).
    pub fn validate(&self) -> Result<(), String> {
        if !self.thickness_mm.is_finite() || self.thickness_mm <= 0.0 {
            return Err(format!(
                "sheet metal `thickness_mm` is {}; thickness must be finite and > 0",
                self.thickness_mm
            ));
        }
        if !self.default_k_factor.is_finite()
            || self.default_k_factor <= 0.0
            || self.default_k_factor > 1.0
        {
            return Err(format!(
                "sheet metal `default_k_factor` is {}; K-factor must be finite and in (0, 1]",
                self.default_k_factor
            ));
        }
        if !self.default_inside_radius_mm.is_finite() || self.default_inside_radius_mm < 0.0 {
            return Err(format!(
                "sheet metal `default_inside_radius_mm` is {}; inside bend radius must be finite and >= 0",
                self.default_inside_radius_mm
            ));
        }
        self.base.validate()?;

        let mut known_flanges: BTreeSet<&str> = BTreeSet::new();
        known_flanges.insert("base");
        for bend in &self.bends {
            bend.validate()?;
            if !known_flanges.contains(bend.parent_flange.as_str()) {
                return Err(format!(
                    "bend `{}` references unknown parent flange `{}`",
                    bend.id, bend.parent_flange
                ));
            }
            if !known_flanges.insert(bend.id.as_str()) {
                return Err(format!("duplicate sheet metal bend id `{}`", bend.id));
            }
        }
        Ok(())
    }
}

/// One deterministic row in an extracted sheet metal bend table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BendTableRow {
    /// Deterministic bend identifier.
    pub bend_id: String,
    /// Parent flange identifier.
    pub parent_flange: String,
    /// Child flange identifier created by this bend.
    pub child_flange: String,
    /// Bend angle in degrees `(0, 180)`.
    pub angle_deg: f64,
    /// Inside cylindrical bend radius in millimetres.
    pub inside_radius_mm: f64,
    /// Neutral-axis K-factor `(0, 1]`.
    pub k_factor: f64,
    /// Outside setback `OSSB = (R_i + t) * tan(theta / 2)` in millimetres.
    pub outside_setback_mm: f64,
    /// Neutral-axis bend allowance `BA = (pi / 180) * theta * (R_i + K * t)` in millimetres.
    pub bend_allowance_mm: f64,
    /// Bend deduction `BD = 2 * OSSB - BA` in millimetres.
    pub bend_deduction_mm: f64,
    /// Folding direction (`up` or `down`).
    pub direction: BendDirection,
    /// Start endpoint of the unfolded bend centerline in flat-pattern 2D millimetres.
    pub centerline_start: [f64; 2],
    /// End endpoint of the unfolded bend centerline in flat-pattern 2D millimetres.
    pub centerline_end: [f64; 2],
    /// Target DXF layer (`BEND_UP` or `BEND_DOWN`).
    pub layer: String,
}

fn signed_area2(pts: &[[f64; 2]]) -> f64 {
    let n = pts.len();
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_metal_model_round_trips_and_validates_invariants() {
        let mut model = SheetMetalModel::new_rectangle(100.0, 50.0, 2.0);
        model.default_inside_radius_mm = 3.0;
        model.bends.push(BendSpec {
            id: "flange_1".to_owned(),
            parent_flange: "base".to_owned(),
            edge_selector: "pos_x".to_owned(),
            angle_deg: 90.0,
            inside_radius_mm: 3.0,
            flange_length_mm: 40.0,
            k_factor: 0.40,
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: Some(CornerReliefSpec::new(
                CornerReliefKind::Rectangular,
                2.0,
                5.0,
            )),
        });
        assert!(model.validate().is_ok());

        let json = serde_json::to_string(&model).expect("serialize sheet metal model");
        let parsed: SheetMetalModel =
            serde_json::from_str(&json).expect("deserialize sheet metal model");
        assert_eq!(model, parsed);
    }

    #[test]
    fn sheet_metal_model_refuses_invalid_thickness_k_factor_angle_and_radius() {
        let bad_t = SheetMetalModel::new_rectangle(100.0, 50.0, 0.0);
        assert!(bad_t.validate().unwrap_err().contains("thickness_mm"));

        let mut bad_k = SheetMetalModel::new_rectangle(100.0, 50.0, 2.0);
        bad_k.default_k_factor = 1.2;
        assert!(bad_k.validate().unwrap_err().contains("k_factor"));

        let mut bad_angle = SheetMetalModel::new_rectangle(100.0, 50.0, 2.0);
        bad_angle.bends.push(BendSpec {
            id: "b1".to_owned(),
            parent_flange: "base".to_owned(),
            edge_selector: "pos_x".to_owned(),
            angle_deg: 180.0,
            inside_radius_mm: 2.0,
            flange_length_mm: 20.0,
            k_factor: 0.4,
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: None,
        });
        assert!(bad_angle.validate().unwrap_err().contains("angle_deg"));

        let mut bad_r = bad_angle.clone();
        bad_r.bends[0].angle_deg = 90.0;
        bad_r.bends[0].inside_radius_mm = -0.5;
        assert!(bad_r.validate().unwrap_err().contains("inside_radius_mm"));

        let mut bad_parent = bad_angle;
        bad_parent.bends[0].angle_deg = 90.0;
        bad_parent.bends[0].parent_flange = "missing".to_owned();
        assert!(
            bad_parent
                .validate()
                .unwrap_err()
                .contains("unknown parent flange")
        );
    }
}
