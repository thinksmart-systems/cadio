//! Parametric original gearbox housing, unseen family stocks, semantic edge selectors,
//! protected interface checks, and signed reference section probes.

use std::f64::consts::PI;

use cadio_model::{
    Body, CurveDef, EntityId, Plane, Point2, Point3, Profile, Sense, SurfaceDef, Tolerance, Vector3,
};
use serde::{Deserialize, Serialize};

use crate::Limit;
use crate::capability::BooleanOperation;
use crate::error::KernelError;
use crate::extrude::{extrude, extrude_on};
use crate::mass::try_face_area;
use crate::solid_boolean::{combine_bodies, merge_faces};
use crate::validate::validate;

/// Parameters for the original parametric Gearbox Housing benchmark part.
///
/// Coordinate frame (mm):
/// - Mounting flange rests on `z = 0` (`-Z` outward normal = **protected mounting face**)
///   and extends to `z = flange_thickness`, spanning `[-flange_length_x/2, +flange_length_x/2]`
///   in X and `[-flange_width_y/2, +flange_width_y/2]` in Y.
/// - Cylindrical bolt/bearing boss sits at `(boss_x, 0)` with radius `boss_radius` rising from
///   `z = 0` to `z = flange_thickness + boss_height`, pierced by a coaxial **protected through-bore**
///   of radius `bore_radius`.
/// - Two parallel longitudinal ribs run along `+X` from `x = boss_x` to `x = +flange_length_x/2`,
///   separated by clear channel width `rib_gap` (inner walls at `y = ±rib_gap/2`, outer walls at
///   `y = ±(rib_gap/2 + rib_width)`), height `rib_height` above `z = flange_thickness`.
/// - One transverse crossing rib of width `rib_width` and height `rib_height` runs along `Y` at
///   `x in [cross_rib_x - rib_width/2, cross_rib_x + rib_width/2]` spanning `[-flange_width_y/2, +flange_width_y/2]`,
///   forming T/X junctions with the parallel ribs and meeting the outer flange walls.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GearboxHousingSpec {
    pub flange_length_x: f64,
    pub flange_width_y: f64,
    pub flange_thickness: f64,
    pub boss_x: f64,
    pub boss_radius: f64,
    pub boss_height: f64,
    pub bore_radius: f64,
    pub rib_gap: f64,
    pub rib_width: f64,
    pub rib_height: f64,
    pub cross_rib_x: f64,
}

impl Default for GearboxHousingSpec {
    fn default() -> Self {
        Self {
            flange_length_x: 64.0,
            flange_width_y: 44.0,
            flange_thickness: 6.0,
            boss_x: -10.0,
            boss_radius: 10.0,
            boss_height: 14.0,
            bore_radius: 5.0,
            rib_gap: 6.0,
            rib_width: 4.0,
            rib_height: 8.0,
            cross_rib_x: 18.0,
        }
    }
}

/// Extrude `profile` centered at `(cx, cy)` across exact Z interval `[z0, z1]`.
fn extrude_z_span(
    profile: &Profile,
    cx: f64,
    cy: f64,
    z0: f64,
    z1: f64,
    tol: Tolerance,
) -> Result<Body, KernelError> {
    let half = (z1 - z0) * 0.5;
    let mid_z = 0.5 * (z0 + z1);
    let plane = Plane::new(
        Point3::new(cx, cy, mid_z),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let mut body = extrude_on(
        profile,
        plane,
        Limit::offset(half),
        Limit::offset(half),
        tol,
    )?;
    body.sweep = None;
    Ok(body)
}

impl GearboxHousingSpec {
    /// Narrow-pitch variant probing contact threshold at smaller radius (`rib_gap = 4.0 mm`).
    pub fn narrow_pitch() -> Self {
        Self {
            rib_gap: 4.0,
            ..Self::default()
        }
    }

    /// Close-boss variant reducing the boss-to-crossing-rib bay length (`cross_rib_x = 12.0 mm`).
    pub fn close_boss() -> Self {
        Self {
            cross_rib_x: 12.0,
            ..Self::default()
        }
    }

    /// Thin-wall variant tightening flange and rib walls (`flange_thickness = 4.0`, `rib_width = 3.0`).
    pub fn thin_wall() -> Self {
        Self {
            flange_thickness: 4.0,
            rib_width: 3.0,
            ..Self::default()
        }
    }

    /// Half flange X span.
    pub fn half_x(&self) -> f64 {
        self.flange_length_x * 0.5
    }

    /// Half flange Y span.
    pub fn half_y(&self) -> f64 {
        self.flange_width_y * 0.5
    }

    /// Y coordinate of the positive inner rib wall (`+rib_gap / 2`).
    pub fn rib_inner_y(&self) -> f64 {
        self.rib_gap * 0.5
    }

    /// Y coordinate of the positive outer rib wall (`rib_gap / 2 + rib_width`).
    pub fn rib_outer_y(&self) -> f64 {
        self.rib_gap * 0.5 + self.rib_width
    }

    /// X coordinate where the inner rib wall meets the outer boss cylinder.
    pub fn rib_inner_boss_x(&self) -> f64 {
        let dy = self.rib_inner_y();
        self.boss_x
            + (self.boss_radius * self.boss_radius - dy * dy)
                .max(0.0)
                .sqrt()
    }

    /// X coordinate where the outer rib wall meets the outer boss cylinder.
    pub fn rib_outer_boss_x(&self) -> f64 {
        let dy = self.rib_outer_y();
        self.boss_x
            + (self.boss_radius * self.boss_radius - dy * dy)
                .max(0.0)
                .sqrt()
    }

    /// Left X face of the crossing rib.
    pub fn cross_x_lo(&self) -> f64 {
        self.cross_rib_x - self.rib_width * 0.5
    }

    /// Right X face of the crossing rib.
    pub fn cross_x_hi(&self) -> f64 {
        self.cross_rib_x + self.rib_width * 0.5
    }

    /// X coordinate of Reference Section S1 (midpoint of the outer opposing-rib bay).
    pub fn section_s1_x(&self) -> f64 {
        0.5 * (self.cross_x_hi() + self.half_x())
    }

    /// X coordinate of Reference Section S1b (midpoint of the inner opposing-rib bay between boss and crossing rib).
    pub fn section_s1_inner_x(&self) -> f64 {
        0.5 * (self.rib_inner_boss_x() + self.cross_x_lo())
    }

    /// Clear X bay length between boss perimeter at `y = 0` and the crossing rib inner wall.
    pub fn boss_to_cross_bay_mm(&self) -> f64 {
        self.cross_x_lo() - (self.boss_x + self.boss_radius)
    }

    /// Exact closed-form area of the protected mounting face at `z = 0` (`mm²`).
    pub fn analytical_mounting_area_mm2(&self) -> f64 {
        self.flange_length_x * self.flange_width_y - PI * self.bore_radius * self.bore_radius
    }

    /// Exact closed-form volume of the unblended gearbox housing stock (`mm³`).
    pub fn analytical_stock_volume_mm3(&self) -> f64 {
        let flange = self.flange_length_x * self.flange_width_y * self.flange_thickness;
        let boss_above_flange = PI * self.boss_radius * self.boss_radius * self.boss_height;
        let through_bore =
            PI * self.bore_radius * self.bore_radius * (self.flange_thickness + self.boss_height);

        // Two longitudinal ribs extend from `boss_x` to `+half_x`, excluding their overlap with
        // the circular boss (`x^2 + y^2 <= boss_radius^2` in local boss coordinates).
        let y0 = self.rib_inner_y();
        let y1 = self.rib_outer_y();
        let integral_sqrt = |y: f64, r: f64| -> f64 {
            let clamped = y.clamp(-r, r);
            0.5 * (clamped * (r * r - clamped * clamped).max(0.0).sqrt()
                + r * r * (clamped / r).asin())
        };
        // Area of one rib strip `x >= 0, y in [y0, y1]` inside circle of radius `boss_radius`.
        let one_rib_in_boss =
            integral_sqrt(y1, self.boss_radius) - integral_sqrt(y0, self.boss_radius);
        let one_rib_total_rect = (self.half_x() - self.boss_x) * self.rib_width;
        let two_ribs_area_outside_boss = 2.0 * (one_rib_total_rect - one_rib_in_boss);

        // Crossing rib spans `y in [-half_y, +half_y]` with width `rib_width`, strictly outside
        // the boss (`cross_x_lo > boss_x + boss_radius`), overlapping each longitudinal rib in a
        // `rib_width x rib_width` square.
        let cross_rib_extra_area = self.rib_width * (self.flange_width_y - 2.0 * self.rib_width);
        let ribs_above_flange =
            (two_ribs_area_outside_boss + cross_rib_extra_area) * self.rib_height;

        flange + boss_above_flange + ribs_above_flange - through_bore
    }

    /// Build the exact closed-manifold B-Rep solid for this gearbox housing.
    pub fn build(&self, tol: Tolerance) -> Result<Body, KernelError> {
        let flange = extrude_z_span(
            &Profile::rectangle(self.flange_length_x, self.flange_width_y),
            0.0,
            0.0,
            0.0,
            self.flange_thickness,
            tol,
        )?;

        let overlap = (self.flange_thickness * 0.5).min(2.0);
        let rib_poly = self.rib_network_polygon()?;
        let ribs = extrude_z_span(
            &rib_poly,
            0.0,
            0.0,
            self.flange_thickness - overlap,
            self.flange_thickness + self.rib_height,
            tol,
        )?;

        let boss = extrude_z_span(
            &Profile::circle(self.boss_radius),
            self.boss_x,
            0.0,
            self.flange_thickness - overlap,
            self.flange_thickness + self.boss_height,
            tol,
        )?;

        let with_ribs = combine_bodies(&flange, &ribs, BooleanOperation::Union, tol)?;
        let with_boss = combine_bodies(&with_ribs, &boss, BooleanOperation::Union, tol)?;
        let merged = merge_faces(&with_boss, tol);
        let bore_tool = extrude_z_span(
            &Profile::circle(self.bore_radius),
            self.boss_x,
            0.0,
            -2.0,
            self.flange_thickness + self.boss_height + 2.0,
            tol,
        )?;
        let with_bore = combine_bodies(&merged, &bore_tool, BooleanOperation::Removal, tol)?;
        let final_body = merge_faces(&with_bore, tol);
        validate(&final_body).map_err(|_| KernelError::InvalidTopology {
            check: "gearbox housing solid failed structural validation",
        })?;
        Ok(final_body)
    }

    /// Construct the single simple CCW 2D polygon describing the two parallel ribs joined by the
    /// crossing rib (20 vertices, strictly non-self-intersecting).
    fn rib_network_polygon(&self) -> Result<Profile, KernelError> {
        let x_start = self.boss_x;
        let x_lo = self.cross_x_lo();
        let x_hi = self.cross_x_hi();
        let x_end = self.half_x();
        let y_in = self.rib_inner_y();
        let y_out = self.rib_outer_y();
        let y_max = self.half_y();

        // Walk counter-clockwise around the H/ladder rib network:
        let pts = [
            Point2::new(x_lo, -y_max),
            Point2::new(x_hi, -y_max),
            Point2::new(x_hi, -y_out),
            Point2::new(x_end, -y_out),
            Point2::new(x_end, -y_in),
            Point2::new(x_hi, -y_in),
            Point2::new(x_hi, y_in),
            Point2::new(x_end, y_in),
            Point2::new(x_end, y_out),
            Point2::new(x_hi, y_out),
            Point2::new(x_hi, y_max),
            Point2::new(x_lo, y_max),
            Point2::new(x_lo, y_out),
            Point2::new(x_start, y_out),
            Point2::new(x_start, y_in),
            Point2::new(x_lo, y_in),
            Point2::new(x_lo, -y_in),
            Point2::new(x_start, -y_in),
            Point2::new(x_start, -y_out),
            Point2::new(x_lo, -y_out),
        ];
        Profile::polyline(&pts).map_err(|_| KernelError::Degenerate {
            what: "gearbox rib network polyline is degenerate",
        })
    }
}

/// Semantic geometric edge selector that re-identifies edges on intermediate or imported B-Rep
/// bodies without relying on stale `EntityId`s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SemanticEdgeSelector {
    /// Straight edge whose endpoints match `[p0, p1]` (either orientation) within `tol_mm`.
    Segment {
        label: String,
        p0: [f64; 3],
        p1: [f64; 3],
        tol_mm: f64,
    },
    /// Straight edge lying along an axis-aligned line passing through `midpoint` with direction
    /// `axis` (survives endpoint trimming after adjacent blends!).
    LineTrack {
        label: String,
        anchor: [f64; 3],
        axis: [f64; 3],
        tol_mm: f64,
    },
    /// Closed or open circular edge centered at `centre`, normal `normal`, radius `radius`.
    CircleTrack {
        label: String,
        centre: [f64; 3],
        normal: [f64; 3],
        radius: f64,
        tol_mm: f64,
    },
    /// Intentionally coarse plane-level filter used to test ambiguous selector detection
    /// (Spec Scenario: imported topology cannot identify the requested edge).
    PlaneFilter {
        label: String,
        z_plane: f64,
        tol_mm: f64,
    },
}

impl SemanticEdgeSelector {
    /// Human-readable selector label.
    pub fn label(&self) -> &str {
        match self {
            Self::Segment { label, .. }
            | Self::LineTrack { label, .. }
            | Self::CircleTrack { label, .. }
            | Self::PlaneFilter { label, .. } => label,
        }
    }
}

/// Result of resolving a [`SemanticEdgeSelector`] on a body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectionOutcome {
    /// Exactly one unique edge matched.
    Unique(EntityId),
    /// A closed circular rim split into multiple co-circular arcs summing to `2*pi`.
    Ring(Vec<EntityId>),
    /// Multiple distinct edges matched the selector (must be reported, never guessed).
    Ambiguous(Vec<EntityId>),
    /// No edge matched.
    Missing,
}

/// Resolve a semantic geometric selector against `body`.
pub fn resolve_selector(body: &Body, selector: &SemanticEdgeSelector) -> SelectionOutcome {
    let mut matches = Vec::new();
    match selector {
        SemanticEdgeSelector::Segment { p0, p1, tol_mm, .. } => {
            let a = Point3::new(p0[0], p0[1], p0[2]);
            let b = Point3::new(p1[0], p1[1], p1[2]);
            for edge in &body.edges {
                let (Some(v0), Some(v1)) =
                    (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
                else {
                    continue;
                };
                let direct = v0.point.distance(a) <= *tol_mm && v1.point.distance(b) <= *tol_mm;
                let rev = v0.point.distance(b) <= *tol_mm && v1.point.distance(a) <= *tol_mm;
                if direct || rev {
                    matches.push(edge.id);
                }
            }
        }
        SemanticEdgeSelector::LineTrack {
            anchor,
            axis,
            tol_mm,
            ..
        } => {
            let origin = Point3::new(anchor[0], anchor[1], anchor[2]);
            let Some(dir) = Vector3::new(axis[0], axis[1], axis[2]).normalized() else {
                return SelectionOutcome::Missing;
            };
            for edge in &body.edges {
                let Some(curve) = body.curve(edge.curve) else {
                    continue;
                };
                if !matches!(curve, CurveDef::Line { .. } | CurveDef::Nurbs(_)) {
                    continue;
                }
                let (Some(v0), Some(v1)) =
                    (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
                else {
                    continue;
                };
                let Some(ed) = (v1.point - v0.point).normalized() else {
                    continue;
                };
                if ed.dot(dir).abs() < 1.0 - 1e-4 {
                    continue;
                }
                let dist_to_line = |p: Point3| -> f64 {
                    let v = p - origin;
                    (v - dir * v.dot(dir)).length()
                };
                let mid = curve.point_at(0.5);
                let along = (mid - origin).dot(dir);
                let half_len = v0.point.distance(v1.point) * 0.5 + *tol_mm;
                if dist_to_line(v0.point) <= *tol_mm
                    && dist_to_line(v1.point) <= *tol_mm
                    && dist_to_line(mid) <= *tol_mm
                    && along.abs() <= half_len
                {
                    matches.push(edge.id);
                }
            }
        }
        SemanticEdgeSelector::CircleTrack {
            centre,
            normal,
            radius,
            tol_mm,
            ..
        } => {
            let c_exp = Point3::new(centre[0], centre[1], centre[2]);
            let Some(n_exp) = Vector3::new(normal[0], normal[1], normal[2]).normalized() else {
                return SelectionOutcome::Missing;
            };
            let mut total_span = 0.0_f64;
            for edge in &body.edges {
                let Some(CurveDef::Circle {
                    centre: c,
                    normal: n,
                    radius: r,
                    span,
                    ..
                }) = body.curve(edge.curve)
                else {
                    continue;
                };
                if c.distance(c_exp) <= *tol_mm
                    && (*r - *radius).abs() <= *tol_mm
                    && n.normalized()
                        .is_some_and(|nu| nu.dot(n_exp).abs() >= 1.0 - 1e-4)
                {
                    matches.push(edge.id);
                    total_span += span.abs();
                }
            }
            if matches.len() > 1 && (total_span - 2.0 * PI).abs() <= 1e-2 {
                return SelectionOutcome::Ring(matches);
            }
        }
        SemanticEdgeSelector::PlaneFilter {
            z_plane, tol_mm, ..
        } => {
            for edge in &body.edges {
                let (Some(v0), Some(v1)) =
                    (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
                else {
                    continue;
                };
                if (v0.point.z - *z_plane).abs() <= *tol_mm
                    && (v1.point.z - *z_plane).abs() <= *tol_mm
                {
                    matches.push(edge.id);
                }
            }
        }
    }
    match matches.as_slice() {
        [] => SelectionOutcome::Missing,
        [only] => SelectionOutcome::Unique(*only),
        _ => SelectionOutcome::Ambiguous(matches),
    }
}

/// Frozen selectors for key blend regions on [`GearboxHousingSpec`].
impl GearboxHousingSpec {
    /// Opposing rib roots in the outer bay (`x in [cross_x_hi, half_x]`, `z = flange_thickness`).
    pub fn outer_bay_rib_root_selectors(&self) -> [SemanticEdgeSelector; 2] {
        let xm = self.section_s1_x();
        let z = self.flange_thickness;
        let yi = self.rib_inner_y();
        [
            SemanticEdgeSelector::LineTrack {
                label: "outer_bay_left_rib_root".to_string(),
                anchor: [xm, -yi, z],
                axis: [1.0, 0.0, 0.0],
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "outer_bay_right_rib_root".to_string(),
                anchor: [xm, yi, z],
                axis: [1.0, 0.0, 0.0],
                tol_mm: 1e-3,
            },
        ]
    }

    /// Crossing rib root facing the outer flange bay (`x = cross_x_hi`, `y in [-rib_inner_y, +rib_inner_y]`, `z = flange_thickness`).
    pub fn outer_bay_cross_rib_root_selector(&self) -> SemanticEdgeSelector {
        SemanticEdgeSelector::LineTrack {
            label: "outer_bay_cross_rib_root".to_string(),
            anchor: [self.cross_x_hi(), 0.0, self.flange_thickness],
            axis: [0.0, 1.0, 0.0],
            tol_mm: 1e-3,
        }
    }

    /// Opposing rib roots in the inner bay between the convex boss and crossing rib.
    pub fn inner_bay_rib_root_selectors(&self) -> [SemanticEdgeSelector; 2] {
        let xm = self.section_s1_inner_x();
        let z = self.flange_thickness;
        let yi = self.rib_inner_y();
        [
            SemanticEdgeSelector::LineTrack {
                label: "inner_bay_left_rib_root".to_string(),
                anchor: [xm, -yi, z],
                axis: [1.0, 0.0, 0.0],
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "inner_bay_right_rib_root".to_string(),
                anchor: [xm, yi, z],
                axis: [1.0, 0.0, 0.0],
                tol_mm: 1e-3,
            },
        ]
    }

    /// Vertical rib-to-boss junction edges where inner rib walls meet the convex cylindrical boss.
    pub fn rib_to_boss_junction_selectors(&self) -> [SemanticEdgeSelector; 2] {
        let xb = self.rib_inner_boss_x();
        let yi = self.rib_inner_y();
        let zm = self.flange_thickness + self.rib_height * 0.5;
        [
            SemanticEdgeSelector::LineTrack {
                label: "left_rib_to_boss_junction".to_string(),
                anchor: [xb, -yi, zm],
                axis: [0.0, 0.0, 1.0],
                tol_mm: 5e-2,
            },
            SemanticEdgeSelector::LineTrack {
                label: "right_rib_to_boss_junction".to_string(),
                anchor: [xb, yi, zm],
                axis: [0.0, 0.0, 1.0],
                tol_mm: 5e-2,
            },
        ]
    }

    /// Outer flange-edge rib root edges (on the exterior of the two longitudinal ribs).
    pub fn flange_outer_rib_root_selectors(&self) -> [SemanticEdgeSelector; 2] {
        let xm = self.section_s1_x();
        let z = self.flange_thickness;
        let yo = self.rib_outer_y();
        [
            SemanticEdgeSelector::LineTrack {
                label: "outer_left_flange_rib_root".to_string(),
                anchor: [xm, -yo, z],
                axis: [1.0, 0.0, 0.0],
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "outer_right_flange_rib_root".to_string(),
                anchor: [xm, yo, z],
                axis: [1.0, 0.0, 0.0],
                tol_mm: 1e-3,
            },
        ]
    }

    /// Top circular rim of the bolt/bearing boss (`z = flange_thickness + boss_height`).
    pub fn boss_top_rim_selector(&self) -> SemanticEdgeSelector {
        SemanticEdgeSelector::CircleTrack {
            label: "boss_top_outer_rim".to_string(),
            centre: [self.boss_x, 0.0, self.flange_thickness + self.boss_height],
            normal: [0.0, 0.0, 1.0],
            radius: self.boss_radius,
            tol_mm: 1e-3,
        }
    }
}

/// Protected interface specification attached to a part family.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProtectedInterfaces {
    /// Expected mounting plane `z = mounting_z` with outward normal `-Z` and exact area `mm²`.
    pub mounting_z: f64,
    pub mounting_area_mm2: f64,
    /// Optional coaxial bore (`centre_x`, `centre_y`, `radius`, `[z_min, z_max]`).
    pub bore: Option<ProtectedBore>,
}

/// Coaxial protected cylindrical bore specification.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProtectedBore {
    pub centre_x: f64,
    pub centre_y: f64,
    pub radius: f64,
    pub z_min: f64,
    pub z_max: f64,
}

/// Protected interfaces (bottom mounting face + through-bore) for this housing.
impl GearboxHousingSpec {
    pub fn protected_interfaces(&self) -> ProtectedInterfaces {
        ProtectedInterfaces {
            mounting_z: 0.0,
            mounting_area_mm2: self.analytical_mounting_area_mm2(),
            bore: Some(ProtectedBore {
                centre_x: self.boss_x,
                centre_y: 0.0,
                radius: self.bore_radius,
                z_min: 0.0,
                z_max: self.flange_thickness + self.boss_height,
            }),
        }
    }
}

/// Measured protected-interface deviations on a candidate body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProtectedCheckResult {
    pub mounting_dev_mm: Option<f64>,
    pub mounting_area_err_mm2: Option<f64>,
    pub bore_dev_mm: Option<f64>,
    pub bore_span_ok: Option<bool>,
}

/// Independently verify protected planar mounting face and coaxial bore on `body`.
pub fn check_protected_interfaces(
    body: &Body,
    spec: &ProtectedInterfaces,
    tol: Tolerance,
) -> ProtectedCheckResult {
    let mut mounting_max_dev: Option<f64> = None;
    let mut mounting_area_sum = 0.0;
    let mut mounting_found = false;

    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let Some(surf) = body.surface(face.surface) else {
            continue;
        };
        let SurfaceDef::Plane { origin, normal } = surf else {
            continue;
        };
        let outward = match face.sense {
            Sense::Forward => *normal,
            Sense::Reversed => *normal * -1.0,
        };
        let Some(nu) = outward.normalized() else {
            continue;
        };
        if nu.z < -0.999 {
            // Check plane origin, vertex heights, and plane-normal tilt across the mounting face.
            let mut face_max_dev = (origin.z - spec.mounting_z)
                .abs()
                .max(nu.x.hypot(nu.y) * spec.mounting_area_mm2.sqrt());
            for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                if let Some(edge) = body.edge(coedge.edge) {
                    for vid in edge.vertices {
                        if let Some(v) = body.vertex(vid) {
                            face_max_dev = face_max_dev.max((v.point.z - spec.mounting_z).abs());
                        }
                    }
                }
            }
            if face_max_dev <= 0.5 {
                mounting_found = true;
                mounting_max_dev =
                    Some(mounting_max_dev.map_or(face_max_dev, |m| m.max(face_max_dev)));
                if let Ok(area) = try_face_area(body, face, surf) {
                    mounting_area_sum += area;
                }
            }
        }
    }

    let mounting_area_err_mm2 =
        mounting_found.then(|| (mounting_area_sum - spec.mounting_area_mm2).abs());

    let (bore_dev_mm, bore_span_ok) = if let Some(bore) = spec.bore {
        let mut max_dev: Option<f64> = None;
        let mut z_lo = f64::INFINITY;
        let mut z_hi = f64::NEG_INFINITY;
        let mut found = false;
        let z_mid = 0.5 * (bore.z_min + bore.z_max);
        for face in body.shells.iter().flat_map(|s| &s.faces) {
            let Some(SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            }) = body.surface(face.surface)
            else {
                continue;
            };
            // Bore is an inward-facing cylinder (sense == Reversed on standard extrude/cut).
            if face.sense != Sense::Reversed {
                continue;
            }
            let Some(au) = axis.normalized() else {
                continue;
            };
            if au.z.abs() < 0.99 {
                continue;
            }
            // Evaluate the cylinder centerline across the full protected Z interval [z_min, z_max]
            // so even a slight bore-axis tilt (e.g., 0.01 rad over 20 mm) is captured accurately.
            let centerline_off_at = |z: f64| {
                let s = (z - origin.z) / au.z;
                let cx = origin.x + au.x * s;
                let cy = origin.y + au.y * s;
                (cx - bore.centre_x).hypot(cy - bore.centre_y)
            };
            let mid_off = centerline_off_at(z_mid).max((*radius - bore.radius).abs());
            if mid_off <= 0.5 {
                let end_off = centerline_off_at(bore.z_min).max(centerline_off_at(bore.z_max));
                let mut face_dev = end_off + (*radius - bore.radius).abs();
                found = true;
                for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                    if let Some(edge) = body.edge(coedge.edge)
                        && let Some(curve) = body.curve(edge.curve)
                    {
                        for t in [0.0, 0.5, 1.0] {
                            let pt = curve.point_at(t);
                            z_lo = z_lo.min(pt.z);
                            z_hi = z_hi.max(pt.z);
                            let radial_err = ((pt.x - bore.centre_x).hypot(pt.y - bore.centre_y)
                                - bore.radius)
                                .abs();
                            face_dev = face_dev.max(radial_err);
                        }
                    }
                }
                max_dev = Some(max_dev.map_or(face_dev, |m| m.max(face_dev)));
            }
        }
        if found {
            let span_ok = (z_lo - bore.z_min).abs() <= tol.linear() * 100.0
                && (z_hi - bore.z_max).abs() <= tol.linear() * 100.0;
            (max_dev, Some(span_ok))
        } else {
            (None, Some(false))
        }
    } else {
        (None, None)
    };

    ProtectedCheckResult {
        mounting_dev_mm: mounting_max_dev,
        mounting_area_err_mm2,
        bore_dev_mm,
        bore_span_ok,
    }
}

/// Signed reference section measurements on a gearbox housing or opposing-rib channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignedSectionReport {
    /// Section plane coordinate (`x` for Y-Z cross-section across opposing ribs).
    pub section_x_mm: f64,
    /// Signed remaining land width between left and right floor contacts (`y_right - y_left`).
    /// Positive = flat remains, zero = tangent meeting seam, negative = crossed contacts.
    pub signed_land_mm: Option<f64>,
    /// Minimum vertical thickness from the floor contact down to the mounting plane (`z = 0`).
    pub floor_thickness_mm: Option<f64>,
    /// Minimum radial clearance from any blend face to the protected bore wall (`mm`).
    pub min_bore_clearance_mm: Option<f64>,
    /// Sampled 3D points along the blend section for separate shape review.
    pub section_points: Vec<[f64; 3]>,
}

/// Measure signed remaining land across opposing rib fillets on a horizontal floor plane `z = floor_z`
/// along either an X-running channel (`channel_along_y = false`, walls at `y = center_perp ± half_gap`)
/// or a Y-running channel (`channel_along_y = true`, walls at `x = center_perp ± half_gap`).
#[allow(clippy::too_many_arguments)]
pub fn measure_opposing_channel_section(
    body: &Body,
    span_lo: f64,
    span_hi: f64,
    center_perp: f64,
    half_gap: f64,
    floor_z: f64,
    channel_along_y: bool,
    bore: Option<ProtectedBore>,
) -> SignedSectionReport {
    let tol = (body.tolerance.linear() * 32.0).max(1e-5);
    let section_pos = 0.5 * (span_lo + span_hi);
    let mut contacts = [None::<f64>; 2];
    let mut min_floor_z = f64::INFINITY;
    let mut section_points = Vec::new();
    let mut min_bore_clearance = f64::INFINITY;

    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let Some(surf) = body.surface(face.surface) else {
            continue;
        };
        let SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } = surf
        else {
            continue;
        };
        let Some(au) = axis.normalized() else {
            continue;
        };
        if au.z.abs() > 0.5 {
            continue;
        }
        let along_ok = if channel_along_y {
            au.y.abs() >= 0.95
        } else {
            au.x.abs() >= 0.95
        };
        if !along_ok {
            continue;
        }
        let mut in_bay = false;
        let mut side: Option<usize> = None;
        let mut floor_contact_perp: Option<f64> = None;

        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            for vid in edge.vertices {
                let Some(v) = body.vertex(vid) else {
                    continue;
                };
                let p = v.point;
                let (along_c, perp_c) = if channel_along_y {
                    (p.y, p.x - center_perp)
                } else {
                    (p.x, p.y - center_perp)
                };
                if along_c >= span_lo - tol && along_c <= span_hi + tol {
                    in_bay = true;
                }
                if (p.z - floor_z).abs() <= tol && perp_c.abs() <= half_gap + tol {
                    floor_contact_perp = Some(perp_c);
                    min_floor_z = min_floor_z.min(p.z);
                } else if (perp_c.abs() - half_gap).abs() <= tol && p.z > floor_z + tol {
                    side = Some(usize::from(perp_c > 0.0));
                }
                if let Some(b) = bore {
                    let radial = (p.x - b.centre_x).hypot(p.y - b.centre_y) - b.radius;
                    min_bore_clearance = min_bore_clearance.min(radial);
                }
            }
        }
        if !in_bay {
            continue;
        }
        if let (Some(s_idx), Some(p_c)) = (side, floor_contact_perp) {
            if contacts[s_idx].replace(p_c).is_some() {
                contacts = [None, None];
                break;
            }
            let c_perp = if channel_along_y {
                origin.x - center_perp
            } else {
                origin.y - center_perp
            };
            let wall_perp = if s_idx == 0 { -half_gap } else { half_gap };
            let a0 = (floor_z - origin.z).atan2(p_c - c_perp);
            let a1 = 0.0_f64.atan2(wall_perp - c_perp);
            let mut da = a1 - a0;
            if da > PI {
                da -= 2.0 * PI;
            } else if da < -PI {
                da += 2.0 * PI;
            }
            for k in 0..=4 {
                let ang = a0 + da * (k as f64 / 4.0);
                let perp_val = center_perp + c_perp + radius * ang.cos();
                let pz = origin.z + radius * ang.sin();
                if channel_along_y {
                    section_points.push([perp_val, section_pos, pz]);
                } else {
                    section_points.push([section_pos, perp_val, pz]);
                }
            }
        }
    }

    let signed_land_mm = match contacts {
        [Some(left_c), Some(right_c)] => Some(right_c - left_c),
        _ => None,
    };

    SignedSectionReport {
        section_x_mm: section_pos,
        signed_land_mm,
        floor_thickness_mm: min_floor_z.is_finite().then_some(min_floor_z),
        min_bore_clearance_mm: min_bore_clearance.is_finite().then_some(min_bore_clearance),
        section_points,
    }
}

// -------------------------------------------------------------------------------------------------
// Unseen Family Stock Recipes (strictly separated from dev families)
// -------------------------------------------------------------------------------------------------

/// Unseen Family 1: Stepped Flange Pocket with unequal rib heights (`6 mm` vs `9 mm`) running
/// along Y (`x in [4, 8]` and `[13, 17]`, clear channel `5.0 mm` centered at `x = 10.5`),
/// offset circular boss at `(-13, 0)` with through-bore (`R = 3.5`), and protected seating face `z = 0`.
pub fn build_unseen_stepped_pocket(
    tol: Tolerance,
) -> Result<(Body, ProtectedInterfaces, f64), KernelError> {
    let base = extrude_z_span(&Profile::rectangle(46.0, 32.0), 0.0, 0.0, 0.0, 5.0, tol)?;
    let rib_a = extrude_z_span(&Profile::rectangle(4.0, 32.0), 6.0, 0.0, 3.0, 11.0, tol)?;
    let rib_b = extrude_z_span(&Profile::rectangle(4.0, 32.0), 15.0, 0.0, 3.0, 14.0, tol)?;
    let boss = extrude_z_span(&Profile::circle(7.0), -13.0, 0.0, 3.0, 17.0, tol)?;

    let b1 = combine_bodies(&base, &rib_a, BooleanOperation::Union, tol)?;
    let b2 = combine_bodies(&b1, &rib_b, BooleanOperation::Union, tol)?;
    let b3 = combine_bodies(&b2, &boss, BooleanOperation::Union, tol)?;
    let merged = merge_faces(&b3, tol);
    let bore_tool = extrude_z_span(&Profile::circle(3.5), -13.0, 0.0, -2.0, 19.0, tol)?;
    let bored = combine_bodies(&merged, &bore_tool, BooleanOperation::Removal, tol)?;
    let final_body = merge_faces(&bored, tol);
    validate(&final_body).map_err(|_| KernelError::InvalidTopology {
        check: "unseen stepped pocket failed validation",
    })?;

    let exact_vol = 46.0 * 32.0 * 5.0 + 4.0 * 32.0 * 6.0 + 4.0 * 32.0 * 9.0 + PI * 7.0 * 7.0 * 12.0
        - PI * 3.5 * 3.5 * 17.0;
    let protected = ProtectedInterfaces {
        mounting_z: 0.0,
        mounting_area_mm2: 46.0 * 32.0 - PI * 3.5 * 3.5,
        bore: Some(ProtectedBore {
            centre_x: -13.0,
            centre_y: 0.0,
            radius: 3.5,
            z_min: 0.0,
            z_max: 17.0,
        }),
    };
    Ok((final_body, protected, exact_vol))
}

/// Unseen Family 2: Twin-Ear Clevis Lug with two flush opposing ears (`x in [2, 6]` and `[11, 15]`,
/// inner slot gap `5.0 mm` along Y centered at `x = 8.5`, height `10 mm`), protected base (`z = 0`),
/// and a rear mounting pad through-bore at `(-10, 0)`, `R = 3.0`.
pub fn build_unseen_clevis_lug(
    tol: Tolerance,
) -> Result<(Body, ProtectedInterfaces, f64), KernelError> {
    let base = extrude_z_span(&Profile::rectangle(36.0, 24.0), 0.0, 0.0, 0.0, 6.0, tol)?;
    let ear_l = extrude_z_span(&Profile::rectangle(4.0, 24.0), 4.0, 0.0, 4.0, 16.0, tol)?;
    let ear_r = extrude_z_span(&Profile::rectangle(4.0, 24.0), 13.0, 0.0, 4.0, 16.0, tol)?;

    let b1 = combine_bodies(&base, &ear_l, BooleanOperation::Union, tol)?;
    let b2 = combine_bodies(&b1, &ear_r, BooleanOperation::Union, tol)?;
    let merged = merge_faces(&b2, tol);
    let bore_tool = extrude_z_span(&Profile::circle(3.0), -10.0, 0.0, -2.0, 8.0, tol)?;
    let bored = combine_bodies(&merged, &bore_tool, BooleanOperation::Removal, tol)?;
    let final_body = merge_faces(&bored, tol);
    validate(&final_body).map_err(|_| KernelError::InvalidTopology {
        check: "unseen clevis lug failed validation",
    })?;

    let exact_vol = 36.0 * 24.0 * 6.0 + 2.0 * (4.0 * 24.0 * 10.0) - PI * 3.0 * 3.0 * 6.0;
    let protected = ProtectedInterfaces {
        mounting_z: 0.0,
        mounting_area_mm2: 36.0 * 24.0 - PI * 3.0 * 3.0,
        bore: Some(ProtectedBore {
            centre_x: -10.0,
            centre_y: 0.0,
            radius: 3.0,
            z_min: 0.0,
            z_max: 6.0,
        }),
    };
    Ok((final_body, protected, exact_vol))
}

/// Unseen Family 3: Multi-Port Manifold Block with two opposing flush manifold rails along Y
/// (`x in [0, 3.5]` and `[10.5, 14.0]`, clear channel `7.0 mm` centered at `x = 7.0`),
/// raised circular port collar at `(-12, 0)` (`R = 6.0`, bore `R = 3.0`), and protected base `z = 0`.
pub fn build_unseen_manifold_block(
    tol: Tolerance,
) -> Result<(Body, ProtectedInterfaces, f64), KernelError> {
    let base = extrude_z_span(&Profile::rectangle(40.0, 28.0), 0.0, 0.0, 0.0, 5.0, tol)?;
    let rail_l = extrude_z_span(&Profile::rectangle(3.5, 28.0), 1.75, 0.0, 3.0, 12.0, tol)?;
    let rail_r = extrude_z_span(&Profile::rectangle(3.5, 28.0), 12.25, 0.0, 3.0, 12.0, tol)?;
    let collar = extrude_z_span(&Profile::circle(6.0), -12.0, 0.0, 3.0, 13.0, tol)?;

    let b1 = combine_bodies(&base, &rail_l, BooleanOperation::Union, tol)?;
    let b2 = combine_bodies(&b1, &rail_r, BooleanOperation::Union, tol)?;
    let b3 = combine_bodies(&b2, &collar, BooleanOperation::Union, tol)?;
    let merged = merge_faces(&b3, tol);
    let bore_tool = extrude_z_span(&Profile::circle(3.0), -12.0, 0.0, -2.0, 15.0, tol)?;
    let bored = combine_bodies(&merged, &bore_tool, BooleanOperation::Removal, tol)?;
    let final_body = merge_faces(&bored, tol);
    validate(&final_body).map_err(|_| KernelError::InvalidTopology {
        check: "unseen manifold block failed validation",
    })?;

    let exact_vol =
        40.0 * 28.0 * 5.0 + 2.0 * (3.5 * 28.0 * 7.0) + PI * 6.0 * 6.0 * 8.0 - PI * 3.0 * 3.0 * 13.0;
    let protected = ProtectedInterfaces {
        mounting_z: 0.0,
        mounting_area_mm2: 40.0 * 28.0 - PI * 3.0 * 3.0,
        bore: Some(ProtectedBore {
            centre_x: -12.0,
            centre_y: 0.0,
            radius: 3.0,
            z_min: 0.0,
            z_max: 13.0,
        }),
    };
    Ok((final_body, protected, exact_vol))
}

/// Unseen Family 4 (mid-face island stress control): Recessed Island Rib Block whose rib ends
/// terminate mid-face on the flange floor, explicitly probing Cadio's known mid-face end-cap limit.
pub fn build_unseen_island_rib_block(
    tol: Tolerance,
) -> Result<(Body, ProtectedInterfaces, f64), KernelError> {
    let base = extrude_z_span(&Profile::rectangle(36.0, 24.0), 0.0, 0.0, 0.0, 6.0, tol)?;
    let rib_l = extrude_z_span(&Profile::rectangle(18.0, 4.0), 0.0, -4.5, 4.0, 14.0, tol)?;
    let rib_r = extrude_z_span(&Profile::rectangle(18.0, 4.0), 0.0, 4.5, 4.0, 14.0, tol)?;

    let b1 = combine_bodies(&base, &rib_l, BooleanOperation::Union, tol)?;
    let b2 = combine_bodies(&b1, &rib_r, BooleanOperation::Union, tol)?;
    let final_body = merge_faces(&b2, tol);
    validate(&final_body).map_err(|_| KernelError::InvalidTopology {
        check: "unseen island rib block failed validation",
    })?;
    let exact_vol = 36.0 * 24.0 * 6.0 + 2.0 * (18.0 * 4.0 * 8.0);
    let protected = ProtectedInterfaces {
        mounting_z: 0.0,
        mounting_area_mm2: 36.0 * 24.0,
        bore: None,
    };
    Ok((final_body, protected, exact_vol))
}

/// Build the baseline two-rib flange section from `docs/product/blend-lab.md` (`z` depth 10 mm).
pub fn build_two_rib_section(tol: Tolerance) -> Result<Body, KernelError> {
    let points = [
        (-12.0, -4.0),
        (12.0, -4.0),
        (12.0, 0.0),
        (7.0, 0.0),
        (7.0, 8.0),
        (3.0, 8.0),
        (3.0, 0.0),
        (-3.0, 0.0),
        (-3.0, 8.0),
        (-7.0, 8.0),
        (-7.0, 0.0),
        (-12.0, 0.0),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let profile = Profile::polyline(&points).map_err(|_| KernelError::Degenerate {
        what: "two-rib section polyline failed",
    })?;
    let mut body = extrude(&profile, Limit::offset(5.0), Limit::offset(5.0), tol)?;
    body.sweep = None;
    Ok(body)
}

/// Build the baseline 2 mm narrow-face bar stock from `docs/product/blend-lab.md`.
pub fn build_narrow_face_bar(tol: Tolerance) -> Result<Body, KernelError> {
    let mut body = extrude(
        &Profile::rectangle(2.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )?;
    body.sweep = None;
    Ok(body)
}
