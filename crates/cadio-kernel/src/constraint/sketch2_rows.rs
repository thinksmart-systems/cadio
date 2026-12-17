use super::DenseMatrix;
use super::sketch2::{CircleId2, LineId2, PointId2, SketchConstraint2, SketchSystem2};

/// The residuals, their Jacobian, and the constraint that produced each row.
pub(super) struct ResidualRows {
    pub(super) residuals: Vec<f64>,
    pub(super) jacobian: DenseMatrix,
    pub(super) owners: Vec<usize>,
}

/// Builds one row per scalar equation while the geometry is still in a flat state vector.
pub(super) struct RowBuilder<'a> {
    pub(super) system: &'a SketchSystem2,
    pub(super) state: &'a [f64],
    pub(super) residuals: Vec<f64>,
    pub(super) jacobian: Vec<Vec<f64>>,
    pub(super) owners: Vec<usize>,
}

impl RowBuilder<'_> {
    fn point(&self, id: PointId2) -> (f64, f64) {
        (self.state[2 * id], self.state[2 * id + 1])
    }

    fn point_vars(&self, id: PointId2) -> (usize, usize) {
        (2 * id, 2 * id + 1)
    }

    fn circle(&self, id: CircleId2) -> (f64, f64, f64) {
        let base = 2 * self.system.points.len() + 3 * id;
        (self.state[base], self.state[base + 1], self.state[base + 2])
    }

    fn circle_vars(&self, id: CircleId2) -> (usize, usize, usize) {
        let base = 2 * self.system.points.len() + 3 * id;
        (base, base + 1, base + 2)
    }

    fn line_direction(&self, id: LineId2) -> (f64, f64) {
        let line = self.system.lines[id];
        let (ax, ay) = self.point(line.a);
        let (bx, by) = self.point(line.b);
        (bx - ax, by - ay)
    }

    fn point_terms(&self, id: PointId2, derivative: (f64, f64), terms: &mut Vec<(usize, f64)>) {
        let (x, y) = self.point_vars(id);
        terms.push((x, derivative.0));
        terms.push((y, derivative.1));
    }

    fn direction_terms(
        &self,
        line: LineId2,
        derivative: (f64, f64),
        terms: &mut Vec<(usize, f64)>,
    ) {
        let line = self.system.lines[line];
        self.point_terms(line.a, (-derivative.0, -derivative.1), terms);
        self.point_terms(line.b, derivative, terms);
    }

    fn push(&mut self, owner: usize, residual: f64, terms: &[(usize, f64)]) {
        let mut row = vec![0.0; self.state.len()];
        for &(column, derivative) in terms {
            row[column] += derivative;
        }
        self.residuals.push(residual);
        self.jacobian.push(row);
        self.owners.push(owner);
    }

    pub(super) fn constraint(&mut self, owner: usize, constraint: &SketchConstraint2) {
        match constraint {
            SketchConstraint2::FixedPoint2 { point, target } => {
                let (x, y) = self.point(*point);
                let (x_var, y_var) = self.point_vars(*point);
                self.push(owner, x - target.x, &[(x_var, 1.0)]);
                self.push(owner, y - target.y, &[(y_var, 1.0)]);
            }
            SketchConstraint2::Coincident2 { a, b } => {
                let (ax, ay) = self.point(*a);
                let (bx, by) = self.point(*b);
                let (ax_var, ay_var) = self.point_vars(*a);
                let (bx_var, by_var) = self.point_vars(*b);
                self.push(owner, ax - bx, &[(ax_var, 1.0), (bx_var, -1.0)]);
                self.push(owner, ay - by, &[(ay_var, 1.0), (by_var, -1.0)]);
            }
            SketchConstraint2::Distance2 { a, b, distance } => {
                let (ax, ay) = self.point(*a);
                let (bx, by) = self.point(*b);
                let (dx, dy) = (bx - ax, by - ay);
                let length = dx.hypot(dy);
                let (gx, gy) = if length > 0.0 {
                    (dx / length, dy / length)
                } else {
                    (1.0, 0.0)
                };
                let mut terms = Vec::with_capacity(4);
                self.point_terms(*a, (-gx, -gy), &mut terms);
                self.point_terms(*b, (gx, gy), &mut terms);
                self.push(owner, length - distance, &terms);
            }
            SketchConstraint2::Horizontal { line } => {
                let line = self.system.lines[*line];
                let (_, ay) = self.point(line.a);
                let (_, by) = self.point(line.b);
                let (_, ay_var) = self.point_vars(line.a);
                let (_, by_var) = self.point_vars(line.b);
                self.push(owner, by - ay, &[(ay_var, -1.0), (by_var, 1.0)]);
            }
            SketchConstraint2::Vertical { line } => {
                let line = self.system.lines[*line];
                let (ax, _) = self.point(line.a);
                let (bx, _) = self.point(line.b);
                let (ax_var, _) = self.point_vars(line.a);
                let (bx_var, _) = self.point_vars(line.b);
                self.push(owner, bx - ax, &[(ax_var, -1.0), (bx_var, 1.0)]);
            }
            SketchConstraint2::Parallel2 { a, b } => {
                let (ux, uy) = self.line_direction(*a);
                let (vx, vy) = self.line_direction(*b);
                let cross = ux * vy - uy * vx;
                let l1 = ux.hypot(uy);
                let l2 = vx.hypot(vy);
                let denominator = l1 * l2;
                let (residual, du, dv) = if denominator > 1e-15 {
                    (
                        cross / denominator,
                        (
                            vy / denominator - cross * ux / (l1 * l1 * l1 * l2),
                            -vx / denominator - cross * uy / (l1 * l1 * l1 * l2),
                        ),
                        (
                            -uy / denominator - cross * vx / (l1 * l2 * l2 * l2),
                            ux / denominator - cross * vy / (l1 * l2 * l2 * l2),
                        ),
                    )
                } else {
                    (cross, (vy, -vx), (-uy, ux))
                };
                let mut terms = Vec::with_capacity(8);
                self.direction_terms(*a, du, &mut terms);
                self.direction_terms(*b, dv, &mut terms);
                self.push(owner, residual, &terms);
            }
            SketchConstraint2::Perpendicular2 { a, b } => {
                let (ux, uy) = self.line_direction(*a);
                let (vx, vy) = self.line_direction(*b);
                let dot = ux * vx + uy * vy;
                let l1 = ux.hypot(uy);
                let l2 = vx.hypot(vy);
                let denominator = l1 * l2;
                let (residual, du, dv) = if denominator > 1e-15 {
                    (
                        dot / denominator,
                        (
                            vx / denominator - dot * ux / (l1 * l1 * l1 * l2),
                            vy / denominator - dot * uy / (l1 * l1 * l1 * l2),
                        ),
                        (
                            ux / denominator - dot * vx / (l1 * l2 * l2 * l2),
                            uy / denominator - dot * vy / (l1 * l2 * l2 * l2),
                        ),
                    )
                } else {
                    (dot, (vx, vy), (ux, uy))
                };
                let mut terms = Vec::with_capacity(8);
                self.direction_terms(*a, du, &mut terms);
                self.direction_terms(*b, dv, &mut terms);
                self.push(owner, residual, &terms);
            }
            SketchConstraint2::Angle2 { a, b, angle } => {
                let (ux, uy) = self.line_direction(*a);
                let (vx, vy) = self.line_direction(*b);
                let cross = ux * vy - uy * vx;
                let dot = ux * vx + uy * vy;
                let theta = cross.atan2(dot);
                let sign = if theta < 0.0 { -1.0 } else { 1.0 };
                let denominator = cross * cross + dot * dot;
                let derivative = if denominator > 1e-30 {
                    (
                        sign * (dot * vy - cross * vx) / denominator,
                        sign * (-dot * vx - cross * vy) / denominator,
                        sign * (-dot * uy - cross * ux) / denominator,
                        sign * (dot * ux - cross * uy) / denominator,
                    )
                } else {
                    (0.0, 0.0, 0.0, 0.0)
                };
                let mut terms = Vec::with_capacity(8);
                self.direction_terms(*a, (derivative.0, derivative.1), &mut terms);
                self.direction_terms(*b, (derivative.2, derivative.3), &mut terms);
                self.push(owner, theta.abs() - angle, &terms);
            }
            SketchConstraint2::PointOnLine2 { point, line } => {
                let line = self.system.lines[*line];
                let (ax, ay) = self.point(line.a);
                let (bx, by) = self.point(line.b);
                let (px, py) = self.point(*point);
                let (ux, uy) = (bx - ax, by - ay);
                let (wx, wy) = (px - ax, py - ay);
                let cross = ux * wy - uy * wx;
                let length = ux.hypot(uy);
                let (residual, du, dw) = if length > 1e-15 {
                    (
                        cross / length,
                        (
                            wy / length - cross * ux / (length * length * length),
                            -wx / length - cross * uy / (length * length * length),
                        ),
                        (-uy / length, ux / length),
                    )
                } else {
                    (cross, (wy, -wx), (-uy, ux))
                };
                let mut terms = Vec::with_capacity(8);
                self.point_terms(line.a, (-du.0 - dw.0, -du.1 - dw.1), &mut terms);
                self.point_terms(line.b, du, &mut terms);
                self.point_terms(*point, dw, &mut terms);
                self.push(owner, residual, &terms);
            }
            SketchConstraint2::PointOnCircle2 { point, circle } => {
                let (cx, cy, radius) = self.circle(*circle);
                let (px, py) = self.point(*point);
                let (dx, dy) = (px - cx, py - cy);
                let distance = dx.hypot(dy);
                let (gx, gy) = if distance > 1e-15 {
                    (dx / distance, dy / distance)
                } else {
                    (1.0, 0.0)
                };
                let (cx_var, cy_var, r_var) = self.circle_vars(*circle);
                let mut terms = Vec::with_capacity(6);
                self.point_terms(*point, (gx, gy), &mut terms);
                terms.push((cx_var, -gx));
                terms.push((cy_var, -gy));
                terms.push((r_var, -1.0));
                self.push(owner, distance - radius, &terms);
            }
            SketchConstraint2::TangentLineCircle2 { line, circle } => {
                let line = self.system.lines[*line];
                let (ax, ay) = self.point(line.a);
                let (bx, by) = self.point(line.b);
                let (cx, cy, radius) = self.circle(*circle);
                let (ux, uy) = (bx - ax, by - ay);
                let (wx, wy) = (cx - ax, cy - ay);
                let cross = ux * wy - uy * wx;
                let length = ux.hypot(uy);
                let sign = if cross < 0.0 { -1.0 } else { 1.0 };
                let (residual, du, dw) = if length > 1e-15 {
                    (
                        sign * cross / length - radius,
                        (
                            sign * (wy / length - cross * ux / (length * length * length)),
                            sign * (-wx / length - cross * uy / (length * length * length)),
                        ),
                        (sign * -uy / length, sign * ux / length),
                    )
                } else {
                    (
                        sign * cross - radius,
                        (sign * wy, sign * -wx),
                        (sign * -uy, sign * ux),
                    )
                };
                let (cx_var, cy_var, r_var) = self.circle_vars(*circle);
                let mut terms = Vec::with_capacity(8);
                self.point_terms(line.a, (-du.0 - dw.0, -du.1 - dw.1), &mut terms);
                self.point_terms(line.b, du, &mut terms);
                terms.push((cx_var, dw.0));
                terms.push((cy_var, dw.1));
                terms.push((r_var, -1.0));
                self.push(owner, residual, &terms);
            }
            SketchConstraint2::TangentCircleCircle2 { a, b } => {
                let (acx, acy, ar) = self.circle(*a);
                let (bcx, bcy, br) = self.circle(*b);
                let (dx, dy) = (bcx - acx, bcy - acy);
                let distance = dx.hypot(dy);
                let (gx, gy) = if distance > 1e-15 {
                    (dx / distance, dy / distance)
                } else {
                    (1.0, 0.0)
                };
                let external = ar + br;
                let internal = (ar - br).abs();
                let use_external = (distance - external).abs() <= (distance - internal).abs();
                let target = if use_external { external } else { internal };
                let (acx_var, acy_var, ar_var) = self.circle_vars(*a);
                let (bcx_var, bcy_var, br_var) = self.circle_vars(*b);
                let mut terms = Vec::with_capacity(6);
                terms.push((acx_var, -gx));
                terms.push((acy_var, -gy));
                terms.push((bcx_var, gx));
                terms.push((bcy_var, gy));
                if use_external {
                    terms.push((ar_var, -1.0));
                    terms.push((br_var, -1.0));
                } else {
                    let sign = if ar >= br { 1.0 } else { -1.0 };
                    terms.push((ar_var, -sign));
                    terms.push((br_var, sign));
                }
                self.push(owner, distance - target, &terms);
            }
            SketchConstraint2::EqualLength2 { a, b } => {
                let (ux, uy) = self.line_direction(*a);
                let (vx, vy) = self.line_direction(*b);
                let l1 = ux.hypot(uy);
                let l2 = vx.hypot(vy);
                let gu = if l1 > 1e-15 {
                    (ux / l1, uy / l1)
                } else {
                    (0.0, 0.0)
                };
                let gv = if l2 > 1e-15 {
                    (vx / l2, vy / l2)
                } else {
                    (0.0, 0.0)
                };
                let mut terms = Vec::with_capacity(8);
                self.direction_terms(*a, gu, &mut terms);
                self.direction_terms(*b, (-gv.0, -gv.1), &mut terms);
                self.push(owner, l1 - l2, &terms);
            }
            SketchConstraint2::EqualRadius2 { a, b } => {
                let (_, _, ar) = self.circle(*a);
                let (_, _, br) = self.circle(*b);
                let (_, _, ar_var) = self.circle_vars(*a);
                let (_, _, br_var) = self.circle_vars(*b);
                self.push(owner, ar - br, &[(ar_var, 1.0), (br_var, -1.0)]);
            }
            SketchConstraint2::Midpoint2 { point, line } => {
                let line = self.system.lines[*line];
                let (ax, ay) = self.point(line.a);
                let (bx, by) = self.point(line.b);
                let (px, py) = self.point(*point);
                let mut x_terms = Vec::with_capacity(3);
                self.point_terms(*point, (1.0, 0.0), &mut x_terms);
                self.point_terms(line.a, (-0.5, 0.0), &mut x_terms);
                self.point_terms(line.b, (-0.5, 0.0), &mut x_terms);
                let mut y_terms = Vec::with_capacity(3);
                self.point_terms(*point, (0.0, 1.0), &mut y_terms);
                self.point_terms(line.a, (0.0, -0.5), &mut y_terms);
                self.point_terms(line.b, (0.0, -0.5), &mut y_terms);
                self.push(owner, px - 0.5 * (ax + bx), &x_terms);
                self.push(owner, py - 0.5 * (ay + by), &y_terms);
            }
            SketchConstraint2::Symmetric2 { a, b, line } => {
                let line = self.system.lines[*line];
                let (line_ax, line_ay) = self.point(line.a);
                let (line_bx, line_by) = self.point(line.b);
                let (ax, ay) = self.point(*a);
                let (bx, by) = self.point(*b);
                let (ux, uy) = (line_bx - line_ax, line_by - line_ay);
                let (vx, vy) = (bx - ax, by - ay);
                let (mx, my) = (0.5 * (ax + bx), 0.5 * (ay + by));
                let (wx, wy) = (mx - line_ax, my - line_ay);

                let cross = ux * wy - uy * wx;
                let length = ux.hypot(uy);
                let (residual, du, dw) = if length > 1e-15 {
                    (
                        cross / length,
                        (
                            wy / length - cross * ux / (length * length * length),
                            -wx / length - cross * uy / (length * length * length),
                        ),
                        (-uy / length, ux / length),
                    )
                } else {
                    (cross, (wy, -wx), (-uy, ux))
                };
                let mut terms = Vec::with_capacity(8);
                self.point_terms(line.a, (-du.0 - dw.0, -du.1 - dw.1), &mut terms);
                self.point_terms(line.b, du, &mut terms);
                self.point_terms(*a, (0.5 * dw.0, 0.5 * dw.1), &mut terms);
                self.point_terms(*b, (0.5 * dw.0, 0.5 * dw.1), &mut terms);
                self.push(owner, residual, &terms);

                let dot = ux * vx + uy * vy;
                let l2 = vx.hypot(vy);
                let denominator = length * l2;
                let (residual, du, dv) = if denominator > 1e-15 {
                    (
                        dot / denominator,
                        (
                            vx / denominator - dot * ux / (length * length * length * l2),
                            vy / denominator - dot * uy / (length * length * length * l2),
                        ),
                        (
                            ux / denominator - dot * vx / (length * l2 * l2 * l2),
                            uy / denominator - dot * vy / (length * l2 * l2 * l2),
                        ),
                    )
                } else {
                    (dot, (vx, vy), (ux, uy))
                };
                let mut terms = Vec::with_capacity(8);
                self.point_terms(line.a, (-du.0, -du.1), &mut terms);
                self.point_terms(line.b, du, &mut terms);
                self.point_terms(*a, (-dv.0, -dv.1), &mut terms);
                self.point_terms(*b, dv, &mut terms);
                self.push(owner, residual, &terms);
            }
        }
    }
}
