//! Whether two bodies occupy the same space, and how much of it.
//!
//! [`exact_interference`] runs a three-stage exact B-Rep pipeline:
//! 1. Broad-phase: per-face [`Aabb3`] + [`Bvh`] and [`crate::gap::bodies_gap`] (`distance > tol.linear()`
//!    means no interference).
//! 2. Exact boolean: [`crate::fuse::general_fuse`] with [`BooleanOperation::Intersection`] and
//!    analytic [`crate::mass::try_volume`] (touching-only `vol <= tol.linear()^3` returns `None`).
//! 3. Fallback: if `general_fuse` refuses a degenerate/singular pair and interior point sampling
//!    via [`crate::classify::classify_point`] detects genuine overlap, fall back to high-resolution
//!    ray-grid estimation (`fallback_used: true`). Refuse if the grid misses a witnessed overlap.

use cadio_model::{Body, BodyKind, Point3, SurfaceDef, Tolerance, Vector3};

use crate::capability::{BooleanOperation, Capability};
use crate::classify::{PointClassifier, PointLocation, sample_interior_point};
use crate::error::KernelError;
use crate::fuse::general_fuse;
use crate::gap::{BodyFaces, bodies_within_tolerance_indexed};
use crate::mass::try_volume;
use crate::spatial::{Aabb3, Bvh};
use crate::tessellate::Triangle;
use crate::wall::face_box;

/// Exact B-Rep interference result, or a stated ray-grid fallback when the boolean refuses.
#[derive(Clone, Debug, PartialEq)]
pub struct ExactHit {
    /// Shared volume in the document's unit cubed.
    pub overlap_volume: f64,
    /// The exact intersection solid when produced by [`general_fuse`], or `None` on fallback.
    pub shared_body: Option<Body>,
    /// `true` when [`general_fuse`] refused and the ray-grid fallback produced the estimate.
    pub fallback_used: bool,
    /// Grid spacing used when `fallback_used` is `true`, otherwise `None`.
    pub resolution: Option<f64>,
}

/// How much of the overlap a pair shares, and the resolution it was measured at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// An estimate of the shared volume, in the document's unit cubed.
    pub overlap: f64,
    /// The grid spacing the estimate came from: the measurement's resolution.
    pub resolution: f64,
    /// Points of the sample that lie inside both bodies.
    pub samples: usize,
}

/// Samples per axis of the overlap box.
const STEPS: usize = 24;

/// A direction a ray is cast along to decide whether a point is inside a body.
///
/// Chosen with no small integers and no symmetry, so a ray from a grid point does not graze a
/// vertex of an axis-aligned box.
const RAY: [f64; 3] = [0.573_1, 0.617_9, 0.538_7];

/// Whether the containment ray cast from the point crosses this triangle.
fn crosses(triangle: &Triangle, point: [f64; 3]) -> bool {
    let a = [triangle.a.x, triangle.a.y, triangle.a.z];
    let b = [triangle.b.x, triangle.b.y, triangle.b.z];
    let c = [triangle.c.x, triangle.c.y, triangle.c.z];
    // Möller–Trumbore, with the ray's own direction.
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let h = cross(RAY, edge2);
    let det = dot(edge1, h);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = sub(point, a);
    let u = dot(s, h) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = cross(s, edge1);
    let v = dot(RAY, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    dot(edge2, q) * inv > 1e-12
}

/// The triangles the containment ray can hit, indexed by where the point projects across it.
///
/// Seen from across the ray, the ray itself is a point: a triangle can only be crossed when the
/// point's projection falls inside the triangle's. That projection is what the grid bins, so a
/// containment test asks a cell instead of every triangle — the same crossings, the same parity,
/// a fraction of the arithmetic.
#[derive(Clone, Debug)]
pub(crate) struct RayGrid {
    axes: ([f64; 3], [f64; 3]),
    /// The triangles as the ray sees them, in the order of the mesh.
    flat: Vec<[[f64; 2]; 3]>,
    low: [f64; 2],
    cell: [f64; 2],
    cells: [usize; 2],
    buckets: Vec<Vec<u32>>,
}

/// Two axes across the containment ray, so a projection is a pair of dot products.
fn across(ray: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let length = dot(ray, ray).sqrt();
    let direction = [ray[0] / length, ray[1] / length, ray[2] / length];
    let u = cross(direction, [0.0, 0.0, 1.0]);
    let u = normalize(u);
    let v = normalize(cross(direction, u));
    (u, v)
}

fn normalize(a: [f64; 3]) -> [f64; 3] {
    let length = dot(a, a).sqrt();
    [a[0] / length, a[1] / length, a[2] / length]
}

fn project(point: [f64; 3], axes: ([f64; 3], [f64; 3])) -> [f64; 2] {
    [dot(point, axes.0), dot(point, axes.1)]
}

/// Whether the projection holds the point: necessary for the ray to cross the triangle, and
/// decided without a division. A point on the projection's edge passes, so the exact test decides.
fn covers(triangle: [[f64; 2]; 3], point: [f64; 2]) -> bool {
    let side = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let one = side(triangle[0], triangle[1], point);
    let two = side(triangle[1], triangle[2], point);
    let three = side(triangle[2], triangle[0], point);
    let slack = 1e-12;
    !((one < -slack || two < -slack || three < -slack)
        && (one > slack || two > slack || three > slack))
}

/// The cell a projected coordinate falls in, clamped to the grid.
fn cell_of(cell: f64, low: f64, value: f64, cells: usize) -> usize {
    (((value - low) / cell).floor().max(0.0) as usize).min(cells - 1)
}

impl RayGrid {
    fn of(triangles: &[Triangle]) -> RayGrid {
        let axes = across(RAY);
        let flat: Vec<[[f64; 2]; 3]> = triangles
            .iter()
            .map(|triangle| {
                [triangle.a, triangle.b, triangle.c].map(|p| project([p.x, p.y, p.z], axes))
            })
            .collect();
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for corner in flat.iter().flatten() {
            for axis in 0..2 {
                low[axis] = low[axis].min(corner[axis]);
                high[axis] = high[axis].max(corner[axis]);
            }
        }
        if flat.is_empty() || low[0] > high[0] {
            return RayGrid {
                axes,
                flat,
                low: [0.0; 2],
                cell: [1.0; 2],
                cells: [0, 0],
                buckets: Vec::new(),
            };
        }
        // Two cells per triangle, spread over both axes: enough that a cell holds a handful of
        // triangles, few enough that the grid is small beside the mesh itself.
        let side = ((2.0 * (flat.len() as f64).sqrt()).ceil() as usize).clamp(1, 512);
        let cells = [side, side];
        let cell = [0, 1].map(|axis| ((high[axis] - low[axis]) / cells[axis] as f64).max(1e-12));
        let mut buckets = vec![Vec::new(); cells[0] * cells[1]];
        for (index, corner) in flat.iter().enumerate() {
            let mut span = [[0usize; 2]; 2];
            for axis in 0..2 {
                let first = corner.iter().map(|c| c[axis]).fold(f64::INFINITY, f64::min);
                let last = corner
                    .iter()
                    .map(|c| c[axis])
                    .fold(f64::NEG_INFINITY, f64::max);
                span[axis] = [
                    cell_of(cell[axis], low[axis], first, cells[axis]),
                    cell_of(cell[axis], low[axis], last, cells[axis]),
                ];
            }
            for i in span[0][0]..=span[0][1] {
                for j in span[1][0]..=span[1][1] {
                    buckets[i * cells[1] + j].push(index as u32);
                }
            }
        }
        RayGrid {
            axes,
            flat,
            low,
            cell,
            cells,
            buckets,
        }
    }

    /// How many triangles the containment ray from this point crosses.
    ///
    /// The cell gives the triangles whose box can meet the ray, the projection decides which of
    /// them the line can cross at all, and the ray's own test answers the rest — three filters
    /// of increasing cost, all consistent with the one ray.
    fn crossings(&self, point: [f64; 3], triangles: &[Triangle]) -> usize {
        let projected = project(point, self.axes);
        let mut crossings = 0;
        for &index in self.candidates(projected) {
            let index = index as usize;
            if covers(self.flat[index], projected) && crosses(&triangles[index], point) {
                crossings += 1;
            }
        }
        crossings
    }

    /// The triangles whose projection holds this point's: the only ones its ray can cross.
    fn candidates(&self, projected: [f64; 2]) -> &[u32] {
        if self.cells[0] == 0 {
            return &[];
        }
        let mut index = [0usize; 2];
        for axis in 0..2 {
            let where_ = ((projected[axis] - self.low[axis]) / self.cell[axis]).floor();
            if where_ < 0.0 || where_ >= self.cells[axis] as f64 {
                return &[];
            }
            index[axis] = where_ as usize;
        }
        &self.buckets[index[0] * self.cells[1] + index[1]]
    }
}

/// A binary tree over the triangles' own boxes.
///
/// The containment ray descends only into the boxes it meets, so a point costs `log n` box tests and
/// the handful of triangles under its own leaf: the grid next door asks one cell and then filters,
/// which is faster when a cell holds few triangles and slower when the mesh is fine and the ray grazes
/// many cells' worth of triangles.
#[derive(Clone, Debug)]
pub(crate) struct TriangleBvh {
    axes: ([f64; 3], [f64; 3]),
    flat: Vec<[[f64; 2]; 3]>,
    nodes: Vec<BvhNode>,
    order: Vec<u32>,
}

#[derive(Clone, Debug)]
struct BvhNode {
    low: [f64; 3],
    high: [f64; 3],
    /// A leaf holds `len` triangles of `order` from `start`; an inner node holds none.
    start: u32,
    len: u32,
    /// The right child; the left one is the next node in the array.
    right: u32,
}

impl TriangleBvh {
    fn of(triangles: &[Triangle]) -> TriangleBvh {
        let axes = across(RAY);
        let flat: Vec<[[f64; 2]; 3]> = triangles
            .iter()
            .map(|triangle| {
                [triangle.a, triangle.b, triangle.c].map(|p| project([p.x, p.y, p.z], axes))
            })
            .collect();
        let centroids: Vec<[f64; 3]> = triangles
            .iter()
            .map(|triangle| {
                [
                    (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
                    (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
                    (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
                ]
            })
            .collect();
        let mut order: Vec<u32> = (0..triangles.len() as u32).collect();
        let mut nodes = Vec::new();
        if !triangles.is_empty() {
            build_bvh(&mut order, 0, &centroids, triangles, &mut nodes);
        }
        TriangleBvh {
            axes,
            flat,
            nodes,
            order,
        }
    }

    fn crossings(&self, point: [f64; 3], triangles: &[Triangle]) -> usize {
        if self.nodes.is_empty() {
            return 0;
        }
        let projected = project(point, self.axes);
        let mut crossings = 0;
        let mut stack = vec![0u32];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            if !meets_ray(node, point) {
                continue;
            }
            if node.len == 0 {
                stack.push(node.right);
                stack.push(index + 1);
                continue;
            }
            for slot in node.start..node.start + node.len {
                let triangle = self.order[slot as usize] as usize;
                if covers(self.flat[triangle], projected) && crosses(&triangles[triangle], point) {
                    crossings += 1;
                }
            }
        }
        crossings
    }
}

/// The axial slices the ray meets, from the point onward.
fn meets_ray(node: &BvhNode, point: [f64; 3]) -> bool {
    let mut low = 0.0f64;
    let mut high = f64::INFINITY;
    for axis in 0..3 {
        let direction = RAY[axis];
        if direction.abs() < 1e-12 {
            if point[axis] < node.low[axis] || point[axis] > node.high[axis] {
                return false;
            }
            continue;
        }
        let one = (node.low[axis] - point[axis]) / direction;
        let two = (node.high[axis] - point[axis]) / direction;
        low = low.max(one.min(two));
        high = high.min(one.max(two));
        if low > high {
            return false;
        }
    }
    true
}

const LEAF: usize = 8;

/// Split the order at the median centroid of the widest axis, and hand back the node's own index.
///
/// `base` is where this slice sits in the whole order, which is what a leaf records: the recursion
/// works on slices, so a leaf cannot read its own offset off a pointer.
fn build_bvh(
    order: &mut [u32],
    base: u32,
    centroids: &[[f64; 3]],
    triangles: &[Triangle],
    nodes: &mut Vec<BvhNode>,
) -> u32 {
    let index = nodes.len() as u32;
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for &triangle in order.iter() {
        let corners = [
            triangles[triangle as usize].a,
            triangles[triangle as usize].b,
            triangles[triangle as usize].c,
        ];
        for corner in corners {
            let point = [corner.x, corner.y, corner.z];
            for axis in 0..3 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
    }
    nodes.push(BvhNode {
        low,
        high,
        start: base,
        len: order.len() as u32,
        right: 0,
    });
    if order.len() <= LEAF {
        return index;
    }
    let mut widest = 0;
    let mut extent = f64::NEG_INFINITY;
    for axis in 0..3 {
        let span = high[axis] - low[axis];
        if span > extent {
            extent = span;
            widest = axis;
        }
    }
    order.sort_by(|one, two| {
        centroids[*one as usize][widest].total_cmp(&centroids[*two as usize][widest])
    });
    // An inner node keeps no triangles of its own: children only.
    nodes[index as usize].len = 0;
    let middle = order.len() / 2;
    let (left, right) = order.split_at_mut(middle);
    build_bvh(left, base, centroids, triangles, nodes);
    let second = build_bvh(right, base + middle as u32, centroids, triangles, nodes);
    nodes[index as usize].right = second;
    index
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn bounds(triangles: &[Triangle]) -> Option<([f64; 3], [f64; 3])> {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for triangle in triangles {
        for corner in [triangle.a, triangle.b, triangle.c] {
            for (axis, value) in [corner.x, corner.y, corner.z].into_iter().enumerate() {
                low[axis] = low[axis].min(value);
                high[axis] = high[axis].max(value);
            }
        }
    }
    (low[0] <= high[0]).then_some((low, high))
}

/// The box that holds a triangle.
fn triangle_box(triangle: &Triangle) -> ([f64; 3], [f64; 3]) {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for corner in [triangle.a, triangle.b, triangle.c] {
        for (axis, value) in [corner.x, corner.y, corner.z].into_iter().enumerate() {
            low[axis] = low[axis].min(value);
            high[axis] = high[axis].max(value);
        }
    }
    (low, high)
}

fn boxes_meet(one: ([f64; 3], [f64; 3]), other: ([f64; 3], [f64; 3])) -> bool {
    (0..3).all(|axis| one.0[axis] <= other.1[axis] && other.0[axis] <= one.1[axis])
}

/// Whether the segment crosses the triangle, by Möller–Trumbore.
fn segment_crosses(p: [f64; 3], q: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> bool {
    let direction = sub(q, p);
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let h = cross(direction, edge2);
    let det = dot(edge1, h);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = sub(p, a);
    let u = dot(s, h) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let qv = cross(s, edge1);
    let v = dot(direction, qv) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = dot(edge2, qv) * inv;
    (0.0..=1.0).contains(&t)
}

/// Whether the two triangles cross, by testing each one's edges against the other.
fn triangles_cross(one: &Triangle, other: &Triangle) -> bool {
    let first = [one.a, one.b, one.c].map(|p| [p.x, p.y, p.z]);
    let second = [other.a, other.b, other.c].map(|p| [p.x, p.y, p.z]);
    let one_edges = [
        (first[0], first[1]),
        (first[1], first[2]),
        (first[2], first[0]),
    ];
    let other_edges = [
        (second[0], second[1]),
        (second[1], second[2]),
        (second[2], second[0]),
    ];
    for (p, q) in one_edges {
        if segment_crosses(p, q, second[0], second[1], second[2]) {
            return true;
        }
    }
    for (p, q) in other_edges {
        if segment_crosses(p, q, first[0], first[1], first[2]) {
            return true;
        }
    }
    false
}

/// Whether any triangle of one mesh crosses any triangle of the other: the AABB prefilter and
/// the triangle test that decide the pair is worth sampling at all.
fn meshes_cross(one: &[Triangle], other: &[Triangle]) -> bool {
    let boxes_one: Vec<([f64; 3], [f64; 3])> = one.iter().map(triangle_box).collect();
    let boxes_other: Vec<([f64; 3], [f64; 3])> = other.iter().map(triangle_box).collect();
    for (i, first) in one.iter().enumerate() {
        for (j, second) in other.iter().enumerate() {
            if boxes_meet(boxes_one[i], boxes_other[j]) && triangles_cross(first, second) {
                return true;
            }
        }
    }
    false
}

/// Exact B-Rep interference between two bodies.
///
/// Runs AABB/BVH + [`crate::gap::bodies_gap`] broad-phase, exact [`general_fuse`] intersection +
/// [`try_volume`], and falls back to 64³ ray-grid estimation only when `general_fuse`
/// refuses a singular pair that [`crate::classify::classify_point`] confirms has genuine interior overlap.
pub fn exact_interference(
    a: &Body,
    b: &Body,
    tolerance: Tolerance,
) -> Result<Option<ExactHit>, KernelError> {
    Ok(
        exact_interference_inner(&IndexedBody::new(a), &IndexedBody::new(b), tolerance)?
            .map(|(exact, _)| exact),
    )
}

/// Measure each unordered pair in input order using a body-level BVH broad-phase and parallel
/// narrow-phase evaluation. A refusal belongs to its pair.
pub fn exact_interferences<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    tolerance: Tolerance,
) -> impl Iterator<Item = (usize, usize, Result<Option<ExactHit>, KernelError>)> + 'a {
    let bodies: Vec<_> = bodies.into_iter().map(IndexedBody::new).collect();
    let count = bodies.len();
    let candidates = broad_phase_all_pairs(&bodies, tolerance);
    let mut evaluated: std::collections::BTreeMap<
        (usize, usize),
        Result<Option<ExactHit>, KernelError>,
    > = eval_candidate_pairs(&bodies, &candidates, tolerance)
        .into_iter()
        .map(|(i, j, res)| ((i, j), res))
        .collect();
    (0..count)
        .flat_map(move |i| (i + 1..count).map(move |j| (i, j)))
        .map(move |(i, j)| {
            let hit = evaluated.remove(&(i, j)).unwrap_or(Ok(None));
            (i, j, hit)
        })
}

/// Evaluate all unordered pairs of `bodies` using a body-level [`Bvh`] broad-phase and parallel
/// narrow-phase, returning only candidate pairs that produced a hit or error, in deterministic
/// ascending `(i, j)` order.
pub fn exact_interference_all_pairs<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    tolerance: Tolerance,
) -> Vec<(usize, usize, Result<ExactHit, KernelError>)> {
    let bodies: Vec<_> = bodies.into_iter().map(IndexedBody::new).collect();
    if bodies.len() < 2 {
        return Vec::new();
    }
    let candidates = broad_phase_all_pairs(&bodies, tolerance);
    eval_candidate_pairs(&bodies, &candidates, tolerance)
        .into_iter()
        .filter_map(|(i, j, res)| match res {
            Ok(Some(hit)) => Some((i, j, Ok(hit))),
            Ok(None) => None,
            Err(err) => Some((i, j, Err(err))),
        })
        .collect()
}

/// Measure an explicit list of `(i, j)` index pairs into `bodies`, reusing each body's
/// face BVH and separating-plane hull across all pairs.
///
/// Pre-filters pairs with body-level AABB broad-phase, evaluates surviving pairs in parallel
/// across available CPU cores, and restores the original pair order for deterministic output.
pub fn exact_interference_selected_pairs<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    pairs: Vec<(usize, usize)>,
    tolerance: Tolerance,
) -> impl Iterator<Item = (usize, usize, Result<Option<ExactHit>, KernelError>)> + 'a {
    let bodies: Vec<_> = bodies.into_iter().map(IndexedBody::new).collect();
    if pairs.len() <= 1 {
        let results: Vec<_> = pairs
            .into_iter()
            .map(|(i, j)| {
                let hit = exact_interference_inner(&bodies[i], &bodies[j], tolerance);
                (i, j, hit.map(|hit| hit.map(|(exact, _)| exact)))
            })
            .collect();
        return results.into_iter();
    }

    let referenced: Vec<usize> = {
        let mut seen = vec![false; bodies.len()];
        let mut out = Vec::new();
        for &(i, j) in &pairs {
            if let Some(slot) = seen.get_mut(i)
                && !*slot
            {
                *slot = true;
                out.push(i);
            }
            if let Some(slot) = seen.get_mut(j)
                && !*slot
            {
                *slot = true;
                out.push(j);
            }
        }
        out
    };
    warm_body_bounds(&bodies, &referenced, tolerance);

    let tol = tolerance.linear();
    let valid_tol = tol.is_finite()
        && tol > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0;

    let mut active_indices = Vec::new();
    let mut active_pairs = Vec::new();
    for (idx, &(i, j)) in pairs.iter().enumerate() {
        let keep = !valid_tol
            || match (bodies[i].bounds(tolerance), bodies[j].bounds(tolerance)) {
                (Some((box_a, _)), Some((box_b, _))) => box_a.expanded(tol).intersects(box_b),
                _ => true,
            };
        if keep {
            active_indices.push(idx);
            active_pairs.push((i, j));
        }
    }

    let evaluated = eval_candidate_pairs(&bodies, &active_pairs, tolerance);
    let mut results: Vec<(usize, usize, Result<Option<ExactHit>, KernelError>)> =
        pairs.into_iter().map(|(i, j)| (i, j, Ok(None))).collect();
    for (orig_idx, (_, _, hit)) in active_indices.into_iter().zip(evaluated) {
        results[orig_idx].2 = hit;
    }
    results.into_iter()
}

fn warm_body_bounds(bodies: &[IndexedBody<'_>], indices: &[usize], tolerance: Tolerance) {
    if indices.is_empty() {
        return;
    }
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let worker_count = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(indices.len());
        if worker_count > 1 {
            let cursor = std::sync::atomic::AtomicUsize::new(0);
            let cursor_ref = &cursor;
            std::thread::scope(|s| {
                for _ in 0..worker_count {
                    s.spawn(move || {
                        loop {
                            let k = cursor_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if k >= indices.len() {
                                break;
                            }
                            let _ = bodies[indices[k]].bounds(tolerance);
                        }
                    });
                }
            });
            return;
        }
    }
    for &k in indices {
        let _ = bodies[k].bounds(tolerance);
    }
}

fn broad_phase_all_pairs(bodies: &[IndexedBody<'_>], tolerance: Tolerance) -> Vec<(usize, usize)> {
    let count = bodies.len();
    if count < 2 {
        return Vec::new();
    }
    let tol = tolerance.linear();
    if !(tol.is_finite()
        && tol > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return (0..count)
            .flat_map(|i| (i + 1..count).map(move |j| (i, j)))
            .collect();
    }
    let all: Vec<usize> = (0..count).collect();
    warm_body_bounds(bodies, &all, tolerance);

    let half_tol = tol * 0.5;
    let mut bvh_items = Vec::with_capacity(count);
    let mut degenerate = Vec::new();
    for (i, body) in bodies.iter().enumerate() {
        if let Some((aabb, _)) = body.bounds(tolerance) {
            bvh_items.push((i, aabb.expanded(half_tol)));
        } else {
            degenerate.push(i);
        }
    }
    let bvh = Bvh::build(&bvh_items);
    let mut pairs = bvh.self_overlap_pairs();
    if !degenerate.is_empty() {
        for &d in &degenerate {
            for other in 0..count {
                if other != d {
                    pairs.push((d.min(other), d.max(other)));
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
    }
    pairs
}

fn eval_candidate_pairs(
    bodies: &[IndexedBody<'_>],
    pairs: &[(usize, usize)],
    tolerance: Tolerance,
) -> Vec<(usize, usize, Result<Option<ExactHit>, KernelError>)> {
    if pairs.is_empty() {
        return Vec::new();
    }
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let worker_count = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(pairs.len());
        if worker_count > 1 {
            let cursor = std::sync::atomic::AtomicUsize::new(0);
            let cursor_ref = &cursor;
            let mut indexed_results = Vec::with_capacity(pairs.len());
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(worker_count);
                for _ in 0..worker_count {
                    handles.push(s.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = cursor_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if idx >= pairs.len() {
                                break;
                            }
                            let (i, j) = pairs[idx];
                            let hit = exact_interference_inner(&bodies[i], &bodies[j], tolerance)
                                .map(|hit| hit.map(|(exact, _)| exact));
                            local.push((idx, i, j, hit));
                        }
                        local
                    }));
                }
                for handle in handles {
                    if let Ok(local) = handle.join() {
                        indexed_results.extend(local);
                    }
                }
            });
            indexed_results.sort_unstable_by_key(|(idx, _, _, _)| *idx);
            return indexed_results
                .into_iter()
                .map(|(_, i, j, hit)| (i, j, hit))
                .collect();
        }
    }
    pairs
        .iter()
        .map(|&(i, j)| {
            let hit = exact_interference_inner(&bodies[i], &bodies[j], tolerance)
                .map(|hit| hit.map(|(exact, _)| exact));
            (i, j, hit)
        })
        .collect()
}

pub(crate) struct IndexedBody<'a> {
    body: &'a Body,
    bounds: std::sync::OnceLock<Option<(Aabb3, Bvh)>>,
    hull: std::sync::OnceLock<Option<SeparatingHull>>,
    gap_faces: std::sync::OnceLock<BodyFaces<'a>>,
}

impl<'a> IndexedBody<'a> {
    pub(crate) fn new(body: &'a Body) -> Self {
        Self {
            body,
            bounds: std::sync::OnceLock::new(),
            hull: std::sync::OnceLock::new(),
            gap_faces: std::sync::OnceLock::new(),
        }
    }

    pub(crate) fn bounds(&self, tolerance: Tolerance) -> Option<&(Aabb3, Bvh)> {
        self.bounds
            .get_or_init(|| body_bounds_and_bvh(self.body, tolerance))
            .as_ref()
    }

    fn hull(&self) -> Option<&SeparatingHull> {
        self.hull
            .get_or_init(|| SeparatingHull::of(self.body))
            .as_ref()
    }

    pub(crate) fn gap_faces(&self, tolerance: Tolerance) -> &BodyFaces<'a> {
        self.gap_faces
            .get_or_init(|| BodyFaces::of(self.body, tolerance))
    }

    /// Returns `true` when this body and `other` have at least one pair of face AABBs within
    /// `max_distance` or one overall AABB contains the other (zero tessellation broad-phase).
    pub(crate) fn face_bvh_may_be_within(
        &self,
        other: &IndexedBody<'_>,
        tolerance: Tolerance,
        max_distance: f64,
    ) -> bool {
        let (Some((box_a, bvh_a)), Some((box_b, bvh_b))) =
            (self.bounds(tolerance), other.bounds(tolerance))
        else {
            return false;
        };
        if !box_a.expanded(max_distance).intersects(box_b) {
            return false;
        }
        // Multi-shell bodies may have one individual shell contained in the other body even when
        // neither overall AABB contains the other and no face AABBs overlap.
        if (self.body.shells.len() > 1 || other.body.shells.len() > 1) && box_a.intersects(box_b) {
            return true;
        }
        !bvh_a.overlap_pairs_within(bvh_b, max_distance).is_empty()
            || aabb_contains(box_a, box_b, max_distance)
            || aabb_contains(box_b, box_a, max_distance)
    }

    /// Returns `true` when this body and `other` are conservatively proven to be strictly farther
    /// apart than `min_gap` (cannot be in contact or near-gap within `min_gap`).
    pub(crate) fn separated_beyond(&self, other: &IndexedBody<'_>, min_gap: f64) -> bool {
        let (Some(hull_a), Some(hull_b)) = (self.hull(), other.hull()) else {
            return false;
        };
        hull_a.separated_beyond(hull_b, min_gap)
    }
}

pub(crate) fn exact_interference_indexed(
    a: &IndexedBody<'_>,
    b: &IndexedBody<'_>,
    tolerance: Tolerance,
) -> Result<Option<ExactHit>, KernelError> {
    Ok(exact_interference_inner(a, b, tolerance)?.map(|(exact, _)| exact))
}

#[derive(Clone, Copy)]
enum FaceBulge {
    /// Planes (along their normal) and cylinders/cones (along their axis) have zero chordal sag
    /// along the stored unit direction, while curved trim boundaries still carry sag in-plane.
    Axial(Vector3),
    /// General curved surfaces carry a conservative coarse-mesh chordal sag margin.
    Curved,
}

struct SeparatingHull {
    axes: Vec<Vector3>,
    faces: Vec<(FaceBulge, Vec<Point3>)>,
    triangles: Vec<Triangle>,
    shell_probes: Vec<[f64; 3]>,
    tri_bvh: Bvh,
    ray_grid: RayGrid,
}

const SAT_COARSE_TOL: f64 = 1e-2;
const SAT_CURVED_SAG_MARGIN: f64 = 5e-2;

impl SeparatingHull {
    fn of(body: &Body) -> Option<Self> {
        let coarse = Tolerance::stated(SAT_COARSE_TOL, SAT_COARSE_TOL, SAT_COARSE_TOL)?;
        let tess = crate::tessellate::tessellate_faces(body, coarse).ok()?;
        if tess.is_empty() {
            return None;
        }
        let mut axes: Vec<Vector3> = Vec::new();
        let push_axis = |axes: &mut Vec<Vector3>, dir: Vector3| {
            let Some(u) = dir.normalized() else {
                return;
            };
            if axes.len() >= 32 {
                return;
            }
            if !axes
                .iter()
                .any(|existing| existing.dot(u).abs() > 1.0 - 1e-6)
            {
                axes.push(u);
            }
        };
        let mut face_kind = std::collections::BTreeMap::new();
        let mut face_shell = std::collections::BTreeMap::new();
        for (shell_idx, shell) in body.shells.iter().enumerate() {
            for face in &shell.faces {
                face_shell.insert(face.id, shell_idx);
                let kind = match body.surface(face.surface) {
                    Some(SurfaceDef::Plane { normal, .. }) => {
                        push_axis(&mut axes, *normal);
                        normal
                            .normalized()
                            .map_or(FaceBulge::Curved, FaceBulge::Axial)
                    }
                    Some(SurfaceDef::Cylinder { axis, .. } | SurfaceDef::Cone { axis, .. }) => {
                        push_axis(&mut axes, *axis);
                        axis.normalized()
                            .map_or(FaceBulge::Curved, FaceBulge::Axial)
                    }
                    Some(SurfaceDef::Torus { axis, .. }) => {
                        push_axis(&mut axes, *axis);
                        FaceBulge::Curved
                    }
                    _ => FaceBulge::Curved,
                };
                face_kind.insert(face.id, kind);
            }
        }
        let mut faces = Vec::with_capacity(tess.len());
        let mut triangles = Vec::new();
        let mut tri_boxes = Vec::new();
        let mut shell_probe_slots: Vec<Option<[f64; 3]>> = vec![None; body.shells.len()];
        for (fid, tris) in tess {
            if tris.is_empty() {
                continue;
            }
            if let Some(&shell_idx) = face_shell.get(&fid)
                && let Some(slot) = shell_probe_slots.get_mut(shell_idx)
                && slot.is_none()
            {
                let p = tris[0].a;
                *slot = Some([p.x, p.y, p.z]);
            }
            let kind = face_kind.get(&fid).copied().unwrap_or(FaceBulge::Curved);
            let mut pts = Vec::with_capacity(tris.len() * 3);
            for tri in tris {
                pts.push(tri.a);
                pts.push(tri.b);
                pts.push(tri.c);
                let idx = triangles.len();
                let tbox =
                    Aabb3::from_points([tri.a, tri.b, tri.c])?.expanded(SAT_CURVED_SAG_MARGIN);
                tri_boxes.push((idx, tbox));
                triangles.push(tri);
            }
            faces.push((kind, pts));
        }
        if faces.is_empty() {
            return None;
        }
        let mut shell_probes: Vec<[f64; 3]> = shell_probe_slots.into_iter().flatten().collect();
        if shell_probes.is_empty()
            && let Some(t) = triangles.first()
        {
            shell_probes.push([t.a.x, t.a.y, t.a.z]);
        }
        let tri_bvh = Bvh::build(&tri_boxes);
        let ray_grid = RayGrid::of(&triangles);
        Some(Self {
            axes,
            faces,
            triangles,
            shell_probes,
            tri_bvh,
            ray_grid,
        })
    }

    fn any_component_inside(&self, other: &Self) -> bool {
        self.shell_probes
            .iter()
            .any(|&p| other.ray_grid.crossings(p, &other.triangles) % 2 == 1)
    }

    /// Conservative `[min, max]` projection interval of this body along unit axis `axis`.
    fn project(&self, axis: Vector3) -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (kind, pts) in &self.faces {
            let bulge = match kind {
                FaceBulge::Axial(a) if a.dot(axis).abs() > 1.0 - 1e-6 => 0.0,
                FaceBulge::Axial(_) | FaceBulge::Curved => SAT_CURVED_SAG_MARGIN,
            };
            let mut f_lo = f64::INFINITY;
            let mut f_hi = f64::NEG_INFINITY;
            for &p in pts {
                let d = Vector3::from(p).dot(axis);
                if d < f_lo {
                    f_lo = d;
                }
                if d > f_hi {
                    f_hi = d;
                }
            }
            lo = lo.min(f_lo - bulge);
            hi = hi.max(f_hi + bulge);
        }
        (lo, hi)
    }

    /// Returns `true` when either:
    /// 1. A separating plane exists along any candidate axis (disjoint or flush-touching), OR
    /// 2. The conservative triangle-BVH meshes are separated by more than `2 * SAT_CURVED_SAG_MARGIN`
    ///    and neither body is nested inside the other (handles concave/nested clearances like a
    ///    piston inside a bore or a bolt inside a hole in microseconds).
    fn separated_from(&self, other: &Self, tol: f64) -> bool {
        for &axis in self.axes.iter().chain(other.axes.iter()) {
            let (lo_a, hi_a) = self.project(axis);
            let (lo_b, hi_b) = other.project(axis);
            if hi_a <= lo_b + tol || hi_b <= lo_a + tol {
                return true;
            }
        }
        let margin = 2.0 * SAT_CURVED_SAG_MARGIN + tol;
        let any_close_pair =
            self.tri_bvh
                .overlap_pairs(&other.tri_bvh)
                .into_iter()
                .any(|(ia, ib)| {
                    !tris_separated_by_plane(&self.triangles[ia], &other.triangles[ib], margin)
                });
        if !any_close_pair && !self.any_component_inside(other) && !other.any_component_inside(self)
        {
            return true;
        }
        false
    }

    /// Returns `true` when the two bodies are conservatively proven to be strictly farther apart
    /// than `min_gap` (used by `assembly_contact_graph` to cull `DISJOINT` pairs before exact gap).
    fn separated_beyond(&self, other: &Self, min_gap: f64) -> bool {
        for &axis in self.axes.iter().chain(other.axes.iter()) {
            let (lo_a, hi_a) = self.project(axis);
            let (lo_b, hi_b) = other.project(axis);
            if hi_a + min_gap < lo_b || hi_b + min_gap < lo_a {
                return true;
            }
        }
        let margin = 2.0 * SAT_CURVED_SAG_MARGIN + min_gap;
        let any_close_pair = self
            .tri_bvh
            .overlap_pairs_within(&other.tri_bvh, min_gap)
            .into_iter()
            .any(|(ia, ib)| {
                let ta = &self.triangles[ia];
                let tb = &other.triangles[ib];
                crate::spatial::tris_within_distance([ta.a, ta.b, ta.c], [tb.a, tb.b, tb.c], margin)
            });
        if !any_close_pair && !self.any_component_inside(other) && !other.any_component_inside(self)
        {
            return true;
        }
        false
    }
}

/// Conservative plane-separation test between two triangles: returns `true` when all vertices of
/// one triangle lie strictly farther than `margin` on one side of the other triangle's plane.
fn tris_separated_by_plane(a: &Triangle, b: &Triangle, margin: f64) -> bool {
    for (plane_tri, query_tri) in [(a, b), (b, a)] {
        let e1 = plane_tri.b - plane_tri.a;
        let e2 = plane_tri.c - plane_tri.a;
        let Some(normal) = e1.cross(e2).normalized() else {
            continue;
        };
        let d0 = (query_tri.a - plane_tri.a).dot(normal);
        let d1 = (query_tri.b - plane_tri.a).dot(normal);
        let d2 = (query_tri.c - plane_tri.a).dot(normal);
        if (d0 > margin && d1 > margin && d2 > margin)
            || (d0 < -margin && d1 < -margin && d2 < -margin)
        {
            return true;
        }
    }
    false
}

fn exact_interference_inner(
    a: &IndexedBody<'_>,
    b: &IndexedBody<'_>,
    tolerance: Tolerance,
) -> Result<Option<(ExactHit, Option<Hit>)>, KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Intersection),
            "the tolerance is not a positive finite distance",
        ));
    }

    // Stage 1: AABB + BVH broad-phase + exact surface gap.
    let (Some((box_a, bvh_a)), Some((box_b, bvh_b))) = (a.bounds(tolerance), b.bounds(tolerance))
    else {
        return Err(KernelError::Degenerate {
            what: "a body with no faces has no interference with another",
        });
    };

    let (indexed_a, indexed_b) = (a, b);
    let (a, b) = (indexed_a.body, indexed_b.body);
    if !box_a.expanded(tolerance.linear()).intersects(box_b) {
        return Ok(None);
    }
    if bvh_a.overlap_pairs(bvh_b).is_empty()
        && !aabb_contains(box_a, box_b, tolerance.linear())
        && !aabb_contains(box_b, box_a, tolerance.linear())
    {
        return Ok(None);
    }
    // Tight separating-plane broad-phase: eliminates tilted non-overlapping pairs and flush
    // mating faces (zero 3D overlap volume) in microseconds without running exact surface gap
    // or full B-Rep boolean intersection.
    if let (Some(hull_a), Some(hull_b)) = (indexed_a.hull(), indexed_b.hull())
        && hull_a.separated_from(hull_b, tolerance.linear())
    {
        return Ok(None);
    }

    if !bodies_within_tolerance_indexed(
        indexed_a.gap_faces(tolerance),
        indexed_b.gap_faces(tolerance),
        tolerance,
    )? {
        return Ok(None);
    }

    // Stage 2: Exact B-Rep intersection and analytic volume.
    let vol_threshold = tolerance.linear().powi(3);
    match general_fuse(a, b, BooleanOperation::Intersection, tolerance) {
        Ok(res) => {
            if res.body.shells.is_empty() || res.body.shells.iter().all(|s| s.faces.is_empty()) {
                return Ok(None);
            }
            let vol = try_volume(&res.body)?;
            if !vol.is_finite() || vol < 0.0 {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Intersection),
                    "the intersection has no valid volume",
                ));
            }
            if vol > vol_threshold {
                Ok(Some((
                    ExactHit {
                        overlap_volume: vol,
                        shared_body: Some(res.body),
                        fallback_used: false,
                        resolution: None,
                    },
                    None,
                )))
            } else {
                Ok(None)
            }
        }
        Err(_) => {
            // Stage 3: Only fall back when interior point sampling detects genuine overlap.
            if !has_interior_overlap(a, b, *box_a, *box_b, tolerance) {
                return Ok(None);
            }
            // A grid can miss a thin region. Its estimate cannot undo an interior witness.
            let hit = interference_with(a, b, tolerance, FALLBACK_STEPS)?
                .filter(|hit| hit.overlap.is_finite() && hit.overlap > vol_threshold)
                .ok_or_else(|| {
                    KernelError::unsupported(
                        Capability::Boolean(BooleanOperation::Intersection),
                        "interior overlap detected but its volume could not be measured",
                    )
                })?;
            Ok(Some((
                ExactHit {
                    overlap_volume: hit.overlap,
                    shared_body: None,
                    fallback_used: true,
                    resolution: Some(hit.resolution),
                },
                Some(hit),
            )))
        }
    }
}

/// Resolution used for Stage 3 ray-grid fallback when `general_fuse` refuses a singular pair.
const FALLBACK_STEPS: usize = 64;

/// Grid samples per axis used in Stage 3 to detect genuine interior overlap.
const OVERLAP_PROBE_STEPS: usize = 8;

fn body_bounds_and_bvh(body: &Body, tolerance: Tolerance) -> Option<(Aabb3, Bvh)> {
    let mut items = Vec::new();
    let mut overall: Option<Aabb3> = None;
    let mut index = 0usize;
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(surface) = body.surface(face.surface) {
                let bounds = face_box(body, face, surface, tolerance);
                overall = Some(match overall {
                    Some(acc) => acc.union(bounds),
                    None => bounds,
                });
                items.push((index, bounds.expanded(tolerance.linear())));
            }
            index += 1;
        }
    }
    let overall = overall?;
    Some((overall, Bvh::build(&items)))
}

fn aabb_contains(outer: &Aabb3, inner: &Aabb3, margin: f64) -> bool {
    let outer = outer.expanded(margin);
    outer.min.x <= inner.min.x
        && inner.max.x <= outer.max.x
        && outer.min.y <= inner.min.y
        && inner.max.y <= outer.max.y
        && outer.min.z <= inner.min.z
        && inner.max.z <= outer.max.z
}

fn has_interior_overlap(
    a: &Body,
    b: &Body,
    box_a: Aabb3,
    box_b: Aabb3,
    tolerance: Tolerance,
) -> bool {
    if a.kind != BodyKind::Solid || b.kind != BodyKind::Solid {
        return false;
    }

    let left = PointClassifier::new(a, tolerance);
    let right = PointClassifier::new(b, tolerance);
    // Any face interior point of one solid strictly inside the other proves shared interior.
    for (body, other) in [(a, &right), (b, &left)] {
        for face in body.shells.iter().flat_map(|s| &s.faces) {
            if let Some((point, _)) = sample_interior_point(body, face, tolerance)
                && matches!(other.classify(point), Ok(PointLocation::Inside))
            {
                return true;
            }
        }
    }

    // Probe the shared bounding box in case faces are coincident/crossing without face centers inside.
    let low = [
        box_a.min.x.max(box_b.min.x),
        box_a.min.y.max(box_b.min.y),
        box_a.min.z.max(box_b.min.z),
    ];
    let high = [
        box_a.max.x.min(box_b.max.x),
        box_a.max.y.min(box_b.max.y),
        box_a.max.z.min(box_b.max.z),
    ];
    if (0..3).any(|axis| low[axis] >= high[axis]) {
        return false;
    }

    let steps = OVERLAP_PROBE_STEPS;
    for i in 0..steps {
        let x = low[0] + (i as f64 + 0.5) * (high[0] - low[0]) / steps as f64;
        for j in 0..steps {
            let y = low[1] + (j as f64 + 0.5) * (high[1] - low[1]) / steps as f64;
            for k in 0..steps {
                let z = low[2] + (k as f64 + 0.5) * (high[2] - low[2]) / steps as f64;
                let point = Point3::new(x, y, z);
                if matches!(left.classify(point), Ok(PointLocation::Inside))
                    && matches!(right.classify(point), Ok(PointLocation::Inside))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// The shared volume of two bodies, or `None` when they keep their own space.
///
/// Routes through [`exact_interference`] (B-Rep intersection + analytic volume), falling back to
/// the ray-grid estimate only when `general_fuse` refuses a singular pair with genuine overlap.
pub fn interference(a: &Body, b: &Body, tolerance: Tolerance) -> Result<Option<Hit>, KernelError> {
    Ok(
        exact_interference_inner(&IndexedBody::new(a), &IndexedBody::new(b), tolerance)?.map(
            |(exact, fallback_hit)| {
                if let Some(hit) = fallback_hit {
                    hit
                } else {
                    Hit {
                        overlap: exact.overlap_volume,
                        resolution: tolerance.linear(),
                        samples: 1,
                    }
                }
            },
        ),
    )
}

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

#[cfg(test)]
mod tests;
