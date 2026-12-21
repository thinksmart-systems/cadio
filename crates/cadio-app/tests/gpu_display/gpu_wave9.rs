//! Wave 9 GPU rendering verification: 3-point studio materials, ground contact shadow,
//! stencil-masked hatched section caps with through-hole preservation, and 3D gizmos.

use cadio_app::gpu::{GizmoMeshKind, GizmoPrimitive, MaterialPreset, Renderer};
use cadio_app::session::{SectionAxis, SectionPlane, Session};
use cadio_viewer::{
    CameraState, Emphasis, EntityId, NamedView, Projection, SceneBand, SceneEntity, Vec3, Viewport,
    wound_outward,
};

fn bgra_to_rgba(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    ]
}

fn srgb_tone(rgba: [u8; 4]) -> f32 {
    (f32::from(rgba[0]) + f32::from(rgba[1]) + f32::from(rgba[2])) / 3.0
}

fn cylinder_entity(radius: f32, half_height: f32) -> SceneEntity {
    let ring = |z: f32, flip: bool| -> Vec<Vec3> {
        let mut pts: Vec<Vec3> = (0..64)
            .map(|step| {
                let angle = std::f32::consts::TAU * step as f32 / 64.0;
                Vec3::new(radius * angle.cos(), radius * angle.sin(), z)
            })
            .collect();
        if flip {
            pts.reverse();
        }
        pts
    };
    SceneEntity {
        id: EntityId::new("cyl"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![ring(half_height, false), ring(-half_height, true)],
        face_owners: vec![0, 1],
        face_normals: Vec::new(),
        face_axes: vec![None, None],
        edges: Vec::new(),
        bands: vec![SceneBand {
            low: Vec3::new(0.0, 0.0, -half_height),
            low_radius: radius,
            high: Vec3::new(0.0, 0.0, half_height),
            high_radius: radius,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: std::f32::consts::TAU,
            outward: true,
        }],
        band_owners: vec![2],
        edge_owners: Vec::new(),
    }
}

pub(super) fn box_entity(min: Vec3, max: Vec3) -> SceneEntity {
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
        wound_outward(vec![p001, p101, p111, p011], Vec3::new(0.0, 0.0, 1.0)),
        wound_outward(vec![p000, p010, p110, p100], Vec3::new(0.0, 0.0, -1.0)),
        wound_outward(vec![p000, p100, p101, p001], Vec3::new(0.0, -1.0, 0.0)),
        wound_outward(vec![p010, p011, p111, p110], Vec3::new(0.0, 1.0, 0.0)),
        wound_outward(vec![p000, p001, p011, p010], Vec3::new(-1.0, 0.0, 0.0)),
        wound_outward(vec![p100, p110, p111, p101], Vec3::new(1.0, 0.0, 0.0)),
    ];
    SceneEntity {
        id: EntityId::new("box"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: (0..6).collect(),
        face_normals: Vec::new(),
        face_axes: vec![None; 6],
        edges: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        edge_owners: Vec::new(),
    }
}

#[derive(Debug)]
struct MaterialStats {
    mean_tone: f32,
    min_tone: f32,
    max_tone: f32,
    mean_r: f32,
    mean_b: f32,
    count: usize,
}

fn measure_material(
    renderer: &Renderer,
    mesh: &cadio_app::gpu::Mesh,
    matrix: [[f32; 4]; 4],
    width: u32,
    height: u32,
    preset: MaterialPreset,
) -> MaterialStats {
    renderer.set_material(preset);
    let pixels = renderer.render(mesh, matrix);
    let mut sum_tone = 0.0f64;
    let mut sum_r = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut min_tone = f32::INFINITY;
    let mut max_tone = f32::NEG_INFINITY;
    let mut count = 0usize;
    for y in 0..height {
        for x in 0..width {
            let rgba = bgra_to_rgba(&pixels, width, x, y);
            if rgba[3] != 255 {
                continue;
            }
            let t = srgb_tone(rgba);
            sum_tone += f64::from(t);
            sum_r += f64::from(rgba[0]);
            sum_b += f64::from(rgba[2]);
            min_tone = min_tone.min(t);
            max_tone = max_tone.max(t);
            count += 1;
        }
    }
    assert!(count > 500, "material {preset:?} rendered {count} pixels");
    MaterialStats {
        mean_tone: (sum_tone / count as f64) as f32,
        min_tone,
        max_tone,
        mean_r: (sum_r / count as f64) as f32,
        mean_b: (sum_b / count as f64) as f32,
        count,
    }
}

#[test]
fn material_presets_render_distinct_studio_profiles() {
    assert_eq!(MaterialPreset::default(), MaterialPreset::Clay);
    assert_eq!(MaterialPreset::Clay.as_str(), "clay");
    assert_eq!(MaterialPreset::Aluminum.as_str(), "aluminum");
    assert_eq!(MaterialPreset::Slate.as_str(), "slate");
    assert_eq!(MaterialPreset::Acrylic.as_str(), "acrylic");
    assert_eq!(MaterialPreset::parse("Clay"), Some(MaterialPreset::Clay));
    assert_eq!(
        MaterialPreset::parse("ALUMINUM"),
        Some(MaterialPreset::Aluminum)
    );
    assert_eq!(MaterialPreset::parse("slate"), Some(MaterialPreset::Slate));
    assert_eq!(
        MaterialPreset::parse("Acrylic"),
        Some(MaterialPreset::Acrylic)
    );
    assert_eq!(MaterialPreset::parse("wood"), None);

    let (width, height) = (320u32, 240u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    renderer.set_parts(true, false);

    let entity = cylinder_entity(5.0, 5.0);
    let viewport = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::new(Vec3::ZERO, 26.0);
    camera.set_named_view(NamedView::Iso);
    renderer.set_camera(&camera);
    let matrix = camera.view_projection(viewport).expect("matrix");
    let mesh = renderer.upload(&[entity], &camera, viewport);

    let clay = measure_material(
        &renderer,
        &mesh,
        matrix,
        width,
        height,
        MaterialPreset::Clay,
    );
    let aluminum = measure_material(
        &renderer,
        &mesh,
        matrix,
        width,
        height,
        MaterialPreset::Aluminum,
    );
    let slate = measure_material(
        &renderer,
        &mesh,
        matrix,
        width,
        height,
        MaterialPreset::Slate,
    );
    let acrylic = measure_material(
        &renderer,
        &mesh,
        matrix,
        width,
        height,
        MaterialPreset::Acrylic,
    );

    assert_eq!(clay.count, aluminum.count);
    assert_eq!(clay.count, slate.count);
    assert_eq!(clay.count, acrylic.count);
    assert!(
        clay.min_tone >= 105.0,
        "Clay lit surface must stay well above 105 sRGB tone (wall_coverage invariant): {clay:?}"
    );
    assert!(
        slate.mean_tone + 35.0 < clay.mean_tone,
        "Slate must be significantly darker than Clay: slate={slate:?}, clay={clay:?}"
    );
    assert!(
        (aluminum.max_tone - aluminum.min_tone) > (clay.max_tone - clay.min_tone) + 10.0,
        "Aluminum must exhibit stronger specular/contrast range than matte Clay: aluminum={aluminum:?}, clay={clay:?}"
    );
    assert!(
        acrylic.mean_b > acrylic.mean_r + 25.0,
        "Acrylic must carry a cool blue studio tint: {acrylic:?}"
    );
    assert!(
        (clay.mean_tone - aluminum.mean_tone).abs() > 2.0
            || (aluminum.max_tone - clay.max_tone).abs() > 10.0,
        "Aluminum and Clay must render distinctly: clay={clay:?}, aluminum={aluminum:?}"
    );
}

#[test]
fn ground_shadow_renders_soft_feathered_alpha_when_enabled() {
    let (width, height) = (320u32, 240u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    renderer.set_parts(true, false);

    let box_on_ground = box_entity(Vec3::new(-3.0, 0.0, -3.0), Vec3::new(3.0, 5.0, 3.0));
    let viewport = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::new(Vec3::new(0.0, 2.0, 0.0), 26.0);
    camera.set_named_view(NamedView::Iso);
    let matrix = camera.view_projection(viewport).expect("matrix");
    let mesh = renderer.upload(&[box_on_ground], &camera, viewport);

    renderer.set_ground_shadow(false);
    let without_shadow = renderer.render(&mesh, matrix);
    let translucent_without = (0..width * height)
        .filter(|i| {
            let a = without_shadow[(*i * 4 + 3) as usize];
            a > 0 && a < 255
        })
        .count();

    renderer.set_ground_shadow(true);
    let with_shadow = renderer.render(&mesh, matrix);
    let mut shadow_pixels = 0usize;
    let mut max_shadow_alpha = 0u8;
    let mut min_shadow_alpha = 255u8;
    for y in 0..height {
        for x in 0..width {
            let without_a = without_shadow[((y * width + x) * 4 + 3) as usize];
            let rgba = bgra_to_rgba(&with_shadow, width, x, y);
            if without_a == 0 && rgba[3] > 0 && rgba[3] <= 70 {
                shadow_pixels += 1;
                max_shadow_alpha = max_shadow_alpha.max(rgba[3]);
                min_shadow_alpha = min_shadow_alpha.min(rgba[3]);
                assert!(
                    srgb_tone(rgba) < 75.0,
                    "shadow pixel should be dark, got {rgba:?}"
                );
            }
        }
    }
    assert!(
        shadow_pixels > 150,
        "ground shadow should render soft floor pixels around the box: {shadow_pixels} (baseline partial={translucent_without})"
    );
    assert!(
        max_shadow_alpha <= 65 && min_shadow_alpha <= 10,
        "ground shadow alpha should peak near ~0.20 (<=65) and feather smoothly toward 0: {min_shadow_alpha}..{max_shadow_alpha}"
    );
    let corner_alpha = bgra_to_rgba(&with_shadow, width, 2, 2)[3];
    assert_eq!(corner_alpha, 0, "far viewport corner must remain clear");

    // Ghost mode suppresses ground shadow.
    renderer.set_ghost(true);
    let ghost_frame = renderer.render(&mesh, matrix);
    let corner_ground = camera
        .project(Vec3::new(4.2, -0.002, 4.2), viewport)
        .unwrap();
    let gx = corner_ground.screen.x.round() as u32;
    let gy = corner_ground.screen.y.round() as u32;
    assert_eq!(
        bgra_to_rgba(&ghost_frame, width, gx, gy)[3],
        0,
        "ghost mode must not draw ground shadow"
    );
}

#[test]
fn section_cap_renders_hatched_solid_and_leaves_through_hole_uncapped() {
    let (width, height) = (400u32, 320u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    renderer.set_parts(true, false);

    // Build a closed plate (20 x 16 x 8) with a vertical Z through-hole (radius 3.5).
    let mut session = Session::new();
    let f1 = session
        .create_body(20.0, 16.0, 4.0, 4.0, None, None)
        .expect("plate")
        .id
        .clone();
    session.cut_hole(&f1, 3.5).expect("through hole");
    let scene = session.scene();

    let viewport = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::new(Vec3::ZERO, 34.0);
    camera.set_named_view(NamedView::Iso);
    renderer.set_camera(&camera);
    let matrix = camera.view_projection(viewport).expect("matrix");
    let mesh = renderer.upload(&scene, &camera, viewport);

    // Slice along X at x = 0 keeping x <= 0 (`flip: false` discards x > 0), exposing the x = 0
    // cross-section directly toward the Iso camera (+X, +Y, +Z).
    let section = SectionPlane {
        enabled: true,
        axis: SectionAxis::X,
        offset: 0.0,
        flip: false,
    };
    renderer.set_section_plane(section.clip_plane_equation());
    let pixels = renderer.render(&mesh, matrix);

    // Sample a region on the cut plane x = 0 inside the upper solid wall (y in [4.5, 7.2], z in [-2.8, 2.8]).
    let mut solid_tones = Vec::new();
    let mut neutral_clay_solid = 0usize;
    let mut solid_samples = 0usize;
    for iy in 0..18 {
        for iz in 0..24 {
            let y = 4.6 + 2.5 * (iy as f32 / 17.0);
            let z = -2.8 + 5.6 * (iz as f32 / 23.0);
            let p = camera
                .project(Vec3::new(0.0, y, z), viewport)
                .expect("solid cap point");
            let px = p.screen.x.round() as u32;
            let py = p.screen.y.round() as u32;
            let rgba = bgra_to_rgba(&pixels, width, px, py);
            assert_eq!(rgba[3], 255, "cut solid cap at ({px},{py}) must be opaque");
            solid_tones.push(srgb_tone(rgba).round() as i32);
            if (i32::from(rgba[2]) - i32::from(rgba[0])).abs() <= 14 {
                neutral_clay_solid += 1;
            }
            solid_samples += 1;
        }
    }
    let min_cap = *solid_tones.iter().min().unwrap();
    let max_cap = *solid_tones.iter().max().unwrap();
    assert!(
        max_cap - min_cap >= 20,
        "hatched section cap must contain distinct stripe and fill tones (got {min_cap}..{max_cap})"
    );
    assert!(
        min_cap > 70,
        "hatched section cap stripes should remain above near-black edge threshold 70 (got {min_cap})"
    );
    assert!(
        neutral_clay_solid > solid_samples * 8 / 10,
        "default Clay section cap should inherit neutral Clay colour rather than hardcoded blue-grey: {neutral_clay_solid}/{solid_samples}"
    );

    // Now test inside the open through-hole on the cut plane x = 0 (y = 0.0, z = 0.0):
    // From Iso (+1, +1, +1), the ray through (0, 0, 0) enters the open air of the hole at x=0 and
    // hits the neutral Clay rear bore wall (not the blue-slate hatched cap!).
    let hole_pt = camera
        .project(Vec3::new(0.0, 0.0, 0.0), viewport)
        .expect("hole center");
    let hx = hole_pt.screen.x.round() as u32;
    let hy = hole_pt.screen.y.round() as u32;
    let hole_pick = renderer.pick(&mesh, matrix, hx, hy);
    assert!(
        hole_pick.is_some(),
        "center of cut hole from Iso sees the rear curved bore wall"
    );
    let hole_rgba = bgra_to_rgba(&pixels, width, hx, hy);
    // The rear bore wall in Clay is neutral/warm grey (tone > 150, |B - R| <= 12), whereas the
    // hatched section cap has blue-slate tint (B - R > 15) or dark hatch stripe (< 120).
    let hole_tone = srgb_tone(hole_rgba);
    assert!(
        hole_tone > 145.0 && (i32::from(hole_rgba[2]) - i32::from(hole_rgba[0])).abs() <= 14,
        "pixel inside cut through-hole must show the Clay bore wall rather than hatched cap: rgba={hole_rgba:?}"
    );

    // Also verify a cut hollow plate viewed along the Z-axis hole sees empty transparent space
    // (alpha == 0) right through the open hole, proving the stencil cap does NOT fill the hole!
    let mut hole_cam = CameraState::new(Vec3::ZERO, 34.0);
    hole_cam.orbit(0.25, 0.1);
    let hole_matrix = hole_cam.view_projection(viewport).expect("hole matrix");
    let hole_pixels = renderer.render(&mesh, hole_matrix);
    let through_pt = hole_cam
        .project(Vec3::new(-1.0, 0.0, 0.0), viewport)
        .expect("through hole point");
    let tx = through_pt.screen.x.round() as u32;
    let ty = through_pt.screen.y.round() as u32;
    assert_eq!(
        bgra_to_rgba(&hole_pixels, width, tx, ty)[3],
        0,
        "ray passing straight through cut through-hole must remain unpainted (alpha == 0), not capped"
    );
}

#[test]
fn gizmos_preserve_axis_colours_foreshorten_in_3d_and_xray_when_occluded() {
    let (width, height) = (360u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let viewport = Viewport::new(width as f32, height as f32);

    // Empty scene mesh to test standalone 3D gizmos + sweep wedge and axis colour.
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Iso);
    renderer.set_camera(&camera);
    let matrix = camera.view_projection(viewport).expect("matrix");
    let empty_mesh = renderer.upload(&[], &camera, viewport);

    let gizmos = [
        GizmoPrimitive {
            kind: GizmoMeshKind::Hub {
                center: [0.0, 0.0, 0.0],
                radius: 0.35,
            },
            colour: [0.85, 0.85, 0.85, 1.0],
            active: false,
            hovered: false,
        },
        GizmoPrimitive {
            kind: GizmoMeshKind::Arrow {
                origin: [0.0, 0.0, 0.0],
                axis: [1.0, 0.0, 0.0],
                length: 3.5,
                shaft_radius: 0.14,
                head_length: 0.75,
                head_radius: 0.34,
                anchor_radius: 0.22,
            },
            colour: [0.90, 0.06, 0.06, 1.0],
            active: false,
            hovered: false,
        },
        GizmoPrimitive {
            kind: GizmoMeshKind::Ring {
                center: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                major_radius: 2.6,
                tube_radius: 0.12,
                sweep: Some((0.0, std::f32::consts::FRAC_PI_2)),
            },
            colour: [0.06, 0.24, 0.92, 1.0],
            active: true,
            hovered: false,
        },
    ];
    renderer.set_gizmos(&gizmos);
    let pixels = renderer.render(&empty_mesh, matrix);

    // (a) Red X arrow must produce red-dominant pixels after decoding the capture’s BGRA byte order.
    let x_mid = camera
        .project(Vec3::new(1.8, 0.0, 0.0), viewport)
        .expect("x arrow");
    let x_rgba = bgra_to_rgba(
        &pixels,
        width,
        x_mid.screen.x.round() as u32,
        x_mid.screen.y.round() as u32,
    );
    assert_eq!(x_rgba[3], 255, "Red X arrow must be opaque");
    assert!(
        i32::from(x_rgba[0]) > i32::from(x_rgba[2]) + 100
            && i32::from(x_rgba[0]) > i32::from(x_rgba[1]) + 100,
        "Red X arrow must be red-dominant in RGBA: {x_rgba:?}"
    );

    // Blue Z ring at angle pi (u = -1, v = 0 -> (-2.6, 0, 0) or check along ring in XY plane).
    // Note `basis([0, 0, 1])` gives u = (0, -1, 0) or (0, 1, 0); search ring points around z=0.
    let mut blue_ring_hits = 0usize;
    for step in 0..32 {
        let a = std::f32::consts::TAU * step as f32 / 32.0;
        let pt = camera
            .project(Vec3::new(2.6 * a.cos(), 2.6 * a.sin(), 0.0), viewport)
            .expect("ring pt");
        let rgba = bgra_to_rgba(
            &pixels,
            width,
            pt.screen.x.round() as u32,
            pt.screen.y.round() as u32,
        );
        if rgba[3] == 255 && i32::from(rgba[2]) > i32::from(rgba[0]) + 80 {
            blue_ring_hits += 1;
        }
    }
    assert!(
        blue_ring_hits >= 16,
        "Blue Z ring must render blue-dominant opaque pixels: {blue_ring_hits}"
    );

    // Translucent sweep wedge inside `basis([0, 0, 1])` `(u=+Y, v=-X)` first quarter (0..pi/2).
    let mut sweep_hits = 0usize;
    for step in 1..12 {
        let a = std::f32::consts::FRAC_PI_2 * (step as f32 / 12.0);
        let sx = -1.4 * a.sin();
        let sy = 1.4 * a.cos();
        let pt = camera
            .project(Vec3::new(sx, sy, 0.0), viewport)
            .expect("sweep pt");
        let rgba = bgra_to_rgba(
            &pixels,
            width,
            pt.screen.x.round() as u32,
            pt.screen.y.round() as u32,
        );
        if rgba[3] > 20 && rgba[3] < 140 && rgba[2] > rgba[0] {
            sweep_hits += 1;
        }
    }
    assert!(
        sweep_hits >= 4,
        "Rotate ring sweep should render translucent sector pixels: {sweep_hits}"
    );

    // (b) Perspective foreshortening: compare X-axis arrow viewed from Front (perpendicular) vs
    // tilted near Right (aimed toward camera).
    let single_x = [GizmoPrimitive {
        kind: GizmoMeshKind::Arrow {
            origin: [0.0, 0.0, 0.0],
            axis: [1.0, 0.0, 0.0],
            length: 4.0,
            shaft_radius: 0.14,
            head_length: 0.8,
            head_radius: 0.35,
            anchor_radius: 0.22,
        },
        colour: [0.90, 0.08, 0.08, 1.0],
        active: false,
        hovered: false,
    }];
    renderer.set_gizmos(&single_x);

    let span_for = |cam: CameraState| -> u32 {
        let mut c = cam;
        c.set_projection(Projection::Perspective);
        renderer.set_camera(&c);
        let m = c.view_projection(viewport).expect("m");
        let frame = renderer.render(&empty_mesh, m);
        let mut min_x = width;
        let mut max_x = 0;
        for y in 0..height {
            for x in 0..width {
                if bgra_to_rgba(&frame, width, x, y)[3] > 0 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                }
            }
        }
        max_x.saturating_sub(min_x)
    };
    let mut perp_cam = CameraState::new(Vec3::new(2.0, 0.0, 0.0), 12.0);
    perp_cam.set_named_view(NamedView::Front);
    let perp_span = span_for(perp_cam);

    let mut tilted_cam = CameraState::new(Vec3::new(2.0, 0.0, 0.0), 12.0);
    tilted_cam.set_named_view(NamedView::Right);
    tilted_cam.orbit(-0.22, 0.15);
    let tilted_span = span_for(tilted_cam);
    assert!(
        perp_span > tilted_span * 2,
        "Arrow tilted toward camera must foreshorten cleanly: perp={perp_span}, tilted={tilted_span}"
    );

    // (c) X-ray occlusion: an opaque wall at z in [-1, 1] with an arrow at z = +2.5 (front) vs
    // z = -2.5 (behind the wall).
    let wall = box_entity(Vec3::new(-4.0, -3.0, -1.0), Vec3::new(4.0, 3.0, 1.0));
    let mut front_cam = CameraState::new(Vec3::ZERO, 16.0);
    front_cam.set_named_view(NamedView::Front);
    renderer.set_camera(&front_cam);
    renderer.set_parts(true, false);
    let wall_mesh = renderer.upload(&[wall], &front_cam, viewport);
    let wall_matrix = front_cam.view_projection(viewport).expect("wall matrix");

    renderer.set_gizmos(&[]);
    let bare_wall = renderer.render(&wall_mesh, wall_matrix);

    let arrow_at_z = |z: f32| {
        [GizmoPrimitive {
            kind: GizmoMeshKind::Arrow {
                origin: [-2.0, 0.0, z],
                axis: [1.0, 0.0, 0.0],
                length: 4.0,
                shaft_radius: 0.20,
                head_length: 0.9,
                head_radius: 0.45,
                anchor_radius: 0.25,
            },
            colour: [0.90, 0.05, 0.05, 1.0],
            active: false,
            hovered: false,
        }]
    };
    renderer.set_gizmos(&arrow_at_z(2.5));
    let front_pixels = renderer.render(&wall_mesh, wall_matrix);

    renderer.set_gizmos(&arrow_at_z(-2.5));
    let behind_pixels = renderer.render(&wall_mesh, wall_matrix);

    let probe = front_cam
        .project(Vec3::new(0.0, 0.0, 1.0), viewport)
        .expect("wall center");
    let px = probe.screen.x.round() as u32;
    let py = probe.screen.y.round() as u32;
    let bare_rgba = bgra_to_rgba(&bare_wall, width, px, py);
    let front_rgba = bgra_to_rgba(&front_pixels, width, px, py);
    let behind_rgba = bgra_to_rgba(&behind_pixels, width, px, py);

    let redness = |c: [u8; 4]| i32::from(c[0]) - i32::from(c[2]);
    assert!(
        redness(front_rgba) > 120,
        "Front arrow must render bright opaque red: {front_rgba:?}"
    );
    assert!(
        redness(behind_rgba) > redness(bare_rgba) + 12,
        "Occluded arrow behind wall must still bleed softly via X-ray pass: bare={bare_rgba:?}, behind={behind_rgba:?}"
    );
    assert!(
        redness(behind_rgba) * 2 < redness(front_rgba),
        "Occluded X-ray arrow must be substantially dimmer/blended than unoccluded front arrow: front={front_rgba:?}, behind={behind_rgba:?}"
    );
}

#[test]
fn section_preserves_the_finish_on_surviving_exterior_faces() {
    let renderer = Renderer::new(128, 128).expect("GPU required");
    let vp = Viewport::new(128., 128.);
    let mut camera = CameraState::new(Vec3::ZERO, 24.);
    camera.set_named_view(NamedView::Front);
    camera.set_projection(Projection::Orthographic);
    renderer.set_camera(&camera);
    renderer.set_parts(true, false);
    let body = box_entity(Vec3::new(-5., -5., -1.), Vec3::new(5., 5., 1.));
    let mesh = renderer.upload(&[body], &camera, vp);
    let matrix = camera.view_projection(vp).unwrap();
    for material in [
        MaterialPreset::Aluminum,
        MaterialPreset::Clay,
        MaterialPreset::Acrylic,
        MaterialPreset::Slate,
    ] {
        renderer.set_material(material);
        renderer.set_section_plane([0.; 4]);
        let solid = renderer.render(&mesh, matrix);
        renderer.set_section_plane([1., 0., 0., 0.]);
        let cut = renderer.render(&mesh, matrix);
        for x in 32..56 {
            let a = bgra_to_rgba(&solid, 128, x, 64);
            let b = bgra_to_rgba(&cut, 128, x, 64);
            assert_eq!(a[3], 255);
            assert!(
                a.iter().zip(b).all(|(l, r)| l.abs_diff(r) <= 1),
                "{material:?} {x} {a:?} {b:?}"
            );
            assert_eq!(bgra_to_rgba(&cut, 128, 127 - x, 64)[3], 0);
        }
    }
}
