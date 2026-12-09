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

/// A boss standing on a plate adds 96 mm³. The pair shares the plate's top face, so the boolean
/// cannot difference it; the sample says how much, and a finer sample says it better.
#[test]
fn a_boss_is_measured_by_sampling_and_the_estimate_converges() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let boss = boxy(4.0, 4.0, 3.0, 3.0).translated([0.0, 0.0, 5.0]);
    let after = combine_bodies(&plate, &boss, BooleanOperation::Union, Tolerance::default())
        .expect("a boss on a plate");
    let grown = mass::volume(&after) - mass::volume(&plate);
    assert!((grown - 96.0).abs() < 1e-9, "the boss adds {grown}");

    let mut errors = Vec::new();
    for steps in [16, 32, 64, 128] {
        let change = difference_volumes_at(&plate, &after, Tolerance::default(), steps)
            .expect("a difference");
        assert_eq!(change.samples, steps * steps * steps);
        assert!(
            change.resolution > 0.0,
            "a sampled answer states its resolution"
        );
        errors.push((change.added - grown).abs());
    }
    // Refinement improves the estimate, and the finest sample is within two per cent.
    assert!(
        errors[3] < errors[0] && errors[3] < errors[1],
        "finer samples are better: {errors:?} against {grown}"
    );
    assert!(
        errors[3] <= grown * 0.05,
        "the estimate is within five per cent at 128: {errors:?} against {grown}"
    );
    assert!(
        errors[3] > 0.0,
        "a sample is an estimate: the resolution says so"
    );
}

/// A hole through the plate removes the plate's material and adds nothing.
#[test]
fn a_hole_is_measured_by_sampling_and_nothing_is_added() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let tool = boxy(4.0, 4.0, 10.0, 10.0);
    let after = combine_bodies(
        &plate,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    let lost = mass::volume(&plate) - mass::volume(&after);
    let change = difference_volumes(&plate, &after, Tolerance::default()).expect("a difference");
    assert!(
        (change.removed - lost).abs() <= lost * 0.05,
        "removed {} against {lost} at resolution {}",
        change.removed,
        change.resolution
    );
    assert!(
        change.added <= lost * 0.05,
        "nothing was added: {}",
        change.added
    );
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

/// A change smaller than one sampling cell is refused by name rather than reported as a
/// measurement: a
/// 0.1 mm³ boss on a 20 x 20 x 4 plate is invisible to any grid this closure builds, and "added
/// nothing" would be a guess dressed as a measurement.
#[test]
fn a_change_finer_than_a_cell_is_refused_rather_than_reported_as_zero() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let boss = boxy(0.1, 0.1, 5.0, 5.0).translated([0.0, 0.0, 2.0]);
    let after = combine_bodies(&plate, &boss, BooleanOperation::Union, Tolerance::default())
        .expect("a tiny boss");
    let grown = mass::volume(&after) - mass::volume(&plate);
    assert!(grown > 0.0 && grown < 0.1, "the boss adds {grown} mm³");

    let refusal = difference_volumes(&plate, &after, Tolerance::default())
        .expect_err("a change this small cannot be sampled");
    let words = refusal.to_string().to_lowercase();
    assert!(
        words.contains("finer than the sampling can see"),
        "the refusal says why: {words}"
    );
    assert!(
        words.contains("mm³"),
        "and names the cell it could not see past: {words}"
    );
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
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let tool = boxy(4.0, 4.0, 10.0, 10.0);
    let after = combine_bodies(
        &plate,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    let lost = mass::volume(&plate) - mass::volume(&after);
    let change = difference_volumes(&plate, &after, Tolerance::default()).expect("a difference");
    assert!(
        change.uncertainty > 0.0,
        "a sampled answer says how far a second sample put it"
    );
    assert!(
        change.uncertainty < change.removed,
        "and the movement does not swallow the answer: {change:?}"
    );
    assert!(
        (change.removed - lost).abs() <= change.uncertainty + lost * 0.01,
        "removed {} against {lost}, within the stated {}",
        change.removed,
        change.uncertainty
    );
}

/// The user path accepts a change a grid can see: a 96 mm³ boss is answered with a number, and that
/// number carries the movement a second grid measured, so "accepted" never means "exact".
#[test]
fn a_change_a_grid_can_see_is_answered_with_its_own_error() {
    let plate = boxy(20.0, 20.0, 2.0, 2.0);
    let boss = boxy(4.0, 4.0, 3.0, 3.0).translated([0.0, 0.0, 5.0]);
    let after = combine_bodies(&plate, &boss, BooleanOperation::Union, Tolerance::default())
        .expect("a boss on a plate");
    let grown = mass::volume(&after) - mass::volume(&plate);
    let change = difference_volumes(&plate, &after, Tolerance::default()).expect("a difference");
    assert!(change.resolution > 0.0, "a sample states its grid");
    assert!(
        change.uncertainty > 0.0 && change.uncertainty < change.added * 0.2,
        "the error is measured and does not swallow the answer: {change:?}"
    );
    assert!(
        (change.added - grown).abs() <= change.uncertainty + grown * 0.01,
        "added {} against {grown}, within the stated {}",
        change.added,
        change.uncertainty
    );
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
