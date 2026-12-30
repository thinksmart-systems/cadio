use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SketchAddParams {
    /// The viewport coordinates projected onto the active sketch plane.
    pub x: f64,
    pub y: f64,
    /// Lock the next segment to the dominant sketch axis.
    #[serde(default)]
    pub shift: bool,
    /// Suppress implicit geometric snapping and auto-constraint inference for this gesture.
    #[serde(default)]
    pub alt: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct SketchAddInfo {
    pub open: bool,
    /// The click that was added, echoed back for the caller.
    pub add: [f64; 2],
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct SketchHoverInfo {
    pub open: bool,
    /// The viewport coordinates hovered on the active sketch plane.
    pub hover: [f64; 2],
}
