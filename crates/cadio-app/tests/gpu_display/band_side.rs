//! Which side each band's material is on, for every body the application can make.
//!
//! The scene states `SceneBand::outward`; the renderer culls by the winding that follows from it. A body
//! whose bands say the wrong side loses the surface a person sees — which is what happened when the
//! derivation was taken from the rim's travel instead of the face's sense: a `doc.cut` bore and two of a
//! four-edge fillet's rounds came out inverted. This judges every reachable body, not only the one whose
//! builder happens to store informative rim normals.

use cadio_app::gpu::band_vertices;
use cadio_app::session::{Registry, Session, UiSnapshot};
use cadio_viewer::Vec3;

fn body_from_named(
    steps: &[(&str, serde_json::Value)],
    target_id: Option<&str>,
) -> (cadio_viewer::SceneEntity, cadio_model::Body) {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    for (id, params) in steps {
        registry
            .call(id, params.clone(), &mut session, &ui)
            .unwrap_or_else(|error| panic!("{id} failed: {error}"));
    }
    let scene_list = session.scene();
    let scene = if let Some(id) = target_id {
        scene_list
            .into_iter()
            .find(|entity| entity.id == cadio_viewer::EntityId::new(id))
            .unwrap_or_else(|| panic!("scene entity {id} not found"))
    } else {
        scene_list
            .into_iter()
            .max_by_key(|entity| entity.faces.len() + entity.bands.len())
            .expect("a scene entity")
    };
    let mut features = session.features().to_vec();
    let body = if let Some(id) = target_id {
        features
            .iter_mut()
            .find(|feature| feature.id == id)
            .and_then(|feature| feature.body.take())
            .unwrap_or_else(|| panic!("body for {id}"))
    } else {
        features
            .iter_mut()
            .rev()
            .find_map(|feature| feature.body.take())
            .expect("geometry")
    };
    (scene, (*body).clone())
}

/// Every band's stated side, as the scene carries it.
fn sides(entity: &cadio_viewer::SceneEntity) -> Vec<bool> {
    entity.bands.iter().map(|band| band.outward).collect()
}

/// For each band, whether every vertex normal points the way `outward` says it should.
fn normals_agree(entity: &cadio_viewer::SceneEntity) -> Vec<bool> {
    entity
        .bands
        .iter()
        .map(|band| {
            let axis = band.normal;
            let origin = band.low;
            let vertices = band_vertices(band, 32);
            let mut wrong = 0;
            for (position, normal) in &vertices {
                let point = Vec3::new(position[0], position[1], position[2]);
                let from = point - origin;
                let radial = (from - axis * from.dot(axis)).normalize().unwrap_or(axis);
                let want = if band.outward { radial } else { radial * -1.0 };
                let normal = Vec3::new(normal[0], normal[1], normal[2]);
                if normal.dot(want) < 0.5 {
                    wrong += 1;
                }
            }
            wrong == 0
        })
        .collect()
}

/// Whether a band is actually drawn. With culling on, a band whose side is wrong loses the surface a
/// person sees, so the consequence is measured in pixels rather than inferred from the stated side.
fn bands_are_painted(entity: &cadio_viewer::SceneEntity) -> usize {
    use cadio_app::gpu::Renderer;
    use cadio_viewer::{CameraState, NamedView, Viewport};
    let size = (480u32, 360u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        return usize::MAX; // no adapter: not a failure of the scene
    };
    let viewport = Viewport::new(size.0 as f32, size.1 as f32);
    // Frame the body where it is: a new body is placed beside the last one, so a camera at the origin
    // would not see it and every count would read zero for the wrong reason.
    let mut points: Vec<Vec3> = entity.faces.iter().flatten().copied().collect();
    points.extend(entity.bands.iter().map(|band| band.low));
    points.extend(entity.bands.iter().map(|band| band.high));
    let centre = points
        .iter()
        .fold(Vec3::ZERO, |total, point| total + *point)
        * (1.0 / points.len().max(1) as f32);
    let mut camera = CameraState::new(centre, 40.0);
    camera.set_named_view(NamedView::Iso);
    let mesh = renderer.upload(std::slice::from_ref(entity), &camera, viewport);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    let pixels = renderer.render(&mesh, matrix);
    let owners: std::collections::BTreeSet<usize> = entity.band_owners.iter().copied().collect();
    let mut painted = 0;
    for y in (0..size.1).step_by(2) {
        for x in (0..size.0).step_by(2) {
            if pixels[((y * size.0 + x) * 4 + 3) as usize] == 0 {
                continue;
            }
            if let Some((_, face)) = renderer.pick(&mesh, matrix, x, y)
                && owners.contains(&(face as usize))
            {
                painted += 1;
            }
        }
    }
    painted
}

fn judge(label: &str, steps: &[(&str, serde_json::Value)], expected: &[bool]) {
    judge_target(label, steps, None, expected);
}

fn judge_target(
    label: &str,
    steps: &[(&str, serde_json::Value)],
    target_id: Option<&str>,
    expected: &[bool],
) {
    let (entity, body) = body_from_named(steps, target_id);
    let sides = sides(&entity);
    let agree = normals_agree(&entity);
    println!(
        "{label}: {} faces, {} bands, outward {sides:?}, normals agree {agree:?}",
        body.shells
            .iter()
            .map(|shell| shell.faces.len())
            .sum::<usize>(),
        entity.bands.len()
    );
    assert_eq!(sides, expected, "{label}: the stated material side");
    assert!(
        agree.iter().all(|ok| *ok),
        "{label}: every band's normals point the way its material does: {agree:?}"
    );
    let painted = bands_are_painted(&entity);
    println!("  {label}: {painted} sampled pixels belong to a band");
    assert!(
        painted > 10 || painted == usize::MAX,
        "{label}: the bands are drawn, not culled away: {painted} pixels"
    );
}

#[test]
fn a_cylinder_walls_material_is_outside_it() {
    judge(
        "cylinder",
        &[(
            "doc.create_cylinder",
            serde_json::json!({ "radius": 6.0, "height": 10.0 }),
        )],
        &[true],
    );
}

#[test]
fn a_hole_cut_with_cut_hole_has_its_material_outside_the_hole() {
    judge(
        "plate with cut_hole",
        &[
            (
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "below": 2.0, "above": 2.0 }),
            ),
            (
                "doc.cut_hole",
                serde_json::json!({ "id": "f1", "radius": 4.0 }),
            ),
        ],
        &[false],
    );
}

#[test]
fn a_hole_cut_with_cut_has_its_material_outside_the_hole() {
    // The general path: `doc.cut` subtracts a tool body, and its bore's rims carry the tool's axis as
    // their normal — so nothing about the rim says which side the material is on. This is the body that
    // caught the travel derivation.
    judge(
        "plate with doc.cut",
        &[
            (
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "below": 2.0, "above": 2.0 }),
            ),
            (
                "doc.create_cylinder",
                serde_json::json!({ "radius": 2.0, "height": 20.0 }),
            ),
            ("doc.place", serde_json::json!({ "id": "f2", "x": 0 })),
            (
                "doc.cut",
                serde_json::json!({ "target": "f1", "tool": "f2" }),
            ),
        ],
        &[false],
    );
}

#[test]
fn a_four_edge_fillets_rounds_all_have_their_material_outside() {
    // Convex rounds: the solid lies on the axis side of each rounded surface, so all four say `true`. Two
    // of them said `false` under the travel derivation.
    judge(
        "four-edge fillet",
        &[
            (
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            ),
            (
                "doc.fillet_four",
                serde_json::json!({ "id": "f1", "radius": 2.0 }),
            ),
        ],
        &[true, true, true, true],
    );
}

#[test]
fn svg_split_arc_bore_and_mirror_have_material_outside_the_hole() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let svg_path = std::env::temp_dir().join(format!(
        "cadio_band_side_svg_{}_{}.svg",
        std::process::id(),
        nanos
    ));
    std::fs::write(
        &svg_path,
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"50mm\" height=\"40mm\" viewBox=\"0 0 50 40\">\n",
            "  <path d=\"M 8 6 L 34 6 L 34 18 L 20 18 L 20 34 L 8 34 Z\" />\n",
            "  <circle cx=\"14\" cy=\"12\" r=\"3.2\" />\n",
            "</svg>\n"
        ),
    )
    .expect("write temp svg");

    let import_step = (
        "doc.import_svg",
        serde_json::json!({
            "path": svg_path.display().to_string(),
            "below": 2.5,
            "above": 2.5,
            "name": "Bracket"
        }),
    );
    judge(
        "svg bracket bore",
        std::slice::from_ref(&import_step),
        &[false, false],
    );
    judge_target(
        "mirrored svg bracket bore",
        &[
            import_step,
            (
                "doc.mirror",
                serde_json::json!({ "id": "f1", "plane": "yz", "name": "Left Bracket" }),
            ),
        ],
        Some("f2"),
        &[false, false],
    );

    let _ = std::fs::remove_file(&svg_path);
}

#[test]
fn svg_concave_outer_arc_notch_has_material_outside_the_notch() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let svg_path = std::env::temp_dir().join(format!(
        "cadio_band_side_notch_{}_{}.svg",
        std::process::id(),
        nanos
    ));
    // In SVG Y-down, tracing clockwise with a sweep=1 downward arc creates a concave CW semicircle
    // notch along the top edge once flipped into Y-up CAD coordinates.
    std::fs::write(
        &svg_path,
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24mm\" height=\"16mm\" viewBox=\"0 0 24 16\">\n",
            "  <path d=\"M 2 14 L 22 14 L 22 2 L 16 2 A 4 4 0 0 1 8 2 L 2 2 Z\" />\n",
            "</svg>\n"
        ),
    )
    .expect("write notch svg");

    judge(
        "svg concave outer notch",
        &[(
            "doc.import_svg",
            serde_json::json!({
                "path": svg_path.display().to_string(),
                "below": 2.5,
                "above": 2.5,
                "name": "Notched"
            }),
        )],
        &[false],
    );

    let _ = std::fs::remove_file(&svg_path);
}
