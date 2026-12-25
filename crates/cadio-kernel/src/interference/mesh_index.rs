//! Triangle-mesh ray containment indices (`RayGrid`, `TriangleBvh`) and triangle crossing tests.

use crate::tessellate::Triangle;

/// A direction a ray is cast along to decide whether a point is inside a body.
///
/// Chosen with no small integers and no symmetry, so a ray from a grid point does not graze a
/// vertex of an axis-aligned box.
const RAY: [f64; 3] = [0.573_1, 0.617_9, 0.538_7];

/// Whether the containment ray cast from the point crosses this triangle.
pub(super) fn crosses(triangle: &Triangle, point: [f64; 3]) -> bool {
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
    pub(super) fn of(triangles: &[Triangle]) -> RayGrid {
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
    pub(super) fn crossings(&self, point: [f64; 3], triangles: &[Triangle]) -> usize {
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
    pub(super) fn of(triangles: &[Triangle]) -> TriangleBvh {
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

    pub(super) fn crossings(&self, point: [f64; 3], triangles: &[Triangle]) -> usize {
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

pub(super) fn bounds(triangles: &[Triangle]) -> Option<([f64; 3], [f64; 3])> {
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
pub(super) fn meshes_cross(one: &[Triangle], other: &[Triangle]) -> bool {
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
