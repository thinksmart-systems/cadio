//! Standard `2020`/`3030`/`4040` aluminum T-slot extrusion profile builders.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    StandardPartError, apply_placement, attach_metadata, regular_polygon, require_positive,
    validate_part_name,
};
use crate::part::Part;
use crate::placement::Placement;
use crate::sketch::{Plane, Sketch};

/// Standard modular aluminum T-slot structural framing series.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ExtrusionSeries {
    /// `20 × 20 mm` metric T-slot extrusion (6 mm slot mouth, 5 mm center bore).
    S2020,
    /// `30 × 30 mm` metric T-slot extrusion (8 mm slot mouth, 6.8 mm center bore).
    S3030,
    /// `40 × 40 mm` metric T-slot extrusion (10 mm slot mouth, 10 mm center bore).
    S4040,
}

/// Cross-sectional geometric dimensions for a symmetric 4-slot square T-slot extrusion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtrusionDimensions {
    /// Series designation string (`"2020"`, `"3030"`, `"4040"`, or `"custom"`).
    pub designation: &'static str,
    /// Overall square side width `s` (mm).
    pub profile_size_mm: f64,
    /// Outer corner chamfer setback (mm).
    pub corner_chamfer_mm: f64,
    /// T-slot entrance mouth width (mm).
    pub slot_mouth_mm: f64,
    /// T-slot internal pocket width (mm).
    pub slot_pocket_mm: f64,
    /// Retaining lip thickness from outer face (mm).
    pub lip_thickness_mm: f64,
    /// Depth from outer face to the bottom of the T-slot vertical pocket shoulder (mm).
    pub pocket_shoulder_depth_mm: f64,
    /// Total slot depth from outer face to slot floor (mm).
    pub slot_depth_mm: f64,
    /// Narrowed bottom floor width inside the 45°-beveled T-slot pocket (mm).
    pub slot_floor_width_mm: f64,
    /// Central axial bore diameter (mm).
    pub center_bore_dia_mm: f64,
}

impl ExtrusionSeries {
    /// All built-in aluminum T-slot extrusion series in deterministic order.
    pub const ALL: [ExtrusionSeries; 3] = [
        ExtrusionSeries::S2020,
        ExtrusionSeries::S3030,
        ExtrusionSeries::S4040,
    ];

    /// Nominal cross-sectional dimensions for this extrusion series.
    pub const fn dimensions(self) -> ExtrusionDimensions {
        match self {
            ExtrusionSeries::S2020 => ExtrusionDimensions {
                designation: "2020",
                profile_size_mm: 20.0,
                corner_chamfer_mm: 1.5,
                slot_mouth_mm: 6.0,
                slot_pocket_mm: 10.8,
                lip_thickness_mm: 1.8,
                pocket_shoulder_depth_mm: 3.4,
                slot_depth_mm: 5.5,
                slot_floor_width_mm: 6.6,
                center_bore_dia_mm: 5.0,
            },
            ExtrusionSeries::S3030 => ExtrusionDimensions {
                designation: "3030",
                profile_size_mm: 30.0,
                corner_chamfer_mm: 2.0,
                slot_mouth_mm: 8.0,
                slot_pocket_mm: 16.0,
                lip_thickness_mm: 2.5,
                pocket_shoulder_depth_mm: 5.0,
                slot_depth_mm: 8.5,
                slot_floor_width_mm: 9.0,
                center_bore_dia_mm: 6.8,
            },
            ExtrusionSeries::S4040 => ExtrusionDimensions {
                designation: "4040",
                profile_size_mm: 40.0,
                corner_chamfer_mm: 2.5,
                slot_mouth_mm: 10.0,
                slot_pocket_mm: 21.0,
                lip_thickness_mm: 3.5,
                pocket_shoulder_depth_mm: 7.0,
                slot_depth_mm: 11.5,
                slot_floor_width_mm: 12.0,
                center_bore_dia_mm: 10.0,
            },
        }
    }

    /// Parse an extrusion series label such as `"2020"`, `"S2020"`, `"3030"`, or `"4040"`.
    pub fn parse(label: &str) -> Option<Self> {
        let norm = label.trim().strip_prefix('S').unwrap_or(label.trim());
        Self::ALL
            .into_iter()
            .find(|series| series.dimensions().designation == norm)
    }
}

impl ExtrusionDimensions {
    /// Proportional 4-slot cross-section dimensions scaled to an arbitrary square size `s`.
    pub fn proportional(profile_size_mm: f64) -> Self {
        Self {
            designation: "custom",
            profile_size_mm,
            corner_chamfer_mm: 0.06 * profile_size_mm,
            slot_mouth_mm: 0.28 * profile_size_mm,
            slot_pocket_mm: 0.50 * profile_size_mm,
            lip_thickness_mm: 0.09 * profile_size_mm,
            pocket_shoulder_depth_mm: 0.17 * profile_size_mm,
            slot_depth_mm: 0.275 * profile_size_mm,
            slot_floor_width_mm: 0.32 * profile_size_mm,
            center_bore_dia_mm: 0.25 * profile_size_mm,
        }
    }
}

/// Fluent builder for an aluminum T-slot extrusion running along `+Z` over `z in [0, length_mm]`.
#[derive(Clone, Debug, PartialEq)]
pub struct TSlotExtrusionBuilder {
    name: String,
    dims: ExtrusionDimensions,
    length_mm: f64,
    placement: Placement,
}

impl TSlotExtrusionBuilder {
    /// Start a builder for a standard `2020`/`3030`/`4040` series extrusion of `length_mm`.
    pub fn series(name: impl Into<String>, series: ExtrusionSeries, length_mm: f64) -> Self {
        Self {
            name: name.into(),
            dims: series.dimensions(),
            length_mm,
            placement: Placement::origin(),
        }
    }

    /// Start a builder for a custom-sized square T-slot extrusion (`profile_size_mm × length_mm`).
    pub fn custom(name: impl Into<String>, profile_size_mm: f64, length_mm: f64) -> Self {
        Self {
            name: name.into(),
            dims: ExtrusionDimensions::proportional(profile_size_mm),
            length_mm,
            placement: Placement::origin(),
        }
    }

    /// Apply a rigid placement transform to the generated extrusion.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Validate dimensions and lower to a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        let component = "t_slot_extrusion";
        validate_part_name(component, &self.name)?;
        let s = require_positive(
            component,
            &self.name,
            "profile_size_mm",
            self.dims.profile_size_mm,
        )?;
        let len = require_positive(component, &self.name, "length_mm", self.length_mm)?;

        let half = 0.5 * s;
        let chamfer = self.dims.corner_chamfer_mm;
        let mouth = 0.5 * self.dims.slot_mouth_mm;
        let pocket = 0.5 * self.dims.slot_pocket_mm;
        let floor_w = 0.5 * self.dims.slot_floor_width_mm;
        let lip = half - self.dims.lip_thickness_mm;
        let shoulder = half - self.dims.pocket_shoulder_depth_mm;
        let floor = half - self.dims.slot_depth_mm;
        let bore_radius = 0.5 * self.dims.center_bore_dia_mm;

        // Every vertex `(x, y)` of the top (`+Y`) slot satisfies `|x| < y`, guaranteeing the four
        // symmetric 90°-rotated T-slots stay strictly separated across all four 45° diagonals.
        if !(mouth > 0.0
            && pocket > mouth
            && pocket < half - chamfer
            && pocket < shoulder
            && floor_w > 0.0
            && floor_w < pocket
            && floor_w < floor
            && lip > shoulder
            && shoulder > floor
            && floor > bore_radius + 0.02 * s)
        {
            return Err(StandardPartError::new(
                component,
                &self.name,
                "profile_size_mm",
                "T-slot cross-section proportions self-intersect or collapse wall thickness",
            ));
        }

        let outer = vec![
            // Top (+Y) edge & beveled T-slot
            [half - chamfer, half],
            [mouth, half],
            [mouth, lip],
            [pocket, lip],
            [pocket, shoulder],
            [floor_w, floor],
            [-floor_w, floor],
            [-pocket, shoulder],
            [-pocket, lip],
            [-mouth, lip],
            [-mouth, half],
            [-(half - chamfer), half],
            // Left (-X) edge & beveled T-slot
            [-half, half - chamfer],
            [-half, mouth],
            [-lip, mouth],
            [-lip, pocket],
            [-shoulder, pocket],
            [-floor, floor_w],
            [-floor, -floor_w],
            [-shoulder, -pocket],
            [-lip, -pocket],
            [-lip, -mouth],
            [-half, -mouth],
            [-half, -(half - chamfer)],
            // Bottom (-Y) edge & beveled T-slot
            [-(half - chamfer), -half],
            [-mouth, -half],
            [-mouth, -lip],
            [-pocket, -lip],
            [-pocket, -shoulder],
            [-floor_w, -floor],
            [floor_w, -floor],
            [pocket, -shoulder],
            [pocket, -lip],
            [mouth, -lip],
            [mouth, -half],
            [half - chamfer, -half],
            // Right (+X) edge & beveled T-slot
            [half, -(half - chamfer)],
            [half, -mouth],
            [lip, -mouth],
            [lip, -pocket],
            [shoulder, -pocket],
            [floor, -floor_w],
            [floor, floor_w],
            [shoulder, pocket],
            [lip, pocket],
            [lip, mouth],
            [half, mouth],
            [half, half - chamfer],
        ];
        let mut bore_hole = regular_polygon(24, bore_radius);
        bore_hole.reverse();

        let mut part = Part::new(&self.name).sketch(
            "extrusion",
            Sketch::on(Plane::XY)
                .at(0.5 * len)
                .closed_loop(outer)
                .hole(bore_hole)
                .extrude(0.5 * len, 0.5 * len),
        );

        let mut meta = BTreeMap::new();
        meta.insert("series".to_owned(), json!(self.dims.designation));
        meta.insert("profile_size_mm".to_owned(), json!(s));
        meta.insert("length_mm".to_owned(), json!(len));
        meta.insert("slot_mouth_mm".to_owned(), json!(self.dims.slot_mouth_mm));
        meta.insert(
            "center_bore_dia_mm".to_owned(),
            json!(self.dims.center_bore_dia_mm),
        );
        attach_metadata(
            &mut part,
            "extrusion_spec",
            "cadio.standard.t_slot_extrusion",
            format!("T-Slot {} x {:.1} mm", self.dims.designation, len),
            meta,
        );

        Ok(apply_placement(part, "extrusion", self.placement))
    }
}

/// Build a standard `2020`/`3030`/`4040` aluminum T-slot extrusion of `length_mm` along `+Z`.
pub fn t_slot_extrusion(
    name: &str,
    series: ExtrusionSeries,
    length_mm: f64,
    placement: Placement,
) -> Result<Part, StandardPartError> {
    TSlotExtrusionBuilder::series(name, series, length_mm)
        .placed(placement)
        .build()
}

/// Build a custom square aluminum T-slot extrusion of `profile_size_mm × length_mm`.
pub fn custom_t_slot_extrusion(
    name: &str,
    profile_size_mm: f64,
    length_mm: f64,
    placement: Placement,
) -> Result<Part, StandardPartError> {
    TSlotExtrusionBuilder::custom(name, profile_size_mm, length_mm)
        .placed(placement)
        .build()
}
