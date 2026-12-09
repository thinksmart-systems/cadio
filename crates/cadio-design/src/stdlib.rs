//! Standard parametric mechanical components built as closed-B-Rep [`Part`]s.
//!
//! Each constructor validates its geometric parameters upfront (refusing non-positive,
//! non-finite, or degenerate dimensions with [`StdlibError`]), builds deterministic
//! `cadio-design` feature programs, and applies the requested [`Placement`].

use std::f64::consts::PI;
use std::fmt;

use cadio_model::DocumentId;

use crate::part::Part;
use crate::placement::Placement;
use crate::sketch::{Plane, Sketch};
use crate::unit::mm;

/// Why a standard component constructor refused its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StdlibError {
    /// Name of the requested part (or `"<empty>"`).
    pub part: String,
    /// Human-readable reason explaining the invalid parameter.
    pub reason: String,
}

impl StdlibError {
    fn new(part: impl Into<String>, reason: impl Into<String>) -> Self {
        let part = part.into();
        Self {
            part: if part.is_empty() {
                "<empty>".to_owned()
            } else {
                part
            },
            reason: reason.into(),
        }
    }
}

impl fmt::Display for StdlibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "stdlib part `{}`: {}", self.part, self.reason)
    }
}

impl std::error::Error for StdlibError {}

fn validate_part_name(name: &str) -> Result<(), StdlibError> {
    DocumentId::new(name).map(|_| ()).map_err(|_| {
        StdlibError::new(
            name,
            "part name must be non-empty ASCII alphanumeric, `-`, or `_`",
        )
    })
}

fn require_positive(part: &str, param: &str, value: f64) -> Result<f64, StdlibError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(StdlibError::new(
            part,
            format!("`{param}` must be finite and > 0.0, got {value}"),
        ));
    }
    Ok(value)
}

fn regular_polygon(sides: usize, radius: f64) -> Vec<[f64; 2]> {
    (0..sides)
        .map(|i| {
            let angle = 2.0 * PI * (i as f64) / (sides as f64);
            [radius * angle.cos(), radius * angle.sin()]
        })
        .collect()
}

fn apply_placement(part: Part, target_feature: &str, placement: Placement) -> Part {
    if placement == Placement::origin() {
        part
    } else {
        part.place_feature("place", target_feature, placement)
    }
}

/// Build a parametric metric hex bolt blank (`hex head + cylindrical shank`).
///
/// The bearing surface under the head sits at `z = 0`, the hex head extends upward
/// to `z = head_height_mm`, and the shank extends downward to `z = -length_mm`
/// before `placement` is applied.
pub fn hex_bolt(
    name: &str,
    diameter_mm: f64,
    length_mm: f64,
    head_height_mm: f64,
    placement: Placement,
) -> Result<Part, StdlibError> {
    validate_part_name(name)?;
    let d = require_positive(name, "diameter_mm", diameter_mm)?;
    let len = require_positive(name, "length_mm", length_mm)?;
    let head_h = require_positive(name, "head_height_mm", head_height_mm)?;

    // Standard metric across-flats proportion (1.6 * D) keeps circumradius > D / 2.
    let across_flats = 1.6 * d;
    let head_radius = across_flats / 3.0_f64.sqrt();
    let hex_pts = regular_polygon(6, head_radius);

    // Overlap shank inside the head by half the head height to avoid coplanar union faces.
    let overlap = 0.5 * head_h;
    let shank_total = len + overlap;
    let shank_center_z = -len + 0.5 * shank_total;

    let part = Part::new(name)
        .sketch(
            "head",
            Sketch::on(Plane::XY)
                .at(0.5 * head_h)
                .closed_loop(hex_pts)
                .extrude(0.5 * head_h, 0.5 * head_h),
        )
        .cylinder("shank_raw", d * 0.5, shank_total)
        .place_feature(
            "shank",
            "shank_raw",
            Placement::at(mm(0.0), mm(0.0), mm(shank_center_z)),
        )
        .union("body", "head", "shank");

    Ok(apply_placement(part, "body", placement))
}

/// Build a parametric socket head cap screw (SHCS) with a recessed hex drive pocket.
///
/// The bearing surface under the head sits at `z = 0`, the cylindrical head extends
/// to `z = head_height_mm` with a recessed hex drive pocket in the top face, and
/// the cylindrical shaft extends to `z = -length_mm`.
pub fn socket_head_cap_screw(
    name: &str,
    head_dia_mm: f64,
    head_height_mm: f64,
    shaft_dia_mm: f64,
    length_mm: f64,
    socket_width_mm: f64,
    placement: Placement,
) -> Result<Part, StdlibError> {
    validate_part_name(name)?;
    let hd = require_positive(name, "head_dia_mm", head_dia_mm)?;
    let hh = require_positive(name, "head_height_mm", head_height_mm)?;
    let sd = require_positive(name, "shaft_dia_mm", shaft_dia_mm)?;
    let len = require_positive(name, "length_mm", length_mm)?;
    let sw = require_positive(name, "socket_width_mm", socket_width_mm)?;

    if hd <= sd {
        return Err(StdlibError::new(
            name,
            format!("`head_dia_mm` ({hd}) must be greater than `shaft_dia_mm` ({sd})"),
        ));
    }
    let socket_radius = sw / 3.0_f64.sqrt();
    if 2.0 * socket_radius >= hd {
        return Err(StdlibError::new(
            name,
            format!(
                "`socket_width_mm` ({sw}, circumdiameter {:.3}) must fit inside `head_dia_mm` ({hd})",
                2.0 * socket_radius
            ),
        ));
    }

    let overlap = 0.25 * hh;
    let shaft_total = len + overlap;
    let shaft_center_z = -len + 0.5 * shaft_total;
    let socket_depth = 0.6 * hh;
    let socket_ext = socket_depth + 1.0;
    let head_pts = regular_polygon(32, 0.5 * hd);
    let hex_pts = regular_polygon(6, socket_radius);

    let part = Part::new(name)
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
                // Overshoot the top face so boolean subtraction cuts cleanly without coplanar faces.
                .extrude(0.5 * socket_ext, 0.5 * socket_ext),
        )
        .subtract("head_socketed", "head", "socket")
        .cylinder("shaft_raw", sd * 0.5, shaft_total)
        .place_feature(
            "shaft",
            "shaft_raw",
            Placement::at(mm(0.0), mm(0.0), mm(shaft_center_z)),
        )
        .union("body", "head_socketed", "shaft");

    Ok(apply_placement(part, "body", placement))
}

/// Build a parametric flat washer (`annular ring` from `z = 0` to `z = thickness_mm`).
pub fn washer(
    name: &str,
    inner_dia_mm: f64,
    outer_dia_mm: f64,
    thickness_mm: f64,
    placement: Placement,
) -> Result<Part, StdlibError> {
    validate_part_name(name)?;
    let id = require_positive(name, "inner_dia_mm", inner_dia_mm)?;
    let od = require_positive(name, "outer_dia_mm", outer_dia_mm)?;
    let t = require_positive(name, "thickness_mm", thickness_mm)?;

    if od <= id {
        return Err(StdlibError::new(
            name,
            format!("`outer_dia_mm` ({od}) must be greater than `inner_dia_mm` ({id})"),
        ));
    }

    let part = Part::new(name).revolve("ring", id * 0.5, od * 0.5, od * 0.5, t);
    Ok(apply_placement(part, "ring", placement))
}

/// Build a parametric ball bearing (`stepped bearing ring` with chamfered raceway shoulder).
///
/// Sits on `z in [0, width_mm]` centered on the Z axis before `placement`.
pub fn ball_bearing(
    name: &str,
    bore_dia_mm: f64,
    outer_dia_mm: f64,
    width_mm: f64,
    placement: Placement,
) -> Result<Part, StdlibError> {
    validate_part_name(name)?;
    let bore = require_positive(name, "bore_dia_mm", bore_dia_mm)?;
    let outer = require_positive(name, "outer_dia_mm", outer_dia_mm)?;
    let width = require_positive(name, "width_mm", width_mm)?;

    if outer <= bore {
        return Err(StdlibError::new(
            name,
            format!("`outer_dia_mm` ({outer}) must be greater than `bore_dia_mm` ({bore})"),
        ));
    }

    let r_bore = bore * 0.5;
    let r_outer = outer * 0.5;
    let radial_span = r_outer - r_bore;
    let top_outer = r_outer - 0.15 * radial_span;

    // Stepped bearing ring profile revolved cleanly about Z.
    let stepped = Part::new(name).revolve("ring", r_bore, r_outer, top_outer, width);
    Ok(apply_placement(stepped, "ring", placement))
}

/// Build a deterministic 2020-style aluminum T-slot extrusion profile along `+Z`.
///
/// The square cross-section of side `profile_size_mm` is centered on `(0, 0)` in XY
/// with four symmetric T-slots and a central axial bore, extruded over `z in [0, length_mm]`.
pub fn t_slot_extrusion(
    name: &str,
    profile_size_mm: f64,
    length_mm: f64,
    placement: Placement,
) -> Result<Part, StdlibError> {
    validate_part_name(name)?;
    let s = require_positive(name, "profile_size_mm", profile_size_mm)?;
    let len = require_positive(name, "length_mm", length_mm)?;

    let half = 0.5 * s;
    let chamfer = 0.05 * s;
    let mouth = 0.14 * s;
    let pocket = 0.24 * s;
    let lip = half - 0.08 * s;
    let floor = half - 0.18 * s;
    let bore_radius = 0.125 * s;

    let outer = vec![
        // Top (+Y) edge & T-slot
        [half - chamfer, half],
        [mouth, half],
        [mouth, lip],
        [pocket, lip],
        [pocket, floor],
        [-pocket, floor],
        [-pocket, lip],
        [-mouth, lip],
        [-mouth, half],
        [-(half - chamfer), half],
        // Left (-X) edge & T-slot
        [-half, half - chamfer],
        [-half, mouth],
        [-lip, mouth],
        [-lip, pocket],
        [-floor, pocket],
        [-floor, -pocket],
        [-lip, -pocket],
        [-lip, -mouth],
        [-half, -mouth],
        [-half, -(half - chamfer)],
        // Bottom (-Y) edge & T-slot
        [-(half - chamfer), -half],
        [-mouth, -half],
        [-mouth, -lip],
        [-pocket, -lip],
        [-pocket, -floor],
        [pocket, -floor],
        [pocket, -lip],
        [mouth, -lip],
        [mouth, -half],
        [half - chamfer, -half],
        // Right (+X) edge & T-slot
        [half, -(half - chamfer)],
        [half, -mouth],
        [lip, -mouth],
        [lip, -pocket],
        [floor, -pocket],
        [floor, pocket],
        [lip, pocket],
        [lip, mouth],
        [half, mouth],
        [half, half - chamfer],
    ];
    let mut bore_hole = regular_polygon(16, bore_radius);
    bore_hole.reverse();

    let part = Part::new(name).sketch(
        "extrusion",
        Sketch::on(Plane::XY)
            .at(0.5 * len)
            .closed_loop(outer)
            .hole(bore_hole)
            .extrude(0.5 * len, 0.5 * len),
    );

    Ok(apply_placement(part, "extrusion", placement))
}

/// Build a parametric cantilever snap-fit hook beam.
///
/// The beam root sits at `x = 0`, extends along `+X` to `length_mm`, is centered in `Y`
/// across `[-width_mm / 2, +width_mm / 2]`, and has beam thickness `thickness_mm` in `+Z`
/// topped at the free end by a retention barb of `hook_depth_mm` and `hook_height_mm`.
pub fn snap_cantilever(
    name: &str,
    length_mm: f64,
    width_mm: f64,
    thickness_mm: f64,
    hook_depth_mm: f64,
    hook_height_mm: f64,
    placement: Placement,
) -> Result<Part, StdlibError> {
    validate_part_name(name)?;
    let len = require_positive(name, "length_mm", length_mm)?;
    let w = require_positive(name, "width_mm", width_mm)?;
    let t = require_positive(name, "thickness_mm", thickness_mm)?;
    let hd = require_positive(name, "hook_depth_mm", hook_depth_mm)?;
    let hh = require_positive(name, "hook_height_mm", hook_height_mm)?;

    if hd >= len {
        return Err(StdlibError::new(
            name,
            format!("`hook_depth_mm` ({hd}) must be strictly less than `length_mm` ({len})"),
        ));
    }

    // `Plane::XZ` has `u = +X` and `v = -Z`, so negating Z puts the hook in `+Z` (CCW in `(u, v)`).
    let profile = vec![
        [0.0, 0.0],
        [0.0, -t],
        [len - hd, -t],
        [len - hd, -(t + hh)],
        [len - 0.65 * hd, -(t + hh)],
        [len, -t],
        [len, 0.0],
    ];

    let part = Part::new(name).sketch(
        "cantilever",
        Sketch::on(Plane::XZ)
            .closed_loop(profile)
            .extrude(0.5 * w, 0.5 * w),
    );

    Ok(apply_placement(part, "cantilever", placement))
}
