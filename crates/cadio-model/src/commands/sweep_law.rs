//! Continuous 1D modulation laws (`SweepLaw`) for 3D RMF sweep twist and cross-section scaling.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Continuous modulation law evaluated over normalized spine arc length `s in [0, 1]`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SweepLaw {
    /// Constant value across the entire spine `[0, 1]`.
    Constant { value: f64 },
    /// Linear transition from `start` at `s = 0` to `end` at `s = 1`.
    Linear { start: f64, end: f64 },
    /// Smooth cubic Hermite (`3s^2 - 2s^3`) transition from `start` to `end` with zero endpoint derivatives.
    SmoothStep { start: f64, end: f64 },
    /// Piecewise-linear interpolation through strictly increasing `(s_i, y_i)` knots spanning `[0, 1]`.
    PiecewiseLinear { knots: Vec<(f64, f64)> },
    /// Deterministic `C^2` cubic spline through strictly increasing `(s_i, y_i)` knots spanning `[0, 1]`.
    CubicSpline { knots: Vec<(f64, f64)> },
}

/// Precomputed cubic spline polynomial pieces on intervals `[s_i, s_{i+1}]`:
/// `y(s) = a_i + b_i * dx + c_i * dx^2 + d_i * dx^3`, where `dx = s - s_i`.
#[derive(Clone, Debug, PartialEq)]
pub struct CubicSplinePieces {
    pub s: Vec<f64>,
    pub a: Vec<f64>,
    pub b: Vec<f64>,
    pub c: Vec<f64>,
    pub d: Vec<f64>,
}

impl CubicSplinePieces {
    /// Evaluate value and first derivative at `s in [0, 1]`.
    pub fn eval_with_deriv(&self, s: f64) -> (f64, f64) {
        let t = s.clamp(0.0, 1.0);
        let n_seg = self.a.len();
        if n_seg == 0 {
            return (0.0, 0.0);
        }
        let idx = match self.s.binary_search_by(|probe| probe.total_cmp(&t)) {
            Ok(i) => i.min(n_seg - 1),
            Err(i) => i.saturating_sub(1).min(n_seg - 1),
        };
        let dx = t - self.s[idx];
        let val = self.a[idx] + dx * (self.b[idx] + dx * (self.c[idx] + dx * self.d[idx]));
        let deriv = self.b[idx] + dx * (2.0 * self.c[idx] + 3.0 * self.d[idx] * dx);
        (val, deriv)
    }

    /// Exact minimum value across `[0, 1]`, checking every knot and every analytical stationary point.
    pub fn min_value(&self) -> f64 {
        let mut min_v = f64::INFINITY;
        for i in 0..self.a.len() {
            let h = self.s[i + 1] - self.s[i];
            let eval_local = |dx: f64| -> f64 {
                self.a[i] + dx * (self.b[i] + dx * (self.c[i] + dx * self.d[i]))
            };
            min_v = min_v.min(eval_local(0.0)).min(eval_local(h));
            // Stationary points satisfy: 3*d*dx^2 + 2*c*dx + b = 0.
            let qa = 3.0 * self.d[i];
            let qb = 2.0 * self.c[i];
            let qc = self.b[i];
            if qa.abs() > 1e-14 {
                let disc = qb * qb - 4.0 * qa * qc;
                if disc >= 0.0 {
                    let root = disc.sqrt();
                    for dx in [(-qb - root) / (2.0 * qa), (-qb + root) / (2.0 * qa)] {
                        if dx > 0.0 && dx < h {
                            min_v = min_v.min(eval_local(dx));
                        }
                    }
                }
            } else if qb.abs() > 1e-14 {
                let dx = -qc / qb;
                if dx > 0.0 && dx < h {
                    min_v = min_v.min(eval_local(dx));
                }
            }
        }
        min_v
    }
}

impl SweepLaw {
    /// Constant law returning `value` everywhere on `[0, 1]`.
    pub fn constant(value: f64) -> Self {
        Self::Constant { value }
    }

    /// Linear ramp from `start` at `s = 0` to `end` at `s = 1`.
    pub fn linear(start: f64, end: f64) -> Self {
        Self::Linear { start, end }
    }

    /// Smooth cubic Hermite (`3s^2 - 2s^3`) S-curve from `start` to `end`.
    pub fn smooth_step(start: f64, end: f64) -> Self {
        Self::SmoothStep { start, end }
    }

    /// Piecewise-linear law through `(s_i, y_i)` knots.
    pub fn piecewise_linear(knots: Vec<(f64, f64)>) -> Self {
        Self::PiecewiseLinear { knots }
    }

    /// Natural (or periodic when closed) `C^2` cubic spline through `(s_i, y_i)` knots.
    pub fn cubic_spline(knots: Vec<(f64, f64)>) -> Self {
        Self::CubicSpline { knots }
    }

    /// Whether this law is identically constant equal to `target` within `eps`.
    pub fn is_constant_near(&self, target: f64, eps: f64) -> bool {
        match self {
            Self::Constant { value } => (*value - target).abs() <= eps,
            Self::Linear { start, end } | Self::SmoothStep { start, end } => {
                (*start - target).abs() <= eps && (*end - target).abs() <= eps
            }
            Self::PiecewiseLinear { knots } | Self::CubicSpline { knots } => {
                !knots.is_empty() && knots.iter().all(|&(_, y)| (y - target).abs() <= eps)
            }
        }
    }

    /// Return internal knot positions in `(0, 1)` for adaptive station placement.
    pub fn knot_positions(&self) -> Vec<f64> {
        match self {
            Self::PiecewiseLinear { knots } | Self::CubicSpline { knots } => knots
                .iter()
                .map(|&(s, _)| s)
                .filter(|&s| s > 1e-9 && s < 1.0 - 1e-9)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Validate finiteness and strictly increasing `[0, 1]` knot domains.
    pub fn validate(&self, label: &str) -> Result<(), String> {
        match self {
            Self::Constant { value } => {
                if !value.is_finite() {
                    return Err(format!("{label} constant value {value} must be finite"));
                }
                Ok(())
            }
            Self::Linear { start, end } | Self::SmoothStep { start, end } => {
                if !start.is_finite() || !end.is_finite() {
                    return Err(format!("{label} endpoints ({start}, {end}) must be finite"));
                }
                Ok(())
            }
            Self::PiecewiseLinear { knots } | Self::CubicSpline { knots } => {
                validate_knots(label, knots)
            }
        }
    }

    /// Validate that this law is well-formed and strictly positive (`> 0.0`) everywhere on `[0, 1]`.
    pub fn validate_positive(&self, label: &str, periodic: bool) -> Result<(), String> {
        self.validate(label)?;
        let min_val = self.min_value(periodic)?;
        if !min_val.is_finite() || min_val <= 0.0 {
            return Err(format!(
                "{label} reaches non-positive value {min_val:.6} on [0, 1]; scale laws must remain strictly positive"
            ));
        }
        Ok(())
    }

    /// Exact minimum value over `[0, 1]`.
    pub fn min_value(&self, periodic: bool) -> Result<f64, String> {
        match self {
            Self::Constant { value } => Ok(*value),
            Self::Linear { start, end } | Self::SmoothStep { start, end } => Ok(start.min(*end)),
            Self::PiecewiseLinear { knots } => {
                Ok(knots.iter().map(|&(_, y)| y).fold(f64::INFINITY, f64::min))
            }
            Self::CubicSpline { knots } => {
                let pieces = solve_cubic_spline(knots, periodic)?;
                Ok(pieces.min_value())
            }
        }
    }

    /// Evaluate the law at normalized arc length `s in [0, 1]`.
    pub fn eval(&self, s: f64) -> f64 {
        self.eval_with_mode(s, false).0
    }

    /// Evaluate `(value, derivative)` at `s in [0, 1]` using natural (`periodic = false`) or
    /// periodic (`periodic = true`) end conditions for `CubicSpline`.
    pub fn eval_with_mode(&self, s: f64, periodic: bool) -> (f64, f64) {
        let t = s.clamp(0.0, 1.0);
        match self {
            Self::Constant { value } => (*value, 0.0),
            Self::Linear { start, end } => (start + (end - start) * t, end - start),
            Self::SmoothStep { start, end } => {
                let h = t * t * (3.0 - 2.0 * t);
                let dh = 6.0 * t * (1.0 - t);
                (start + (end - start) * h, (end - start) * dh)
            }
            Self::PiecewiseLinear { knots } => eval_piecewise_linear(knots, t),
            Self::CubicSpline { knots } => match solve_cubic_spline(knots, periodic) {
                Ok(pieces) => pieces.eval_with_deriv(t),
                Err(_) => eval_piecewise_linear(knots, t),
            },
        }
    }

    /// Build precomputed cubic spline pieces when this law is `CubicSpline`.
    pub fn cubic_pieces(&self, periodic: bool) -> Result<Option<CubicSplinePieces>, String> {
        match self {
            Self::CubicSpline { knots } => solve_cubic_spline(knots, periodic).map(Some),
            _ => Ok(None),
        }
    }
}

fn validate_knots(label: &str, knots: &[(f64, f64)]) -> Result<(), String> {
    if knots.len() < 2 {
        return Err(format!("{label} requires at least two (s, value) knots"));
    }
    for (idx, &(s, y)) in knots.iter().enumerate() {
        if !s.is_finite() || !y.is_finite() {
            return Err(format!("{label} knot {idx} ({s}, {y}) must be finite"));
        }
    }
    let s0 = knots[0].0;
    let sn = knots[knots.len() - 1].0;
    if s0.abs() > 1e-12 || (sn - 1.0).abs() > 1e-12 {
        return Err(format!(
            "{label} knots must start at s = 0.0 and end at s = 1.0 (got [{s0}, {sn}])"
        ));
    }
    for w in knots.windows(2) {
        if w[1].0 <= w[0].0 + 1e-12 {
            return Err(format!(
                "{label} knot parameters must be strictly increasing ({} >= {})",
                w[0].0, w[1].0
            ));
        }
    }
    Ok(())
}

fn eval_piecewise_linear(knots: &[(f64, f64)], t: f64) -> (f64, f64) {
    if knots.is_empty() {
        return (0.0, 0.0);
    }
    if knots.len() == 1 {
        return (knots[0].1, 0.0);
    }
    for w in knots.windows(2) {
        let (s0, y0) = w[0];
        let (s1, y1) = w[1];
        if t <= s1 || (s1 - 1.0).abs() <= 1e-12 {
            let h = (s1 - s0).max(1e-15);
            let slope = (y1 - y0) / h;
            return (y0 + slope * (t - s0), slope);
        }
    }
    let last = knots[knots.len() - 1];
    let prev = knots[knots.len() - 2];
    let slope = (last.1 - prev.1) / (last.0 - prev.0).max(1e-15);
    (last.1, slope)
}

/// Solve a deterministic natural or periodic `C^2` cubic spline over strictly increasing knots.
pub fn solve_cubic_spline(
    knots: &[(f64, f64)],
    periodic: bool,
) -> Result<CubicSplinePieces, String> {
    validate_knots("cubic_spline", knots)?;
    let n = knots.len() - 1;
    let s: Vec<f64> = knots.iter().map(|&(si, _)| si).collect();
    let y: Vec<f64> = knots.iter().map(|&(_, yi)| yi).collect();
    let h: Vec<f64> = (0..n).map(|i| s[i + 1] - s[i]).collect();

    if n == 1 {
        let slope = (y[1] - y[0]) / h[0];
        return Ok(CubicSplinePieces {
            s,
            a: vec![y[0]],
            b: vec![slope],
            c: vec![0.0],
            d: vec![0.0],
        });
    }

    let c_all = if periodic && (y[0] - y[n]).abs() <= 1e-9 && n >= 2 {
        solve_periodic_c(&h, &y)?
    } else {
        solve_natural_c(&h, &y)
    };

    let mut a = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    let mut c = Vec::with_capacity(n);
    let mut d = Vec::with_capacity(n);
    for i in 0..n {
        let ci = c_all[i];
        let c_next = c_all[i + 1];
        a.push(y[i]);
        b.push((y[i + 1] - y[i]) / h[i] - h[i] * (2.0 * ci + c_next) / 3.0);
        c.push(ci);
        d.push((c_next - ci) / (3.0 * h[i]));
    }
    Ok(CubicSplinePieces { s, a, b, c, d })
}

fn solve_natural_c(h: &[f64], y: &[f64]) -> Vec<f64> {
    let n = h.len();
    let mut alpha = vec![0.0; n + 1];
    for i in 1..n {
        alpha[i] = 3.0 * ((y[i + 1] - y[i]) / h[i] - (y[i] - y[i - 1]) / h[i - 1]);
    }
    let mut l = vec![1.0; n + 1];
    let mut mu = vec![0.0; n + 1];
    let mut z = vec![0.0; n + 1];
    for i in 1..n {
        l[i] = 2.0 * (h[i - 1] + h[i]) - h[i - 1] * mu[i - 1];
        mu[i] = h[i] / l[i];
        z[i] = (alpha[i] - h[i - 1] * z[i - 1]) / l[i];
    }
    let mut c = vec![0.0; n + 1];
    for j in (0..n).rev() {
        c[j] = z[j] - mu[j] * c[j + 1];
    }
    c
}

/// Solve cyclic `n x n` strictly diagonally dominant linear system for periodic `C^2` spline
/// second-derivative coefficients `c[0..n]` with `c[n] = c[0]`.
fn solve_periodic_c(h: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    let n = h.len();
    let mut mat = vec![vec![0.0; n + 1]; n];
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let rhs = 3.0 * ((y[i + 1] - y[i]) / h[i] - (y[prev + 1] - y[prev]) / h[prev]);
        mat[i][prev] += h[prev];
        mat[i][i] += 2.0 * (h[prev] + h[i]);
        mat[i][next] += h[i];
        mat[i][n] = rhs;
    }
    // Partial-pivoting Gaussian elimination (small deterministic dense solve).
    for col in 0..n {
        let mut pivot = col;
        let mut best = mat[col][col].abs();
        for (row, rdata) in mat.iter().enumerate().skip(col + 1) {
            let v = rdata[col].abs();
            if v > best {
                best = v;
                pivot = row;
            }
        }
        if !best.is_finite() || best <= 1e-15 {
            return Err("periodic cubic spline system is singular".to_owned());
        }
        if pivot != col {
            mat.swap(col, pivot);
        }
        let diag = mat[col][col];
        for row in (col + 1)..n {
            let factor = mat[row][col] / diag;
            for k in col..=n {
                mat[row][k] -= factor * mat[col][k];
            }
        }
    }
    let mut x = vec![0.0; n + 1];
    for i in (0..n).rev() {
        let mut sum = mat[i][n];
        for k in (i + 1)..n {
            sum -= mat[i][k] * x[k];
        }
        x[i] = sum / mat[i][i];
    }
    x[n] = x[0];
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_step_endpoints_and_zero_slopes() {
        let law = SweepLaw::smooth_step(0.0, std::f64::consts::FRAC_PI_2);
        let (v0, d0) = law.eval_with_mode(0.0, false);
        let (vm, dm) = law.eval_with_mode(0.5, false);
        let (v1, d1) = law.eval_with_mode(1.0, false);
        assert!(v0.abs() < 1e-12 && d0.abs() < 1e-12);
        assert!((vm - std::f64::consts::FRAC_PI_4).abs() < 1e-12 && dm > 0.0);
        assert!((v1 - std::f64::consts::FRAC_PI_2).abs() < 1e-12 && d1.abs() < 1e-12);
    }

    #[test]
    fn cubic_spline_detects_interior_non_positive_undershoot() {
        let law = SweepLaw::cubic_spline(vec![
            (0.0, 2.0),
            (0.25, 0.05),
            (0.5, 0.05),
            (0.75, 2.0),
            (1.0, 2.0),
        ]);
        let err = law
            .validate_positive("scale_law", false)
            .expect_err("cubic overshoot below zero must be caught");
        assert!(err.contains("non-positive"));
    }

    #[test]
    fn periodic_cubic_spline_matches_c1_and_c2_across_seam() {
        let law = SweepLaw::cubic_spline(vec![
            (0.0, 1.0),
            (0.25, 1.25),
            (0.5, 0.85),
            (0.75, 1.25),
            (1.0, 1.0),
        ]);
        let (v0, d0) = law.eval_with_mode(0.0, true);
        let (v1, d1) = law.eval_with_mode(1.0, true);
        assert!((v0 - v1).abs() < 1e-12);
        assert!((d0 - d1).abs() < 1e-12);
        law.validate_positive("scale_law", true)
            .expect("positive periodic cubic spline");
    }

    #[test]
    fn serde_round_trip_all_variants() {
        let laws = [
            SweepLaw::constant(1.5),
            SweepLaw::linear(1.0, 0.5),
            SweepLaw::smooth_step(0.0, 1.57),
            SweepLaw::piecewise_linear(vec![(0.0, 1.0), (0.4, 1.2), (1.0, 0.8)]),
            SweepLaw::cubic_spline(vec![(0.0, 1.0), (0.5, 1.3), (1.0, 1.0)]),
        ];
        for law in laws {
            let json = serde_json::to_value(&law).expect("serialize");
            let back: SweepLaw = serde_json::from_value(json).expect("deserialize");
            assert_eq!(law, back);
        }
    }
}
