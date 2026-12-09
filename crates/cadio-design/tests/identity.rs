//! A feature's identity is the id written in the source, qualified by its part.

use cadio_design::Part;

fn body(width: f64) -> cadio_model::commands::Command {
    cadio_design::body_command(width, 20.0, 1.0, 1.0)
}

#[test]
fn an_identity_is_qualified_by_its_part() {
    let part = Part::new("back_cover")
        .feature("shell", body(120.0))
        .expect("one feature");
    assert_eq!(part.features()[0].id.qualified(), "back_cover/shell");
}

#[test]
fn the_same_id_in_two_parts_is_two_identities() {
    let a = Part::new("back_cover")
        .feature("shell", body(120.0))
        .expect("one feature");
    let b = Part::new("frame")
        .feature("shell", body(20.0))
        .expect("one feature");
    assert_ne!(a.features()[0].id, b.features()[0].id);
    assert_eq!(a.features()[0].id.qualified(), "back_cover/shell");
    assert_eq!(b.features()[0].id.qualified(), "frame/shell");
}
