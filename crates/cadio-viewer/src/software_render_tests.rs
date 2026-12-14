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
    collect_band_triangles(&band, &camera, vp, &mut tris);
    let diff = (tris[0].pos[0] - scene_quads[0][0]).length();
    assert!(
        diff < 1e-5,
        "band start vertex diverged from SceneBand::quads by {diff}"
    );
}
