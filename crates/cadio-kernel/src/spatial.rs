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
