//! Ray-grid sampled overlap measurement (`Prepared`, `interference_with`, `interference_between`).

use cadio_model::{Body, Tolerance};

use crate::error::KernelError;
use crate::tessellate::Triangle;

use super::Hit;
use super::mesh_index::{RayGrid, TriangleBvh, bounds, meshes_cross};

/// Samples per axis of the overlap box.
const STEPS: usize = 24;

/// The same measurement on a grid of `steps` a side: the resolution it returns says what the estimate
/// is worth, and a curved overlap needs a finer grid than the default to earn a per-cent.
pub fn interference_with(
    a: &Body,
    b: &Body,
    tolerance: Tolerance,
    steps: usize,
) -> Result<Option<Hit>, KernelError> {
    let prepared_a = Prepared::of(a, tolerance)?;
    let prepared_b = Prepared::of(b, tolerance)?;
    Ok(interference_between_at(
        &prepared_a,
        &prepared_b,
        tolerance,
        steps.clamp(4, 256),
    ))
}

/// A body's mesh and the box that holds it, so a check that measures many pairs tessellates each
/// part once instead of once per pair.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub triangles: Vec<Triangle>,
    pub bounds: Option<([f64; 3], [f64; 3])>,
    grid: RayGrid,
    bvh: TriangleBvh,
}

impl Prepared {
    /// Tessellate a body and take its box, and index its triangles along the containment ray.
    pub fn of(body: &Body, tolerance: Tolerance) -> Result<Prepared, KernelError> {
        let triangles = crate::tessellate::tessellate(body, tolerance)?;
        let bounds = bounds(&triangles);
        let grid = RayGrid::of(&triangles);
        let bvh = TriangleBvh::of(&triangles);
        Ok(Prepared {
            triangles,
            bounds,
            grid,
            bvh,
        })
    }

    /// Whether the two indices count the same crossings for a point.
    ///
    /// The grid is the one shipped, because it is measured faster; the tree is kept because the shape
    /// of its answer is independent of the projection, and two indices that disagree would be one of
    /// them being wrong. This is the guard that keeps the second from rotting.
    pub fn indices_agree(&self, point: [f64; 3]) -> bool {
        self.grid.crossings(point, &self.triangles) == self.bvh.crossings(point, &self.triangles)
    }

    /// Whether a point is inside this body, by the parity of the crossings along `RAY`.
    pub fn contains(&self, point: [f64; 3]) -> bool {
        #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
        let use_bvh = std::env::var("CADIO_RAY_INDEX").as_deref() == Ok("bvh");
        #[cfg(not(all(feature = "native", not(target_arch = "wasm32"))))]
        let use_bvh = false;
        let crossings = if use_bvh {
            self.bvh.crossings(point, &self.triangles)
        } else {
            self.grid.crossings(point, &self.triangles)
        };
        crossings % 2 == 1
    }
}

/// The shared volume of two prepared bodies: the same measurement, without tessellating them
/// again.
pub fn interference_between(a: &Prepared, b: &Prepared, tolerance: Tolerance) -> Option<Hit> {
    interference_between_at(a, b, tolerance, STEPS)
}

fn interference_between_at(
    a: &Prepared,
    b: &Prepared,
    tolerance: Tolerance,
    steps: usize,
) -> Option<Hit> {
    let (mesh_a, mesh_b) = (&a.triangles, &b.triangles);
    let (Some(box_a), Some(box_b)) = (a.bounds, b.bounds) else {
        return None;
    };

    // The boxes must meet at all: nothing else can share space.
    let shared = shared_box(box_a, box_b);
    if (0..3).any(|axis| shared.0[axis] >= shared.1[axis]) {
        return None;
    }

    // The surfaces decide where to sample. A crossing pair shares the box its boxes share; a
    // pair whose surfaces never cross is either touching or nested, and nesting is measured in
    // the smaller body's own box.
    if meshes_cross(mesh_a, mesh_b)
        && let Some(hit) = sample(shared.0, shared.1, a, b, tolerance, steps)
    {
        return Some(hit);
    }
    let (low, high) = smaller_box(box_a, box_b);
    sample(low, high, a, b, tolerance, steps)
}

/// The box two bodies' boxes share, or `None` when they do not meet.
fn shared_box(one: ([f64; 3], [f64; 3]), other: ([f64; 3], [f64; 3])) -> ([f64; 3], [f64; 3]) {
    let mut low = [0.0; 3];
    let mut high = [0.0; 3];
    for axis in 0..3 {
        low[axis] = one.0[axis].max(other.0[axis]);
        high[axis] = one.1[axis].min(other.1[axis]);
    }
    (low, high)
}

/// The box of the smaller of two bodies.
fn smaller_box(one: ([f64; 3], [f64; 3]), other: ([f64; 3], [f64; 3])) -> ([f64; 3], [f64; 3]) {
    let extent = |(low, high): ([f64; 3], [f64; 3])| {
        (0..3).map(|axis| high[axis] - low[axis]).product::<f64>()
    };
    if extent(one) <= extent(other) {
        one
    } else {
        other
    }
}

/// Sample a box on a fixed grid and count the points inside both meshes.
fn sample(
    low: [f64; 3],
    high: [f64; 3],
    mesh_a: &Prepared,
    mesh_b: &Prepared,
    tolerance: Tolerance,
    steps: usize,
) -> Option<Hit> {
    if (0..3).any(|axis| low[axis] >= high[axis]) {
        return None;
    }
    let spacing = (0..3)
        .map(|axis| (high[axis] - low[axis]) / steps as f64)
        .fold(0.0, f64::max)
        .max(tolerance.linear());
    let mut inside_both = 0usize;
    for i in 0..steps {
        for j in 0..steps {
            for k in 0..steps {
                let point = [
                    low[0] + (i as f64 + 0.5) * spacing_for(low[0], high[0], steps),
                    low[1] + (j as f64 + 0.5) * spacing_for(low[1], high[1], steps),
                    low[2] + (k as f64 + 0.5) * spacing_for(low[2], high[2], steps),
                ];
                if mesh_a.contains(point) && mesh_b.contains(point) {
                    inside_both += 1;
                }
            }
        }
    }
    if inside_both == 0 {
        return None;
    }
    let volume = (0..3).map(|axis| high[axis] - low[axis]).product::<f64>();
    let total = (steps * steps * steps) as f64;
    Some(Hit {
        overlap: volume * (inside_both as f64 / total),
        resolution: spacing,
        samples: inside_both,
    })
}

fn spacing_for(low: f64, high: f64, steps: usize) -> f64 {
    (high - low) / steps as f64
}
