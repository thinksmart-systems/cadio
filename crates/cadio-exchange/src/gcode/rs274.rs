//! Pure-ASCII ISO 6983 RS-274 G-code serializer (`%`, `O0001`, `G21`/`G20`,
//! `G90 G17 G40 G49 G80`, `G94 G91.1 G98`, `T<n> M06`, `S<rpm> M03`,
//! `G00`/`G01`/`G02`/`G03`/`G98 G81`/`G98 G83`/`G80`, indexed `A`/`B`/`C` + `G68.2`/`G69`,
//! `M05`/`M30`/`%`).
//!
//! Byte-identical K0 determinism: unit- and tolerance-aware fixed-decimal coordinate formatting
//! (`>= 3` decimals for `G21` mm, `>= 4` decimals for `G20` inches, stepping up to 6 decimals so
//! rounding error stays strictly within `0.25 * gouge_tolerance_mm`) with `-0.000...` sign
//! canonicalization and upfront refusal of invalid tools, empty toolpaths, or non-finite moves.

use std::fmt::{self, Write as _};
use std::path::Path;

use cadio_model::{CamOperation, CamWorkPlane, RotaryAngles, Toolpath, ToolpathMove, Unit};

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

    fn mm_per_unit(self) -> f64 {
        match self {
            Self::Millimetres => 1.0,
            Self::Inches => 25.4,
        }
    }

    fn base_coord_decimals(self) -> usize {
        match self {
            Self::Millimetres => 3,
            Self::Inches => 4,
        }
    }

    fn feed_decimals(self) -> usize {
        match self {
            Self::Millimetres => 1,
            Self::Inches => 2,
        }
    }

    fn modal_code(self) -> &'static str {
        match self {
            Self::Millimetres => "G21",
            Self::Inches => "G20",
        }
    }
}

/// Maximum decimal digits emitted for linear RS-274 coordinates.
pub const MAX_COORD_DECIMALS: usize = 6;

/// Baseline decimal digits emitted for rotary (`A`/`B`/`C`) and `G68.2` (`I`/`J`/`K`) angles.
pub const BASE_ANGLE_DECIMALS: usize = 3;

/// Maximum decimal digits emitted for rotary (`A`/`B`/`C`) and `G68.2` (`I`/`J`/`K`) angles.
pub const MAX_ANGLE_DECIMALS: usize = 6;

/// Compute the deterministic decimal precision required so coordinate rounding in `units` stays
/// strictly within `0.25 * min(gouge_tolerance_mm)` (at least 3 decimals for `G21` mm and 4 for
/// `G20` inches, up to [`MAX_COORD_DECIMALS`]).
pub fn coord_decimals(toolpaths: &[&Toolpath], units: GcodeUnits) -> usize {
    let base = units.base_coord_decimals();
    let mm_per_unit = units.mm_per_unit();
    let min_tol_mm = toolpaths
        .iter()
        .map(|tp| tp.gouge_tolerance_mm)
        .filter(|t| t.is_finite() && *t > 0.0)
        .fold(f64::INFINITY, f64::min);
    if !min_tol_mm.is_finite() {
        return base;
    }
    let max_half_step_mm = min_tol_mm * 0.25;
    for d in base..=MAX_COORD_DECIMALS {
        let half_step_mm = 0.5 * 10_f64.powi(-(d as i32)) * mm_per_unit;
        if half_step_mm <= max_half_step_mm {
            return d;
        }
    }
    MAX_COORD_DECIMALS
}

/// Compute the deterministic angular decimal precision required so worst-case `G68.2` (`I`/`J`/`K`)
/// and rotary (`A`/`B`/`C`) rounding over the indexed machining extent stays strictly within
/// `0.25 * min(gouge_tolerance_mm)` (at least [`BASE_ANGLE_DECIMALS`] up to [`MAX_ANGLE_DECIMALS`]).
pub fn angle_decimals(toolpaths: &[&Toolpath]) -> usize {
    let norm3 = |p: [f64; 3]| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    let mut max_lever_mm = 0.0_f64;
    let mut min_tol_mm = f64::INFINITY;

    for tp in toolpaths {
        let is_indexed = matches!(tp.operation, CamOperation::Indexed5Axis { .. })
            || tp
                .moves
                .iter()
                .any(|mv| matches!(mv, ToolpathMove::IndexWorkPlane { .. }));
        if !is_indexed {
            continue;
        }
        if tp.gouge_tolerance_mm.is_finite() && tp.gouge_tolerance_mm > 0.0 {
            min_tol_mm = min_tol_mm.min(tp.gouge_tolerance_mm);
        }
        let tool_r = tp.tool.radius_mm();
        let flute = tp.tool.flute_length_mm;
        let mut prev: Option<[f64; 3]> = None;
        for mv in &tp.moves {
            match *mv {
                ToolpathMove::IndexWorkPlane { origin, .. } => {
                    max_lever_mm = max_lever_mm.max(norm3(origin));
                    prev = None;
                }
                ToolpathMove::Rapid { to } | ToolpathMove::Linear { to, .. } => {
                    max_lever_mm = max_lever_mm
                        .max(norm3(to) + tool_r)
                        .max(norm3([to[0], to[1], to[2] + flute]) + tool_r);
                    prev = Some(to);
                }
                ToolpathMove::Arc {
                    to,
                    center_offset_ij,
                    ..
                } => {
                    let start = prev.unwrap_or(to);
                    let cx = start[0] + center_offset_ij[0];
                    let cy = start[1] + center_offset_ij[1];
                    let arc_r = center_offset_ij[0].hypot(center_offset_ij[1]);
                    let xy_max = cx.hypot(cy) + arc_r + tool_r;
                    let z_max = start[2]
                        .abs()
                        .max(to[2].abs())
                        .max((start[2] + flute).abs())
                        .max((to[2] + flute).abs());
                    max_lever_mm = max_lever_mm.max(xy_max.hypot(z_max));
                    prev = Some(to);
                }
                ToolpathMove::Drill {
                    xy,
                    z_bottom,
                    r_plane,
                    ..
                } => {
                    let z_max = z_bottom.abs().max(r_plane.abs());
                    max_lever_mm = max_lever_mm.max(xy[0].hypot(xy[1]).hypot(z_max) + tool_r);
                    prev = Some([xy[0], xy[1], r_plane]);
                }
            }
        }
    }

    if !min_tol_mm.is_finite() || max_lever_mm <= 0.0 {
        return BASE_ANGLE_DECIMALS;
    }
    let max_disp_mm = min_tol_mm * 0.25;
    // Exact tight SO(3) worst-case rotation norm for ZXZ Euler rounding |dI|, |dJ|, |dK| <= delta:
    // sqrt((2*delta)^2 + delta^2) = sqrt(5) * delta.
    let euler_worst_factor = 5.0_f64.sqrt();
    for d in BASE_ANGLE_DECIMALS..=MAX_ANGLE_DECIMALS {
        let half_step_rad = (0.5 * 10_f64.powi(-(d as i32))).to_radians();
        if max_lever_mm * euler_worst_factor * half_step_rad <= max_disp_mm {
            return d;
        }
    }
    MAX_ANGLE_DECIMALS
}

/// Return a copy of `toolpath` whose spatial coordinates, `G68.2` work-plane origins & Euler angles,
/// and `G00 A/B/C` rotary angles match the exact decimal rounding emitted in `units` at
/// `(decimals, angle_decimals)` places, converted back into millimetres and degrees for
/// post-quantization B-Rep verification.
pub fn quantize_toolpath(
    toolpath: &Toolpath,
    units: GcodeUnits,
    decimals: usize,
    angle_decimals: usize,
) -> Toolpath {
    let scale = units.scale_from_mm();
    let factor = 10_f64.powi(decimals as i32);
    let q_mm = |mm: f64| -> f64 {
        let scaled = mm * scale;
        let clean = if scaled.abs() < 0.5 / factor {
            0.0
        } else {
            scaled
        };
        ((clean * factor).round() / factor) / scale
    };
    let ang_factor = 10_f64.powi(angle_decimals as i32);
    let q_deg = |deg: f64| -> f64 {
        let clean = if deg.abs() < 0.5 / ang_factor {
            0.0
        } else {
            deg
        };
        (clean * ang_factor).round() / ang_factor
    };

    let mut out = toolpath.clone();
    let mut first_indexed: Option<([f64; 3], [f64; 3])> = None;
    for mv in &mut out.moves {
        match mv {
            ToolpathMove::Rapid { to } | ToolpathMove::Linear { to, .. } => {
                *to = [q_mm(to[0]), q_mm(to[1]), q_mm(to[2])];
            }
            ToolpathMove::Arc {
                to,
                center_offset_ij,
                ..
            } => {
                *to = [q_mm(to[0]), q_mm(to[1]), q_mm(to[2])];
                *center_offset_ij = [q_mm(center_offset_ij[0]), q_mm(center_offset_ij[1])];
            }
            ToolpathMove::Drill {
                xy,
                z_bottom,
                r_plane,
                peck_depth_mm,
                ..
            } => {
                *xy = [q_mm(xy[0]), q_mm(xy[1])];
                *z_bottom = q_mm(*z_bottom);
                *r_plane = q_mm(*r_plane);
                if let Some(p) = peck_depth_mm {
                    *p = q_mm(*p);
                }
            }
            ToolpathMove::IndexWorkPlane {
                rotary,
                origin,
                euler_deg,
            } => {
                *origin = [q_mm(origin[0]), q_mm(origin[1]), q_mm(origin[2])];
                *euler_deg = [
                    q_deg(euler_deg[0]),
                    q_deg(euler_deg[1]),
                    q_deg(euler_deg[2]),
                ];
                rotary.a_deg = rotary.a_deg.map(q_deg);
                rotary.b_deg = rotary.b_deg.map(q_deg);
                rotary.c_deg = rotary.c_deg.map(q_deg);
                if first_indexed.is_none() {
                    first_indexed = Some((*origin, *euler_deg));
                }
            }
        }
    }

    if let (CamOperation::Indexed5Axis { work_plane, .. }, Some((origin, euler_deg))) =
        (&mut out.operation, first_indexed)
    {
        *work_plane = work_plane_from_zxz_euler(origin, euler_deg);
    }

    out
}

fn work_plane_from_zxz_euler(origin: [f64; 3], euler_deg: [f64; 3]) -> CamWorkPlane {
    let (si, ci) = euler_deg[0].to_radians().sin_cos();
    let (sj, cj) = euler_deg[1].to_radians().sin_cos();
    let (sk, ck) = euler_deg[2].to_radians().sin_cos();
    let x_axis = [ci * ck - si * cj * sk, si * ck + ci * cj * sk, sj * sk];
    let normal = [si * sj, -ci * sj, cj];
    CamWorkPlane::new(origin, normal, x_axis)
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
    let decimals = coord_decimals(toolpaths, options.units);
    let ang_decimals = angle_decimals(toolpaths);
    let feed_decimals = options.units.feed_decimals();
    let ang_half_ulp = 0.5 * 10_f64.powi(-(ang_decimals as i32));
    let is_nonzero_deg = |opt: Option<f64>| opt.is_some_and(|v| v.abs() >= ang_half_ulp);
    let mut active_rotary = RotaryAngles {
        a_deg: None,
        b_deg: None,
        c_deg: None,
    };
    let mut out = String::with_capacity(4096);
    let _ = writeln!(out, "%");
    let _ = writeln!(out, "O{:04}", options.program_number);
    let _ = writeln!(out, "(CADIO RS-274 G-CODE)");
    let _ = writeln!(out, "{}", options.units.modal_code());
    let _ = writeln!(out, "G90 G17 G40 G49 G80");
    let _ = writeln!(out, "G94 G91.1 G98");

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
        let mut last_rapid_line: Option<String> = None;

        for mv in &tp.moves {
            let is_drill = matches!(mv, ToolpathMove::Drill { .. });
            if in_drill_cycle && !is_drill {
                let _ = writeln!(out, "G80");
                in_drill_cycle = false;
                last_rapid_line = None;
            }
            match mv {
                ToolpathMove::Rapid { to } => {
                    let line = format!(
                        "G00 X{} Y{} Z{}",
                        fmt_coord(to[0] * scale, decimals),
                        fmt_coord(to[1] * scale, decimals),
                        fmt_coord(to[2] * scale, decimals),
                    );
                    if last_rapid_line.as_deref() != Some(line.as_str()) {
                        let _ = writeln!(out, "{line}");
                        last_rapid_line = Some(line);
                    }
                }
                ToolpathMove::Linear { to, feed_mm_min } => {
                    last_rapid_line = None;
                    let _ = writeln!(
                        out,
                        "G01 X{} Y{} Z{} F{}",
                        fmt_coord(to[0] * scale, decimals),
                        fmt_coord(to[1] * scale, decimals),
                        fmt_coord(to[2] * scale, decimals),
                        fmt_feed(*feed_mm_min * scale, feed_decimals),
                    );
                }
                ToolpathMove::Arc {
                    to,
                    center_offset_ij,
                    clockwise,
                    feed_mm_min,
                } => {
                    last_rapid_line = None;
                    let code = if *clockwise { "G02" } else { "G03" };
                    let _ = writeln!(
                        out,
                        "{code} X{} Y{} Z{} I{} J{} F{}",
                        fmt_coord(to[0] * scale, decimals),
                        fmt_coord(to[1] * scale, decimals),
                        fmt_coord(to[2] * scale, decimals),
                        fmt_coord(center_offset_ij[0] * scale, decimals),
                        fmt_coord(center_offset_ij[1] * scale, decimals),
                        fmt_feed(*feed_mm_min * scale, feed_decimals),
                    );
                }
                ToolpathMove::Drill {
                    xy,
                    z_bottom,
                    r_plane,
                    peck_depth_mm,
                    feed_mm_min,
                } => {
                    last_rapid_line = None;
                    in_drill_cycle = true;
                    if let Some(peck) = peck_depth_mm {
                        let _ = writeln!(
                            out,
                            "G98 G83 X{} Y{} Z{} R{} Q{} F{}",
                            fmt_coord(xy[0] * scale, decimals),
                            fmt_coord(xy[1] * scale, decimals),
                            fmt_coord(*z_bottom * scale, decimals),
                            fmt_coord(*r_plane * scale, decimals),
                            fmt_coord(*peck * scale, decimals),
                            fmt_feed(*feed_mm_min * scale, feed_decimals),
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "G98 G81 X{} Y{} Z{} R{} F{}",
                            fmt_coord(xy[0] * scale, decimals),
                            fmt_coord(xy[1] * scale, decimals),
                            fmt_coord(*z_bottom * scale, decimals),
                            fmt_coord(*r_plane * scale, decimals),
                            fmt_feed(*feed_mm_min * scale, feed_decimals),
                        );
                    }
                }
                ToolpathMove::IndexWorkPlane {
                    rotary,
                    origin,
                    euler_deg,
                } => {
                    last_rapid_line = None;
                    if tilted_plane_active {
                        let _ = writeln!(out, "G69");
                    }
                    // Command the requested rotary axes and explicitly zero any previously tilted
                    // axis omitted by a convention switch (e.g. AB -> BC).
                    let target_a = rotary
                        .a_deg
                        .or_else(|| is_nonzero_deg(active_rotary.a_deg).then_some(0.0));
                    let target_b = rotary
                        .b_deg
                        .or_else(|| is_nonzero_deg(active_rotary.b_deg).then_some(0.0));
                    let target_c = rotary
                        .c_deg
                        .or_else(|| is_nonzero_deg(active_rotary.c_deg).then_some(0.0));
                    let mut rot_line = String::from("G00");
                    if let Some(a) = target_a {
                        let _ = write!(rot_line, " A{}", fmt_coord(a, ang_decimals));
                    }
                    if let Some(b) = target_b {
                        let _ = write!(rot_line, " B{}", fmt_coord(b, ang_decimals));
                    }
                    if let Some(c) = target_c {
                        let _ = write!(rot_line, " C{}", fmt_coord(c, ang_decimals));
                    }
                    let _ = writeln!(out, "{rot_line}");
                    active_rotary = *rotary;
                    let _ = writeln!(
                        out,
                        "G68.2 X{} Y{} Z{} I{} J{} K{}",
                        fmt_coord(origin[0] * scale, decimals),
                        fmt_coord(origin[1] * scale, decimals),
                        fmt_coord(origin[2] * scale, decimals),
                        fmt_coord(euler_deg[0], ang_decimals),
                        fmt_coord(euler_deg[1], ang_decimals),
                        fmt_coord(euler_deg[2], ang_decimals),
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
            // `G69` cancels the tilted working plane coordinate system only; explicitly return
            // physical rotary axes to zero so subsequent non-indexed 3-axis operations execute
            // with an untilted table/head.
            if is_nonzero_deg(active_rotary.a_deg)
                || is_nonzero_deg(active_rotary.b_deg)
                || is_nonzero_deg(active_rotary.c_deg)
            {
                let mut reset_line = String::from("G00");
                if active_rotary.a_deg.is_some() {
                    let _ = write!(reset_line, " A{}", fmt_coord(0.0, ang_decimals));
                }
                if active_rotary.b_deg.is_some() {
                    let _ = write!(reset_line, " B{}", fmt_coord(0.0, ang_decimals));
                }
                if active_rotary.c_deg.is_some() {
                    let _ = write!(reset_line, " C{}", fmt_coord(0.0, ang_decimals));
                }
                let _ = writeln!(out, "{reset_line}");
            }
            active_rotary = RotaryAngles {
                a_deg: None,
                b_deg: None,
                c_deg: None,
            };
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

/// Format coordinate to `decimals` fixed places with `-0.000...` flicker strictly eliminated.
fn fmt_coord(value: f64, decimals: usize) -> String {
    let half_ulp = 0.5 * 10_f64.powi(-(decimals as i32));
    let clean = if value.abs() < half_ulp { 0.0 } else { value };
    format!("{clean:.decimals$}")
}

/// Format positive feed rate with unit-appropriate decimals, never collapsing positive feeds to `0`.
fn fmt_feed(value: f64, decimals: usize) -> String {
    let min_step = 10_f64.powi(-(decimals as i32));
    let clean = if value > 0.0 {
        value.max(min_step)
    } else if value.abs() < 0.5 * min_step {
        0.0
    } else {
        value
    };
    format!("{clean:.decimals$}")
}

/// Strip parentheses and non-ASCII characters so RS-274 comments stay strictly 7-bit ASCII valid.
fn sanitize_comment(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii() && !c.is_control() && *c != '(' && *c != ')')
        .collect()
}
