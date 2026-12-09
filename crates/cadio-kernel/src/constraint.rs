//! Geometric constraints and the damped least-squares solver that satisfies them.
//!
//! A constraint is a residual that is zero when the geometry obeys it. The solver moves a state
//! along a local increment: a Euclidean state adds the increment to its coordinates, a rigid
//! state turns it into a rotation and a translation. The Jacobian of the residuals, rather than
//! the geometry, decides rank: a system is under-constrained when its Jacobian has fewer
//! independent rows than the state has parameters, over-constrained when two rows say the same
//! thing, and inconsistent when no state makes every residual zero.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

pub use cadio_model::{Point2, Point3, Vector2, Vector3};

/// How the constraints relate to the state at the solution.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintStatus {
    /// Every constraint is independent and fixes every parameter.
    WellConstrained,
    /// The constraints leave `dof` parameters free.
    UnderConstrained { dof: usize },
    /// The constraints contain rows that repeat information already present.
    OverConstrained { redundant_constraints: Vec<usize> },
    /// No state satisfies the constraints; `conflicting_constraints` names the dependent rows.
    Inconsistent {
        residual: f64,
        conflicting_constraints: Vec<usize>,
    },
}

/// How far the solver may go and when it stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveOptions {
    pub tolerance: f64,
    pub max_iterations: usize,
}

impl Default for SolveOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-11,
            max_iterations: 100,
        }
    }
}

/// The result of one solve, with the rank that explains its status.
#[derive(Debug, Clone, PartialEq)]
pub struct SolveReport {
    pub residual: f64,
    pub iterations: usize,
    pub dof: usize,
    pub rank: usize,
    pub status: ConstraintStatus,
}

/// Why a constraint or its input cannot be used.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintError {
    /// The constraint names an entity the input does not hold.
    InvalidEntityId { id: usize },
    /// A length is zero or negative.
    InvalidLength { value: f64 },
    /// A radius is zero or negative.
    InvalidRadius { value: f64 },
    /// A coordinate, length, radius, or value is not finite.
    NonFinite { what: &'static str, value: f64 },
    /// An angle outside the unsigned interval `[0, PI]`.
    InvalidAngle { value: f64 },
}

impl ConstraintError {
    /// Refuse an entity id outside `0..count`.
    pub fn check_entity_id(id: usize, count: usize) -> Result<(), Self> {
        if id < count {
            Ok(())
        } else {
            Err(Self::InvalidEntityId { id })
        }
    }

    /// Refuse a value that is not finite or is not a length.
    pub fn check_length(value: f64) -> Result<f64, Self> {
        let value = Self::check_finite("length", value)?;
        if value <= 0.0 {
            Err(Self::InvalidLength { value })
        } else {
            Ok(value)
        }
    }

    /// Refuse a value that is not finite or is not a radius.
    pub fn check_radius(value: f64) -> Result<f64, Self> {
        let value = Self::check_finite("radius", value)?;
        if value <= 0.0 {
            Err(Self::InvalidRadius { value })
        } else {
            Ok(value)
        }
    }

    /// Refuse a value that is infinite or NaN.
    pub fn check_finite(what: &'static str, value: f64) -> Result<f64, Self> {
        if value.is_finite() {
            Ok(value)
        } else {
            Err(Self::NonFinite { what, value })
        }
    }

    /// Refuse an angle outside the unsigned interval `[0, PI]`.
    pub fn check_angle(value: f64) -> Result<f64, Self> {
        let value = Self::check_finite("angle", value)?;
        if (0.0..=std::f64::consts::PI).contains(&value) {
            Ok(value)
        } else {
            Err(Self::InvalidAngle { value })
        }
    }

    /// Refuse a point with any non-finite coordinate.
    pub fn check_point3(what: &'static str, point: Point3) -> Result<Point3, Self> {
        Self::check_finite(what, point.x)?;
        Self::check_finite(what, point.y)?;
        Self::check_finite(what, point.z)?;
        Ok(point)
    }
}

impl fmt::Display for ConstraintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConstraintError::InvalidEntityId { id } => write!(f, "invalid entity id: {id}"),
            ConstraintError::InvalidLength { value } => {
                write!(f, "length must be positive, got {value}")
            }
            ConstraintError::InvalidRadius { value } => {
                write!(f, "radius must be positive, got {value}")
            }
            ConstraintError::NonFinite { what, value } => {
                write!(f, "{what} must be finite, got {value}")
            }
            ConstraintError::InvalidAngle { value } => {
                write!(f, "angle must be in [0, PI], got {value}")
            }
        }
    }
}

impl std::error::Error for ConstraintError {}

/// A dense row-major matrix, small enough that a factorization is the whole storage model.
#[derive(Clone, Debug, PartialEq)]
pub struct DenseMatrix {
    rows: usize,
    cols: usize,
    data: Vec<f64>,
}

impl DenseMatrix {
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    pub fn identity(size: usize) -> Self {
        let mut matrix = Self::zeros(size, size);
        for index in 0..size {
            matrix.set(index, index, 1.0);
        }
        matrix
    }

    /// Build from rows that all have the same length.
    pub fn from_rows(rows: &[Vec<f64>]) -> Self {
        let row_count = rows.len();
        let col_count = rows.first().map_or(0, Vec::len);
        let mut data = Vec::with_capacity(row_count * col_count);
        for row in rows {
            assert_eq!(row.len(), col_count, "ragged matrix row");
            data.extend_from_slice(row);
        }
        Self {
            rows: row_count,
            cols: col_count,
            data,
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn get(&self, row: usize, col: usize) -> f64 {
        self.data[row * self.cols + col]
    }

    pub fn set(&mut self, row: usize, col: usize, value: f64) {
        self.data[row * self.cols + col] = value;
    }

    pub fn row(&self, row: usize) -> &[f64] {
        let start = row * self.cols;
        &self.data[start..start + self.cols]
    }

    pub fn column(&self, col: usize) -> Vec<f64> {
        (0..self.rows).map(|row| self.get(row, col)).collect()
    }

    pub fn swap_columns(&mut self, a: usize, b: usize) {
        if a == b {
            return;
        }
        for row in 0..self.rows {
            let first = self.get(row, a);
            self.set(row, a, self.get(row, b));
            self.set(row, b, first);
        }
    }

    pub fn transpose(&self) -> Self {
        let mut out = Self::zeros(self.cols, self.rows);
        for row in 0..self.rows {
            for col in 0..self.cols {
                out.set(col, row, self.get(row, col));
            }
        }
        out
    }

    pub fn mul_vector(&self, vector: &[f64]) -> Vec<f64> {
        assert_eq!(
            vector.len(),
            self.cols,
            "matrix and vector dimensions differ"
        );
        (0..self.rows)
            .map(|row| dot(self.row(row), vector))
            .collect()
    }

    pub fn transpose_mul_vector(&self, vector: &[f64]) -> Vec<f64> {
        assert_eq!(
            vector.len(),
            self.rows,
            "matrix and vector dimensions differ"
        );
        (0..self.cols)
            .map(|col| {
                (0..self.rows)
                    .map(|row| self.get(row, col) * vector[row])
                    .sum()
            })
            .collect()
    }

    pub fn max_abs(&self) -> f64 {
        self.data
            .iter()
            .fold(0.0_f64, |max, value| max.max(value.abs()))
    }
}

/// The Euclidean length of a dense vector.
pub fn norm(vector: &[f64]) -> f64 {
    dot(vector, vector).sqrt()
}

/// The sum of pairwise products.
pub fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(left, right)| left * right).sum()
}

/// `a + scale * b`, in place.
pub fn axpy(scale: f64, b: &[f64], a: &mut [f64]) {
    for (target, source) in a.iter_mut().zip(b) {
        *target += scale * source;
    }
}

/// A column-pivoted Householder QR factorization, `A P = Q R`.
///
/// `pivot[k]` is the original column now at position `k`. `rank` counts the diagonal entries of
/// `R` above the relative threshold, so the first `rank` positions of `pivot` are the independent
/// columns. The same factorization applied to `A^T` names the independent rows.
#[derive(Clone, Debug, PartialEq)]
pub struct QrFactorization {
    /// Orthonormal `m x m` factor.
    pub q: DenseMatrix,
    /// Upper-triangular `m x n` factor in permuted column order.
    pub r: DenseMatrix,
    /// Permuted column order.
    pub pivot: Vec<usize>,
    /// Numerical column rank.
    pub rank: usize,
}

impl QrFactorization {
    /// The first `rank` columns of `Q`: an orthonormal basis of the column space.
    pub fn basis(&self) -> DenseMatrix {
        let mut basis = DenseMatrix::zeros(self.q.rows(), self.rank);
        for row in 0..self.q.rows() {
            for col in 0..self.rank {
                basis.set(row, col, self.q.get(row, col));
            }
        }
        basis
    }

    /// The least-squares solution of `A x = b` for the factored matrix.
    ///
    /// Free columns, those after `rank` in pivot order, are taken as zero.
    pub fn solve_least_squares(&self, b: &[f64]) -> Vec<f64> {
        assert_eq!(
            b.len(),
            self.q.rows(),
            "right-hand side has the wrong length"
        );
        let mut permuted = vec![0.0; self.pivot.len()];
        for position in (0..self.rank).rev() {
            let diagonal = self.r.get(position, position);
            if diagonal.abs() == 0.0 {
                continue;
            }
            let mut projected: f64 = (0..self.q.rows())
                .map(|row| self.q.get(row, position) * b[row])
                .sum();
            for (later, value) in permuted
                .iter()
                .enumerate()
                .take(self.rank)
                .skip(position + 1)
            {
                projected -= self.r.get(position, later) * value;
            }
            permuted[position] = projected / diagonal;
        }
        permuted.into_iter().enumerate().fold(
            vec![0.0; self.pivot.len()],
            |mut solution, (position, value)| {
                solution[self.pivot[position]] = value;
                solution
            },
        )
    }
}

/// A relative threshold below which a diagonal entry counts as zero.
pub(crate) fn rank_threshold(tolerance: f64) -> f64 {
    if tolerance.is_finite() && tolerance > 0.0 {
        tolerance
    } else {
        f64::EPSILON
    }
}

/// Factor `matrix` by Householder reflections, choosing the largest remaining column at each step.
pub fn qr_column_pivoted(matrix: &DenseMatrix, tolerance: f64) -> QrFactorization {
    let rows = matrix.rows();
    let cols = matrix.cols();
    let mut r = matrix.clone();
    let mut q = DenseMatrix::identity(rows);
    let mut pivot: Vec<usize> = (0..cols).collect();
    let steps = rows.min(cols);
    let mut diagonal = vec![0.0; steps];

    for (step, current_diagonal) in diagonal.iter_mut().enumerate() {
        let mut best = step;
        let mut best_norm = f64::NEG_INFINITY;
        for col in step..cols {
            let squared: f64 = (step..rows).map(|row| r.get(row, col).powi(2)).sum();
            let length = squared.sqrt();
            if length > best_norm {
                best_norm = length;
                best = col;
            }
        }
        if best != step {
            r.swap_columns(step, best);
            pivot.swap(step, best);
        }

        let column: Vec<f64> = (step..rows).map(|row| r.get(row, step)).collect();
        let length = norm(&column);
        if length == 0.0 || !length.is_finite() {
            *current_diagonal = 0.0;
            continue;
        }
        let alpha = if column[0] >= 0.0 { -length } else { length };

        if step + 1 == rows {
            // The remaining block is one entry: its Householder reflection is a sign change.
            let factor = alpha / column[0];
            for col in step..cols {
                r.set(step, col, r.get(step, col) * factor);
            }
            for row in 0..rows {
                q.set(row, step, q.get(row, step) * factor);
            }
            *current_diagonal = alpha;
            continue;
        }

        let mut reflector = column;
        reflector[0] -= alpha;
        let squared = dot(&reflector, &reflector);
        if squared == 0.0 || !squared.is_finite() {
            *current_diagonal = 0.0;
            continue;
        }
        let beta = 2.0 / squared;

        // R := H R.
        for col in step..cols {
            let projection: f64 = (0..reflector.len())
                .map(|offset| reflector[offset] * r.get(step + offset, col))
                .sum();
            let coefficient = beta * projection;
            for (offset, value) in reflector.iter().enumerate() {
                let row = step + offset;
                r.set(row, col, r.get(row, col) - coefficient * value);
            }
        }

        // Q := Q H, so that A P = Q R.
        for row in 0..rows {
            let projection: f64 = (0..reflector.len())
                .map(|offset| reflector[offset] * q.get(row, step + offset))
                .sum();
            let coefficient = beta * projection;
            for (offset, value) in reflector.iter().enumerate() {
                let col = step + offset;
                q.set(row, col, q.get(row, col) - coefficient * value);
            }
        }

        for row in (step + 1)..rows {
            r.set(row, step, 0.0);
        }
        *current_diagonal = alpha;
    }

    let largest = diagonal
        .iter()
        .fold(0.0_f64, |max, value| max.max(value.abs()));
    let threshold = rank_threshold(tolerance) * largest;
    let rank = diagonal
        .iter()
        .filter(|value| value.abs() > threshold)
        .count();

    QrFactorization { q, r, pivot, rank }
}

/// Which rows of a matrix are independent, in original row order.
#[derive(Clone, Debug, PartialEq)]
pub struct RowIndependence {
    pub rank: usize,
    pub independent: Vec<usize>,
    pub dependent: Vec<usize>,
}

impl RowIndependence {
    /// Factor the transpose so column pivoting names the rows.
    pub fn of(matrix: &DenseMatrix, tolerance: f64) -> Self {
        let transposed = matrix.transpose();
        let factorization = qr_column_pivoted(&transposed, tolerance);
        let mut independent: Vec<usize> =
            factorization.pivot[..factorization.rank.min(factorization.pivot.len())].to_vec();
        independent.sort_unstable();
        let dependent = (0..matrix.rows())
            .filter(|row| independent.binary_search(row).is_err())
            .collect();
        Self {
            rank: factorization.rank,
            independent,
            dependent,
        }
    }
}

/// The numerical rank of a matrix at a relative threshold.
pub fn matrix_rank(matrix: &DenseMatrix, tolerance: f64) -> usize {
    qr_column_pivoted(matrix, tolerance).rank
}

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

fn multiply_rotation(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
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

fn drag_solve_tracked<S, F, G>(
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
    let trust_radius = 0.2_f64;
    let tolerance = rank_threshold(options.tolerance);
    let step_options = SolveOptions {
        tolerance: options.tolerance,
        max_iterations: options.max_iterations.clamp(10, 40),
    };

    let mut prev_dist = f64::INFINITY;
    for _ in 0..64 {
        let rem: Vec<f64> = drag_indices
            .iter()
            .zip(target_coords)
            .map(|(&idx, &tgt)| tgt - read_coords(state, idx))
            .collect();
        let dist = norm(&rem);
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
    let trust_radius = 0.2_f64;
    let steps = if total_dist <= trust_radius {
        1
    } else {
        (total_dist / trust_radius).ceil().clamp(1.0, 64.0) as usize
    };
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

/// A handle to a point in a [`SketchSystem2`].
pub type PointId2 = usize;
/// A handle to a point in a [`SketchSystem2`].
pub type SketchPointId = PointId2;
/// A handle to a circle in a [`SketchSystem2`].
pub type CircleId2 = usize;
/// A handle to a line in a [`SketchSystem2`].
pub type LineId2 = usize;
/// Another name for [`PointId2`].
pub type Point2Id = PointId2;
/// Another name for [`CircleId2`].
pub type Circle2Id = CircleId2;
/// Another name for [`LineId2`].
pub type Line2Id = LineId2;
/// Another name for [`CircleId2`].
pub type SketchCircleId = CircleId2;
/// Another name for [`LineId2`].
pub type SketchLineId = LineId2;

/// A circle stored by centre and radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle2 {
    pub cx: f64,
    pub cy: f64,
    pub r: f64,
}

impl Circle2 {
    pub const fn new(cx: f64, cy: f64, r: f64) -> Self {
        Self { cx, cy, r }
    }

    pub fn center(self) -> Point2 {
        Point2::new(self.cx, self.cy)
    }

    pub fn radius(self) -> f64 {
        self.r
    }
}

/// A line between two point handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line2 {
    pub a: PointId2,
    pub b: PointId2,
}

impl Line2 {
    pub const fn new(a: PointId2, b: PointId2) -> Self {
        Self { a, b }
    }

    pub fn endpoints(self) -> (PointId2, PointId2) {
        (self.a, self.b)
    }
}

/// One of the sixteen planar sketch relations.
#[derive(Clone, Debug, PartialEq)]
pub enum SketchConstraint2 {
    FixedPoint2 {
        point: PointId2,
        target: Point2,
    },
    Coincident2 {
        a: PointId2,
        b: PointId2,
    },
    Distance2 {
        a: PointId2,
        b: PointId2,
        distance: f64,
    },
    Horizontal {
        line: LineId2,
    },
    Vertical {
        line: LineId2,
    },
    Parallel2 {
        a: LineId2,
        b: LineId2,
    },
    Perpendicular2 {
        a: LineId2,
        b: LineId2,
    },
    Angle2 {
        a: LineId2,
        b: LineId2,
        angle: f64,
    },
    PointOnLine2 {
        point: PointId2,
        line: LineId2,
    },
    PointOnCircle2 {
        point: PointId2,
        circle: CircleId2,
    },
    TangentLineCircle2 {
        line: LineId2,
        circle: CircleId2,
    },
    TangentCircleCircle2 {
        a: CircleId2,
        b: CircleId2,
    },
    EqualLength2 {
        a: LineId2,
        b: LineId2,
    },
    EqualRadius2 {
        a: CircleId2,
        b: CircleId2,
    },
    Midpoint2 {
        point: PointId2,
        line: LineId2,
    },
    Symmetric2 {
        a: PointId2,
        b: PointId2,
        line: LineId2,
    },
}

/// Another name for [`SketchConstraint2`].
pub type Constraint2 = SketchConstraint2;
/// Another name for [`SketchConstraint2`].
pub type SketchConstraint2Kind = SketchConstraint2;

impl SketchConstraint2 {
    pub fn fixed_point(point: PointId2, target: Point2) -> Self {
        Self::FixedPoint2 { point, target }
    }

    pub fn coincident(a: PointId2, b: PointId2) -> Self {
        Self::Coincident2 { a, b }
    }

    pub fn distance(a: PointId2, b: PointId2, distance: f64) -> Self {
        Self::Distance2 { a, b, distance }
    }

    pub fn horizontal(line: LineId2) -> Self {
        Self::Horizontal { line }
    }

    pub fn vertical(line: LineId2) -> Self {
        Self::Vertical { line }
    }

    pub fn parallel(a: LineId2, b: LineId2) -> Self {
        Self::Parallel2 { a, b }
    }

    pub fn perpendicular(a: LineId2, b: LineId2) -> Self {
        Self::Perpendicular2 { a, b }
    }

    pub fn angle(a: LineId2, b: LineId2, angle: f64) -> Self {
        Self::Angle2 { a, b, angle }
    }

    pub fn point_on_line(point: PointId2, line: LineId2) -> Self {
        Self::PointOnLine2 { point, line }
    }

    pub fn point_on_circle(point: PointId2, circle: CircleId2) -> Self {
        Self::PointOnCircle2 { point, circle }
    }

    pub fn tangent_line_circle(line: LineId2, circle: CircleId2) -> Self {
        Self::TangentLineCircle2 { line, circle }
    }

    pub fn tangent_circle_circle(a: CircleId2, b: CircleId2) -> Self {
        Self::TangentCircleCircle2 { a, b }
    }

    pub fn equal_length(a: LineId2, b: LineId2) -> Self {
        Self::EqualLength2 { a, b }
    }

    pub fn equal_radius(a: CircleId2, b: CircleId2) -> Self {
        Self::EqualRadius2 { a, b }
    }

    pub fn midpoint(point: PointId2, line: LineId2) -> Self {
        Self::Midpoint2 { point, line }
    }

    pub fn symmetric(a: PointId2, b: PointId2, line: LineId2) -> Self {
        Self::Symmetric2 { a, b, line }
    }
}

/// A planar sketch: points and circles are the variables, lines refer to points, and
/// constraints state the relations between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SketchSystem2 {
    pub points: Vec<Point2>,
    pub circles: Vec<Circle2>,
    pub lines: Vec<Line2>,
    pub constraints: Vec<SketchConstraint2>,
}

/// The planar state the solver moves, keeping every circle radius positive.
#[derive(Clone, Debug, PartialEq)]
struct SketchState {
    values: Vec<f64>,
    point_count: usize,
}

impl ConstraintState for SketchState {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(
            self.values.len(),
            increment.len(),
            "sketch state and increment dimensions differ"
        );
        axpy(1.0, increment, &mut self.values);
        let base = 2 * self.point_count;
        for radius in (base + 2..self.values.len()).step_by(3) {
            if !self.values[radius].is_finite() || self.values[radius] <= 0.0 {
                self.values[radius] = f64::MIN_POSITIVE;
            }
        }
    }
}

impl SketchSystem2 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_point(&mut self, x: f64, y: f64) -> Result<PointId2, ConstraintError> {
        let x = ConstraintError::check_finite("x", x)?;
        let y = ConstraintError::check_finite("y", y)?;
        let id = self.points.len();
        self.points.push(Point2::new(x, y));
        Ok(id)
    }

    pub fn add_point_value(&mut self, point: Point2) -> Result<PointId2, ConstraintError> {
        self.add_point(point.x, point.y)
    }

    pub fn point(&self, id: PointId2) -> Result<Point2, ConstraintError> {
        let point = *self
            .points
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        ConstraintError::check_finite("point x", point.x)?;
        ConstraintError::check_finite("point y", point.y)?;
        Ok(point)
    }

    pub fn point_opt(&self, id: PointId2) -> Option<Point2> {
        self.point(id).ok()
    }

    pub fn get_point(&self, id: PointId2) -> Result<Point2, ConstraintError> {
        self.point(id)
    }

    pub fn points(&self) -> &[Point2] {
        &self.points
    }

    pub fn set_point(&mut self, id: PointId2, point: Point2) -> Result<(), ConstraintError> {
        self.point(id)?;
        ConstraintError::check_finite("point x", point.x)?;
        ConstraintError::check_finite("point y", point.y)?;
        self.points[id] = point;
        Ok(())
    }

    pub fn set_point_xy(&mut self, id: PointId2, x: f64, y: f64) -> Result<(), ConstraintError> {
        self.set_point(id, Point2::new(x, y))
    }

    pub fn add_circle(&mut self, cx: f64, cy: f64, r: f64) -> Result<CircleId2, ConstraintError> {
        let cx = ConstraintError::check_finite("circle centre x", cx)?;
        let cy = ConstraintError::check_finite("circle centre y", cy)?;
        let r = ConstraintError::check_radius(r)?;
        let id = self.circles.len();
        self.circles.push(Circle2::new(cx, cy, r));
        Ok(id)
    }

    pub fn add_circle_at(
        &mut self,
        center: Point2,
        radius: f64,
    ) -> Result<CircleId2, ConstraintError> {
        self.add_circle(center.x, center.y, radius)
    }

    pub fn circle(&self, id: CircleId2) -> Result<Circle2, ConstraintError> {
        let circle = *self
            .circles
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        ConstraintError::check_finite("circle centre x", circle.cx)?;
        ConstraintError::check_finite("circle centre y", circle.cy)?;
        ConstraintError::check_radius(circle.r)?;
        Ok(circle)
    }

    pub fn circle_opt(&self, id: CircleId2) -> Option<Circle2> {
        self.circle(id).ok()
    }

    pub fn get_circle(&self, id: CircleId2) -> Result<Circle2, ConstraintError> {
        self.circle(id)
    }

    pub fn circle_center(&self, id: CircleId2) -> Result<Point2, ConstraintError> {
        Ok(self.circle(id)?.center())
    }

    pub fn circle_radius(&self, id: CircleId2) -> Result<f64, ConstraintError> {
        Ok(self.circle(id)?.radius())
    }

    pub fn circle_center_radius(&self, id: CircleId2) -> Result<(Point2, f64), ConstraintError> {
        let circle = self.circle(id)?;
        Ok((circle.center(), circle.radius()))
    }

    pub fn circles(&self) -> &[Circle2] {
        &self.circles
    }

    pub fn set_circle(&mut self, id: CircleId2, circle: Circle2) -> Result<(), ConstraintError> {
        self.circle(id)?;
        ConstraintError::check_finite("circle centre x", circle.cx)?;
        ConstraintError::check_finite("circle centre y", circle.cy)?;
        ConstraintError::check_radius(circle.r)?;
        self.circles[id] = circle;
        Ok(())
    }

    pub fn add_line(&mut self, a: PointId2, b: PointId2) -> Result<LineId2, ConstraintError> {
        self.point(a)?;
        self.point(b)?;
        let id = self.lines.len();
        self.lines.push(Line2::new(a, b));
        Ok(id)
    }

    pub fn line(&self, id: LineId2) -> Result<Line2, ConstraintError> {
        let line = *self
            .lines
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        self.point(line.a)?;
        self.point(line.b)?;
        Ok(line)
    }

    pub fn line_endpoints(&self, id: LineId2) -> Result<(PointId2, PointId2), ConstraintError> {
        Ok(self.line(id)?.endpoints())
    }

    pub fn get_line(&self, id: LineId2) -> Result<Line2, ConstraintError> {
        self.line(id)
    }

    pub fn lines(&self) -> &[Line2] {
        &self.lines
    }

    pub fn add_constraint(
        &mut self,
        constraint: SketchConstraint2,
    ) -> Result<usize, ConstraintError> {
        self.validate_constraint(&constraint)?;
        let index = self.constraints.len();
        self.constraints.push(constraint);
        Ok(index)
    }

    pub fn constrain(&mut self, constraint: SketchConstraint2) -> Result<usize, ConstraintError> {
        self.add_constraint(constraint)
    }

    pub fn constraints(&self) -> &[SketchConstraint2] {
        &self.constraints
    }

    pub fn clear_constraints(&mut self) {
        self.constraints.clear();
    }

    pub fn fixed_point(
        &mut self,
        point: PointId2,
        target: Point2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::fixed_point(point, target))
    }

    pub fn coincident(&mut self, a: PointId2, b: PointId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::coincident(a, b))
    }

    pub fn distance(
        &mut self,
        a: PointId2,
        b: PointId2,
        distance: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::distance(a, b, distance))
    }

    pub fn horizontal(&mut self, line: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::horizontal(line))
    }

    pub fn vertical(&mut self, line: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::vertical(line))
    }

    pub fn parallel(&mut self, a: LineId2, b: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::parallel(a, b))
    }

    pub fn perpendicular(&mut self, a: LineId2, b: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::perpendicular(a, b))
    }

    pub fn angle(&mut self, a: LineId2, b: LineId2, angle: f64) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::angle(a, b, angle))
    }

    pub fn point_on_line(
        &mut self,
        point: PointId2,
        line: LineId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::point_on_line(point, line))
    }

    pub fn point_on_circle(
        &mut self,
        point: PointId2,
        circle: CircleId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::point_on_circle(point, circle))
    }

    pub fn tangent_line_circle(
        &mut self,
        line: LineId2,
        circle: CircleId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::tangent_line_circle(line, circle))
    }

    pub fn tangent_circle_circle(
        &mut self,
        a: CircleId2,
        b: CircleId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::tangent_circle_circle(a, b))
    }

    pub fn equal_length(&mut self, a: LineId2, b: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::equal_length(a, b))
    }

    pub fn equal_radius(&mut self, a: CircleId2, b: CircleId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::equal_radius(a, b))
    }

    pub fn midpoint(&mut self, point: PointId2, line: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::midpoint(point, line))
    }

    pub fn symmetric(
        &mut self,
        a: PointId2,
        b: PointId2,
        line: LineId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::symmetric(a, b, line))
    }

    fn validate(&self) -> Result<(), ConstraintError> {
        for point in &self.points {
            ConstraintError::check_finite("point x", point.x)?;
            ConstraintError::check_finite("point y", point.y)?;
        }
        for circle in &self.circles {
            ConstraintError::check_finite("circle centre x", circle.cx)?;
            ConstraintError::check_finite("circle centre y", circle.cy)?;
            ConstraintError::check_radius(circle.r)?;
        }
        for line in &self.lines {
            self.point(line.a)?;
            self.point(line.b)?;
        }
        for constraint in &self.constraints {
            self.validate_constraint(constraint)?;
        }
        Ok(())
    }

    fn validate_constraint(&self, constraint: &SketchConstraint2) -> Result<(), ConstraintError> {
        match constraint {
            SketchConstraint2::FixedPoint2 { point, target } => {
                self.point(*point)?;
                ConstraintError::check_finite("target x", target.x)?;
                ConstraintError::check_finite("target y", target.y)?;
            }
            SketchConstraint2::Coincident2 { a, b } => {
                self.point(*a)?;
                self.point(*b)?;
            }
            SketchConstraint2::Distance2 { a, b, distance } => {
                self.point(*a)?;
                self.point(*b)?;
                ConstraintError::check_length(*distance)?;
            }
            SketchConstraint2::Horizontal { line } => {
                self.line(*line)?;
            }
            SketchConstraint2::Vertical { line } => {
                self.line(*line)?;
            }
            SketchConstraint2::Parallel2 { a, b }
            | SketchConstraint2::Perpendicular2 { a, b }
            | SketchConstraint2::EqualLength2 { a, b } => {
                self.line(*a)?;
                self.line(*b)?;
            }
            SketchConstraint2::Angle2 { a, b, angle } => {
                self.line(*a)?;
                self.line(*b)?;
                ConstraintError::check_angle(*angle)?;
            }
            SketchConstraint2::PointOnLine2 { point, line } => {
                self.point(*point)?;
                self.line(*line)?;
            }
            SketchConstraint2::PointOnCircle2 { point, circle } => {
                self.point(*point)?;
                self.circle(*circle)?;
            }
            SketchConstraint2::TangentLineCircle2 { line, circle } => {
                self.line(*line)?;
                self.circle(*circle)?;
            }
            SketchConstraint2::TangentCircleCircle2 { a, b } => {
                self.circle(*a)?;
                self.circle(*b)?;
            }
            SketchConstraint2::EqualRadius2 { a, b } => {
                self.circle(*a)?;
                self.circle(*b)?;
            }
            SketchConstraint2::Midpoint2 { point, line } => {
                self.point(*point)?;
                self.line(*line)?;
            }
            SketchConstraint2::Symmetric2 { a, b, line } => {
                self.point(*a)?;
                self.point(*b)?;
                self.line(*line)?;
            }
        }
        Ok(())
    }

    fn state(&self) -> Vec<f64> {
        let mut state = Vec::with_capacity(2 * self.points.len() + 3 * self.circles.len());
        for point in &self.points {
            state.push(point.x);
            state.push(point.y);
        }
        for circle in &self.circles {
            state.push(circle.cx);
            state.push(circle.cy);
            state.push(circle.r);
        }
        state
    }

    fn load_state(&mut self, state: &[f64]) {
        for (id, point) in self.points.iter_mut().enumerate() {
            point.x = state[2 * id];
            point.y = state[2 * id + 1];
        }
        let base = 2 * self.points.len();
        for (id, circle) in self.circles.iter_mut().enumerate() {
            circle.cx = state[base + 3 * id];
            circle.cy = state[base + 3 * id + 1];
            circle.r = state[base + 3 * id + 2];
        }
    }

    fn evaluate_state(&self, state: &[f64]) -> ResidualRows {
        let mut rows = RowBuilder {
            system: self,
            state,
            residuals: Vec::new(),
            jacobian: Vec::new(),
            owners: Vec::new(),
        };
        for (owner, constraint) in self.constraints.iter().enumerate() {
            rows.constraint(owner, constraint);
        }
        let jacobian = if rows.jacobian.is_empty() {
            DenseMatrix::zeros(0, state.len())
        } else {
            DenseMatrix::from_rows(&rows.jacobian)
        };
        ResidualRows {
            residuals: rows.residuals,
            jacobian,
            owners: rows.owners,
        }
    }

    fn constraint_indices(&self, rows: &[usize], owners: &[usize]) -> Vec<usize> {
        let mut indices: Vec<usize> = rows
            .iter()
            .filter_map(|row| owners.get(*row).copied())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() && !self.constraints.is_empty() {
            indices.extend(0..self.constraints.len());
        }
        indices
    }

    fn constraint_entities_and_eqs(
        &self,
        constraint: &SketchConstraint2,
    ) -> (BTreeSet<usize>, usize, bool) {
        let p_count = self.points.len();
        let mut entities = BTreeSet::new();
        let add_line = |line_id: LineId2, set: &mut BTreeSet<usize>| {
            let line = self.lines[line_id];
            set.insert(line.a);
            set.insert(line.b);
        };
        let (eq_count, is_ground) = match constraint {
            SketchConstraint2::FixedPoint2 { point, .. } => {
                entities.insert(*point);
                (2, true)
            }
            SketchConstraint2::Coincident2 { a, b } => {
                entities.insert(*a);
                entities.insert(*b);
                (2, false)
            }
            SketchConstraint2::Distance2 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (1, false)
            }
            SketchConstraint2::Horizontal { line } | SketchConstraint2::Vertical { line } => {
                add_line(*line, &mut entities);
                (1, false)
            }
            SketchConstraint2::Parallel2 { a, b }
            | SketchConstraint2::Perpendicular2 { a, b }
            | SketchConstraint2::Angle2 { a, b, .. }
            | SketchConstraint2::EqualLength2 { a, b } => {
                add_line(*a, &mut entities);
                add_line(*b, &mut entities);
                (1, false)
            }
            SketchConstraint2::PointOnLine2 { point, line } => {
                entities.insert(*point);
                add_line(*line, &mut entities);
                (1, false)
            }
            SketchConstraint2::PointOnCircle2 { point, circle } => {
                entities.insert(*point);
                entities.insert(p_count + *circle);
                (1, false)
            }
            SketchConstraint2::TangentLineCircle2 { line, circle } => {
                add_line(*line, &mut entities);
                entities.insert(p_count + *circle);
                (1, false)
            }
            SketchConstraint2::TangentCircleCircle2 { a, b }
            | SketchConstraint2::EqualRadius2 { a, b } => {
                entities.insert(p_count + *a);
                entities.insert(p_count + *b);
                (1, false)
            }
            SketchConstraint2::Midpoint2 { point, line } => {
                entities.insert(*point);
                add_line(*line, &mut entities);
                (2, false)
            }
            SketchConstraint2::Symmetric2 { a, b, line } => {
                entities.insert(*a);
                entities.insert(*b);
                add_line(*line, &mut entities);
                (2, false)
            }
        };
        (entities, eq_count, is_ground)
    }

    fn bipartite_graph(&self) -> decomp::BipartiteGraph {
        let mut entity_dofs = vec![2; self.points.len()];
        entity_dofs.resize(self.points.len() + self.circles.len(), 3);
        let constraints = self
            .constraints
            .iter()
            .map(|c| {
                let (entities, eq_count, is_ground) = self.constraint_entities_and_eqs(c);
                decomp::ConstraintEdge {
                    entities,
                    eq_count,
                    is_ground,
                }
            })
            .collect();
        decomp::BipartiteGraph {
            entity_dofs,
            constraints,
            rigidity_dof: 3,
        }
    }

    fn extract_subsystem(
        &self,
        values: &[f64],
        constraint_indices: &[usize],
    ) -> (
        SketchSystem2,
        BTreeMap<usize, usize>,
        BTreeMap<usize, usize>,
    ) {
        let mut point_set = BTreeSet::new();
        let mut circle_set = BTreeSet::new();
        let mut line_set = BTreeSet::new();

        for &c_idx in constraint_indices {
            match &self.constraints[c_idx] {
                SketchConstraint2::FixedPoint2 { point, .. } => {
                    point_set.insert(*point);
                }
                SketchConstraint2::Coincident2 { a, b }
                | SketchConstraint2::Distance2 { a, b, .. } => {
                    point_set.insert(*a);
                    point_set.insert(*b);
                }
                SketchConstraint2::Horizontal { line } | SketchConstraint2::Vertical { line } => {
                    line_set.insert(*line);
                }
                SketchConstraint2::Parallel2 { a, b }
                | SketchConstraint2::Perpendicular2 { a, b }
                | SketchConstraint2::Angle2 { a, b, .. }
                | SketchConstraint2::EqualLength2 { a, b } => {
                    line_set.insert(*a);
                    line_set.insert(*b);
                }
                SketchConstraint2::PointOnLine2 { point, line }
                | SketchConstraint2::Midpoint2 { point, line } => {
                    point_set.insert(*point);
                    line_set.insert(*line);
                }
                SketchConstraint2::PointOnCircle2 { point, circle } => {
                    point_set.insert(*point);
                    circle_set.insert(*circle);
                }
                SketchConstraint2::TangentLineCircle2 { line, circle } => {
                    line_set.insert(*line);
                    circle_set.insert(*circle);
                }
                SketchConstraint2::TangentCircleCircle2 { a, b }
                | SketchConstraint2::EqualRadius2 { a, b } => {
                    circle_set.insert(*a);
                    circle_set.insert(*b);
                }
                SketchConstraint2::Symmetric2 { a, b, line } => {
                    point_set.insert(*a);
                    point_set.insert(*b);
                    line_set.insert(*line);
                }
            }
        }
        for &l_id in &line_set {
            let line = self.lines[l_id];
            point_set.insert(line.a);
            point_set.insert(line.b);
        }

        let mut sub = SketchSystem2::new();
        let mut p_map = BTreeMap::new();
        for p in point_set {
            let new_id = sub.points.len();
            sub.points
                .push(Point2::new(values[2 * p], values[2 * p + 1]));
            p_map.insert(p, new_id);
        }
        let base = 2 * self.points.len();
        let mut c_map = BTreeMap::new();
        for c in circle_set {
            let new_id = sub.circles.len();
            sub.circles.push(Circle2::new(
                values[base + 3 * c],
                values[base + 3 * c + 1],
                values[base + 3 * c + 2],
            ));
            c_map.insert(c, new_id);
        }
        let mut l_map = BTreeMap::new();
        for l in line_set {
            let line = self.lines[l];
            let new_id = sub.lines.len();
            sub.lines.push(Line2 {
                a: p_map[&line.a],
                b: p_map[&line.b],
            });
            l_map.insert(l, new_id);
        }

        for &c_idx in constraint_indices {
            let remapped = match self.constraints[c_idx].clone() {
                SketchConstraint2::FixedPoint2 { point, target } => {
                    SketchConstraint2::FixedPoint2 {
                        point: p_map[&point],
                        target,
                    }
                }
                SketchConstraint2::Coincident2 { a, b } => SketchConstraint2::Coincident2 {
                    a: p_map[&a],
                    b: p_map[&b],
                },
                SketchConstraint2::Distance2 { a, b, distance } => SketchConstraint2::Distance2 {
                    a: p_map[&a],
                    b: p_map[&b],
                    distance,
                },
                SketchConstraint2::Horizontal { line } => {
                    SketchConstraint2::Horizontal { line: l_map[&line] }
                }
                SketchConstraint2::Vertical { line } => {
                    SketchConstraint2::Vertical { line: l_map[&line] }
                }
                SketchConstraint2::Parallel2 { a, b } => SketchConstraint2::Parallel2 {
                    a: l_map[&a],
                    b: l_map[&b],
                },
                SketchConstraint2::Perpendicular2 { a, b } => SketchConstraint2::Perpendicular2 {
                    a: l_map[&a],
                    b: l_map[&b],
                },
                SketchConstraint2::Angle2 { a, b, angle } => SketchConstraint2::Angle2 {
                    a: l_map[&a],
                    b: l_map[&b],
                    angle,
                },
                SketchConstraint2::PointOnLine2 { point, line } => {
                    SketchConstraint2::PointOnLine2 {
                        point: p_map[&point],
                        line: l_map[&line],
                    }
                }
                SketchConstraint2::PointOnCircle2 { point, circle } => {
                    SketchConstraint2::PointOnCircle2 {
                        point: p_map[&point],
                        circle: c_map[&circle],
                    }
                }
                SketchConstraint2::TangentLineCircle2 { line, circle } => {
                    SketchConstraint2::TangentLineCircle2 {
                        line: l_map[&line],
                        circle: c_map[&circle],
                    }
                }
                SketchConstraint2::TangentCircleCircle2 { a, b } => {
                    SketchConstraint2::TangentCircleCircle2 {
                        a: c_map[&a],
                        b: c_map[&b],
                    }
                }
                SketchConstraint2::EqualLength2 { a, b } => SketchConstraint2::EqualLength2 {
                    a: l_map[&a],
                    b: l_map[&b],
                },
                SketchConstraint2::EqualRadius2 { a, b } => SketchConstraint2::EqualRadius2 {
                    a: c_map[&a],
                    b: c_map[&b],
                },
                SketchConstraint2::Midpoint2 { point, line } => SketchConstraint2::Midpoint2 {
                    point: p_map[&point],
                    line: l_map[&line],
                },
                SketchConstraint2::Symmetric2 { a, b, line } => SketchConstraint2::Symmetric2 {
                    a: p_map[&a],
                    b: p_map[&b],
                    line: l_map[&line],
                },
            };
            sub.constraints.push(remapped);
        }

        (sub, p_map, c_map)
    }

    fn solve_decomposed_state(&self, values: &mut [f64], options: &SolveOptions) {
        let entity_count = self.points.len() + self.circles.len();
        if entity_count < 8 && self.constraints.len() < 8 {
            return;
        }
        let graph = self.bipartite_graph();
        let components = graph.connected_components();
        let p_count = self.points.len();
        let step_options = SolveOptions {
            tolerance: options.tolerance,
            max_iterations: options.max_iterations.min(40),
        };

        for (comp_entities, comp_constraints) in components {
            if comp_constraints.is_empty() {
                continue;
            }
            let plan = graph.build_solve_plan(&comp_entities, &comp_constraints);
            let mut solved = BTreeSet::new();

            for step in plan {
                let (active, anchor_first) = match step {
                    decomp::PlanStep::Cluster {
                        entities,
                        anchor_first,
                    } => (entities, anchor_first),
                    decomp::PlanStep::Frontier { entities } => (entities, false),
                };
                let active_set: BTreeSet<usize> = active.iter().copied().collect();
                let mut sub_constraints = Vec::new();
                for &c_idx in &comp_constraints {
                    let edge = &graph.constraints[c_idx];
                    if edge.entities.iter().any(|e| active_set.contains(e))
                        && edge
                            .entities
                            .iter()
                            .all(|e| active_set.contains(e) || solved.contains(e))
                    {
                        sub_constraints.push(c_idx);
                    }
                }
                if sub_constraints.is_empty() {
                    for &e in &active {
                        solved.insert(e);
                    }
                    continue;
                }

                let (sub, p_map, c_map) = self.extract_subsystem(values, &sub_constraints);
                let mut fixed_cols = BTreeSet::new();
                let anchor_node = if anchor_first {
                    active.first().copied()
                } else {
                    None
                };

                for (&orig_p, &sub_p) in &p_map {
                    if !active_set.contains(&orig_p) || anchor_node == Some(orig_p) {
                        fixed_cols.insert(2 * sub_p);
                        fixed_cols.insert(2 * sub_p + 1);
                    }
                }
                let sub_base = 2 * sub.points.len();
                for (&orig_c, &sub_c) in &c_map {
                    if !active_set.contains(&(p_count + orig_c))
                        || anchor_node == Some(p_count + orig_c)
                    {
                        fixed_cols.insert(sub_base + 3 * sub_c);
                        fixed_cols.insert(sub_base + 3 * sub_c + 1);
                        fixed_cols.insert(sub_base + 3 * sub_c + 2);
                    }
                }

                let mut sub_state = SketchState {
                    values: sub.state(),
                    point_count: sub.points.len(),
                };
                solve(&mut sub_state, step_options, |st| {
                    let mut eval = sub.evaluate_state(&st.values);
                    for row in 0..eval.jacobian.rows() {
                        for &col in &fixed_cols {
                            if col < eval.jacobian.cols() {
                                eval.jacobian.set(row, col, 0.0);
                            }
                        }
                    }
                    (eval.residuals, eval.jacobian)
                });

                for (&orig_p, &sub_p) in &p_map {
                    if active_set.contains(&orig_p) {
                        values[2 * orig_p] = sub_state.values[2 * sub_p];
                        values[2 * orig_p + 1] = sub_state.values[2 * sub_p + 1];
                    }
                }
                let full_base = 2 * self.points.len();
                for (&orig_c, &sub_c) in &c_map {
                    if active_set.contains(&(p_count + orig_c)) {
                        values[full_base + 3 * orig_c] = sub_state.values[sub_base + 3 * sub_c];
                        values[full_base + 3 * orig_c + 1] =
                            sub_state.values[sub_base + 3 * sub_c + 1];
                        values[full_base + 3 * orig_c + 2] =
                            sub_state.values[sub_base + 3 * sub_c + 2];
                    }
                }
                for &e in &active {
                    solved.insert(e);
                }
            }
        }
    }

    pub(crate) fn minimal_conflicting_subset(
        &self,
        initial_values: &[f64],
        options: &SolveOptions,
        fallback_rows: &[usize],
        owners: &[usize],
    ) -> Vec<usize> {
        let tolerance = rank_threshold(options.tolerance);
        let graph = self.bipartite_graph();
        let components = graph.connected_components();

        let mut is_consistent = |subset: &[usize]| -> bool {
            if subset.is_empty() {
                return true;
            }
            let (mut sub, _, _) = self.extract_subsystem(initial_values, subset);
            let mut sub_values = sub.state();
            sub.solve_decomposed_state(&mut sub_values, options);
            let mut sub_state = SketchState {
                values: sub_values,
                point_count: sub.points.len(),
            };
            solve(&mut sub_state, *options, |st| {
                let eval = sub.evaluate_state(&st.values);
                (eval.residuals, eval.jacobian)
            });
            sub.load_state(&sub_state.values);
            let eval = sub.evaluate_state(&sub_state.values);
            norm(&eval.residuals) <= tolerance
        };

        for (_, comp_constraints) in components {
            if comp_constraints.is_empty() {
                continue;
            }
            if !is_consistent(&comp_constraints) {
                let mcs = decomp::quick_xplain(&[], &comp_constraints, &mut is_consistent);
                if !mcs.is_empty() {
                    return mcs;
                }
            }
        }

        self.constraint_indices(fallback_rows, owners)
    }

    /// Solve the sketch and leave the points and circles at the solution.
    pub fn solve(&mut self, options: &SolveOptions) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        let initial_values = self.state();
        let mut values = initial_values.clone();
        self.solve_decomposed_state(&mut values, options);

        let mut state = SketchState {
            values,
            point_count: self.points.len(),
        };
        let mut report = {
            let system = &*self;
            solve(&mut state, *options, |state| {
                let evaluation = system.evaluate_state(&state.values);
                (evaluation.residuals, evaluation.jacobian)
            })
        };
        self.load_state(&state.values);

        let evaluation = self.evaluate_state(&state.values);
        let tolerance = rank_threshold(options.tolerance);
        let independence = RowIndependence::of(&evaluation.jacobian, tolerance);
        let residual = norm(&evaluation.residuals);
        let dof = evaluation.jacobian.cols().saturating_sub(independence.rank);
        let status = if residual > tolerance {
            let rows = if independence.dependent.is_empty() {
                evaluation
                    .residuals
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.abs() > tolerance)
                    .map(|(row, _)| row)
                    .collect::<Vec<_>>()
            } else {
                independence.dependent.clone()
            };
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints: self.minimal_conflicting_subset(
                    &initial_values,
                    options,
                    &rows,
                    &evaluation.owners,
                ),
            }
        } else if dof > 0 {
            ConstraintStatus::UnderConstrained { dof }
        } else if !independence.dependent.is_empty() {
            ConstraintStatus::OverConstrained {
                redundant_constraints: self
                    .constraint_indices(&independence.dependent, &evaluation.owners),
            }
        } else {
            ConstraintStatus::WellConstrained
        };

        report.residual = residual;
        report.dof = dof;
        report.rank = independence.rank;
        report.status = status;
        Ok(report)
    }

    /// Drag `point` toward `target` using multi-step trust-radius continuation to avoid branch-flipping.
    pub fn drag_solve(
        &mut self,
        point: PointId2,
        target: Point2,
        options: &SolveOptions,
    ) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        self.point(point)?;
        ConstraintError::check_finite("target x", target.x)?;
        ConstraintError::check_finite("target y", target.y)?;

        let initial_values = self.state();
        let mut state = SketchState {
            values: initial_values.clone(),
            point_count: self.points.len(),
        };
        let system = &*self;
        let mut report = drag_solve_tracked(
            &mut state,
            &[2 * point, 2 * point + 1],
            &[target.x, target.y],
            *options,
            |s, idx| s.values[idx],
            |state| {
                let evaluation = system.evaluate_state(&state.values);
                (evaluation.residuals, evaluation.jacobian)
            },
        );
        self.load_state(&state.values);

        let evaluation = self.evaluate_state(&state.values);
        let tolerance = rank_threshold(options.tolerance);
        let independence = RowIndependence::of(&evaluation.jacobian, tolerance);
        let residual = norm(&evaluation.residuals);
        let dof = evaluation.jacobian.cols().saturating_sub(independence.rank);
        report.residual = residual;
        report.dof = dof;
        report.rank = independence.rank;
        report.status = if residual > tolerance {
            let rows = if independence.dependent.is_empty() {
                evaluation
                    .residuals
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.abs() > tolerance)
                    .map(|(row, _)| row)
                    .collect::<Vec<_>>()
            } else {
                independence.dependent.clone()
            };
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints: self.minimal_conflicting_subset(
                    &initial_values,
                    options,
                    &rows,
                    &evaluation.owners,
                ),
            }
        } else if dof > 0 {
            ConstraintStatus::UnderConstrained { dof }
        } else if !independence.dependent.is_empty() {
            ConstraintStatus::OverConstrained {
                redundant_constraints: self
                    .constraint_indices(&independence.dependent, &evaluation.owners),
            }
        } else {
            ConstraintStatus::WellConstrained
        };
        Ok(report)
    }
}

/// The residuals, their Jacobian, and the constraint that produced each row.
struct ResidualRows {
    residuals: Vec<f64>,
    jacobian: DenseMatrix,
    owners: Vec<usize>,
}

/// Builds one row per scalar equation while the geometry is still in a flat state vector.
struct RowBuilder<'a> {
    system: &'a SketchSystem2,
    state: &'a [f64],
    residuals: Vec<f64>,
    jacobian: Vec<Vec<f64>>,
    owners: Vec<usize>,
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

    fn constraint(&mut self, owner: usize, constraint: &SketchConstraint2) {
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

/// A handle to a rigid body in an [`AssemblySystem3`].
pub type BodyId3 = usize;
/// Another name for [`BodyId3`].
pub type RigidBodyId3 = BodyId3;
/// Another name for [`BodyId3`].
pub type AssemblyBodyId3 = BodyId3;

/// A rigid body frame: a world origin and an SO(3) rotation vector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigidBody3 {
    pub origin: Point3,
    /// Axis-angle rotation vector in world coordinates.
    pub rotation: [f64; 3],
}

impl RigidBody3 {
    pub const fn new(origin: Point3, rotation: [f64; 3]) -> Self {
        Self { origin, rotation }
    }

    pub fn rotation_matrix(self) -> [[f64; 3]; 3] {
        rotation_increment(Vector3::new(
            self.rotation[0],
            self.rotation[1],
            self.rotation[2],
        ))
    }
}

/// One of the eight spatial assembly relations.
#[derive(Clone, Debug, PartialEq)]
pub enum AssemblyConstraint3 {
    FixedBody3 {
        body: BodyId3,
        target_origin: Point3,
        target_rotation: [f64; 3],
    },
    CoincidentPoint3 {
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
    },
    Coaxial3 {
        a: BodyId3,
        point_a: Point3,
        axis_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        axis_b: Vector3,
    },
    Coplanar3 {
        a: BodyId3,
        point_a: Point3,
        normal_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        normal_b: Vector3,
        offset: f64,
        aligned: Option<bool>,
    },
    Distance3 {
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
        distance: f64,
    },
    Angle3 {
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
        angle: f64,
    },
    ParallelAxis3 {
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    },
    PerpendicularAxis3 {
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    },
}

/// Another name for [`AssemblyConstraint3`].
pub type Constraint3 = AssemblyConstraint3;
pub type AssemblyConstraint3Kind = AssemblyConstraint3;

impl AssemblyConstraint3 {
    pub fn fixed_body(body: BodyId3, target_origin: Point3, target_rotation: [f64; 3]) -> Self {
        Self::FixedBody3 {
            body,
            target_origin,
            target_rotation,
        }
    }

    pub fn coincident_point(a: BodyId3, local_a: Point3, b: BodyId3, local_b: Point3) -> Self {
        Self::CoincidentPoint3 {
            a,
            local_a,
            b,
            local_b,
        }
    }

    pub fn coaxial(
        a: BodyId3,
        point_a: Point3,
        axis_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        axis_b: Vector3,
    ) -> Self {
        Self::Coaxial3 {
            a,
            point_a,
            axis_a,
            b,
            point_b,
            axis_b,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn coplanar(
        a: BodyId3,
        point_a: Point3,
        normal_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        normal_b: Vector3,
        offset: f64,
        aligned: Option<bool>,
    ) -> Self {
        Self::Coplanar3 {
            a,
            point_a,
            normal_a,
            b,
            point_b,
            normal_b,
            offset,
            aligned,
        }
    }

    pub fn distance(
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
        distance: f64,
    ) -> Self {
        Self::Distance3 {
            a,
            local_a,
            b,
            local_b,
            distance,
        }
    }

    pub fn angle(
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
        angle: f64,
    ) -> Self {
        Self::Angle3 {
            a,
            direction_a,
            b,
            direction_b,
            angle,
        }
    }

    pub fn parallel_axis(
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Self {
        Self::ParallelAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        }
    }

    pub fn perpendicular_axis(
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Self {
        Self::PerpendicularAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        }
    }
}

/// A set of rigid body frames and the spatial constraints between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssemblySystem3 {
    pub bodies: Vec<RigidBody3>,
    pub constraints: Vec<AssemblyConstraint3>,
}

impl AssemblySystem3 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_body(
        &mut self,
        origin: Point3,
        rotation: [f64; 3],
    ) -> Result<BodyId3, ConstraintError> {
        ConstraintError::check_point3("body origin", origin)?;
        for value in rotation {
            ConstraintError::check_finite("body rotation", value)?;
        }
        let id = self.bodies.len();
        self.bodies.push(RigidBody3::new(origin, rotation));
        Ok(id)
    }

    pub fn add_rigid_body(
        &mut self,
        origin: Point3,
        rotation: [f64; 3],
    ) -> Result<BodyId3, ConstraintError> {
        self.add_body(origin, rotation)
    }

    pub fn add_body_value(&mut self, body: RigidBody3) -> Result<BodyId3, ConstraintError> {
        self.add_body(body.origin, body.rotation)
    }

    pub fn body(&self, id: BodyId3) -> Result<RigidBody3, ConstraintError> {
        let body = *self
            .bodies
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        ConstraintError::check_point3("body origin", body.origin)?;
        for value in body.rotation {
            ConstraintError::check_finite("body rotation", value)?;
        }
        Ok(body)
    }

    pub fn set_body(&mut self, id: BodyId3, body: RigidBody3) -> Result<(), ConstraintError> {
        self.body(id)?;
        ConstraintError::check_point3("body origin", body.origin)?;
        for value in body.rotation {
            ConstraintError::check_finite("body rotation", value)?;
        }
        self.bodies[id] = body;
        Ok(())
    }

    pub fn bodies(&self) -> &[RigidBody3] {
        &self.bodies
    }

    pub fn add_constraint(
        &mut self,
        constraint: AssemblyConstraint3,
    ) -> Result<usize, ConstraintError> {
        self.validate_constraint(&constraint)?;
        let index = self.constraints.len();
        self.constraints.push(constraint);
        Ok(index)
    }

    pub fn constrain(&mut self, constraint: AssemblyConstraint3) -> Result<usize, ConstraintError> {
        self.add_constraint(constraint)
    }

    pub fn constraints(&self) -> &[AssemblyConstraint3] {
        &self.constraints
    }

    pub fn clear_constraints(&mut self) {
        self.constraints.clear();
    }

    pub fn fixed_body(
        &mut self,
        body: BodyId3,
        target_origin: Point3,
        target_rotation: [f64; 3],
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::fixed_body(
            body,
            target_origin,
            target_rotation,
        ))
    }

    pub fn coincident_point(
        &mut self,
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::coincident_point(
            a, local_a, b, local_b,
        ))
    }

    pub fn coaxial(
        &mut self,
        a: BodyId3,
        point_a: Point3,
        axis_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        axis_b: Vector3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::coaxial(
            a, point_a, axis_a, b, point_b, axis_b,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn coplanar(
        &mut self,
        a: BodyId3,
        point_a: Point3,
        normal_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        normal_b: Vector3,
        offset: f64,
        aligned: Option<bool>,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::coplanar(
            a, point_a, normal_a, b, point_b, normal_b, offset, aligned,
        ))
    }

    pub fn distance(
        &mut self,
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
        distance: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::distance(
            a, local_a, b, local_b, distance,
        ))
    }

    pub fn angle(
        &mut self,
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
        angle: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::angle(
            a,
            direction_a,
            b,
            direction_b,
            angle,
        ))
    }

    pub fn parallel_axis(
        &mut self,
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::parallel_axis(
            a,
            direction_a,
            b,
            direction_b,
        ))
    }

    pub fn perpendicular_axis(
        &mut self,
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::perpendicular_axis(
            a,
            direction_a,
            b,
            direction_b,
        ))
    }

    fn check_direction(value: Vector3, what: &'static str) -> Result<(), ConstraintError> {
        ConstraintError::check_finite(what, value.x)?;
        ConstraintError::check_finite(what, value.y)?;
        ConstraintError::check_finite(what, value.z)?;
        let length = value.length();
        if length <= 0.0 || !length.is_finite() {
            return Err(ConstraintError::InvalidLength { value: length });
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), ConstraintError> {
        for body in &self.bodies {
            ConstraintError::check_point3("body origin", body.origin)?;
            for value in body.rotation {
                ConstraintError::check_finite("body rotation", value)?;
            }
        }
        for constraint in &self.constraints {
            self.validate_constraint(constraint)?;
        }
        Ok(())
    }

    fn validate_constraint(&self, constraint: &AssemblyConstraint3) -> Result<(), ConstraintError> {
        match constraint {
            AssemblyConstraint3::FixedBody3 {
                body,
                target_origin,
                target_rotation,
            } => {
                self.body(*body)?;
                ConstraintError::check_point3("target origin", *target_origin)?;
                for value in target_rotation {
                    ConstraintError::check_finite("target rotation", *value)?;
                }
            }
            AssemblyConstraint3::CoincidentPoint3 {
                a,
                local_a,
                b,
                local_b,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *local_a)?;
                ConstraintError::check_point3("local point", *local_b)?;
            }
            AssemblyConstraint3::Coaxial3 {
                a,
                point_a,
                axis_a,
                b,
                point_b,
                axis_b,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *point_a)?;
                ConstraintError::check_point3("local point", *point_b)?;
                Self::check_direction(*axis_a, "axis")?;
                Self::check_direction(*axis_b, "axis")?;
            }
            AssemblyConstraint3::Coplanar3 {
                a,
                point_a,
                normal_a,
                b,
                point_b,
                normal_b,
                offset,
                ..
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *point_a)?;
                ConstraintError::check_point3("local point", *point_b)?;
                Self::check_direction(*normal_a, "normal")?;
                Self::check_direction(*normal_b, "normal")?;
                ConstraintError::check_finite("plane offset", *offset)?;
            }
            AssemblyConstraint3::Distance3 {
                a,
                local_a,
                b,
                local_b,
                distance,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *local_a)?;
                ConstraintError::check_point3("local point", *local_b)?;
                ConstraintError::check_length(*distance)?;
            }
            AssemblyConstraint3::Angle3 {
                a,
                direction_a,
                b,
                direction_b,
                angle,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                Self::check_direction(*direction_a, "direction")?;
                Self::check_direction(*direction_b, "direction")?;
                ConstraintError::check_angle(*angle)?;
            }
            AssemblyConstraint3::ParallelAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            }
            | AssemblyConstraint3::PerpendicularAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                Self::check_direction(*direction_a, "direction")?;
                Self::check_direction(*direction_b, "direction")?;
            }
        }
        Ok(())
    }

    pub(crate) fn state(&self) -> Vec<f64> {
        let mut values = Vec::with_capacity(6 * self.bodies.len());
        for body in &self.bodies {
            values.extend_from_slice(&[
                body.origin.x,
                body.origin.y,
                body.origin.z,
                body.rotation[0],
                body.rotation[1],
                body.rotation[2],
            ]);
        }
        values
    }

    fn load_state(&mut self, state: &AssemblyState) {
        for (id, body) in self.bodies.iter_mut().enumerate() {
            let base = 6 * id;
            body.origin = Point3::new(
                state.values[base],
                state.values[base + 1],
                state.values[base + 2],
            );
            body.rotation = [
                state.values[base + 3],
                state.values[base + 4],
                state.values[base + 5],
            ];
        }
    }

    pub(crate) fn evaluate_state(&self, state: &AssemblyState) -> AssemblyRowsResult {
        let mut rows = AssemblyRowBuilder {
            state,
            residuals: Vec::new(),
            jacobian: Vec::new(),
            owners: Vec::new(),
        };
        for (owner, constraint) in self.constraints.iter().enumerate() {
            rows.constraint(owner, constraint);
        }
        let columns = state.values.len();
        let jacobian = if rows.jacobian.is_empty() {
            DenseMatrix::zeros(0, columns)
        } else {
            DenseMatrix::from_rows(&rows.jacobian)
        };
        AssemblyRowsResult {
            residuals: rows.residuals,
            jacobian,
            owners: rows.owners,
        }
    }

    pub(crate) fn constraint_indices(&self, rows: &[usize], owners: &[usize]) -> Vec<usize> {
        let mut indices: Vec<usize> = rows
            .iter()
            .filter_map(|row| owners.get(*row).copied())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() && !self.constraints.is_empty() {
            indices.extend(0..self.constraints.len());
        }
        indices
    }

    fn constraint_entities_and_eqs(
        &self,
        constraint: &AssemblyConstraint3,
    ) -> (BTreeSet<usize>, usize, bool) {
        let mut entities = BTreeSet::new();
        let (eq_count, is_ground) = match constraint {
            AssemblyConstraint3::FixedBody3 { body, .. } => {
                entities.insert(*body);
                (6, true)
            }
            AssemblyConstraint3::CoincidentPoint3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (3, false)
            }
            AssemblyConstraint3::Coaxial3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (4, false)
            }
            AssemblyConstraint3::Coplanar3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (3, false)
            }
            AssemblyConstraint3::Distance3 { a, b, .. }
            | AssemblyConstraint3::Angle3 { a, b, .. }
            | AssemblyConstraint3::PerpendicularAxis3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (1, false)
            }
            AssemblyConstraint3::ParallelAxis3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (2, false)
            }
        };
        (entities, eq_count, is_ground)
    }

    fn bipartite_graph(&self) -> decomp::BipartiteGraph {
        let entity_dofs = vec![6; self.bodies.len()];
        let constraints = self
            .constraints
            .iter()
            .map(|c| {
                let (entities, eq_count, is_ground) = self.constraint_entities_and_eqs(c);
                decomp::ConstraintEdge {
                    entities,
                    eq_count,
                    is_ground,
                }
            })
            .collect();
        decomp::BipartiteGraph {
            entity_dofs,
            constraints,
            rigidity_dof: 6,
        }
    }

    fn extract_subsystem(
        &self,
        values: &[f64],
        constraint_indices: &[usize],
    ) -> (AssemblySystem3, BTreeMap<usize, usize>) {
        let mut body_set = BTreeSet::new();
        for &c_idx in constraint_indices {
            match &self.constraints[c_idx] {
                AssemblyConstraint3::FixedBody3 { body, .. } => {
                    body_set.insert(*body);
                }
                AssemblyConstraint3::CoincidentPoint3 { a, b, .. }
                | AssemblyConstraint3::Coaxial3 { a, b, .. }
                | AssemblyConstraint3::Coplanar3 { a, b, .. }
                | AssemblyConstraint3::Distance3 { a, b, .. }
                | AssemblyConstraint3::Angle3 { a, b, .. }
                | AssemblyConstraint3::ParallelAxis3 { a, b, .. }
                | AssemblyConstraint3::PerpendicularAxis3 { a, b, .. } => {
                    body_set.insert(*a);
                    body_set.insert(*b);
                }
            }
        }

        let mut sub = AssemblySystem3::new();
        let mut b_map = BTreeMap::new();
        for b in body_set {
            let new_id = sub.bodies.len();
            let base = 6 * b;
            sub.bodies.push(RigidBody3::new(
                Point3::new(values[base], values[base + 1], values[base + 2]),
                [values[base + 3], values[base + 4], values[base + 5]],
            ));
            b_map.insert(b, new_id);
        }

        for &c_idx in constraint_indices {
            let remapped = match self.constraints[c_idx].clone() {
                AssemblyConstraint3::FixedBody3 {
                    body,
                    target_origin,
                    target_rotation,
                } => AssemblyConstraint3::FixedBody3 {
                    body: b_map[&body],
                    target_origin,
                    target_rotation,
                },
                AssemblyConstraint3::CoincidentPoint3 {
                    a,
                    local_a,
                    b,
                    local_b,
                } => AssemblyConstraint3::CoincidentPoint3 {
                    a: b_map[&a],
                    local_a,
                    b: b_map[&b],
                    local_b,
                },
                AssemblyConstraint3::Coaxial3 {
                    a,
                    point_a,
                    axis_a,
                    b,
                    point_b,
                    axis_b,
                } => AssemblyConstraint3::Coaxial3 {
                    a: b_map[&a],
                    point_a,
                    axis_a,
                    b: b_map[&b],
                    point_b,
                    axis_b,
                },
                AssemblyConstraint3::Coplanar3 {
                    a,
                    point_a,
                    normal_a,
                    b,
                    point_b,
                    normal_b,
                    offset,
                    aligned,
                } => AssemblyConstraint3::Coplanar3 {
                    a: b_map[&a],
                    point_a,
                    normal_a,
                    b: b_map[&b],
                    point_b,
                    normal_b,
                    offset,
                    aligned,
                },
                AssemblyConstraint3::Distance3 {
                    a,
                    local_a,
                    b,
                    local_b,
                    distance,
                } => AssemblyConstraint3::Distance3 {
                    a: b_map[&a],
                    local_a,
                    b: b_map[&b],
                    local_b,
                    distance,
                },
                AssemblyConstraint3::Angle3 {
                    a,
                    direction_a,
                    b,
                    direction_b,
                    angle,
                } => AssemblyConstraint3::Angle3 {
                    a: b_map[&a],
                    direction_a,
                    b: b_map[&b],
                    direction_b,
                    angle,
                },
                AssemblyConstraint3::ParallelAxis3 {
                    a,
                    direction_a,
                    b,
                    direction_b,
                } => AssemblyConstraint3::ParallelAxis3 {
                    a: b_map[&a],
                    direction_a,
                    b: b_map[&b],
                    direction_b,
                },
                AssemblyConstraint3::PerpendicularAxis3 {
                    a,
                    direction_a,
                    b,
                    direction_b,
                } => AssemblyConstraint3::PerpendicularAxis3 {
                    a: b_map[&a],
                    direction_a,
                    b: b_map[&b],
                    direction_b,
                },
            };
            sub.constraints.push(remapped);
        }

        (sub, b_map)
    }

    fn solve_decomposed_state(&self, values: &mut [f64], options: &SolveOptions) {
        if self.bodies.len() < 8 && self.constraints.len() < 8 {
            return;
        }
        let graph = self.bipartite_graph();
        let components = graph.connected_components();
        let step_options = SolveOptions {
            tolerance: options.tolerance,
            max_iterations: options.max_iterations.min(40),
        };

        for (comp_entities, comp_constraints) in components {
            if comp_constraints.is_empty() {
                continue;
            }
            let plan = graph.build_solve_plan(&comp_entities, &comp_constraints);
            let mut solved = BTreeSet::new();

            for step in plan {
                let (active, anchor_first) = match step {
                    decomp::PlanStep::Cluster {
                        entities,
                        anchor_first,
                    } => (entities, anchor_first),
                    decomp::PlanStep::Frontier { entities } => (entities, false),
                };
                let active_set: BTreeSet<usize> = active.iter().copied().collect();
                let mut sub_constraints = Vec::new();
                for &c_idx in &comp_constraints {
                    let edge = &graph.constraints[c_idx];
                    if edge.entities.iter().any(|e| active_set.contains(e))
                        && edge
                            .entities
                            .iter()
                            .all(|e| active_set.contains(e) || solved.contains(e))
                    {
                        sub_constraints.push(c_idx);
                    }
                }
                if sub_constraints.is_empty() {
                    for &e in &active {
                        solved.insert(e);
                    }
                    continue;
                }

                let (sub, b_map) = self.extract_subsystem(values, &sub_constraints);
                let mut fixed_cols = BTreeSet::new();
                let anchor_node = if anchor_first {
                    active.first().copied()
                } else {
                    None
                };
                for (&orig_b, &sub_b) in &b_map {
                    if !active_set.contains(&orig_b) || anchor_node == Some(orig_b) {
                        for k in 0..6 {
                            fixed_cols.insert(6 * sub_b + k);
                        }
                    }
                }

                let mut sub_state = AssemblyState {
                    values: sub.state(),
                };
                solve(&mut sub_state, step_options, |st| {
                    let mut eval = sub.evaluate_state(st);
                    for row in 0..eval.jacobian.rows() {
                        for &col in &fixed_cols {
                            if col < eval.jacobian.cols() {
                                eval.jacobian.set(row, col, 0.0);
                            }
                        }
                    }
                    (eval.residuals, eval.jacobian)
                });

                for (&orig_b, &sub_b) in &b_map {
                    if active_set.contains(&orig_b) {
                        for k in 0..6 {
                            values[6 * orig_b + k] = sub_state.values[6 * sub_b + k];
                        }
                    }
                }
                for &e in &active {
                    solved.insert(e);
                }
            }
        }
    }

    pub(crate) fn minimal_conflicting_subset(
        &self,
        initial_values: &[f64],
        options: &SolveOptions,
        fallback_rows: &[usize],
        owners: &[usize],
    ) -> Vec<usize> {
        let tolerance = rank_threshold(options.tolerance);
        let graph = self.bipartite_graph();
        let components = graph.connected_components();

        let mut is_consistent = |subset: &[usize]| -> bool {
            if subset.is_empty() {
                return true;
            }
            let (mut sub, _) = self.extract_subsystem(initial_values, subset);
            let mut sub_values = sub.state();
            sub.solve_decomposed_state(&mut sub_values, options);
            let mut sub_state = AssemblyState { values: sub_values };
            solve(&mut sub_state, *options, |st| {
                let eval = sub.evaluate_state(st);
                (eval.residuals, eval.jacobian)
            });
            sub.load_state(&sub_state);
            let eval = sub.evaluate_state(&sub_state);
            norm(&eval.residuals) <= tolerance
        };

        for (_, comp_constraints) in components {
            if comp_constraints.is_empty() {
                continue;
            }
            if !is_consistent(&comp_constraints) {
                let mcs = decomp::quick_xplain(&[], &comp_constraints, &mut is_consistent);
                if !mcs.is_empty() {
                    return mcs;
                }
            }
        }

        self.constraint_indices(fallback_rows, owners)
    }

    /// Solve the assembly and leave the bodies at the solution.
    pub fn solve(&mut self, options: &SolveOptions) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        let initial_values = self.state();
        let mut values = initial_values.clone();
        self.solve_decomposed_state(&mut values, options);

        let mut state = AssemblyState { values };
        let mut report = {
            let system = &*self;
            solve(&mut state, *options, |state| {
                let evaluation = system.evaluate_state(state);
                (evaluation.residuals, evaluation.jacobian)
            })
        };
        self.load_state(&state);

        let evaluation = self.evaluate_state(&state);
        let tolerance = rank_threshold(options.tolerance);
        let independence = RowIndependence::of(&evaluation.jacobian, tolerance);
        let residual = norm(&evaluation.residuals);
        let dof = evaluation.jacobian.cols().saturating_sub(independence.rank);
        let status = if residual > tolerance {
            let rows = if independence.dependent.is_empty() {
                evaluation
                    .residuals
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.abs() > tolerance)
                    .map(|(row, _)| row)
                    .collect::<Vec<_>>()
            } else {
                independence.dependent.clone()
            };
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints: self.minimal_conflicting_subset(
                    &initial_values,
                    options,
                    &rows,
                    &evaluation.owners,
                ),
            }
        } else if dof > 0 {
            ConstraintStatus::UnderConstrained { dof }
        } else if !independence.dependent.is_empty() {
            ConstraintStatus::OverConstrained {
                redundant_constraints: self
                    .constraint_indices(&independence.dependent, &evaluation.owners),
            }
        } else {
            ConstraintStatus::WellConstrained
        };

        report.residual = residual;
        report.dof = dof;
        report.rank = independence.rank;
        report.status = status;
        Ok(report)
    }

    /// Drag `body`'s origin toward `target_origin` using multi-step trust-radius continuation.
    pub fn drag_solve(
        &mut self,
        body: BodyId3,
        target_origin: Point3,
        options: &SolveOptions,
    ) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        self.body(body)?;
        ConstraintError::check_point3("target_origin", target_origin)?;

        let initial_values = self.state();
        let mut state = AssemblyState {
            values: initial_values.clone(),
        };
        let base = 6 * body;
        let system = &*self;
        let mut report = drag_solve_tracked(
            &mut state,
            &[base, base + 1, base + 2],
            &[target_origin.x, target_origin.y, target_origin.z],
            *options,
            |s, idx| s.values[idx],
            |state| {
                let evaluation = system.evaluate_state(state);
                (evaluation.residuals, evaluation.jacobian)
            },
        );
        self.load_state(&state);

        let evaluation = self.evaluate_state(&state);
        let tolerance = rank_threshold(options.tolerance);
        let independence = RowIndependence::of(&evaluation.jacobian, tolerance);
        let residual = norm(&evaluation.residuals);
        let dof = evaluation.jacobian.cols().saturating_sub(independence.rank);
        report.residual = residual;
        report.dof = dof;
        report.rank = independence.rank;
        report.status = if residual > tolerance {
            let rows = if independence.dependent.is_empty() {
                evaluation
                    .residuals
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.abs() > tolerance)
                    .map(|(row, _)| row)
                    .collect::<Vec<_>>()
            } else {
                independence.dependent.clone()
            };
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints: self.minimal_conflicting_subset(
                    &initial_values,
                    options,
                    &rows,
                    &evaluation.owners,
                ),
            }
        } else if dof > 0 {
            ConstraintStatus::UnderConstrained { dof }
        } else if !independence.dependent.is_empty() {
            ConstraintStatus::OverConstrained {
                redundant_constraints: self
                    .constraint_indices(&independence.dependent, &evaluation.owners),
            }
        } else {
            ConstraintStatus::WellConstrained
        };
        Ok(report)
    }
}

pub(crate) struct AssemblyRowsResult {
    pub(crate) residuals: Vec<f64>,
    pub(crate) jacobian: DenseMatrix,
    pub(crate) owners: Vec<usize>,
}

/// The state the assembly solver moves: origins are additive and rotations use exp/log.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AssemblyState {
    pub(crate) values: Vec<f64>,
}

impl ConstraintState for AssemblyState {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(
            self.values.len(),
            increment.len(),
            "assembly state and increment dimensions differ"
        );
        for body in 0..(self.values.len() / 6) {
            let base = 6 * body;
            self.values[base] += increment[base];
            self.values[base + 1] += increment[base + 1];
            self.values[base + 2] += increment[base + 2];

            let delta = rotation_increment(Vector3::new(
                increment[base + 3],
                increment[base + 4],
                increment[base + 5],
            ));
            let current = rotation_increment(Vector3::new(
                self.values[base + 3],
                self.values[base + 4],
                self.values[base + 5],
            ));
            let updated = multiply_rotation(delta, current);
            let next = rotation_vector_from_matrix(updated);
            self.values[base + 3] = next[0];
            self.values[base + 4] = next[1];
            self.values[base + 5] = next[2];
        }
    }
}

/// A world-space vector together with its derivative with respect to every state variable.
#[derive(Clone, Debug)]
struct AssemblyVector {
    value: Vector3,
    columns: Vec<Vector3>,
}

impl AssemblyVector {
    fn zero(size: usize) -> Self {
        Self {
            value: Vector3::ZERO,
            columns: vec![Vector3::ZERO; size],
        }
    }

    fn sub(&self, other: &Self) -> Self {
        Self {
            value: self.value - other.value,
            columns: self
                .columns
                .iter()
                .zip(&other.columns)
                .map(|(left, right)| *left - *right)
                .collect(),
        }
    }

    fn scale(&self, factor: f64) -> Self {
        Self {
            value: self.value * factor,
            columns: self.columns.iter().map(|column| *column * factor).collect(),
        }
    }

    fn dot(&self, other: &Self) -> AssemblyScalar {
        AssemblyScalar {
            value: self.value.dot(other.value),
            columns: self
                .columns
                .iter()
                .zip(&other.columns)
                .map(|(left, right)| left.dot(other.value) + self.value.dot(*right))
                .collect(),
        }
    }

    fn cross(&self, other: &Self) -> Self {
        Self {
            value: self.value.cross(other.value),
            columns: self
                .columns
                .iter()
                .zip(&other.columns)
                .map(|(left, right)| left.cross(other.value) + self.value.cross(*right))
                .collect(),
        }
    }

    fn norm(&self) -> AssemblyScalar {
        let value = self.value.length();
        let columns = if value > 0.0 && value.is_finite() {
            self.columns
                .iter()
                .map(|column| column.dot(self.value) / value)
                .collect()
        } else {
            vec![0.0; self.columns.len()]
        };
        AssemblyScalar { value, columns }
    }

    fn normalized(&self) -> Option<Self> {
        let length = self.value.length();
        if length <= 0.0 || !length.is_finite() {
            return None;
        }
        let inverse = 1.0 / length;
        let inverse_cube = inverse * inverse * inverse;
        Some(Self {
            value: self.value * inverse,
            columns: self
                .columns
                .iter()
                .map(|column| {
                    *column * inverse - self.value * (self.value.dot(*column) * inverse_cube)
                })
                .collect(),
        })
    }
}

#[derive(Clone, Debug)]
struct AssemblyScalar {
    value: f64,
    columns: Vec<f64>,
}

struct AssemblyRowBuilder<'a> {
    state: &'a AssemblyState,
    residuals: Vec<f64>,
    jacobian: Vec<Vec<f64>>,
    owners: Vec<usize>,
}

impl AssemblyRowBuilder<'_> {
    fn frame(&self, body: BodyId3) -> (Point3, [[f64; 3]; 3]) {
        let base = 6 * body;
        let origin = Point3::new(
            self.state.values[base],
            self.state.values[base + 1],
            self.state.values[base + 2],
        );
        let rotation = rotation_increment(Vector3::new(
            self.state.values[base + 3],
            self.state.values[base + 4],
            self.state.values[base + 5],
        ));
        (origin, rotation)
    }

    fn world_point(&self, body: BodyId3, local: Point3) -> AssemblyVector {
        let (origin, rotation) = self.frame(body);
        let relative = multiply_matrix_vector(rotation, Vector3::from(local));
        let mut columns = vec![Vector3::ZERO; self.state.values.len()];
        let base = 6 * body;
        columns[base] = Vector3::new(1.0, 0.0, 0.0);
        columns[base + 1] = Vector3::new(0.0, 1.0, 0.0);
        columns[base + 2] = Vector3::new(0.0, 0.0, 1.0);
        for axis in 0..3 {
            columns[base + 3 + axis] = axis_vector(axis).cross(relative);
        }
        AssemblyVector {
            value: Vector3::from(origin) + relative,
            columns,
        }
    }

    fn world_direction(&self, body: BodyId3, local: Vector3) -> AssemblyVector {
        let (_, rotation) = self.frame(body);
        let value = multiply_matrix_vector(rotation, local);
        let mut columns = vec![Vector3::ZERO; self.state.values.len()];
        let base = 6 * body;
        for axis in 0..3 {
            columns[base + 3 + axis] = axis_vector(axis).cross(value);
        }
        AssemblyVector { value, columns }
    }

    fn push_vector(&mut self, owner: usize, vector: &AssemblyVector) {
        for component in 0..3 {
            self.push_component(owner, vector, component);
        }
    }

    fn push_component(&mut self, owner: usize, vector: &AssemblyVector, component: usize) {
        self.push_component_with_offset(owner, vector, component, 0.0);
    }

    fn push_component_with_offset(
        &mut self,
        owner: usize,
        vector: &AssemblyVector,
        component: usize,
        offset: f64,
    ) {
        let mut row = vec![0.0; self.state.values.len()];
        for (column, derivative) in vector.columns.iter().enumerate() {
            row[column] = axis_component(*derivative, component);
        }
        self.residuals
            .push(axis_component(vector.value, component) + offset);
        self.jacobian.push(row);
        self.owners.push(owner);
    }

    fn push_scalar(&mut self, owner: usize, scalar: &AssemblyScalar) {
        self.residuals.push(scalar.value);
        self.jacobian.push(scalar.columns.clone());
        self.owners.push(owner);
    }

    fn normalized(&self, vector: AssemblyVector) -> AssemblyVector {
        vector
            .normalized()
            .unwrap_or_else(|| AssemblyVector::zero(self.state.values.len()))
    }

    fn constraint(&mut self, owner: usize, constraint: &AssemblyConstraint3) {
        match constraint {
            AssemblyConstraint3::FixedBody3 {
                body,
                target_origin,
                target_rotation,
            } => {
                let (origin, rotation) = self.frame(*body);
                let mut origin_columns = vec![Vector3::ZERO; self.state.values.len()];
                let base = 6 * body;
                origin_columns[base] = Vector3::new(1.0, 0.0, 0.0);
                origin_columns[base + 1] = Vector3::new(0.0, 1.0, 0.0);
                origin_columns[base + 2] = Vector3::new(0.0, 0.0, 1.0);
                let origin_error = AssemblyVector {
                    value: Vector3::from(origin) - Vector3::from(*target_origin),
                    columns: origin_columns,
                };
                self.push_vector(owner, &origin_error);

                let target = rotation_increment(Vector3::new(
                    target_rotation[0],
                    target_rotation[1],
                    target_rotation[2],
                ));
                let error = multiply_rotation(target, transpose_rotation(rotation));
                let error_vector = rotation_vector_from_matrix(error);
                let inverse = right_jacobian_inverse(Vector3::new(
                    error_vector[0],
                    error_vector[1],
                    error_vector[2],
                ));
                let mut columns = vec![Vector3::ZERO; self.state.values.len()];
                for axis in 0..3 {
                    columns[base + 3 + axis] =
                        multiply_matrix_vector(inverse, axis_vector(axis)) * -1.0;
                }
                let rotation_error = AssemblyVector {
                    value: Vector3::new(error_vector[0], error_vector[1], error_vector[2]),
                    columns,
                };
                self.push_vector(owner, &rotation_error);
            }
            AssemblyConstraint3::CoincidentPoint3 {
                a,
                local_a,
                b,
                local_b,
            } => {
                let first = self.world_point(*a, *local_a);
                let second = self.world_point(*b, *local_b);
                let difference = first.sub(&second);
                self.push_vector(owner, &difference);
            }
            AssemblyConstraint3::Coaxial3 {
                a,
                point_a,
                axis_a,
                b,
                point_b,
                axis_b,
            } => {
                let direction_a = self.normalized(self.world_direction(*a, *axis_a));
                let direction_b = self.normalized(self.world_direction(*b, *axis_b));
                let cross = direction_a.cross(&direction_b);
                let dominant = dominant_component(direction_a.value);
                self.push_component(owner, &cross, component_after(dominant, 1));
                self.push_component(owner, &cross, component_after(dominant, 2));

                let point_first = self.world_point(*a, *point_a);
                let point_second = self.world_point(*b, *point_b);
                let offset = point_first.sub(&point_second);
                let offset_cross = offset.cross(&direction_b);
                let dominant = dominant_component(direction_b.value);
                self.push_component(owner, &offset_cross, component_after(dominant, 1));
                self.push_component(owner, &offset_cross, component_after(dominant, 2));
            }
            AssemblyConstraint3::Coplanar3 {
                a,
                point_a,
                normal_a,
                b,
                point_b,
                normal_b,
                offset,
                aligned,
            } => {
                let normal_first = self.normalized(self.world_direction(*a, *normal_a));
                let normal_second = self.normalized(self.world_direction(*b, *normal_b));
                if let Some(aligned) = aligned {
                    let sign = if *aligned { 1.0 } else { -1.0 };
                    let difference = normal_first.sub(&normal_second.scale(sign));
                    let dominant = dominant_component(normal_first.value);
                    let first = component_after(dominant, 1);
                    let second = component_after(dominant, 2);
                    let alignment = normal_first.dot(&normal_second).value * sign;
                    if alignment >= 0.0 {
                        self.push_component(owner, &difference, first);
                        self.push_component(owner, &difference, second);
                    } else {
                        // The antipodal normal is a saddle: the tangent components are zero there.
                        // A positive offset in one component keeps the residual non-zero and its
                        // Jacobian (the derivative of that component) non-zero, so the solver
                        // rotates the body out of the wrong-side root.
                        self.push_component_with_offset(owner, &difference, first, 2.0);
                        self.push_component(owner, &difference, second);
                    }
                } else {
                    let cross = normal_first.cross(&normal_second);
                    let dominant = dominant_component(normal_first.value);
                    self.push_component(owner, &cross, component_after(dominant, 1));
                    self.push_component(owner, &cross, component_after(dominant, 2));
                }

                let point_first = self.world_point(*a, *point_a);
                let point_second = self.world_point(*b, *point_b);
                let difference = point_first.sub(&point_second);
                let projection = difference.dot(&normal_second);
                self.push_scalar(
                    owner,
                    &AssemblyScalar {
                        value: projection.value - offset,
                        columns: projection.columns,
                    },
                );
            }
            AssemblyConstraint3::Distance3 {
                a,
                local_a,
                b,
                local_b,
                distance,
            } => {
                let first = self.world_point(*a, *local_a);
                let second = self.world_point(*b, *local_b);
                let difference = first.sub(&second);
                let length = difference.norm();
                self.push_scalar(
                    owner,
                    &AssemblyScalar {
                        value: length.value - distance,
                        columns: length.columns,
                    },
                );
            }
            AssemblyConstraint3::Angle3 {
                a,
                direction_a,
                b,
                direction_b,
                angle,
            } => {
                let first = self.normalized(self.world_direction(*a, *direction_a));
                let second = self.normalized(self.world_direction(*b, *direction_b));
                let cross = first.cross(&second);
                let cross_norm = cross.norm();
                let dot = first.dot(&second);
                let value = cross_norm.value.atan2(dot.value);
                let denominator = cross_norm.value * cross_norm.value + dot.value * dot.value;
                let mut columns = vec![0.0; dot.columns.len()];
                if cross_norm.value > 1e-12 {
                    for (column, (cross_derivative, dot_derivative)) in
                        cross_norm.columns.iter().zip(&dot.columns).enumerate()
                    {
                        columns[column] = (dot.value * cross_derivative
                            - cross_norm.value * dot_derivative)
                            / denominator;
                    }
                } else {
                    let residual = value - angle;
                    if residual.abs() > 1e-12 {
                        let direction = first
                            .value
                            .normalized()
                            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                        let tangent = orthogonal_unit(direction);
                        let sign = if value <= *angle { 1.0 } else { -1.0 };
                        let base_a = 6 * *a;
                        let base_b = 6 * *b;
                        if *a == *b {
                            for axis in 0..3 {
                                columns[base_a + 3 + axis] = sign * axis_component(tangent, axis);
                            }
                        } else {
                            for axis in 0..3 {
                                let component = 0.5 * sign * axis_component(tangent, axis);
                                columns[base_a + 3 + axis] = component;
                                columns[base_b + 3 + axis] = -component;
                            }
                        }
                    }
                }
                self.push_scalar(
                    owner,
                    &AssemblyScalar {
                        value: value - angle,
                        columns,
                    },
                );
            }
            AssemblyConstraint3::ParallelAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            } => {
                let first = self.normalized(self.world_direction(*a, *direction_a));
                let second = self.normalized(self.world_direction(*b, *direction_b));
                let cross = first.cross(&second);
                let dominant = dominant_component(first.value);
                self.push_component(owner, &cross, component_after(dominant, 1));
                self.push_component(owner, &cross, component_after(dominant, 2));
            }
            AssemblyConstraint3::PerpendicularAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            } => {
                let first = self.normalized(self.world_direction(*a, *direction_a));
                let second = self.normalized(self.world_direction(*b, *direction_b));
                let dot = first.dot(&second);
                self.push_scalar(owner, &dot);
            }
        }
    }
}

fn axis_vector(index: usize) -> Vector3 {
    match index {
        0 => Vector3::new(1.0, 0.0, 0.0),
        1 => Vector3::new(0.0, 1.0, 0.0),
        _ => Vector3::new(0.0, 0.0, 1.0),
    }
}

fn axis_component(vector: Vector3, component: usize) -> f64 {
    match component {
        0 => vector.x,
        1 => vector.y,
        _ => vector.z,
    }
}

fn component_after(component: usize, offset: usize) -> usize {
    (component + offset) % 3
}

fn dominant_component(vector: Vector3) -> usize {
    let components = [vector.x.abs(), vector.y.abs(), vector.z.abs()];
    let mut dominant = 0;
    for index in 1..3 {
        if components[index] > components[dominant] {
            dominant = index;
        }
    }
    dominant
}

/// A deterministic unit vector perpendicular to `vector`.
fn orthogonal_unit(vector: Vector3) -> Vector3 {
    let components = [vector.x.abs(), vector.y.abs(), vector.z.abs()];
    let mut least = 0;
    for index in 1..3 {
        if components[index] < components[least] {
            least = index;
        }
    }
    let reference = axis_vector((least + 1) % 3);
    vector
        .cross(reference)
        .normalized()
        .unwrap_or_else(|| axis_vector((least + 2) % 3))
}

fn multiply_matrix_vector(matrix: [[f64; 3]; 3], vector: Vector3) -> Vector3 {
    Vector3::new(
        matrix[0][0] * vector.x + matrix[0][1] * vector.y + matrix[0][2] * vector.z,
        matrix[1][0] * vector.x + matrix[1][1] * vector.y + matrix[1][2] * vector.z,
        matrix[2][0] * vector.x + matrix[2][1] * vector.y + matrix[2][2] * vector.z,
    )
}

fn transpose_rotation(matrix: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [
        [matrix[0][0], matrix[1][0], matrix[2][0]],
        [matrix[0][1], matrix[1][1], matrix[2][1]],
        [matrix[0][2], matrix[1][2], matrix[2][2]],
    ]
}

fn skew_matrix(vector: Vector3) -> [[f64; 3]; 3] {
    [
        [0.0, -vector.z, vector.y],
        [vector.z, 0.0, -vector.x],
        [-vector.y, vector.x, 0.0],
    ]
}

fn right_jacobian_inverse(vector: Vector3) -> [[f64; 3]; 3] {
    let theta = vector.length();
    let skew = skew_matrix(vector);
    let squared = multiply_rotation(skew, skew);
    let coefficient = if theta < 1e-8 {
        1.0 / 12.0
    } else {
        let half = 0.5 * theta;
        (1.0 - half / half.tan()) / (theta * theta)
    };
    let mut inverse = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            inverse[row][column] = (if row == column { 1.0 } else { 0.0 })
                + 0.5 * skew[row][column]
                + coefficient * squared[row][column];
        }
    }
    inverse
}

/// The rotation vector of a rotation matrix, by the SO(3) logarithm.
fn rotation_vector_from_matrix(matrix: [[f64; 3]; 3]) -> [f64; 3] {
    let trace = matrix[0][0] + matrix[1][1] + matrix[2][2];
    let cosine = ((trace - 1.0) * 0.5).clamp(-1.0, 1.0);
    let skew = Vector3::new(
        matrix[2][1] - matrix[1][2],
        matrix[0][2] - matrix[2][0],
        matrix[1][0] - matrix[0][1],
    );
    let sine = 0.5 * skew.length();
    let angle = sine.atan2(cosine);

    if angle < 1e-10 {
        return [0.5 * skew.x, 0.5 * skew.y, 0.5 * skew.z];
    }

    if std::f64::consts::PI - angle < 1e-6 {
        let xx = ((matrix[0][0] + 1.0) * 0.5).max(0.0);
        let yy = ((matrix[1][1] + 1.0) * 0.5).max(0.0);
        let zz = ((matrix[2][2] + 1.0) * 0.5).max(0.0);
        let mut axis = if xx >= yy && xx >= zz {
            let x = xx.sqrt();
            if x <= 1e-12 {
                Vector3::new(1.0, 0.0, 0.0)
            } else {
                Vector3::new(
                    x,
                    (matrix[0][1] + matrix[1][0]) / (4.0 * x),
                    (matrix[0][2] + matrix[2][0]) / (4.0 * x),
                )
            }
        } else if yy >= zz {
            let y = yy.sqrt();
            if y <= 1e-12 {
                Vector3::new(0.0, 1.0, 0.0)
            } else {
                Vector3::new(
                    (matrix[0][1] + matrix[1][0]) / (4.0 * y),
                    y,
                    (matrix[1][2] + matrix[2][1]) / (4.0 * y),
                )
            }
        } else {
            let z = zz.sqrt();
            if z <= 1e-12 {
                Vector3::new(0.0, 0.0, 1.0)
            } else {
                Vector3::new(
                    (matrix[0][2] + matrix[2][0]) / (4.0 * z),
                    (matrix[1][2] + matrix[2][1]) / (4.0 * z),
                    z,
                )
            }
        };
        if skew.dot(axis) < 0.0 {
            axis = axis * -1.0;
        }
        let axis = axis.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        return [axis.x * angle, axis.y * angle, axis.z * angle];
    }

    let scale = 2.0 * angle.sin();
    [
        (matrix[2][1] - matrix[1][2]) / scale * angle,
        (matrix[0][2] - matrix[2][0]) / scale * angle,
        (matrix[1][0] - matrix[0][1]) / scale * angle,
    ]
}

pub use crate::kinematics::{
    ConflictingConstraint, DofAnalysis, DragResult, KinematicSweepPoint, KinematicSweepResult,
    MotionAxis, MotionKind, PartDof, RedundantConstraint, analyze_dof, drag_part,
    sweep_kinematic_motion,
};

mod decomp {
    use super::*;

    /// One constraint hyperedge in the bipartite constraint graph.
    #[derive(Clone, Debug)]
    pub struct ConstraintEdge {
        pub entities: BTreeSet<usize>,
        pub eq_count: usize,
        pub is_ground: bool,
    }

    /// Deterministic bipartite constraint graph for Owen / Sitharam decomposition.
    #[derive(Clone, Debug)]
    pub struct BipartiteGraph {
        pub entity_dofs: Vec<usize>,
        pub constraints: Vec<ConstraintEdge>,
        pub rigidity_dof: usize,
    }

    /// One bottom-up step in the DR-plan solve order.
    #[derive(Clone, Debug)]
    pub enum PlanStep {
        /// Solve a minimal rigid cluster in its local frame (anchoring its first entity if ungrounded).
        Cluster {
            entities: Vec<usize>,
            anchor_first: bool,
        },
        /// Solve one or more frontier entities with already-solved entities held fixed.
        Frontier { entities: Vec<usize> },
    }

    impl BipartiteGraph {
        /// Partition entities and constraints into deterministic connected components.
        pub fn connected_components(&self) -> Vec<(Vec<usize>, Vec<usize>)> {
            let n = self.entity_dofs.len();
            let mut entity_to_constraints: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for (c_idx, edge) in self.constraints.iter().enumerate() {
                for &e in &edge.entities {
                    entity_to_constraints.entry(e).or_default().push(c_idx);
                }
            }

            let mut visited_entities = BTreeSet::new();
            let mut visited_constraints = BTreeSet::new();
            let mut components = Vec::new();

            for start in 0..n {
                if visited_entities.contains(&start) {
                    continue;
                }
                let mut comp_entities = BTreeSet::new();
                let mut comp_constraints = BTreeSet::new();
                let mut queue = VecDeque::new();
                visited_entities.insert(start);
                queue.push_back(start);

                while let Some(u) = queue.pop_front() {
                    comp_entities.insert(u);
                    if let Some(c_list) = entity_to_constraints.get(&u) {
                        for &c_idx in c_list {
                            if visited_constraints.insert(c_idx) {
                                comp_constraints.insert(c_idx);
                                for &v in &self.constraints[c_idx].entities {
                                    if visited_entities.insert(v) {
                                        queue.push_back(v);
                                    }
                                }
                            }
                        }
                    }
                }

                components.push((
                    comp_entities.into_iter().collect(),
                    comp_constraints.into_iter().collect(),
                ));
            }

            components
        }

        /// Try to pull one free pebble to `target` from outside `protected` via directed edges.
        fn pull_pebble(
            target: usize,
            protected: &BTreeSet<usize>,
            pebbles: &mut BTreeMap<usize, usize>,
            adj: &mut BTreeMap<usize, Vec<usize>>,
        ) -> bool {
            let mut parent: BTreeMap<usize, usize> = BTreeMap::new();
            let mut visited = BTreeSet::new();
            let mut queue = VecDeque::new();
            visited.insert(target);
            queue.push_back(target);

            let mut found = None;
            while let Some(u) = queue.pop_front() {
                if !protected.contains(&u) && pebbles.get(&u).copied().unwrap_or(0) > 0 {
                    found = Some(u);
                    break;
                }
                if let Some(neighbors) = adj.get(&u) {
                    for &v in neighbors {
                        if visited.insert(v) {
                            parent.insert(v, u);
                            queue.push_back(v);
                        }
                    }
                }
            }

            let Some(source) = found else {
                return false;
            };

            // Reverse directed path from target -> ... -> source.
            let mut cur = source;
            while let Some(&prev) = parent.get(&cur) {
                if let Some(list) = adj.get_mut(&prev)
                    && let Some(pos) = list.iter().position(|&x| x == cur)
                {
                    list.swap_remove(pos);
                }
                adj.entry(cur).or_default().push(prev);
                cur = prev;
            }
            if let Some(p) = pebbles.get_mut(&source) {
                *p -= 1;
            }
            *pebbles.entry(target).or_insert(0) += 1;
            true
        }

        /// Collect the set of vertices reachable from `seeds` in `adj`.
        fn reachable_set(
            seeds: &BTreeSet<usize>,
            adj: &BTreeMap<usize, Vec<usize>>,
        ) -> BTreeSet<usize> {
            let mut visited = BTreeSet::new();
            let mut queue = VecDeque::new();
            for &s in seeds {
                if visited.insert(s) {
                    queue.push_back(s);
                }
            }
            while let Some(u) = queue.pop_front() {
                if let Some(neighbors) = adj.get(&u) {
                    for &v in neighbors {
                        if visited.insert(v) {
                            queue.push_back(v);
                        }
                    }
                }
            }
            visited
        }

        /// Run `(k, l)`-sparsity pebble game to detect minimal rigid sub-clusters.
        pub fn pebble_game_clusters(
            &self,
            entities: &[usize],
            constraint_indices: &[usize],
        ) -> Vec<Vec<usize>> {
            let l = self.rigidity_dof;
            let mut pebbles: BTreeMap<usize, usize> = BTreeMap::new();
            for &e in entities {
                pebbles.insert(e, self.entity_dofs[e]);
            }
            let mut adj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            let mut raw_clusters: BTreeSet<Vec<usize>> = BTreeSet::new();

            for &c_idx in constraint_indices {
                let edge = &self.constraints[c_idx];
                if edge.entities.len() < 2 {
                    continue;
                }
                let verts: Vec<usize> = edge.entities.iter().copied().collect();
                for _ in 0..edge.eq_count {
                    loop {
                        let sum: usize = verts.iter().map(|v| pebbles[v]).sum();
                        if sum > l {
                            break;
                        }
                        let mut pulled = false;
                        for &v in &verts {
                            if Self::pull_pebble(v, &edge.entities, &mut pebbles, &mut adj) {
                                pulled = true;
                                break;
                            }
                        }
                        if !pulled {
                            // Rigid cluster detected: reachable set from `edge.entities`
                            let reach = Self::reachable_set(&edge.entities, &adj);
                            if reach.len() >= 2 {
                                raw_clusters.insert(reach.into_iter().collect());
                            }
                            break;
                        }
                    }
                    let sum: usize = verts.iter().map(|v| pebbles[v]).sum();
                    if sum > l
                        && let Some(&u) = verts.iter().find(|v| pebbles[v] > 0)
                        && let Some(&v) = verts.iter().find(|&&x| x != u)
                    {
                        *pebbles.get_mut(&u).expect("pebble entry") -= 1;
                        adj.entry(u).or_default().push(v);
                    }
                }
            }

            let mut clusters: Vec<Vec<usize>> = raw_clusters.into_iter().collect();
            clusters.sort_by_key(|c| (c.len(), c.clone()));
            clusters
        }

        /// Build a bottom-up DR-plan for one connected component.
        pub fn build_solve_plan(
            &self,
            entities: &[usize],
            constraint_indices: &[usize],
        ) -> Vec<PlanStep> {
            let mut grounded = BTreeSet::new();
            let mut entity_to_constraints: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for &c_idx in constraint_indices {
                let edge = &self.constraints[c_idx];
                if edge.is_ground {
                    for &e in &edge.entities {
                        grounded.insert(e);
                    }
                }
                for &e in &edge.entities {
                    entity_to_constraints.entry(e).or_default().push(c_idx);
                }
            }

            let clusters = self.pebble_game_clusters(entities, constraint_indices);
            let mut solved = BTreeSet::new();
            let mut steps = Vec::new();

            // First, solve grounded entities individually if they have ground constraints.
            if !grounded.is_empty() {
                let grounded_vec: Vec<usize> = grounded.iter().copied().collect();
                for &g in &grounded_vec {
                    solved.insert(g);
                }
                steps.push(PlanStep::Frontier {
                    entities: grounded_vec,
                });
            }

            // Propagate frontier outward from solved entities whenever an entity is
            // sufficiently constrained by already-solved neighbors (Henneberg / greedy order).
            let all_entities: BTreeSet<usize> = entities.iter().copied().collect();
            let mut cluster_idx = 0usize;
            while solved.len() < all_entities.len() {
                let mut best_entity = None;
                let mut best_score = 0usize;
                for &e in &all_entities {
                    if solved.contains(&e) {
                        continue;
                    }
                    let mut eq_score = 0usize;
                    if let Some(c_list) = entity_to_constraints.get(&e) {
                        for &c_idx in c_list {
                            let edge = &self.constraints[c_idx];
                            if edge
                                .entities
                                .iter()
                                .all(|&other| other == e || solved.contains(&other))
                            {
                                eq_score += edge.eq_count;
                            }
                        }
                    }
                    if eq_score >= self.entity_dofs[e] && eq_score > best_score {
                        best_score = eq_score;
                        best_entity = Some(e);
                    }
                }

                if let Some(e) = best_entity {
                    solved.insert(e);
                    steps.push(PlanStep::Frontier { entities: vec![e] });
                    continue;
                }

                // If no single frontier entity is fully determined, solve the next minimal rigid cluster.
                let mut used_cluster = false;
                while cluster_idx < clusters.len() {
                    let cluster = &clusters[cluster_idx];
                    cluster_idx += 1;
                    if cluster.len() > 12 {
                        continue;
                    }
                    let unsolved_in_cluster: Vec<usize> = cluster
                        .iter()
                        .copied()
                        .filter(|e| !solved.contains(e))
                        .collect();
                    let has_solved = cluster.iter().any(|e| solved.contains(e));
                    if !has_solved && unsolved_in_cluster.len() >= 2 {
                        steps.push(PlanStep::Cluster {
                            entities: unsolved_in_cluster.clone(),
                            anchor_first: true,
                        });
                        for e in unsolved_in_cluster {
                            solved.insert(e);
                        }
                        used_cluster = true;
                        break;
                    }
                }
                if used_cluster {
                    continue;
                }

                // Fallback: pick the unsolved entity with highest constraint count to `solved`.
                let mut fallback_entity = None;
                let mut fallback_score = 0usize;
                for &e in &all_entities {
                    if solved.contains(&e) {
                        continue;
                    }
                    let mut eq_score = 0usize;
                    if let Some(c_list) = entity_to_constraints.get(&e) {
                        for &c_idx in c_list {
                            let edge = &self.constraints[c_idx];
                            if edge
                                .entities
                                .iter()
                                .all(|&other| other == e || solved.contains(&other))
                            {
                                eq_score += edge.eq_count;
                            }
                        }
                    }
                    if eq_score > fallback_score {
                        fallback_score = eq_score;
                        fallback_entity = Some(e);
                    }
                }
                let chosen = fallback_entity.unwrap_or_else(|| {
                    *all_entities
                        .iter()
                        .find(|e| !solved.contains(e))
                        .expect("unsolved entity exists")
                });
                solved.insert(chosen);
                steps.push(PlanStep::Frontier {
                    entities: vec![chosen],
                });
            }

            steps
        }
    }

    /// QuickXplain algorithm for finding a Minimal Conflicting Subset (MCS).
    ///
    /// Precondition: `is_consistent(background)` is `true` and
    /// `is_consistent(background U candidates)` is `false`.
    pub fn quick_xplain<F>(
        background: &[usize],
        candidates: &[usize],
        is_consistent: &mut F,
    ) -> Vec<usize>
    where
        F: FnMut(&[usize]) -> bool,
    {
        if candidates.is_empty() {
            return Vec::new();
        }
        if candidates.len() == 1 {
            return candidates.to_vec();
        }
        let mid = candidates.len() / 2;
        let (u1, u2) = candidates.split_at(mid);

        let mut bg_plus_u1 = Vec::with_capacity(background.len() + u1.len());
        bg_plus_u1.extend_from_slice(background);
        bg_plus_u1.extend_from_slice(u1);

        let conflict_in_u2 = if is_consistent(&bg_plus_u1) {
            quick_xplain(&bg_plus_u1, u2, is_consistent)
        } else {
            Vec::new()
        };

        let mut bg_plus_c2 = Vec::with_capacity(background.len() + conflict_in_u2.len());
        bg_plus_c2.extend_from_slice(background);
        bg_plus_c2.extend_from_slice(&conflict_in_u2);

        let conflict_in_u1 = if is_consistent(&bg_plus_c2) {
            quick_xplain(&bg_plus_c2, u1, is_consistent)
        } else {
            Vec::new()
        };

        let mut result = conflict_in_u1;
        result.extend(conflict_in_u2);
        result.sort_unstable();
        result.dedup();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reconstructs(matrix: &DenseMatrix, factorization: &QrFactorization) {
        for row in 0..matrix.rows() {
            for position in 0..matrix.cols() {
                let column = factorization.pivot[position];
                let sum: f64 = (0..matrix.rows())
                    .map(|k| factorization.q.get(row, k) * factorization.r.get(k, position))
                    .sum();
                assert!((sum - matrix.get(row, column)).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn qr_names_the_independent_columns_of_a_dependent_matrix() {
        let matrix = DenseMatrix::from_rows(&[
            vec![1.0, 2.0, 3.0],
            vec![2.0, 1.0, 3.0],
            vec![3.0, 3.0, 6.0],
        ]);
        let factorization = qr_column_pivoted(&matrix, 1e-12);
        assert_eq!(factorization.rank, 2);
        reconstructs(&matrix, &factorization);
    }

    #[test]
    fn qr_solves_a_least_squares_system() {
        let matrix = DenseMatrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0], vec![1.0, 1.0]]);
        let factorization = qr_column_pivoted(&matrix, 1e-12);
        let solution = factorization.solve_least_squares(&[1.0, 2.0, 3.0]);
        assert!((solution[0] - 1.0).abs() < 1e-10);
        assert!((solution[1] - 2.0).abs() < 1e-10);
    }

    #[test]
    fn row_independence_separates_duplicate_constraints() {
        let matrix = DenseMatrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0], vec![1.0, 0.0]]);
        let independence = RowIndependence::of(&matrix, 1e-12);
        assert_eq!(independence.rank, 2);
        assert_eq!(independence.dependent, vec![2]);
    }

    #[test]
    fn a_well_constrained_system_reaches_its_target() {
        let mut state = vec![0.0, 0.0];
        let report = solve(&mut state, SolveOptions::default(), |state| {
            let residual = vec![state[0] - 1.0, state[1] - 2.0];
            let jacobian = DenseMatrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0]]);
            (residual, jacobian)
        });
        assert!((state[0] - 1.0).abs() < 1e-8);
        assert!((state[1] - 2.0).abs() < 1e-8);
        assert_eq!(report.dof, 0);
        assert_eq!(report.rank, 2);
        assert_eq!(report.status, ConstraintStatus::WellConstrained);
    }

    #[test]
    fn an_unfixed_parameter_is_reported_as_free() {
        let mut state = vec![0.0, 0.0];
        let report = solve(&mut state, SolveOptions::default(), |state| {
            (
                vec![state[0] - 1.0],
                DenseMatrix::from_rows(&[vec![1.0, 0.0]]),
            )
        });
        assert_eq!(report.rank, 1);
        assert_eq!(report.dof, 1);
        assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 1 });
    }

    #[test]
    fn contradictory_constraints_are_inconsistent() {
        let mut state = vec![0.0];
        let report = solve(&mut state, SolveOptions::default(), |state| {
            (
                vec![state[0] - 1.0, state[0] - 2.0],
                DenseMatrix::from_rows(&[vec![1.0], vec![1.0]]),
            )
        });
        assert!(matches!(
            report.status,
            ConstraintStatus::Inconsistent { .. }
        ));
        assert_eq!(report.rank, 1);
        assert_eq!(report.dof, 0);
    }

    #[test]
    fn repeated_constraints_are_reported_as_redundant() {
        let mut state = vec![0.0];
        let report = solve(&mut state, SolveOptions::default(), |state| {
            (
                vec![state[0] - 1.0, state[0] - 1.0],
                DenseMatrix::from_rows(&[vec![1.0], vec![1.0]]),
            )
        });
        assert_eq!(
            report.status,
            ConstraintStatus::OverConstrained {
                redundant_constraints: vec![1]
            }
        );
    }

    #[test]
    fn a_rotation_increment_is_orthonormal() {
        let mut rotation = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        apply_rotation_increment(
            &mut rotation,
            Vector3::new(0.0, 0.0, std::f64::consts::FRAC_PI_2),
        );
        assert!((rotation[0][0]).abs() < 1e-12);
        assert!((rotation[0][1] + 1.0).abs() < 1e-12);
        let product = multiply_rotation(
            rotation,
            [
                [rotation[0][0], rotation[1][0], rotation[2][0]],
                [rotation[0][1], rotation[1][1], rotation[2][1]],
                [rotation[0][2], rotation[1][2], rotation[2][2]],
            ],
        );
        for (row, values) in product.iter().enumerate() {
            for (col, value) in values.iter().enumerate() {
                let expected = if row == col { 1.0 } else { 0.0 };
                assert!((*value - expected).abs() < 1e-12);
            }
        }
    }

    fn master_system() -> SketchSystem2 {
        let mut system = SketchSystem2::new();
        let p0 = system.add_point(0.0, 0.0).unwrap();
        let p1 = system.add_point(4.0, 0.0).unwrap();
        let p2 = system.add_point(0.0, 3.0).unwrap();
        let p3 = system.add_point(4.0, 3.0).unwrap();
        let p4 = system.add_point(2.0, 0.0).unwrap();
        let p5 = system.add_point(4.0, 2.0).unwrap();
        let p6 = system.add_point(4.0, 0.0).unwrap();
        let p7 = system.add_point(2.0, 0.0).unwrap();
        let p8 = system.add_point(-1.0, 2.0).unwrap();
        let p9 = system.add_point(1.0, 2.0).unwrap();
        let p10 = system.add_point(2.0, 2.0 * 3.0_f64.sqrt()).unwrap();

        let l0 = system.add_line(p0, p1).unwrap();
        let l1 = system.add_line(p2, p3).unwrap();
        let l2 = system.add_line(p0, p2).unwrap();
        let l3 = system.add_line(p0, p10).unwrap();

        let c0 = system.add_circle(2.0, 2.0, 2.0).unwrap();
        let c1 = system.add_circle(6.0, 2.0, 2.0).unwrap();

        system.fixed_point(p0, Point2::new(0.0, 0.0)).unwrap();
        system.coincident(p6, p1).unwrap();
        system.distance(p0, p1, 4.0).unwrap();
        system.horizontal(l0).unwrap();
        system.vertical(l2).unwrap();
        system.parallel(l0, l1).unwrap();
        system.perpendicular(l0, l2).unwrap();
        system.angle(l0, l3, std::f64::consts::FRAC_PI_3).unwrap();
        system.point_on_line(p4, l0).unwrap();
        system.point_on_circle(p5, c0).unwrap();
        system.tangent_line_circle(l0, c0).unwrap();
        system.tangent_circle_circle(c0, c1).unwrap();
        system.equal_length(l0, l1).unwrap();
        system.equal_radius(c0, c1).unwrap();
        system.midpoint(p7, l0).unwrap();
        system.symmetric(p8, p9, l2).unwrap();
        system
    }

    fn assert_jacobian_matches_finite_differences(system: &SketchSystem2) {
        let state = system.state();
        let analytic = system.evaluate_state(&state);
        let step = 1e-6;
        for column in 0..state.len() {
            let mut plus = state.clone();
            plus[column] += step;
            let mut minus = state.clone();
            minus[column] -= step;
            let plus_residuals = system.evaluate_state(&plus).residuals;
            let minus_residuals = system.evaluate_state(&minus).residuals;
            for row in 0..analytic.residuals.len() {
                let finite = (plus_residuals[row] - minus_residuals[row]) / (2.0 * step);
                let analytical = analytic.jacobian.get(row, column);
                assert!(
                    (finite - analytical).abs() <= 1e-4 * (1.0 + finite.abs()),
                    "row {row}, column {column}: analytical {analytical}, finite {finite}"
                );
            }
        }
    }

    #[test]
    fn every_constraint_has_the_analytical_jacobian_it_claims() {
        let system = master_system();
        let state = system.state();
        let evaluation = system.evaluate_state(&state);
        assert_eq!(system.constraints.len(), 16);
        assert!(evaluation.residuals.iter().all(|value| value.abs() < 1e-12));
        assert_jacobian_matches_finite_differences(&system);
    }

    #[test]
    fn a_rectangle_reports_translation_as_free() {
        let mut system = SketchSystem2::new();
        let p0 = system.add_point(0.0, 0.0).unwrap();
        let p1 = system.add_point(4.0, 0.0).unwrap();
        let p2 = system.add_point(4.0, 3.0).unwrap();
        let p3 = system.add_point(0.0, 3.0).unwrap();
        let bottom = system.add_line(p0, p1).unwrap();
        let right = system.add_line(p1, p2).unwrap();
        let top = system.add_line(p2, p3).unwrap();
        let left = system.add_line(p3, p0).unwrap();
        system.horizontal(bottom).unwrap();
        system.vertical(right).unwrap();
        system.horizontal(top).unwrap();
        system.vertical(left).unwrap();
        system.distance(p0, p1, 4.0).unwrap();
        system.distance(p1, p2, 3.0).unwrap();

        let report = system.solve(&SolveOptions::default()).unwrap();
        assert_eq!(report.dof, 2);
        assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 2 });
        assert!(report.residual <= 1e-11);

        system.fixed_point(p0, Point2::new(0.0, 0.0)).unwrap();
        let report = system.solve(&SolveOptions::default()).unwrap();
        assert_eq!(report.dof, 0);
        assert_eq!(report.status, ConstraintStatus::WellConstrained);
        assert!(report.residual <= 1e-11);
    }

    #[test]
    fn a_triangle_with_fixed_base_converges() {
        let mut system = SketchSystem2::new();
        let a = system.add_point(0.0, 0.0).unwrap();
        let b = system.add_point(4.0, 0.0).unwrap();
        let c = system.add_point(2.0, 0.5).unwrap();
        system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
        system.fixed_point(b, Point2::new(4.0, 0.0)).unwrap();
        system.distance(a, c, 3.0).unwrap();
        system.distance(b, c, 3.0).unwrap();

        let report = system.solve(&SolveOptions::default()).unwrap();
        assert!(report.residual <= 1e-11);
        assert!(report.iterations > 0);
        assert_eq!(report.dof, 0);
        assert_eq!(report.status, ConstraintStatus::WellConstrained);
        let apex = system.point(c).unwrap();
        assert!((apex.x - 2.0).abs() < 1e-8);
        assert!((apex.y - 5.0_f64.sqrt()).abs() < 1e-8);
    }

    #[test]
    fn a_triangle_inscribed_circle_converges() {
        let mut system = SketchSystem2::new();
        let a = system.add_point(0.0, 0.0).unwrap();
        let b = system.add_point(4.0, 0.0).unwrap();
        let c = system.add_point(0.2, 2.9).unwrap();
        let ab = system.add_line(a, b).unwrap();
        let ac = system.add_line(a, c).unwrap();
        let bc = system.add_line(b, c).unwrap();
        let circle = system.add_circle(1.1, 1.0, 0.9).unwrap();

        system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
        system.fixed_point(b, Point2::new(4.0, 0.0)).unwrap();
        system.distance(a, c, 3.0).unwrap();
        system.distance(b, c, 5.0).unwrap();
        system.tangent_line_circle(ab, circle).unwrap();
        system.tangent_line_circle(ac, circle).unwrap();
        system.tangent_line_circle(bc, circle).unwrap();

        let report = system.solve(&SolveOptions::default()).unwrap();
        assert!(report.residual <= 1e-11, "residual was {}", report.residual);
        assert_eq!(report.dof, 0);
        assert_eq!(report.status, ConstraintStatus::WellConstrained);
        let circle = system.circle(circle).unwrap();
        assert!((circle.cx - 1.0).abs() < 1e-6);
        assert!((circle.cy - 1.0).abs() < 1e-6);
        assert!((circle.r - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_tangent_line_and_circle_converges() {
        let mut system = SketchSystem2::new();
        let a = system.add_point(0.0, 0.0).unwrap();
        let b = system.add_point(4.0, 0.0).unwrap();
        let line = system.add_line(a, b).unwrap();
        let circle = system.add_circle(2.0, 1.0, 1.5).unwrap();
        system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
        system.fixed_point(b, Point2::new(4.0, 0.0)).unwrap();
        system.tangent_line_circle(line, circle).unwrap();

        let report = system.solve(&SolveOptions::default()).unwrap();
        assert!(report.residual <= 1e-11, "residual was {}", report.residual);
        let circle = system.circle(circle).unwrap();
        assert!(circle.r > 0.0);
        assert!((circle.cy.abs() - circle.r).abs() < 1e-8);
    }

    #[test]
    fn external_and_internal_circle_tangency_are_both_available() {
        let mut external = SketchSystem2::new();
        let a = external.add_circle(0.0, 0.0, 2.0).unwrap();
        let b = external.add_circle(4.0, 0.0, 2.0).unwrap();
        external.tangent_circle_circle(a, b).unwrap();
        let report = external.solve(&SolveOptions::default()).unwrap();
        assert!(report.residual <= 1e-11);

        let mut internal = SketchSystem2::new();
        let a = internal.add_circle(0.0, 0.0, 3.0).unwrap();
        let b = internal.add_circle(1.0, 0.0, 2.0).unwrap();
        internal.tangent_circle_circle(a, b).unwrap();
        let report = internal.solve(&SolveOptions::default()).unwrap();
        assert!(report.residual <= 1e-11);
    }

    #[test]
    fn redundant_and_conflicting_constraints_name_their_indices() {
        let mut redundant = SketchSystem2::new();
        let point = redundant.add_point(0.0, 0.0).unwrap();
        redundant.fixed_point(point, Point2::new(0.0, 0.0)).unwrap();
        redundant.fixed_point(point, Point2::new(0.0, 0.0)).unwrap();
        let report = redundant.solve(&SolveOptions::default()).unwrap();
        assert_eq!(
            report.status,
            ConstraintStatus::OverConstrained {
                redundant_constraints: vec![1]
            }
        );

        let mut conflicting = SketchSystem2::new();
        let point = conflicting.add_point(0.0, 0.0).unwrap();
        conflicting
            .fixed_point(point, Point2::new(0.0, 0.0))
            .unwrap();
        conflicting
            .fixed_point(point, Point2::new(1.0, 0.0))
            .unwrap();
        let report = conflicting.solve(&SolveOptions::default()).unwrap();
        match report.status {
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints,
            } => {
                assert!(residual > 0.5);
                assert_eq!(conflicting_constraints, vec![0, 1]);
            }
            other => panic!("expected inconsistent, got {other:?}"),
        }
    }

    #[test]
    fn sketch_inputs_are_validated() {
        let mut system = SketchSystem2::new();
        assert!(matches!(
            system.add_point(f64::NAN, 0.0),
            Err(ConstraintError::NonFinite { .. })
        ));
        assert!(matches!(
            system.add_circle(0.0, 0.0, 0.0),
            Err(ConstraintError::InvalidRadius { .. })
        ));
        assert!(matches!(
            system.add_circle(0.0, 0.0, -1.0),
            Err(ConstraintError::InvalidRadius { .. })
        ));
        let a = system.add_point(0.0, 0.0).unwrap();
        let b = system.add_point(1.0, 0.0).unwrap();
        assert!(matches!(
            system.add_line(a, 99),
            Err(ConstraintError::InvalidEntityId { id: 99 })
        ));
        assert!(matches!(
            system.distance(a, b, 0.0),
            Err(ConstraintError::InvalidLength { .. })
        ));
        assert!(matches!(
            system.fixed_point(a, Point2::new(f64::INFINITY, 0.0)),
            Err(ConstraintError::NonFinite { .. })
        ));
        assert!(matches!(
            system.point_on_circle(a, 7),
            Err(ConstraintError::InvalidEntityId { id: 7 })
        ));
    }

    #[test]
    fn signed_jacobian_branches_are_analytical_too() {
        let mut tangent = SketchSystem2::new();
        let a = tangent.add_point(0.0, 0.0).unwrap();
        let b = tangent.add_point(4.0, 0.0).unwrap();
        let line = tangent.add_line(a, b).unwrap();
        let circle = tangent.add_circle(2.0, -1.0, 1.0).unwrap();
        tangent.tangent_line_circle(line, circle).unwrap();
        assert_jacobian_matches_finite_differences(&tangent);

        let mut internal = SketchSystem2::new();
        let first = internal.add_circle(0.0, 0.0, 3.0).unwrap();
        let second = internal.add_circle(1.0, 0.0, 2.0).unwrap();
        internal.tangent_circle_circle(first, second).unwrap();
        assert_jacobian_matches_finite_differences(&internal);

        let mut symmetric = SketchSystem2::new();
        let start = symmetric.add_point(-2.0, 0.0).unwrap();
        let end = symmetric.add_point(2.0, 0.0).unwrap();
        let line = symmetric.add_line(start, end).unwrap();
        let above = symmetric.add_point(-1.0, 2.0).unwrap();
        let below = symmetric.add_point(-1.0, -2.0).unwrap();
        symmetric.symmetric(above, below, line).unwrap();
        assert_jacobian_matches_finite_differences(&symmetric);

        let mut angle = SketchSystem2::new();
        let start = angle.add_point(0.0, 0.0).unwrap();
        let along = angle.add_point(4.0, 0.0).unwrap();
        let below = angle.add_point(2.0, -2.0 * 3.0_f64.sqrt()).unwrap();
        let base = angle.add_line(start, along).unwrap();
        let slanted = angle.add_line(start, below).unwrap();
        angle
            .angle(base, slanted, std::f64::consts::FRAC_PI_3)
            .unwrap();
        assert_jacobian_matches_finite_differences(&angle);
    }

    #[test]
    fn a_four_bar_linkage_keeps_its_mobility() {
        let mut system = SketchSystem2::new();
        let a = system.add_point(0.0, 0.0).unwrap();
        let b = system.add_point(1.0, 1.0).unwrap();
        let c = system.add_point(3.0, 1.0).unwrap();
        let d = system.add_point(4.0, 0.0).unwrap();
        system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
        system.fixed_point(d, Point2::new(4.0, 0.0)).unwrap();
        system.distance(a, b, 2.0).unwrap();
        system.distance(b, c, 2.0).unwrap();
        system.distance(c, d, 2.0).unwrap();

        let report = system.solve(&SolveOptions::default()).unwrap();
        assert!(report.residual <= 1e-11, "residual was {}", report.residual);
        assert_eq!(report.dof, 1);
        assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 1 });
    }

    #[test]
    fn a_symmetric_bracket_converges() {
        let mut system = SketchSystem2::new();
        let top = system.add_point(0.0, 4.0).unwrap();
        let bottom = system.add_point(0.0, -4.0).unwrap();
        let axis = system.add_line(top, bottom).unwrap();
        let left = system.add_point(-1.0, 1.0).unwrap();
        let right = system.add_point(1.1, 0.5).unwrap();
        system.fixed_point(top, Point2::new(0.0, 4.0)).unwrap();
        system.fixed_point(bottom, Point2::new(0.0, -4.0)).unwrap();
        system.symmetric(left, right, axis).unwrap();
        system.distance(left, right, 2.0).unwrap();

        let report = system.solve(&SolveOptions::default()).unwrap();
        assert!(report.residual <= 1e-11, "residual was {}", report.residual);
        let left = system.point(left).unwrap();
        let right = system.point(right).unwrap();
        assert!((left.x + right.x).abs() < 1e-8);
        assert!((left.y - right.y).abs() < 1e-8);
    }

    #[test]
    fn assembly_analytical_jacobians_match_tangent_space_finite_differences() {
        let mut system = AssemblySystem3::new();
        let first = system
            .add_body(Point3::new(0.1, 0.2, 0.3), [0.2, -0.1, 0.3])
            .unwrap();
        let second = system
            .add_body(Point3::new(2.0, 1.0, -0.5), [0.1, 0.2, -0.1])
            .unwrap();
        system
            .fixed_body(first, Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
            .unwrap();
        system
            .coincident_point(
                first,
                Point3::new(1.0, 0.2, 0.1),
                second,
                Point3::new(-1.0, 0.3, 0.4),
            )
            .unwrap();
        system
            .coaxial(
                first,
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                second,
                Point3::new(-2.0, 0.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
            )
            .unwrap();
        system
            .coplanar(
                first,
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                second,
                Point3::new(0.0, -1.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                0.5,
                None,
            )
            .unwrap();
        system
            .distance(
                first,
                Point3::new(0.0, 0.0, 0.0),
                second,
                Point3::new(0.0, 1.0, 0.0),
                2.0,
            )
            .unwrap();
        system
            .angle(
                first,
                Vector3::new(1.0, 0.0, 0.0),
                second,
                Vector3::new(0.0, 0.0, 1.0),
                0.7,
            )
            .unwrap();
        system
            .parallel_axis(
                first,
                Vector3::new(1.0, 0.0, 0.0),
                second,
                Vector3::new(0.0, 1.0, 0.0),
            )
            .unwrap();
        system
            .perpendicular_axis(
                first,
                Vector3::new(1.0, 0.0, 0.0),
                second,
                Vector3::new(0.0, 0.0, 1.0),
            )
            .unwrap();

        let state = AssemblyState {
            values: system.state(),
        };
        let analytic = system.evaluate_state(&state);
        let step = 1e-6;
        for column in 0..state.values.len() {
            let mut plus = state.clone();
            let mut minus = state.clone();
            let mut increment = vec![0.0; state.values.len()];
            increment[column] = step;
            plus.apply_increment(&increment);
            increment[column] = -step;
            minus.apply_increment(&increment);
            let plus_residuals = system.evaluate_state(&plus).residuals;
            let minus_residuals = system.evaluate_state(&minus).residuals;
            for row in 0..analytic.residuals.len() {
                let finite = (plus_residuals[row] - minus_residuals[row]) / (2.0 * step);
                let analytical = analytic.jacobian.get(row, column);
                assert!(
                    (finite - analytical).abs() <= 1e-4 * (1.0 + finite.abs()),
                    "row {row}, column {column}: analytical {analytical}, finite {finite}"
                );
            }
        }
    }

    #[test]
    fn sketch_state_keeps_circle_radius_positive() {
        let mut state = SketchState {
            values: vec![0.0, 0.0, 0.0, 0.0, 1e-12],
            point_count: 1,
        };
        state.apply_increment(&[0.0, 0.0, 0.0, 0.0, -1e-3]);
        assert!(state.values[4] > 0.0);
        assert!(state.values[4].is_finite());
    }

    #[test]
    fn rotation_vector_near_pi_keeps_the_axis_sign() {
        let angle = std::f64::consts::PI - 5e-7;
        let axis = Vector3::new(0.0, 0.0, -1.0);
        let matrix = rotation_increment(axis * angle);
        let vector = rotation_vector_from_matrix(matrix);
        let rebuilt = rotation_increment(Vector3::new(vector[0], vector[1], vector[2]));
        let mut largest = 0.0_f64;
        for (left_row, right_row) in matrix.iter().zip(&rebuilt) {
            for (left, right) in left_row.iter().zip(right_row) {
                largest = largest.max((left - right).abs());
            }
        }
        assert!(largest <= 1e-12, "matrix error was {largest}");
    }

    #[test]
    fn errors_name_the_condition() {
        assert_eq!(
            ConstraintError::check_entity_id(3, 3),
            Err(ConstraintError::InvalidEntityId { id: 3 })
        );
        assert_eq!(
            ConstraintError::check_length(0.0),
            Err(ConstraintError::InvalidLength { value: 0.0 })
        );
        assert_eq!(
            ConstraintError::check_radius(-2.0),
            Err(ConstraintError::InvalidRadius { value: -2.0 })
        );
        assert!(matches!(
            ConstraintError::check_finite("distance", f64::NAN),
            Err(ConstraintError::NonFinite { .. })
        ));
        assert_eq!(ConstraintError::check_length(2.0), Ok(2.0));
    }
}
