//! ISO 15 deep-groove rolling bearing lookup tables (`608`, `6000`–`6208`) and parametric builders.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    StandardPartError, apply_placement, attach_metadata, require_positive, validate_part_name,
};
use crate::part::Part;
use crate::placement::Placement;
use crate::unit::mm;

/// Standard ISO 15 deep-groove ball bearing designations (`608`, `6000`–`6008`, `6200`–`6208`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BearingSeries {
    /// Miniature skateboard / 3D-printer bearing: `8 × 22 × 7 mm`.
    B608,
    /// `10 × 26 × 8 mm`.
    B6000,
    /// `12 × 28 × 8 mm`.
    B6001,
    /// `15 × 32 × 9 mm`.
    B6002,
    /// `17 × 35 × 10 mm`.
    B6003,
    /// `20 × 42 × 12 mm`.
    B6004,
    /// `25 × 47 × 12 mm`.
    B6005,
    /// `30 × 55 × 13 mm`.
    B6006,
    /// `35 × 62 × 14 mm`.
    B6007,
    /// `40 × 68 × 15 mm`.
    B6008,
    /// `10 × 30 × 9 mm`.
    B6200,
    /// `12 × 32 × 10 mm`.
    B6201,
    /// `15 × 35 × 11 mm`.
    B6202,
    /// `17 × 40 × 12 mm`.
    B6203,
    /// `20 × 47 × 14 mm`.
    B6204,
    /// `25 × 52 × 15 mm`.
    B6205,
    /// `30 × 62 × 16 mm`.
    B6206,
    /// `35 × 72 × 17 mm`.
    B6207,
    /// `40 × 80 × 18 mm`.
    B6208,
}

/// Nominal ISO 15 envelope dimensions (`d × D × B`) for a rolling bearing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BearingDimensions {
    /// ISO designation string (e.g. `"608"`, `"6204"`).
    pub designation: &'static str,
    /// Bore diameter `d` (mm).
    pub bore_dia_mm: f64,
    /// Outer diameter `D` (mm).
    pub outer_dia_mm: f64,
    /// Axial width `B` (mm).
    pub width_mm: f64,
}

impl BearingSeries {
    /// All built-in ISO 15 rolling bearing series in deterministic order.
    pub const ALL: [BearingSeries; 19] = [
        BearingSeries::B608,
        BearingSeries::B6000,
        BearingSeries::B6001,
        BearingSeries::B6002,
        BearingSeries::B6003,
        BearingSeries::B6004,
        BearingSeries::B6005,
        BearingSeries::B6006,
        BearingSeries::B6007,
        BearingSeries::B6008,
        BearingSeries::B6200,
        BearingSeries::B6201,
        BearingSeries::B6202,
        BearingSeries::B6203,
        BearingSeries::B6204,
        BearingSeries::B6205,
        BearingSeries::B6206,
        BearingSeries::B6207,
        BearingSeries::B6208,
    ];

    /// Nominal ISO 15 `(d, D, B)` dimensions for this series.
    pub const fn dimensions(self) -> BearingDimensions {
        match self {
            BearingSeries::B608 => BearingDimensions {
                designation: "608",
                bore_dia_mm: 8.0,
                outer_dia_mm: 22.0,
                width_mm: 7.0,
            },
            BearingSeries::B6000 => BearingDimensions {
                designation: "6000",
                bore_dia_mm: 10.0,
                outer_dia_mm: 26.0,
                width_mm: 8.0,
            },
            BearingSeries::B6001 => BearingDimensions {
                designation: "6001",
                bore_dia_mm: 12.0,
                outer_dia_mm: 28.0,
                width_mm: 8.0,
            },
            BearingSeries::B6002 => BearingDimensions {
                designation: "6002",
                bore_dia_mm: 15.0,
                outer_dia_mm: 32.0,
                width_mm: 9.0,
            },
            BearingSeries::B6003 => BearingDimensions {
                designation: "6003",
                bore_dia_mm: 17.0,
                outer_dia_mm: 35.0,
                width_mm: 10.0,
            },
            BearingSeries::B6004 => BearingDimensions {
                designation: "6004",
                bore_dia_mm: 20.0,
                outer_dia_mm: 42.0,
                width_mm: 12.0,
            },
            BearingSeries::B6005 => BearingDimensions {
                designation: "6005",
                bore_dia_mm: 25.0,
                outer_dia_mm: 47.0,
                width_mm: 12.0,
            },
            BearingSeries::B6006 => BearingDimensions {
                designation: "6006",
                bore_dia_mm: 30.0,
                outer_dia_mm: 55.0,
                width_mm: 13.0,
            },
            BearingSeries::B6007 => BearingDimensions {
                designation: "6007",
                bore_dia_mm: 35.0,
                outer_dia_mm: 62.0,
                width_mm: 14.0,
            },
            BearingSeries::B6008 => BearingDimensions {
                designation: "6008",
                bore_dia_mm: 40.0,
                outer_dia_mm: 68.0,
                width_mm: 15.0,
            },
            BearingSeries::B6200 => BearingDimensions {
                designation: "6200",
                bore_dia_mm: 10.0,
                outer_dia_mm: 30.0,
                width_mm: 9.0,
            },
            BearingSeries::B6201 => BearingDimensions {
                designation: "6201",
                bore_dia_mm: 12.0,
                outer_dia_mm: 32.0,
                width_mm: 10.0,
            },
            BearingSeries::B6202 => BearingDimensions {
                designation: "6202",
                bore_dia_mm: 15.0,
                outer_dia_mm: 35.0,
                width_mm: 11.0,
            },
            BearingSeries::B6203 => BearingDimensions {
                designation: "6203",
                bore_dia_mm: 17.0,
                outer_dia_mm: 40.0,
                width_mm: 12.0,
            },
            BearingSeries::B6204 => BearingDimensions {
                designation: "6204",
                bore_dia_mm: 20.0,
                outer_dia_mm: 47.0,
                width_mm: 14.0,
            },
            BearingSeries::B6205 => BearingDimensions {
                designation: "6205",
                bore_dia_mm: 25.0,
                outer_dia_mm: 52.0,
                width_mm: 15.0,
            },
            BearingSeries::B6206 => BearingDimensions {
                designation: "6206",
                bore_dia_mm: 30.0,
                outer_dia_mm: 62.0,
                width_mm: 16.0,
            },
            BearingSeries::B6207 => BearingDimensions {
                designation: "6207",
                bore_dia_mm: 35.0,
                outer_dia_mm: 72.0,
                width_mm: 17.0,
            },
            BearingSeries::B6208 => BearingDimensions {
                designation: "6208",
                bore_dia_mm: 40.0,
                outer_dia_mm: 80.0,
                width_mm: 18.0,
            },
        }
    }

    /// Parse a bearing series designation string such as `"608"`, `"B608"`, or `"6204"`.
    pub fn parse(label: &str) -> Option<Self> {
        let norm = label.trim().strip_prefix('B').unwrap_or(label.trim());
        Self::ALL
            .into_iter()
            .find(|series| series.dimensions().designation == norm)
    }
}

/// Fluent builder for an ISO 15 rolling bearing sitting on `z in [0, width_mm]`.
#[derive(Clone, Debug, PartialEq)]
pub struct BearingBuilder {
    name: String,
    designation: String,
    bore_dia_mm: f64,
    outer_dia_mm: f64,
    width_mm: f64,
    placement: Placement,
}

impl BearingBuilder {
    /// Start a builder from a standard ISO 15 [`BearingSeries`].
    pub fn iso(name: impl Into<String>, series: BearingSeries) -> Self {
        let dims = series.dimensions();
        Self {
            name: name.into(),
            designation: dims.designation.to_owned(),
            bore_dia_mm: dims.bore_dia_mm,
            outer_dia_mm: dims.outer_dia_mm,
            width_mm: dims.width_mm,
            placement: Placement::origin(),
        }
    }

    /// Start a builder from custom `(bore_dia_mm, outer_dia_mm, width_mm)` dimensions.
    pub fn custom(
        name: impl Into<String>,
        bore_dia_mm: f64,
        outer_dia_mm: f64,
        width_mm: f64,
    ) -> Self {
        Self {
            name: name.into(),
            designation: "custom".to_owned(),
            bore_dia_mm,
            outer_dia_mm,
            width_mm,
            placement: Placement::origin(),
        }
    }

    /// Apply a rigid placement transform to the generated part.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Validate parameters and lower to a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        let component = "bearing";
        validate_part_name(component, &self.name)?;
        let bore = require_positive(component, &self.name, "bore_dia_mm", self.bore_dia_mm)?;
        let outer = require_positive(component, &self.name, "outer_dia_mm", self.outer_dia_mm)?;
        let width = require_positive(component, &self.name, "width_mm", self.width_mm)?;

        if outer <= bore {
            return Err(StandardPartError::new(
                component,
                &self.name,
                "outer_dia_mm",
                format!("must be strictly greater than `bore_dia_mm` ({bore}), got {outer}"),
            ));
        }

        let r_bore = 0.5 * bore;
        let r_outer = 0.5 * outer;
        let radial_span = r_outer - r_bore;
        let r_inner_od = r_bore + 0.28 * radial_span;
        let r_outer_id = r_outer - 0.28 * radial_span;
        let shield_overlap = (0.04 * radial_span).min(0.25);
        let shield_h = 0.72 * width;
        let shield_z = 0.5 * (width - shield_h);

        // Inner race + outer race + recessed shield web form one watertight solid with exact
        // `bore_dia_mm × outer_dia_mm × width_mm` bounding envelope and realistic recessed faces.
        let mut part = Part::new(&self.name)
            .revolve("inner_race", r_bore, r_inner_od, r_inner_od, width)
            .revolve("outer_race", r_outer_id, r_outer, r_outer, width)
            .revolve(
                "shield_raw",
                r_inner_od - shield_overlap,
                r_outer_id + shield_overlap,
                r_outer_id + shield_overlap,
                shield_h,
            )
            .place_feature(
                "shield",
                "shield_raw",
                Placement::at(mm(0.0), mm(0.0), mm(shield_z)),
            )
            .union("races", "inner_race", "shield")
            .union("body", "races", "outer_race");

        let mut meta = BTreeMap::new();
        meta.insert("designation".to_owned(), json!(self.designation));
        meta.insert("bore_dia_mm".to_owned(), json!(bore));
        meta.insert("outer_dia_mm".to_owned(), json!(outer));
        meta.insert("width_mm".to_owned(), json!(width));
        attach_metadata(
            &mut part,
            "bearing_spec",
            "cadio.standard.bearing",
            format!("ISO 15 {}", self.designation),
            meta,
        );

        Ok(apply_placement(part, "body", self.placement))
    }
}

/// Build an ISO 15 rolling bearing (e.g. `BearingSeries::B608` -> `8 × 22 × 7 mm`).
pub fn bearing(
    name: &str,
    series: BearingSeries,
    placement: Placement,
) -> Result<Part, StandardPartError> {
    BearingBuilder::iso(name, series).placed(placement).build()
}

/// Build a custom-sized rolling bearing (`bore_dia_mm`, `outer_dia_mm`, `width_mm`).
pub fn custom_bearing(
    name: &str,
    bore_dia_mm: f64,
    outer_dia_mm: f64,
    width_mm: f64,
    placement: Placement,
) -> Result<Part, StandardPartError> {
    BearingBuilder::custom(name, bore_dia_mm, outer_dia_mm, width_mm)
        .placed(placement)
        .build()
}
