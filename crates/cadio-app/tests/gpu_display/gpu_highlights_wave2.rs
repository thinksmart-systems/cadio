//! Wave 2 GPU multi-highlight, individual-edge highlight, mode support, and cached picking.

use cadio_app::gpu::{Highlight, HighlightKind, MAX_HIGHLIGHTS, Renderer};
use cadio_viewer::{
    CameraState, Emphasis, EntityId, NamedView, SceneCurve, SceneEntity, Vec3, Viewport,
    wound_outward,
};

fn box_entity(name: &str, centre: Vec3, half: Vec3, visible: bool) -> SceneEntity {
    let min = centre - half;
    let max = centre + half;
    let c = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);

    let p000 = c(min.x, min.y, min.z);
    let p100 = c(max.x, min.y, min.z);
    let p110 = c(max.x, max.y, min.z);
    let p010 = c(min.x, max.y, min.z);
    let p001 = c(min.x, min.y, max.z);
    let p101 = c(max.x, min.y, max.z);
    let p111 = c(max.x, max.y, max.z);
    let p011 = c(min.x, max.y, max.z);

    let faces = vec![
        wound_outward(vec![p001, p101, p111, p011], Vec3::new(0.0, 0.0, 1.0)), // 0: +Z
        wound_outward(vec![p000, p010, p110, p100], Vec3::new(0.0, 0.0, -1.0)), // 1: -Z
        wound_outward(vec![p000, p100, p101, p001], Vec3::new(0.0, -1.0, 0.0)), // 2: -Y
        wound_outward(vec![p010, p011, p111, p110], Vec3::new(0.0, 1.0, 0.0)), // 3: +Y
        wound_outward(vec![p000, p001, p011, p010], Vec3::new(-1.0, 0.0, 0.0)), // 4: -X
        wound_outward(vec![p100, p110, p111, p101], Vec3::new(1.0, 0.0, 0.0)), // 5: +X
    ];

    let edge_segments = [
        (p001, p101, 0usize), // 0: +Z bottom
        (p101, p111, 0),      // 1: +Z right
        (p111, p011, 0),      // 2: +Z top
        (p011, p001, 0),      // 3: +Z left
        (p000, p100, 1),      // 4: -Z bottom
        (p100, p110, 1),      // 5: -Z right
        (p110, p010, 1),      // 6: -Z top
        (p010, p000, 1),      // 7: -Z left
        (p000, p001, 2),      // 8: -X -Y vertical
        (p100, p101, 2),      // 9: +X -Y vertical
        (p110, p111, 3),      // 10: +X +Y vertical
        (p010, p011, 3),      // 11: -X +Y vertical
    ];

    let edges = edge_segments
        .iter()
        .map(|(a, b, _)| SceneCurve::line(*a, *b))
        .collect();
    let edge_owners = edge_segments.iter().map(|(_, _, owner)| *owner).collect();

    SceneEntity {
        id: EntityId::new(name),
        visible,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: (0..6).collect(),
        face_normals: Vec::new(),
        face_axes: Vec::new(),
        edges,
        bands: Vec::new(),
        band_owners: Vec::new(),
        edge_owners,
    }
}

/// Pixels returned by `Renderer::render` are BGRA (`[b, g, r, a]`).
fn rgb_at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    ]
}

fn project_point(
    camera: &CameraState,
    viewport: Viewport,
    point: Vec3,
    width: u32,
    height: u32,
) -> (u32, u32) {
    let projected = camera.project(point, viewport).expect("point on screen");
    let x = (projected.screen.x.round() as i32).clamp(0, width as i32 - 1) as u32;
    let y = (projected.screen.y.round() as i32).clamp(0, height as i32 - 1) as u32;
    (x, y)
}

#[test]
fn multi_highlight_colours_two_entities_and_first_match_wins() {
    let (width, height) = (400u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(2.0);
    renderer.set_ghost(false);
    renderer.set_parts(true, true);

    let e0 = box_entity(
        "left",
        Vec3::new(-3.5, 0.0, 0.0),
        Vec3::new(1.5, 1.5, 1.5),
        true,
    );
    let e1 = box_entity(
        "right",
        Vec3::new(3.5, 0.0, 0.0),
        Vec3::new(1.5, 1.5, 1.5),
        true,
    );
    let scene = [e0, e1];

    let mut camera = CameraState::new(Vec3::ZERO, 20.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport).expect("usable camera");
    let mesh = renderer.upload(&scene, &camera, viewport);

    // Pick interior points on entity 0 (two distinct faces) and entity 1.
    let mut e0_faces: std::collections::BTreeMap<u32, (u32, u32)> = Default::default();
    let mut e1_point: Option<(u32, u32)> = None;
    for y in (10..height - 10).step_by(4) {
        for x in (10..width - 10).step_by(4) {
            if let Some((ent, face)) = renderer.pick(&mesh, matrix, x, y) {
                let interior = [(-2, 0), (2, 0), (0, -2), (0, 2)].iter().all(|(dx, dy)| {
                    renderer.pick(
                        &mesh,
                        matrix,
                        (x as i32 + dx) as u32,
                        (y as i32 + dy) as u32,
                    ) == Some((ent, face))
                });
                if !interior {
                    continue;
                }
                if ent == 0 {
                    e0_faces.entry(face).or_insert((x, y));
                } else if ent == 1 && e1_point.is_none() {
                    e1_point = Some((x, y));
                }
            }
        }
    }
    assert!(
        e0_faces.len() >= 2,
        "need at least two visible faces on entity 0, got {}",
        e0_faces.len()
    );
    let e1_px = e1_point.expect("visible face on entity 1");
    let (&face_a, &face_a_px) = e0_faces.iter().next().expect("face a");
    let (&_face_b, &face_b_px) = e0_faces.iter().nth(1).expect("face b");

    // 1. Two distinct entities highlighted simultaneously in red and green.
    renderer.set_highlights(&[
        Highlight {
            kind: HighlightKind::Entity,
            entity: 0,
            index: 0,
            rgba: [0.95, 0.05, 0.05, 0.55],
        },
        Highlight {
            kind: HighlightKind::Entity,
            entity: 1,
            index: 0,
            rgba: [0.05, 0.95, 0.05, 0.55],
        },
    ]);
    let frame = renderer.render(&mesh, matrix);
    let px0 = rgb_at(&frame, width, face_a_px.0, face_a_px.1);
    let px1 = rgb_at(&frame, width, e1_px.0, e1_px.1);
    assert!(
        px0[0] > px0[1] + 20 && px0[0] > px0[2] + 20,
        "entity 0 tinted red: {px0:?}"
    );
    assert!(
        px1[1] > px1[0] + 20 && px1[1] > px1[2] + 20,
        "entity 1 tinted green: {px1:?}"
    );

    // 2. First matching entry in slice order wins: Face highlight before Entity highlight on entity 0.
    renderer.set_highlights(&[
        Highlight {
            kind: HighlightKind::Face,
            entity: 0,
            index: face_a,
            rgba: [0.05, 0.1, 0.95, 0.65], // blue
        },
        Highlight {
            kind: HighlightKind::Entity,
            entity: 0,
            index: 0,
            rgba: [0.95, 0.05, 0.05, 0.65], // red
        },
    ]);
    let ordered = renderer.render(&mesh, matrix);
    let p_face_a = rgb_at(&ordered, width, face_a_px.0, face_a_px.1);
    let p_face_b = rgb_at(&ordered, width, face_b_px.0, face_b_px.1);
    assert!(
        p_face_a[2] > p_face_a[0] + 20,
        "face_a takes first match (blue), got {p_face_a:?}"
    );
    assert!(
        p_face_b[0] > p_face_b[2] + 20,
        "other faces of entity 0 take second match (red), got {p_face_b:?}"
    );

    // 3. Truncation beyond MAX_HIGHLIGHTS (64): 64 non-matching entries push out a 65th matching entry.
    let mut overflow = Vec::with_capacity(MAX_HIGHLIGHTS + 1);
    for slot in 0..MAX_HIGHLIGHTS {
        overflow.push(Highlight {
            kind: HighlightKind::Face,
            entity: 99,
            index: slot as u32,
            rgba: [0.9, 0.9, 0.0, 0.5],
        });
    }
    overflow.push(Highlight {
        kind: HighlightKind::Entity,
        entity: 0,
        index: 0,
        rgba: [0.95, 0.05, 0.05, 0.8],
    });
    renderer.set_highlights(&[]);
    let baseline = renderer.render(&mesh, matrix);
    renderer.set_highlights(&overflow);
    let with_overflow = renderer.render(&mesh, matrix);
    assert_eq!(
        with_overflow, baseline,
        "entries past MAX_HIGHLIGHTS={MAX_HIGHLIGHTS} are truncated cleanly"
    );
}

#[test]
fn individual_edge_highlight_lights_only_the_selected_edge() {
    let (width, height) = (400u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(2.0);
    renderer.set_ghost(false);

    // Box centred at origin; face 0 (+Z) owns edges 0, 1, 2, 3.
    let entity = box_entity("box", Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0), true);
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Front);
    let viewport = Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport).expect("usable camera");
    let mesh = renderer.upload(&[entity], &camera, viewport);

    // Edge 1 is (+X, +Z) vertical: (2,-2,2) -> (2,2,2), midpoint (2,0,2).
    // Edge 3 is (-X, +Z) vertical: (-2,2,2) -> (-2,-2,2), midpoint (-2,0,2). Both owned by face 0.
    let e1_mid = project_point(&camera, viewport, Vec3::new(2.0, 0.0, 2.0), width, height);
    let e3_mid = project_point(&camera, viewport, Vec3::new(-2.0, 0.0, 2.0), width, height);
    let face_center = project_point(&camera, viewport, Vec3::new(0.0, 0.0, 2.0), width, height);

    let max_red_around = |pixels: &[u8], (cx, cy): (u32, u32)| -> (u8, i16) {
        let mut best_r = 0u8;
        let mut best_diff = i16::MIN;
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let px = rgb_at(
                    pixels,
                    width,
                    (cx as i32 + dx) as u32,
                    (cy as i32 + dy) as u32,
                );
                best_r = best_r.max(px[0]);
                best_diff = best_diff.max(px[0] as i16 - px[2] as i16);
            }
        }
        (best_r, best_diff)
    };

    for (faces, edges_on, label) in [(true, false, "shaded"), (true, true, "shaded_edges")] {
        renderer.set_parts(faces, edges_on);
        renderer.set_highlights(&[]);
        let baseline = renderer.render(&mesh, matrix);

        renderer.set_highlights(&[Highlight {
            kind: HighlightKind::Edge,
            entity: 0,
            index: 1,
            rgba: [0.95, 0.05, 0.05, 0.6],
        }]);
        let highlighted = renderer.render(&mesh, matrix);

        // Face interior must stay identical to unhighlighted frame.
        assert_eq!(
            rgb_at(&highlighted, width, face_center.0, face_center.1),
            rgb_at(&baseline, width, face_center.0, face_center.1),
            "{label}: edge highlight must not tint its owning face"
        );

        // Edge 1 must turn red.
        let (r1, diff1) = max_red_around(&highlighted, e1_mid);
        assert!(
            r1 > 180 && diff1 > 80,
            "{label}: selected edge 1 must be red (r={r1}, r-b={diff1})"
        );

        // Edge 3 (same owning face 0) must stay untouched!
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let x = (e3_mid.0 as i32 + dx) as u32;
                let y = (e3_mid.1 as i32 + dy) as u32;
                assert_eq!(
                    rgb_at(&highlighted, width, x, y),
                    rgb_at(&baseline, width, x, y),
                    "{label}: sibling edge 3 on the same face must stay unhighlighted at ({x},{y})"
                );
            }
        }
    }
}

#[test]
fn wireframe_and_see_through_support_highlights_and_shaded_clears_lines() {
    let (width, height) = (400u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(2.0);

    let entity = box_entity("box", Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0), true);
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Front);
    let viewport = Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport).expect("usable camera");
    let mesh = renderer.upload(&[entity], &camera, viewport);

    let face_center = project_point(&camera, viewport, Vec3::new(0.0, 0.0, 2.0), width, height);
    let e1_mid = project_point(&camera, viewport, Vec3::new(2.0, 0.0, 2.0), width, height);

    // Wireframe: face/entity highlight colours edges, NEVER fills faces!
    renderer.set_ghost(false);
    renderer.set_parts(false, true);
    renderer.set_highlights(&[Highlight {
        kind: HighlightKind::Face,
        entity: 0,
        index: 0,
        rgba: [0.95, 0.1, 0.1, 0.6],
    }]);
    let wireframe = renderer.render(&mesh, matrix);
    let wf_center = rgb_at(&wireframe, width, face_center.0, face_center.1);
    assert_eq!(
        wf_center[3], 0,
        "wireframe must not fill faces even when a face is highlighted: {wf_center:?}"
    );
    let wf_edge_red = (-2i32..=2)
        .flat_map(|dy| (-2i32..=2).map(move |dx| (dx, dy)))
        .any(|(dx, dy)| {
            let px = rgb_at(
                &wireframe,
                width,
                (e1_mid.0 as i32 + dx) as u32,
                (e1_mid.1 as i32 + dy) as u32,
            );
            px[3] > 0 && px[0] > px[2] + 50
        });
    assert!(wf_edge_red, "wireframe highlights the face's edges");

    // SeeThrough: face highlight tints translucent face AND its edges.
    renderer.set_ghost(true);
    renderer.set_parts(true, true);
    renderer.set_highlights(&[]);
    let ghost_plain = renderer.render(&mesh, matrix);
    renderer.set_highlights(&[Highlight {
        kind: HighlightKind::Face,
        entity: 0,
        index: 0,
        rgba: [0.95, 0.1, 0.1, 0.4],
    }]);
    let ghost_lit = renderer.render(&mesh, matrix);
    let c_plain = rgb_at(&ghost_plain, width, face_center.0, face_center.1);
    let c_lit = rgb_at(&ghost_lit, width, face_center.0, face_center.1);
    assert!(
        c_lit[0] > c_plain[0] + 20 && c_lit[3] < 255,
        "see-through tints highlighted face translucently: plain={c_plain:?}, lit={c_lit:?}"
    );
    let ghost_edge_red = (-2i32..=2)
        .flat_map(|dy| (-2i32..=2).map(move |dx| (dx, dy)))
        .any(|(dx, dy)| {
            let px = rgb_at(
                &ghost_lit,
                width,
                (e1_mid.0 as i32 + dx) as u32,
                (e1_mid.1 as i32 + dy) as u32,
            );
            px[0] > px[2] + 50
        });
    assert!(ghost_edge_red, "see-through highlights the face's edges");

    // Shaded with no highlights: draws 0 dark edge lines.
    renderer.set_ghost(false);
    renderer.set_parts(true, false);
    renderer.set_highlights(&[]);
    let shaded_plain = renderer.render(&mesh, matrix);
    let edge_px = rgb_at(&shaded_plain, width, e1_mid.0 - 1, e1_mid.1);
    assert!(
        edge_px[0] > 100 && edge_px[1] > 100 && edge_px[2] > 100,
        "shaded with empty highlights draws no edge lines: {edge_px:?}"
    );
}

#[test]
fn highlight_behind_nearer_body_is_occluded_in_shaded_and_see_through() {
    let (width, height) = (400u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(2.0);

    // Near box in front, far box offset right and behind so part is covered and part is visible.
    let near = box_entity("near", Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0), true);
    let far = box_entity(
        "far",
        Vec3::new(2.5, 0.0, -8.0),
        Vec3::new(2.0, 2.0, 2.0),
        true,
    );
    let mut camera = CameraState::new(Vec3::ZERO, 18.0);
    camera.set_named_view(NamedView::Front);
    let viewport = Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport).expect("usable camera");
    let mesh = renderer.upload(&[near, far], &camera, viewport);

    // Verify both bodies are picked and far has visible pixels.
    let mut far_visible = Vec::new();
    let mut near_interior = Vec::new();
    for y in (10..height - 10).step_by(6) {
        for x in (10..width - 10).step_by(6) {
            match renderer.pick(&mesh, matrix, x, y) {
                Some((0, _)) => {
                    let interior = (-2i32..=2).all(|dy| {
                        (-2i32..=2).all(|dx| {
                            matches!(
                                renderer.pick(
                                    &mesh,
                                    matrix,
                                    (x as i32 + dx) as u32,
                                    (y as i32 + dy) as u32
                                ),
                                Some((0, _))
                            )
                        })
                    });
                    if interior {
                        near_interior.push((x, y));
                    }
                }
                Some((1, _)) => far_visible.push((x, y)),
                _ => {}
            }
        }
    }
    assert!(far_visible.len() > 10, "far body has visible pixels");
    assert!(near_interior.len() > 20, "near body has interior pixels");

    for ghost in [false, true] {
        renderer.set_ghost(ghost);
        renderer.set_parts(true, true);
        renderer.set_highlights(&[]);
        let base = renderer.render(&mesh, matrix);

        // Highlight entire far entity (faces + all edges, including edges passing behind near!).
        renderer.set_highlights(&[Highlight {
            kind: HighlightKind::Entity,
            entity: 1,
            index: 0,
            rgba: [0.95, 0.1, 0.1, 0.5],
        }]);
        let lit = renderer.render(&mesh, matrix);

        let covered_changed = near_interior
            .iter()
            .filter(|&&(x, y)| rgb_at(&base, width, x, y) != rgb_at(&lit, width, x, y))
            .count();
        assert_eq!(
            covered_changed, 0,
            "ghost={ghost}: no highlight leaks onto nearer body interior"
        );

        let visible_changed = far_visible
            .iter()
            .filter(|&&(x, y)| {
                let b = rgb_at(&base, width, x, y);
                let l = rgb_at(&lit, width, x, y);
                l[0] > b[0] + 15
            })
            .count();
        assert!(
            visible_changed > far_visible.len() / 2,
            "ghost={ghost}: visible part of far body is highlighted ({visible_changed}/{})",
            far_visible.len()
        );
    }
}

#[test]
fn pick_cache_hits_on_stationary_camera_and_invalidates_on_change() {
    let (width, height) = (320u32, 240u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    let scene = [box_entity(
        "box",
        Vec3::ZERO,
        Vec3::new(2.0, 2.0, 2.0),
        true,
    )];
    let viewport = Viewport::new(width as f32, height as f32);

    let mut cam1 = CameraState::new(Vec3::ZERO, 12.0);
    cam1.set_named_view(NamedView::Front);
    let m1 = cam1.view_projection(viewport).expect("cam1");

    let mut cam2 = CameraState::new(Vec3::ZERO, 12.0);
    cam2.set_named_view(NamedView::Iso);
    let m2 = cam2.view_projection(viewport).expect("cam2");

    let mesh1 = renderer.upload(&scene, &cam1, viewport);
    let mesh2 = renderer.upload(&scene, &cam1, viewport);
    let empty_mesh = renderer.upload(&[], &cam1, viewport);

    assert_eq!(renderer.pick_passes(), 0);

    // First pick triggers 1 GPU pass.
    let center = (width / 2, height / 2);
    let first = renderer.pick(&mesh1, m1, center.0, center.1);
    assert!(first.is_some(), "center hits box");
    assert_eq!(renderer.pick_passes(), 1);

    // Repeated picks on same (mesh, matrix) do zero extra GPU passes.
    assert_eq!(renderer.pick(&mesh1, m1, 2, 2), None);
    assert_eq!(renderer.pick(&mesh1, m1, center.0 + 3, center.1 - 3), first);
    assert_eq!(renderer.pick(&mesh1, m1, width, height), None); // out of bounds
    assert_eq!(renderer.pick_passes(), 1);

    // Camera change invalidates cache.
    let iso_hit = renderer.pick(&mesh1, m2, center.0, center.1);
    assert!(iso_hit.is_some());
    assert_eq!(renderer.pick_passes(), 2);
    assert_eq!(renderer.pick(&mesh1, m2, center.0 + 1, center.1), iso_hit);
    assert_eq!(renderer.pick_passes(), 2);

    // New mesh generation invalidates cache even with identical geometry and camera.
    let mesh2_hit = renderer.pick(&mesh2, m2, center.0, center.1);
    assert_eq!(mesh2_hit, iso_hit);
    assert_eq!(renderer.pick_passes(), 3);
    assert_eq!(renderer.pick(&mesh2, m2, center.0, center.1), iso_hit);
    assert_eq!(renderer.pick_passes(), 3);

    // Empty mesh caches zeros without GPU submission (`pick_passes` unchanged).
    assert_eq!(renderer.pick(&empty_mesh, m2, center.0, center.1), None);
    assert_eq!(renderer.pick(&empty_mesh, m2, 5, 5), None);
    assert_eq!(renderer.pick_passes(), 3);

    // Re-picking mesh2 misses because empty_mesh replaced the cache entry.
    assert_eq!(renderer.pick(&mesh2, m2, center.0, center.1), iso_hit);
    assert_eq!(renderer.pick_passes(), 4);
}

#[test]
fn compatibility_set_highlight_and_hidden_entity_indexing() {
    let (width, height) = (320u32, 240u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_parts(true, true);

    // Entity 0 is hidden; entity 1 is visible -> drawn entity index is 0.
    let hidden = box_entity(
        "hidden",
        Vec3::new(-4.0, 0.0, 0.0),
        Vec3::new(1.5, 1.5, 1.5),
        false,
    );
    let visible = box_entity("visible", Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0), true);
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Front);
    let viewport = Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport).expect("usable camera");
    let mesh = renderer.upload(&[hidden, visible], &camera, viewport);

    let (ent, face) = renderer
        .pick(&mesh, matrix, width / 2, height / 2)
        .expect("visible body picked");
    assert_eq!(ent, 0, "hidden entity is skipped in drawn numbering");

    renderer.set_highlights(&[]);
    let baseline = renderer.render(&mesh, matrix);

    renderer.set_highlight(Renderer::identity(ent, face as usize), [0.9, 0.1, 0.1, 0.5]);
    let highlighted = renderer.render(&mesh, matrix);
    let c_base = rgb_at(&baseline, width, width / 2, height / 2);
    let c_lit = rgb_at(&highlighted, width, width / 2, height / 2);
    assert!(
        c_lit[0] > c_base[0] + 20,
        "set_highlight compatibility wrapper highlights face: base={c_base:?}, lit={c_lit:?}"
    );

    // Malformed non-zero identity with zero entity bits must not panic, and clears cleanly.
    renderer.set_highlight(1, [0.9, 0.1, 0.1, 0.5]);
    assert_eq!(renderer.render(&mesh, matrix), baseline);

    // Identity 0 clears highlights.
    renderer.set_highlight(Renderer::identity(ent, face as usize), [0.9, 0.1, 0.1, 0.5]);
    renderer.set_highlight(0, [0.9, 0.1, 0.1, 0.5]);
    assert_eq!(renderer.render(&mesh, matrix), baseline);
}
