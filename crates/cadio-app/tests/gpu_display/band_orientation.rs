//! Which way a band's triangles face, asked of the geometry rather than of a GPU.
//!
//! This is the precondition for culling back faces: if a band is drawn inside out, culling erases
//! it, and if a *bore* is drawn as if its outside were away from the axis, the hole's inside is lit
//! as if it were the outside of a boss. Both are facts about the model — a face's sense against a
//! surface whose normal points away from the axis — so the scene states them and this test holds the
//! renderer to them.

use cadio_app::gpu::band_vertices;
use cadio_viewer::{SceneBand, Vec3};

fn band(outward: bool) -> SceneBand {
    SceneBand {
        low: Vec3::new(0.0, 0.0, -5.0),
        low_radius: 6.0,
        high: Vec3::new(0.0, 0.0, 5.0),
        high_radius: 6.0,
        normal: Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span: std::f32::consts::TAU,
        outward,
    }
}

/// The side of the surface a point lies on: radial from the axis, pointed out of the solid.
fn radial(point: [f32; 3]) -> Vec3 {
    Vec3::new(point[0], point[1], 0.0)
        .normalize()
        .expect("off the axis")
}

#[test]
fn a_band_is_wound_the_way_its_material_faces() {
    for outward in [true, false] {
        let vertices = band_vertices(&band(outward), 64);
        assert_eq!(vertices.len(), 64 * 6, "six corners per piece");
        let (mut wrong, mut measured) = (0, 0);
        for triangle in vertices.chunks(3) {
            let (a, b, c) = (triangle[0].0, triangle[1].0, triangle[2].0);
            let ab = Vec3::new(b[0] - a[0], b[1] - a[1], b[2] - a[2]);
            let ac = Vec3::new(c[0] - a[0], c[1] - a[1], c[2] - a[2]);
            let Some(turns) = ab.cross(ac).normalize() else {
                continue;
            };
            let want = radial(a);
            let want = if outward { want } else { want * -1.0 };
            measured += 1;
            if turns.dot(want) <= 0.0 {
                wrong += 1;
            }
        }
        println!(
            "BAND outward {outward}: {wrong} of {measured} triangles wound against the material"
        );
        assert_eq!(wrong, 0, "every triangle turns the way the material faces");
    }
}

#[test]
fn a_bands_normals_point_the_way_its_material_faces() {
    for outward in [true, false] {
        let vertices = band_vertices(&band(outward), 32);
        let mut wrong = 0;
        for (position, normal) in &vertices {
            let want = radial(*position);
            let want = if outward { want } else { want * -1.0 };
            let normal = Vec3::new(normal[0], normal[1], normal[2]);
            if normal.dot(want) < 0.9 {
                wrong += 1;
            }
        }
        println!("BAND outward {outward}: {wrong} normals off the material's side");
        assert_eq!(
            wrong, 0,
            "every vertex normal agrees with the material's side"
        );
    }
}

/// The winding the rasteriser actually sees, on a whole turn: half the pieces face the eye and half
/// face away, so their screen areas must have *both* signs and roughly balance. A band whose pieces
/// all turned one way would be a surface with its far half drawn inside out — which is what a
/// back-face cull turns into holes, and what this measures before any cull is switched on.
#[test]
fn a_band_turns_towards_the_eye_on_one_half_and_away_on_the_other() {
    let viewport = cadio_viewer::Viewport::new(640.0, 480.0);
    let mut camera = cadio_viewer::CameraState::new(Vec3::ZERO, 34.0);
    camera.set_named_view(cadio_viewer::NamedView::Iso);
    for outward in [true, false] {
        let vertices = band_vertices(&band(outward), 64);
        let (mut towards, mut away, mut degenerate) = (0, 0, 0);
        for triangle in vertices.chunks(3) {
            let project = |p: [f32; 3]| {
                camera
                    .project(Vec3::new(p[0], p[1], p[2]), viewport)
                    .map(|projected| (projected.screen.x, projected.screen.y))
            };
            let (Some(a), Some(b), Some(c)) = (
                project(triangle[0].0),
                project(triangle[1].0),
                project(triangle[2].0),
            ) else {
                continue;
            };
            let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            if area > 1e-6 {
                towards += 1;
            } else if area < -1e-6 {
                away += 1;
            } else {
                degenerate += 1;
            }
        }
        let total = (towards + away) as f32;
        println!(
            "BAND outward {outward}: {towards} pieces face the eye, {away} face away,              {degenerate} edge-on"
        );
        assert_eq!(degenerate, 0, "no piece is edge-on at this view");
        for (label, count) in [("towards", towards), ("away", away)] {
            let share = count as f32 / total;
            assert!(
                (0.25..=0.75).contains(&share),
                "half the turn {label} the eye, not {share:.2} of it"
            );
        }
    }
}

/// A slot's wall is bounded by two arcs and two straight sides, so its rim is an **open** arc: the
/// travel runs the other way round the axis than a whole rim's, which is the case `e3ba062` fixed in
/// the tessellator. The scene has to say the same thing the model does — the slot's material is
/// outside its own wall — and its triangles must be wound for it.
#[test]
fn a_slot_wall_is_a_band_whose_arc_is_open_and_whose_material_is_outside() {
    use cadio_app::session::{Registry, Session, UiSnapshot};

    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_slot",
            serde_json::json!({ "length": 20.0, "width": 8.0, "height": 6.0 }),
            &mut session,
            &ui,
        )
        .expect("a slot");
    let scene = session.scene();
    let entity = scene.first().expect("a body");
    let open: Vec<_> = entity
        .bands
        .iter()
        .filter(|band| band.span < std::f32::consts::TAU - 1e-3)
        .collect();
    println!(
        "SLOT {} bands, {} of them bounded by an open arc; outward {:?}",
        entity.bands.len(),
        open.len(),
        open.iter().map(|band| band.outward).collect::<Vec<_>>()
    );
    // A slot's outline has two semicircular ends, so its wall is two arc-bounded bands.
    assert_eq!(open.len(), 2, "the slot's wall is two arc-bounded bands");
    assert!(
        open.iter().all(|band| band.outward),
        "a slot body's material is outside its own wall"
    );

    // And every triangle of it is wound for that side, measured as everywhere else.
    let mut wrong = 0;
    for band in &open {
        let vertices = band_vertices(band, 64);
        let axis = band.normal;
        let centre = band.low;
        for triangle in vertices.chunks(3) {
            let (a, b, c) = (triangle[0].0, triangle[1].0, triangle[2].0);
            let ab = Vec3::new(b[0] - a[0], b[1] - a[1], b[2] - a[2]);
            let ac = Vec3::new(c[0] - a[0], c[1] - a[1], c[2] - a[2]);
            let Some(turns) = ab.cross(ac).normalize() else {
                continue;
            };
            let from_axis = Vec3::new(a[0] - centre.x, a[1] - centre.y, a[2] - centre.z);
            let radial = (from_axis - axis * from_axis.dot(axis))
                .normalize()
                .expect("off the axis");
            if turns.dot(radial) <= 0.0 {
                wrong += 1;
            }
        }
    }
    assert_eq!(wrong, 0, "the slot's wall is wound outward: {wrong} wrong");
}
