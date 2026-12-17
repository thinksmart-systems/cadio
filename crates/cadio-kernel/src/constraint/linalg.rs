use super::qr;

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
    let mut q = DenseMatrix::identity(matrix.rows());
    let mut r = matrix.clone();
    let (pivot, rank) = qr::reduce(&mut r, Some(&mut q), tolerance);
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
        let (mut independent, rank) = qr::reduce(&mut matrix.transpose(), None, tolerance);
        independent.truncate(rank);
        independent.sort_unstable();
        let dependent = (0..matrix.rows())
            .filter(|row| independent.binary_search(row).is_err())
            .collect();
        Self {
            rank,
            independent,
            dependent,
        }
    }
}

/// The numerical rank of a matrix at a relative threshold.
pub fn matrix_rank(matrix: &DenseMatrix, tolerance: f64) -> usize {
    qr::reduce(&mut matrix.clone(), None, tolerance).1
}
