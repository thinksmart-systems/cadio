//! Deterministic pure-ASCII ISO 6983 RS-274 G-code writer for Cadio CAM toolpaths.
//!
//! Translates neutral [`cadio_model::Toolpath`] programs directly into portable RS-274 NC programs
//! without vendor-specific post-processor dependencies or `-0.000` sign flicker.

pub mod rs274;

pub use rs274::{
    BASE_ANGLE_DECIMALS, GcodeError, GcodeOptions, GcodeUnits, MAX_ANGLE_DECIMALS,
    MAX_COORD_DECIMALS, angle_decimals, coord_decimals, quantize_toolpath, rs274_text, write_rs274,
};
