//! Phase 1 GPU & display matrix across all 8 `SurfaceDef` variants, open/solid bodies,
//! curved edge families (`Circle`, `Arc`, `Ellipse`, `Nurbs`), and Sweep/Loft/Variable-Fillet.

mod fixtures_analytic;
mod fixtures_freeform;

use std::f64::consts::{FRAC_PI_2, PI};

use cadio_app::agent::{Host, Request, Response};
use cadio_app::gpu::{Renderer, band_vertices};
use cadio_app::session::{EvaluatedDocument, Feature, Placement, Session, display};
use cadio_kernel::fillet_variable::fillet_edge_variable;
use cadio_kernel::loft::{LoftSection, SweepOptions, loft_sections, sweep_along_curve};
use cadio_model::{
    Body, CurveDef, EntityId, NurbsCurve, Plane, Point3, Profile, SurfaceDef, Tolerance, Vector3,
};
use cadio_viewer::{CameraState, NamedView, SceneCurve, SceneEntity, Vec3, Viewport};
use serde_json::{Value, json};

use fixtures_analytic::{
    closed_elliptical_prism, closed_sphere_ball, closed_torus_body, open_arc_surface_sheet,
    open_plane_sheet, open_spherical_cap, open_torus_patch,
};
use fixtures_freeform::{
    closed_revolution_sector_solid, open_curved_revolution_sheet, open_nurbs_extrusion_sheet,
    open_nurbs_patch_sheet,
};

const CAPTURE_W: u32 = 1280;
const CAPTURE_H: u32 = 720;
const BG: [u8; 3] = [18, 20, 24];

fn call(host: &mut Host, id: &str, params: Value) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    })
}

fn unbase64(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let index = |byte: u8| {
        alphabet
            .iter()
            .position(|candidate| *candidate == byte)
            .expect("valid base64 byte") as u32
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let mut packed = 0u32;
        let mut padding = 0;
        for (place, byte) in chunk.iter().enumerate() {
            if *byte == b'=' {
                padding += 1;
                packed <<= 6;
            } else {
                packed |= index(*byte) << (18 - 6 * place);
            }
        }
        out.push((packed >> 16) as u8);
        if padding < 2 {
            out.push((packed >> 8) as u8);
        }
        if padding < 1 {
            out.push(packed as u8);
        }
    }
    out
}

fn host_from_body(body: Body, id: &str) -> Host {
    let mut eval = EvaluatedDocument::from_session(Session::new());
    eval.features.push(Feature {
        id: id.to_owned(),
        name: id.to_owned(),
        suppressed: false,
        hidden: false,
        size: Session::body_extent(&body) as f32,
        top_fillet: None,
        four_edge: None,
        fillet: None,
        geometry: true,
        body: Some(std::sync::Arc::new(body)),
        recipe: None,
        placement: Placement::default(),
        sketch_constraints: Vec::new(),
        datum: None,
    });
    eval.next_feature = 2;
    let mut session = Session::new();
    session.apply_evaluated(eval);
    Host::with_session(session)
}

fn body_has_surface(body: &Body, pred: impl Fn(&SurfaceDef) -> bool) -> bool {
    body.surfaces.iter().any(pred)
}

type DisplayTri = ([f32; 3], [f32; 3], [f32; 3], [f32; 3]);

/// Extract all rendered triangles `(a, b, c, normal)` from a `SceneEntity` (polygon faces fanned
/// exactly as `gpu::push_polygon` does, plus curved `SceneBand` strips via `gpu::band_vertices`).
fn entity_triangles(entity: &SceneEntity) -> Vec<DisplayTri> {
    let mut tris = Vec::new();
    for (idx, ring) in entity.faces.iter().enumerate() {
        assert!(
            ring.len() >= 3,
            "entity {} face piece {idx} has < 3 vertices ({})",
            entity.id,
            ring.len()
        );
        for p in ring {
            assert!(
                p.is_finite(),
                "entity {} face piece {idx} has non-finite point {p:?}",
                entity.id
            );
        }
        let stated_normal = entity.face_normals.get(idx).copied();
        if let Some(n) = stated_normal {
            assert!(
                n.is_finite() && n.length() > 1e-6,
                "entity {} face piece {idx} has invalid face_normal {n:?}",
                entity.id
            );
        }
        for i in 1..ring.len() - 1 {
            let (a, b, c) = (ring[0], ring[i], ring[i + 1]);
            let cross = (b - a).cross(c - a);
            if let (Some(n_tri), Some(n_stated)) = (cross.normalize(), stated_normal) {
                assert!(
                    n_tri.dot(n_stated) > 0.99,
                    "entity {} face piece {idx} tri normal {n_tri:?} disagrees with face_normal {n_stated:?}",
                    entity.id
                );
            }
            let normal = cross.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
            tris.push((
                [a.x, a.y, a.z],
                [b.x, b.y, b.z],
                [c.x, c.y, c.z],
                [normal.x, normal.y, normal.z],
            ));
        }
    }
    for (idx, band) in entity.bands.iter().enumerate() {
        assert!(
            band.low.is_finite()
                && band.high.is_finite()
                && band.normal.is_finite()
                && band.low_radius.is_finite()
                && band.high_radius.is_finite()
                && band.start.is_finite()
                && band.span.is_finite(),
            "entity {} band {idx} has non-finite parameter: {band:?}",
            entity.id
        );
        let verts = band_vertices(band, 48);
        assert!(
            !verts.is_empty(),
            "entity {} band {idx} produced zero vertices",
            entity.id
        );
        for tri in verts.as_chunks::<3>().0 {
            for (pos, norm) in tri {
                assert!(
                    pos.iter().all(|v| v.is_finite()) && norm.iter().all(|v| v.is_finite()),
                    "entity {} band {idx} produced non-finite vertex/normal",
                    entity.id
                );
                let len = (norm[0] * norm[0] + norm[1] * norm[1] + norm[2] * norm[2]).sqrt();
                assert!(
                    len > 0.5,
                    "entity {} band {idx} zero normal {norm:?}",
                    entity.id
                );
            }
            let (a, b, c) = (tri[0].0, tri[1].0, tri[2].0);
            let ab = Vec3::new(b[0] - a[0], b[1] - a[1], b[2] - a[2]);
            let ac = Vec3::new(c[0] - a[0], c[1] - a[1], c[2] - a[2]);
            if let Some(geom_n) = ab.cross(ac).normalize() {
                let n0 = Vec3::new(tri[0].1[0], tri[0].1[1], tri[0].1[2]);
                assert!(
                    geom_n.dot(n0) > 0.0,
                    "entity {} band {idx} winding {geom_n:?} opposes vertex normal {n0:?}",
                    entity.id
                );
            }
            tris.push((a, b, c, tri[0].1));
        }
    }
    tris
}

fn signed_mesh_volume(tris: &[DisplayTri]) -> f64 {
    let mut vol = 0.0_f64;
    for &(a, b, c, _) in tris {
        let ax = a[0] as f64;
        let ay = a[1] as f64;
        let az = a[2] as f64;
        let bx = (b[0] - a[0]) as f64;
        let by = (b[1] - a[1]) as f64;
        let bz = (b[2] - a[2]) as f64;
        let cx = (c[0] - a[0]) as f64;
        let cy = (c[1] - a[1]) as f64;
        let cz = (c[2] - a[2]) as f64;
        let nx = by * cz - bz * cy;
        let ny = bz * cx - bx * cz;
        let nz = bx * cy - by * cx;
        vol += (ax * nx + ay * ny + az * nz) / 6.0;
    }
    vol
}

fn assert_tessellation_valid(label: &str, entity: &SceneEntity, expect_closed: bool) {
    assert_eq!(
        entity.closed, expect_closed,
        "{label}: expected entity.closed == {expect_closed}"
    );
    assert_eq!(
        entity.faces.len(),
        entity.face_normals.len(),
        "{label}: face_normals len"
    );
    assert_eq!(
        entity.faces.len(),
        entity.face_owners.len(),
        "{label}: face_owners len"
    );
    assert_eq!(
        entity.bands.len(),
        entity.band_owners.len(),
        "{label}: band_owners len"
    );
    assert_eq!(
        entity.edges.len(),
        entity.edge_owners.len(),
        "{label}: edge_owners len"
    );

    let tris = entity_triangles(entity);
    assert!(
        !tris.is_empty(),
        "{label}: display tessellation produced no triangles"
    );

    for curve in &entity.edges {
        match *curve {
            SceneCurve::Line { from, to } => {
                assert!(
                    from.is_finite() && to.is_finite(),
                    "{label}: non-finite line edge"
                );
            }
            SceneCurve::Arc {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                assert!(
                    centre.is_finite()
                        && normal.is_finite()
                        && radius.is_finite()
                        && start.is_finite()
                        && span.is_finite(),
                    "{label}: non-finite arc edge"
                );
            }
            SceneCurve::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => {
                assert!(
                    centre.is_finite()
                        && normal.is_finite()
                        && x_axis.is_finite()
                        && major.is_finite()
                        && minor.is_finite()
                        && start.is_finite()
                        && span.is_finite(),
                    "{label}: non-finite ellipse edge"
                );
            }
        }
    }

    if expect_closed {
        let vol = signed_mesh_volume(&tris);
        assert!(
            vol > 0.0,
            "{label}: closed solid must have positive signed outward mesh volume, got {vol}"
        );
    }
}

/// Verify curved edges in `entity.edges` are smoothly sampled (never missing or collapsed to
/// a single 2-point straight chord).
fn assert_curved_edges_smooth(
    label: &str,
    entity: &SceneEntity,
    camera: &CameraState,
    viewport: Viewport,
) {
    assert!(!entity.edges.is_empty(), "{label}: expected edges");
    let has_smooth_analytic = entity.edges.iter().any(|curve| match curve {
        SceneCurve::Arc { .. } | SceneCurve::Ellipse { .. } => {
            let pts = curve.sampled(camera, viewport);
            pts.len() >= 8 && pts.iter().all(|p| p.is_finite())
        }
        SceneCurve::Line { .. } => false,
    });
    let line_segments: Vec<(Vec3, Vec3)> = entity
        .edges
        .iter()
        .filter_map(|curve| match *curve {
            SceneCurve::Line { from, to } => Some((from, to)),
            _ => None,
        })
        .collect();
    let has_smooth_polyline = if line_segments.len() >= 8 {
        // Check that polyline vertices do not all lie on one straight line.
        let p0 = line_segments[0].0;
        let far = line_segments
            .iter()
            .map(|(_, to)| *to)
            .max_by(|a, b| (*a - p0).length().total_cmp(&(*b - p0).length()))
            .unwrap_or(p0);
        let dir = (far - p0).normalize();
        dir.is_some_and(|d| {
            let max_dev = line_segments
                .iter()
                .map(|(a, _)| {
                    let v = *a - p0;
                    (v - d * v.dot(d)).length()
                })
                .fold(0.0_f32, f32::max);
            max_dev > 1e-2
        })
    } else {
        false
    };
    assert!(
        has_smooth_analytic || has_smooth_polyline,
        "{label}: curved edges missing or collapsed to 2-point chords (edges: {})",
        entity.edges.len()
    );
}

fn check_pixel_buffer_shading(label: &str, mode: &str, pixels: &[u8], expect_edges: bool) {
    assert_eq!(pixels.len(), (CAPTURE_W * CAPTURE_H * 4) as usize);
    let mut fg_count = 0usize;
    let mut min_luma = 255u32;
    let mut max_luma = 0u32;
    let mut edge_dark_pixels = 0usize;
    for px in pixels.as_chunks::<4>().0 {
        if px[3] < 64 {
            continue;
        }
        fg_count += 1;
        let luma = (px[0] as u32 + px[1] as u32 + px[2] as u32) / 3;
        min_luma = min_luma.min(luma);
        max_luma = max_luma.max(luma);
        if luma < 70 {
            edge_dark_pixels += 1;
        }
    }
    let total = (CAPTURE_W * CAPTURE_H) as usize;
    assert!(
        fg_count > total / 200,
        "{label} [{mode}]: foreground too sparse ({fg_count} / {total})"
    );
    assert!(
        max_luma > 30 && max_luma.saturating_sub(min_luma) >= 12,
        "{label} [{mode}]: expected non-uniform shaded geometry, luma range [{min_luma}, {max_luma}]"
    );
    if expect_edges {
        assert!(
            edge_dark_pixels > 20,
            "{label} [{mode}]: expected visible dark edge pixels, got {edge_dark_pixels}"
        );
    }
}

fn check_capture_png(label: &str, host: &mut Host) {
    let captured = call(
        host,
        "view.capture",
        json!({ "width": CAPTURE_W, "height": CAPTURE_H, "background": BG }),
    );
    if !captured.ok {
        let msg = captured
            .error
            .as_ref()
            .and_then(|e| e["message"].as_str())
            .unwrap_or("");
        if msg.contains("no adapter") {
            eprintln!("SKIP: {label} view.capture: {msg}");
            return;
        }
        panic!("{label}: view.capture failed: {captured:?}");
    }
    let result = captured.result.expect("capture result");
    assert_eq!(result["mime"], json!("image/png"));
    assert_eq!(result["width"], json!(CAPTURE_W));
    assert_eq!(result["height"], json!(CAPTURE_H));
    let png = unbase64(result["data"].as_str().expect("base64 png"));
    let image = image::load_from_memory(&png).expect("valid PNG").to_rgba8();
    assert_eq!((image.width(), image.height()), (CAPTURE_W, CAPTURE_H));

    let corner = image.get_pixel(2, 2).0;
    assert_eq!(corner[3], 255, "{label}: opaque background");
    let mut fg_count = 0usize;
    let mut min_luma = 255u32;
    let mut max_luma = 0u32;
    for pixel in image.pixels() {
        let differs = pixel.0[..3]
            .iter()
            .zip(corner[..3].iter())
            .any(|(c, bg)| c.abs_diff(*bg) > 8);
        if differs {
            fg_count += 1;
            let luma = (pixel.0[0] as u32 + pixel.0[1] as u32 + pixel.0[2] as u32) / 3;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
        }
    }
    let total = (CAPTURE_W * CAPTURE_H) as usize;
    assert!(
        fg_count > total / 200,
        "{label} [view.capture]: foreground too sparse ({fg_count} / {total})"
    );
    assert!(
        fg_count < total * 98 / 100,
        "{label} [view.capture]: frame must retain distinct background"
    );
    assert!(
        max_luma > 30 && max_luma.saturating_sub(min_luma) >= 12,
        "{label} [view.capture]: non-uniform shaded geometry required, luma [{min_luma}, {max_luma}]"
    );
}

fn verify_gpu_modes_and_capture(label: &str, host: &mut Host, expect_edges: bool) {
    let scene = host.session().scene();
    assert!(!scene.is_empty(), "{label}: empty scene");
    let bounds = host.session().scene_bounds().expect("scene bounds");
    let viewport = Viewport::new(CAPTURE_W as f32, CAPTURE_H as f32);
    let mut camera = CameraState::default();
    camera.set_named_view(NamedView::Iso);
    camera.fit(bounds, viewport);

    let Some(renderer) = Renderer::new_culling(CAPTURE_W, CAPTURE_H) else {
        eprintln!("SKIP: {label} Renderer::new_culling: no GPU adapter");
        return;
    };
    let mesh = renderer.upload(&scene, &camera, viewport);
    let matrix = camera.view_projection(viewport).expect("view_projection");

    renderer.set_ghost(false);
    renderer.set_parts(true, false);
    let shaded_pixels = renderer.render(&mesh, matrix);
    check_pixel_buffer_shading(label, "shaded", &shaded_pixels, false);

    renderer.set_parts(true, true);
    let shaded_edges_pixels = renderer.render(&mesh, matrix);
    check_pixel_buffer_shading(label, "shaded_edges", &shaded_edges_pixels, expect_edges);

    if expect_edges {
        assert_ne!(
            shaded_pixels, shaded_edges_pixels,
            "{label}: shaded and shaded_edges must differ visually"
        );
    }

    // Exercise headless `view.capture` in both session display styles at 1280x720.
    for style in ["shaded", "shaded_edges"] {
        let styled = call(host, "view.style", json!({ "style": style }));
        assert!(styled.ok, "{label} view.style {style}: {styled:?}");
        check_capture_png(&format!("{label} ({style})"), host);
    }
}

fn verify_body_matrix_case(
    label: &str,
    body: &Body,
    expect_closed: bool,
    expect_curved_edges: bool,
    expect_edges_in_render: bool,
) {
    let entity = display::entity(body, label, true, Placement::default());
    assert_tessellation_valid(label, &entity, expect_closed);

    let viewport = Viewport::new(CAPTURE_W as f32, CAPTURE_H as f32);
    let mut camera = CameraState::default();
    camera.set_named_view(NamedView::Iso);
    if let Some(bounds) = entity.bounds() {
        camera.fit(bounds, viewport);
    }
    if expect_curved_edges {
        assert_curved_edges_smooth(label, &entity, &camera, viewport);
    }

    let mut host = host_from_body(body.clone(), label);
    verify_gpu_modes_and_capture(label, &mut host, expect_edges_in_render);
}

// -----------------------------------------------------------------------------
// Matrix tests across all 8 SurfaceDef variants + curved edges
// -----------------------------------------------------------------------------

#[test]
fn surface_matrix_plane_and_cylinder_with_arcs() {
    // 1. Plane solid with circular hole (Plane + Cylinder + Circle)
    let mut host_plane = Host::new();
    assert!(
        call(
            &mut host_plane,
            "doc.create_body",
            json!({ "width": 20.0, "height": 12.0, "below": 3.0, "above": 3.0 }),
        )
        .ok
    );
    assert!(
        call(
            &mut host_plane,
            "doc.cut_hole",
            json!({ "id": "f1", "radius": 3.5 }),
        )
        .ok
    );
    let plane_body = host_plane.session().features()[0]
        .body
        .as_ref()
        .expect("plate body")
        .clone();
    assert!(body_has_surface(&plane_body, |s| matches!(
        s,
        SurfaceDef::Plane { .. }
    )));
    assert!(body_has_surface(&plane_body, |s| matches!(
        s,
        SurfaceDef::Cylinder { .. }
    )));
    let plane_entity = display::entity(&plane_body, "plane_hole", true, Placement::default());
    assert_tessellation_valid("plane_solid_with_hole", &plane_entity, true);
    verify_gpu_modes_and_capture("plane_solid_with_hole", &mut host_plane, true);

    // 2. Open planar sheet (Plane)
    let sheet = open_plane_sheet();
    verify_body_matrix_case("plane_open_sheet", &sheet, false, false, true);

    // 3. Cylinder solid + partial Arc edges from doc.create_profile + doc.set_arc
    let mut host_arc = Host::new();
    assert!(
        call(
            &mut host_arc,
            "doc.create_profile",
            json!({
                "plane": "xy",
                "points": [[-8.0, -5.0], [8.0, -5.0], [8.0, 5.0], [-8.0, 5.0]],
                "below": 3.0,
                "above": 3.0
            }),
        )
        .ok
    );
    assert!(
        call(
            &mut host_arc,
            "doc.set_arc",
            json!({
                "id": "f1",
                "from": [8.0, -5.0],
                "through": [11.0, 0.0],
                "to": [8.0, 5.0]
            }),
        )
        .ok
    );
    let arc_body = host_arc.session().features()[0]
        .body
        .as_ref()
        .expect("arc profile body")
        .clone();
    assert!(body_has_surface(&arc_body, |s| matches!(
        s,
        SurfaceDef::Cylinder { .. }
    )));
    let arc_entity = display::entity(&arc_body, "cyl_arc", true, Placement::default());
    assert_tessellation_valid("cylinder_solid_arc_profile", &arc_entity, true);
    let viewport = Viewport::new(CAPTURE_W as f32, CAPTURE_H as f32);
    let mut cam = CameraState::default();
    cam.set_named_view(NamedView::Iso);
    cam.fit(arc_entity.bounds().expect("bounds"), viewport);
    assert_curved_edges_smooth("cylinder_solid_arc_profile", &arc_entity, &cam, viewport);
    verify_gpu_modes_and_capture("cylinder_solid_arc_profile", &mut host_arc, true);

    // 4. Open partial Cylinder sheet
    let open_cyl = open_arc_surface_sheet(false);
    verify_body_matrix_case("cylinder_open_sheet", &open_cyl, false, true, true);
}

#[test]
fn surface_matrix_cone_and_sphere() {
    // 1. Cone solid via doc.revolve (Cone + Cylinder + Plane + Circle)
    let mut host_cone = Host::new();
    let rev = call(
        &mut host_cone,
        "doc.revolve",
        json!({ "inner": 2.0, "outer": 7.0, "top": 3.5, "height": 12.0 }),
    );
    assert!(rev.ok, "{rev:?}");
    let cone_body = host_cone.session().features()[0]
        .body
        .as_ref()
        .expect("revolve cone body")
        .clone();
    assert!(body_has_surface(&cone_body, |s| matches!(
        s,
        SurfaceDef::Cone { .. }
    )));
    let cone_entity = display::entity(&cone_body, "cone_solid", true, Placement::default());
    assert_tessellation_valid("cone_solid", &cone_entity, true);
    let viewport = Viewport::new(CAPTURE_W as f32, CAPTURE_H as f32);
    let mut cam = CameraState::default();
    cam.set_named_view(NamedView::Iso);
    cam.fit(cone_entity.bounds().expect("bounds"), viewport);
    assert_curved_edges_smooth("cone_solid", &cone_entity, &cam, viewport);
    verify_gpu_modes_and_capture("cone_solid", &mut host_cone, true);

    // 2. Open partial Cone sheet
    let open_cone = open_arc_surface_sheet(true);
    verify_body_matrix_case("cone_open_sheet", &open_cone, false, true, true);

    // 3. Closed Sphere solid
    let ball = closed_sphere_ball(6.0);
    assert!(body_has_surface(&ball, |s| matches!(
        s,
        SurfaceDef::Sphere { .. }
    )));
    verify_body_matrix_case("sphere_solid", &ball, true, true, true);

    // 4. Open spherical cap sheet
    let cap = open_spherical_cap(6.0, 2.0);
    verify_body_matrix_case("sphere_open_cap", &cap, false, true, true);
}

#[test]
fn surface_matrix_torus_and_extrusion() {
    // 1. Closed Torus solid
    let torus = closed_torus_body(7.0, 2.5);
    assert!(body_has_surface(&torus, |s| matches!(
        s,
        SurfaceDef::Torus { .. }
    )));
    verify_body_matrix_case("torus_solid", &torus, true, true, true);

    // 2. Open Torus patch
    let torus_patch = open_torus_patch(7.0, 2.5);
    verify_body_matrix_case("torus_open_patch", &torus_patch, false, true, true);

    // 3. Closed Extrusion solid with Ellipse edges
    let ell_prism = closed_elliptical_prism(6.0, 3.5, 10.0);
    assert!(body_has_surface(&ell_prism, |s| matches!(
        s,
        SurfaceDef::Extrusion { .. }
    )));
    verify_body_matrix_case("extrusion_solid_ellipse", &ell_prism, true, true, true);

    // 4. Open freeform Extrusion sheet with NURBS generator
    let nurbs_ext = open_nurbs_extrusion_sheet();
    assert!(body_has_surface(&nurbs_ext, |s| matches!(
        s,
        SurfaceDef::Extrusion { .. }
    )));
    verify_body_matrix_case("extrusion_open_nurbs", &nurbs_ext, false, true, true);
}

#[test]
fn surface_matrix_revolution_and_open_nurbs() {
    // 1. Closed Revolution sector solid
    let rev_solid = closed_revolution_sector_solid();
    assert!(body_has_surface(&rev_solid, |s| matches!(
        s,
        SurfaceDef::Revolution { .. }
    )));
    verify_body_matrix_case("revolution_solid", &rev_solid, true, true, true);

    // 2. Open curved Revolution sheet
    let rev_open = open_curved_revolution_sheet();
    assert!(body_has_surface(&rev_open, |s| matches!(
        s,
        SurfaceDef::Revolution { .. }
    )));
    verify_body_matrix_case("revolution_open_nurbs", &rev_open, false, true, true);

    // 3. Open bicubic Nurbs surface patch
    let nurbs_patch = open_nurbs_patch_sheet();
    assert!(body_has_surface(&nurbs_patch, |s| matches!(
        s,
        SurfaceDef::Nurbs(_)
    )));
    verify_body_matrix_case("nurbs_open_patch", &nurbs_patch, false, true, true);
}

#[test]
fn surface_matrix_nurbs_sweep_loft_and_variable_fillet() {
    let tol = Tolerance::for_scale(20.0);

    // 1. Curved Sweep along a quarter-circle arc spine (SurfaceDef::Nurbs + CurveDef::Nurbs)
    let spine = CurveDef::arc(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        12.0,
        0.0,
        FRAC_PI_2,
    );
    let swept = sweep_along_curve(&Profile::circle(2.5), &spine, SweepOptions::default(), tol)
        .expect("curved arc sweep");
    assert!(body_has_surface(&swept, |s| matches!(
        s,
        SurfaceDef::Nurbs(_)
    )));
    verify_body_matrix_case("nurbs_curved_sweep", &swept, true, true, true);

    // 2. Multi-section tapered Loft (circle -> circle & rectangle -> rectangle)
    let circle_loft = loft_sections(
        &[
            LoftSection::new(
                Profile::circle(7.0),
                Plane::new(
                    Point3::new(0.0, 0.0, 0.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
            ),
            LoftSection::new(
                Profile::circle(3.5),
                Plane::new(
                    Point3::new(0.0, 0.0, 12.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
            ),
        ],
        tol,
    )
    .expect("tapered circle loft");
    assert!(body_has_surface(&circle_loft, |s| matches!(
        s,
        SurfaceDef::Nurbs(_)
    )));
    verify_body_matrix_case("nurbs_loft_circle", &circle_loft, true, true, true);

    let rect_loft = loft_sections(
        &[
            LoftSection::new(
                Profile::rectangle(16.0, 12.0),
                Plane::new(
                    Point3::new(0.0, 0.0, 0.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
            ),
            LoftSection::new(
                Profile::rectangle(8.0, 6.0),
                Plane::new(
                    Point3::new(0.0, 0.0, 12.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
            ),
        ],
        tol,
    )
    .expect("tapered rect loft");
    verify_body_matrix_case("nurbs_loft_rect", &rect_loft, true, false, true);

    // 3. Variable-radius Fillet (SurfaceDef::Nurbs canal + CurveDef::Nurbs end-cap edges)
    let box_body = cadio_kernel::extrude(
        &Profile::rectangle(20.0, 14.0),
        cadio_kernel::Limit::offset(5.0),
        cadio_kernel::Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box for variable fillet");
    let vertical_edge = box_body
        .edges
        .iter()
        .find(|edge| {
            let p0 = box_body.vertex(edge.vertices[0]).unwrap().point;
            let p1 = box_body.vertex(edge.vertices[1]).unwrap().point;
            (p0.x - 10.0).abs() < 1e-6
                && (p0.y - 7.0).abs() < 1e-6
                && (p1.x - 10.0).abs() < 1e-6
                && (p1.y - 7.0).abs() < 1e-6
        })
        .expect("vertical corner edge")
        .id;
    let var_fillet = fillet_edge_variable(&box_body, vertical_edge, 1.2, 4.0, Tolerance::default())
        .expect("variable fillet")
        .body;
    assert!(body_has_surface(&var_fillet, |s| matches!(
        s,
        SurfaceDef::Nurbs(_)
    )));
    assert!(
        var_fillet
            .curves
            .iter()
            .any(|c| matches!(c, CurveDef::Nurbs(_))),
        "variable fillet carries CurveDef::Nurbs end-cap intersection edges"
    );
    verify_body_matrix_case("nurbs_variable_fillet", &var_fillet, true, true, true);
}
