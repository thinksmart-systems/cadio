#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_design::Profile;

#[test]
fn an_outline_closes_into_a_profile() {
    let open = Profile::from_points([[0.0, 0.0], [20.0, 0.0], [20.0, 6.0]]);
    let closed = open.close().expect("three corners close");
    assert_eq!(closed.points().len(), 3);
}

#[test]
fn two_corners_do_not_close() {
    let open = Profile::from_points([[0.0, 0.0], [20.0, 0.0]]);
    assert!(open.close().is_err());
}

#[test]
fn a_repeated_last_point_is_refused() {
    let open = Profile::from_points([[0.0, 0.0], [20.0, 0.0], [20.0, 6.0], [0.0, 0.0]]);
    assert!(open.close().is_err());
}
