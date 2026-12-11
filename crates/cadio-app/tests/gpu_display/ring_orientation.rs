//! Which way the model's *planar* faces are wound, asked of the scene the window draws.
//!
//! A back-face cull reads the order of a ring's points, so the answer has to be measured for the rings
//! the same way it was measured for the bands: the ring's own Newell normal against the direction the
//! material lies on.

use cadio_app::session::{Registry, Session, UiSnapshot};

#[test]
fn a_cylinder_caps_wind_the_way_their_material_faces() {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_cylinder",
            serde_json::json!({ "radius": 6.0, "height": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("a cylinder");
    let scene = session.scene();
    let entity = &scene[0];
    println!(
        "RING scene has {} rings and {} bands",
        entity.faces.len(),
        entity.bands.len()
    );
    for (index, ring) in entity.faces.iter().enumerate() {
        let mut sum = cadio_viewer::Vec3::ZERO;
        for step in 0..ring.len() {
            let one = ring[step];
            let two = ring[(step + 1) % ring.len()];
            sum = sum
                + cadio_viewer::Vec3::new(
                    (one.y - two.y) * (one.z + two.z),
                    (one.z - two.z) * (one.x + two.x),
                    (one.x - two.x) * (one.y + two.y),
                );
        }
        let Some(normal) = sum.normalize() else {
            continue;
        };
        // Which cap is it, and which way is out of the solid?
        let centre = ring
            .iter()
            .fold(cadio_viewer::Vec3::ZERO, |total, point| total + *point)
            * (1.0 / ring.len() as f32);
        let outward = cadio_viewer::Vec3::new(0.0, 0.0, if centre.z > 0.0 { 1.0 } else { -1.0 });
        println!(
            "RING {index}: centre {centre:?} normal {normal:?} outside {:.2}",
            normal.dot(outward)
        );
        assert!(
            normal.dot(outward) > 0.0,
            "ring {index} is wound inward: its normal points {:.2} along the way out",
            normal.dot(outward)
        );
    }
}
