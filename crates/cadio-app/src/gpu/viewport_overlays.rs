//! Deterministic 3D viewport overlays for headless `view.capture` and the interactive viewport:
//! - Surface diagnostics (`ZebraConfig`, `CurvatureCombOverlay`, `Sketch3DOverlay`)
//! - Semantic MBD/PMI 3D indicators (Datum triangles/flags and GD&T FCF leader callouts)
//! - Multi-axis CAM 3D toolpaths (dashed `G00` rapids vs solid cutting feed moves)
//! - Clash / interference entity highlight forwarding
//!
//! All colours are derived strictly from [`crate::theme::tokens`]. When no overlays are active,
//! no GPU buffers or pipelines are allocated and plain shaded captures remain byte-identical.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadio_model::{Body, Face, Point3, SurfaceDef, ToolpathMove, Vector3};
use wgpu::util::DeviceExt as _;

use super::{
    DEPTH, GIZMO_VERTEX_LAYOUT, GizmoVertex, Renderer, SAMPLES, SCENE_FORMAT, linear, normalize,
};
use crate::session::{CurvatureCombOverlay, Session, Sketch3DOverlay, ZebraConfig};

const OVERLAY_SHADER: &str = r#"
struct SceneUniforms {
    view_projection: mat4x4<f32>,
    light: vec4<f32>,
    edge_colour: vec4<f32>,
    viewport: vec4<f32>,
    clip_plane: vec4<f32>,
    camera_eye: vec4<f32>,
};
@group(0) @binding(0) var<uniform> uniforms: SceneUniforms;

struct OverlayIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

struct OverlayOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) colour: vec4<f32>,
};

@vertex
fn vs_overlay(in: OverlayIn) -> OverlayOut {
    var out: OverlayOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.colour = in.colour;
    return out;
}

@fragment
fn fs_overlay(in: OverlayOut) -> @location(0) vec4<f32> {
    if (dot(in.world_pos, uniforms.clip_plane.xyz) + uniforms.clip_plane.w > 0.0) {
        discard;
    }
    return in.colour;
}
"#;

/// Kind of 3D semantic PMI indicator rendered in the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pmi3DIndicatorKind {
    Datum { label: char },
    Fcf { compartments: u8 },
}

/// One resolved 3D PMI indicator anchored on a visible B-Rep face.
#[derive(Clone, Debug, PartialEq)]
pub struct Pmi3DIndicator {
    pub kind: Pmi3DIndicatorKind,
    pub anchor: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 3],
    pub scale: f32,
}

/// Immutable snapshot of resolved 3D PMI indicators for the active document revision.
#[derive(Clone, Debug, PartialEq)]
pub struct Pmi3DOverlay {
    pub document_revision: u64,
    pub content_hash: u64,
    pub indicators: Vec<Pmi3DIndicator>,
}

/// One 3D CAM cutter-location line segment in document world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamToolpathSegment {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub rapid: bool,
}

/// Immutable snapshot of active 3D CAM toolpath polylines for the current document revision.
#[derive(Clone, Debug, PartialEq)]
pub struct CamToolpathOverlay {
    pub document_revision: u64,
    pub content_hash: u64,
    pub segments: Vec<CamToolpathSegment>,
    pub workplane_origins: Vec<[f32; 3]>,
}

/// All diagnostic and 3D engineering overlays active during a `view.capture` call.
#[derive(Clone, Debug, Default)]
pub struct CaptureOverlays {
    pub zebra: ZebraConfig,
    pub curvature_comb: Option<Arc<CurvatureCombOverlay>>,
    pub sketch3d_overlay: Option<Arc<Sketch3DOverlay>>,
    pub pmi_overlay: Option<Arc<Pmi3DOverlay>>,
    pub cam_overlay: Option<Arc<CamToolpathOverlay>>,
    pub clash_entities: Vec<String>,
}

impl CaptureOverlays {
    /// True when no diagnostic or 3D engineering overlay is active.
    pub fn is_empty(&self) -> bool {
        !self.zebra.enabled
            && self.curvature_comb.is_none()
            && self.sketch3d_overlay.is_none()
            && self.pmi_overlay.is_none()
            && self.cam_overlay.is_none()
            && self.clash_entities.is_empty()
    }

    /// Studio RT path tracer yields to the real-time rasterizer whenever diagnostic or 3D line
    /// overlays are active so captures match the interactive viewport.
    pub fn blocks_studio_rt(&self) -> bool {
        !self.is_empty()
    }
}

std::thread_local! {
    static CAPTURE_OVERLAYS: std::cell::RefCell<Option<CaptureOverlays>> =
        const { std::cell::RefCell::new(None) };
}

/// Scope `overlays` for the duration of a headless `view.capture` call on this thread.
pub fn with_capture_overlays<R>(overlays: CaptureOverlays, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<CaptureOverlays>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CAPTURE_OVERLAYS.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = CAPTURE_OVERLAYS.with(|slot| slot.borrow_mut().replace(overlays));
    let _reset = Reset(previous);
    f()
}

/// Active [`CaptureOverlays`] for the in-progress `view.capture` call on this thread, if any.
pub fn active_capture_overlays() -> Option<CaptureOverlays> {
    CAPTURE_OVERLAYS.with(|slot| slot.borrow().clone())
}

/// Capture all active diagnostic & 3D engineering overlays from `session`.
pub fn build_capture_overlays(session: &Session) -> CaptureOverlays {
    let has_clash_source = session.view().clash_highlight()
        || session.computed_features().iter().any(|f| {
            !f.suppressed
                && f.recipe
                    .as_ref()
                    .is_some_and(|r| r.command == cadio_model::commands::FIT)
        });
    CaptureOverlays {
        zebra: session.view().zebra(),
        curvature_comb: session.resolve_curvature_comb(),
        sketch3d_overlay: session.resolve_sketch3d_overlay().map(Arc::new),
        pmi_overlay: build_pmi_3d_overlay(session).map(Arc::new),
        cam_overlay: build_cam_toolpath_overlay(session).map(Arc::new),
        clash_entities: if has_clash_source {
            session.interfering_entities()
        } else {
            Vec::new()
        },
    }
}

/// Resolve active document Datums and GD&T Feature Control Frames into 3D viewport indicators.
pub fn build_pmi_3d_overlay(session: &Session) -> Option<Pmi3DOverlay> {
    let pmi = session.pmi_model();
    if pmi.is_empty() {
        return None;
    }

    let placed = session.viewport_bodies();
    if placed.is_empty() {
        return None;
    }
    let body_map: BTreeMap<String, &Body> = placed
        .iter()
        .map(|(id, body)| (id.clone(), body.as_ref()))
        .collect();

    let mut indicators = Vec::with_capacity(pmi.datums.len() + pmi.frames.len());
    let mut face_counts: BTreeMap<(String, u64), usize> = BTreeMap::new();

    for datum in &pmi.datums {
        let Some((body, face)) = cadio_kernel::pmi::resolve_pmi_anchor(&datum.anchor, &body_map)
        else {
            continue;
        };
        let slot = face_counts
            .entry((datum.anchor.body_id.clone(), face.id.value()))
            .or_insert(0);
        let idx = *slot;
        *slot += 1;
        if let Some(frame) = resolve_face_frame(body, face, idx) {
            indicators.push(Pmi3DIndicator {
                kind: Pmi3DIndicatorKind::Datum { label: datum.label },
                anchor: frame.anchor,
                normal: frame.normal,
                tangent: frame.tangent,
                scale: frame.scale,
            });
        }
    }

    for frame in &pmi.frames {
        let Some((body, face)) = cadio_kernel::pmi::resolve_pmi_anchor(&frame.target, &body_map)
        else {
            continue;
        };
        let slot = face_counts
            .entry((frame.target.body_id.clone(), face.id.value()))
            .or_insert(0);
        let idx = *slot;
        *slot += 1;
        if let Some(resolved) = resolve_face_frame(body, face, idx) {
            let compartments = (2 + frame.datum_frame.len()).min(5) as u8;
            indicators.push(Pmi3DIndicator {
                kind: Pmi3DIndicatorKind::Fcf { compartments },
                anchor: resolved.anchor,
                normal: resolved.normal,
                tangent: resolved.tangent,
                scale: resolved.scale,
            });
        }
    }

    if indicators.is_empty() {
        return None;
    }
    let document_revision = session.revision();
    let content_hash = hash_pmi_indicators(document_revision, &indicators);
    Some(Pmi3DOverlay {
        document_revision,
        content_hash,
        indicators,
    })
}

/// Convert active unsuppressed CAM toolpaths into color-coded 3D polylines in document units.
pub fn build_cam_toolpath_overlay(session: &Session) -> Option<CamToolpathOverlay> {
    let toolpaths = session.cam_toolpaths();
    if toolpaths.is_empty() {
        return None;
    }

    let isolated = session
        .view()
        .isolated()
        .filter(|id| session.document_feature(id).is_some());
    let inv_mm = 1.0 / session.unit().millimetres_per_unit().max(1e-9);
    let mut segments = Vec::new();
    let mut workplane_origins = Vec::new();

    for feature in session.computed_features() {
        if feature.suppressed || feature.hidden {
            continue;
        }
        let Some(tp) = toolpaths.get(&feature.id) else {
            continue;
        };
        if let Some(target) = isolated
            && tp.body_id != target
        {
            continue;
        }
        append_toolpath_moves(
            &tp.moves,
            tp.safe_z_mm,
            inv_mm,
            &mut segments,
            &mut workplane_origins,
        );
    }

    if segments.is_empty() && workplane_origins.is_empty() {
        return None;
    }
    let document_revision = session.revision();
    let content_hash = hash_cam_overlay(document_revision, &segments, &workplane_origins);
    Some(CamToolpathOverlay {
        document_revision,
        content_hash,
        segments,
        workplane_origins,
    })
}

fn append_toolpath_moves(
    moves: &[ToolpathMove],
    safe_z_mm: f64,
    inv_mm: f64,
    segments: &mut Vec<CamToolpathSegment>,
    workplane_origins: &mut Vec<[f32; 3]>,
) {
    let to_doc = |p: [f64; 3]| -> [f32; 3] {
        [
            (p[0] * inv_mm) as f32,
            (p[1] * inv_mm) as f32,
            (p[2] * inv_mm) as f32,
        ]
    };
    let mut active_plane: Option<cadio_model::Plane> = None;
    let mut current: Option<[f64; 3]> = None;

    for mv in moves {
        match mv {
            ToolpathMove::Rapid { to } => {
                if let Some(prev) = current {
                    segments.push(CamToolpathSegment {
                        start: to_doc(local_to_world(active_plane, prev)),
                        end: to_doc(local_to_world(active_plane, *to)),
                        rapid: true,
                    });
                }
                current = Some(*to);
            }
            ToolpathMove::Linear { to, .. } => {
                if let Some(prev) = current {
                    segments.push(CamToolpathSegment {
                        start: to_doc(local_to_world(active_plane, prev)),
                        end: to_doc(local_to_world(active_plane, *to)),
                        rapid: false,
                    });
                }
                current = Some(*to);
            }
            ToolpathMove::Arc {
                to,
                center_offset_ij,
                clockwise,
                ..
            } => {
                if let Some(prev) = current {
                    push_arc_segments(
                        prev,
                        *to,
                        *center_offset_ij,
                        *clockwise,
                        active_plane,
                        inv_mm,
                        segments,
                    );
                }
                current = Some(*to);
            }
            ToolpathMove::Drill {
                xy,
                z_bottom,
                r_plane,
                ..
            } => {
                let top = [xy[0], xy[1], safe_z_mm];
                let r_pt = [xy[0], xy[1], *r_plane];
                let bot = [xy[0], xy[1], *z_bottom];
                let top_w = to_doc(local_to_world(active_plane, top));
                let r_w = to_doc(local_to_world(active_plane, r_pt));
                let bot_w = to_doc(local_to_world(active_plane, bot));
                if let Some(prev) = current {
                    segments.push(CamToolpathSegment {
                        start: to_doc(local_to_world(active_plane, prev)),
                        end: top_w,
                        rapid: true,
                    });
                }
                segments.push(CamToolpathSegment {
                    start: top_w,
                    end: r_w,
                    rapid: true,
                });
                segments.push(CamToolpathSegment {
                    start: r_w,
                    end: bot_w,
                    rapid: false,
                });
                segments.push(CamToolpathSegment {
                    start: bot_w,
                    end: top_w,
                    rapid: true,
                });
                current = Some(top);
            }
            ToolpathMove::IndexWorkPlane {
                origin, euler_deg, ..
            } => {
                active_plane = Some(cadio_kernel::cam::indexed5::plane_from_zxz_euler(
                    *origin, *euler_deg,
                ));
                workplane_origins.push(to_doc(*origin));
                current = None;
            }
        }
    }
}

fn local_to_world(plane: Option<cadio_model::Plane>, p: [f64; 3]) -> [f64; 3] {
    match plane {
        None => p,
        Some(pl) => {
            let x = pl.x_axis;
            let y = pl.y_axis();
            let z = pl.normal;
            [
                pl.origin.x + x.x * p[0] + y.x * p[1] + z.x * p[2],
                pl.origin.y + x.y * p[0] + y.y * p[1] + z.y * p[2],
                pl.origin.z + x.z * p[0] + y.z * p[1] + z.z * p[2],
            ]
        }
    }
}

fn push_arc_segments(
    start: [f64; 3],
    end: [f64; 3],
    center_offset_ij: [f64; 2],
    clockwise: bool,
    active_plane: Option<cadio_model::Plane>,
    inv_mm: f64,
    out: &mut Vec<CamToolpathSegment>,
) {
    let cx = start[0] + center_offset_ij[0];
    let cy = start[1] + center_offset_ij[1];
    let r = (center_offset_ij[0].hypot(center_offset_ij[1])).max(1e-6);
    let a0 = (start[1] - cy).atan2(start[0] - cx);
    let a1 = (end[1] - cy).atan2(end[0] - cx);
    let mut sweep = a1 - a0;
    if clockwise {
        if sweep >= 0.0 {
            sweep -= std::f64::consts::TAU;
        }
    } else if sweep <= 0.0 {
        sweep += std::f64::consts::TAU;
    }
    let steps = 16usize;
    let mut prev = local_to_world(active_plane, start);
    for step in 1..=steps {
        let t = step as f64 / steps as f64;
        let next_local = if step == steps {
            end
        } else {
            let ang = a0 + sweep * t;
            [
                cx + r * ang.cos(),
                cy + r * ang.sin(),
                start[2] + (end[2] - start[2]) * t,
            ]
        };
        let next = local_to_world(active_plane, next_local);
        out.push(CamToolpathSegment {
            start: [
                (prev[0] * inv_mm) as f32,
                (prev[1] * inv_mm) as f32,
                (prev[2] * inv_mm) as f32,
            ],
            end: [
                (next[0] * inv_mm) as f32,
                (next[1] * inv_mm) as f32,
                (next[2] * inv_mm) as f32,
            ],
            rapid: false,
        });
        prev = next;
    }
}

fn fnv1a_mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

fn hash_pmi_indicators(rev: u64, indicators: &[Pmi3DIndicator]) -> u64 {
    let mut h = fnv1a_mix(0xcbf2_9ce4_8422_2325, &rev.to_le_bytes());
    for ind in indicators {
        match ind.kind {
            Pmi3DIndicatorKind::Datum { label } => {
                h = fnv1a_mix(h, &[1, label as u8]);
            }
            Pmi3DIndicatorKind::Fcf { compartments } => {
                h = fnv1a_mix(h, &[2, compartments]);
            }
        }
        for v in ind
            .anchor
            .iter()
            .chain(ind.normal.iter())
            .chain(ind.tangent.iter())
        {
            h = fnv1a_mix(h, &v.to_bits().to_le_bytes());
        }
        h = fnv1a_mix(h, &ind.scale.to_bits().to_le_bytes());
    }
    h
}

fn hash_cam_overlay(
    rev: u64,
    segments: &[CamToolpathSegment],
    workplane_origins: &[[f32; 3]],
) -> u64 {
    let mut h = fnv1a_mix(0xcbf2_9ce4_8422_2325, &rev.to_le_bytes());
    for seg in segments {
        for v in seg.start.iter().chain(seg.end.iter()) {
            h = fnv1a_mix(h, &v.to_bits().to_le_bytes());
        }
        h = fnv1a_mix(h, &[u8::from(seg.rapid)]);
    }
    for origin in workplane_origins {
        for v in origin {
            h = fnv1a_mix(h, &v.to_bits().to_le_bytes());
        }
    }
    h
}

struct FaceFrame {
    anchor: [f32; 3],
    normal: [f32; 3],
    tangent: [f32; 3],
    scale: f32,
}

fn resolve_face_frame(body: &Body, face: &Face, slot_index: usize) -> Option<FaceFrame> {
    let mut pts = Vec::new();
    for ring in &face.loops {
        for coedge in &ring.coedges {
            if let Some(edge) = body.edge(coedge.edge) {
                for vid in edge.vertices {
                    if let Some(v) = body.vertex(vid) {
                        pts.push(v.point);
                    }
                }
                if let Some(curve) = body.curve(edge.curve) {
                    pts.push(curve.point_at(0.5));
                }
            }
        }
    }
    if pts.is_empty() {
        return None;
    }
    let inv = 1.0 / pts.len() as f64;
    let avg = Point3::new(
        pts.iter().map(|p| p.x).sum::<f64>() * inv,
        pts.iter().map(|p| p.y).sum::<f64>() * inv,
        pts.iter().map(|p| p.z).sum::<f64>() * inv,
    );

    let (body_center, body_diag) = body_bounds(body);
    let scale = ((body_diag as f32) * 0.16).clamp(2.0, 36.0);

    let (anchor_pt, raw_normal, planar_anchored) = match body.surface(face.surface) {
        Some(SurfaceDef::Plane { origin, normal }) => {
            let s = face.sense.sign();
            let n = unit_vec(
                Vector3::new(normal.x * s, normal.y * s, normal.z * s),
                Vector3::new(0.0, 0.0, 1.0),
            );
            let pt =
                trimmed_planar_anchor(body, face, *origin, n, avg, slot_index, f64::from(scale));
            (pt, n, true)
        }
        Some(SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        }) => {
            let axis_n = unit_vec(*axis, Vector3::new(0.0, 0.0, 1.0));
            let h = (avg - *origin).dot(axis_n);
            let radial = pts
                .iter()
                .find_map(|p| {
                    let d = *p - *origin;
                    let r = d - axis_n * d.dot(axis_n);
                    let len = (r.x * r.x + r.y * r.y + r.z * r.z).sqrt();
                    (len > 1e-6).then_some(Vector3::new(r.x / len, r.y / len, r.z / len))
                })
                .unwrap_or_else(|| ortho_vec(axis_n));
            let on_surf = Point3::new(
                origin.x + axis_n.x * h + radial.x * *radius,
                origin.y + axis_n.y * h + radial.y * *radius,
                origin.z + axis_n.z * h + radial.z * *radius,
            );
            let s = face.sense.sign();
            (
                on_surf,
                Vector3::new(radial.x * s, radial.y * s, radial.z * s),
                false,
            )
        }
        Some(SurfaceDef::Sphere { centre, radius }) => {
            let dir = pts
                .iter()
                .find_map(|p| {
                    let d = *p - *centre;
                    let len = (d.x * d.x + d.y * d.y + d.z * d.z).sqrt();
                    (len > 1e-6).then_some(Vector3::new(d.x / len, d.y / len, d.z / len))
                })
                .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let on_surf = Point3::new(
                centre.x + dir.x * *radius,
                centre.y + dir.y * *radius,
                centre.z + dir.z * *radius,
            );
            let s = face.sense.sign();
            (
                on_surf,
                Vector3::new(dir.x * s, dir.y * s, dir.z * s),
                false,
            )
        }
        _ => {
            let radial = avg - body_center;
            (avg, unit_vec(radial, Vector3::new(0.0, 0.0, 1.0)), false)
        }
    };

    let n = normalize([
        raw_normal.x as f32,
        raw_normal.y as f32,
        raw_normal.z as f32,
    ]);
    let t_v = ortho_vec(Vector3::new(
        f64::from(n[0]),
        f64::from(n[1]),
        f64::from(n[2]),
    ));
    let tangent = normalize([t_v.x as f32, t_v.y as f32, t_v.z as f32]);
    let offset = if planar_anchored {
        0.0
    } else {
        (slot_index as f32) * scale * 0.45
    };
    let anchor = [
        anchor_pt.x as f32 + tangent[0] * offset,
        anchor_pt.y as f32 + tangent[1] * offset,
        anchor_pt.z as f32 + tangent[2] * offset,
    ];
    Some(FaceFrame {
        anchor,
        normal: n,
        tangent,
        scale,
    })
}

/// Find a deterministic 3D anchor strictly inside a trimmed planar face (inside its outer loop and
/// outside all inner hole loops), avoiding empty space on holed or concave plates.
fn trimmed_planar_anchor(
    body: &Body,
    face: &Face,
    plane_origin: Point3,
    plane_normal: Vector3,
    fallback_avg: Point3,
    slot_index: usize,
    scale: f64,
) -> Point3 {
    let u_axis = ortho_vec(plane_normal);
    let v_axis = unit_vec(plane_normal.cross(u_axis), Vector3::new(0.0, 1.0, 0.0));
    let project = |p: Point3| -> [f64; 2] {
        let d = p - plane_origin;
        [d.dot(u_axis), d.dot(v_axis)]
    };
    let lift = |uv: [f64; 2]| -> Point3 {
        Point3::new(
            plane_origin.x + u_axis.x * uv[0] + v_axis.x * uv[1],
            plane_origin.y + u_axis.y * uv[0] + v_axis.y * uv[1],
            plane_origin.z + u_axis.z * uv[0] + v_axis.z * uv[1],
        )
    };

    let mut polygons: Vec<Vec<[f64; 2]>> = Vec::with_capacity(face.loops.len());
    for ring in &face.loops {
        let mut poly = Vec::new();
        for coedge in &ring.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            if let Some(curve) = body.curve(edge.curve) {
                let steps = if matches!(curve, cadio_model::CurveDef::Line { .. }) {
                    1usize
                } else {
                    12usize
                };
                for s in 0..steps {
                    let frac = s as f64 / steps as f64;
                    let t = match coedge.sense {
                        cadio_model::Sense::Forward => frac,
                        cadio_model::Sense::Reversed => 1.0 - frac,
                    };
                    poly.push(project(curve.point_at(t)));
                }
            } else {
                let vid = match coedge.sense {
                    cadio_model::Sense::Forward => edge.vertices[0],
                    cadio_model::Sense::Reversed => edge.vertices[1],
                };
                if let Some(v) = body.vertex(vid) {
                    poly.push(project(v.point));
                }
            }
        }
        if poly.len() >= 3 {
            polygons.push(poly);
        }
    }

    if polygons.is_empty() {
        return fallback_avg;
    }

    let outer_idx = polygons
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            polygon_abs_area(a)
                .partial_cmp(&polygon_abs_area(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map_or(0, |(i, _)| i);
    let outer = &polygons[outer_idx];
    let holes: Vec<&[[f64; 2]]> = polygons
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != outer_idx)
        .map(|(_, p)| p.as_slice())
        .collect();

    let in_face = |pt: [f64; 2]| -> bool {
        point_in_polygon(pt, outer) && !holes.iter().any(|h| point_in_polygon(pt, h))
    };

    let avg_uv = project(fallback_avg);
    let slot_uv = [avg_uv[0] + (slot_index as f64) * scale * 0.45, avg_uv[1]];
    if in_face(slot_uv) {
        return lift(slot_uv);
    }
    if slot_index == 0 && in_face(avg_uv) {
        return lift(avg_uv);
    }

    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for &[_, v] in outer {
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    if !min_v.is_finite() || (max_v - min_v) <= 1e-9 {
        return fallback_avg;
    }

    // Collect verified interior scanline interval midpoints and pick deterministically by slot.
    let mut candidates: Vec<(f64, [f64; 2])> = Vec::new();
    let scanlines = 9usize;
    for k in 0..scanlines {
        let v = min_v + (max_v - min_v) * ((k as f64) + 0.5) / (scanlines as f64);
        let mut xs = Vec::new();
        for poly in &polygons {
            scanline_intersections(poly, v, &mut xs);
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for pair in xs.as_chunks::<2>().0 {
            let span = pair[1] - pair[0];
            if span <= 1e-6 {
                continue;
            }
            let mid = [0.5 * (pair[0] + pair[1]), v];
            if in_face(mid) {
                candidates.push((span, mid));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    if let Some(&(_, chosen)) = candidates
        .get(slot_index % candidates.len().max(1))
        .or_else(|| candidates.first())
    {
        return lift(chosen);
    }
    fallback_avg
}

fn polygon_abs_area(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum.abs()
}

fn point_in_polygon(pt: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let [xi, yi] = poly[i];
        let [xj, yj] = poly[j];
        let crosses = (yi > pt[1]) != (yj > pt[1]);
        if crosses {
            let x_int = xi + (pt[1] - yi) * (xj - xi) / (yj - yi);
            if pt[0] < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn scanline_intersections(poly: &[[f64; 2]], y: f64, out: &mut Vec<f64>) {
    let n = poly.len();
    if n < 3 {
        return;
    }
    let mut j = n - 1;
    for i in 0..n {
        let [xi, yi] = poly[i];
        let [xj, yj] = poly[j];
        if (yi > y) != (yj > y) {
            out.push(xi + (y - yi) * (xj - xi) / (yj - yi));
        }
        j = i;
    }
}

fn body_bounds(body: &Body) -> (Point3, f64) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &body.vertices {
        let p = v.point;
        min[0] = min[0].min(p.x);
        min[1] = min[1].min(p.y);
        min[2] = min[2].min(p.z);
        max[0] = max[0].max(p.x);
        max[1] = max[1].max(p.y);
        max[2] = max[2].max(p.z);
    }
    if !min[0].is_finite() {
        return (Point3::new(0.0, 0.0, 0.0), 20.0);
    }
    let center = Point3::new(
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    );
    let dx = max[0] - min[0];
    let dy = max[1] - min[1];
    let dz = max[2] - min[2];
    (center, (dx * dx + dy * dy + dz * dz).sqrt().max(1.0))
}

fn unit_vec(v: Vector3, fallback: Vector3) -> Vector3 {
    let len = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
    if len > 1e-9 && len.is_finite() {
        Vector3::new(v.x / len, v.y / len, v.z / len)
    } else {
        fallback
    }
}

fn ortho_vec(n: Vector3) -> Vector3 {
    let ref_v = if n.z.abs() < 0.85 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let c = Vector3::new(
        n.y * ref_v.z - n.z * ref_v.y,
        n.z * ref_v.x - n.x * ref_v.z,
        n.x * ref_v.y - n.y * ref_v.x,
    );
    unit_vec(c, Vector3::new(1.0, 0.0, 0.0))
}

#[derive(Default)]
pub(super) struct OverlayLineBuffers {
    pub(super) key: Option<(u64, u64, bool)>,
    pub(super) vertex_buffer: Option<wgpu::Buffer>,
    pub(super) vertex_count: u32,
}

/// Build the depth-tested `LineList` render pipeline shared by 3D PMI and CAM overlays.
pub(super) fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cadio viewport overlay shader"),
        source: wgpu::ShaderSource::Wgsl(OVERLAY_SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cadio viewport overlay"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_overlay"),
            compilation_options: Default::default(),
            buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_overlay"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn push_seg(verts: &mut Vec<GizmoVertex>, a: [f32; 3], b: [f32; 3], col: [f32; 4]) {
    if a.iter().all(|v| v.is_finite()) && b.iter().all(|v| v.is_finite()) {
        verts.push(GizmoVertex {
            position: a,
            normal: [0.0, 0.0, 1.0],
            colour: col,
        });
        verts.push(GizmoVertex {
            position: b,
            normal: [0.0, 0.0, 1.0],
            colour: col,
        });
    }
}

fn add3(a: [f32; 3], b: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

fn build_pmi_vertices(overlay: &Pmi3DOverlay, dark_theme: bool) -> Vec<GizmoVertex> {
    let t = crate::theme::tokens(dark_theme);
    let datum_col = linear(t.accent.r, t.accent.g, t.accent.b, 0.98);
    let fcf_col = linear(t.warning.r, t.warning.g, t.warning.b, 0.98);
    let mut verts = Vec::with_capacity(overlay.indicators.len() * 32);

    for ind in &overlay.indicators {
        let a = ind.anchor;
        let n = ind.normal;
        let u = ind.tangent;
        let s = ind.scale.max(0.5);

        match ind.kind {
            Pmi3DIndicatorKind::Datum { label } => {
                // Datum foot triangle on the face with interior fill strokes.
                let base_half = 0.28 * s;
                let tri_h = 0.34 * s;
                let p_l = add3(a, u, -base_half);
                let p_r = add3(a, u, base_half);
                let p_apex = add3(a, n, tri_h);
                push_seg(&mut verts, p_l, p_r, datum_col);
                push_seg(&mut verts, p_l, p_apex, datum_col);
                push_seg(&mut verts, p_r, p_apex, datum_col);
                for k in 1..=3 {
                    let frac = k as f32 / 4.0;
                    let half = base_half * (1.0 - frac);
                    let mid = add3(a, n, tri_h * frac);
                    push_seg(
                        &mut verts,
                        add3(mid, u, -half),
                        add3(mid, u, half),
                        datum_col,
                    );
                }

                // Leader stem to square datum flag box.
                let stem_end = add3(a, n, 1.15 * s);
                push_seg(&mut verts, p_apex, stem_end, datum_col);

                let box_h = 0.65 * s;
                let half_w = 0.325 * s;
                let bl = add3(stem_end, u, -half_w);
                let br = add3(stem_end, u, half_w);
                let tl = add3(bl, n, box_h);
                let tr = add3(br, n, box_h);
                push_seg(&mut verts, bl, br, datum_col);
                push_seg(&mut verts, br, tr, datum_col);
                push_seg(&mut verts, tr, tl, datum_col);
                push_seg(&mut verts, tl, bl, datum_col);

                // Minimalist vector letter inside the datum square box.
                super::pmi_glyphs::draw_letter_glyph(
                    &mut verts,
                    label,
                    add3(stem_end, n, 0.14 * s),
                    u,
                    n,
                    0.36 * s,
                    datum_col,
                );
            }
            Pmi3DIndicatorKind::Fcf { compartments } => {
                // Arrowhead at the anchor point.
                let head_h = 0.24 * s;
                let head_w = 0.14 * s;
                let wing_l = add3(add3(a, n, head_h), u, -head_w);
                let wing_r = add3(add3(a, n, head_h), u, head_w);
                push_seg(&mut verts, a, wing_l, fcf_col);
                push_seg(&mut verts, a, wing_r, fcf_col);
                push_seg(&mut verts, wing_l, wing_r, fcf_col);

                // Leader stem + dog-leg shelf.
                let elbow = add3(a, n, 1.25 * s);
                let shelf_end = add3(elbow, u, 0.35 * s);
                push_seg(&mut verts, a, elbow, fcf_col);
                push_seg(&mut verts, elbow, shelf_end, fcf_col);

                // Compartmentalized FCF frame.
                let cells = compartments.max(2) as usize;
                let cell_w = 0.48 * s;
                let box_h = 0.52 * s;
                let total_w = cell_w * cells as f32;
                let bl = add3(shelf_end, n, -0.5 * box_h);
                let br = add3(bl, u, total_w);
                let tl = add3(bl, n, box_h);
                let tr = add3(br, n, box_h);
                push_seg(&mut verts, bl, br, fcf_col);
                push_seg(&mut verts, br, tr, fcf_col);
                push_seg(&mut verts, tr, tl, fcf_col);
                push_seg(&mut verts, tl, bl, fcf_col);
                for c in 1..cells {
                    let b_div = add3(bl, u, cell_w * c as f32);
                    let t_div = add3(b_div, n, box_h);
                    push_seg(&mut verts, b_div, t_div, fcf_col);
                }
                // Characteristic symbol diamond inside cell 0.
                let c0 = add3(add3(bl, u, 0.5 * cell_w), n, 0.5 * box_h);
                let r = 0.14 * s;
                let d_l = add3(c0, u, -r);
                let d_r = add3(c0, u, r);
                let d_t = add3(c0, n, r);
                let d_b = add3(c0, n, -r);
                push_seg(&mut verts, d_l, d_t, fcf_col);
                push_seg(&mut verts, d_t, d_r, fcf_col);
                push_seg(&mut verts, d_r, d_b, fcf_col);
                push_seg(&mut verts, d_b, d_l, fcf_col);
            }
        }
    }
    verts
}

fn build_cam_vertices(overlay: &CamToolpathOverlay, dark_theme: bool) -> Vec<GizmoVertex> {
    let t = crate::theme::tokens(dark_theme);
    let rapid_col = linear(t.warning.r, t.warning.g, t.warning.b, 0.92);
    let cut_col = linear(t.ok.r, t.ok.g, t.ok.b, 0.98);
    let origin_col = linear(t.accent.r, t.accent.g, t.accent.b, 0.98);

    let mut verts = Vec::with_capacity(overlay.segments.len() * 4);
    for seg in &overlay.segments {
        if seg.rapid {
            // Dashed G00 rapid segment so rapids are distinct from continuous cutting feed moves.
            let dx = seg.end[0] - seg.start[0];
            let dy = seg.end[1] - seg.start[1];
            let dz = seg.end[2] - seg.start[2];
            let len = (dx * dx + dy * dy + dz * dz).sqrt();
            let dash_step = 2.0_f32;
            let dashes = ((len / dash_step).ceil() as usize).clamp(1, 32);
            if dashes <= 1 {
                push_seg(&mut verts, seg.start, seg.end, rapid_col);
            } else {
                for i in 0..dashes {
                    let t0 = i as f32 / dashes as f32;
                    let t1 = ((i as f32 + 0.55) / dashes as f32).min(1.0);
                    let a = [
                        seg.start[0] + dx * t0,
                        seg.start[1] + dy * t0,
                        seg.start[2] + dz * t0,
                    ];
                    let b = [
                        seg.start[0] + dx * t1,
                        seg.start[1] + dy * t1,
                        seg.start[2] + dz * t1,
                    ];
                    push_seg(&mut verts, a, b, rapid_col);
                }
            }
        } else {
            push_seg(&mut verts, seg.start, seg.end, cut_col);
        }
    }

    let r = 1.5_f32;
    for &[x, y, z] in &overlay.workplane_origins {
        push_seg(&mut verts, [x - r, y, z], [x + r, y, z], origin_col);
        push_seg(&mut verts, [x, y - r, z], [x, y + r, z], origin_col);
        push_seg(&mut verts, [x, y, z - r], [x, y, z + r], origin_col);
    }

    verts
}

impl Renderer {
    /// Upload or clear the active 3D MBD/PMI indicator overlay.
    pub fn set_pmi_overlay(&self, overlay: Option<&Pmi3DOverlay>) {
        let mut state = self.pmi_overlay_buf.borrow_mut();
        let Some(overlay) = overlay else {
            state.key = None;
            state.vertex_buffer = None;
            state.vertex_count = 0;
            return;
        };
        let dark = self.dark_theme.get();
        let key = (overlay.document_revision, overlay.content_hash, dark);
        if state.key == Some(key) {
            return;
        }
        state.key = Some(key);

        let vertices = build_pmi_vertices(overlay, dark);
        state.vertex_count = vertices.len() as u32;
        state.vertex_buffer = if vertices.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio pmi3d overlay vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Upload or clear the active 3D CAM toolpath polyline overlay.
    pub fn set_cam_overlay(&self, overlay: Option<&CamToolpathOverlay>) {
        let mut state = self.cam_overlay_buf.borrow_mut();
        let Some(overlay) = overlay else {
            state.key = None;
            state.vertex_buffer = None;
            state.vertex_count = 0;
            return;
        };
        let dark = self.dark_theme.get();
        let key = (overlay.document_revision, overlay.content_hash, dark);
        if state.key == Some(key) {
            return;
        }
        state.key = Some(key);

        let vertices = build_cam_vertices(overlay, dark);
        state.vertex_count = vertices.len() as u32;
        state.vertex_buffer = if vertices.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio cam toolpath overlay vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Number of 3D PMI indicator line vertices currently uploaded to the GPU.
    pub fn pmi_overlay_vertex_count(&self) -> u32 {
        self.pmi_overlay_buf.borrow().vertex_count
    }

    /// Number of 3D CAM toolpath line vertices currently uploaded to the GPU.
    pub fn cam_overlay_vertex_count(&self) -> u32 {
        self.cam_overlay_buf.borrow().vertex_count
    }

    /// Encode active 3D PMI and CAM toolpath line overlays into an active scene render pass.
    pub(super) fn draw_viewport_overlays(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bg: &wgpu::BindGroup,
    ) {
        let pmi = self.pmi_overlay_buf.borrow();
        let cam = self.cam_overlay_buf.borrow();
        if pmi.vertex_count == 0 && cam.vertex_count == 0 {
            return;
        }
        pass.set_pipeline(self.viewport_overlay_pipeline());
        pass.set_bind_group(0, bg, &[]);
        if pmi.vertex_count > 0
            && let Some(ref buffer) = pmi.vertex_buffer
        {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..pmi.vertex_count, 0..1);
        }
        if cam.vertex_count > 0
            && let Some(ref buffer) = cam.vertex_buffer
        {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..cam.vertex_count, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::RotaryAngles;

    #[test]
    fn indexed_5axis_workplane_transforms_local_moves_to_world_without_origin_spur() {
        // Rotate workplane by +90 deg about X: local +Z -> world -Y, local +Y -> world +Z, local +X -> world +X.
        let origin = [10.0, 20.0, 30.0];
        let euler_deg = [0.0, 90.0, 0.0];
        let moves = vec![
            ToolpathMove::IndexWorkPlane {
                rotary: RotaryAngles {
                    a_deg: Some(90.0),
                    b_deg: Some(0.0),
                    c_deg: None,
                },
                origin,
                euler_deg,
            },
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 5.0],
            },
            ToolpathMove::Linear {
                to: [4.0, 2.0, 5.0],
                feed_mm_min: 600.0,
            },
            ToolpathMove::Drill {
                xy: [4.0, 2.0],
                z_bottom: -3.0,
                r_plane: 1.0,
                peck_depth_mm: None,
                feed_mm_min: 200.0,
            },
        ];

        let mut segments = Vec::new();
        let mut origins = Vec::new();
        append_toolpath_moves(&moves, 5.0, 1.0, &mut segments, &mut origins);

        assert_eq!(origins, vec![[10.0, 20.0, 30.0]]);
        // First segment must be Rapid([0,0,5]) -> Linear([4,2,5]), NOT origin([0,0,0]) -> Rapid([0,0,5]).
        assert_eq!(segments.len(), 5);
        assert!(!segments[0].rapid);
        let approx = |a: [f32; 3], b: [f32; 3]| {
            (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4 && (a[2] - b[2]).abs() < 1e-4
        };
        // Local (0,0,5) -> world (10, 20 - 5, 30) = (10, 15, 30)
        assert!(
            approx(segments[0].start, [10.0, 15.0, 30.0]),
            "got {:?}",
            segments[0].start
        );
        // Local (4,2,5) -> world (14, 15, 32)
        assert!(
            approx(segments[0].end, [14.0, 15.0, 32.0]),
            "got {:?}",
            segments[0].end
        );
        // Cutting drill plunge from local r_plane=1 -> z_bottom=-3: world (14, 19, 32) -> (14, 23, 32)
        assert!(!segments[3].rapid);
        assert!(
            approx(segments[3].start, [14.0, 19.0, 32.0]),
            "got {:?}",
            segments[3].start
        );
        assert!(
            approx(segments[3].end, [14.0, 23.0, 32.0]),
            "got {:?}",
            segments[3].end
        );
    }

    #[test]
    fn overlay_cache_invalidates_across_tabs_with_same_revision_and_count() {
        let ind_a = vec![Pmi3DIndicator {
            kind: Pmi3DIndicatorKind::Datum { label: 'A' },
            anchor: [0.0, 0.0, 5.0],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0],
            scale: 4.0,
        }];
        let ind_b = vec![Pmi3DIndicator {
            kind: Pmi3DIndicatorKind::Datum { label: 'M' },
            anchor: [10.0, 0.0, 5.0],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0],
            scale: 4.0,
        }];
        let pmi_tab1 = Pmi3DOverlay {
            document_revision: 3,
            content_hash: hash_pmi_indicators(3, &ind_a),
            indicators: ind_a,
        };
        let pmi_tab2 = Pmi3DOverlay {
            document_revision: 3,
            content_hash: hash_pmi_indicators(3, &ind_b),
            indicators: ind_b,
        };
        assert_ne!(pmi_tab1.content_hash, pmi_tab2.content_hash);

        let seg_a = vec![CamToolpathSegment {
            start: [0.0, 0.0, 5.0],
            end: [10.0, 0.0, 5.0],
            rapid: false,
        }];
        let seg_b = vec![CamToolpathSegment {
            start: [0.0, 0.0, 5.0],
            end: [20.0, 10.0, 5.0],
            rapid: true,
        }];
        let cam_tab1 = CamToolpathOverlay {
            document_revision: 3,
            content_hash: hash_cam_overlay(3, &seg_a, &[]),
            segments: seg_a,
            workplane_origins: Vec::new(),
        };
        let cam_tab2 = CamToolpathOverlay {
            document_revision: 3,
            content_hash: hash_cam_overlay(3, &seg_b, &[[5.0, 5.0, 5.0]]),
            segments: seg_b,
            workplane_origins: vec![[5.0, 5.0, 5.0]],
        };
        assert_ne!(cam_tab1.content_hash, cam_tab2.content_hash);

        if let Some(renderer) = Renderer::new(64, 64) {
            renderer.set_pmi_overlay(Some(&pmi_tab1));
            let key_p1 = renderer.pmi_overlay_buf.borrow().key;
            let count_p1 = renderer.pmi_overlay_vertex_count();
            renderer.set_pmi_overlay(Some(&pmi_tab2));
            let key_p2 = renderer.pmi_overlay_buf.borrow().key;
            let count_p2 = renderer.pmi_overlay_vertex_count();
            assert_ne!(key_p1, key_p2);
            assert_ne!(count_p1, count_p2);

            renderer.set_cam_overlay(Some(&cam_tab1));
            let key_c1 = renderer.cam_overlay_buf.borrow().key;
            let count_c1 = renderer.cam_overlay_vertex_count();
            renderer.set_cam_overlay(Some(&cam_tab2));
            let key_c2 = renderer.cam_overlay_buf.borrow().key;
            let count_c2 = renderer.cam_overlay_vertex_count();
            assert_ne!(key_c1, key_c2);
            assert_ne!(count_c1, count_c2);
        }
    }

    #[test]
    fn holed_planar_face_anchors_pmi_on_solid_material_not_inside_hole() {
        let plate = cadio_kernel::extrude(
            &cadio_model::Profile::rectangle(20.0, 20.0),
            cadio_kernel::Limit::offset(5.0),
            cadio_kernel::Limit::offset(5.0),
            cadio_model::Tolerance::default(),
        )
        .expect("plate");
        let bore = cadio_kernel::extrude(
            &cadio_model::Profile::circle(5.0),
            cadio_kernel::Limit::offset(10.0),
            cadio_kernel::Limit::offset(10.0),
            cadio_model::Tolerance::default(),
        )
        .expect("bore");
        let holed = cadio_kernel::cut(&plate, &bore).expect("cut hole");
        let top_face = holed.shells[0]
            .faces
            .iter()
            .find(|f| {
                f.loops.len() >= 2
                    && matches!(
                        holed.surface(f.surface),
                        Some(SurfaceDef::Plane { origin, .. }) if origin.z > 4.0
                    )
            })
            .expect("holed top planar face");

        let frame = resolve_face_frame(&holed, top_face, 0).expect("holed planar face frame");
        let radial = frame.anchor[0].hypot(frame.anchor[1]);
        assert!(
            radial > 5.0,
            "PMI anchor on holed planar plate must lie outside the R=5 centered hole, got {:?} (r={radial})",
            frame.anchor
        );
        assert!(
            frame.anchor[0].abs() < 10.0 && frame.anchor[1].abs() < 10.0,
            "PMI anchor must stay inside the 20x20 outer plate bounds, got {:?}",
            frame.anchor
        );
    }

    #[test]
    fn reversed_cylindrical_bore_face_produces_inward_pmi_normal() {
        use cadio_model::Sense;

        let mut body = cadio_kernel::extrude(
            &cadio_model::Profile::circle(5.0),
            cadio_kernel::Limit::offset(5.0),
            cadio_kernel::Limit::offset(5.0),
            cadio_model::Tolerance::default(),
        )
        .expect("kernel cylinder");
        let cyl_face_idx = body.shells[0]
            .faces
            .iter()
            .position(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
            .expect("cylindrical wall face");

        body.shells[0].faces[cyl_face_idx].sense = Sense::Forward;
        let boss_frame = resolve_face_frame(&body, &body.shells[0].faces[cyl_face_idx], 0)
            .expect("forward cylinder face frame");
        let boss_dot = boss_frame.anchor[0] * boss_frame.normal[0]
            + boss_frame.anchor[1] * boss_frame.normal[1];
        assert!(
            boss_dot > 0.0,
            "forward cylinder normal must point outward from axis (anchor={:?}, normal={:?})",
            boss_frame.anchor,
            boss_frame.normal
        );

        body.shells[0].faces[cyl_face_idx].sense = Sense::Reversed;
        let bore_frame = resolve_face_frame(&body, &body.shells[0].faces[cyl_face_idx], 0)
            .expect("reversed bore face frame");
        let bore_dot = bore_frame.anchor[0] * bore_frame.normal[0]
            + bore_frame.anchor[1] * bore_frame.normal[1];
        assert!(
            bore_dot < 0.0,
            "reversed cylindrical bore normal must point inward toward axis (anchor={:?}, normal={:?})",
            bore_frame.anchor,
            bore_frame.normal
        );
    }
}
