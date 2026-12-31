use super::*;
use crate::EntityId;
use crate::frame::{Emphasis, SceneCurve, wound_outward};

fn unit_box_entity(min: Vec3, max: Vec3) -> SceneEntity {
    let p000 = Vec3::new(min.x, min.y, min.z);
    let p100 = Vec3::new(max.x, min.y, min.z);
    let p110 = Vec3::new(max.x, max.y, min.z);
    let p010 = Vec3::new(min.x, max.y, min.z);
    let p001 = Vec3::new(min.x, min.y, max.z);
    let p101 = Vec3::new(max.x, min.y, max.z);
    let p111 = Vec3::new(max.x, max.y, max.z);
    let p011 = Vec3::new(min.x, max.y, max.z);

    let raw_faces = [
        (vec![p000, p010, p110, p100], Vec3::new(0.0, 0.0, -1.0)),
        (vec![p001, p101, p111, p011], Vec3::new(0.0, 0.0, 1.0)),
        (vec![p000, p100, p101, p001], Vec3::new(0.0, -1.0, 0.0)),
        (vec![p010, p011, p111, p110], Vec3::new(0.0, 1.0, 0.0)),
        (vec![p000, p001, p011, p010], Vec3::new(-1.0, 0.0, 0.0)),
        (vec![p100, p110, p111, p101], Vec3::new(1.0, 0.0, 0.0)),
    ];
    let faces: Vec<Vec<Vec3>> = raw_faces
        .iter()
        .map(|(ring, n)| wound_outward(ring.clone(), *n))
        .collect();
    let face_normals: Vec<Vec3> = raw_faces.iter().map(|(_, n)| *n).collect();
    let line = |from: Vec3, to: Vec3| SceneCurve::Line { from, to };
    let edges = vec![
        line(p000, p100),
        line(p100, p110),
        line(p110, p010),
        line(p010, p000),
        line(p001, p101),
        line(p101, p111),
        line(p111, p011),
        line(p011, p001),
        line(p000, p001),
        line(p100, p101),
        line(p110, p111),
        line(p010, p011),
    ];

    SceneEntity {
        id: EntityId::new("box"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: (0..6).collect(),
        face_normals,
        face_axes: Vec::new(),
        edges,
        bands: Vec::new(),
        band_owners: Vec::new(),
        edge_owners: vec![0; 12],
    }
}

fn non_bg_bbox(img: &SoftwareImage, bg: [u8; 3]) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = img.width;
    let mut min_y = img.height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;
    for y in 0..img.height {
        for x in 0..img.width {
            let px = img.pixel(x, y).expect("in bounds");
            if [px[0], px[1], px[2]] != bg {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    found.then_some((min_x, min_y, max_x, max_y))
}

#[test]
fn quad_and_single_views_are_deterministic_and_framed() {
    let entity = unit_box_entity(Vec3::new(0.0, 0.0, 0.0), Vec3::new(20.0, 10.0, 4.0));
    let mut camera = CameraState::default();
    camera.set_z_up(true);
    let opts = SoftwareRenderOptions {
        width: 256,
        height: 256,
        view: SoftwareView::Quad,
        ..Default::default()
    };

    let first = render_scene(std::slice::from_ref(&entity), &camera, opts).expect("render quad");
    let second =
        render_scene(std::slice::from_ref(&entity), &camera, opts).expect("render quad again");
    assert_eq!(first.width, 256);
    assert_eq!(first.height, 256);
    assert_eq!(first.rgba.len(), 256 * 256 * 4);
    assert_eq!(
        first.rgba, second.rgba,
        "repeated renders must be byte-identical"
    );

    // Every quadrant of the 2x2 contact sheet must contain non-background silhouette pixels.
    for (qx, qy) in [(0, 0), (128, 0), (0, 128), (128, 128)] {
        let mut lit = 0usize;
        for y in (qy + 4)..(qy + 124) {
            for x in (qx + 4)..(qx + 124) {
                let px = first.pixel(x, y).expect("pixel");
                if [px[0], px[1], px[2]] != opts.background {
                    lit += 1;
                }
            }
        }
        assert!(
            lit > 100,
            "quadrant ({qx},{qy}) had too few silhouette pixels ({lit})"
        );
    }

    for view in [
        SoftwareView::Front,
        SoftwareView::Back,
        SoftwareView::Right,
        SoftwareView::Left,
        SoftwareView::Top,
        SoftwareView::Iso,
    ] {
        let img = render_scene(
            std::slice::from_ref(&entity),
            &camera,
            SoftwareRenderOptions {
                width: 128,
                height: 128,
                view,
                ..Default::default()
            },
        )
        .expect("render single view");
        let bbox = non_bg_bbox(&img, opts.background).expect("non-empty silhouette");
        assert!(bbox.2 > bbox.0 + 10 && bbox.3 > bbox.1 + 10);
    }
}

#[test]
fn hidden_back_edge_is_occluded_by_front_face() {
    let mut front = unit_box_entity(Vec3::new(-10.0, -1.0, -10.0), Vec3::new(10.0, 1.0, 10.0));
    front.edges.clear();
    let hidden_edge_entity = SceneEntity {
        id: EntityId::new("hidden-edge"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: false,
        faces: Vec::new(),
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        face_axes: Vec::new(),
        edges: vec![SceneCurve::Line {
            from: Vec3::new(-5.0, 8.0, 0.0),
            to: Vec3::new(5.0, 8.0, 0.0),
        }],
        bands: Vec::new(),
        band_owners: Vec::new(),
        edge_owners: vec![0],
    };

    let mut camera = CameraState::default();
    camera.set_z_up(true);
    let marker = [255, 0, 128];
    let img = render_scene(
        &[front, hidden_edge_entity],
        &camera,
        SoftwareRenderOptions {
            width: 128,
            height: 128,
            view: SoftwareView::Front,
            edge_color: marker,
            ..Default::default()
        },
    )
    .expect("render occlusion scene");

    let mut marker_pixels = 0usize;
    for y in 0..img.height {
        for x in 0..img.width {
            let px = img.pixel(x, y).expect("pixel");
            if [px[0], px[1], px[2]] == marker {
                marker_pixels += 1;
            }
        }
    }
    assert_eq!(
        marker_pixels, 0,
        "edge behind the solid front plate must be occluded"
    );
}

#[test]
fn section_plane_clips_geometry_and_caps_closed_solids() {
    let entity = unit_box_entity(Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 10.0));
    let mut camera = CameraState::default();
    camera.set_z_up(true);
    let opts = SoftwareRenderOptions {
        width: 128,
        height: 128,
        view: SoftwareView::Iso,
        section_plane: [1.0, 0.0, 0.0, 1.0],
        ..Default::default()
    };
    let clipped =
        render_scene(std::slice::from_ref(&entity), &camera, opts).expect("render clipped box");
    assert!(
        non_bg_bbox(&clipped, opts.background).is_none(),
        "entire box in x=[0,10] must be clipped by x + 1 > 0"
    );

    // Centered box cut in half by [0, -1, 0, 0] in Z-up front view must cap the exposed center.
    let centered = unit_box_entity(Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, 5.0, 5.0));
    let half_opts = SoftwareRenderOptions {
        width: 128,
        height: 128,
        view: SoftwareView::Front,
        section_plane: [0.0, -1.0, 0.0, 0.0],
        ..Default::default()
    };
    let half = render_scene(std::slice::from_ref(&centered), &camera, half_opts)
        .expect("render half-sectioned box");
    let center_px = half.pixel(64, 64).expect("center pixel");
    assert_ne!(
        [center_px[0], center_px[1], center_px[2]],
        half_opts.background,
        "sectioned closed solid must cap the exposed cut face at image center"
    );
}

#[test]
fn see_through_mode_reveals_back_edge_behind_front_plate() {
    let mut front = unit_box_entity(Vec3::new(-10.0, -1.0, -10.0), Vec3::new(10.0, 1.0, 10.0));
    front.edges.clear();
    let back_edge = SceneEntity {
        id: EntityId::new("back-edge"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: false,
        faces: Vec::new(),
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        face_axes: Vec::new(),
        edges: vec![SceneCurve::Line {
            from: Vec3::new(-5.0, 8.0, 0.0),
            to: Vec3::new(5.0, 8.0, 0.0),
        }],
        bands: Vec::new(),
        band_owners: Vec::new(),
        edge_owners: vec![0],
    };
    let mut camera = CameraState::default();
    camera.set_z_up(true);
    let marker = [255, 0, 128];
    let img = render_scene(
        &[front, back_edge],
        &camera,
        SoftwareRenderOptions {
            width: 128,
            height: 128,
            view: SoftwareView::Front,
            edge_color: marker,
            see_through: true,
            ..Default::default()
        },
    )
    .expect("render see-through scene");

    let mut marker_pixels = 0usize;
    for y in 0..img.height {
        for x in 0..img.width {
            let px = img.pixel(x, y).expect("pixel");
            if [px[0], px[1], px[2]] == marker {
                marker_pixels += 1;
            }
        }
    }
    assert!(
        marker_pixels > 10,
        "see-through mode must reveal back edge behind translucent front plate (found {marker_pixels} pixels)"
    );
}

#[test]
fn partial_band_uses_frame_basis_matching_scene_quads() {
    let band = SceneBand {
        low: Vec3::new(0.0, 0.0, 0.0),
        low_radius: 5.0,
        high: Vec3::new(0.0, 0.0, 10.0),
        high_radius: 5.0,
        normal: Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span: FRAC_PI_2,
        outward: true,
    };
    let mut camera = CameraState::default();
    camera.set_z_up(true);
    let vp = Viewport::new(128.0, 128.0);
    let scene_quads = band.quads(&camera, vp);
    let mut tris = Vec::new();
    collect_band_triangles(&band, 0, &camera, vp, &mut tris);
    let diff = (tris[0].pos[0] - scene_quads[0][0]).length();
    assert!(
        diff < 1e-5,
        "band start vertex diverged from SceneBand::quads by {diff}"
    );
}

#[test]
fn l_bracket_front_vertical_face_occludes_inner_bolt_hole_and_back_edges() {
    // Reproduces the exact Painter's Algorithm X-ray failure mode from Mounting Gusset:
    // a large exterior front vertical flange face whose centroid is farther from the Iso eye
    // than a small inner bolt-hole wall + bottom hole rim sitting behind the solid corner.
    let mut gusset = unit_box_entity(Vec3::new(0.0, -16.0, 0.0), Vec3::new(52.0, 16.0, 44.0));
    gusset.id = EntityId::new("gusset");
    // Face 2 is the front -Y exterior vertical face (y = -16, normal = (0, -1, 0)).
    // Add an inner cylindrical bolt-hole wall behind y = -16 (at x = 47, y = -10, z = 2..8, r = 2.1)
    // and its occluded circular rim edge at z = 2 (completely behind the solid y = -16 front face).
    let hole_face_idx = 99usize;
    gusset.bands.push(SceneBand {
        low: Vec3::new(47.0, -10.0, 2.0),
        low_radius: 2.1,
        high: Vec3::new(47.0, -10.0, 8.0),
        high_radius: 2.1,
        normal: Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span: std::f32::consts::TAU,
        outward: false,
    });
    gusset.band_owners.push(hole_face_idx);
    let hidden_edge_idx = gusset.edges.len();
    gusset.edges.push(SceneCurve::arc(
        Vec3::new(47.0, -10.0, 2.0),
        Vec3::new(0.0, 0.0, 1.0),
        2.1,
        0.0,
        std::f32::consts::TAU,
    ));
    gusset.edge_owners.push(hole_face_idx);

    let mut camera = CameraState::default();
    camera.set_z_up(true);
    camera.set_projection(Projection::Perspective);
    // Look straight toward the front -Y / +X corner where the bolt hole sits behind the solid wall.
    camera.set_orbit(0.45, 0.35);
    let vp = Viewport::new(256.0, 256.0);
    camera.fit(gusset.bounds().expect("gusset bounds"), vp);

    let mut styles = SoftwareStyleOverrides {
        transparent_background: true,
        ..Default::default()
    };
    // Color exterior body blue, inner bolt-hole wall vivid magenta, hidden rim vivid green.
    styles
        .entity_colors
        .insert(gusset.id.clone(), [40, 120, 230]);
    styles
        .face_colors
        .insert((gusset.id.clone(), hole_face_idx), [255, 0, 255]);
    styles
        .edge_colors
        .insert((gusset.id.clone(), hidden_edge_idx), [0, 255, 0]);

    let img = render_scene_styled(
        std::slice::from_ref(&gusset),
        &camera,
        SoftwareRenderOptions {
            width: 256,
            height: 256,
            view: SoftwareView::Current,
            edge_color: [20, 20, 24],
            ..Default::default()
        },
        Some(&styles),
    )
    .expect("render styled gusset");

    // Verify transparent background outside the silhouette.
    assert_eq!(
        img.pixel(0, 0),
        Some([0, 0, 0, 0]),
        "background corner must remain fully transparent"
    );

    // Every pixel in the image must have ZERO magenta inner-hole wall bleed and ZERO green
    // occluded rim edge bleed because the hole is completely enclosed behind solid walls.
    let mut magenta_bleed = 0usize;
    let mut green_bleed = 0usize;
    let mut blue_front_pixels = 0usize;
    for y in 0..img.height {
        for x in 0..img.width {
            let [r, g, b, a] = img.pixel(x, y).expect("pixel");
            if a == 0 {
                continue;
            }
            if r > 150 && b > 150 && g < 60 {
                magenta_bleed += 1;
            }
            if g > 180 && r < 40 && b < 40 {
                green_bleed += 1;
            }
            if b > r.saturating_add(40) && a == 255 {
                blue_front_pixels += 1;
            }
        }
    }
    assert!(
        blue_front_pixels > 2000,
        "expected substantial solid exterior coverage, got {blue_front_pixels}"
    );
    assert_eq!(
        magenta_bleed, 0,
        "inner bolt-hole wall must never bleed through solid exterior wall"
    );
    assert_eq!(
        green_bleed, 0,
        "hidden bolt-hole rim edge must never bleed through solid exterior wall"
    );
}

#[test]
fn intersecting_bodies_depth_test_pixel_by_pixel() {
    // Two crossing beams centered at the origin: Body A spans X=[-20,20], Y=[-3,3], Z=[-3,3];
    // Body B spans X=[-3,3], Y=[-20,20], Z=[-3,3]. Neither body is wholly in front of the other.
    let mut bar_x = unit_box_entity(Vec3::new(-20.0, -3.0, -3.0), Vec3::new(20.0, 3.0, 3.0));
    bar_x.id = EntityId::new("bar_x");
    bar_x.edges.clear();
    let mut bar_y = unit_box_entity(Vec3::new(-3.0, -20.0, -3.0), Vec3::new(3.0, 20.0, 3.0));
    bar_y.id = EntityId::new("bar_y");
    bar_y.edges.clear();

    // Place a vertical slab of bar_y cutting through bar_x vertically so the intersection
    // line runs across the middle of bar_x's top face.
    let mut slab_z = unit_box_entity(Vec3::new(-2.0, -2.0, -12.0), Vec3::new(2.0, 2.0, 12.0));
    slab_z.id = EntityId::new("slab_z");
    slab_z.edges.clear();

    let scene = [bar_x.clone(), bar_y.clone(), slab_z.clone()];
    let mut camera = CameraState::default();
    camera.set_z_up(true);
    camera.set_projection(Projection::Perspective);
    camera.set_named_view(NamedView::Iso);
    let vp = Viewport::new(256.0, 256.0);
    camera.fit(scene_bounds(&scene).expect("bounds"), vp);

    let mut styles = SoftwareStyleOverrides::default();
    styles.entity_colors.insert(bar_x.id.clone(), [230, 40, 40]);
    styles.entity_colors.insert(bar_y.id.clone(), [40, 90, 235]);
    styles
        .entity_colors
        .insert(slab_z.id.clone(), [40, 210, 80]);

    let img = render_scene_styled(
        &scene,
        &camera,
        SoftwareRenderOptions {
            width: 256,
            height: 256,
            view: SoftwareView::Current,
            draw_edges: false,
            ..Default::default()
        },
        Some(&styles),
    )
    .expect("render crossing bodies");

    let sample_world = |p: Vec3| -> [u8; 4] {
        let proj = camera.project(p, vp).expect("projected");
        img.pixel(proj.screen.x.floor() as u32, proj.screen.y.floor() as u32)
            .expect("in bounds")
    };

    // Upper protruding post of slab_z (z = +8) must be green on top of both crossing bars.
    let top_post = sample_world(Vec3::new(0.0, 0.0, 10.0));
    assert!(
        top_post[1] > top_post[0] + 40 && top_post[1] > top_post[2] + 40,
        "protruding Z post must win Z-buffer (green), got {top_post:?}"
    );
    // Front protruding arm of bar_x (x = +14) must be red.
    let arm_x = sample_world(Vec3::new(14.0, 0.0, 3.0));
    assert!(
        arm_x[0] > arm_x[1] + 40 && arm_x[0] > arm_x[2] + 40,
        "protruding X arm must win Z-buffer (red), got {arm_x:?}"
    );
    // Front protruding arm of bar_y (y = -14) must be blue.
    let arm_y = sample_world(Vec3::new(0.0, -14.0, 3.0));
    assert!(
        arm_y[2] > arm_y[0] + 40 && arm_y[2] > arm_y[1] + 40,
        "protruding Y arm must win Z-buffer (blue), got {arm_y:?}"
    );
    // Lower stem of slab_z behind the horizontal bar_x/bar_y intersection must NOT overwrite
    // the front top face of bar_x at (x = 8, y = 0, z = 3).
    let front_bar_x = sample_world(Vec3::new(8.0, 0.0, 3.0));
    assert!(
        front_bar_x[0] > front_bar_x[1] + 40,
        "bar_x front face must occlude geometry behind it, got {front_bar_x:?}"
    );
}

#[test]
fn transparent_background_and_see_through_preserve_straight_alpha() {
    let entity = unit_box_entity(Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, 5.0, 5.0));
    let mut camera = CameraState::default();
    camera.set_z_up(true);
    let styles = SoftwareStyleOverrides {
        transparent_background: true,
        ..Default::default()
    };

    let img = render_scene_styled(
        std::slice::from_ref(&entity),
        &camera,
        SoftwareRenderOptions {
            width: 128,
            height: 128,
            view: SoftwareView::Front,
            see_through: true,
            ..Default::default()
        },
        Some(&styles),
    )
    .expect("render transparent see-through");

    assert_eq!(img.pixel(0, 0), Some([0, 0, 0, 0]));
    let center = img.pixel(64, 64).expect("center");
    assert!(
        center[3] > 20 && center[3] < 240,
        "translucent center pixel over transparent background must carry partial alpha, got {center:?}"
    );
}

#[test]
fn see_through_is_invariant_to_scene_entity_order_and_orders_near_over_far() {
    let mut near = unit_box_entity(Vec3::new(-5.0, -3.0, -5.0), Vec3::new(5.0, -2.0, 5.0));
    near.id = EntityId::new("near_red");
    near.edges.clear();
    let mut far = unit_box_entity(Vec3::new(-5.0, 3.0, -5.0), Vec3::new(5.0, 4.0, 5.0));
    far.id = EntityId::new("far_blue");
    far.edges.clear();

    let mut camera = CameraState::default();
    camera.set_z_up(true);
    let mut styles = SoftwareStyleOverrides {
        transparent_background: true,
        ..Default::default()
    };
    styles.entity_colors.insert(near.id.clone(), [240, 40, 40]);
    styles.entity_colors.insert(far.id.clone(), [40, 80, 240]);

    let opts = SoftwareRenderOptions {
        width: 128,
        height: 128,
        view: SoftwareView::Front,
        draw_edges: false,
        see_through: true,
        ..Default::default()
    };
    let near_first =
        render_scene_styled(&[near.clone(), far.clone()], &camera, opts, Some(&styles))
            .expect("render near-first");
    let far_first =
        render_scene_styled(&[far, near], &camera, opts, Some(&styles)).expect("render far-first");

    assert_eq!(
        near_first.rgba, far_first.rgba,
        "see-through rendering must be byte-identical regardless of scene entity order"
    );
    let center = near_first.pixel(64, 64).expect("center pixel");
    assert!(
        center[0] > center[2].saturating_add(30) && center[3] > 100 && center[3] < 240,
        "nearer red body must visually dominate farther blue body in see-through blend, got {center:?}"
    );
}

#[test]
fn top_view_planar_face_has_uniform_shading_across_all_triangles() {
    // Multi-triangle flat planar plate at z = 3 viewed from Top perspective (Z-up):
    // camera-basis studio lighting must avoid any pole flip or per-triangle shading seam.
    let plate = unit_box_entity(Vec3::new(-12.0, -12.0, -3.0), Vec3::new(12.0, 12.0, 3.0));
    let mut camera = CameraState::new(Vec3::ZERO, 50.0);
    camera.set_z_up(true);
    camera.set_projection(Projection::Perspective);
    camera.set_named_view(NamedView::Top);
    let vp = Viewport::new(256.0, 256.0);
    camera.fit(plate.bounds().expect("plate bounds"), vp);

    let img = render_scene(
        std::slice::from_ref(&plate),
        &camera,
        SoftwareRenderOptions {
            width: 256,
            height: 256,
            view: SoftwareView::Current,
            draw_edges: false,
            ..Default::default()
        },
    )
    .expect("render top view");

    let reference = img.pixel(128, 128).expect("center");
    let mut max_variation = 0u32;
    for angle_deg in 0..72 {
        let a = (angle_deg as f32) * 5.0_f32.to_radians();
        let pt = Vec3::new(8.0 * a.cos(), 8.0 * a.sin(), 3.0);
        let proj = camera.project(pt, vp).expect("projected");
        let px = img
            .pixel(proj.screen.x.round() as u32, proj.screen.y.round() as u32)
            .expect("ring pixel");
        let dist = u32::from(px[0].abs_diff(reference[0]))
            + u32::from(px[1].abs_diff(reference[1]))
            + u32::from(px[2].abs_diff(reference[2]));
        max_variation = max_variation.max(dist);
    }
    assert_eq!(
        max_variation, 0,
        "planar CAD face viewed from Top must have zero shading variation across triangles"
    );
}
