//! How much material two versions of a body gained and lost.

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::compare::{difference_volumes, difference_volumes_at};
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{Profile, Tolerance};

fn boxy(w: f64, h: f64, below: f64, above: f64) -> cadio_model::Body {
    extrude(
        &Profile::rectangle(w, h),
        Limit::offset(below),
        Limit::offset(above),
        Tolerance::default(),
    )
    .expect("a box")
}

/// Sharing a cap or cutting a through hole leaves one material difference empty.
#[test]
fn coplanar_changes_have_exact_directional_volumes_at_every_resolution() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let boss = boxy(4.0, 4.0, 3.0, 3.0).translated([0.0, 0.0, 5.0]);
    let tool = boxy(4.0, 4.0, 10.0, 10.0);
    for (op, other, added, removed) in [
        (BooleanOperation::Union, boss, 96., 0.),
        (BooleanOperation::Removal, tool, 0., 64.),
    ] {
        let after = combine_bodies(&plate, &other, op, Tolerance::default()).expect("a solid");
        assert!((mass::volume(&after) - 1600. - added + removed).abs() < 1e-9);
        for (a, b, gain, loss) in [
            (&plate, &after, added, removed),
            (&after, &plate, removed, added),
        ] {
            for steps in [16, 128] {
                let change =
                    difference_volumes_at(a, b, Tolerance::default(), steps).expect("a difference");
                assert!((change.added - gain).abs() < 1e-9, "{change:?}");
                assert!((change.removed - loss).abs() < 1e-9, "{change:?}");
                assert_eq!(change.resolution, 0.);
                assert_eq!(change.samples, 0);
            }
        }
    }
}

/// Two versions with no shared face are differenced exactly, and the answer says so by carrying no
/// sampling resolution.
#[test]
fn a_pair_the_boolean_can_difference_is_exact() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let other = boxy(20.0, 20.0, 2.0, 2.0).translated([30.0, 0.0, 0.0]);
    let change = difference_volumes(&plate, &other, Tolerance::default()).expect("a difference");
    assert_eq!(
        change.resolution, 0.0,
        "the boolean answered, so nothing was sampled"
    );
    assert!(
        (change.removed - mass::volume(&plate)).abs() < 1e-9,
        "{change:?}"
    );
    assert!(
        (change.added - mass::volume(&other)).abs() < 1e-9,
        "{change:?}"
    );
}

/// A body whose mesh does not close has no inside, and the answer is refused rather than zero.
#[test]
fn a_body_that_does_not_close_is_refused() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let mut open = plate.clone();
    open.shells[0].faces.pop();
    match difference_volumes(&plate, &open, Tolerance::default()) {
        Ok(change) => panic!("expected a refusal, got {change:?}"),
        Err(error) => {
            let words = error.to_string();
            assert!(words.contains("does not close"), "{words}");
        }
    }
}

#[test]
fn a_boss_finer_than_the_grid_is_measured_by_its_boundary() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let boss = boxy(0.1, 0.1, 5.0, 5.0).translated([0.0, 0.0, 2.0]);
    let after = combine_bodies(&plate, &boss, BooleanOperation::Union, Tolerance::default())
        .expect("a tiny boss");
    let grown = mass::volume(&after) - mass::volume(&plate);
    assert!(grown > 0.0 && grown < 0.1, "the boss adds {grown} mm³");

    for (before, after, added, removed) in [(&plate, &after, 0.06, 0.), (&after, &plate, 0., 0.06)]
    {
        let change =
            difference_volumes(before, after, Tolerance::default()).expect("the exact boss");
        assert!((change.added - added).abs() < 1e-9);
        assert!((change.removed - removed).abs() < 1e-9);
        assert_eq!(change.samples, 0);
    }
}

/// A pair that really is one body is zero exactly, and says so with no resolution: nothing was
/// sampled, so there is nothing to declare.
#[test]
fn a_pair_that_is_one_body_is_zero_with_no_resolution() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let change = difference_volumes(&plate, &plate, Tolerance::default()).expect("no change");
    assert_eq!(change.added, 0.0);
    assert_eq!(change.removed, 0.0);
    assert_eq!(
        change.resolution, 0.0,
        "an exact answer states no resolution"
    );
    assert_eq!(change.uncertainty, 0.0);
}

/// A sampled answer carries the error its own resolution gives it: the same change at half the
/// resolution moves the estimate, and the movement is what the number is worth.
#[test]
fn a_sampled_answer_reports_what_it_moved_between_two_resolutions() {
    let small = tube(10.);
    let large = tube(10.2);
    let growth = mass::volume(&large) - mass::volume(&small);
    let measured = difference_volumes(&small, &large, Tolerance::default()).expect("a change");
    assert!(measured.resolution > 0.);
    assert!(measured.uncertainty > 0. && measured.uncertainty < growth * 0.2);
    assert!((measured.added - growth).abs() <= measured.uncertainty + growth * 0.01);
    assert_eq!(measured.removed, 0.);
}

/// A curved pair the boolean cannot difference: a tube and the same tube grown by 0.2.
///
/// The answers are the ones the exhaustive sample gave before the meshes were indexed, to the
/// last digit: indexing changes how a cell finds its triangles, not which cells hold material. The
/// 128-step answer measured `added = 127.50996093749998`, `removed = 0` with the grid in place and
/// without it.
fn tube(radius: f64) -> cadio_model::Body {
    let plane = cadio_model::Plane::new(
        cadio_model::Point3::new(0.0, 0.0, 5.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        cadio_model::Vector3::new(1.0, 0.0, 0.0),
    );
    cadio_kernel::extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a tube")
}

#[test]
fn a_curved_pair_is_measured_cell_for_cell_as_before_it_was_indexed() {
    let before = tube(10.0);
    let after = tube(10.2);
    // The 128-step answer is the one the objective asks for: this pair took about 4½ minutes there
    // before the meshes were indexed, and 9.5 s after, with the count it gave then.
    for (steps, added) in [
        (32usize, 125.98593749999998),
        (64, 135.13007812499998),
        (128, 127.50996093749998),
    ] {
        let change = difference_volumes_at(&before, &after, Tolerance::default(), steps)
            .expect("a difference");
        assert_eq!(change.added, added, "added at {steps} steps");
        assert_eq!(change.removed, 0.0, "removed at {steps} steps");
        assert_eq!(change.samples, steps * steps * steps);
        assert!(change.resolution > 0.0);
    }
}

/// Two indices, one answer: the projected grid and the triangle tree count the same crossings.
///
/// The grid is what `contains` asks, because it was measured faster; the tree exists to be measured,
/// and this is what keeps it honest — a disagreement would mean one of them counts a different set of
/// triangles, not that one is quicker.
#[test]
fn the_tree_and_the_grid_count_the_same_crossings() {
    let body = tube(10.0);
    let prepared =
        cadio_kernel::interference::Prepared::of(&body, Tolerance::default()).expect("a mesh");
    let (low, high) = prepared.bounds.expect("a box");
    let mut disagreements = 0;
    let mut sampled = 0;
    for i in 0..12 {
        for j in 0..12 {
            for k in 0..12 {
                let point = [
                    low[0] + (high[0] - low[0]) * (i as f64 + 0.37) / 12.0,
                    low[1] + (high[1] - low[1]) * (j as f64 + 0.41) / 12.0,
                    low[2] + (high[2] - low[2]) * (k as f64 + 0.43) / 12.0,
                ];
                sampled += 1;
                if !prepared.indices_agree(point) {
                    disagreements += 1;
                }
            }
        }
    }
    eprintln!("{sampled} points, {disagreements} disagreements");
    assert_eq!(disagreements, 0, "the two indices answer the same question");
}
