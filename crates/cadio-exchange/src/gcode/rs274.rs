//! Pure-ASCII ISO 6983 RS-274 G-code serializer (`%`, `O0001`, `G21`/`G20`, `G90 G17 G40 G49 G80`,
//! `T<n> M06`, `S<rpm> M03`, `G00`/`G01`/`G02`/`G03`/`G81`/`G83`/`G80`, indexed `A`/`B`/`C` +
//! `G68.2`/`G69`, `M05`/`M30`/`%`).
//!
//! Byte-identical K0 determinism: fixed 3-decimal coordinate formatting with `-0.000` sign
//! canonicalization and upfront refusal of invalid tools, empty toolpaths, or non-finite moves.

use std::fmt::{self, Write as _};
use std::path::Path;

use cadio_model::{Toolpath, ToolpathMove, Unit};

/// Output measurement unit mode for RS-274 G-code (`G21` millimetres or `G20` inches).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GcodeUnits {
    #[default]
    Millimetres,
    Inches,
}

impl GcodeUnits {
    /// Derive RS-274 unit mode from a Cadio document [`Unit`].
    pub fn from_document_unit(unit: Unit) -> Self {
        match unit {
            Unit::Inch => Self::Inches,
            Unit::Millimetre | Unit::Centimetre | Unit::Metre => Self::Millimetres,
        }
    }

    fn scale_from_mm(self) -> f64 {
        match self {
            Self::Millimetres => 1.0,
            Self::Inches => 1.0 / 25.4,
        }
    }

    fn modal_code(self) -> &'static str {
        match self {
            Self::Millimetres => "G21",
            Self::Inches => "G20",
        }
    }
}

/// Configuration for ISO 6983 RS-274 NC program output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GcodeOptions {
    /// Four-digit ISO program number (`1..=9999`, formatted as `O0001`).
    pub program_number: u16,
    /// Unit mode (`G21` mm or `G20` inch).
    pub units: GcodeUnits,
}

impl Default for GcodeOptions {
    fn default() -> Self {
        Self {
            program_number: 1,
            units: GcodeUnits::Millimetres,
        }
    }
}

/// Typed refusal errors emitted by the RS-274 G-code writer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GcodeError {
    EmptyProgram,
    InvalidProgramNumber(u16),
    EmptyToolpath {
        id: String,
    },
    InvalidTool {
        id: String,
        reason: String,
    },
    InvalidMove {
        id: String,
        move_index: usize,
        reason: String,
    },
    Io(String),
}

impl fmt::Display for GcodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GcodeError::EmptyProgram => {
                write!(f, "RS-274 export requires at least one toolpath")
            }
            GcodeError::InvalidProgramNumber(n) => {
                write!(f, "RS-274 program number must be in 1..=9999 (got {n})")
            }
            GcodeError::EmptyToolpath { id } => {
                write!(f, "toolpath `{id}` contains zero moves")
            }
            GcodeError::InvalidTool { id, reason } => {
                write!(
                    f,
                    "toolpath `{id}` has invalid tool specification: {reason}"
                )
            }
            GcodeError::InvalidMove {
                id,
                move_index,
                reason,
            } => {
                write!(
                    f,
                    "toolpath `{id}` has invalid move at index {move_index}: {reason}"
                )
            }
            GcodeError::Io(msg) => write!(f, "RS-274 G-code I/O error: {msg}"),
        }
    }
}

impl std::error::Error for GcodeError {}

/// Render one or more [`Toolpath`]s into deterministic pure-ASCII ISO 6983 RS-274 G-code text.
pub fn rs274_text(toolpaths: &[&Toolpath], options: GcodeOptions) -> Result<String, GcodeError> {
    if toolpaths.is_empty() {
        return Err(GcodeError::EmptyProgram);
    }
    if options.program_number == 0 || options.program_number > 9999 {
        return Err(GcodeError::InvalidProgramNumber(options.program_number));
    }

    // Validate everything upfront before emitting a single byte.
    for tp in toolpaths {
        if tp.moves.is_empty() {
            return Err(GcodeError::EmptyToolpath { id: tp.id.clone() });
        }
        tp.tool
            .validate()
            .map_err(|reason| GcodeError::InvalidTool {
                id: tp.id.clone(),
                reason,
            })?;
        if !tp.safe_z_mm.is_finite() || tp.safe_z_mm <= 0.0 {
            return Err(GcodeError::InvalidTool {
                id: tp.id.clone(),
                reason: format!("safe_z_mm must be finite and > 0 (got {})", tp.safe_z_mm),
            });
        }
        for (idx, mv) in tp.moves.iter().enumerate() {
            validate_move(&tp.id, idx, mv)?;
        }
    }

    let scale = options.units.scale_from_mm();
    let mut out = String::with_capacity(4096);
    let _ = writeln!(out, "%");
    let _ = writeln!(out, "O{:04}", options.program_number);
    let _ = writeln!(out, "(CADIO RS-274 G-CODE)");
    let _ = writeln!(out, "{}", options.units.modal_code());
    let _ = writeln!(out, "G90 G17 G40 G49 G80");

    for tp in toolpaths {
        let safe_label = sanitize_comment(&tp.name);
        let op_kind = sanitize_comment(tp.operation.kind_label());
        let _ = writeln!(
            out,
            "(OP {}: {} [{}])",
            sanitize_comment(&tp.id),
            safe_label,
            op_kind
        );
        let _ = writeln!(out, "T{} M06", tp.tool.tool_number);
        let rpm = tp.tool.spindle_rpm.round().max(1.0) as u64;
        let _ = writeln!(out, "S{rpm} M03");

        let mut in_drill_cycle = false;
        let mut tilted_plane_active = false;

        for mv in &tp.moves {
            let is_drill = matches!(mv, ToolpathMove::Drill { .. });
            if in_drill_cycle && !is_drill {
                let _ = writeln!(out, "G80");
                in_drill_cycle = false;
            }
            match mv {
                ToolpathMove::Rapid { to } => {
                    let _ = writeln!(
                        out,
                        "G00 X{} Y{} Z{}",
                        fmt_coord(to[0] * scale),
                        fmt_coord(to[1] * scale),
                        fmt_coord(to[2] * scale),
                    );
                }
                ToolpathMove::Linear { to, feed_mm_min } => {
                    let _ = writeln!(
                        out,
                        "G01 X{} Y{} Z{} F{}",
                        fmt_coord(to[0] * scale),
                        fmt_coord(to[1] * scale),
                        fmt_coord(to[2] * scale),
                        fmt_feed(*feed_mm_min * scale),
                    );
                }
                ToolpathMove::Arc {
                    to,
                    center_offset_ij,
                    clockwise,
                    feed_mm_min,
                } => {
                    let code = if *clockwise { "G02" } else { "G03" };
                    let _ = writeln!(
                        out,
                        "{code} X{} Y{} Z{} I{} J{} F{}",
                        fmt_coord(to[0] * scale),
                        fmt_coord(to[1] * scale),
                        fmt_coord(to[2] * scale),
                        fmt_coord(center_offset_ij[0] * scale),
                        fmt_coord(center_offset_ij[1] * scale),
                        fmt_feed(*feed_mm_min * scale),
                    );
                }
                ToolpathMove::Drill {
                    xy,
                    z_bottom,
                    r_plane,
                    peck_depth_mm,
                    feed_mm_min,
                } => {
                    in_drill_cycle = true;
                    if let Some(peck) = peck_depth_mm {
                        let _ = writeln!(
                            out,
                            "G83 X{} Y{} Z{} R{} Q{} F{}",
                            fmt_coord(xy[0] * scale),
                            fmt_coord(xy[1] * scale),
                            fmt_coord(*z_bottom * scale),
                            fmt_coord(*r_plane * scale),
                            fmt_coord(*peck * scale),
                            fmt_feed(*feed_mm_min * scale),
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "G81 X{} Y{} Z{} R{} F{}",
                            fmt_coord(xy[0] * scale),
                            fmt_coord(xy[1] * scale),
                            fmt_coord(*z_bottom * scale),
                            fmt_coord(*r_plane * scale),
                            fmt_feed(*feed_mm_min * scale),
                        );
                    }
                }
                ToolpathMove::IndexWorkPlane {
                    rotary,
                    origin,
                    euler_deg,
                } => {
                    if tilted_plane_active {
                        let _ = writeln!(out, "G69");
                    }
                    let mut rot_line = String::from("G00");
                    if let Some(a) = rotary.a_deg {
                        let _ = write!(rot_line, " A{}", fmt_coord(a));
                    }
                    if let Some(b) = rotary.b_deg {
                        let _ = write!(rot_line, " B{}", fmt_coord(b));
                    }
                    if let Some(c) = rotary.c_deg {
                        let _ = write!(rot_line, " C{}", fmt_coord(c));
                    }
                    let _ = writeln!(out, "{rot_line}");
                    let _ = writeln!(
                        out,
                        "G68.2 X{} Y{} Z{} I{} J{} K{}",
                        fmt_coord(origin[0] * scale),
                        fmt_coord(origin[1] * scale),
                        fmt_coord(origin[2] * scale),
                        fmt_coord(euler_deg[0]),
                        fmt_coord(euler_deg[1]),
                        fmt_coord(euler_deg[2]),
                    );
                    let _ = writeln!(out, "G53.1");
                    tilted_plane_active = true;
                }
            }
        }

        if in_drill_cycle {
            let _ = writeln!(out, "G80");
        }
        if tilted_plane_active {
            let _ = writeln!(out, "G69");
        }
    }

    let _ = writeln!(out, "M05");
    let _ = writeln!(out, "M30");
    let _ = writeln!(out, "%");

    debug_assert!(
        out.is_ascii(),
        "RS-274 G-code output must be pure 7-bit ASCII"
    );
    Ok(out)
}

/// Write deterministic pure-ASCII ISO 6983 RS-274 G-code to `path`.
pub fn write_rs274(
    path: impl AsRef<Path>,
    toolpaths: &[&Toolpath],
    options: GcodeOptions,
) -> Result<usize, GcodeError> {
    let text = rs274_text(toolpaths, options)?;
    std::fs::write(path.as_ref(), text.as_bytes()).map_err(|err| {
        GcodeError::Io(format!(
            "could not write `{}`: {err}",
            path.as_ref().display()
        ))
    })?;
    Ok(text.len())
}

fn validate_move(id: &str, idx: usize, mv: &ToolpathMove) -> Result<(), GcodeError> {
    let err = |reason: &str| GcodeError::InvalidMove {
        id: id.to_owned(),
        move_index: idx,
        reason: reason.to_owned(),
    };
    match mv {
        ToolpathMove::Rapid { to } => {
            if !to.iter().all(|c| c.is_finite()) {
                return Err(err("rapid target contains non-finite coordinates"));
            }
        }
        ToolpathMove::Linear { to, feed_mm_min } => {
            if !to.iter().all(|c| c.is_finite()) {
                return Err(err("linear target contains non-finite coordinates"));
            }
            if !feed_mm_min.is_finite() || *feed_mm_min <= 0.0 {
                return Err(err("linear feed rate must be finite and > 0"));
            }
        }
        ToolpathMove::Arc {
            to,
            center_offset_ij,
            feed_mm_min,
            ..
        } => {
            if !to.iter().all(|c| c.is_finite()) || !center_offset_ij.iter().all(|c| c.is_finite())
            {
                return Err(err("arc coordinates or I/J offsets are non-finite"));
            }
            if center_offset_ij[0].hypot(center_offset_ij[1]) <= 1e-9 {
                return Err(err("arc radius I/J offset is zero"));
            }
            if !feed_mm_min.is_finite() || *feed_mm_min <= 0.0 {
                return Err(err("arc feed rate must be finite and > 0"));
            }
        }
        ToolpathMove::Drill {
            xy,
            z_bottom,
            r_plane,
            peck_depth_mm,
            feed_mm_min,
        } => {
            if !xy.iter().all(|c| c.is_finite()) || !z_bottom.is_finite() || !r_plane.is_finite() {
                return Err(err("drill cycle coordinates are non-finite"));
            }
            if let Some(q) = peck_depth_mm
                && (!q.is_finite() || *q <= 0.0)
            {
                return Err(err("drill peck depth Q must be finite and > 0"));
            }
            if !feed_mm_min.is_finite() || *feed_mm_min <= 0.0 {
                return Err(err("drill feed rate must be finite and > 0"));
            }
        }
        ToolpathMove::IndexWorkPlane {
            rotary,
            origin,
            euler_deg,
        } => {
            if !origin.iter().all(|c| c.is_finite()) || !euler_deg.iter().all(|c| c.is_finite()) {
                return Err(err("IndexWorkPlane origin or Euler angles are non-finite"));
            }
            for opt in [rotary.a_deg, rotary.b_deg, rotary.c_deg] {
                if let Some(v) = opt
                    && !v.is_finite()
                {
                    return Err(err("IndexWorkPlane rotary angle is non-finite"));
                }
            }
        }
    }
    Ok(())
}

/// Format coordinate to 3 fixed decimals with `-0.000` flicker strictly eliminated.
fn fmt_coord(value: f64) -> String {
    let clean = if value.abs() < 0.0005 { 0.0 } else { value };
    format!("{clean:.3}")
}

/// Format feed rate to 1 fixed decimal with `-0.0` eliminated.
fn fmt_feed(value: f64) -> String {
    let clean = if value.abs() < 0.05 { 0.0 } else { value };
    format!("{clean:.1}")
}

/// Strip parentheses and non-ASCII characters so RS-274 comments stay strictly 7-bit ASCII valid.
fn sanitize_comment(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii() && !c.is_control() && *c != '(' && *c != ')')
        .collect()
}
