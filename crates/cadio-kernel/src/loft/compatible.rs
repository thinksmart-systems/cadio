//! Profile compatibility for lofts: harmonize piece counts and align seams.

use super::*;

/// The largest piece count the lcm of the sections may reach before the loft falls back to a
/// common count.
const MAX_LCM: usize = 64;

/// Harmonize every section's net to one piece count and align each seam to the previous section.
pub(super) fn harmonize_nets(
    nets: &mut [Net],
    sections: &[LoftSection],
) -> Result<(), KernelError> {
    if nets.is_empty() {
        return Ok(());
    }
    let target = target_pieces(nets);
    for net in nets.iter_mut() {
        if net.pieces != target {
            *net = subdivide_net(net, target)?;
        }
    }
    // Identical local nets already state the same seam: rotating them would turn an intended
    // twist between drawn sections into a different correspondence instead.
    let already_aligned = nets
        .iter()
        .skip(1)
        .all(|net| net.points == nets[0].points && net.weights == nets[0].weights);
    if !already_aligned {
        align_nets(nets, sections);
    }
    Ok(())
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let next = a % b;
        a = b;
        b = next;
    }
    a
}

fn target_pieces(nets: &[Net]) -> usize {
    let mut lcm = 1usize;
    let mut fits = true;
    for net in nets {
        if net.pieces == 0 {
            fits = false;
            break;
        }
        let divisor = gcd(lcm, net.pieces);
        let Some(factor) = lcm.checked_div(divisor) else {
            fits = false;
            break;
        };
        match factor.checked_mul(net.pieces) {
            Some(value) if value <= MAX_LCM => lcm = value,
            _ => {
                fits = false;
                break;
            }
        }
    }
    if fits && lcm > 0 {
        return lcm;
    }
    nets.iter().map(|net| net.pieces).max().unwrap_or(0).max(16)
}

/// One rational quadratic piece in homogeneous coordinates: `(w x, w y, w)`.
#[derive(Clone, Copy)]
struct Homogeneous {
    x: f64,
    y: f64,
    w: f64,
}

impl Homogeneous {
    fn new(point: Point2, weight: f64) -> Self {
        Self {
            x: point.x * weight,
            y: point.y * weight,
            w: weight,
        }
    }

    fn lerp(self, other: Self, t: f64) -> Self {
        let s = 1.0 - t;
        Self {
            x: self.x * s + other.x * t,
            y: self.y * s + other.y * t,
            w: self.w * s + other.w * t,
        }
    }

    fn point(self) -> Result<Point2, KernelError> {
        if !(self.w.is_finite() && self.w > 0.0) {
            return Err(KernelError::Degenerate {
                what: "a profile's rational weight collapsed during subdivision",
            });
        }
        Ok(Point2::new(self.x / self.w, self.y / self.w))
    }
}

/// Split one homogeneous rational quadratic at `t`, keeping both halves exact.
fn split_piece(piece: [Homogeneous; 3], t: f64) -> ([Homogeneous; 3], [Homogeneous; 3]) {
    let [a0, a1, a2] = piece;
    let b0 = a0.lerp(a1, t);
    let b1 = a1.lerp(a2, t);
    let c0 = b0.lerp(b1, t);
    ([a0, b0, c0], [c0, b1, a2])
}

/// Convert a homogeneous piece into its normalized spatial controls and weight.
///
/// The Mobius reparameterization keeps the three spatial control points and sets the endpoint
/// weights to one, with the middle weight `w1 / sqrt(w0 w2)`, so the curve is unchanged.
fn normalized_piece(piece: [Homogeneous; 3]) -> Result<(Point2, f64, Point2), KernelError> {
    let start = piece[0].point()?;
    let middle = piece[1].point()?;
    let product = piece[0].w * piece[2].w;
    if !(product.is_finite() && product > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a profile's rational weight is not positive and finite",
        });
    }
    let weight = piece[1].w / product.sqrt();
    if !(weight.is_finite() && weight > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a profile's normalized rational weight is not positive and finite",
        });
    }
    Ok((start, weight, middle))
}

/// Subdivide every piece of `net` so the net ends with `target` pieces, preserving its geometry.
fn subdivide_net(net: &Net, target: usize) -> Result<Net, KernelError> {
    if net.pieces == 0 || target < net.pieces {
        return Err(KernelError::Degenerate {
            what: "a profile net cannot be subdivided to fewer pieces than it has",
        });
    }
    let base = target / net.pieces;
    let extra = target % net.pieces;
    let mut points = Vec::with_capacity(2 * target + 1);
    let mut weights = Vec::with_capacity(2 * target + 1);
    for index in 0..net.pieces {
        let count = base + usize::from(index < extra);
        let start = net.points[2 * index];
        let middle = net.points[2 * index + 1];
        let end = net.points[2 * index + 2];
        let w0 = net.weights[2 * index];
        let w1 = net.weights[2 * index + 1];
        let w2 = net.weights[2 * index + 2];
        if !(w0.is_finite() && w1.is_finite() && w2.is_finite() && w0 > 0.0 && w1 > 0.0 && w2 > 0.0)
        {
            return Err(KernelError::Degenerate {
                what: "a profile's rational weights are not positive and finite",
            });
        }
        let mut current = [
            Homogeneous::new(start, w0),
            Homogeneous::new(middle, w1),
            Homogeneous::new(end, w2),
        ];
        for part in 0..count {
            let left = if part + 1 == count {
                current
            } else {
                let remaining = (count - part) as f64;
                let (left, right) = split_piece(current, 1.0 / remaining);
                current = right;
                left
            };
            let (piece_start, mid_weight, piece_middle) = normalized_piece(left)?;
            points.push(piece_start);
            weights.push(1.0);
            points.push(piece_middle);
            weights.push(mid_weight);
        }
    }
    let first = points[0];
    points.push(first);
    weights.push(1.0);
    Ok(Net {
        points,
        weights,
        pieces: target,
    })
}

/// Rotate `net` cyclically by `shift` pieces, keeping its closure point matched to its first.
fn rotated_net(net: &Net, shift: usize) -> Net {
    let pieces = net.pieces;
    let shift = shift % pieces;
    let mut points = Vec::with_capacity(2 * pieces + 1);
    let mut weights = Vec::with_capacity(2 * pieces + 1);
    for index in 0..pieces {
        let at = (index + shift) % pieces;
        points.push(net.points[2 * at]);
        weights.push(net.weights[2 * at]);
        points.push(net.points[2 * at + 1]);
        weights.push(net.weights[2 * at + 1]);
    }
    let first = points[0];
    points.push(first);
    weights.push(weights[0]);
    Net {
        points,
        weights,
        pieces,
    }
}

/// Turn each section in its plane so its seam meets the previous section's seam with the least
/// total squared control-point travel.
fn align_nets(nets: &mut [Net], sections: &[LoftSection]) {
    for index in 1..nets.len() {
        let pieces = nets[index].pieces;
        let previous = &nets[index - 1];
        let previous_lifted: Vec<Point3> = previous
            .points
            .iter()
            .map(|point| sections[index - 1].plane.point_at(point.x, point.y, 0.0))
            .collect();
        let mut best_shift = 0usize;
        let mut best_cost = f64::INFINITY;
        for shift in 0..pieces {
            let candidate = rotated_net(&nets[index], shift);
            let mut cost = 0.0f64;
            for (a, b) in previous_lifted.iter().zip(&candidate.points) {
                let lifted = sections[index].plane.point_at(b.x, b.y, 0.0);
                let dx = a.x - lifted.x;
                let dy = a.y - lifted.y;
                let dz = a.z - lifted.z;
                cost += dx * dx + dy * dy + dz * dz;
            }
            if cost < best_cost {
                best_cost = cost;
                best_shift = shift;
            }
        }
        nets[index] = rotated_net(&nets[index], best_shift);
    }
}
