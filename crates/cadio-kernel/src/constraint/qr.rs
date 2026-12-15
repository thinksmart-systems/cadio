//! Column pivoting for least squares and rank tests.
use super::{DenseMatrix, dot, norm, rank_threshold};

/// R and the pivot order do not depend on Q. Accumulate the orthogonal
/// factor only for a caller that needs the basis or a least-squares solve.
pub(super) fn reduce(
    r: &mut DenseMatrix,
    mut q: Option<&mut DenseMatrix>,
    tolerance: f64,
) -> (Vec<usize>, usize) {
    let rows = r.rows();
    let cols = r.cols();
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
            if let Some(q) = q.as_deref_mut() {
                for row in 0..rows {
                    q.set(row, step, q.get(row, step) * factor);
                }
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
        if let Some(q) = q.as_deref_mut() {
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

    (pivot, rank)
}
