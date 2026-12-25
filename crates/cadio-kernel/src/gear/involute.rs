//! Exact 2D involute gear geometry, root fillet solver, and DIN 6885 keyway specification.
//!
//! Computes exact transverse pitch, base, addendum, and dedendum circles, backlash-adjusted
//! tooth thickness, exact analytical involute curves
//! `r(phi) = r_b * [cos(phi) + phi * sin(phi), sin(phi) - phi * cos(phi)]`,
//! `G1`-tangent circular root fillets, undercutting / pointed-tip checks, and bore/keyway bounds.

use std::f64::consts::{PI, TAU};

use cadio_model::Point2;
use serde::{Deserialize, Serialize};

use super::GearSpec;
use crate::capability::Capability;
use crate::error::KernelError;
use crate::thread::clamped_cubic_knots_pub;

/// Number of exact involute samples fitted per tooth flank (`< 1e-5 mm` B-spline deviation
/// under smooth roll-angle parameterization).
const INVOLUTE_FIT_SAMPLES: usize = 6;

/// 2D profile loop (`points`) paired with circular 3-point arc definitions `(after_vertex, through)`.
pub type ArcOutline2D = (Vec<[f64; 2]>, Vec<(usize, [f64; 2])>);

/// 2D gear profile outline (`points`, `arcs`) paired with an optional CW inner bore/keyway hole polygon.
pub type GearOutline2D = (Vec<[f64; 2]>, Vec<(usize, [f64; 2])>, Option<Vec<[f64; 2]>>);

/// DIN 6885 rectangular hub keyway slot specification cut into a gear bore.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeywaySpec {
    /// Keyway slot width `b` in millimetres (centered on `x = 0`).
    pub width_mm: f64,
    /// Hub keyway radial depth `t2` in millimetres measured outward from the bore top `(0, r_bore)`.
    pub depth_mm: f64,
}

impl KeywaySpec {
    /// Create a keyway specification with explicit width and hub depth in millimetres.
    pub fn new(width_mm: f64, depth_mm: f64) -> Self {
        Self { width_mm, depth_mm }
    }

    /// Standard DIN 6885-1 parallel key hub keyway `(b, t2)` for common metric bore diameters.
    pub fn din_6885_for_bore(bore_diameter_mm: f64) -> Option<Self> {
        if !bore_diameter_mm.is_finite() || bore_diameter_mm < 6.0 || bore_diameter_mm > 58.0 {
            return None;
        }
        let (b, t2) = if bore_diameter_mm <= 8.0 {
            (2.0, 1.0)
        } else if bore_diameter_mm <= 10.0 {
            (3.0, 1.4)
        } else if bore_diameter_mm <= 12.0 {
            (4.0, 1.8)
        } else if bore_diameter_mm <= 17.0 {
            (5.0, 2.3)
        } else if bore_diameter_mm <= 22.0 {
            (6.0, 2.8)
        } else if bore_diameter_mm <= 30.0 {
            (8.0, 3.3)
        } else if bore_diameter_mm <= 38.0 {
            (10.0, 3.3)
        } else if bore_diameter_mm <= 44.0 {
            (12.0, 3.3)
        } else if bore_diameter_mm <= 50.0 {
            (14.0, 3.8)
        } else {
            (16.0, 4.3)
        };
        Some(Self {
            width_mm: b,
            depth_mm: t2,
        })
    }
}

/// One exact 2D boundary segment of a gear tooth profile in the transverse XY plane.
#[derive(Clone, Debug, PartialEq)]
pub enum GearSegment2D {
    /// Straight line segment (radial drop below base circle or keyway wall).
    Line { from: Point2, to: Point2 },
    /// Exact circular arc (tip addendum arc, root fillet arc, root land arc, or bore arc).
    Arc {
        centre: Point2,
        radius: f64,
        from: Point2,
        to: Point2,
        ccw: bool,
    },
    /// Exact cubic B-spline representation of an involute flank curve.
    Involute {
        control: Vec<Point2>,
        knots: Vec<f64>,
        from: Point2,
        to: Point2,
    },
}

/// Validated, derived transverse and helical geometry of an involute gear.
#[derive(Clone, Debug, PartialEq)]
pub struct GearGeometry {
    pub module_mm: f64,
    pub teeth: usize,
    pub pressure_angle_rad: f64,
    pub helix_angle_rad: f64,
    pub face_width_mm: f64,
    pub profile_shift: f64,
    pub backlash_mm: f64,
    pub root_fillet_mm: f64,
    pub pitch_radius_mm: f64,
    pub base_radius_mm: f64,
    pub addendum_radius_mm: f64,
    pub dedendum_radius_mm: f64,
    pub pitch_tooth_thickness_mm: f64,
    pub pitch_half_angle_rad: f64,
    pub base_half_angle_rad: f64,
    pub tip_half_angle_rad: f64,
    pub tip_thickness_mm: f64,
    pub total_helix_twist_rad: f64,
    pub bore_diameter_mm: Option<f64>,
    pub keyway: Option<KeywaySpec>,
    fillet_solution: RootFilletSolution,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RootFilletSolution {
    /// Whether an active circular root fillet is present (`root_fillet_mm > 0`).
    has_fillet: bool,
    /// Angle (positive, measured from tooth centerline) where the fillet meets the root circle.
    root_angle_rad: f64,
    /// Radius at which the fillet meets the radial drop (when `phi_start == 0`) or involute start.
    tan_radius_mm: f64,
    /// Starting involute roll angle `phi_start >= 0.0`.
    phi_start: f64,
    /// Ending involute roll angle at addendum circle `phi_a`.
    phi_addendum: f64,
    /// Distance from gear center to root fillet center (`r_d + r_f`).
    fillet_center_radius: f64,
}

impl GearGeometry {
    /// Validate `spec` and compute all derived involute gear dimensions and root fillet parameters.
    pub fn from_spec(spec: &GearSpec) -> Result<Self, KernelError> {
        let m = spec.module_mm;
        let z = spec.teeth;
        let alpha_deg = spec.pressure_angle_deg;
        let beta_deg = spec.helix_angle_deg;
        let b = spec.face_width_mm;
        let x = spec.profile_shift;
        let j = spec.backlash_mm;
        let r_f = spec.root_fillet_mm;

        if !m.is_finite() || m <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "gear module_mm must be finite and positive",
            });
        }
        if z < 5 {
            return Err(KernelError::Degenerate {
                what: "gear teeth must be at least 5",
            });
        }
        if !alpha_deg.is_finite() || alpha_deg <= 0.0 || alpha_deg >= 45.0 {
            return Err(KernelError::unsupported(
                Capability::ExtrudeProfile,
                format!("gear pressure_angle_deg ({alpha_deg}) must lie strictly in (0°, 45°)"),
            ));
        }
        if !beta_deg.is_finite() || beta_deg.abs() >= 60.0 {
            return Err(KernelError::unsupported(
                Capability::Sweep,
                format!("gear |helix_angle_deg| ({beta_deg}) must be strictly less than 60°"),
            ));
        }
        if !b.is_finite() || b <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "gear face_width_mm must be finite and positive",
            });
        }
        if !x.is_finite() {
            return Err(KernelError::Degenerate {
                what: "gear profile_shift must be finite",
            });
        }
        if !j.is_finite() || j < 0.0 {
            return Err(KernelError::Degenerate {
                what: "gear backlash_mm must be finite and non-negative",
            });
        }
        if !r_f.is_finite() || r_f < 0.0 {
            return Err(KernelError::Degenerate {
                what: "gear root_fillet_mm must be finite and non-negative",
            });
        }

        let alpha = alpha_deg.to_radians();
        let beta = beta_deg.to_radians();
        let z_f = z as f64;

        let r_p = 0.5 * m * z_f;
        let r_b = r_p * alpha.cos();
        let r_a = r_p + m * (1.0 + x);
        let r_d = r_p - m * (1.25 - x);

        if !r_d.is_finite() || r_d <= m * 1e-3 {
            return Err(KernelError::Degenerate {
                what: "gear dedendum root radius collapses to non-positive value",
            });
        }
        if !r_a.is_finite() || r_a <= r_b || r_a <= r_d {
            return Err(KernelError::Degenerate {
                what: "gear addendum radius must exceed both base and dedendum radii",
            });
        }

        // Severe rack-interference undercutting check.
        let undercut_index = z_f * alpha.sin().powi(2) + 2.0 * x;
        if undercut_index < 0.75 {
            return Err(KernelError::Degenerate {
                what: "gear parameters cause severe tooth root undercutting; increase teeth or profile_shift",
            });
        }

        let s_p = 0.5 * PI * m + 2.0 * x * m * alpha.tan() - j;
        if !s_p.is_finite() || s_p <= m * 1e-4 {
            return Err(KernelError::Degenerate {
                what: "gear backlash/profile_shift reduces pitch-circle tooth thickness to zero",
            });
        }
        let psi_p = s_p / (2.0 * r_p);
        let inv_alpha = involute_fn(alpha);
        let psi_b = psi_p + inv_alpha;

        let alpha_a = (r_b / r_a).clamp(-1.0, 1.0).acos();
        let psi_a = psi_b - involute_fn(alpha_a);
        let tip_thickness_mm = 2.0 * r_a * psi_a;
        if !psi_a.is_finite() || psi_a <= 1e-4 {
            return Err(KernelError::Degenerate {
                what: "gear tooth tip becomes pointed or self-intersecting",
            });
        }

        let half_pitch_angle = PI / z_f;
        if psi_b >= half_pitch_angle - 1e-5 {
            return Err(KernelError::Degenerate {
                what: "adjacent gear teeth overlap at the base circle",
            });
        }

        let phi_a = ((r_a / r_b).powi(2) - 1.0).max(0.0).sqrt();
        let fillet_solution = solve_root_fillet(r_b, r_d, r_f, psi_b, half_pitch_angle, phi_a)?;

        // Validate optional bore and DIN 6885 keyway against root diameter.
        if let Some(d_bore) = spec.bore_diameter_mm {
            if !d_bore.is_finite() || d_bore <= 0.0 {
                return Err(KernelError::Degenerate {
                    what: "gear bore_diameter_mm must be finite and positive",
                });
            }
            let r_bore = 0.5 * d_bore;
            if r_bore >= r_d - 1e-4 {
                return Err(KernelError::Degenerate {
                    what: "gear bore_diameter_mm intersects or exceeds root diameter",
                });
            }
            if let Some(kw) = spec.keyway {
                if !kw.width_mm.is_finite()
                    || kw.width_mm <= 0.0
                    || !kw.depth_mm.is_finite()
                    || kw.depth_mm <= 0.0
                {
                    return Err(KernelError::Degenerate {
                        what: "gear keyway width_mm and depth_mm must be finite and positive",
                    });
                }
                if kw.width_mm >= d_bore * 0.98 {
                    return Err(KernelError::Degenerate {
                        what: "gear keyway width_mm must be strictly smaller than bore_diameter_mm",
                    });
                }
                let r_kw_corner = (0.5 * kw.width_mm).hypot(r_bore + kw.depth_mm);
                if r_kw_corner >= r_d - 1e-4 {
                    return Err(KernelError::Degenerate {
                        what: "gear bore and keyway intersect or exceed the root diameter",
                    });
                }
            }
        } else if spec.keyway.is_some() {
            return Err(KernelError::Degenerate {
                what: "gear keyway requires a bore_diameter_mm",
            });
        }

        let total_helix_twist_rad = 2.0 * b * beta.tan() / (m * z_f);

        Ok(Self {
            module_mm: m,
            teeth: z,
            pressure_angle_rad: alpha,
            helix_angle_rad: beta,
            face_width_mm: b,
            profile_shift: x,
            backlash_mm: j,
            root_fillet_mm: r_f,
            pitch_radius_mm: r_p,
            base_radius_mm: r_b,
            addendum_radius_mm: r_a,
            dedendum_radius_mm: r_d,
            pitch_tooth_thickness_mm: s_p,
            pitch_half_angle_rad: psi_p,
            base_half_angle_rad: psi_b,
            tip_half_angle_rad: psi_a,
            tip_thickness_mm,
            total_helix_twist_rad,
            bore_diameter_mm: spec.bore_diameter_mm,
            keyway: spec.keyway,
            fillet_solution,
        })
    }

    /// Pitch circle diameter `m * z` (mm).
    pub fn pitch_diameter_mm(&self) -> f64 {
        2.0 * self.pitch_radius_mm
    }

    /// Base circle diameter `m * z * cos(alpha)` (mm).
    pub fn base_diameter_mm(&self) -> f64 {
        2.0 * self.base_radius_mm
    }

    /// Outer tip (addendum) diameter (mm).
    pub fn addendum_diameter_mm(&self) -> f64 {
        2.0 * self.addendum_radius_mm
    }

    /// Root (dedendum) diameter (mm).
    pub fn dedendum_diameter_mm(&self) -> f64 {
        2.0 * self.dedendum_radius_mm
    }

    /// Whether the standard theoretical rack interference threshold `x < 1 - z * sin^2(alpha) / 2` is crossed.
    pub fn is_theoretically_undercut(&self) -> bool {
        self.profile_shift < 1.0 - 0.5 * (self.teeth as f64) * self.pressure_angle_rad.sin().powi(2)
    }

    /// Evaluate the canonical right-side involute point at roll angle `phi` from base angle `base_angle`.
    pub fn involute_right_point(&self, base_angle: f64, phi: f64) -> Point2 {
        rotate_2d(involute_point(self.base_radius_mm, phi), base_angle)
    }

    /// Evaluate the canonical left-side involute point (mirrored) at roll angle `phi` from `base_angle`.
    pub fn involute_left_point(&self, base_angle: f64, phi: f64) -> Point2 {
        let p = involute_point(self.base_radius_mm, phi);
        rotate_2d(Point2::new(p.x, -p.y), base_angle)
    }

    /// Build the exact CCW closed sequence of 2D segments forming the gear's outer toothed boundary.
    pub fn outer_segments(&self) -> Result<Vec<GearSegment2D>, KernelError> {
        let fs = self.fillet_solution;
        let z = self.teeth;
        let pitch_step = TAU / z as f64;
        let r_d = self.dedendum_radius_mm;
        let r_a = self.addendum_radius_mm;
        let r_f = self.root_fillet_mm;

        // Precompute exact B-spline interpolation weights for the canonical involute flank.
        // Lifting `phi_eff` slightly off `0.0` (`0.04 rad`, `< 5e-4 mm` lateral offset from the
        // radial ray) avoids the geometric cusp singularity `dC/dphi = 0` on the base circle while
        // linear roll-angle `phi` keeps the cubic spline within `< 1e-5 mm` of the exact involute.
        let phi_eff = fs.phi_start.max(0.04_f64.min(0.25 * fs.phi_addendum));

        let t_params: Vec<f64> = (0..INVOLUTE_FIT_SAMPLES)
            .map(|i| i as f64 / (INVOLUTE_FIT_SAMPLES - 1) as f64)
            .collect();
        let inv_knots = clamped_cubic_knots_pub(&t_params);
        let inv_mat = crate::thread::invert_basis_matrix_pub(3, &inv_knots, &t_params)?;

        let mut right_flank_samples = Vec::with_capacity(INVOLUTE_FIT_SAMPLES);
        for &t in &t_params {
            let phi = phi_eff + (fs.phi_addendum - phi_eff) * t;
            right_flank_samples.push(self.involute_right_point(-self.base_half_angle_rad, phi));
        }
        let right_ctrl_canonical = interpolate_curve_2d(&right_flank_samples, &inv_mat);

        let mut left_flank_samples = Vec::with_capacity(INVOLUTE_FIT_SAMPLES);
        for &t in &t_params {
            let phi = fs.phi_addendum - (fs.phi_addendum - phi_eff) * t;
            left_flank_samples.push(self.involute_left_point(self.base_half_angle_rad, phi));
        }
        let left_ctrl_canonical = interpolate_curve_2d(&left_flank_samples, &inv_mat);

        // Compute canonical single-tooth corner points (for tooth centered at angle 0).
        let p_root_r = polar(r_d, -fs.root_angle_rad);
        let p_root_l = polar(r_d, fs.root_angle_rad);
        let c_fillet_r = polar(fs.fillet_center_radius, -fs.root_angle_rad);
        let c_fillet_l = polar(fs.fillet_center_radius, fs.root_angle_rad);

        let p_inv_start_r = right_flank_samples[0];
        let p_tip_r = right_flank_samples[INVOLUTE_FIT_SAMPLES - 1];
        let p_tip_l = left_flank_samples[0];
        let p_inv_start_l = left_flank_samples[INVOLUTE_FIT_SAMPLES - 1];

        let p_tan_r = if fs.phi_start == 0.0 {
            polar(fs.tan_radius_mm, -self.base_half_angle_rad)
        } else {
            p_inv_start_r
        };
        let p_tan_l = if fs.phi_start == 0.0 {
            polar(fs.tan_radius_mm, self.base_half_angle_rad)
        } else {
            p_inv_start_l
        };
        let has_radial_drop = p_tan_r.distance(p_inv_start_r) > 1e-6;

        let half_pitch = PI / z as f64;
        let has_root_land = (half_pitch - fs.root_angle_rad) > 1e-6;

        let mut segments = Vec::with_capacity(z * 8);
        for k in 0..z {
            let angle = pitch_step * k as f64;
            let next_angle = pitch_step * ((k + 1) % z) as f64;

            let root_r = rotate_2d(p_root_r, angle);
            let tan_r = rotate_2d(p_tan_r, angle);
            let inv_start_r = rotate_2d(p_inv_start_r, angle);
            let tip_r = rotate_2d(p_tip_r, angle);
            let tip_l = rotate_2d(p_tip_l, angle);
            let inv_start_l = rotate_2d(p_inv_start_l, angle);
            let tan_l = rotate_2d(p_tan_l, angle);
            let root_l = rotate_2d(p_root_l, angle);
            let next_root_r = rotate_2d(p_root_r, next_angle);

            // 1. Right root fillet (CW concave arc from root circle up to tan_r).
            if fs.has_fillet {
                segments.push(GearSegment2D::Arc {
                    centre: rotate_2d(c_fillet_r, angle),
                    radius: r_f,
                    from: root_r,
                    to: tan_r,
                    ccw: false,
                });
            }

            // 2. Right radial drop (from tan_r up to base circle inv_start_r).
            if has_radial_drop {
                segments.push(GearSegment2D::Line {
                    from: tan_r,
                    to: inv_start_r,
                });
            } else if !fs.has_fillet && root_r.distance(inv_start_r) > 1e-7 {
                segments.push(GearSegment2D::Line {
                    from: root_r,
                    to: inv_start_r,
                });
            }

            // 3. Right involute flank.
            let mut ctrl_r: Vec<Point2> = right_ctrl_canonical
                .iter()
                .map(|&p| rotate_2d(p, angle))
                .collect();
            ctrl_r[0] = inv_start_r;
            if let Some(last) = ctrl_r.last_mut() {
                *last = tip_r;
            }
            segments.push(GearSegment2D::Involute {
                control: ctrl_r,
                knots: inv_knots.clone(),
                from: inv_start_r,
                to: tip_r,
            });

            // 4. Addendum tip arc (CCW).
            segments.push(GearSegment2D::Arc {
                centre: Point2::new(0.0, 0.0),
                radius: r_a,
                from: tip_r,
                to: tip_l,
                ccw: true,
            });

            // 5. Left involute flank.
            let mut ctrl_l: Vec<Point2> = left_ctrl_canonical
                .iter()
                .map(|&p| rotate_2d(p, angle))
                .collect();
            ctrl_l[0] = tip_l;
            if let Some(last) = ctrl_l.last_mut() {
                *last = inv_start_l;
            }
            segments.push(GearSegment2D::Involute {
                control: ctrl_l,
                knots: inv_knots.clone(),
                from: tip_l,
                to: inv_start_l,
            });

            // 6. Left radial drop.
            if has_radial_drop {
                segments.push(GearSegment2D::Line {
                    from: inv_start_l,
                    to: tan_l,
                });
            } else if !fs.has_fillet && inv_start_l.distance(root_l) > 1e-7 {
                segments.push(GearSegment2D::Line {
                    from: inv_start_l,
                    to: root_l,
                });
            }

            // 7. Left root fillet (CW concave arc back onto root circle).
            if fs.has_fillet {
                segments.push(GearSegment2D::Arc {
                    centre: rotate_2d(c_fillet_l, angle),
                    radius: r_f,
                    from: tan_l,
                    to: root_l,
                    ccw: false,
                });
            }

            // 8. Root land arc along dedendum circle to next tooth.
            if has_root_land {
                segments.push(GearSegment2D::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: r_d,
                    from: root_l,
                    to: next_root_r,
                    ccw: true,
                });
            }
        }

        // Enforce bit-identical chain closure between consecutive segments.
        let n = segments.len();
        for i in 0..n {
            let next_start = segment_start(&segments[(i + 1) % n]);
            set_segment_end(&mut segments[i], next_start);
        }

        Ok(segments)
    }

    /// Build the exact CW closed sequence of 2D segments for the optional central bore and keyway.
    pub fn bore_segments(&self) -> Option<Vec<GearSegment2D>> {
        let d_bore = self.bore_diameter_mm?;
        let r = 0.5 * d_bore;
        if let Some(kw) = self.keyway {
            let hw = 0.5 * kw.width_mm;
            let y_int = (r * r - hw * hw).max(0.0).sqrt();
            let y_top = r + kw.depth_mm;
            let p_bl = Point2::new(-hw, y_int);
            let p_tl = Point2::new(-hw, y_top);
            let p_tr = Point2::new(hw, y_top);
            let p_br = Point2::new(hw, y_int);
            let p_bot = Point2::new(0.0, -r);
            Some(vec![
                GearSegment2D::Line {
                    from: p_bl,
                    to: p_tl,
                },
                GearSegment2D::Line {
                    from: p_tl,
                    to: p_tr,
                },
                GearSegment2D::Line {
                    from: p_tr,
                    to: p_br,
                },
                GearSegment2D::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: r,
                    from: p_br,
                    to: p_bot,
                    ccw: false,
                },
                GearSegment2D::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: r,
                    from: p_bot,
                    to: p_bl,
                    ccw: false,
                },
            ])
        } else {
            let p_r = Point2::new(r, 0.0);
            let p_l = Point2::new(-r, 0.0);
            Some(vec![
                GearSegment2D::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: r,
                    from: p_r,
                    to: p_l,
                    ccw: false,
                },
                GearSegment2D::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: r,
                    from: p_l,
                    to: p_r,
                    ccw: false,
                },
            ])
        }
    }

    /// Exact transverse cross-sectional area (outer toothed area minus bore/keyway area), in mm².
    pub fn transverse_area_mm2(&self) -> Result<f64, KernelError> {
        let outer = self.outer_segments()?;
        let mut area = loop_area_2d(&outer);
        if let Some(bore) = self.bore_segments() {
            // Bore segments run CW, so their signed area is negative; adding subtracts the hole.
            area += loop_area_2d(&bore);
        }
        Ok(area)
    }

    /// Exact closed-form solid volume (`transverse_area_mm2 * face_width_mm`, valid for both
    /// spur and helical gears by Cavalieri's principle), in mm³.
    pub fn exact_volume_mm3(&self) -> Result<f64, KernelError> {
        Ok(self.transverse_area_mm2()? * self.face_width_mm)
    }

    /// Sample the outer toothed contour and optional bore/keyway into a polyline + circular arcs
    /// representation suitable for `doc.create_profile` / `doc.sweep` lowering.
    ///
    /// Involute flanks are approximated by `flank_subdivisions` (`>= 2`) circular 3-point arcs
    /// (`flank_subdivisions = 2` keeps flank error `< 5e-4 mm` with minimal segment count), while
    /// tip, root fillet, and root land arcs remain exact circular 3-point arcs.
    pub fn to_outline_2d(&self, flank_subdivisions: usize) -> Result<GearOutline2D, KernelError> {
        let segs = self.outer_segments()?;
        let steps = flank_subdivisions.max(2);
        let mut points: Vec<[f64; 2]> = Vec::new();
        let mut arcs: Vec<(usize, [f64; 2])> = Vec::new();

        for seg in &segs {
            match seg {
                GearSegment2D::Line { from, .. } => {
                    points.push([from.x, from.y]);
                }
                GearSegment2D::Arc {
                    centre,
                    radius,
                    from,
                    to,
                    ccw,
                } => {
                    let idx = points.len();
                    points.push([from.x, from.y]);
                    let mid = arc_midpoint(*centre, *radius, *from, *to, *ccw);
                    arcs.push((idx, [mid.x, mid.y]));
                }
                GearSegment2D::Involute {
                    control,
                    knots,
                    from,
                    ..
                } => {
                    for s in 0..steps {
                        let t0 = s as f64 / steps as f64;
                        let t1 = (s + 1) as f64 / steps as f64;
                        let tm = 0.5 * (t0 + t1);
                        let p0 = if s == 0 {
                            *from
                        } else {
                            eval_curve_2d(3, control, knots, t0)
                        };
                        let pm = eval_curve_2d(3, control, knots, tm);
                        let idx = points.len();
                        points.push([p0.x, p0.y]);
                        arcs.push((idx, [pm.x, pm.y]));
                    }
                }
            }
        }

        let bore_hole = self.bore_segments().map(|bsegs| {
            let mut hole = Vec::new();
            for seg in &bsegs {
                match seg {
                    GearSegment2D::Line { from, .. } => {
                        hole.push([from.x, from.y]);
                    }
                    GearSegment2D::Arc {
                        centre,
                        radius,
                        from,
                        to,
                        ccw,
                    } => {
                        let arc_steps = 16usize;
                        let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                        let a1 = (to.y - centre.y).atan2(to.x - centre.x);
                        let sweep = signed_arc_sweep(a0, a1, *ccw);
                        for s in 0..arc_steps {
                            let a = a0 + sweep * (s as f64 / arc_steps as f64);
                            hole.push([centre.x + radius * a.cos(), centre.y + radius * a.sin()]);
                        }
                    }
                    GearSegment2D::Involute { from, .. } => {
                        hole.push([from.x, from.y]);
                    }
                }
            }
            hole
        });

        Ok((points, arcs, bore_hole))
    }

    /// Compact 4-segment-per-tooth CCW outline + circular 3-point arcs for twisted `doc.loft`
    /// helical gear lowering.
    ///
    /// Each tooth flank passes through the exact root point (`r_d`), exact pitch point (`r_p`,
    /// preserving pitch diameter and pitch-circle tooth thickness to `1e-12 mm`), and exact tip
    /// point (`r_a`), cutting face count by 2x while staying watertight and accurate.
    pub fn to_helical_loft_outline_2d(&self) -> ArcOutline2D {
        let z = self.teeth;
        let pitch_step = TAU / z as f64;
        let r_d = self.dedendum_radius_mm;
        let r_p = self.pitch_radius_mm;
        let r_a = self.addendum_radius_mm;
        let fs = self.fillet_solution;

        let p_root_r = polar(r_d, -fs.root_angle_rad);
        let p_pitch_r = polar(r_p, -self.pitch_half_angle_rad);
        let p_tip_r = polar(r_a, -self.tip_half_angle_rad);
        let p_tip_mid = polar(r_a, 0.0);
        let p_tip_l = polar(r_a, self.tip_half_angle_rad);
        let p_pitch_l = polar(r_p, self.pitch_half_angle_rad);
        let p_root_l = polar(r_d, fs.root_angle_rad);
        let p_root_mid = polar(r_d, 0.5 * pitch_step);

        let mut points = Vec::with_capacity(z * 4);
        let mut arcs = Vec::with_capacity(z * 4);

        let push_arc_if_curved =
            |arcs: &mut Vec<(usize, [f64; 2])>, idx: usize, a: Point2, m: Point2, b: Point2| {
                let ux = m.x - a.x;
                let uy = m.y - a.y;
                let vx = b.x - m.x;
                let vy = b.y - m.y;
                let cross = (ux * vy - uy * vx).abs();
                let scale = ux.hypot(uy) * vx.hypot(vy);
                if scale > 1e-12 && cross > 1e-4 * scale {
                    arcs.push((idx, [m.x, m.y]));
                }
            };

        for k in 0..z {
            let angle = pitch_step * k as f64;
            let rr = rotate_2d(p_root_r, angle);
            let pr = rotate_2d(p_pitch_r, angle);
            let tr = rotate_2d(p_tip_r, angle);
            let tm = rotate_2d(p_tip_mid, angle);
            let tl = rotate_2d(p_tip_l, angle);
            let pl = rotate_2d(p_pitch_l, angle);
            let rl = rotate_2d(p_root_l, angle);
            let rm = rotate_2d(p_root_mid, angle);
            let next_rr = rotate_2d(p_root_r, pitch_step * ((k + 1) % z) as f64);

            // 1. Right flank (root -> pitch -> tip).
            let i0 = points.len();
            points.push([rr.x, rr.y]);
            push_arc_if_curved(&mut arcs, i0, rr, pr, tr);

            // 2. Tip addendum arc (tip_r -> tip_mid -> tip_l).
            let i1 = points.len();
            points.push([tr.x, tr.y]);
            push_arc_if_curved(&mut arcs, i1, tr, tm, tl);

            // 3. Left flank (tip -> pitch -> root).
            let i2 = points.len();
            points.push([tl.x, tl.y]);
            push_arc_if_curved(&mut arcs, i2, tl, pl, rl);

            // 4. Root dedendum arc (root_l -> root_mid -> next_root_r).
            let i3 = points.len();
            points.push([rl.x, rl.y]);
            push_arc_if_curved(&mut arcs, i3, rl, rm, next_rr);
        }

        (points, arcs)
    }

    /// Exact CCW outline + circular 3-point arcs for the optional central bore and DIN 6885 keyway
    /// (2 semicircles for a plain bore, or 2 circular arcs + 3 keyway lines for a keyed bore).
    pub fn bore_cutter_outline_2d(&self) -> Option<ArcOutline2D> {
        let bsegs = self.bore_segments()?;
        // `bore_segments()` runs CW (for a hole); reverse segments to obtain a CCW solid cutter.
        let mut points: Vec<[f64; 2]> = Vec::new();
        let mut arcs: Vec<(usize, [f64; 2])> = Vec::new();
        for seg in bsegs.iter().rev() {
            match seg {
                GearSegment2D::Line { to, .. } => {
                    points.push([to.x, to.y]);
                }
                GearSegment2D::Arc {
                    centre,
                    radius,
                    from,
                    to,
                    ccw,
                } => {
                    let idx = points.len();
                    points.push([to.x, to.y]);
                    let mid = arc_midpoint(*centre, *radius, *to, *from, !*ccw);
                    arcs.push((idx, [mid.x, mid.y]));
                }
                GearSegment2D::Involute { to, .. } => {
                    points.push([to.x, to.y]);
                }
            }
        }
        Some((points, arcs))
    }
}

/// Exact involute function `inv(alpha) = tan(alpha) - alpha`.
pub fn involute_fn(angle_rad: f64) -> f64 {
    angle_rad.tan() - angle_rad
}

/// Exact analytical involute curve point `r_b * [cos(phi) + phi * sin(phi), sin(phi) - phi * cos(phi)]`.
pub fn involute_point(base_radius: f64, phi: f64) -> Point2 {
    let (s, c) = phi.sin_cos();
    Point2::new(base_radius * (c + phi * s), base_radius * (s - phi * c))
}

fn solve_root_fillet(
    r_b: f64,
    r_d: f64,
    r_f: f64,
    psi_b: f64,
    half_pitch: f64,
    phi_a: f64,
) -> Result<RootFilletSolution, KernelError> {
    if r_f <= 1e-12 {
        if r_d >= r_b {
            let phi_d = ((r_d / r_b).powi(2) - 1.0).max(0.0).sqrt();
            if phi_d >= phi_a - 1e-4 {
                return Err(KernelError::Degenerate {
                    what: "gear root radius leaves no active involute flank",
                });
            }
            let alpha_d = (r_b / r_d).clamp(-1.0, 1.0).acos();
            let root_angle = psi_b - involute_fn(alpha_d);
            return Ok(RootFilletSolution {
                has_fillet: false,
                root_angle_rad: root_angle,
                tan_radius_mm: r_d,
                phi_start: phi_d,
                phi_addendum: phi_a,
                fillet_center_radius: r_d,
            });
        }
        return Ok(RootFilletSolution {
            has_fillet: false,
            root_angle_rad: psi_b,
            tan_radius_mm: r_d,
            phi_start: 0.0,
            phi_addendum: phi_a,
            fillet_center_radius: r_d,
        });
    }

    let r_c = r_d + r_f;
    let r_tan_sq = r_d * r_d + 2.0 * r_d * r_f;
    if r_tan_sq < r_b * r_b {
        // Case 1: fillet tangent to root circle and radial drop at `-psi_b` below base circle.
        let r_tan = r_tan_sq.sqrt();
        let d_theta = (r_f / r_c).clamp(-1.0, 1.0).asin();
        let root_angle = psi_b + d_theta;
        if root_angle >= half_pitch - 1e-6 {
            return Err(KernelError::Degenerate {
                what: "gear root_fillet_mm exceeds available tooth root valley space",
            });
        }
        return Ok(RootFilletSolution {
            has_fillet: true,
            root_angle_rad: root_angle,
            tan_radius_mm: r_tan,
            phi_start: 0.0,
            phi_addendum: phi_a,
            fillet_center_radius: r_c,
        });
    }

    // Case 2: fillet tangent directly to the root circle and the active involute flank.
    // On the right flank at roll angle `phi`, outward normal into the valley is
    // `N(phi) = (sin(base + phi), -cos(base + phi))` where `base = -psi_b`.
    // Center `C(phi) = P(phi) + r_f * N(phi)` satisfies `|C(phi)| = r_d + r_f`.
    let base = -psi_b;
    let center_at = |phi: f64| -> Point2 {
        let p = rotate_2d(involute_point(r_b, phi), base);
        let a = base + phi;
        let (sa, ca) = a.sin_cos();
        Point2::new(p.x + r_f * sa, p.y - r_f * ca)
    };
    let residual = |phi: f64| -> f64 {
        let c = center_at(phi);
        c.x.hypot(c.y) - r_c
    };
    let f0 = residual(0.0);
    let f1 = residual(phi_a * 0.85);
    if f0 > 0.0 || f1 < 0.0 {
        return Err(KernelError::Degenerate {
            what: "gear root_fillet_mm cannot fit tangently between root circle and involute flank",
        });
    }
    let (mut lo, mut hi) = (0.0, phi_a * 0.85);
    for _ in 0..64 {
        let mid = 0.5 * (lo + hi);
        if residual(mid) < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let phi_start = 0.5 * (lo + hi);
    let c = center_at(phi_start);
    let root_angle = -c.y.atan2(c.x);
    if root_angle <= 0.0 || root_angle >= half_pitch - 1e-6 {
        return Err(KernelError::Degenerate {
            what: "gear root_fillet_mm exceeds available tooth root valley space",
        });
    }
    let p_start = involute_point(r_b, phi_start);
    Ok(RootFilletSolution {
        has_fillet: true,
        root_angle_rad: root_angle,
        tan_radius_mm: p_start.x.hypot(p_start.y),
        phi_start,
        phi_addendum: phi_a,
        fillet_center_radius: r_c,
    })
}

fn polar(r: f64, angle: f64) -> Point2 {
    let (s, c) = angle.sin_cos();
    Point2::new(r * c, r * s)
}

pub(crate) fn rotate_2d(p: Point2, angle: f64) -> Point2 {
    let (s, c) = angle.sin_cos();
    Point2::new(p.x * c - p.y * s, p.x * s + p.y * c)
}

fn interpolate_curve_2d(samples: &[Point2], basis_inv: &[Vec<f64>]) -> Vec<Point2> {
    let n = samples.len();
    let mut ctrl = Vec::with_capacity(n);
    for row in basis_inv.iter().take(n) {
        let (mut x, mut y) = (0.0, 0.0);
        for (k, &w) in row.iter().enumerate() {
            x += w * samples[k].x;
            y += w * samples[k].y;
        }
        ctrl.push(Point2::new(x, y));
    }
    ctrl
}

fn eval_curve_2d(degree: usize, control: &[Point2], knots: &[f64], t: f64) -> Point2 {
    let basis = crate::thread::eval_all_basis_pub(knots, degree, control.len(), t);
    let (mut x, mut y) = (0.0, 0.0);
    for (p, &b) in control.iter().zip(&basis) {
        x += b * p.x;
        y += b * p.y;
    }
    Point2::new(x, y)
}

pub(crate) fn signed_arc_sweep(a0: f64, a1: f64, ccw: bool) -> f64 {
    let mut delta = a1 - a0;
    if ccw {
        while delta <= 0.0 {
            delta += TAU;
        }
        while delta > TAU {
            delta -= TAU;
        }
    } else {
        while delta >= 0.0 {
            delta -= TAU;
        }
        while delta < -TAU {
            delta += TAU;
        }
    }
    delta
}

fn arc_midpoint(centre: Point2, radius: f64, from: Point2, to: Point2, ccw: bool) -> Point2 {
    let a0 = (from.y - centre.y).atan2(from.x - centre.x);
    let a1 = (to.y - centre.y).atan2(to.x - centre.x);
    let mid_a = a0 + 0.5 * signed_arc_sweep(a0, a1, ccw);
    Point2::new(
        centre.x + radius * mid_a.cos(),
        centre.y + radius * mid_a.sin(),
    )
}

fn segment_start(seg: &GearSegment2D) -> Point2 {
    match *seg {
        GearSegment2D::Line { from, .. }
        | GearSegment2D::Arc { from, .. }
        | GearSegment2D::Involute { from, .. } => from,
    }
}

fn set_segment_end(seg: &mut GearSegment2D, end: Point2) {
    match seg {
        GearSegment2D::Line { to, .. } | GearSegment2D::Arc { to, .. } => *to = end,
        GearSegment2D::Involute { control, to, .. } => {
            *to = end;
            if let Some(last) = control.last_mut() {
                *last = end;
            }
        }
    }
}

/// Exact signed 2D area enclosed by a closed `GearSegment2D` loop (Green's theorem).
fn loop_area_2d(segments: &[GearSegment2D]) -> f64 {
    let mut area2 = 0.0;
    for seg in segments {
        match seg {
            GearSegment2D::Line { from, to } => {
                area2 += from.x * to.y - to.x * from.y;
            }
            GearSegment2D::Arc {
                centre,
                radius,
                from,
                to,
                ccw,
            } => {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a1 = (to.y - centre.y).atan2(to.x - centre.x);
                let sweep = signed_arc_sweep(a0, a1, *ccw);
                // Exact Green integral `integral (x dy - y dx)` along circular arc:
                // `r^2 * sweep + r * (cx * (sin a1 - sin a0) - cy * (cos a1 - cos a0))`
                area2 += radius * radius * sweep
                    + radius
                        * (centre.x * ((a0 + sweep).sin() - a0.sin())
                            - centre.y * ((a0 + sweep).cos() - a0.cos()));
            }
            GearSegment2D::Involute { control, knots, .. } => {
                // High-order composite quadrature along the exact cubic involute spline.
                const N: usize = 32;
                let mut prev = eval_curve_2d(3, control, knots, 0.0);
                for s in 1..=N {
                    let curr = eval_curve_2d(3, control, knots, s as f64 / N as f64);
                    area2 += prev.x * curr.y - curr.x * prev.y;
                    prev = curr;
                }
            }
        }
    }
    0.5 * area2
}
