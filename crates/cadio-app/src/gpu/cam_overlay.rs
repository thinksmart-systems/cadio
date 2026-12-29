//! Deterministic 3D multi-axis CAM toolpath polyline overlay builder & GPU vertex tessellator.
//!
//! Transforms workplane-local indexed 5-axis moves back to world coordinates via
//! [`cadio_kernel::cam::indexed5::plane_from_zxz_euler`], follows ISO 6983 `G98` drill-cycle
//! retract semantics, respects viewport isolation & radial explode offsets, and colours rapid
//! (`G00`) vs cutting feed moves strictly from [`crate::theme::tokens`].

use cadio_model::ToolpathMove;

use super::{GizmoVertex, linear};
use crate::session::Session;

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
    let explode_deltas = session.viewport_explode_deltas();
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
        let delta = explode_deltas
            .get(&tp.body_id)
            .copied()
            .unwrap_or([0.0, 0.0, 0.0]);
        append_toolpath_moves(
            &tp.moves,
            inv_mm,
            delta,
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

pub(super) fn append_toolpath_moves(
    moves: &[ToolpathMove],
    inv_mm: f64,
    explode_delta: [f32; 3],
    segments: &mut Vec<CamToolpathSegment>,
    workplane_origins: &mut Vec<[f32; 3]>,
) {
    let to_doc = |p: [f64; 3]| -> [f32; 3] {
        [
            (p[0] * inv_mm) as f32 + explode_delta[0],
            (p[1] * inv_mm) as f32 + explode_delta[1],
            (p[2] * inv_mm) as f32 + explode_delta[2],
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
                        explode_delta,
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
                // Match ISO 6983 G98 semantics in cadio-kernel/src/cam/gouge.rs:
                // traverse XY at active initial Z (if any), rapid down to r_plane,
                // feed drill to z_bottom, and retract to max(initial_z, r_plane).
                let retract_z = current.map_or(*r_plane, |p| p[2].max(*r_plane));
                let r_pt = [xy[0], xy[1], *r_plane];
                let bot = [xy[0], xy[1], *z_bottom];
                let ret_pt = [xy[0], xy[1], retract_z];
                let r_w = to_doc(local_to_world(active_plane, r_pt));
                let bot_w = to_doc(local_to_world(active_plane, bot));
                let ret_w = to_doc(local_to_world(active_plane, ret_pt));
                if let Some(prev) = current {
                    let xy_top = [xy[0], xy[1], prev[2]];
                    let xy_top_w = to_doc(local_to_world(active_plane, xy_top));
                    if (prev[0] - xy[0]).hypot(prev[1] - xy[1]) > 1e-9 {
                        segments.push(CamToolpathSegment {
                            start: to_doc(local_to_world(active_plane, prev)),
                            end: xy_top_w,
                            rapid: true,
                        });
                    }
                    if (prev[2] - *r_plane).abs() > 1e-9 {
                        segments.push(CamToolpathSegment {
                            start: xy_top_w,
                            end: r_w,
                            rapid: true,
                        });
                    }
                }
                segments.push(CamToolpathSegment {
                    start: r_w,
                    end: bot_w,
                    rapid: false,
                });
                segments.push(CamToolpathSegment {
                    start: bot_w,
                    end: ret_w,
                    rapid: true,
                });
                current = Some(ret_pt);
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

#[allow(clippy::too_many_arguments)]
fn push_arc_segments(
    start: [f64; 3],
    end: [f64; 3],
    center_offset_ij: [f64; 2],
    clockwise: bool,
    active_plane: Option<cadio_model::Plane>,
    inv_mm: f64,
    explode_delta: [f32; 3],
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
                (prev[0] * inv_mm) as f32 + explode_delta[0],
                (prev[1] * inv_mm) as f32 + explode_delta[1],
                (prev[2] * inv_mm) as f32 + explode_delta[2],
            ],
            end: [
                (next[0] * inv_mm) as f32 + explode_delta[0],
                (next[1] * inv_mm) as f32 + explode_delta[1],
                (next[2] * inv_mm) as f32 + explode_delta[2],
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

pub(super) fn hash_cam_overlay(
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

pub(super) fn build_cam_vertices(
    overlay: &CamToolpathOverlay,
    dark_theme: bool,
) -> Vec<GizmoVertex> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::RotaryAngles;

    #[test]
    fn indexed_5axis_workplane_transforms_local_moves_to_world_without_origin_spur() {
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
        append_toolpath_moves(&moves, 1.0, [0.0; 3], &mut segments, &mut origins);

        assert_eq!(origins, vec![[10.0, 20.0, 30.0]]);
        // Linear(0,0,5 -> 4,2,5), Rapid(4,2,5 -> 4,2,1), Cut(4,2,1 -> 4,2,-3), Rapid(4,2,-3 -> 4,2,5).
        assert_eq!(segments.len(), 4);
        assert!(!segments[0].rapid);
        let approx = |a: [f32; 3], b: [f32; 3]| {
            (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4 && (a[2] - b[2]).abs() < 1e-4
        };
        assert!(approx(segments[0].start, [10.0, 15.0, 30.0]));
        assert!(approx(segments[0].end, [14.0, 15.0, 32.0]));
        assert!(!segments[2].rapid);
        assert!(approx(segments[2].start, [14.0, 19.0, 32.0]));
        assert!(approx(segments[2].end, [14.0, 23.0, 32.0]));
        // Retracts back to active initial Z = 5.0 -> world (14, 15, 32).
        assert!(segments[3].rapid);
        assert!(approx(segments[3].end, [14.0, 15.0, 32.0]));
    }

    #[test]
    fn drill_cycle_retracts_to_active_initial_z_not_safe_z_mm() {
        let moves = vec![
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
            ToolpathMove::Drill {
                xy: [10.0, 5.0],
                z_bottom: 2.0,
                r_plane: 12.0,
                peck_depth_mm: None,
                feed_mm_min: 200.0,
            },
        ];
        let mut segments = Vec::new();
        let mut origins = Vec::new();
        append_toolpath_moves(&moves, 1.0, [0.0; 3], &mut segments, &mut origins);

        // 1: Rapid XY at Z=25, 2: Rapid Z 25->12, 3: Cut Z 12->2, 4: Rapid retract Z 2->25.
        assert_eq!(segments.len(), 4);
        assert!(segments[0].rapid);
        assert_eq!(segments[0].start, [0.0, 0.0, 25.0]);
        assert_eq!(segments[0].end, [10.0, 5.0, 25.0]);
        assert!(segments[1].rapid);
        assert_eq!(segments[1].start, [10.0, 5.0, 25.0]);
        assert_eq!(segments[1].end, [10.0, 5.0, 12.0]);
        assert!(!segments[2].rapid);
        assert_eq!(segments[2].start, [10.0, 5.0, 12.0]);
        assert_eq!(segments[2].end, [10.0, 5.0, 2.0]);
        assert!(segments[3].rapid);
        assert_eq!(segments[3].start, [10.0, 5.0, 2.0]);
        assert_eq!(segments[3].end, [10.0, 5.0, 25.0]);
    }
}
