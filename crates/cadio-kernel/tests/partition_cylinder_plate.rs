//! The hybrid cellular partition over a plate and a cylinder standing on it.
//!
//! Round 2's placement of a boss on a plate put a cylinder's own seam and the plate's rim in one
//! chart, and the imprint then took that shared locus for hundreds of crossings: the partition
//! never finished. Two curves that run along each other state no crossing, so the imprint must
//! leave the pair alone and the partition must report its cells in bounded time.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::cellular_partition::{SelectiveKeepRule, partition_mixed_bodies, select_cells};
use cadio_kernel::fuse::FuseOptions;
use cadio_kernel::{Limit, extrude_on, mass};
use cadio_model::{Plane, Point3, Profile, Tolerance, Vector3};

/// A 20 mm square plate, 1 mm each way from `z = 0`.
fn plate() -> cadio_model::Body {
    extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::xy(),
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

/// A radius-4 cylinder from `z = -0.5` to `z = 6`, standing on the plate's middle.
fn boss() -> cadio_model::Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 2.75),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(4.0),
        plane,
        Limit::offset(3.25),
        Limit::offset(3.25),
        Tolerance::default(),
    )
    .expect("a boss")
}

#[test]
fn a_boss_on_a_plate_partitions_into_three_volume_cells_without_spinning() {
    let (plate, boss) = (plate(), boss());
    let tolerance = Tolerance::default();
    let result = partition_mixed_bodies(&[&plate, &boss], FuseOptions::default(), tolerance)
        .expect("a plate and a boss partition");

    assert_eq!(
        result.volumes.len(),
        3,
        "the boss's part inside the plate, the plate around it, and the boss above it"
    );
    let total: f64 = result.volumes.iter().map(|cell| cell.volume).sum();
    // The plate, the boss above it, and the boss's own part inside the plate counted once.
    let plate = 20.0 * 20.0 * 2.0;
    let boss = std::f64::consts::PI * 16.0 * 6.5;
    let shared = std::f64::consts::PI * 16.0 * 1.5;
    let expected = plate + boss - shared;
    assert!(
        (total - expected).abs() <= 1e-6,
        "{total} against {expected}"
    );

    let kept = select_cells(&result, &[SelectiveKeepRule::KeepAllVolumes], tolerance)
        .expect("the union of every cell");
    assert!(
        (mass::volume(&kept) - total).abs() <= 1e-6,
        "the kept union weighs what its cells do"
    );
}
