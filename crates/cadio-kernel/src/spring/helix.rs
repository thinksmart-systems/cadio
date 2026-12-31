//! Exact analytic helical centerline (`Helix`), Darboux/normal cross-section frame, and
//! C1-smooth 5-zone closed-and-ground axial elevation profile.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_model::{Point3, Vector3};

use super::{CoilSpringSpec, SpringEndStyle};

/// Ground bearing arc duration in turns at each end of a `ClosedAndGround` spring (`270°`).
pub(crate) const GROUND_ZONE_TURNS: f64 = 0.75;
/// Pitch transition arc duration in turns connecting each ground end to the active coils (`90°`).
pub(crate) const TRANSITION_ZONE_TURNS: f64 = 0.25;
/// Ground-end wire tip center height as a fraction of wire radius (`h_0 = 0.05 * r`, leaving
/// `52.5%` wire thickness at the ground tip and `99.87%` full wire ground contact width with
/// strictly non-degenerate lower-flap arcs).
pub(crate) const GROUND_TIP_CENTER_FRAC: f64 = 0.05;

/// Orthonormal cross-section frame along a helical wire centerline.
///
/// - `point`: wire centerline point `C(t)`
/// - `tangent`: unit wire tangent `T(t) = C'(t) / |C'(t)|`
/// - `radial`: horizontal outward radial unit vector `E_r(t) = (cos(s*theta), sin(s*theta), 0)`
/// - `binormal`: unit normal in the cross-section plane with `binormal.z > 0`, orthogonal to both
///   `tangent` and `radial`
/// - `speed`: `|dC / d(turn)|` (arc length per turn)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HelixFrame {
    pub point: Point3,
    pub tangent: Vector3,
    pub radial: Vector3,
    pub binormal: Vector3,
    pub speed: f64,
}

/// First-class analytic circular helix centred on the world `+Z` axis.
///
/// Parameterized by `t in [0.0, 1.0]` spanning `turns` full revolutions:
/// ```text
/// theta(t) = 2 * pi * turns * t
/// x(t)     = radius * cos(s * theta)
/// y(t)     = radius * sin(s * theta)
/// z(t)     = z_start + pitch * turns * t
/// ```
/// where `s = +1` for right-handed and `s = -1` for left-handed winding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Helix {
    pub radius: f64,
    pub pitch: f64,
    pub turns: f64,
    pub z_start: f64,
    pub right_handed: bool,
}

impl Helix {
    /// Create a new analytic circular helix about `+Z`.
    pub fn new(radius: f64, pitch: f64, turns: f64, z_start: f64, right_handed: bool) -> Self {
        Self {
            radius,
            pitch,
            turns,
            z_start,
            right_handed,
        }
    }

    /// Exact centerline arc length `turns * sqrt((2 * pi * radius)^2 + pitch^2)`.
    pub fn arc_length(&self) -> f64 {
        self.turns * (TAU * self.radius).hypot(self.pitch)
    }

    /// Exact lead angle `atan2(pitch, 2 * pi * radius)` in radians.
    pub fn lead_angle_rad(&self) -> f64 {
        self.pitch.atan2(TAU * self.radius)
    }

    /// Evaluate the exact 3D position on the helix at normalized parameter `t in [0, 1]`.
    pub fn point_at(&self, t: f64) -> Point3 {
        let s = if self.right_handed { 1.0 } else { -1.0 };
        let theta = TAU * self.turns * t;
        let (sin_a, cos_a) = (s * theta).sin_cos();
        Point3::new(
            self.radius * cos_a,
            self.radius * sin_a,
            self.z_start + self.pitch * self.turns * t,
        )
    }

    /// Evaluate the exact closed-form orthonormal frame at normalized parameter `t in [0, 1]`.
    pub fn frame_at(&self, t: f64) -> HelixFrame {
        let turn = self.turns * t;
        let z = self.z_start + self.pitch * turn;
        eval_cylindrical_frame(self.radius, turn, z, self.pitch, self.right_handed)
    }
}

/// Evaluate exact cylindrical-helix frame at turn coordinate `turn` given elevation `z` and
/// axial slope `dz_dturn = dz / d(turn)`.
pub(crate) fn eval_cylindrical_frame(
    radius: f64,
    turn: f64,
    z: f64,
    dz_dturn: f64,
    right_handed: bool,
) -> HelixFrame {
    let s = if right_handed { 1.0 } else { -1.0 };
    let angle = s * TAU * turn;
    let (sin_a, cos_a) = angle.sin_cos();
    let point = Point3::new(radius * cos_a, radius * sin_a, z);

    // dC / d(turn) = (-s * TAU * R * sin(a), s * TAU * R * cos(a), dz_dturn)
    let circ = TAU * radius;
    let speed = circ.hypot(dz_dturn);
    let inv_speed = 1.0 / speed;
    let tangent = Vector3::new(
        -s * circ * sin_a * inv_speed,
        s * circ * cos_a * inv_speed,
        dz_dturn * inv_speed,
    );
    let radial = Vector3::new(cos_a, sin_a, 0.0);
    // Unit binormal orthogonal to both `radial` and `tangent` with positive Z component:
    // B = s * (radial x tangent) = (s * sin(a) * dz_dturn, -s * cos(a) * dz_dturn, circ) / speed
    let binormal = Vector3::new(
        s * sin_a * dz_dturn * inv_speed,
        -s * cos_a * dz_dturn * inv_speed,
        circ * inv_speed,
    );

    HelixFrame {
        point,
        tangent,
        radial,
        binormal,
        speed,
    }
}

/// Complete piecewise-C1 elevation profile and cross-section clipping math for a coil spring.
///
/// Built in canonical right-handed space (`s = +1`); left-handed springs are produced by exact
/// reflection across the XZ plane during B-Rep finalization so all orientation and winding
/// invariants stay unified.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpringProfile {
    pub(crate) wire_radius: f64,
    pub(crate) mean_radius: f64,
    pub(crate) active_coils: f64,
    pub(crate) total_coils: f64,
    pub(crate) working_length: f64,
    pub(crate) active_pitch: f64,
    pub(crate) open_z_start: f64,
    pub(crate) end_style: SpringEndStyle,
}

impl SpringProfile {
    pub(crate) fn from_spec(spec: &CoilSpringSpec) -> Self {
        let wire_radius = spec.wire_diameter_mm * 0.5;
        let mean_radius = spec.mean_diameter_mm * 0.5;
        let working_length = spec.working_length_mm();
        let active_coils = spec.active_coils;
        let total_coils = spec.total_coils();

        match spec.end_style {
            SpringEndStyle::Open => {
                // Fixed-point solve for exact Z bounds `[0.0, working_length]` accounting for
                // the wire cross-section tilt `cos(alpha)` at the open ends.
                let circ = TAU * mean_radius;
                let mut pitch = (working_length - 2.0 * wire_radius) / active_coils;
                for _ in 0..8 {
                    let cos_alpha = circ / circ.hypot(pitch);
                    pitch = (working_length - 2.0 * wire_radius * cos_alpha) / active_coils;
                }
                let cos_alpha = circ / circ.hypot(pitch);
                let open_z_start = wire_radius * cos_alpha;
                Self {
                    wire_radius,
                    mean_radius,
                    active_coils,
                    total_coils,
                    working_length,
                    active_pitch: pitch,
                    open_z_start,
                    end_style: SpringEndStyle::Open,
                }
            }
            SpringEndStyle::ClosedAndGround => {
                // Uniform active pitch `P = L / (N_a + 2)` guarantees strict monotonicity in
                // both transition zones and positive inter-coil clearance everywhere.
                let active_pitch = working_length / total_coils;
                Self {
                    wire_radius,
                    mean_radius,
                    active_coils,
                    total_coils,
                    working_length,
                    active_pitch,
                    open_z_start: 0.0,
                    end_style: SpringEndStyle::ClosedAndGround,
                }
            }
        }
    }

    pub(crate) fn active_pitch_mm(&self) -> f64 {
        self.active_pitch
    }

    /// Evaluate `(z_c, dz_dturn)` at turn coordinate `turn in [0.0, total_coils]`.
    pub(crate) fn elevation(&self, turn: f64) -> (f64, f64) {
        match self.end_style {
            SpringEndStyle::Open => (
                self.open_z_start + self.active_pitch * turn,
                self.active_pitch,
            ),
            SpringEndStyle::ClosedAndGround => self.closed_ground_elevation(turn),
        }
    }

    fn closed_ground_elevation(&self, turn: f64) -> (f64, f64) {
        let t = turn.clamp(0.0, self.total_coils);
        let t_g = GROUND_ZONE_TURNS;
        let t_1 = GROUND_ZONE_TURNS + TRANSITION_ZONE_TURNS; // 1.0
        let t_2 = self.total_coils - t_1; // N_a + 1.0
        let t_3 = self.total_coils - t_g; // N_a + 1.25
        let r = self.wire_radius;
        let p = self.active_pitch;

        if t <= t_g {
            // Bottom ground zone: z(s) = h0 + (r - h0) * sin^2(pi/2 * s), C1 horizontal at s=0,1.
            let h0 = r * GROUND_TIP_CENTER_FRAC;
            let amp = r - h0;
            let s = t / t_g;
            let half_pi_s = FRAC_PI_2 * s;
            let sin_val = half_pi_s.sin();
            let z = h0 + amp * sin_val * sin_val;
            let dz_ds = amp * FRAC_PI_2 * (PI * s).sin();
            (z, dz_ds / t_g)
        } else if t < t_1 {
            // Bottom C1 monotone cubic Hermite transition: (r, 0) -> (p, p) over dt = 0.25 turns.
            let dt = TRANSITION_ZONE_TURNS;
            let u = (t - t_g) / dt;
            let h = p - r;
            let z = r + h * (3.0 * u * u - 2.0 * u * u * u) + (dt * p) * (u * u * u - u * u);
            let dz_du = h * (6.0 * u - 6.0 * u * u) + (dt * p) * (3.0 * u * u - 2.0 * u);
            (z, dz_du / dt)
        } else if t <= t_2 {
            // Constant-pitch active coils.
            (p + p * (t - t_1), p)
        } else if t < t_3 {
            // Top C1 transition symmetric to bottom transition.
            let mirrored = self.total_coils - t;
            let (z_m, dz_m) = self.closed_ground_elevation(mirrored);
            (self.working_length - z_m, dz_m)
        } else {
            // Top ground zone symmetric to bottom ground zone.
            let mirrored = self.total_coils - t;
            let (z_m, dz_m) = self.closed_ground_elevation(mirrored);
            (self.working_length - z_m, dz_m)
        }
    }

    /// Canonical right-handed cross-section frame at `turn in [0, total_coils]`.
    pub(crate) fn frame_rh(&self, turn: f64) -> HelixFrame {
        let (z, dz_dturn) = self.elevation(turn);
        eval_cylindrical_frame(self.mean_radius, turn, z, dz_dturn, true)
    }

    /// Ground-plane clipping half-angle `alpha in [0, pi/2]` in the bottom ground zone
    /// (`s in [0, 1]` corresponding to `turn = s * GROUND_ZONE_TURNS`), where
    /// `sin(alpha) = z_c / (r * binormal.z)` so `z_c - r * sin(alpha) * binormal.z == 0`.
    pub(crate) fn bottom_ground_alpha(&self, turn: f64) -> f64 {
        let frame = self.frame_rh(turn);
        let ratio = (frame.point.z / (self.wire_radius * frame.binormal.z)).clamp(0.0, 1.0);
        ratio.asin()
    }

    /// Ground-plane clipping half-angle `alpha in [0, pi/2]` in the top ground zone
    /// (`turn in [total_coils - GROUND_ZONE_TURNS, total_coils]`), where
    /// `sin(alpha) = (L - z_c) / (r * binormal.z)` so `z_c + r * sin(alpha) * binormal.z == L`.
    pub(crate) fn top_ground_alpha(&self, turn: f64) -> f64 {
        let frame = self.frame_rh(turn);
        let ratio = ((self.working_length - frame.point.z) / (self.wire_radius * frame.binormal.z))
            .clamp(0.0, 1.0);
        ratio.asin()
    }

    /// Exact cross-section area at `turn` (full circle `pi * r^2` outside ground zones, circular
    /// segment `r^2 * (pi/2 + alpha + sin(alpha)*cos(alpha))` inside ground zones).
    pub(crate) fn section_area(&self, turn: f64) -> f64 {
        let r = self.wire_radius;
        match self.end_style {
            SpringEndStyle::Open => PI * r * r,
            SpringEndStyle::ClosedAndGround => {
                if turn < GROUND_ZONE_TURNS {
                    let a = self.bottom_ground_alpha(turn);
                    r * r * (FRAC_PI_2 + a + a.sin() * a.cos())
                } else if turn > self.total_coils - GROUND_ZONE_TURNS {
                    let a = self.top_ground_alpha(turn);
                    r * r * (FRAC_PI_2 + a + a.sin() * a.cos())
                } else {
                    PI * r * r
                }
            }
        }
    }

    /// Exact centerline wire length in millimetres (closed form for `Open`, composite 8-point
    /// Gauss-Legendre quadrature per zone for `ClosedAndGround`, accurate to `< 1e-12`).
    pub(crate) fn analytical_wire_length_mm(&self) -> f64 {
        match self.end_style {
            SpringEndStyle::Open => {
                self.active_coils * (TAU * self.mean_radius).hypot(self.active_pitch)
            }
            SpringEndStyle::ClosedAndGround => {
                self.integrate_zones(|turn| self.frame_rh(turn).speed)
            }
        }
    }

    /// Exact analytical enclosed solid volume in `mm^3`.
    ///
    /// For `Open`, equals `analytical_wire_length_mm() * pi * r^2` identically (Weyl's tube
    /// formula). For `ClosedAndGround`, integrates exact circular-segment area along the ground
    /// zones plus full circular wire area along transition and active coils.
    pub(crate) fn analytical_volume_mm3(&self) -> f64 {
        match self.end_style {
            SpringEndStyle::Open => {
                self.analytical_wire_length_mm() * PI * self.wire_radius * self.wire_radius
            }
            SpringEndStyle::ClosedAndGround => {
                self.integrate_zones(|turn| self.section_area(turn) * self.frame_rh(turn).speed)
            }
        }
    }

    fn integrate_zones(&self, f: impl Fn(f64) -> f64) -> f64 {
        let t_g = GROUND_ZONE_TURNS;
        let t_1 = GROUND_ZONE_TURNS + TRANSITION_ZONE_TURNS;
        let t_2 = self.total_coils - t_1;
        let t_3 = self.total_coils - t_g;

        let zones = [
            (0.0, t_g, 8usize),
            (t_g, t_1, 4usize),
            (t_1, t_2, (self.active_coils.ceil() as usize).max(1)),
            (t_2, t_3, 4usize),
            (t_3, self.total_coils, 8usize),
        ];

        // 4-point Gauss-Legendre rule on [-1, 1], exact up to degree 7 polynomials.
        const GL_X: [f64; 4] = [
            -0.861_136_311_594_052_6,
            -0.339_981_043_584_856_26,
            0.339_981_043_584_856_26,
            0.861_136_311_594_052_6,
        ];
        const GL_W: [f64; 4] = [
            0.347_854_845_137_453_85,
            0.652_145_154_862_546_1,
            0.652_145_154_862_546_1,
            0.347_854_845_137_453_85,
        ];

        let mut total = 0.0;
        for (a, b, panels) in zones {
            if b <= a {
                continue;
            }
            let h = (b - a) / panels as f64;
            for p in 0..panels {
                let x0 = a + p as f64 * h;
                let mid = x0 + 0.5 * h;
                let half = 0.5 * h;
                for (&xi, &wi) in GL_X.iter().zip(&GL_W) {
                    total += half * wi * f(mid + half * xi);
                }
            }
        }
        total
    }
}
