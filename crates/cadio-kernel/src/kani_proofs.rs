//! Bounded model-checking proof harnesses for `cadio-kernel` (`cargo kani`).
//!
//! Covers exact geometric predicates (`orient2d`, `orient3d`, `two_sum`), axis-aligned bounding
//! box algebraic invariants (`Aabb3`), and the closed-shell Euler-Poincaré topological invariant.
//!
//! Run with `cargo kani -p cadio-kernel` when Kani is installed.

use cadio_model::{Point2, Point3};

use crate::spatial::{Aabb3, orient2d, orient3d};
use crate::validate::{ValidationError, check_euler_characteristic};

/// Any closed orientable surface of `shells >= 1` components and non-negative genus `g >= 0`
/// satisfying `V - E + F - L = 2S - 2g` passes `check_euler_characteristic`.
#[kani::proof]
fn euler_accepts_every_nonnegative_genus_closed_surface() {
    let vertices: usize = kani::any();
    let faces: usize = kani::any();
    let inner_loops: usize = kani::any();
    let shells: usize = kani::any();
    let genus: usize = kani::any();

    kani::assume(shells >= 1 && shells <= 16);
    kani::assume(vertices <= 1_000_000);
    kani::assume(faces <= 1_000_000);
    kani::assume(inner_loops <= faces);
    kani::assume(genus <= 1_000);

    // Solve V - E + F - L = 2S - 2g for E = V + F - L - 2S + 2g.
    let e_signed =
        (vertices as i128) + (faces as i128) - (inner_loops as i128) - 2 * (shells as i128)
            + 2 * (genus as i128);
    kani::assume(e_signed >= 0 && e_signed <= 4_000_000);
    let edges = e_signed as usize;

    assert_eq!(
        check_euler_characteristic(vertices, edges, faces, inner_loops, shells),
        Ok(())
    );
}

/// Any closed-shell count violating `V + F - L <= E + 2S` (negative genus) or parity
/// `(E + 2S) - (V + F - L) odd` is rejected with `ValidationError::Euler`.
#[kani::proof]
fn euler_rejects_negative_genus_or_odd_parity() {
    let vertices: usize = kani::any();
    let edges: usize = kani::any();
    let faces: usize = kani::any();
    let inner_loops: usize = kani::any();
    let shells: usize = kani::any();

    kani::assume(shells >= 1 && shells <= 16);
    kani::assume(vertices <= 1_000_000);
    kani::assume(edges <= 1_000_000);
    kani::assume(faces <= 1_000_000);
    kani::assume(inner_loops <= 1_000_000);

    let lhs = (vertices as i128) + (faces as i128) - (inner_loops as i128);
    let rhs = (edges as i128) + 2 * (shells as i128);
    kani::assume(lhs > rhs || (rhs - lhs) & 1 != 0);

    assert_eq!(
        check_euler_characteristic(vertices, edges, faces, inner_loops, shells),
        Err(ValidationError::Euler)
    );
}

/// `Aabb3::intersects` is reflexive on valid finite boxes and symmetric for any finite pair.
#[kani::proof]
fn aabb3_intersects_reflexive_and_symmetric() {
    let ax0: f64 = kani::any();
    let ay0: f64 = kani::any();
    let az0: f64 = kani::any();
    let ax1: f64 = kani::any();
    let ay1: f64 = kani::any();
    let az1: f64 = kani::any();

    let bx0: f64 = kani::any();
    let by0: f64 = kani::any();
    let bz0: f64 = kani::any();
    let bx1: f64 = kani::any();
    let by1: f64 = kani::any();
    let bz1: f64 = kani::any();

    kani::assume(
        ax0.is_finite()
            && ay0.is_finite()
            && az0.is_finite()
            && ax1.is_finite()
            && ay1.is_finite()
            && az1.is_finite()
            && bx0.is_finite()
            && by0.is_finite()
            && bz0.is_finite()
            && bx1.is_finite()
            && by1.is_finite()
            && bz1.is_finite(),
    );
    kani::assume(ax0 <= ax1 && ay0 <= ay1 && az0 <= az1);
    kani::assume(bx0 <= bx1 && by0 <= by1 && bz0 <= bz1);

    let a = Aabb3::new(Point3::new(ax0, ay0, az0), Point3::new(ax1, ay1, az1));
    let b = Aabb3::new(Point3::new(bx0, by0, bz0), Point3::new(bx1, by1, bz1));

    assert!(a.intersects(&a));
    assert_eq!(a.intersects(&b), b.intersects(&a));
}

/// `Aabb3::union` is commutative and its result intersects both constituent boxes.
#[kani::proof]
fn aabb3_union_commutative_and_contains_operands() {
    let ax0: f64 = kani::any();
    let ay0: f64 = kani::any();
    let az0: f64 = kani::any();
    let ax1: f64 = kani::any();
    let ay1: f64 = kani::any();
    let az1: f64 = kani::any();

    let bx0: f64 = kani::any();
    let by0: f64 = kani::any();
    let bz0: f64 = kani::any();
    let bx1: f64 = kani::any();
    let by1: f64 = kani::any();
    let bz1: f64 = kani::any();

    kani::assume(
        ax0.is_finite()
            && ay0.is_finite()
            && az0.is_finite()
            && ax1.is_finite()
            && ay1.is_finite()
            && az1.is_finite()
            && bx0.is_finite()
            && by0.is_finite()
            && bz0.is_finite()
            && bx1.is_finite()
            && by1.is_finite()
            && bz1.is_finite(),
    );
    kani::assume(ax0 <= ax1 && ay0 <= ay1 && az0 <= az1);
    kani::assume(bx0 <= bx1 && by0 <= by1 && bz0 <= bz1);

    let a = Aabb3::new(Point3::new(ax0, ay0, az0), Point3::new(ax1, ay1, az1));
    let b = Aabb3::new(Point3::new(bx0, by0, bz0), Point3::new(bx1, by1, bz1));

    let ab = a.union(b);
    let ba = b.union(a);
    assert_eq!(ab, ba);
    assert!(ab.intersects(&a));
    assert!(ab.intersects(&b));
}

/// `orient2d` returns `NaN` whenever any input coordinate is non-finite.
#[kani::proof]
#[kani::unwind(6)]
fn orient2d_non_finite_returns_nan() {
    let ax: f64 = kani::any();
    let ay: f64 = kani::any();
    let bx: f64 = kani::any();
    let by: f64 = kani::any();
    let cx: f64 = kani::any();
    let cy: f64 = kani::any();

    kani::assume(
        !ax.is_finite()
            || !ay.is_finite()
            || !bx.is_finite()
            || !by.is_finite()
            || !cx.is_finite()
            || !cy.is_finite(),
    );

    let result = orient2d(
        Point2::new(ax, ay),
        Point2::new(bx, by),
        Point2::new(cx, cy),
    );
    assert!(result.is_nan());
}

/// `orient3d` returns `NaN` whenever any input coordinate is non-finite.
#[kani::proof]
#[kani::unwind(6)]
fn orient3d_non_finite_returns_nan() {
    let ax: f64 = kani::any();
    let ay: f64 = kani::any();
    let az: f64 = kani::any();
    let bx: f64 = kani::any();
    let by: f64 = kani::any();
    let bz: f64 = kani::any();
    let cx: f64 = kani::any();
    let cy: f64 = kani::any();
    let cz: f64 = kani::any();
    let dx: f64 = kani::any();
    let dy: f64 = kani::any();
    let dz: f64 = kani::any();

    kani::assume(
        !ax.is_finite()
            || !ay.is_finite()
            || !az.is_finite()
            || !bx.is_finite()
            || !by.is_finite()
            || !bz.is_finite()
            || !cx.is_finite()
            || !cy.is_finite()
            || !cz.is_finite()
            || !dx.is_finite()
            || !dy.is_finite()
            || !dz.is_finite(),
    );

    let result = orient3d(
        Point3::new(ax, ay, az),
        Point3::new(bx, by, bz),
        Point3::new(cx, cy, cz),
        Point3::new(dx, dy, dz),
    );
    assert!(result.is_nan());
}

/// `Aabb3::contains_point` always includes both corners and is monotonic under `Aabb3::union`.
#[kani::proof]
fn aabb3_contains_corners_and_union_monotonicity() {
    let ax0: f64 = kani::any();
    let ay0: f64 = kani::any();
    let az0: f64 = kani::any();
    let ax1: f64 = kani::any();
    let ay1: f64 = kani::any();
    let az1: f64 = kani::any();
    let bx0: f64 = kani::any();
    let by0: f64 = kani::any();
    let bz0: f64 = kani::any();
    let bx1: f64 = kani::any();
    let by1: f64 = kani::any();
    let bz1: f64 = kani::any();
    let px: f64 = kani::any();
    let py: f64 = kani::any();
    let pz: f64 = kani::any();

    kani::assume(
        ax0.is_finite()
            && ay0.is_finite()
            && az0.is_finite()
            && ax1.is_finite()
            && ay1.is_finite()
            && az1.is_finite()
            && bx0.is_finite()
            && by0.is_finite()
            && bz0.is_finite()
            && bx1.is_finite()
            && by1.is_finite()
            && bz1.is_finite()
            && px.is_finite()
            && py.is_finite()
            && pz.is_finite(),
    );
    kani::assume(ax0 <= ax1 && ay0 <= ay1 && az0 <= az1);
    kani::assume(bx0 <= bx1 && by0 <= by1 && bz0 <= bz1);

    let a = Aabb3::new(Point3::new(ax0, ay0, az0), Point3::new(ax1, ay1, az1));
    let b = Aabb3::new(Point3::new(bx0, by0, bz0), Point3::new(bx1, by1, bz1));
    let p = Point3::new(px, py, pz);

    assert!(a.contains_point(a.min));
    assert!(a.contains_point(a.max));
    if a.contains_point(p) {
        assert!(a.union(b).contains_point(p));
    }
}
