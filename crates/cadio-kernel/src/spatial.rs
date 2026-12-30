//! A deterministic spatial index and exact geometric predicates.
//!
//! Two pieces of bedrock live here. [`Bvh`] answers which boxes overlap, in an order that
//! depends only on the input, so a broad phase never reorders a downstream result (K0).
//! [`orient2d`], [`orient3d`] and [`in_circle_2d`] decide a sign exactly: their floating-point
//! filter is allowed to be wrong only inside a proven error bound, and the fallback evaluates the
//! determinant in exact expansion arithmetic, so a value that is not zero is never reported as
//! zero and a sign is never reported backwards.

use cadio_model::{Point2, Point3, Vector3};

/// An axis-aligned box in three dimensions, closed on every face.
///
/// `min` and `max` are the corner with the smallest and largest coordinate on each axis; a box
/// where one axis has `min == max` is a slab, a face, or a point, and still counts as closed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb3 {
    pub min: Point3,
    pub max: Point3,
}

impl Aabb3 {
    /// A box from its two corners, which are taken as given.
    pub const fn new(min: Point3, max: Point3) -> Self {
        Self { min, max }
    }

    /// The smallest box containing every point, or `None` for no points.
    pub fn from_points(points: impl IntoIterator<Item = Point3>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        let mut box_ = Self::new(first, first);
        for point in points {
            box_.min = Point3::new(
                box_.min.x.min(point.x),
                box_.min.y.min(point.y),
                box_.min.z.min(point.z),
            );
            box_.max = Point3::new(
                box_.max.x.max(point.x),
                box_.max.y.max(point.y),
                box_.max.z.max(point.z),
            );
        }
        Some(box_)
    }

    /// This box grown by `margin` on every side; a negative margin shrinks it.
    pub fn expanded(self, margin: f64) -> Self {
        Self::new(
            Point3::new(
                self.min.x - margin,
                self.min.y - margin,
                self.min.z - margin,
            ),
            Point3::new(
                self.max.x + margin,
                self.max.y + margin,
                self.max.z + margin,
            ),
        )
    }

    /// The box containing both: the pair's own bounds.
    pub fn union(self, other: Self) -> Self {
        Self::new(
            Point3::new(
                self.min.x.min(other.min.x),
                self.min.y.min(other.min.y),
                self.min.z.min(other.min.z),
            ),
            Point3::new(
                self.max.x.max(other.max.x),
                self.max.y.max(other.max.y),
                self.max.z.max(other.max.z),
            ),
        )
    }

    /// Whether the two boxes share any point, touching faces and edges included.
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    /// Whether the point lies in the box, on a face included.
    pub fn contains_point(&self, point: Point3) -> bool {
        self.min.x <= point.x
            && point.x <= self.max.x
            && self.min.y <= point.y
            && point.y <= self.max.y
            && self.min.z <= point.z
            && point.z <= self.max.z
    }

    /// Whether a ray `origin + t * direction` intersects this box for any `t` in `[0.0, max_t]`.
    pub fn intersects_ray(&self, origin: Point3, direction: Vector3, max_t: f64) -> bool {
        let mut t_min = 0.0_f64;
        let mut t_max = max_t;
        let slabs = [
            (origin.x, direction.x, self.min.x, self.max.x),
            (origin.y, direction.y, self.min.y, self.max.y),
            (origin.z, direction.z, self.min.z, self.max.z),
        ];
        for (o, d, lo, hi) in slabs {
            if d.abs() <= 1e-15 {
                if o < lo || o > hi {
                    return false;
                }
            } else {
                let inv = 1.0 / d;
                let mut t0 = (lo - o) * inv;
                let mut t1 = (hi - o) * inv;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                t_min = t_min.max(t0);
                t_max = t_max.min(t1);
                if t_max < t_min {
                    return false;
                }
            }
        }
        true
    }

    /// The axis with the longest side: `0` for x, `1` for y, `2` for z, with x breaking a tie
    /// before y and y before z.
    pub fn longest_axis(&self) -> usize {
        let x = self.max.x - self.min.x;
        let y = self.max.y - self.min.y;
        let z = self.max.z - self.min.z;
        if x >= y && x >= z {
            0
        } else if y >= z {
            1
        } else {
            2
        }
    }

    /// The length of the box's space diagonal.
    pub fn diagonal(&self) -> f64 {
        let x = self.max.x - self.min.x;
        let y = self.max.y - self.min.y;
        let z = self.max.z - self.min.z;
        (x * x + y * y + z * z).sqrt()
    }

    /// The centre of the box.
    fn centre(&self) -> Point3 {
        Point3::new(
            self.min.x + (self.max.x - self.min.x) * 0.5,
            self.min.y + (self.max.y - self.min.y) * 0.5,
            self.min.z + (self.max.z - self.min.z) * 0.5,
        )
    }
}

/// A bounding volume hierarchy over caller-owned boxes.
///
/// The tree is a median split of the items on their centre's longest axis, with the item index
/// breaking every tie; it is rebuilt from the same items into the same nodes, and every query
/// returns item indices in ascending order.
#[derive(Debug, Clone)]
pub struct Bvh {
    /// Nodes in the order they were built; the root is node `0`.
    nodes: Vec<Node>,
    /// The items, reordered so each leaf's items are one contiguous run.
    items: Vec<Item>,
}

/// One item of a [`Bvh`]: the caller's index and the box that index owns.
type Item = (usize, Aabb3);

#[derive(Debug, Clone)]
struct Node {
    bounds: Aabb3,
    kind: NodeKind,
}

#[derive(Debug, Clone, Copy)]
enum NodeKind {
    /// Items `start..end` of the item list.
    Leaf { start: usize, end: usize },
    /// Two child nodes, by node index.
    Branch { left: usize, right: usize },
}

impl Bvh {
    /// Build the tree over `(index, bounds)` pairs.
    ///
    /// The pairs are ordered by index first, so the same set of items yields the same tree no
    /// matter how the caller's slice was ordered, and boxes with identical centres still split
    /// by index rather than looping forever.
    pub fn build(items: &[(usize, Aabb3)]) -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            items: items.to_vec(),
        };
        tree.items.sort_by_key(|(index, _)| *index);
        if !tree.items.is_empty() {
            let root = tree.build_node(0, tree.items.len());
            debug_assert_eq!(root, 0);
        }
        tree
    }

    fn build_node(&mut self, start: usize, end: usize) -> usize {
        let bounds = self.items[start..end]
            .iter()
            .map(|(_, bounds)| *bounds)
            .reduce(Aabb3::union)
            .unwrap_or_else(|| Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0)));
        let node = self.nodes.len();
        self.nodes.push(Node {
            bounds,
            kind: NodeKind::Leaf { start, end },
        });
        if end - start == 1 {
            return node;
        }
        let centres = Aabb3::from_points(
            self.items[start..end]
                .iter()
                .map(|(_, bounds)| bounds.centre()),
        )
        .unwrap_or(bounds);
        let axis = centres.longest_axis();
        let coordinate = |item: &Item| match axis {
            0 => item.1.centre().x,
            1 => item.1.centre().y,
            _ => item.1.centre().z,
        };
        self.items[start..end].sort_by(|a, b| {
            coordinate(a)
                .total_cmp(&coordinate(b))
                .then_with(|| a.0.cmp(&b.0))
        });
        let middle = start + (end - start) / 2;
        let left = self.build_node(start, middle);
        let right = self.build_node(middle, end);
        self.nodes[node].kind = NodeKind::Branch { left, right };
        node
    }

    /// The indices of every item whose box shares a point with `query`, ascending.
    pub fn query_aabb(&self, query: Aabb3) -> Vec<usize> {
        let mut found = Vec::new();
        if self.nodes.is_empty() {
            return found;
        }
        let mut stack = vec![0];
        while let Some(node) = stack.pop() {
            if !self.nodes[node].bounds.intersects(&query) {
                continue;
            }
            match self.nodes[node].kind {
                NodeKind::Leaf { start, end } => {
                    for (index, bounds) in &self.items[start..end] {
                        if bounds.intersects(&query) {
                            found.push(*index);
                        }
                    }
                }
                NodeKind::Branch { left, right } => {
                    stack.push(left);
                    stack.push(right);
                }
            }
        }
        found.sort_unstable();
        found
    }

    /// The indices of every item whose box intersects the ray `origin + t * direction`
    /// for `0 <= t <= max_t`, returned in ascending order.
    pub fn query_ray(&self, origin: Point3, direction: Vector3, max_t: f64) -> Vec<usize> {
        let mut found = Vec::new();
        if self.nodes.is_empty() || !max_t.is_finite() && max_t != f64::INFINITY || max_t < 0.0 {
            return found;
        }
        let mut stack = vec![0];
        while let Some(node) = stack.pop() {
            if !self.nodes[node]
                .bounds
                .intersects_ray(origin, direction, max_t)
            {
                continue;
            }
            match self.nodes[node].kind {
                NodeKind::Leaf { start, end } => {
                    for (index, bounds) in &self.items[start..end] {
                        if bounds.intersects_ray(origin, direction, max_t) {
                            found.push(*index);
                        }
                    }
                }
                NodeKind::Branch { left, right } => {
                    stack.push(left);
                    stack.push(right);
                }
            }
        }
        found.sort_unstable();
        found
    }

    /// Visit every item whose box shares a point with `query` without allocating. Return `false`
    /// from `visit` to stop traversal early.
    pub fn visit_aabb(&self, query: Aabb3, mut visit: impl FnMut(usize) -> bool) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0usize; 64];
        let mut len = 1usize;
        let mut overflow = Vec::new();
        while len > 0 || !overflow.is_empty() {
            let node = if let Some(n) = overflow.pop() {
                n
            } else {
                len -= 1;
                stack[len]
            };
            if !self.nodes[node].bounds.intersects(&query) {
                continue;
            }
            match self.nodes[node].kind {
                NodeKind::Leaf { start, end } => {
                    for (index, bounds) in &self.items[start..end] {
                        if bounds.intersects(&query) && !visit(*index) {
                            return;
                        }
                    }
                }
                NodeKind::Branch { left, right } => {
                    for child in [left, right] {
                        if len < stack.len() {
                            stack[len] = child;
                            len += 1;
                        } else {
                            overflow.push(child);
                        }
                    }
                }
            }
        }
    }

    /// Visit every item whose box intersects `origin + t * direction` for `0 <= t <= max_t`
    /// without allocating. Return `false` from `visit` to stop traversal early.
    pub fn visit_ray(
        &self,
        origin: Point3,
        direction: Vector3,
        max_t: f64,
        mut visit: impl FnMut(usize) -> bool,
    ) {
        if self.nodes.is_empty() || (!max_t.is_finite() && max_t != f64::INFINITY) || max_t < 0.0 {
            return;
        }
        let mut stack = [0usize; 64];
        let mut len = 1usize;
        let mut overflow = Vec::new();
        while len > 0 || !overflow.is_empty() {
            let node = if let Some(n) = overflow.pop() {
                n
            } else {
                len -= 1;
                stack[len]
            };
            if !self.nodes[node]
                .bounds
                .intersects_ray(origin, direction, max_t)
            {
                continue;
            }
            match self.nodes[node].kind {
                NodeKind::Leaf { start, end } => {
                    for (index, bounds) in &self.items[start..end] {
                        if bounds.intersects_ray(origin, direction, max_t) && !visit(*index) {
                            return;
                        }
                    }
                }
                NodeKind::Branch { left, right } => {
                    for child in [left, right] {
                        if len < stack.len() {
                            stack[len] = child;
                            len += 1;
                        } else {
                            overflow.push(child);
                        }
                    }
                }
            }
        }
    }

    /// Every pair of overlapping item indices, this tree's first, sorted ascending.
    ///
    /// The traversal walks the two trees together and only tests item pairs whose node boxes
    /// overlap, so the result is exactly the brute-force answer.
    pub fn overlap_pairs(&self, other: &Bvh) -> Vec<(usize, usize)> {
        self.overlap_pairs_within(other, 0.0)
    }

    /// Every pair of item indices whose boxes lie within `gap` of each other on every axis,
    /// this tree's first, sorted ascending.
    pub fn overlap_pairs_within(&self, other: &Bvh, gap: f64) -> Vec<(usize, usize)> {
        let mut pairs = Vec::new();
        if self.nodes.is_empty() || other.nodes.is_empty() {
            return pairs;
        }
        let mut stack = vec![(0, 0)];
        while let Some((a, b)) = stack.pop() {
            if !self.nodes[a]
                .bounds
                .expanded(gap)
                .intersects(&other.nodes[b].bounds)
            {
                continue;
            }
            match (self.nodes[a].kind, other.nodes[b].kind) {
                (NodeKind::Leaf { start: sa, end: ea }, NodeKind::Leaf { start: sb, end: eb }) => {
                    for (i, left) in &self.items[sa..ea] {
                        let expanded = left.expanded(gap);
                        for (j, right) in &other.items[sb..eb] {
                            if expanded.intersects(right) {
                                pairs.push((*i, *j));
                            }
                        }
                    }
                }
                (NodeKind::Leaf { .. }, NodeKind::Branch { left, right }) => {
                    stack.push((a, left));
                    stack.push((a, right));
                }
                (NodeKind::Branch { left, right }, NodeKind::Leaf { .. }) => {
                    stack.push((left, b));
                    stack.push((right, b));
                }
                (
                    NodeKind::Branch { left, right },
                    NodeKind::Branch {
                        left: bl,
                        right: br,
                    },
                ) => {
                    if self.nodes[a].bounds.diagonal() >= other.nodes[b].bounds.diagonal() {
                        stack.push((left, b));
                        stack.push((right, b));
                    } else {
                        stack.push((a, bl));
                        stack.push((a, br));
                    }
                }
            }
        }
        pairs.sort_unstable();
        pairs
    }

    /// Every pair of this tree's own items that overlap, as `(i, j)` with `i < j`, sorted.
    pub fn self_overlap_pairs(&self) -> Vec<(usize, usize)> {
        let mut pairs = Vec::new();
        if self.nodes.is_empty() {
            return pairs;
        }
        let mut stack = vec![(0, 0)];
        while let Some((a, b)) = stack.pop() {
            if !self.nodes[a].bounds.intersects(&self.nodes[b].bounds) {
                continue;
            }
            match (self.nodes[a].kind, self.nodes[b].kind) {
                (NodeKind::Leaf { start: sa, end: ea }, NodeKind::Leaf { start: sb, end: eb }) => {
                    if a == b {
                        for x in sa..ea {
                            for y in x + 1..ea {
                                self.push_pair(&mut pairs, self.items[x], self.items[y]);
                            }
                        }
                    } else {
                        for left in &self.items[sa..ea] {
                            for right in &self.items[sb..eb] {
                                self.push_pair(&mut pairs, *left, *right);
                            }
                        }
                    }
                }
                (NodeKind::Branch { left, right }, _) if a == b => {
                    stack.push((left, left));
                    stack.push((left, right));
                    stack.push((right, right));
                }
                (NodeKind::Branch { left, right }, NodeKind::Leaf { .. }) => {
                    stack.push((left, b));
                    stack.push((right, b));
                }
                (NodeKind::Leaf { .. }, NodeKind::Branch { left, right }) => {
                    stack.push((a, left));
                    stack.push((a, right));
                }
                (
                    NodeKind::Branch { left, right },
                    NodeKind::Branch {
                        left: bl,
                        right: br,
                    },
                ) => {
                    if self.nodes[a].bounds.diagonal() >= self.nodes[b].bounds.diagonal() {
                        stack.push((left, b));
                        stack.push((right, b));
                    } else {
                        stack.push((a, bl));
                        stack.push((a, br));
                    }
                }
            }
        }
        pairs.sort_unstable();
        pairs
    }

    fn push_pair(&self, pairs: &mut Vec<(usize, usize)>, left: Item, right: Item) {
        if left.1.intersects(&right.1) {
            let (first, second) = if left.0 < right.0 {
                (left.0, right.0)
            } else {
                (right.0, left.0)
            };
            pairs.push((first, second));
        }
    }
}

/// The error-free sum of two floats: `sum + error == a + b` exactly.
pub fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let b_virtual = sum - a;
    let a_virtual = sum - b_virtual;
    let b_round = b - b_virtual;
    let a_round = a - a_virtual;
    (sum, a_round + b_round)
}

/// [`two_sum`] without the general branch, valid only when `|a| >= |b|`.
pub fn fast_two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let b_virtual = sum - a;
    (sum, b - b_virtual)
}

/// The Veltkamp splitter, `2^27 + 1`.
const SPLITTER: f64 = 134_217_729.0;

/// Split a float into two halves of at most 26 significant bits each.
fn split(a: f64) -> (f64, f64) {
    let doubled = SPLITTER * a;
    let high = doubled - (doubled - a);
    (high, a - high)
}

/// The exact product of two floats as `(product, error)`, where `product + error == a * b`.
///
/// Exact for finite operands whose splitter product does not overflow, which covers every
/// coordinate a body can carry.
pub fn two_product(a: f64, b: f64) -> (f64, f64) {
    let product = a * b;
    let (a_high, a_low) = split(a);
    let (b_high, b_low) = split(b);
    let error = ((a_high * b_high - product) + a_high * b_low + a_low * b_high) + a_low * b_low;
    (product, error)
}

/// Add one term to an expansion, keeping its components non-overlapping and increasing.
///
/// The result's components sum to the exact total; zero components are dropped.
pub fn grow_expansion(expansion: &[f64], term: f64) -> Vec<f64> {
    let mut grown = Vec::with_capacity(expansion.len() + 1);
    let mut carry = term;
    for &component in expansion {
        let (sum, error) = two_sum(carry, component);
        if error != 0.0 {
            grown.push(error);
        }
        carry = sum;
    }
    if carry != 0.0 || grown.is_empty() {
        grown.push(carry);
    }
    grown
}

/// The exact sum of two expansions, as a non-overlapping expansion.
pub fn expansion_sum(left: &[f64], right: &[f64]) -> Vec<f64> {
    let mut sum = left.to_vec();
    for &term in right {
        sum = grow_expansion(&sum, term);
    }
    sum
}

/// Multiply an expansion by one float, exactly.
pub fn scale_expansion(expansion: &[f64], factor: f64) -> Vec<f64> {
    let Some((&first, rest)) = expansion.split_first() else {
        return Vec::new();
    };
    let mut scaled = Vec::with_capacity(2 * expansion.len() + 1);
    let (mut carry, error) = two_product(first, factor);
    if error != 0.0 {
        scaled.push(error);
    }
    for &component in rest {
        let (product, product_error) = two_product(component, factor);
        let (sum, sum_error) = two_sum(carry, product_error);
        if sum_error != 0.0 {
            scaled.push(sum_error);
        }
        let (next, next_error) = fast_two_sum(product, sum);
        if next_error != 0.0 {
            scaled.push(next_error);
        }
        carry = next;
    }
    if carry != 0.0 || scaled.is_empty() {
        scaled.push(carry);
    }
    scaled
}

/// The exact difference `a - b` as a one- or two-component expansion.
fn difference(a: f64, b: f64) -> Vec<f64> {
    let difference = a - b;
    let b_virtual = a - difference;
    let a_virtual = difference + b_virtual;
    let b_round = b_virtual - b;
    let a_round = a - a_virtual;
    let error = a_round + b_round;
    if error == 0.0 {
        vec![difference]
    } else {
        vec![error, difference]
    }
}

/// The exact product of two expansions, as a non-overlapping expansion.
fn expansion_product(left: &[f64], right: &[f64]) -> Vec<f64> {
    let mut product = Vec::new();
    for &factor in right {
        product = expansion_sum(&product, &scale_expansion(left, factor));
    }
    product
}

/// The exact difference of two expansions.
fn expansion_difference(left: &[f64], right: &[f64]) -> Vec<f64> {
    let negated: Vec<f64> = right.iter().map(|component| -component).collect();
    expansion_sum(left, &negated)
}

/// The sign of an expansion, as the leading component that carries it.
///
/// Components are non-overlapping and increasing, so the largest non-zero component carries the
/// sign of the exact total: it can never be rounded away to zero.
fn expansion_sign(expansion: &[f64]) -> f64 {
    expansion
        .iter()
        .rev()
        .find(|&&component| component != 0.0)
        .copied()
        .unwrap_or(0.0)
}

/// `2^-53`, the gap between `1` and the next float.
const EPSILON: f64 = 1.110_223_024_625_156_5e-16;

/// Shewchuk's filter bound for a rounded `orient2d` determinant.
const CCW_ERR_BOUND: f64 = (3.0 + 16.0 * EPSILON) * EPSILON;

/// Shewchuk's filter bound for a rounded `orient3d` determinant.
const O3D_ERR_BOUND: f64 = (7.0 + 56.0 * EPSILON) * EPSILON;

/// Shewchuk's filter bound for a rounded `in_circle_2d` determinant.
const INCIRCLE_ERR_BOUND: f64 = (10.0 + 96.0 * EPSILON) * EPSILON;

pub(crate) fn finite2(a: Point2, b: Point2, c: Point2) -> bool {
    [a, b, c]
        .iter()
        .all(|point| point.x.is_finite() && point.y.is_finite())
}

pub(crate) fn finite3(a: Point3, b: Point3, c: Point3, d: Point3) -> bool {
    [a, b, c, d]
        .iter()
        .all(|point| point.x.is_finite() && point.y.is_finite() && point.z.is_finite())
}

/// The orientation of `a`, `b` and `c`: positive counter-clockwise, negative clockwise, and
/// exactly `0.0` when the three points are collinear.
///
/// The result's magnitude is the determinant's leading component, which always carries its
/// exact sign; only the sign is promised. Non-finite input answers `NaN`.
pub fn orient2d(a: Point2, b: Point2, c: Point2) -> f64 {
    if !finite2(a, b, c) {
        return f64::NAN;
    }
    let acx = a.x - c.x;
    let acy = a.y - c.y;
    let bcx = b.x - c.x;
    let bcy = b.y - c.y;
    let left = acx * bcy;
    let right = bcx * acy;
    let determinant = left - right;
    let permanent = left.abs() + right.abs();
    if determinant.abs() > CCW_ERR_BOUND * permanent {
        return determinant;
    }
    exact_orient2d(a, b, c)
}

fn exact_orient2d(a: Point2, b: Point2, c: Point2) -> f64 {
    let ac = [difference(a.x, c.x), difference(a.y, c.y)];
    let bc = [difference(b.x, c.x), difference(b.y, c.y)];
    let left = expansion_product(&ac[0], &bc[1]);
    let right = expansion_product(&bc[0], &ac[1]);
    expansion_sign(&expansion_difference(&left, &right))
}

/// The sign of `det([a - d, b - d, c - d])`: positive when `a`, `b`, `c` turn counter-clockwise
/// seen from the side opposite `d`, negative the other way, and exactly `0.0` when the four
/// points are coplanar.
///
/// The result's magnitude is the determinant's leading component, which always carries its
/// exact sign; only the sign is promised. Non-finite input answers `NaN`.
pub fn orient3d(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    if !finite3(a, b, c, d) {
        return f64::NAN;
    }
    let ad = [a.x - d.x, a.y - d.y, a.z - d.z];
    let bd = [b.x - d.x, b.y - d.y, b.z - d.z];
    let cd = [c.x - d.x, c.y - d.y, c.z - d.z];
    let bxcy = bd[0] * cd[1];
    let cxby = cd[0] * bd[1];
    let cxay = cd[0] * ad[1];
    let axcy = ad[0] * cd[1];
    let axby = ad[0] * bd[1];
    let bxay = bd[0] * ad[1];
    let determinant = ad[2] * (bxcy - cxby) + bd[2] * (cxay - axcy) + cd[2] * (axby - bxay);
    let permanent = (bxcy.abs() + cxby.abs()) * ad[2].abs()
        + (cxay.abs() + axcy.abs()) * bd[2].abs()
        + (axby.abs() + bxay.abs()) * cd[2].abs();
    if determinant.abs() > O3D_ERR_BOUND * permanent {
        return determinant;
    }
    exact_orient3d(a, b, c, d)
}

fn exact_orient3d(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    let ad = [
        difference(a.x, d.x),
        difference(a.y, d.y),
        difference(a.z, d.z),
    ];
    let bd = [
        difference(b.x, d.x),
        difference(b.y, d.y),
        difference(b.z, d.z),
    ];
    let cd = [
        difference(c.x, d.x),
        difference(c.y, d.y),
        difference(c.z, d.z),
    ];
    let term_a = expansion_product(
        &expansion_difference(
            &expansion_product(&bd[1], &cd[2]),
            &expansion_product(&bd[2], &cd[1]),
        ),
        &ad[0],
    );
    let term_b = expansion_product(
        &expansion_difference(
            &expansion_product(&cd[1], &ad[2]),
            &expansion_product(&cd[2], &ad[1]),
        ),
        &bd[0],
    );
    let term_c = expansion_product(
        &expansion_difference(
            &expansion_product(&ad[1], &bd[2]),
            &expansion_product(&ad[2], &bd[1]),
        ),
        &cd[0],
    );
    expansion_sign(&expansion_sum(&expansion_sum(&term_a, &term_b), &term_c))
}

/// The position of `d` against the circle through `a`, `b` and `c`: positive when `d` is inside
/// a counter-clockwise `a`, `b`, `c`, negative when it is outside, and exactly `0.0` when the
/// four points are cocircular.
///
/// The result's magnitude is the determinant's leading component, which always carries its
/// exact sign; only the sign is promised. Non-finite input answers `NaN`.
pub fn in_circle_2d(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    if !finite2(a, b, c) || !d.x.is_finite() || !d.y.is_finite() {
        return f64::NAN;
    }
    let adx = a.x - d.x;
    let ady = a.y - d.y;
    let bdx = b.x - d.x;
    let bdy = b.y - d.y;
    let cdx = c.x - d.x;
    let cdy = c.y - d.y;
    let a_lift = adx * adx + ady * ady;
    let b_lift = bdx * bdx + bdy * bdy;
    let c_lift = cdx * cdx + cdy * cdy;
    let bxcy = bdx * cdy;
    let cxby = cdx * bdy;
    let cxay = cdx * ady;
    let axcy = adx * cdy;
    let axby = adx * bdy;
    let bxay = bdx * ady;
    let determinant = a_lift * (bxcy - cxby) + b_lift * (cxay - axcy) + c_lift * (axby - bxay);
    let permanent = (bxcy.abs() + cxby.abs()) * a_lift
        + (cxay.abs() + axcy.abs()) * b_lift
        + (axby.abs() + bxay.abs()) * c_lift;
    if determinant.abs() > INCIRCLE_ERR_BOUND * permanent {
        return determinant;
    }
    exact_in_circle_2d(a, b, c, d)
}

fn exact_in_circle_2d(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    let adx = difference(a.x, d.x);
    let ady = difference(a.y, d.y);
    let bdx = difference(b.x, d.x);
    let bdy = difference(b.y, d.y);
    let cdx = difference(c.x, d.x);
    let cdy = difference(c.y, d.y);
    let a_lift = expansion_sum(
        &expansion_product(&adx, &adx),
        &expansion_product(&ady, &ady),
    );
    let b_lift = expansion_sum(
        &expansion_product(&bdx, &bdx),
        &expansion_product(&bdy, &bdy),
    );
    let c_lift = expansion_sum(
        &expansion_product(&cdx, &cdx),
        &expansion_product(&cdy, &cdy),
    );
    let term_a = expansion_product(
        &a_lift,
        &expansion_difference(
            &expansion_product(&bdx, &cdy),
            &expansion_product(&cdx, &bdy),
        ),
    );
    let term_b = expansion_product(
        &b_lift,
        &expansion_difference(
            &expansion_product(&cdx, &ady),
            &expansion_product(&adx, &cdy),
        ),
    );
    let term_c = expansion_product(
        &c_lift,
        &expansion_difference(
            &expansion_product(&adx, &bdy),
            &expansion_product(&bdx, &ady),
        ),
    );
    expansion_sign(&expansion_sum(&expansion_sum(&term_a, &term_b), &term_c))
}

/// Returns `true` when two 3D triangles have exact minimum Euclidean distance `<= margin`.
///
/// Exact for both intersecting and non-intersecting triangles: first tests fast plane separation,
/// then edge-against-triangle intersection (Möller–Trumbore), then the 6 vertex-to-triangle and
/// 9 edge-to-edge squared distances.
pub(crate) fn tris_within_distance(a: [Point3; 3], b: [Point3; 3], margin: f64) -> bool {
    let margin_sq = margin * margin;
    // Fast plane-separation reject.
    for (plane_tri, query_tri) in [(a, b), (b, a)] {
        let e1 = plane_tri[1] - plane_tri[0];
        let e2 = plane_tri[2] - plane_tri[0];
        if let Some(normal) = e1.cross(e2).normalized() {
            let d0 = (query_tri[0] - plane_tri[0]).dot(normal);
            let d1 = (query_tri[1] - plane_tri[0]).dot(normal);
            let d2 = (query_tri[2] - plane_tri[0]).dot(normal);
            if (d0 > margin && d1 > margin && d2 > margin)
                || (d0 < -margin && d1 < -margin && d2 < -margin)
            {
                return false;
            }
        }
    }
    let edges_a = [(a[0], a[1]), (a[1], a[2]), (a[2], a[0])];
    let edges_b = [(b[0], b[1]), (b[1], b[2]), (b[2], b[0])];
    // Any edge piercing the opposite triangle implies distance == 0 <= margin.
    for &(p, q) in &edges_a {
        if segment_intersects_triangle(p, q, b) {
            return true;
        }
    }
    for &(p, q) in &edges_b {
        if segment_intersects_triangle(p, q, a) {
            return true;
        }
    }
    // Minimum distance between non-intersecting triangles is achieved at a vertex-triangle
    // or edge-edge pair.
    for &v in &a {
        if point_triangle_distance_sq(v, b) <= margin_sq {
            return true;
        }
    }
    for &v in &b {
        if point_triangle_distance_sq(v, a) <= margin_sq {
            return true;
        }
    }
    for &(p1, q1) in &edges_a {
        for &(p2, q2) in &edges_b {
            if segment_segment_distance_sq(p1, q1, p2, q2) <= margin_sq {
                return true;
            }
        }
    }
    false
}

fn segment_intersects_triangle(p0: Point3, p1: Point3, tri: [Point3; 3]) -> bool {
    let dir = p1 - p0;
    let e1 = tri[1] - tri[0];
    let e2 = tri[2] - tri[0];
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() <= 1e-15 {
        return false;
    }
    let inv_det = 1.0 / det;
    let s = p0 - tri[0];
    let u = inv_det * s.dot(h);
    if !(-1e-12..=1.0 + 1e-12).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = inv_det * dir.dot(q);
    if v < -1e-12 || u + v > 1.0 + 1e-12 {
        return false;
    }
    let t = inv_det * e2.dot(q);
    (-1e-12..=1.0 + 1e-12).contains(&t)
}

fn point_triangle_distance_sq(p: Point3, tri: [Point3; 3]) -> f64 {
    let [a, b, c] = tri;
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ap.dot(ap);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return bp.dot(bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let diff = p - (a + ab * v);
        return diff.dot(diff);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return cp.dot(cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let diff = p - (a + ac * w);
        return diff.dot(diff);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let diff = p - (b + (c - b) * w);
        return diff.dot(diff);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let diff = p - (a + ab * v + ac * w);
    diff.dot(diff)
}

fn segment_segment_distance_sq(p1: Point3, q1: Point3, p2: Point3, q2: Point3) -> f64 {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t) = if a <= 1e-24 && e <= 1e-24 {
        (0.0, 0.0)
    } else if a <= 1e-24 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-24 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom != 0.0 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    let diff = (p1 + d1 * s) - (p2 + d2 * t);
    diff.dot(diff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visit_aabb_and_visit_ray_match_query_and_support_early_exit() {
        let items: Vec<(usize, Aabb3)> = (0..64)
            .map(|i| {
                let x = (i % 8) as f64 * 2.0;
                let y = (i / 8) as f64 * 2.0;
                (
                    i,
                    Aabb3::new(Point3::new(x, y, 0.0), Point3::new(x + 1.0, y + 1.0, 1.0)),
                )
            })
            .collect();
        let bvh = Bvh::build(&items);

        let query = Aabb3::new(Point3::new(1.5, 1.5, -0.5), Point3::new(6.5, 6.5, 0.5));
        let expected_aabb = bvh.query_aabb(query);
        let mut visited_aabb = Vec::new();
        bvh.visit_aabb(query, |idx| {
            visited_aabb.push(idx);
            true
        });
        visited_aabb.sort_unstable();
        assert_eq!(visited_aabb, expected_aabb);
        assert!(expected_aabb.len() > 2);

        let mut stopped = Vec::new();
        bvh.visit_aabb(query, |idx| {
            stopped.push(idx);
            false
        });
        assert_eq!(stopped.len(), 1);
        assert!(expected_aabb.contains(&stopped[0]));

        let origin = Point3::new(-1.0, 0.5, 0.5);
        let dir = Vector3::new(1.0, 0.35, 0.0);
        let expected_ray = bvh.query_ray(origin, dir, f64::INFINITY);
        let mut visited_ray = Vec::new();
        bvh.visit_ray(origin, dir, f64::INFINITY, |idx| {
            visited_ray.push(idx);
            true
        });
        visited_ray.sort_unstable();
        assert_eq!(visited_ray, expected_ray);
        assert!(!expected_ray.is_empty());
    }
}
