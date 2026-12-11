//! A free-form patch is integrated span by span, because a spline is a different polynomial on each one.

use cadio_kernel::mass::patch_area;
use cadio_model::Point3;
use cadio_model::nurbs::NurbsSurface;

/// A sheet folded along a crease at 30 % of its own parameter: two strips, 0.2 wide and 1.0 wide, both one
/// unit deep. Its area is `0.2 + 1.0 = 1.2` whatever the crease's position, which is why it is a judge of the
/// rule rather than of the shape.
fn creased_sheet() -> NurbsSurface {
    NurbsSurface {
        degree_u: 1,
        degree_v: 1,
        control: vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)],
            vec![Point3::new(0.2, 0.0, 0.0), Point3::new(0.2, 1.0, 0.0)],
            vec![Point3::new(0.2, 0.0, 1.0), Point3::new(0.2, 1.0, 1.0)],
        ],
        weights: vec![vec![1.0, 1.0], vec![1.0, 1.0], vec![1.0, 1.0]],
        knots_u: vec![0.0, 0.0, 0.3, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
    }
}

#[test]
fn a_creased_patch_is_its_two_strips() {
    // Eight Gauss nodes spread over the whole domain read 1.1857842984298528 here — the kink at 0.3 is integrated as if
    // it were smooth — and the two strips are exactly 1.2. The crease is at 0.3 and not 0.5 for that reason:
    // at the middle the nodes are symmetric about it and the single-domain rule is accidentally exact.
    let area = patch_area(&creased_sheet());
    assert!(
        (area - 1.2).abs() < 1e-12,
        "the folded sheet is {area}, and its two strips are 1.2"
    );
}
