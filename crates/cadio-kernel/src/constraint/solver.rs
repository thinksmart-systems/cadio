use super::{
    ConstraintStatus, DenseMatrix, Point2, Point3, RowIndependence, SolveOptions, SolveReport,
    Vector2, Vector3, axpy, dot, norm, qr_column_pivoted, rank_threshold,
};

/// A state the solver can move by a local increment.
///
/// The increment is expressed in the state's tangent space: a Euclidean state adds it to its
/// coordinates, a rigid state turns its rotational part into a rotation. The Jacobian passed to
/// the solver must have one column per increment entry.
pub trait ConstraintState {
    fn apply_increment(&mut self, increment: &[f64]);
}

impl ConstraintState for Vec<f64> {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(
            self.len(),
            increment.len(),
            "state and increment dimensions differ"
        );
        for (value, delta) in self.iter_mut().zip(increment) {
            *value += delta;
        }
    }
}

impl ConstraintState for Point2 {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(increment.len(), 2, "a point increment has two entries");
        self.x += increment[0];
        self.y += increment[1];
    }
}

impl ConstraintState for Vector2 {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(increment.len(), 2, "a vector increment has two entries");
        self.x += increment[0];
        self.y += increment[1];
    }
}

impl ConstraintState for Point3 {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(increment.len(), 3, "a point increment has three entries");
        self.x += increment[0];
        self.y += increment[1];
        self.z += increment[2];
    }
}

impl ConstraintState for Vector3 {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(increment.len(), 3, "a vector increment has three entries");
        self.x += increment[0];
        self.y += increment[1];
        self.z += increment[2];
    }
}

impl ConstraintState for [[f64; 3]; 3] {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(increment.len(), 3, "a rotation increment has three entries");
        apply_rotation_increment(self, Vector3::new(increment[0], increment[1], increment[2]));
    }
}

/// The rotation matrix of an axis-angle increment, by Rodrigues' formula.
pub fn rotation_increment(delta: Vector3) -> [[f64; 3]; 3] {
    let angle = delta.length();
    if angle == 0.0 || !angle.is_finite() {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let axis = delta * (1.0 / angle);
    let (sin, cos) = angle.sin_cos();
    let one_minus_cos = 1.0 - cos;
    let (x, y, z) = (axis.x, axis.y, axis.z);
    [
        [
            cos + x * x * one_minus_cos,
            x * y * one_minus_cos - z * sin,
            x * z * one_minus_cos + y * sin,
        ],
        [
            y * x * one_minus_cos + z * sin,
            cos + y * y * one_minus_cos,
            y * z * one_minus_cos - x * sin,
        ],
        [
            z * x * one_minus_cos - y * sin,
            z * y * one_minus_cos + x * sin,
            cos + z * z * one_minus_cos,
        ],
    ]
}

/// Rotate a row-major rotation matrix by `delta`, in place.
pub fn apply_rotation_increment(rotation: &mut [[f64; 3]; 3], delta: Vector3) {
    let increment = rotation_increment(delta);
    *rotation = multiply_rotation(increment, *rotation);
}

pub(super) fn multiply_rotation(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut product = [[0.0; 3]; 3];
    for (row, row_values) in product.iter_mut().enumerate() {
        for (col, value) in row_values.iter_mut().enumerate() {
            *value = (0..3).map(|k| a[row][k] * b[k][col]).sum();
        }
    }
    product
}

/// Add a Euclidean increment to every coordinate.
pub fn apply_euclidean_increment(values: &mut [f64], increment: &[f64]) {
    assert_eq!(
        values.len(),
        increment.len(),
        "state and increment dimensions differ"
    );
    axpy(1.0, increment, values);
}

/// Solve `A x = b` in the least-squares sense through the damped augmented system.
fn damped_step(jacobian: &DenseMatrix, residual: &[f64], damping: f64) -> Vec<f64> {
    let rows = jacobian.rows();
    let cols = jacobian.cols();
    let mut augmented = DenseMatrix::zeros(rows + cols, cols);
    for row in 0..rows {
        for col in 0..cols {
            augmented.set(row, col, jacobian.get(row, col));
        }
    }
    let root = damping.clamp(0.0, 1e12).sqrt();
    for col in 0..cols {
        augmented.set(rows + col, col, root);
    }
    let mut right = vec![0.0; rows + cols];
    for row in 0..rows {
        right[row] = -residual[row];
    }
    qr_column_pivoted(&augmented, f64::EPSILON).solve_least_squares(&right)
}

/// Move `state` until its residual is below the tolerance or the iteration limit is reached.
///
/// The evaluator returns the residuals and their Jacobian with respect to the local increment at
/// the state it is given. A damped Gauss-Newton step is accepted only when a backtracking line
/// search lowers the residual sum of squares.
pub fn solve<S, F>(state: &mut S, options: SolveOptions, mut evaluate: F) -> SolveReport
where
    S: ConstraintState + Clone,
    F: FnMut(&S) -> (Vec<f64>, DenseMatrix),
{
    let tolerance = rank_threshold(options.tolerance);
    let (mut residual, mut jacobian) = evaluate(state);
    let mut cost = 0.5 * dot(&residual, &residual);
    let mut damping = 1e-3;
    let mut iterations = 0;

    while iterations < options.max_iterations && norm(&residual) > tolerance {
        let cols = jacobian.cols();
        if cols == 0 || jacobian.rows() == 0 {
            break;
        }
        let step = damped_step(&jacobian, &residual, damping);
        if step.iter().any(|value| !value.is_finite()) || norm(&step) <= tolerance {
            break;
        }

        iterations += 1;
        let mut scale = 1.0;
        let mut accepted = false;
        for _ in 0..40 {
            let mut trial = state.clone();
            let increment: Vec<f64> = step.iter().map(|value| value * scale).collect();
            trial.apply_increment(&increment);
            let (trial_residual, trial_jacobian) = evaluate(&trial);
            let trial_cost = 0.5 * dot(&trial_residual, &trial_residual);
            if trial_cost.is_finite() && trial_cost < cost {
                *state = trial;
                residual = trial_residual;
                jacobian = trial_jacobian;
                cost = trial_cost;
                damping = (damping * 0.3).max(1e-12);
                accepted = true;
                break;
            }
            scale *= 0.5;
        }
        if !accepted {
            break;
        }
    }

    let independence = RowIndependence::of(&jacobian, tolerance);
    let residual = norm(&residual);
    let dof = jacobian.cols().saturating_sub(independence.rank);
    let status = if residual > tolerance {
        ConstraintStatus::Inconsistent {
            residual,
            conflicting_constraints: independence.dependent.clone(),
        }
    } else if dof > 0 {
        ConstraintStatus::UnderConstrained { dof }
    } else if !independence.dependent.is_empty() {
        ConstraintStatus::OverConstrained {
            redundant_constraints: independence.dependent.clone(),
        }
    } else {
        ConstraintStatus::WellConstrained
    };

    SolveReport {
        residual,
        iterations,
        dof,
        rank: independence.rank,
        status,
    }
}

/// [`solve`], named for its subject.
pub fn solve_constraints<S, F>(state: &mut S, options: SolveOptions, evaluate: F) -> SolveReport
where
    S: ConstraintState + Clone,
    F: FnMut(&S) -> (Vec<f64>, DenseMatrix),
{
    solve(state, options, evaluate)
}

/// Project `delta` onto the null-space `(I - J^+ J) * delta` using the minimum-norm
/// pseudoinverse `J^+ = J^T (J J^T)^+`.
fn null_space_project(jacobian: &DenseMatrix, delta: &[f64], tolerance: f64) -> Vec<f64> {
    let m = jacobian.rows();
    let n = jacobian.cols();
    if m == 0 || n == 0 {
        return delta.to_vec();
    }
    let j_delta = jacobian.mul_vector(delta);
    let mut jjt = DenseMatrix::zeros(m, m);
    for i in 0..m {
        let row_i = jacobian.row(i);
        for k in i..m {
            let val = dot(row_i, jacobian.row(k));
            jjt.set(i, k, val);
            if i != k {
                jjt.set(k, i, val);
            }
        }
    }
    let qr = qr_column_pivoted(&jjt, tolerance);
    let y = qr.solve_least_squares(&j_delta);
    let normal_comp = jacobian.transpose_mul_vector(&y);
    delta
        .iter()
        .zip(&normal_comp)
        .map(|(d, nc)| d - nc)
        .collect()
}

const MAX_DRAG_STEPS: usize = 64;
const DRAG_STEP: f64 = 0.2;

pub(super) fn drag_solve_tracked<S, F, G>(
    state: &mut S,
    drag_indices: &[usize],
    target_coords: &[f64],
    options: SolveOptions,
    read_coords: G,
    mut evaluate: F,
) -> SolveReport
where
    S: ConstraintState + Clone,
    F: FnMut(&S) -> (Vec<f64>, DenseMatrix),
    G: Fn(&S, usize) -> f64,
{
    assert_eq!(
        drag_indices.len(),
        target_coords.len(),
        "drag indices and target coordinates dimensions differ"
    );
    let mut trust_radius = DRAG_STEP;
    let tolerance = rank_threshold(options.tolerance);
    let step_options = SolveOptions {
        tolerance: options.tolerance,
        max_iterations: options.max_iterations.clamp(10, 40),
    };

    let mut prev_dist = f64::INFINITY;
    for step in 0..MAX_DRAG_STEPS {
        let rem: Vec<f64> = drag_indices
            .iter()
            .zip(target_coords)
            .map(|(&idx, &tgt)| tgt - read_coords(state, idx))
            .collect();
        let dist = norm(&rem);
        if step == 0 {
            // Budget the entire translation, as in drag_solve. The fixed
            // continuation count must not impose a maximum travel distance.
            trust_radius = trust_radius.max(dist / MAX_DRAG_STEPS as f64);
        }
        if dist <= tolerance
            || (prev_dist - dist).abs() <= 1e-12
                && dist > trust_radius * 0.1
                && prev_dist.is_finite()
        {
            break;
        }
        prev_dist = dist;

        let (_, jacobian) = evaluate(state);
        let cols = jacobian.cols();
        if cols == 0 {
            break;
        }
        let scale = (trust_radius / dist).min(1.0);
        let mut delta_drag = vec![0.0; cols];
        for (&idx, &r) in drag_indices.iter().zip(&rem) {
            if idx < cols {
                delta_drag[idx] += r * scale;
            }
        }
        let projected = null_space_project(&jacobian, &delta_drag, tolerance);
        state.apply_increment(&projected);
        solve(state, step_options, &mut evaluate);
    }

    solve(state, options, evaluate)
}

/// Solve with multi-step trust-radius continuation while dragging selected state coordinates.
///
/// Projects each incremental drag step onto the hard-constraint Jacobian null-space
/// `(I - J^+ J) * delta` (minimum-norm pseudoinverse) and re-projects onto the constraint
/// manifold via [`solve`], preventing branch-flipping across large displacements.
pub fn drag_solve<S, F>(
    state: &mut S,
    drag_indices: &[usize],
    target_delta: &[f64],
    options: SolveOptions,
    mut evaluate: F,
) -> SolveReport
where
    S: ConstraintState + Clone,
    F: FnMut(&S) -> (Vec<f64>, DenseMatrix),
{
    assert_eq!(
        drag_indices.len(),
        target_delta.len(),
        "drag indices and delta dimensions differ"
    );
    let total_dist = norm(target_delta);
    let steps = (total_dist / DRAG_STEP)
        .ceil()
        .clamp(1.0, MAX_DRAG_STEPS as f64) as usize;
    let tolerance = rank_threshold(options.tolerance);
    let step_options = SolveOptions {
        tolerance: options.tolerance,
        max_iterations: options.max_iterations.clamp(10, 40),
    };

    for _ in 0..steps {
        let (_, jacobian) = evaluate(state);
        let cols = jacobian.cols();
        if cols == 0 {
            break;
        }
        let mut delta_drag = vec![0.0; cols];
        for (&idx, &delta) in drag_indices.iter().zip(target_delta) {
            if idx < cols {
                delta_drag[idx] += delta / (steps as f64);
            }
        }
        let projected = null_space_project(&jacobian, &delta_drag, tolerance);
        state.apply_increment(&projected);
        solve(state, step_options, &mut evaluate);
    }

    solve(state, options, evaluate)
}
