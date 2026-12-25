//! Typed command payloads for sheet metal base flanges, edge bend flanges,
//! corner relief cutouts, bend-table inspection, and layered flat-pattern DXF export.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::sheet_metal::{
    BaseFlangeSpec, BendDirection, CornerReliefKind, CornerReliefSpec, ReliefEnd, SheetMetalModel,
    default_inside_radius_mm, default_k_factor,
};

/// Parameters for `doc.sheet_base_flange` (constant-thickness planar sheet metal base flange).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetBaseFlangeParams {
    /// Rectangle width along local `+X` in document units (omitted when `points` is provided).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_mm: Option<f64>,
    /// Rectangle height along local `+Y` in document units (omitted when `points` is provided).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_mm: Option<f64>,
    /// Optional explicit CCW outer polygon vertices in millimetres.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
    /// Optional CW interior cutout hole loops in millimetres.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Constant sheet thickness in millimetres (`> 0.0`).
    pub thickness_mm: f64,
    /// Default neutral-axis K-factor in `(0.0, 1.0]` (default `0.40`).
    #[serde(default = "default_k_factor")]
    pub k_factor: f64,
    /// Default inside cylindrical bend radius in millimetres (`>= 0.0`, default `2.0`).
    #[serde(default = "default_inside_radius_mm")]
    pub inside_radius_mm: f64,
    /// Base flange plane (`xy` default, `xz`, or `yz`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<String>,
    /// Optional display name for the created sheet metal feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl SheetBaseFlangeParams {
    /// Convert validated parameters into a base-only [`SheetMetalModel`].
    pub fn to_model(&self) -> Result<SheetMetalModel, String> {
        let model = SheetMetalModel {
            thickness_mm: self.thickness_mm,
            default_k_factor: self.k_factor,
            default_inside_radius_mm: self.inside_radius_mm,
            base: BaseFlangeSpec {
                width_mm: self.width_mm,
                height_mm: self.height_mm,
                points: self.points.clone(),
                holes: self.holes.clone(),
                plane: self.plane.clone(),
            },
            bends: Vec::new(),
        };
        model.validate()?;
        Ok(model)
    }

    /// Validate base flange command parameters.
    pub fn validate(&self) -> Result<(), String> {
        self.to_model().map(|_| ())
    }
}

/// Parameters for `doc.sheet_edge_flange` (cylindrical bend + planar edge flange).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetEdgeFlangeParams {
    /// Target sheet metal feature ID to bend in place.
    pub id: String,
    /// Optional explicit bend / child-flange identifier (defaults to `b1`, `b2`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend_id: Option<String>,
    /// Parent flange ID to attach to (defaults to `"base"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_flange: Option<String>,
    /// Edge selector on `parent_flange` (`pos_x`, `neg_x`, `pos_y`, `neg_y`, `outer`,
    /// `start_side`, `end_side`, or `edge:<index>`).
    pub edge: String,
    /// Bend angle in degrees, strictly in `(0.0, 180.0)`.
    pub angle_deg: f64,
    /// Outer mold-line leg length of the added flange in millimetres (`> OSSB`).
    pub length_mm: f64,
    /// Optional override for inside cylindrical bend radius (`>= 0.0`; defaults to part setting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside_radius_mm: Option<f64>,
    /// Optional override for neutral-axis K-factor (`(0.0, 1.0]`; defaults to part setting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub k_factor: Option<f64>,
    /// Folding direction (`up` or `down`) relative to the parent flange normal.
    #[serde(default)]
    pub direction: BendDirection,
    /// Optional inset distance from the start end of the parent edge (`>= 0.0`).
    #[serde(default)]
    pub start_offset_mm: f64,
    /// Optional inset distance from the end vertex of the parent edge (`>= 0.0`).
    #[serde(default)]
    pub end_offset_mm: f64,
    /// Optional inline corner bend relief applied to this bend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relief: Option<CornerReliefSpec>,
}

impl SheetEdgeFlangeParams {
    /// Validate edge flange command parameters independently of live feature state.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("sheet_edge_flange `id` must not be empty".to_owned());
        }
        if let Some(bend_id) = &self.bend_id {
            if bend_id.trim().is_empty() {
                return Err("sheet_edge_flange `bend_id` must not be empty".to_owned());
            }
            if bend_id == "base" {
                return Err("sheet_edge_flange `bend_id` cannot be `base`".to_owned());
            }
        }
        if self.edge.trim().is_empty() {
            return Err("sheet_edge_flange `edge` selector must not be empty".to_owned());
        }
        if !self.angle_deg.is_finite() || self.angle_deg <= 0.0 || self.angle_deg >= 180.0 {
            return Err(format!(
                "sheet_edge_flange `angle_deg` is {}; bend angle must be finite and strictly in (0, 180)",
                self.angle_deg
            ));
        }
        if !self.length_mm.is_finite() || self.length_mm <= 0.0 {
            return Err(format!(
                "sheet_edge_flange `length_mm` is {}; flange length must be finite and > 0",
                self.length_mm
            ));
        }
        if let Some(r) = self.inside_radius_mm
            && (!r.is_finite() || r < 0.0)
        {
            return Err(format!(
                "sheet_edge_flange `inside_radius_mm` is {r}; inside radius must be finite and >= 0"
            ));
        }
        if let Some(k) = self.k_factor
            && (!k.is_finite() || k <= 0.0 || k > 1.0)
        {
            return Err(format!(
                "sheet_edge_flange `k_factor` is {k}; K-factor must be finite and in (0, 1]"
            ));
        }
        if !self.start_offset_mm.is_finite()
            || self.start_offset_mm < 0.0
            || !self.end_offset_mm.is_finite()
            || self.end_offset_mm < 0.0
        {
            return Err("sheet_edge_flange offsets must be finite and >= 0".to_owned());
        }
        if let Some(relief) = &self.relief {
            relief.validate()?;
        }
        Ok(())
    }
}

/// Parameters for `doc.sheet_corner_relief` (add or update corner bend relief cuts).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetCornerReliefParams {
    /// Target sheet metal feature ID.
    pub id: String,
    /// Optional bend ID to relieve; omit to apply the relief to all bends on the sheet metal part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend_id: Option<String>,
    /// Corner relief cutout kind (`rectangular`, `obround`, or `tear`).
    pub kind: CornerReliefKind,
    /// Optional slot width in millimetres (defaults from sheet thickness).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_mm: Option<f64>,
    /// Optional slot depth past the bend tangent line in millimetres (defaults from bend radius + thickness).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_mm: Option<f64>,
    /// Which bend end(s) receive the relief cutout (`both`, `start`, or `end`).
    #[serde(default)]
    pub end: ReliefEnd,
}

impl SheetCornerReliefParams {
    /// Validate corner relief command parameters.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("sheet_corner_relief `id` must not be empty".to_owned());
        }
        if let Some(bend_id) = &self.bend_id
            && bend_id.trim().is_empty()
        {
            return Err("sheet_corner_relief `bend_id` must not be empty".to_owned());
        }
        if let Some(w) = self.width_mm {
            let ok = match self.kind {
                CornerReliefKind::Tear => w.is_finite() && w >= 0.0,
                CornerReliefKind::Rectangular | CornerReliefKind::Obround => {
                    w.is_finite() && w > 0.0
                }
            };
            if !ok {
                return Err(format!(
                    "sheet_corner_relief `width_mm` ({w}) is invalid for `{}` relief",
                    self.kind.as_str()
                ));
            }
        }
        if let Some(d) = self.depth_mm {
            let ok = match self.kind {
                CornerReliefKind::Tear => d.is_finite() && d >= 0.0,
                CornerReliefKind::Rectangular | CornerReliefKind::Obround => {
                    d.is_finite() && d > 0.0
                }
            };
            if !ok {
                return Err(format!(
                    "sheet_corner_relief `depth_mm` ({d}) is invalid for `{}` relief",
                    self.kind.as_str()
                ));
            }
        }
        Ok(())
    }
}

/// Parameters for read-only `observe.sheet_metal` bend-table and flat-pattern inspection.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveSheetMetalParams {
    /// Target sheet metal feature ID; omit to inspect the selected or latest active feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// Parameters for `doc.export_flat_pattern_dxf` (layered 7-bit ASCII DXF R12 flat-pattern export).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportFlatPatternDxfParams {
    /// Target sheet metal feature ID; omit to export the selected or latest active feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Destination `.dxf` file path. Absent defaults beside the saved document with `.dxf` suffix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_metal_command_payloads_round_trip_and_validate() {
        let base = SheetBaseFlangeParams {
            width_mm: Some(100.0),
            height_mm: Some(50.0),
            points: Vec::new(),
            holes: Vec::new(),
            thickness_mm: 2.0,
            k_factor: 0.40,
            inside_radius_mm: 3.0,
            plane: None,
            name: Some("bracket".to_owned()),
        };
        assert!(base.validate().is_ok());
        let rt: SheetBaseFlangeParams =
            serde_json::from_str(&serde_json::to_string(&base).unwrap()).unwrap();
        assert_eq!(base, rt);

        let edge = SheetEdgeFlangeParams {
            id: "f1".to_owned(),
            bend_id: Some("b1".to_owned()),
            parent_flange: None,
            edge: "pos_x".to_owned(),
            angle_deg: 90.0,
            length_mm: 40.0,
            inside_radius_mm: Some(3.0),
            k_factor: Some(0.40),
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: None,
        };
        assert!(edge.validate().is_ok());

        let relief = SheetCornerReliefParams {
            id: "f1".to_owned(),
            bend_id: Some("b1".to_owned()),
            kind: CornerReliefKind::Obround,
            width_mm: Some(2.0),
            depth_mm: Some(5.0),
            end: ReliefEnd::Both,
        };
        assert!(relief.validate().is_ok());

        let mut bad_edge = edge;
        bad_edge.angle_deg = 0.0;
        assert!(bad_edge.validate().is_err());
    }
}
