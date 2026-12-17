//! Judges for the deterministic spatial index and the exact geometric predicates.
//!
//! The index judges compare every accelerated answer with the brute-force answer over the same
//! boxes, so a false negative or a false positive fails the same assertion. The predicate judges
//! are adversarial: each one first shows the plain `f64` determinant giving a wrong answer or
//! zero, then requires the exact predicate to give the true sign.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::time::Instant;

use cadio_kernel::spatial::{
    Aabb3, Bvh, fast_two_sum, in_circle_2d, orient2d, orient3d, two_product, two_sum,
};
use cadio_model::{Point2, Point3};

// ---------------------------------------------------------------- helpers

/// The next float above `1e8`, the gap between neighbouring coordinates at that offset.
fn ulp_at_1e8() -> f64 {
    (1e8f64).next_up() - 1e8
}

fn point2(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn point3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn sign(value: f64) -> f64 {
    if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// A deterministic linear congruential generator, so a judge fails the same way twice.
struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / (1u64 << 53) as f64
    }

    fn range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }
}

fn box_at(x: f64, y: f64, z: f64, half: f64) -> Aabb3 {
    Aabb3::new(
        point3(x - half, y - half, z - half),
        point3(x + half, y + half, z + half),
    )
}

fn brute_query(items: &[(usize, Aabb3)], query: Aabb3) -> Vec<usize> {
    let mut found: Vec<usize> = items
        .iter()
        .filter(|(_, bounds)| bounds.intersects(&query))
        .map(|(index, _)| *index)
        .collect();
    found.sort_unstable();
    found
}

fn brute_overlap(left: &[(usize, Aabb3)], right: &[(usize, Aabb3)]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for (i, a) in left {
        for (j, b) in right {
            if a.intersects(b) {
                pairs.push((*i, *j));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

fn brute_self_overlap(items: &[(usize, Aabb3)]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for (position, (i, a)) in items.iter().enumerate() {
        for (j, b) in &items[position + 1..] {
            if a.intersects(b) {
                let pair = if i < j { (*i, *j) } else { (*j, *i) };
                pairs.push(pair);
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

// ---------------------------------------------------------------- the box

#[test]
fn a_box_is_closed_on_every_face() {
    let unit = Aabb3::from_points([
        point3(0.0, 0.0, 0.0),
        point3(1.0, 2.0, 3.0),
        point3(-1.0, 1.0, 1.5),
    ])
    .expect("three points make a box");
    assert_eq!(unit.min, point3(-1.0, 0.0, 0.0));
    assert_eq!(unit.max, point3(1.0, 2.0, 3.0));
    assert!(Aabb3::from_points([]).is_none());

    // A point on a face, and one on an edge, are inside a closed box.
    assert!(unit.contains_point(point3(-1.0, 0.0, 0.0)));
    assert!(unit.contains_point(point3(-1.0, 2.0, 3.0)));
    assert!(!unit.contains_point(point3(-1.000_1, 1.0, 1.0)));

    // Touching boxes overlap; separated ones do not.
    let right = Aabb3::new(point3(1.0, 0.0, 0.0), point3(2.0, 2.0, 3.0));
    let apart = Aabb3::new(point3(1.000_1, 0.0, 0.0), point3(2.0, 2.0, 3.0));
    assert!(unit.intersects(&right));
    assert!(right.intersects(&unit));
    assert!(!unit.intersects(&apart));

    // The longest axis breaks a tie x before y before z.
    let cube = box_at(0.0, 0.0, 0.0, 1.0);
    assert_eq!(cube.longest_axis(), 0);
    let tall = Aabb3::new(point3(0.0, 0.0, 0.0), point3(1.0, 2.0, 1.0));
    assert_eq!(tall.longest_axis(), 1);
    let deep = Aabb3::new(point3(0.0, 0.0, 0.0), point3(1.0, 1.0, 2.0));
    assert_eq!(deep.longest_axis(), 2);

    assert!((cube.diagonal() - 12.0f64.sqrt()).abs() < 1e-15);
    assert_eq!(
        cube.union(box_at(2.0, 0.0, 0.0, 1.0)).max,
        point3(3.0, 1.0, 1.0)
    );
    assert_eq!(
        cube.expanded(0.5).min,
        point3(-1.5, -1.5, -1.5),
        "a margin grows every side"
    );
}

// ---------------------------------------------------------------- the index

#[test]
fn bvh_agrees_with_brute_force_on_lcg_boxes() {
    let mut rng = Lcg::new(0x5eed_1234);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for index in 0..120usize {
        let half = rng.range(0.05, 1.5);
        left.push((
            index,
            box_at(
                rng.range(-4.0, 4.0),
                rng.range(-4.0, 4.0),
                rng.range(-4.0, 4.0),
                half,
            ),
        ));
    }
    for index in 1000..1_120usize {
        let half = rng.range(0.05, 1.5);
        right.push((
            index,
            box_at(
                rng.range(-4.0, 4.0),
                rng.range(-4.0, 4.0),
                rng.range(-4.0, 4.0),
                half,
            ),
        ));
    }

    let left_tree = Bvh::build(&left);
    let right_tree = Bvh::build(&right);
    assert_eq!(
        left_tree.overlap_pairs(&right_tree),
        brute_overlap(&left, &right),
        "every overlap pair, and no pair that does not overlap"
    );
    assert_eq!(
        left_tree.self_overlap_pairs(),
        brute_self_overlap(&left),
        "every self overlap, once, as i < j"
    );
    for (_, query) in left.iter().take(20) {
        assert_eq!(left_tree.query_aabb(*query), brute_query(&left, *query));
    }
    for _ in 0..20 {
        let query = box_at(
            rng.range(-4.0, 4.0),
            rng.range(-4.0, 4.0),
            rng.range(-4.0, 4.0),
            rng.range(0.05, 1.5),
        );
        assert_eq!(left_tree.query_aabb(query), brute_query(&left, query));
    }
}

#[test]
fn bvh_agrees_with_brute_force_on_touching_grid_boxes() {
    // Integer grid boxes share faces and edges, so every neighbour is a boundary touch that a
    // half-open comparison would drop.
    let mut items = Vec::new();
    for x in 0..6i64 {
        for y in 0..6i64 {
            for z in 0..3i64 {
                let index = (x * 100 + y * 10 + z) as usize;
                items.push((
                    index,
                    Aabb3::new(
                        point3(x as f64, y as f64, z as f64),
                        point3(x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0),
                    ),
                ));
            }
        }
    }
    let tree = Bvh::build(&items);
    assert_eq!(tree.self_overlap_pairs(), brute_self_overlap(&items));
    assert_eq!(tree.overlap_pairs(&tree), brute_overlap(&items, &items));
    let corner = Aabb3::new(point3(-0.0, 0.0, 0.0), point3(1.0, 1.0, 1.0));
    assert_eq!(tree.query_aabb(corner), brute_query(&items, corner));
}

#[test]
fn bvh_is_deterministic() {
    let mut rng = Lcg::new(0xabc_def);
    let items: Vec<(usize, Aabb3)> = (0..200)
        .map(|index| {
            (
                index,
                box_at(
                    rng.range(-3.0, 3.0),
                    rng.range(-3.0, 3.0),
                    rng.range(-3.0, 3.0),
                    rng.range(0.01, 1.0),
                ),
            )
        })
        .collect();
    let first = Bvh::build(&items);
    let second = Bvh::build(&items);
    assert_eq!(
        format!("{first:?}"),
        format!("{second:?}"),
        "the same items build the same tree, node for node"
    );
    assert_eq!(first.overlap_pairs(&second), brute_overlap(&items, &items));
    assert_eq!(
        first.self_overlap_pairs(),
        second.self_overlap_pairs(),
        "the same tree answers in the same order"
    );

    // The caller's slice order is not part of the input: the same set of items, shuffled, is
    // still the same tree.
    let mut shuffled = items.clone();
    shuffled.reverse();
    assert_eq!(format!("{first:?}"), format!("{:?}", Bvh::build(&shuffled)));
}

#[test]
fn bvh_handles_empty_single_and_coincident_boxes() {
    let empty = Bvh::build(&[]);
    assert!(empty.query_aabb(box_at(0.0, 0.0, 0.0, 1.0)).is_empty());
    assert!(empty.self_overlap_pairs().is_empty());
    assert!(empty.overlap_pairs(&empty).is_empty());

    let single = Bvh::build(&[(7, box_at(0.0, 0.0, 0.0, 1.0))]);
    assert_eq!(single.query_aabb(box_at(0.0, 0.0, 0.0, 2.0)), vec![7]);
    assert!(single.query_aabb(box_at(5.0, 0.0, 0.0, 1.0)).is_empty());
    assert!(
        single.self_overlap_pairs().is_empty(),
        "no pair with itself"
    );
    assert_eq!(single.overlap_pairs(&single), vec![(7, 7)]);

    // Coincident boxes have identical centres; the split must fall back to the item index
    // instead of looping, and every pair overlaps.
    let coincident: Vec<(usize, Aabb3)> = (0..16)
        .map(|index| (index, box_at(1.0, 2.0, 3.0, 0.5)))
        .collect();
    let tree = Bvh::build(&coincident);
    let all_pairs: Vec<(usize, usize)> = (0..16)
        .flat_map(|i| ((i + 1)..16).map(move |j| (i, j)))
        .collect();
    assert_eq!(tree.self_overlap_pairs(), all_pairs);
    assert_eq!(
        tree.query_aabb(box_at(1.0, 2.0, 3.0, 0.5)),
        (0..16usize).collect::<Vec<_>>()
    );
}

#[test]
fn bvh_scales_where_brute_force_does_not() {
    // 2,000 disjoint boxes: the pair search must find nothing without touching every pair.
    let mut items = Vec::new();
    for index in 0..2_000usize {
        let x = (index % 50) as f64 * 4.0;
        let y = ((index / 50) % 40) as f64 * 4.0;
        items.push((index, box_at(x, y, 0.0, 0.5)));
    }

    let start = Instant::now();
    let tree = Bvh::build(&items);
    let built = start.elapsed();

    let start = Instant::now();
    let mut hits = 0;
    for (_, query) in &items {
        hits += tree.query_aabb(*query).len();
    }
    let queried = start.elapsed();

    let start = Instant::now();
    let pairs = tree.self_overlap_pairs();
    let paired = start.elapsed();

    let start = Instant::now();
    let brute = brute_self_overlap(&items);
    let brute_time = start.elapsed();

    println!(
        "bvh: 2000 disjoint boxes built in {built:?}, 2000 point queries in {queried:?}; \
         self-pair search in {paired:?} -> {} pairs",
        pairs.len()
    );
    println!(
        "brute force: 1,999,000 self checks in {brute_time:?} -> {} pairs",
        brute.len()
    );
    assert_eq!(
        pairs, brute,
        "the index finds exactly the brute-force pairs"
    );
    assert!(pairs.is_empty(), "disjoint boxes share no point");
    assert_eq!(hits, 2_000, "each query finds its own box");

    // The dense worst case: 300 coincident boxes are 44,850 overlapping pairs.
    let dense: Vec<(usize, Aabb3)> = (0..300)
        .map(|index| (index, box_at(0.0, 0.0, 0.0, 1.0)))
        .collect();
    let dense_tree = Bvh::build(&dense);
    let start = Instant::now();
    let dense_pairs = dense_tree.self_overlap_pairs();
    println!(
        "bvh: 300 coincident boxes -> {} pairs in {:?} (brute force would test 44,850)",
        dense_pairs.len(),
        start.elapsed()
    );
    assert_eq!(dense_pairs.len(), 300 * 299 / 2);
    assert_eq!(dense_pairs, brute_self_overlap(&dense));
}

// ---------------------------------------------------------------- the error-free transforms

#[test]
fn error_free_transforms_are_exact_on_extreme_mantissas() {
    // 2^27 + 1 squared is 2^54 + 2^28 + 1, which needs 55 bits: the product alone cannot hold
    // it, and the error term must be exactly the lost unit.
    let splitter = 134_217_729.0;
    let (product, error) = two_product(splitter, splitter);
    assert_eq!(product, 18_014_398_777_917_440.0);
    assert_eq!(error, 1.0, "the unit the product dropped");

    let base = 1e8 + 1.0;
    let (product, error) = two_product(base, base);
    assert_eq!(product, 10_000_000_200_000_000.0);
    assert_eq!(error, 1.0);

    // A sum that loses the small addend keeps it in the error term.
    assert_eq!(two_sum(1e16, 1.0), (1e16, 1.0));
    assert_eq!(two_sum(1.0, 1e-300), (1.0, 1e-300));
    assert_eq!(fast_two_sum(1e16, 1.0), (1e16, 1.0));
    assert_eq!(fast_two_sum(1.0, 1e-300), (1.0, 1e-300));
    // 0.1 + 0.2 is the canonical case: the exact error is representable.
    let (sum, error) = two_sum(0.1, 0.2);
    assert_eq!(sum, 0.300_000_000_000_000_04);
    assert_eq!(error, -2.775_557_561_562_891_4e-17);
}

// ---------------------------------------------------------------- the predicates

/// The determinant a plain `f64` computation writes down.
fn naive_orient2d(a: Point2, b: Point2, c: Point2) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn naive_orient3d(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    let adx = a.x - d.x;
    let ady = a.y - d.y;
    let adz = a.z - d.z;
    let bdx = b.x - d.x;
    let bdy = b.y - d.y;
    let bdz = b.z - d.z;
    let cdx = c.x - d.x;
    let cdy = c.y - d.y;
    let cdz = c.z - d.z;
    adx * (bdy * cdz - bdz * cdy) + bdx * (cdy * adz - cdz * ady) + cdx * (ady * bdz - adz * bdy)
}

fn naive_in_circle_2d(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    let adx = a.x - d.x;
    let ady = a.y - d.y;
    let bdx = b.x - d.x;
    let bdy = b.y - d.y;
    let cdx = c.x - d.x;
    let cdy = c.y - d.y;
    let a_lift = adx * adx + ady * ady;
    let b_lift = bdx * bdx + bdy * bdy;
    let c_lift = cdx * cdx + cdy * cdy;
    a_lift * (bdx * cdy - cdx * bdy)
        + b_lift * (cdx * ady - adx * cdy)
        + c_lift * (adx * bdy - bdx * ady)
}

#[test]
fn orient2d_is_exact_where_plain_f64_is_not() {
    let ulp = ulp_at_1e8();
    let a = point2(0.0, 0.0);
    let b = point2(1e8, 1e8);

    // Moving `c` along the line by a few ulps leaves a determinant of -1e8 * ulp, which is far
    // below the rounding error of the two 1e16 products; plain f64 reports "collinear".
    for steps in [2.0, 10.0] {
        let c = point2(1e8 + steps * ulp, 1e8 + (steps - 1.0) * ulp);
        assert_eq!(
            naive_orient2d(a, b, c),
            0.0,
            "the plain determinant is blind"
        );
        assert!(
            orient2d(a, b, c) < 0.0,
            "c is below the line through a and b"
        );
    }

    // The same configuration mirrored above the line turns the other way.
    let c = point2(1e8 + ulp, 1e8 + 2.0 * ulp);
    assert_eq!(naive_orient2d(a, b, c), 0.0);
    assert!(orient2d(a, b, c) > 0.0, "c is above the line");

    // A point exactly on the line is reported as exactly zero, not as a rounded residue.
    let on_line = point2(1e8 + 3.0 * ulp, 1e8 + 3.0 * ulp);
    assert_eq!(naive_orient2d(a, b, on_line), 0.0);
    assert_eq!(orient2d(a, b, on_line), 0.0);
}

#[test]
fn orient3d_is_exact_where_plain_f64_is_not() {
    // Four points at a 1e8 offset, with `d` a hair off the plane through the other three: the
    // determinant is far below the rounding error of products near 1e16.
    let a = point3(1e8, 1e8, 1e8);

    let b = point3(96_326_954.2, 106_482_154.5, 109_029_729.2);
    let c = point3(101_180_150.8, 102_709_919.3, 104_472_893.3);
    let d = point3(
        99_278_257.398_014_87,
        104_188_200.488_447_22,
        106_258_647.483_570_25,
    );
    assert!(
        naive_orient3d(a, b, c, d) > 0.0,
        "plain f64 calls d counter-clockwise of the plane"
    );
    assert!(
        orient3d(a, b, c, d) < 0.0,
        "exactly, d lies on the other side of the plane"
    );

    // A second configuration where plain f64 loses the determinant to zero entirely.
    let b = point3(109_701_708.7, 105_978_159.3, 97_684_039.9);
    let c = point3(96_060_214.9, 106_292_196.7, 103_192_973.0);
    let d = point3(
        101_853_082.538_744_23,
        106_158_840.550_117_4,
        100_853_601.612_462_01,
    );
    assert_eq!(naive_orient3d(a, b, c, d), 0.0, "plain f64 is blind");
    assert!(
        orient3d(a, b, c, d) < 0.0,
        "exactly, the four are not coplanar"
    );
}

#[test]
fn in_circle_2d_is_exact_where_plain_f64_is_not() {
    // A circle of radius 1e8 centred at (1e8, 1e8): the three vertices sit at its top, right and
    // left, and `d` is moved one ulp across the bottom point. Plain f64 picks the wrong side.
    let ulp = ulp_at_1e8();
    let a = point2(2e8, 1e8);
    let b = point2(1e8, 2e8);
    let c = point2(0.0, 1e8);

    let below = point2(1e8, -2.0 * ulp);
    assert!(
        naive_in_circle_2d(a, b, c, below) > 0.0,
        "plain f64 calls a point below the circle inside"
    );
    assert!(
        in_circle_2d(a, b, c, below) < 0.0,
        "exactly, the point is outside the circle"
    );

    let above = point2(1e8, 2.0 * ulp);
    assert!(
        naive_in_circle_2d(a, b, c, above) < 0.0,
        "plain f64 calls a point inside the circle outside"
    );
    assert!(
        in_circle_2d(a, b, c, above) > 0.0,
        "exactly, the point is inside the circle"
    );
}

#[test]
fn exact_degeneracies_report_zero() {
    // Collinear: small, and at an offset where differences and products cancel.
    assert_eq!(
        orient2d(point2(0.0, 0.0), point2(2.0, 2.0), point2(5.0, 5.0)),
        0.0
    );
    assert_eq!(
        orient2d(
            point2(1e8, 1e8),
            point2(1e8 + 1.0, 1e8 + 1.0),
            point2(0.0, 0.0)
        ),
        0.0
    );

    // Coplanar: the z = 0 plane, and a tilted plane through 1e8-sized coordinates.
    let flat = [
        point3(0.0, 0.0, 0.0),
        point3(1.0, 0.0, 0.0),
        point3(0.0, 1.0, 0.0),
        point3(2.0, 3.0, 0.0),
    ];
    assert_eq!(orient3d(flat[0], flat[1], flat[2], flat[3]), 0.0);
    let tilted = [
        point3(1e8, 0.0, 1e8),
        point3(0.0, 1e8, 1e8),
        point3(1e8, 1e8, 2e8),
        point3(0.5e8, 0.5e8, 1e8),
    ];
    assert_eq!(orient3d(tilted[0], tilted[1], tilted[2], tilted[3]), 0.0);

    // Cocircular: the unit circle, and the 1e8 circle at its offset.
    assert_eq!(
        in_circle_2d(
            point2(0.0, 0.0),
            point2(1.0, 0.0),
            point2(0.0, 1.0),
            point2(1.0, 1.0)
        ),
        0.0
    );
    assert_eq!(
        in_circle_2d(
            point2(2e8, 1e8),
            point2(1e8, 2e8),
            point2(0.0, 1e8),
            point2(1e8, 0.0)
        ),
        0.0
    );
}

#[test]
fn signs_are_antisymmetric_under_vertex_swaps() {
    let mut rng = Lcg::new(0x1a2b_3c4d);
    for _ in 0..50 {
        let a = point2(rng.range(-1e8, 1e8), rng.range(-1e8, 1e8));
        let b = point2(rng.range(-1e8, 1e8), rng.range(-1e8, 1e8));
        let c = point2(rng.range(-1e8, 1e8), rng.range(-1e8, 1e8));
        let forward = sign(orient2d(a, b, c));
        assert_eq!(sign(orient2d(a, c, b)), -forward, "one swap turns the sign");
        assert_eq!(sign(orient2d(b, c, a)), forward, "a cycle keeps it");
        assert_eq!(sign(orient2d(c, a, b)), forward);

        let a = point3(
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
        );
        let b = point3(
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
        );
        let c = point3(
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
        );
        let d = point3(
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
            rng.range(-1e8, 1e8),
        );
        let base = sign(orient3d(a, b, c, d));
        if base == 0.0 {
            continue;
        }
        assert_eq!(sign(orient3d(b, a, c, d)), -base);
        assert_eq!(sign(orient3d(a, c, b, d)), -base);
        assert_eq!(sign(orient3d(a, b, d, c)), -base);

        let a = point2(rng.range(-1e8, 1e8), rng.range(-1e8, 1e8));
        let b = point2(rng.range(-1e8, 1e8), rng.range(-1e8, 1e8));
        let c = point2(rng.range(-1e8, 1e8), rng.range(-1e8, 1e8));
        let d = point2(rng.range(-1e8, 1e8), rng.range(-1e8, 1e8));
        let base = sign(in_circle_2d(a, b, c, d));
        if base == 0.0 {
            continue;
        }
        assert_eq!(sign(in_circle_2d(b, a, c, d)), -base);
        assert_eq!(sign(in_circle_2d(a, c, b, d)), -base);
    }
}

#[test]
fn signs_are_invariant_under_scale() {
    let scales = [1e-6, 1e-3, 1e-1, 1.0, 1e2, 1e4, 1e6, 1e8];

    let a = point2(0.0, 0.0);
    let b = point2(1.0, 0.25);
    let c = point2(0.5, 1.0);
    let base = sign(orient2d(a, b, c));
    assert_eq!(base, 1.0);
    for scale in scales {
        let scaled = [a, b, c].map(|p| point2(p.x * scale, p.y * scale));
        assert_eq!(
            sign(orient2d(scaled[0], scaled[1], scaled[2])),
            base,
            "orient2d at scale {scale}"
        );
    }

    let a = point3(0.0, 0.0, 0.0);
    let b = point3(1.0, 0.0, 0.25);
    let c = point3(0.0, 1.0, 0.5);
    let d = point3(0.25, 0.25, 1.0);
    let base = sign(orient3d(a, b, c, d));
    assert_eq!(base, -1.0);
    for scale in scales {
        let scaled = [a, b, c, d].map(|p| point3(p.x * scale, p.y * scale, p.z * scale));
        assert_eq!(
            sign(orient3d(scaled[0], scaled[1], scaled[2], scaled[3])),
            base,
            "orient3d at scale {scale}"
        );
    }

    // `d` inside the unit circle through a, b, c, and `e` outside it.
    let a = point2(0.0, 0.0);
    let b = point2(4.0, 0.0);
    let c = point2(0.0, 3.0);
    let inside = point2(1.0, 1.0);
    let outside = point2(4.0, 4.0);
    let base = sign(in_circle_2d(a, b, c, inside));
    assert_eq!(base, 1.0);
    assert_eq!(sign(in_circle_2d(a, b, c, outside)), -1.0);
    for scale in scales {
        let scaled = [a, b, c].map(|p| point2(p.x * scale, p.y * scale));
        let inside = point2(inside.x * scale, inside.y * scale);
        let outside = point2(outside.x * scale, outside.y * scale);
        assert_eq!(
            sign(in_circle_2d(scaled[0], scaled[1], scaled[2], inside)),
            base,
            "in_circle_2d inside at scale {scale}"
        );
        assert_eq!(
            sign(in_circle_2d(scaled[0], scaled[1], scaled[2], outside)),
            -base,
            "in_circle_2d outside at scale {scale}"
        );
    }
}

#[test]
fn non_finite_input_answers_nan() {
    let nan = f64::NAN;
    let infinity = f64::INFINITY;
    assert!(orient2d(point2(0.0, 0.0), point2(1.0, nan), point2(0.0, 1.0)).is_nan());
    assert!(
        orient3d(
            point3(0.0, 0.0, 0.0),
            point3(1.0, 0.0, 0.0),
            point3(0.0, 1.0, 0.0),
            point3(0.0, 0.0, infinity)
        )
        .is_nan()
    );
    assert!(
        in_circle_2d(
            point2(0.0, 0.0),
            point2(1.0, 0.0),
            point2(0.0, 1.0),
            point2(infinity, 0.0)
        )
        .is_nan()
    );
}
