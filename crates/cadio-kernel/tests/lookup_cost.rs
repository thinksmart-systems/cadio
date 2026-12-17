//! What an id lookup costs today, measured rather than assumed.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::time::Instant;

use cadio_kernel::Limit;
use cadio_kernel::extrude::extrude_on;
use cadio_model::{EntityId, Plane, Point2, Profile, Segment, Tolerance};

/// A plate whose outline has `sides` segments: the body carries one edge per segment on each rim, plus one per
/// segment up the wall, so the edge list grows with the profile.
fn plate(sides: usize) -> cadio_model::Body {
    let segments = (0..sides)
        .map(|index| {
            let angle = |step: usize| {
                let turn = step as f64 / sides as f64 * std::f64::consts::TAU;
                Point2::new(20.0 * turn.cos(), 20.0 * turn.sin())
            };
            Segment::Line {
                from: angle(index),
                to: angle(index + 1),
            }
        })
        .collect();
    extrude_on(
        &Profile::from_segments(segments),
        Plane::xy(),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a many-sided plate")
}

#[test]
fn what_a_lookup_costs_on_a_large_body() {
    let body = plate(4096);
    let edges = body.edges.len();
    let lookups = 20_000;
    let wanted: Vec<EntityId> = body.edges.iter().map(|edge| edge.id).collect();
    let started = Instant::now();
    let mut found = 0;
    for index in 0..lookups {
        if body.edge(wanted[index % wanted.len()]).is_some() {
            found += 1;
        }
    }
    let elapsed = started.elapsed();
    let each = elapsed.as_nanos() as f64 / lookups as f64;
    println!(
        "edge lookup: {edges} edges, {lookups} lookups in {elapsed:?} — {each:.1} ns each, {found} found"
    );
    assert_eq!(found, lookups, "every id asked for is in the body");
}
