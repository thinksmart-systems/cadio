//! ISO 261/262 metric screw thread tables (`M2`–`M24`) and external thread part builders.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use cadio_kernel::thread::{
    Handedness, Iso68Profile, ThreadMetadata, ThreadMode, ThreadSpec, build_thread,
    format_iso_designation,
};
use cadio_model::{Body, Tolerance};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    StandardPartError, apply_placement, attach_metadata, require_non_negative, require_positive,
    validate_part_name,
};
use crate::part::{LoftSection, Part};
use crate::placement::Placement;
use crate::unit::mm;

/// Standard ISO 261/262 metric thread nominal diameters (`M2` through `M24`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum IsoMetricSize {
    M2,
    M2_5,
    M3,
    M4,
    M5,
    M6,
    M8,
    M10,
    M12,
    M16,
    M20,
    M24,
}

/// ISO 262 pitch selection (standard coarse, fine, or explicit custom pitch in mm).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum ThreadPitchSeries {
    /// Standard ISO 262 coarse pitch series.
    #[default]
    Coarse,
    /// Standard ISO 262 fine pitch series.
    Fine,
    /// Explicit custom pitch in millimetres.
    Custom(f64),
}

/// Complete ISO 261/262, ISO 4014/4017, ISO 4762, ISO 4032, and ISO 7089 nominal dimensions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoMetricDimensions {
    /// Designation label (e.g. `"M8"`).
    pub label: &'static str,
    /// Nominal major diameter `d` (mm).
    pub nominal_diameter_mm: f64,
    /// ISO 262 coarse pitch `P` (mm).
    pub coarse_pitch_mm: f64,
    /// ISO 262 fine pitch `P_fine` (mm).
    pub fine_pitch_mm: f64,
    /// ISO 4014/4017 hex bolt across-flats `s` (mm).
    pub hex_across_flats_mm: f64,
    /// ISO 4014/4017 hex bolt head height `k` (mm).
    pub hex_head_height_mm: f64,
    /// ISO 4762 socket-head cap screw cylindrical head diameter `dk` (mm).
    pub shcs_head_dia_mm: f64,
    /// ISO 4762 socket-head cap screw head height `k` (mm).
    pub shcs_head_height_mm: f64,
    /// ISO 4762 socket-head cap screw hex drive across-flats `s` (mm).
    pub shcs_socket_width_mm: f64,
    /// ISO 4032 style-1 hex nut height `m` (mm).
    pub nut_height_mm: f64,
    /// ISO 7089 flat washer inner clearance diameter `d1` (mm).
    pub washer_inner_dia_mm: f64,
    /// ISO 7089 flat washer outer diameter `d2` (mm).
    pub washer_outer_dia_mm: f64,
    /// ISO 7089 flat washer nominal thickness `h` (mm).
    pub washer_thickness_mm: f64,
}

impl IsoMetricSize {
    /// All 12 built-in ISO metric sizes in ascending order (`M2`..`M24`).
    pub const ALL: [IsoMetricSize; 12] = [
        IsoMetricSize::M2,
        IsoMetricSize::M2_5,
        IsoMetricSize::M3,
        IsoMetricSize::M4,
        IsoMetricSize::M5,
        IsoMetricSize::M6,
        IsoMetricSize::M8,
        IsoMetricSize::M10,
        IsoMetricSize::M12,
        IsoMetricSize::M16,
        IsoMetricSize::M20,
        IsoMetricSize::M24,
    ];

    /// Standard ISO table dimensions for this metric size.
    pub const fn dimensions(self) -> IsoMetricDimensions {
        match self {
            IsoMetricSize::M2 => IsoMetricDimensions {
                label: "M2",
                nominal_diameter_mm: 2.0,
                coarse_pitch_mm: 0.4,
                fine_pitch_mm: 0.25,
                hex_across_flats_mm: 4.0,
                hex_head_height_mm: 1.4,
                shcs_head_dia_mm: 3.8,
                shcs_head_height_mm: 2.0,
                shcs_socket_width_mm: 1.5,
                nut_height_mm: 1.6,
                washer_inner_dia_mm: 2.2,
                washer_outer_dia_mm: 5.0,
                washer_thickness_mm: 0.3,
            },
            IsoMetricSize::M2_5 => IsoMetricDimensions {
                label: "M2.5",
                nominal_diameter_mm: 2.5,
                coarse_pitch_mm: 0.45,
                fine_pitch_mm: 0.35,
                hex_across_flats_mm: 5.0,
                hex_head_height_mm: 1.7,
                shcs_head_dia_mm: 4.5,
                shcs_head_height_mm: 2.5,
                shcs_socket_width_mm: 2.0,
                nut_height_mm: 2.0,
                washer_inner_dia_mm: 2.7,
                washer_outer_dia_mm: 6.0,
                washer_thickness_mm: 0.5,
            },
            IsoMetricSize::M3 => IsoMetricDimensions {
                label: "M3",
                nominal_diameter_mm: 3.0,
                coarse_pitch_mm: 0.5,
                fine_pitch_mm: 0.35,
                hex_across_flats_mm: 5.5,
                hex_head_height_mm: 2.0,
                shcs_head_dia_mm: 5.5,
                shcs_head_height_mm: 3.0,
                shcs_socket_width_mm: 2.5,
                nut_height_mm: 2.4,
                washer_inner_dia_mm: 3.2,
                washer_outer_dia_mm: 7.0,
                washer_thickness_mm: 0.5,
            },
            IsoMetricSize::M4 => IsoMetricDimensions {
                label: "M4",
                nominal_diameter_mm: 4.0,
                coarse_pitch_mm: 0.7,
                fine_pitch_mm: 0.5,
                hex_across_flats_mm: 7.0,
                hex_head_height_mm: 2.8,
                shcs_head_dia_mm: 7.0,
                shcs_head_height_mm: 4.0,
                shcs_socket_width_mm: 3.0,
                nut_height_mm: 3.2,
                washer_inner_dia_mm: 4.3,
                washer_outer_dia_mm: 9.0,
                washer_thickness_mm: 0.8,
            },
            IsoMetricSize::M5 => IsoMetricDimensions {
                label: "M5",
                nominal_diameter_mm: 5.0,
                coarse_pitch_mm: 0.8,
                fine_pitch_mm: 0.5,
                hex_across_flats_mm: 8.0,
                hex_head_height_mm: 3.5,
                shcs_head_dia_mm: 8.5,
                shcs_head_height_mm: 5.0,
                shcs_socket_width_mm: 4.0,
                nut_height_mm: 4.7,
                washer_inner_dia_mm: 5.3,
                washer_outer_dia_mm: 10.0,
                washer_thickness_mm: 1.0,
            },
            IsoMetricSize::M6 => IsoMetricDimensions {
                label: "M6",
                nominal_diameter_mm: 6.0,
                coarse_pitch_mm: 1.0,
                fine_pitch_mm: 0.75,
                hex_across_flats_mm: 10.0,
                hex_head_height_mm: 4.0,
                shcs_head_dia_mm: 10.0,
                shcs_head_height_mm: 6.0,
                shcs_socket_width_mm: 5.0,
                nut_height_mm: 5.2,
                washer_inner_dia_mm: 6.4,
                washer_outer_dia_mm: 12.0,
                washer_thickness_mm: 1.6,
            },
            IsoMetricSize::M8 => IsoMetricDimensions {
                label: "M8",
                nominal_diameter_mm: 8.0,
                coarse_pitch_mm: 1.25,
                fine_pitch_mm: 1.0,
                hex_across_flats_mm: 13.0,
                hex_head_height_mm: 5.3,
                shcs_head_dia_mm: 13.0,
                shcs_head_height_mm: 8.0,
                shcs_socket_width_mm: 6.0,
                nut_height_mm: 6.8,
                washer_inner_dia_mm: 8.4,
                washer_outer_dia_mm: 16.0,
                washer_thickness_mm: 1.6,
            },
            IsoMetricSize::M10 => IsoMetricDimensions {
                label: "M10",
                nominal_diameter_mm: 10.0,
                coarse_pitch_mm: 1.5,
                fine_pitch_mm: 1.25,
                hex_across_flats_mm: 16.0,
                hex_head_height_mm: 6.4,
                shcs_head_dia_mm: 16.0,
                shcs_head_height_mm: 10.0,
                shcs_socket_width_mm: 8.0,
                nut_height_mm: 8.4,
                washer_inner_dia_mm: 10.5,
                washer_outer_dia_mm: 20.0,
                washer_thickness_mm: 2.0,
            },
            IsoMetricSize::M12 => IsoMetricDimensions {
                label: "M12",
                nominal_diameter_mm: 12.0,
                coarse_pitch_mm: 1.75,
                fine_pitch_mm: 1.25,
                hex_across_flats_mm: 18.0,
                hex_head_height_mm: 7.5,
                shcs_head_dia_mm: 18.0,
                shcs_head_height_mm: 12.0,
                shcs_socket_width_mm: 10.0,
                nut_height_mm: 10.8,
                washer_inner_dia_mm: 13.0,
                washer_outer_dia_mm: 24.0,
                washer_thickness_mm: 2.5,
            },
            IsoMetricSize::M16 => IsoMetricDimensions {
                label: "M16",
                nominal_diameter_mm: 16.0,
                coarse_pitch_mm: 2.0,
                fine_pitch_mm: 1.5,
                hex_across_flats_mm: 24.0,
                hex_head_height_mm: 10.0,
                shcs_head_dia_mm: 24.0,
                shcs_head_height_mm: 16.0,
                shcs_socket_width_mm: 14.0,
                nut_height_mm: 14.8,
                washer_inner_dia_mm: 17.0,
                washer_outer_dia_mm: 30.0,
                washer_thickness_mm: 3.0,
            },
            IsoMetricSize::M20 => IsoMetricDimensions {
                label: "M20",
                nominal_diameter_mm: 20.0,
                coarse_pitch_mm: 2.5,
                fine_pitch_mm: 1.5,
                hex_across_flats_mm: 30.0,
                hex_head_height_mm: 12.5,
                shcs_head_dia_mm: 30.0,
                shcs_head_height_mm: 20.0,
                shcs_socket_width_mm: 17.0,
                nut_height_mm: 18.0,
                washer_inner_dia_mm: 21.0,
                washer_outer_dia_mm: 37.0,
                washer_thickness_mm: 3.0,
            },
            IsoMetricSize::M24 => IsoMetricDimensions {
                label: "M24",
                nominal_diameter_mm: 24.0,
                coarse_pitch_mm: 3.0,
                fine_pitch_mm: 2.0,
                hex_across_flats_mm: 36.0,
                hex_head_height_mm: 15.0,
                shcs_head_dia_mm: 36.0,
                shcs_head_height_mm: 24.0,
                shcs_socket_width_mm: 19.0,
                nut_height_mm: 21.5,
                washer_inner_dia_mm: 25.0,
                washer_outer_dia_mm: 44.0,
                washer_thickness_mm: 4.0,
            },
        }
    }

    /// Nominal diameter `d` in millimetres.
    pub const fn nominal_diameter_mm(self) -> f64 {
        self.dimensions().nominal_diameter_mm
    }

    /// Standard ISO 262 coarse pitch `P` in millimetres.
    pub const fn coarse_pitch_mm(self) -> f64 {
        self.dimensions().coarse_pitch_mm
    }

    /// Standard ISO 262 fine pitch `P_fine` in millimetres.
    pub const fn fine_pitch_mm(self) -> f64 {
        self.dimensions().fine_pitch_mm
    }

    /// Resolve a [`ThreadPitchSeries`] into a concrete pitch in millimetres.
    pub const fn pitch_mm(self, series: ThreadPitchSeries) -> f64 {
        match series {
            ThreadPitchSeries::Coarse => self.coarse_pitch_mm(),
            ThreadPitchSeries::Fine => self.fine_pitch_mm(),
            ThreadPitchSeries::Custom(p) => p,
        }
    }

    /// Parse a metric size label such as `"M8"`, `"M2.5"`, or `"M2_5"`.
    pub fn parse(label: &str) -> Option<Self> {
        match label.trim().to_ascii_uppercase().as_str() {
            "M2" => Some(Self::M2),
            "M2.5" | "M2_5" => Some(Self::M2_5),
            "M3" => Some(Self::M3),
            "M4" => Some(Self::M4),
            "M5" => Some(Self::M5),
            "M6" => Some(Self::M6),
            "M8" => Some(Self::M8),
            "M10" => Some(Self::M10),
            "M12" => Some(Self::M12),
            "M16" => Some(Self::M16),
            "M20" => Some(Self::M20),
            "M24" => Some(Self::M24),
            _ => None,
        }
    }
}

/// Validate standard-part thread pitch and diameter bounds upfront (`pitch < 0.5 * nominal_diameter`).
pub(crate) fn validate_standard_thread(
    component: &str,
    part_name: &str,
    spec: &ThreadSpec,
) -> Result<Iso68Profile, StandardPartError> {
    let d = require_positive(
        component,
        part_name,
        "nominal_diameter_mm",
        spec.nominal_diameter_mm,
    )?;
    let p = require_positive(component, part_name, "pitch_mm", spec.pitch_mm)?;
    require_positive(component, part_name, "length_mm", spec.length_mm)?;
    require_non_negative(component, part_name, "lead_in_turns", spec.lead_in_turns)?;
    require_non_negative(component, part_name, "lead_out_turns", spec.lead_out_turns)?;

    if p >= 0.5 * d {
        return Err(StandardPartError::new(
            component,
            part_name,
            "pitch_mm",
            format!(
                "pitch_mm ({p}) must be strictly less than 0.5 * nominal_diameter_mm ({:.3})",
                0.5 * d
            ),
        ));
    }

    spec.profile()
        .map_err(|err| StandardPartError::new(component, part_name, "pitch_mm", err.to_string()))
}

/// Attach structured thread metadata parameters and custom-feature callout onto `part`.
pub(crate) fn attach_thread_metadata(part: &mut Part, meta: &ThreadMetadata) {
    let mut params = BTreeMap::new();
    params.insert("designation".to_owned(), json!(meta.designation));
    params.insert(
        "nominal_diameter_mm".to_owned(),
        json!(meta.nominal_diameter_mm),
    );
    params.insert("pitch_mm".to_owned(), json!(meta.pitch_mm));
    params.insert(
        "pitch_diameter_mm".to_owned(),
        json!(meta.pitch_diameter_mm),
    );
    params.insert(
        "minor_diameter_mm".to_owned(),
        json!(meta.minor_diameter_mm),
    );
    params.insert("length_mm".to_owned(), json!(meta.length_mm));
    params.insert("handedness".to_owned(), json!(meta.handedness.label()));
    params.insert("mode".to_owned(), json!(meta.mode.label()));
    params.insert("class".to_owned(), json!(meta.tolerance_class));

    attach_metadata(
        part,
        "thread_spec",
        if meta.mode == ThreadMode::Cosmetic {
            "cadio.standard.cosmetic_thread"
        } else {
            "cadio.standard.helical_thread"
        },
        meta.designation.clone(),
        params,
    );
}

/// Build an ISO 68-1 helical thread feature on `part` spanning `z in [z_bottom, z_bottom + spec.length_mm]`.
///
/// For [`ThreadMode::Cosmetic`], emits an exact schematic cylinder at `nominal_diameter_mm` tagged
/// with the ISO designation. For [`ThreadMode::TrueHelical`], lowers the exact ISO 68-1 helical
/// cross-sections (including tapered lead-in / lead-out runout ramps) via deterministic `doc.loft`
/// chunks so `Part::body()` and `cadio-app` replay both construct a closed manifold helical solid
/// matching major/minor diameter bounds within `1e-3 mm`.
pub(crate) fn append_thread_solid(
    mut part: Part,
    feature_id: &str,
    spec: &ThreadSpec,
    profile: &Iso68Profile,
    z_bottom: f64,
    top_stub_mm: f64,
) -> Part {
    let designation = format_iso_designation(spec.nominal_diameter_mm, spec.pitch_mm);
    match spec.mode {
        ThreadMode::Cosmetic => {
            let raw_id = format!("{feature_id}_raw");
            let total_len = spec.length_mm + top_stub_mm.max(0.0);
            let center_z = z_bottom + 0.5 * total_len;
            part = part
                .cylinder_named(
                    &raw_id,
                    &designation,
                    0.5 * spec.nominal_diameter_mm,
                    total_len,
                )
                .place_feature(
                    feature_id,
                    &raw_id,
                    Placement::at(mm(0.0), mm(0.0), mm(center_z)),
                );
            part
        }
        ThreadMode::TrueHelical => {
            // Lower the ISO 68-1 helical thread as one continuous multi-station `doc.loft` across
            // `[z_bottom, z_bottom + spec.length_mm]` plus an optional untwisted minor-radius stub
            // entering a fastener head transversely across its planar bearing face.
            let total_turns = (spec.length_mm / spec.pitch_mm).max(0.1);
            let n_stations = ((total_turns * 4.0).ceil() as usize + 1).clamp(5, 49);
            let mut sections = build_helical_loft_sections(
                spec,
                profile,
                z_bottom,
                0.0,
                spec.length_mm,
                n_stations,
            );
            if top_stub_mm > 1e-6 {
                let sign = spec.handedness.sign();
                let end_twist = sign * TAU * (spec.length_mm / spec.pitch_mm);
                let r1 = profile.minor_radius_mm();
                let mut stub_pts = Vec::with_capacity(ISO_68_1_LOFT_PHASES.len());
                for &phase in &ISO_68_1_LOFT_PHASES {
                    let theta = TAU * phase + end_twist;
                    stub_pts.push([r1 * theta.cos(), r1 * theta.sin()]);
                }
                sections.push(
                    LoftSection::points(stub_pts).at(z_bottom + spec.length_mm + top_stub_mm),
                );
            }
            part.loft_named(feature_id, &designation, sections)
        }
    }
}

/// Exact ISO 68-1 profile phases placing sample vertices on crest (`0.0, 0.0625, 0.125`),
/// descending 60° flank, root (`0.4375, 0.5625, 0.6875`), and ascending 60° flank.
const ISO_68_1_LOFT_PHASES: [f64; 10] = [
    0.0,
    0.0625,
    0.125,
    0.229_166_666_666_666_66,
    0.333_333_333_333_333_3,
    0.4375,
    0.5625,
    0.6875,
    0.791_666_666_666_666_6,
    0.895_833_333_333_333_4,
];

/// Generate `n_stations` horizontal ISO 68-1 helical cross-section slices between `local_z0` and `local_z1`.
fn build_helical_loft_sections(
    spec: &ThreadSpec,
    profile: &Iso68Profile,
    z_origin: f64,
    local_z0: f64,
    local_z1: f64,
    n_stations: usize,
) -> Vec<LoftSection> {
    let mut sections = Vec::with_capacity(n_stations);
    let sign = spec.handedness.sign();
    for s in 0..n_stations {
        let frac = s as f64 / (n_stations - 1) as f64;
        let local_z = local_z0 + (local_z1 - local_z0) * frac;
        let env = spec.runout_envelope(local_z);
        let twist = sign * TAU * (local_z / spec.pitch_mm);
        let mut pts = Vec::with_capacity(ISO_68_1_LOFT_PHASES.len());
        for &phase in &ISO_68_1_LOFT_PHASES {
            let r = profile.radius_at(phase, env);
            let theta = TAU * phase + twist;
            pts.push([r * theta.cos(), r * theta.sin()]);
        }
        sections.push(LoftSection::points(pts).at(z_origin + local_z));
    }
    sections
}

/// Fluent builder for a standalone ISO 68-1 external metric thread solid over `z in [0, length_mm]`.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternalThreadBuilder {
    name: String,
    spec: ThreadSpec,
    placement: Placement,
}

impl ExternalThreadBuilder {
    /// Start a thread builder from a standard [`IsoMetricSize`] (coarse pitch by default).
    pub fn iso(name: impl Into<String>, size: IsoMetricSize, length_mm: f64) -> Self {
        let dims = size.dimensions();
        Self {
            name: name.into(),
            spec: ThreadSpec::iso_metric(dims.nominal_diameter_mm, dims.coarse_pitch_mm, length_mm),
            placement: Placement::origin(),
        }
    }

    /// Start a thread builder from custom `(nominal_diameter_mm, pitch_mm, length_mm)`.
    pub fn custom(
        name: impl Into<String>,
        nominal_diameter_mm: f64,
        pitch_mm: f64,
        length_mm: f64,
    ) -> Self {
        Self {
            name: name.into(),
            spec: ThreadSpec::iso_metric(nominal_diameter_mm, pitch_mm, length_mm),
            placement: Placement::origin(),
        }
    }

    /// Override the thread pitch in millimetres.
    pub fn pitch_mm(mut self, pitch_mm: f64) -> Self {
        self.spec.pitch_mm = pitch_mm;
        self
    }

    /// Select [`ThreadMode::TrueHelical`] or [`ThreadMode::Cosmetic`].
    pub fn mode(mut self, mode: ThreadMode) -> Self {
        self.spec.mode = mode;
        self
    }

    /// Select [`Handedness::Right`] or [`Handedness::Left`].
    pub fn handedness(mut self, handedness: Handedness) -> Self {
        self.spec.handedness = handedness;
        self
    }

    /// Set the tapered lead-in runout ramp duration in turns (`>= 0.0`).
    pub fn lead_in_turns(mut self, turns: f64) -> Self {
        self.spec.lead_in_turns = turns;
        self
    }

    /// Set the tapered lead-out runout ramp duration in turns (`>= 0.0`).
    pub fn lead_out_turns(mut self, turns: f64) -> Self {
        self.spec.lead_out_turns = turns;
        self
    }

    /// Apply a rigid placement transform.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Borrow the underlying [`ThreadSpec`].
    pub fn spec(&self) -> &ThreadSpec {
        &self.spec
    }

    /// Structured thread metadata (`designation`, major/pitch/minor diameters, mode).
    pub fn metadata(&self) -> Result<ThreadMetadata, StandardPartError> {
        validate_part_name("external_thread", &self.name)?;
        validate_standard_thread("external_thread", &self.name, &self.spec)?;
        self.spec.metadata().map_err(|err| {
            StandardPartError::new("external_thread", &self.name, "pitch_mm", err.to_string())
        })
    }

    /// Build the exact kernel B-Rep [`Body`] directly via [`cadio_kernel::thread::build_thread`].
    pub fn build_body(&self, tolerance: Tolerance) -> Result<Body, StandardPartError> {
        validate_part_name("external_thread", &self.name)?;
        validate_standard_thread("external_thread", &self.name, &self.spec)?;
        let body = build_thread(&self.spec, tolerance).map_err(|err| {
            StandardPartError::new("external_thread", &self.name, "geometry", err.to_string())
        })?;
        Ok(self.placement.apply(&body))
    }

    /// Validate parameters and lower to a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        validate_part_name("external_thread", &self.name)?;
        let profile = validate_standard_thread("external_thread", &self.name, &self.spec)?;
        let meta = self.spec.metadata().map_err(|err| {
            StandardPartError::new("external_thread", &self.name, "pitch_mm", err.to_string())
        })?;
        let mut part = append_thread_solid(
            Part::new(&self.name),
            "thread",
            &self.spec,
            &profile,
            0.0,
            0.0,
        );
        attach_thread_metadata(&mut part, &meta);
        Ok(apply_placement(part, "thread", self.placement))
    }
}

/// Start a fluent [`ExternalThreadBuilder`] from an [`IsoMetricSize`] and axial length.
pub fn iso_metric_thread(name: &str, size: IsoMetricSize, length_mm: f64) -> ExternalThreadBuilder {
    ExternalThreadBuilder::iso(name, size, length_mm)
}

/// Start a fluent [`ExternalThreadBuilder`] from custom `(nominal_diameter_mm, pitch_mm, length_mm)`.
pub fn external_thread(
    name: &str,
    nominal_diameter_mm: f64,
    pitch_mm: f64,
    length_mm: f64,
) -> ExternalThreadBuilder {
    ExternalThreadBuilder::custom(name, nominal_diameter_mm, pitch_mm, length_mm)
}
