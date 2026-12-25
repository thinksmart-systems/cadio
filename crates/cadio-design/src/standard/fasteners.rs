//! ISO metric fastener builders:
//! - ISO 4014 (partial-thread) and ISO 4017 (full-thread) hex bolts
//! - ISO 4762 socket-head cap screws (SHCS)
//! - ISO 4032 style-1 hex nuts
//! - ISO 7089 flat washers

use std::collections::BTreeMap;

use cadio_kernel::thread::{
    Handedness, ThreadMetadata, ThreadMode, ThreadSpec, build_thread, format_iso_designation,
};
use cadio_model::{Body, Tolerance};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::threads::{
    IsoMetricSize, ThreadPitchSeries, append_thread_solid, attach_thread_metadata,
    validate_standard_thread,
};
use super::{
    StandardPartError, apply_placement, attach_metadata, regular_polygon, require_positive,
    validate_part_name,
};
use crate::part::Part;
use crate::placement::Placement;
use crate::sketch::{Plane, Sketch};
use crate::unit::mm;

/// Hex bolt thread-coverage standard (ISO 4014 partially threaded vs ISO 4017 fully threaded).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum FastenerStandard {
    /// ISO 4014 hexagon head bolt (partially threaded shank with smooth grip under head).
    Iso4014,
    /// ISO 4017 hexagon head screw (threaded full length to the head bearing face).
    #[default]
    Iso4017,
}

impl FastenerStandard {
    /// Canonical standard identifier label.
    pub fn label(self) -> &'static str {
        match self {
            FastenerStandard::Iso4014 => "ISO 4014",
            FastenerStandard::Iso4017 => "ISO 4017",
        }
    }
}

/// Standard ISO 4014 thread length `b` as a function of nominal diameter `d` and shank length `l`.
fn iso_4014_thread_length(d: f64, length: f64) -> f64 {
    let raw = if length <= 125.0 {
        2.0 * d + 6.0
    } else if length <= 200.0 {
        2.0 * d + 12.0
    } else {
        2.0 * d + 25.0
    };
    raw.min(length)
}

/// Fluent builder for an ISO 4014 / ISO 4017 metric hex bolt.
///
/// The bearing surface under the hex head sits at `z = 0`, the hex head extends upward to
/// `z = head_height_mm`, and the shank extends downward to `z = -length_mm`.
#[derive(Clone, Debug, PartialEq)]
pub struct HexBoltBuilder {
    name: String,
    standard: FastenerStandard,
    nominal_diameter_mm: f64,
    pitch_mm: f64,
    length_mm: f64,
    across_flats_mm: f64,
    head_height_mm: f64,
    thread_mode: ThreadMode,
    handedness: Handedness,
    lead_in_turns: f64,
    lead_out_turns: f64,
    placement: Placement,
}

impl HexBoltBuilder {
    /// Start an ISO 4017 full-thread metric hex bolt builder from [`IsoMetricSize`] and `length_mm`.
    pub fn iso(name: impl Into<String>, size: IsoMetricSize, length_mm: f64) -> Self {
        let dims = size.dimensions();
        Self {
            name: name.into(),
            standard: FastenerStandard::Iso4017,
            nominal_diameter_mm: dims.nominal_diameter_mm,
            pitch_mm: dims.coarse_pitch_mm,
            length_mm,
            across_flats_mm: dims.hex_across_flats_mm,
            head_height_mm: dims.hex_head_height_mm,
            thread_mode: ThreadMode::Cosmetic,
            handedness: Handedness::Right,
            lead_in_turns: 0.5,
            lead_out_turns: 0.5,
            placement: Placement::origin(),
        }
    }

    /// Start an ISO 4014 partial-thread metric hex bolt builder.
    pub fn iso_4014(name: impl Into<String>, size: IsoMetricSize, length_mm: f64) -> Self {
        Self::iso(name, size, length_mm).standard(FastenerStandard::Iso4014)
    }

    /// Start an ISO 4017 full-thread metric hex bolt builder.
    pub fn iso_4017(name: impl Into<String>, size: IsoMetricSize, length_mm: f64) -> Self {
        Self::iso(name, size, length_mm).standard(FastenerStandard::Iso4017)
    }

    /// Start a custom-dimensioned hex bolt builder.
    pub fn custom(
        name: impl Into<String>,
        nominal_diameter_mm: f64,
        pitch_mm: f64,
        length_mm: f64,
        across_flats_mm: f64,
        head_height_mm: f64,
    ) -> Self {
        Self {
            name: name.into(),
            standard: FastenerStandard::Iso4017,
            nominal_diameter_mm,
            pitch_mm,
            length_mm,
            across_flats_mm,
            head_height_mm,
            thread_mode: ThreadMode::Cosmetic,
            handedness: Handedness::Right,
            lead_in_turns: 0.5,
            lead_out_turns: 0.5,
            placement: Placement::origin(),
        }
    }

    /// Select ISO 4014 (partial thread) or ISO 4017 (full thread).
    pub fn standard(mut self, standard: FastenerStandard) -> Self {
        self.standard = standard;
        self
    }

    /// Select ISO 262 pitch series for a known size, or an explicit custom pitch.
    pub fn pitch_series(mut self, size: IsoMetricSize, series: ThreadPitchSeries) -> Self {
        self.pitch_mm = size.pitch_mm(series);
        self
    }

    /// Override the thread pitch in millimetres.
    pub fn pitch_mm(mut self, pitch_mm: f64) -> Self {
        self.pitch_mm = pitch_mm;
        self
    }

    /// Select [`ThreadMode::TrueHelical`] or [`ThreadMode::Cosmetic`].
    pub fn thread_mode(mut self, mode: ThreadMode) -> Self {
        self.thread_mode = mode;
        self
    }

    /// Select [`Handedness::Right`] or [`Handedness::Left`].
    pub fn handedness(mut self, handedness: Handedness) -> Self {
        self.handedness = handedness;
        self
    }

    /// Set lead-in runout ramp duration in turns (`>= 0.0`).
    pub fn lead_in_turns(mut self, turns: f64) -> Self {
        self.lead_in_turns = turns;
        self
    }

    /// Set lead-out runout ramp duration in turns (`>= 0.0`).
    pub fn lead_out_turns(mut self, turns: f64) -> Self {
        self.lead_out_turns = turns;
        self
    }

    /// Apply a rigid placement transform.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Derived ISO 68-1 thread specification for the bolt's threaded shank portion.
    pub fn thread_spec(&self) -> ThreadSpec {
        let thread_len = match self.standard {
            FastenerStandard::Iso4014 => {
                iso_4014_thread_length(self.nominal_diameter_mm, self.length_mm)
            }
            FastenerStandard::Iso4017 => self.length_mm,
        };
        ThreadSpec {
            nominal_diameter_mm: self.nominal_diameter_mm,
            pitch_mm: self.pitch_mm,
            length_mm: thread_len,
            handedness: self.handedness,
            mode: self.thread_mode,
            lead_in_turns: self.lead_in_turns,
            lead_out_turns: self.lead_out_turns,
        }
    }

    /// Validate parameters and return structured [`ThreadMetadata`].
    pub fn thread_metadata(&self) -> Result<ThreadMetadata, StandardPartError> {
        self.validate()?;
        self.thread_spec().metadata().map_err(|err| {
            StandardPartError::new("hex_bolt", &self.name, "pitch_mm", err.to_string())
        })
    }

    fn validate(&self) -> Result<(), StandardPartError> {
        let component = "hex_bolt";
        validate_part_name(component, &self.name)?;
        let d = require_positive(
            component,
            &self.name,
            "nominal_diameter_mm",
            self.nominal_diameter_mm,
        )?;
        require_positive(component, &self.name, "length_mm", self.length_mm)?;
        let af = require_positive(
            component,
            &self.name,
            "across_flats_mm",
            self.across_flats_mm,
        )?;
        require_positive(component, &self.name, "head_height_mm", self.head_height_mm)?;
        if af <= d {
            return Err(StandardPartError::new(
                component,
                &self.name,
                "across_flats_mm",
                format!("across_flats_mm ({af}) must exceed nominal_diameter_mm ({d})"),
            ));
        }
        validate_standard_thread(component, &self.name, &self.thread_spec())?;
        Ok(())
    }

    /// Build the exact kernel B-Rep [`Body`] for the threaded shank using `cadio_kernel::thread`.
    pub fn build_thread_body(&self, tolerance: Tolerance) -> Result<Body, StandardPartError> {
        self.validate()?;
        build_thread(&self.thread_spec(), tolerance).map_err(|err| {
            StandardPartError::new("hex_bolt", &self.name, "geometry", err.to_string())
        })
    }

    /// Validate parameters and lower to a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        self.validate()?;
        let t_spec = self.thread_spec();
        let profile = validate_standard_thread("hex_bolt", &self.name, &t_spec)?;
        let meta = t_spec.metadata().map_err(|err| {
            StandardPartError::new("hex_bolt", &self.name, "pitch_mm", err.to_string())
        })?;
        let designation = format_iso_designation(self.nominal_diameter_mm, self.pitch_mm);

        let head_radius = self.across_flats_mm / 3.0_f64.sqrt();
        let hex_pts = regular_polygon(6, head_radius);
        let head_h = self.head_height_mm;
        let overlap = 0.5 * head_h;

        let mut part = Part::new(&self.name).sketch(
            "head",
            Sketch::on(Plane::XY)
                .at(0.5 * head_h)
                .closed_loop(hex_pts)
                .extrude(0.5 * head_h, 0.5 * head_h),
        );

        let shank_feature = match self.thread_mode {
            ThreadMode::Cosmetic => {
                let shank_total = self.length_mm + overlap;
                let shank_center_z = -self.length_mm + 0.5 * shank_total;
                part = part
                    .cylinder_named(
                        "shank_raw",
                        &designation,
                        0.5 * self.nominal_diameter_mm,
                        shank_total,
                    )
                    .place_feature(
                        "shank",
                        "shank_raw",
                        Placement::at(mm(0.0), mm(0.0), mm(shank_center_z)),
                    )
                    .union("body", "head", "shank");
                "body"
            }
            ThreadMode::TrueHelical => {
                // Connect the helical thread shank cleanly across a planar horizontal face
                // (never tangent to a minor-radius cylinder) so boolean union is transverse.
                let grip_len = (self.length_mm - t_spec.length_mm).max(0.0);
                let thread_z_bot = -self.length_mm;
                if grip_len > 1e-6 {
                    let grip_total = grip_len + overlap;
                    let grip_mid = -grip_len + 0.5 * grip_total;
                    let stub = (0.35 * self.pitch_mm).min(0.5 * grip_len);
                    part = part
                        .cylinder("grip_raw", 0.5 * self.nominal_diameter_mm, grip_total)
                        .place_feature(
                            "grip",
                            "grip_raw",
                            Placement::at(mm(0.0), mm(0.0), mm(grip_mid)),
                        )
                        .union("head_grip", "head", "grip");
                    part =
                        append_thread_solid(part, "thread", &t_spec, &profile, thread_z_bot, stub);
                    part = part.union("body", "head_grip", "thread");
                } else {
                    let stub = 0.4 * head_h;
                    part =
                        append_thread_solid(part, "thread", &t_spec, &profile, thread_z_bot, stub);
                    part = part.union("body", "head", "thread");
                }
                "body"
            }
        };

        let mut bolt_meta = BTreeMap::new();
        bolt_meta.insert("standard".to_owned(), json!(self.standard.label()));
        bolt_meta.insert("designation".to_owned(), json!(designation));
        bolt_meta.insert(
            "nominal_diameter_mm".to_owned(),
            json!(self.nominal_diameter_mm),
        );
        bolt_meta.insert("pitch_mm".to_owned(), json!(self.pitch_mm));
        bolt_meta.insert("length_mm".to_owned(), json!(self.length_mm));
        bolt_meta.insert("across_flats_mm".to_owned(), json!(self.across_flats_mm));
        bolt_meta.insert("head_height_mm".to_owned(), json!(self.head_height_mm));
        bolt_meta.insert("thread_mode".to_owned(), json!(self.thread_mode.label()));
        attach_metadata(
            &mut part,
            "fastener_spec",
            "cadio.standard.hex_bolt",
            format!(
                "{} {designation} x {:.1}",
                self.standard.label(),
                self.length_mm
            ),
            bolt_meta,
        );
        attach_thread_metadata(&mut part, &meta);

        Ok(apply_placement(part, shank_feature, self.placement))
    }
}

/// Fluent builder for an ISO 4762 socket-head cap screw (SHCS).
///
/// The bearing face sits at `z = 0`, the cylindrical socketed head extends to `z = head_height_mm`,
/// and the threaded shank extends downward to `z = -length_mm`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShcsBuilder {
    name: String,
    nominal_diameter_mm: f64,
    pitch_mm: f64,
    length_mm: f64,
    head_dia_mm: f64,
    head_height_mm: f64,
    socket_width_mm: f64,
    thread_mode: ThreadMode,
    handedness: Handedness,
    lead_in_turns: f64,
    lead_out_turns: f64,
    placement: Placement,
}

impl ShcsBuilder {
    /// Start an ISO 4762 SHCS builder from [`IsoMetricSize`] and nominal shank `length_mm`.
    pub fn iso(name: impl Into<String>, size: IsoMetricSize, length_mm: f64) -> Self {
        let dims = size.dimensions();
        Self {
            name: name.into(),
            nominal_diameter_mm: dims.nominal_diameter_mm,
            pitch_mm: dims.coarse_pitch_mm,
            length_mm,
            head_dia_mm: dims.shcs_head_dia_mm,
            head_height_mm: dims.shcs_head_height_mm,
            socket_width_mm: dims.shcs_socket_width_mm,
            thread_mode: ThreadMode::Cosmetic,
            handedness: Handedness::Right,
            lead_in_turns: 0.5,
            lead_out_turns: 0.5,
            placement: Placement::origin(),
        }
    }

    /// Override thread pitch in millimetres.
    pub fn pitch_mm(mut self, pitch_mm: f64) -> Self {
        self.pitch_mm = pitch_mm;
        self
    }

    /// Select [`ThreadMode::TrueHelical`] or [`ThreadMode::Cosmetic`].
    pub fn thread_mode(mut self, mode: ThreadMode) -> Self {
        self.thread_mode = mode;
        self
    }

    /// Select [`Handedness::Right`] or [`Handedness::Left`].
    pub fn handedness(mut self, handedness: Handedness) -> Self {
        self.handedness = handedness;
        self
    }

    /// Set lead-in runout turns.
    pub fn lead_in_turns(mut self, turns: f64) -> Self {
        self.lead_in_turns = turns;
        self
    }

    /// Set lead-out runout turns.
    pub fn lead_out_turns(mut self, turns: f64) -> Self {
        self.lead_out_turns = turns;
        self
    }

    /// Apply rigid placement.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Build the [`ThreadSpec`] for the screw shank.
    pub fn thread_spec(&self) -> ThreadSpec {
        ThreadSpec {
            nominal_diameter_mm: self.nominal_diameter_mm,
            pitch_mm: self.pitch_mm,
            length_mm: self.length_mm,
            handedness: self.handedness,
            mode: self.thread_mode,
            lead_in_turns: self.lead_in_turns,
            lead_out_turns: self.lead_out_turns,
        }
    }

    /// Validate parameters and lower to a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        let component = "socket_head_cap_screw";
        validate_part_name(component, &self.name)?;
        let d = require_positive(
            component,
            &self.name,
            "nominal_diameter_mm",
            self.nominal_diameter_mm,
        )?;
        let len = require_positive(component, &self.name, "length_mm", self.length_mm)?;
        let hd = require_positive(component, &self.name, "head_dia_mm", self.head_dia_mm)?;
        let hh = require_positive(component, &self.name, "head_height_mm", self.head_height_mm)?;
        let sw = require_positive(
            component,
            &self.name,
            "socket_width_mm",
            self.socket_width_mm,
        )?;

        if hd <= d {
            return Err(StandardPartError::new(
                component,
                &self.name,
                "head_dia_mm",
                format!("head_dia_mm ({hd}) must exceed nominal_diameter_mm ({d})"),
            ));
        }
        let socket_radius = sw / 3.0_f64.sqrt();
        if 2.0 * socket_radius >= hd {
            return Err(StandardPartError::new(
                component,
                &self.name,
                "socket_width_mm",
                format!(
                    "hex socket circumdiameter ({:.3}) exceeds head_dia_mm ({hd})",
                    2.0 * socket_radius
                ),
            ));
        }
        let t_spec = self.thread_spec();
        let profile = validate_standard_thread(component, &self.name, &t_spec)?;
        let meta = t_spec.metadata().map_err(|err| {
            StandardPartError::new(component, &self.name, "pitch_mm", err.to_string())
        })?;
        let designation = format_iso_designation(d, self.pitch_mm);

        let socket_depth = 0.6 * hh;
        let socket_ext = socket_depth + 1.0;
        let head_pts = regular_polygon(32, 0.5 * hd);
        let hex_pts = regular_polygon(6, socket_radius);
        let overlap = 0.25 * hh;

        let mut part = Part::new(&self.name)
            .sketch(
                "head",
                Sketch::on(Plane::XY)
                    .at(0.5 * hh)
                    .closed_loop(head_pts)
                    .extrude(0.5 * hh, 0.5 * hh),
            )
            .sketch(
                "socket",
                Sketch::on(Plane::XY)
                    .at(hh - socket_depth + 0.5 * socket_ext)
                    .closed_loop(hex_pts)
                    .extrude(0.5 * socket_ext, 0.5 * socket_ext),
            )
            .subtract("head_socketed", "head", "socket");

        match self.thread_mode {
            ThreadMode::Cosmetic => {
                let shaft_total = len + overlap;
                let shaft_center_z = -len + 0.5 * shaft_total;
                part = part
                    .cylinder_named("shank_raw", &designation, 0.5 * d, shaft_total)
                    .place_feature(
                        "shank",
                        "shank_raw",
                        Placement::at(mm(0.0), mm(0.0), mm(shaft_center_z)),
                    )
                    .union("body", "head_socketed", "shank");
            }
            ThreadMode::TrueHelical => {
                let stub = 0.2 * hh;
                part = append_thread_solid(part, "thread", &t_spec, &profile, -len, stub);
                part = part.union("body", "head_socketed", "thread");
            }
        }

        attach_thread_metadata(&mut part, &meta);
        Ok(apply_placement(part, "body", self.placement))
    }
}

/// Fluent builder for an ISO 4032 style-1 metric hex nut (`z in [0, height_mm]`).
#[derive(Clone, Debug, PartialEq)]
pub struct HexNutBuilder {
    name: String,
    nominal_diameter_mm: f64,
    pitch_mm: f64,
    across_flats_mm: f64,
    height_mm: f64,
    placement: Placement,
}

impl HexNutBuilder {
    /// Start an ISO 4032 hex nut builder from [`IsoMetricSize`].
    pub fn iso(name: impl Into<String>, size: IsoMetricSize) -> Self {
        let dims = size.dimensions();
        Self {
            name: name.into(),
            nominal_diameter_mm: dims.nominal_diameter_mm,
            pitch_mm: dims.coarse_pitch_mm,
            across_flats_mm: dims.hex_across_flats_mm,
            height_mm: dims.nut_height_mm,
            placement: Placement::origin(),
        }
    }

    /// Start a custom hex nut builder.
    pub fn custom(
        name: impl Into<String>,
        nominal_diameter_mm: f64,
        pitch_mm: f64,
        across_flats_mm: f64,
        height_mm: f64,
    ) -> Self {
        Self {
            name: name.into(),
            nominal_diameter_mm,
            pitch_mm,
            across_flats_mm,
            height_mm,
            placement: Placement::origin(),
        }
    }

    /// Override thread pitch in millimetres.
    pub fn pitch_mm(mut self, pitch_mm: f64) -> Self {
        self.pitch_mm = pitch_mm;
        self
    }

    /// Override across-flats width `s` in millimetres.
    pub fn across_flats_mm(mut self, across_flats_mm: f64) -> Self {
        self.across_flats_mm = across_flats_mm;
        self
    }

    /// Override nut axial height `m` in millimetres.
    pub fn height_mm(mut self, height_mm: f64) -> Self {
        self.height_mm = height_mm;
        self
    }

    /// Apply rigid placement.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Validate parameters and lower to a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        let component = "hex_nut";
        validate_part_name(component, &self.name)?;
        let d = require_positive(
            component,
            &self.name,
            "nominal_diameter_mm",
            self.nominal_diameter_mm,
        )?;
        let af = require_positive(
            component,
            &self.name,
            "across_flats_mm",
            self.across_flats_mm,
        )?;
        let h = require_positive(component, &self.name, "height_mm", self.height_mm)?;
        if af <= d {
            return Err(StandardPartError::new(
                component,
                &self.name,
                "across_flats_mm",
                format!("across_flats_mm ({af}) must exceed nominal_diameter_mm ({d})"),
            ));
        }

        let t_spec = ThreadSpec::iso_metric(d, self.pitch_mm, h).with_mode(ThreadMode::Cosmetic);
        let profile = validate_standard_thread(component, &self.name, &t_spec)?;
        let designation = format_iso_designation(d, self.pitch_mm);

        let hex_radius = af / 3.0_f64.sqrt();
        let hex_pts = regular_polygon(6, hex_radius);
        let bore_radius = profile.minor_radius_mm();

        // Exact hex outer prism minus exact cylindrical minor-diameter bore.
        let mut part = Part::new(&self.name)
            .sketch(
                "hex_blank",
                Sketch::on(Plane::XY)
                    .at(0.5 * h)
                    .closed_loop(hex_pts)
                    .extrude(0.5 * h, 0.5 * h),
            )
            .cylinder("bore_raw", bore_radius, h + 2.0)
            .place_feature(
                "bore",
                "bore_raw",
                Placement::at(mm(0.0), mm(0.0), mm(0.5 * h)),
            )
            .subtract("body", "hex_blank", "bore");

        let mut meta = BTreeMap::new();
        meta.insert("standard".to_owned(), json!("ISO 4032"));
        meta.insert("designation".to_owned(), json!(designation));
        meta.insert("nominal_diameter_mm".to_owned(), json!(d));
        meta.insert("pitch_mm".to_owned(), json!(self.pitch_mm));
        meta.insert(
            "minor_diameter_mm".to_owned(),
            json!(profile.minor_diameter_mm),
        );
        meta.insert("across_flats_mm".to_owned(), json!(af));
        meta.insert("height_mm".to_owned(), json!(h));
        attach_metadata(
            &mut part,
            "nut_spec",
            "cadio.standard.hex_nut",
            format!("ISO 4032 {designation}"),
            meta,
        );

        Ok(apply_placement(part, "body", self.placement))
    }
}

/// Fluent builder for an ISO 7089 flat washer (`z in [0, thickness_mm]`).
#[derive(Clone, Debug, PartialEq)]
pub struct WasherBuilder {
    name: String,
    designation: String,
    inner_dia_mm: f64,
    outer_dia_mm: f64,
    thickness_mm: f64,
    placement: Placement,
}

impl WasherBuilder {
    /// Start an ISO 7089 flat washer builder from [`IsoMetricSize`].
    pub fn iso(name: impl Into<String>, size: IsoMetricSize) -> Self {
        let dims = size.dimensions();
        Self {
            name: name.into(),
            designation: dims.label.to_owned(),
            inner_dia_mm: dims.washer_inner_dia_mm,
            outer_dia_mm: dims.washer_outer_dia_mm,
            thickness_mm: dims.washer_thickness_mm,
            placement: Placement::origin(),
        }
    }

    /// Start a custom flat washer builder.
    pub fn custom(
        name: impl Into<String>,
        inner_dia_mm: f64,
        outer_dia_mm: f64,
        thickness_mm: f64,
    ) -> Self {
        Self {
            name: name.into(),
            designation: "custom".to_owned(),
            inner_dia_mm,
            outer_dia_mm,
            thickness_mm,
            placement: Placement::origin(),
        }
    }

    /// Apply rigid placement.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Validate dimensions and lower to a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        let component = "washer";
        validate_part_name(component, &self.name)?;
        let id = require_positive(component, &self.name, "inner_dia_mm", self.inner_dia_mm)?;
        let od = require_positive(component, &self.name, "outer_dia_mm", self.outer_dia_mm)?;
        let t = require_positive(component, &self.name, "thickness_mm", self.thickness_mm)?;
        if od <= id {
            return Err(StandardPartError::new(
                component,
                &self.name,
                "outer_dia_mm",
                format!("outer_dia_mm ({od}) must exceed inner_dia_mm ({id})"),
            ));
        }

        let mut part = Part::new(&self.name).revolve("ring", 0.5 * id, 0.5 * od, 0.5 * od, t);
        let mut meta = BTreeMap::new();
        meta.insert("standard".to_owned(), json!("ISO 7089"));
        meta.insert("size".to_owned(), json!(self.designation));
        meta.insert("inner_dia_mm".to_owned(), json!(id));
        meta.insert("outer_dia_mm".to_owned(), json!(od));
        meta.insert("thickness_mm".to_owned(), json!(t));
        attach_metadata(
            &mut part,
            "washer_spec",
            "cadio.standard.washer",
            format!("ISO 7089 {}", self.designation),
            meta,
        );
        Ok(apply_placement(part, "ring", self.placement))
    }
}

/// Start an ISO 4017 hex bolt builder for `size` and shank `length_mm`.
pub fn hex_bolt(name: &str, size: IsoMetricSize, length_mm: f64) -> HexBoltBuilder {
    HexBoltBuilder::iso(name, size, length_mm)
}

/// Start a custom hex bolt builder.
pub fn hex_bolt_custom(
    name: &str,
    nominal_diameter_mm: f64,
    pitch_mm: f64,
    length_mm: f64,
    across_flats_mm: f64,
    head_height_mm: f64,
) -> HexBoltBuilder {
    HexBoltBuilder::custom(
        name,
        nominal_diameter_mm,
        pitch_mm,
        length_mm,
        across_flats_mm,
        head_height_mm,
    )
}

/// Start an ISO 4762 socket-head cap screw builder.
pub fn socket_head_cap_screw(name: &str, size: IsoMetricSize, length_mm: f64) -> ShcsBuilder {
    ShcsBuilder::iso(name, size, length_mm)
}

/// Start an ISO 4032 hex nut builder.
pub fn hex_nut(name: &str, size: IsoMetricSize) -> HexNutBuilder {
    HexNutBuilder::iso(name, size)
}

/// Start a custom hex nut builder.
pub fn hex_nut_custom(
    name: &str,
    nominal_diameter_mm: f64,
    pitch_mm: f64,
    across_flats_mm: f64,
    height_mm: f64,
) -> HexNutBuilder {
    HexNutBuilder::custom(
        name,
        nominal_diameter_mm,
        pitch_mm,
        across_flats_mm,
        height_mm,
    )
}

/// Start an ISO 7089 flat washer builder.
pub fn washer(name: &str, size: IsoMetricSize) -> WasherBuilder {
    WasherBuilder::iso(name, size)
}

/// Start a custom flat washer builder.
pub fn washer_custom(
    name: &str,
    inner_dia_mm: f64,
    outer_dia_mm: f64,
    thickness_mm: f64,
) -> WasherBuilder {
    WasherBuilder::custom(name, inner_dia_mm, outer_dia_mm, thickness_mm)
}
