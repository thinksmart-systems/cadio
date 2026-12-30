//! Pick-result routing for the native GPU viewport, separating Pin-to-Agent GPU ID picks from
//! standard face/edge selection while preserving stale-scene invalidation and edge picking.

use cadio_viewer::{PickFilter, PickKind};
use nsh_core::element::Signal;
use serde_json::json;

use super::super::Shared;
use super::{CameraView, Geometry, PickRequest, command};

pub(super) fn dispatch_pick_result(
    state: &Shared,
    changed: Signal<u64>,
    request: PickRequest,
    view: &CameraView,
    geometry: &Geometry,
    hit: Option<(String, u32)>,
) {
    let [x, y] = request.point;
    let wb = state.borrow();
    let s = wb.session();
    if wb.active_tab_id() != view.tab
        || s.scene_key() != view.scene
        || wb.review().generation != view.review
        || [
            wb.source_generation(),
            wb.task_generation(),
            wb.gizmo_generation(),
            wb.sweep_generation(),
        ] != view.previews
        || *s.view().camera() != view.camera
        || s.view().selection().filter() != view.filter
        || s.view().section().clip_plane_equation() != view.plane
    {
        return;
    }

    // Pin mode resolves strictly from the GPU ID buffer without CPU face/edge projection.
    if request.pin && request.click {
        let [bw, bh] = view.bounds;
        let in_bounds = bw.is_finite()
            && bh.is_finite()
            && bw > 0.0
            && bh > 0.0
            && (0.0..bw).contains(&x)
            && (0.0..bh).contains(&y);
        let face_allowed = view.filter.allows(PickKind::Face);
        drop(wb);
        if !in_bounds {
            let _ = state.borrow_mut().refuse_pin_at(
                request.point,
                crate::agent::PinRefusal::OutOfViewportBounds {
                    point: [x.round() as i32, y.round() as i32],
                },
            );
        } else if !face_allowed {
            let _ = state
                .borrow_mut()
                .refuse_pin_at(request.point, crate::agent::PinRefusal::FacePickingDisabled);
        } else {
            let _ = state.borrow_mut().apply_gpu_pin_result(request.point, hit);
        }
        changed.update(|n| *n = n.wrapping_add(1));
        return;
    }

    // Per `Pick::resolve`, faces take precedence over edges when both are allowed. Only test
    // edges on the CPU when no face was hit (or when faces are filtered out), reusing the
    // snapshot's scene without deep-cloning `Session::scene()`.
    let edge = view.filter.allows(PickKind::Edge)
        && (hit.is_none() || !view.filter.allows(PickKind::Face))
        && crate::session::resolve_pick_with_section(
            &geometry.flat_scene(),
            &view.camera,
            s.view().viewport(),
            cadio_viewer::Point2::new(x, y),
            PickFilter::Edges,
            6.0,
            view.plane,
        )
        .is_some();
    if request.click && std::env::var_os("CADIO_TRACE_VIEW").is_some() {
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!("CADIO_VIEWPORT id-pick {:?} edge={edge}\n", hit),
        );
    }
    if !request.click && !edge {
        let preselect = s.view().selection().preselect();
        let unchanged = match (&hit, preselect) {
            (None, None) => true,
            (Some((entity, index)), Some(p)) => {
                p.kind == PickKind::Face
                    && p.index == *index as usize
                    && p.entity.to_string() == *entity
            }
            _ => false,
        };
        if unchanged {
            return;
        }
    }
    drop(wb);
    match hit {
        Some((entity, index)) if !edge => {
            let (id, params) = if request.click {
                (
                    "select.face",
                    json!({ "entity": entity, "index": index, "additive": request.additive }),
                )
            } else {
                (
                    "select.hover_face",
                    json!({ "entity": entity, "index": index }),
                )
            };
            command(state, changed, id, params);
        }
        None if !edge => command(
            state,
            changed,
            if request.click {
                "select.entity"
            } else {
                "select.hover_entity"
            },
            json!({ "entity": null, "additive": request.additive }),
        ),
        _ if request.click => command(
            state,
            changed,
            "select.at",
            json!({ "x": x, "y": y, "additive": request.additive }),
        ),
        _ => command(state, changed, "select.hover", json!({ "x": x, "y": y })),
    }
}
