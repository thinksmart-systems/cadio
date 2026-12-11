//! Phase 1 GPU & display matrix across all 8 `SurfaceDef` variants, open/solid bodies,
//! curved edge families (`Circle`, `Arc`, `Ellipse`, `Nurbs`), and Sweep/Loft/Variable-Fillet.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_app::agent::{Host, Request, Response};
use cadio_app::gpu::{Renderer, band_vertices};
use cadio_app::session::{EvaluatedDocument, Feature, Placement, Session, display};
use cadio_kernel::fillet_variable::fillet_edge_variable;
use cadio_kernel::loft::{LoftSection, SweepOptions, loft_sections, sweep_along_curve};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsSurface, Plane, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, Vector3, Vertex,
};
use cadio_viewer::{CameraState, NamedView, SceneCurve, SceneEntity, Vec3, Viewport};
use serde_json::{Value, json};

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
// Body constructors for all 8 SurfaceDef variants (solid + open/freeform)
// -----------------------------------------------------------------------------

fn open_plane_sheet() -> Body {
    let mut b = Builder::new();
    let pts = [
        Point3::new(-8.0, -5.0, 0.0),
        Point3::new(8.0, -5.0, 0.0),
        Point3::new(8.0, 5.0, 0.0),
        Point3::new(-8.0, 5.0, 0.0),
    ];
    let v: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let e: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    let vertices: Vec<Vertex> = v
        .iter()
        .zip(pts)
        .map(|(&id, point)| Vertex {
            id,
            point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let curves: Vec<CurveDef> = (0..4)
        .map(|i| CurveDef::line(pts[i], pts[(i + 1) % 4]))
        .collect();
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge {
            id: e[i],
            curve: CurveRef(i),
            vertices: [v[i], v[(i + 1) % 4]],
            tolerance: Tolerance::default(),
        })
        .collect();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: e
                        .into_iter()
                        .map(|edge| Coedge {
                            edge,
                            sense: Sense::Forward,
                            pcurve: None,
                        })
                        .collect(),
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        curves,
        tolerance: Tolerance::default(),
    }
}

fn open_arc_surface_sheet(cone: bool) -> Body {
    let mut b = Builder::new();
    let r_low = 6.0;
    let r_high = if cone { 3.0 } else { 6.0 };
    let z_low = 0.0;
    let z_high = 10.0;
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let c_low = CurveDef::arc(Point3::new(0.0, 0.0, z_low), z_axis, r_low, 0.0, PI);
    let c_high = CurveDef::arc(Point3::new(0.0, 0.0, z_high), z_axis, r_high, 0.0, PI);
    let p_l0 = c_low.point_at(0.0);
    let p_l1 = c_low.point_at(1.0);
    let p_h0 = c_high.point_at(0.0);
    let p_h1 = c_high.point_at(1.0);
    let v: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let e: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    let surface = if cone {
        SurfaceDef::cone(Point3::new(0.0, 0.0, 20.0), z_axis, 0.3)
    } else {
        SurfaceDef::cylinder(Point3::new(0.0, 0.0, 0.0), z_axis, r_low)
    };
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: e[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[3],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: e[0],
                curve: CurveRef(0),
                vertices: [v[0], v[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[1],
                curve: CurveRef(1),
                vertices: [v[1], v[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[2],
                curve: CurveRef(2),
                vertices: [v[3], v[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[3],
                curve: CurveRef(3),
                vertices: [v[0], v[3]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: v[0],
                point: p_l0,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[1],
                point: p_l1,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[2],
                point: p_h1,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[3],
                point: p_h0,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![surface],
        curves: vec![
            c_low,
            CurveDef::line(p_l1, p_h1),
            c_high,
            CurveDef::line(p_l0, p_h0),
        ],
        tolerance: Tolerance::default(),
    }
}

fn closed_sphere_ball(radius: f64) -> Body {
    let mut b = Builder::new();
    let centre = Point3::new(0.0, 0.0, 0.0);
    let v_eq = b.id();
    let e_eq = b.id();
    let f0 = b.id();
    let f1 = b.id();
    Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![
                Face {
                    id: f0,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e_eq,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f1,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e_eq,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![Edge {
            id: e_eq,
            curve: CurveRef(0),
            vertices: [v_eq, v_eq],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v_eq,
            point: Point3::new(radius, 0.0, 0.0),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::sphere(centre, radius)],
        curves: vec![CurveDef::circle(
            centre,
            Vector3::new(0.0, 0.0, 1.0),
            radius,
        )],
        tolerance: Tolerance::default(),
    }
}

fn open_spherical_cap(radius: f64, z_cut: f64) -> Body {
    let mut b = Builder::new();
    let rim_r = (radius * radius - z_cut * z_cut).sqrt();
    let v = b.id();
    let e = b.id();
    let f = b.id();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: e,
                        sense: Sense::Forward,
                        pcurve: None,
                    }],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: e,
            curve: CurveRef(0),
            vertices: [v, v],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v,
            point: Point3::new(rim_r, 0.0, z_cut),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius)],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, z_cut),
            Vector3::new(0.0, 0.0, 1.0),
            rim_r,
        )],
        tolerance: Tolerance::default(),
    }
}

fn closed_torus_body(major: f64, minor: f64) -> Body {
    let mut b = Builder::new();
    let v = b.id();
    let e = b.id();
    let f = b.id();
    Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: e,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: Some(Domain::new(0.0, TAU, 0.0, TAU)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: e,
            curve: CurveRef(0),
            vertices: [v, v],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v,
            point: Point3::new(major + minor, 0.0, 0.0),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::torus(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            major,
            minor,
        )],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            major + minor,
        )],
        tolerance: Tolerance::default(),
    }
}

fn open_torus_patch(major: f64, minor: f64) -> Body {
    let mut b = Builder::new();
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let (u0, u1) = (0.2, PI - 0.2);
    let (v0, v1) = (-1.1, 1.1);
    let torus_pt = |u: f64, v: f64| {
        let r = major + minor * v.cos();
        Point3::new(r * u.cos(), r * u.sin(), minor * v.sin())
    };
    let p00 = torus_pt(u0, v0);
    let p10 = torus_pt(u1, v0);
    let p11 = torus_pt(u1, v1);
    let p01 = torus_pt(u0, v1);
    let verts: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();

    let ring_c0 = CurveDef::arc_between(
        Point3::new(0.0, 0.0, minor * v0.sin()),
        z_axis,
        major + minor * v0.cos(),
        p00,
        p10,
        true,
    );
    let ring_c1 = CurveDef::arc_between(
        Point3::new(0.0, 0.0, minor * v1.sin()),
        z_axis,
        major + minor * v1.cos(),
        p01,
        p11,
        true,
    );
    let tube_n0 = Vector3::new(-u0.sin(), u0.cos(), 0.0);
    let tube_n1 = Vector3::new(-u1.sin(), u1.cos(), 0.0);
    let tube_c0 = CurveDef::arc_between(
        Point3::new(major * u0.cos(), major * u0.sin(), 0.0),
        tube_n0,
        minor,
        p01,
        p00,
        true,
    );
    let tube_c1 = CurveDef::arc_between(
        Point3::new(major * u1.cos(), major * u1.sin(), 0.0),
        tube_n1,
        minor,
        p10,
        p11,
        true,
    );
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: edgs[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[3],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                }],
                domain: Some(Domain::new(u0, u1, v0, v1)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: edgs[0],
                curve: CurveRef(0),
                vertices: [verts[0], verts[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[1],
                curve: CurveRef(1),
                vertices: [verts[1], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[2],
                curve: CurveRef(2),
                vertices: [verts[3], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[3],
                curve: CurveRef(3),
                vertices: [verts[3], verts[0]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: verts[0],
                point: p00,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[1],
                point: p10,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[2],
                point: p11,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[3],
                point: p01,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::torus(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            major,
            minor,
        )],
        curves: vec![ring_c0, tube_c1, ring_c1, tube_c0],
        tolerance: Tolerance::default(),
    }
}

fn closed_elliptical_prism(major: f64, minor: f64, height: f64) -> Body {
    let mut b = Builder::new();
    let ellipse_at = |z: f64| CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, z),
        normal: Vector3::new(0.0, 0.0, 1.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major,
        minor,
        start: 0.0,
        span: TAU,
    };
    let v0 = b.id();
    let v1 = b.id();
    let e0 = b.id();
    let e1 = b.id();
    let f_bot = b.id();
    let f_top = b.id();
    let f_wall = b.id();
    Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![
                Face {
                    id: f_bot,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e0,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f_top,
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e1,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f_wall,
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![
                            Coedge {
                                edge: e0,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: e1,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                        ],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![
            Edge {
                id: e0,
                curve: CurveRef(0),
                vertices: [v0, v0],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e1,
                curve: CurveRef(1),
                vertices: [v1, v1],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: v0,
                point: Point3::new(major, 0.0, 0.0),
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v1,
                point: Point3::new(major, 0.0, height),
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![
            SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
            SurfaceDef::plane(Point3::new(0.0, 0.0, height), Vector3::new(0.0, 0.0, 1.0)),
            SurfaceDef::Extrusion {
                generator: Box::new(ellipse_at(0.0)),
                direction: Vector3::new(0.0, 0.0, 1.0),
            },
        ],
        curves: vec![ellipse_at(0.0), ellipse_at(height)],
        tolerance: Tolerance::default(),
    }
}

fn open_nurbs_extrusion_sheet() -> Body {
    let mut b = Builder::new();
    let gen_low = CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            vec![
                Point3::new(-6.0, -2.0, 0.0),
                Point3::new(-2.0, 4.0, 0.0),
                Point3::new(2.0, -4.0, 0.0),
                Point3::new(6.0, 2.0, 0.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("cubic spline"),
    );
    let gen_high = CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            vec![
                Point3::new(-6.0, -2.0, 8.0),
                Point3::new(-2.0, 4.0, 8.0),
                Point3::new(2.0, -4.0, 8.0),
                Point3::new(6.0, 2.0, 8.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("cubic spline"),
    );
    let p_l0 = gen_low.point_at(0.0);
    let p_l1 = gen_low.point_at(1.0);
    let p_h0 = gen_high.point_at(0.0);
    let p_h1 = gen_high.point_at(1.0);
    let v: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let e: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: e[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[3],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: e[0],
                curve: CurveRef(0),
                vertices: [v[0], v[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[1],
                curve: CurveRef(1),
                vertices: [v[1], v[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[2],
                curve: CurveRef(2),
                vertices: [v[3], v[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[3],
                curve: CurveRef(3),
                vertices: [v[0], v[3]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: v[0],
                point: p_l0,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[1],
                point: p_l1,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[2],
                point: p_h1,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[3],
                point: p_h0,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::Extrusion {
            generator: Box::new(gen_low.clone()),
            direction: Vector3::new(0.0, 0.0, 1.0),
        }],
        curves: vec![
            gen_low,
            CurveDef::line(p_l1, p_h1),
            gen_high,
            CurveDef::line(p_l0, p_h0),
        ],
        tolerance: Tolerance::default(),
    }
}

fn closed_revolution_sector_solid() -> Body {
    let mut b = Builder::new();
    let (r_in, r_out, height) = (3.0, 6.0, 8.0);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let p = |r: f64, a: f64, z: f64| Point3::new(r * a.cos(), r * a.sin(), z);
    let pts = [
        p(r_in, 0.0, 0.0),
        p(r_out, 0.0, 0.0),
        p(r_out, 0.0, height),
        p(r_in, 0.0, height),
        p(r_in, FRAC_PI_2, 0.0),
        p(r_out, FRAC_PI_2, 0.0),
        p(r_out, FRAC_PI_2, height),
        p(r_in, FRAC_PI_2, height),
    ];
    let verts: Vec<EntityId> = (0..8).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..12).map(|_| b.id()).collect();
    let arc_start = CurveDef::angle_of(
        Point3::new(0.0, 0.0, 0.0),
        z_axis,
        Point3::new(1.0, 0.0, 0.0),
    );
    let curves = vec![
        CurveDef::line(pts[0], pts[1]),
        CurveDef::line(pts[1], pts[2]),
        CurveDef::line(pts[2], pts[3]),
        CurveDef::line(pts[3], pts[0]),
        CurveDef::line(pts[4], pts[5]),
        CurveDef::line(pts[5], pts[6]),
        CurveDef::line(pts[6], pts[7]),
        CurveDef::line(pts[7], pts[4]),
        CurveDef::arc(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            r_in,
            arc_start,
            FRAC_PI_2,
        ),
        CurveDef::arc(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            r_out,
            arc_start,
            FRAC_PI_2,
        ),
        CurveDef::arc(
            Point3::new(0.0, 0.0, height),
            z_axis,
            r_out,
            arc_start,
            FRAC_PI_2,
        ),
        CurveDef::arc(
            Point3::new(0.0, 0.0, height),
            z_axis,
            r_in,
            arc_start,
            FRAC_PI_2,
        ),
    ];
    let edge_verts = [
        [0, 1],
        [1, 2],
        [2, 3],
        [3, 0],
        [4, 5],
        [5, 6],
        [6, 7],
        [7, 4],
        [0, 4],
        [1, 5],
        [2, 6],
        [3, 7],
    ];
    let edges: Vec<Edge> = edge_verts
        .iter()
        .enumerate()
        .map(|(i, [i0, i1])| Edge {
            id: edgs[i],
            curve: CurveRef(i),
            vertices: [verts[*i0], verts[*i1]],
            tolerance: Tolerance::default(),
        })
        .collect();
    let vertices: Vec<Vertex> = verts
        .iter()
        .zip(pts)
        .map(|(&id, point)| Vertex {
            id,
            point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let surfaces = vec![
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, -1.0, 0.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, height), Vector3::new(0.0, 0.0, 1.0)),
        SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            CurveDef::line(
                Point3::new(r_out, 0.0, 0.0),
                Point3::new(r_out, 0.0, height),
            ),
        ),
        SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            CurveDef::line(Point3::new(r_in, 0.0, 0.0), Point3::new(r_in, 0.0, height)),
        ),
    ];
    let mk_loop = |pairs: &[(usize, Sense)]| Loop {
        internal: false,
        split: None,
        coedges: pairs
            .iter()
            .map(|&(idx, sense)| Coedge {
                edge: edgs[idx],
                sense,
                pcurve: None,
            })
            .collect(),
    };
    let domain = Some(Domain::new(0.0, FRAC_PI_2, 0.0, 1.0));
    Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![
                Face {
                    id: b.id(),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Forward),
                        (1, Sense::Forward),
                        (2, Sense::Forward),
                        (3, Sense::Forward),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (4, Sense::Reversed),
                        (7, Sense::Reversed),
                        (6, Sense::Reversed),
                        (5, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Reversed),
                        (8, Sense::Forward),
                        (4, Sense::Forward),
                        (9, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(3),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (2, Sense::Reversed),
                        (10, Sense::Forward),
                        (6, Sense::Forward),
                        (11, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(4),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (9, Sense::Forward),
                        (5, Sense::Forward),
                        (10, Sense::Reversed),
                        (1, Sense::Reversed),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(5),
                    sense: Sense::Reversed,
                    loops: vec![mk_loop(&[
                        (8, Sense::Reversed),
                        (3, Sense::Reversed),
                        (11, Sense::Forward),
                        (7, Sense::Forward),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    }
}

fn open_curved_revolution_sheet() -> Body {
    let mut b = Builder::new();
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let gen0 = NurbsCurve::new(
        2,
        vec![
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(7.0, 0.0, 4.0),
            Point3::new(5.0, 0.0, 8.0),
        ],
        vec![1.0; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("quadratic meridian");
    let gen1 = NurbsCurve::new(
        2,
        vec![
            Point3::new(-4.0, 0.0, 0.0),
            Point3::new(-7.0, 0.0, 4.0),
            Point3::new(-5.0, 0.0, 8.0),
        ],
        vec![1.0; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("quadratic meridian");
    let c_bot = CurveDef::arc(Point3::new(0.0, 0.0, 0.0), z_axis, 4.0, 0.0, PI);
    let c_top = CurveDef::arc(Point3::new(0.0, 0.0, 8.0), z_axis, 5.0, 0.0, PI);
    let p00 = c_bot.point_at(0.0);
    let p10 = c_bot.point_at(1.0);
    let p11 = c_top.point_at(1.0);
    let p01 = c_top.point_at(0.0);
    let verts: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: edgs[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[3],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: Some(Domain::new(0.0, PI, 0.0, 1.0)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: edgs[0],
                curve: CurveRef(0),
                vertices: [verts[0], verts[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[1],
                curve: CurveRef(1),
                vertices: [verts[1], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[2],
                curve: CurveRef(2),
                vertices: [verts[3], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[3],
                curve: CurveRef(3),
                vertices: [verts[0], verts[3]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: verts[0],
                point: p00,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[1],
                point: p10,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[2],
                point: p11,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[3],
                point: p01,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            CurveDef::Nurbs(gen0.clone()),
        )],
        curves: vec![c_bot, CurveDef::Nurbs(gen1), c_top, CurveDef::Nurbs(gen0)],
        tolerance: Tolerance::default(),
    }
}

fn open_nurbs_patch_sheet() -> Body {
    let mut b = Builder::new();
    let control = vec![
        vec![
            Point3::new(-6.0, -6.0, 0.0),
            Point3::new(-6.0, -2.0, 2.5),
            Point3::new(-6.0, 2.0, -2.0),
            Point3::new(-6.0, 6.0, 0.5),
        ],
        vec![
            Point3::new(-2.0, -6.0, 2.0),
            Point3::new(-2.0, -2.0, 4.5),
            Point3::new(-2.0, 2.0, 0.5),
            Point3::new(-2.0, 6.0, 2.5),
        ],
        vec![
            Point3::new(2.0, -6.0, -2.0),
            Point3::new(2.0, -2.0, 0.5),
            Point3::new(2.0, 2.0, 4.0),
            Point3::new(2.0, 6.0, -1.0),
        ],
        vec![
            Point3::new(6.0, -6.0, 0.5),
            Point3::new(6.0, -2.0, -1.5),
            Point3::new(6.0, 2.0, 2.5),
            Point3::new(6.0, 6.0, 0.0),
        ],
    ];
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let patch = NurbsSurface::new(
        3,
        3,
        control.clone(),
        vec![vec![1.0; 4]; 4],
        knots.clone(),
        knots.clone(),
    )
    .expect("bicubic nurbs surface");
    let c_u0 = CurveDef::Nurbs(
        NurbsCurve::new(3, control[0].clone(), vec![1.0; 4], knots.clone()).expect("u0 edge"),
    );
    let c_u1 = CurveDef::Nurbs(
        NurbsCurve::new(3, control[3].clone(), vec![1.0; 4], knots.clone()).expect("u1 edge"),
    );
    let v0_pts: Vec<Point3> = (0..4).map(|i| control[i][0]).collect();
    let v1_pts: Vec<Point3> = (0..4).map(|i| control[i][3]).collect();
    let c_v0 =
        CurveDef::Nurbs(NurbsCurve::new(3, v0_pts, vec![1.0; 4], knots.clone()).expect("v0"));
    let c_v1 = CurveDef::Nurbs(NurbsCurve::new(3, v1_pts, vec![1.0; 4], knots).expect("v1"));
    let p00 = control[0][0];
    let p10 = control[3][0];
    let p11 = control[3][3];
    let p01 = control[0][3];
    let verts: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: edgs[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[3],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: edgs[0],
                curve: CurveRef(0),
                vertices: [verts[0], verts[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[1],
                curve: CurveRef(1),
                vertices: [verts[1], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[2],
                curve: CurveRef(2),
                vertices: [verts[3], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[3],
                curve: CurveRef(3),
                vertices: [verts[0], verts[3]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: verts[0],
                point: p00,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[1],
                point: p10,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[2],
                point: p11,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[3],
                point: p01,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::nurbs(patch)],
        curves: vec![c_v0, c_u1, c_v1, c_u0],
        tolerance: Tolerance::default(),
    }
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
