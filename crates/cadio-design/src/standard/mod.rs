//! Built-in parametric standard parts and engineering features for `cadio-design`.
//!
//! Provides deterministic, plugin-free, `wasm32`-compatible Rust builders for:
//! - ISO 261/262 metric thread tables & ISO 68-1 threads ([`threads`])
//! - ISO 4014/4017 hex bolts, ISO 4762 SHCS, ISO 4032 hex nuts, and ISO 7089 washers ([`fasteners`])
//! - Exact involute spur & helical gears with optional DIN 6885 keyways ([`gears`])
//! - ISO 15 rolling bearings (`608`, `6000`–`6208`, and custom) ([`bearings`])
//! - `2020`/`3030`/`4040` aluminum T-slot extrusions ([`extrusions`])
//!
//! Every constructor validates its geometric parameters upfront and refuses invalid dimensions
//! with a typed [`StandardPartError`] naming the component and offending parameter without
//! emitting partial document records. Existing [`crate::stdlib`] entry points remain intact.

pub mod bearings;
pub mod extrusions;
pub mod fasteners;
pub mod gears;
pub mod springs;
pub mod threads;

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt;

use cadio_model::{CustomFeatureInstance, DocumentId};
use serde_json::Value;

pub use bearings::{BearingBuilder, BearingDimensions, BearingSeries, bearing, custom_bearing};
pub use cadio_kernel::gear::{GearGeometry, GearSpec, KeywaySpec};
pub use cadio_kernel::spring::{
    CoilSpringProperties, CoilSpringSpec, Helix, HelixFrame, SpringEndStyle, SpringError,
};
pub use cadio_kernel::thread::{Handedness, Iso68Profile, ThreadMetadata, ThreadMode, ThreadSpec};
pub use extrusions::{
    ExtrusionDimensions, ExtrusionSeries, TSlotExtrusionBuilder, custom_t_slot_extrusion,
    t_slot_extrusion,
};
pub use fasteners::{
    FastenerStandard, HexBoltBuilder, HexNutBuilder, ShcsBuilder, WasherBuilder, hex_bolt,
    hex_bolt_custom, hex_nut, hex_nut_custom, socket_head_cap_screw, washer, washer_custom,
};
pub use gears::{GearBuilder, helical_gear, spur_gear};
pub use springs::{CoilSpringBuilder, compression_spring};
pub use threads::{
    ExternalThreadBuilder, IsoMetricDimensions, IsoMetricSize, ThreadPitchSeries, external_thread,
    iso_metric_thread,
};

use crate::part::Part;
use crate::placement::Placement;

/// Typed error returned when a built-in standard-part builder refuses invalid dimensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandardPartError {
    /// Standard component kind (e.g. `"hex_bolt"`, `"spur_gear"`, `"bearing"`, `"t_slot_extrusion"`).
    pub component: String,
    /// Requested part name (or `"<empty>"`).
    pub part: String,
    /// Name of the offending parameter (e.g. `"pitch_mm"`, `"teeth"`, `"outer_dia_mm"`).
    pub parameter: String,
    /// Human-readable explanation of the violated geometric or naming bound.
    pub reason: String,
}

impl StandardPartError {
    /// Construct a new typed refusal naming component, part, offending parameter, and reason.
    pub fn new(
        component: impl Into<String>,
        part: impl Into<String>,
        parameter: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        let part = part.into();
        Self {
            component: component.into(),
            part: if part.is_empty() {
                "<empty>".to_owned()
            } else {
                part
            },
            parameter: parameter.into(),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for StandardPartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "standard {} `{}`: invalid `{}`: {}",
            self.component, self.part, self.parameter, self.reason
        )
    }
}

impl std::error::Error for StandardPartError {}

pub(crate) fn validate_part_name(component: &str, name: &str) -> Result<(), StandardPartError> {
    DocumentId::new(name).map(|_| ()).map_err(|_| {
        StandardPartError::new(
            component,
            name,
            "name",
            "part name must be non-empty ASCII alphanumeric, `-`, or `_`",
        )
    })
}

pub(crate) fn require_positive(
    component: &str,
    part: &str,
    parameter: &str,
    value: f64,
) -> Result<f64, StandardPartError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(StandardPartError::new(
            component,
            part,
            parameter,
            format!("must be finite and > 0.0, got {value}"),
        ));
    }
    Ok(value)
}

pub(crate) fn require_non_negative(
    component: &str,
    part: &str,
    parameter: &str,
    value: f64,
) -> Result<f64, StandardPartError> {
    if !value.is_finite() || value < 0.0 {
        return Err(StandardPartError::new(
            component,
            part,
            parameter,
            format!("must be finite and >= 0.0, got {value}"),
        ));
    }
    Ok(value)
}

pub(crate) fn regular_polygon(sides: usize, radius: f64) -> Vec<[f64; 2]> {
    (0..sides)
        .map(|i| {
            let angle = 2.0 * PI * (i as f64) / (sides as f64);
            [radius * angle.cos(), radius * angle.sin()]
        })
        .collect()
}

pub(crate) fn apply_placement(part: Part, target_feature: &str, placement: Placement) -> Part {
    if placement == Placement::origin() {
        part
    } else {
        part.place_feature("place", target_feature, placement)
    }
}

/// Attach a structured standard-part metadata record to `part.custom_features`.
pub(crate) fn attach_metadata(
    part: &mut Part,
    instance_suffix: &str,
    type_id: &str,
    display_name: impl Into<String>,
    params: BTreeMap<String, Value>,
) {
    let member_records: Vec<String> = part.features().iter().map(|f| f.id.qualified()).collect();
    part.custom_features.push(CustomFeatureInstance {
        id: format!("{}/{instance_suffix}", part.name()),
        type_id: type_id.to_owned(),
        version: "1.0.0".to_owned(),
        display_name: display_name.into(),
        params,
        member_records,
        suppressed: false,
    });
}
