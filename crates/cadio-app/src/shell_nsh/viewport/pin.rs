//! Pick-result routing for the native GPU viewport, separating Pin-to-Agent GPU ID picks from
//! standard face/edge selection while preserving stale-scene invalidation and edge picking.

use cadio_viewer::{PickFilter, PickKind};
use nsh_core::element::Signal;
use serde_json::json;

use super::super::Shared;
use super::{
    Arc, CachedMesh, CameraView, MeshLodKey, PickRequest, Snapshot, Viewport, command, gpu,
    pick_pixel,
};

pub(super) fn resolve_pick(
    renderer: &mut gpu::Renderer,
    cached: &mut Option<CachedMesh>,
    request: PickRequest,
    source: &Snapshot,
    filter: PickFilter,
) -> Option<serde_json::Value> {
    let (width, height) = renderer.size();
    let vp = Viewport::new(width as f32, height as f32);
    let geometry = &source.geometry;
    let view = &source.view;
    let camera = &view.camera;
    let matrix = camera.view_projection(vp)?;
    let lod = MeshLodKey::from(camera, vp);
    if cached
        .as_ref()
        .is_none_or(|m| !Arc::ptr_eq(&m.geometry, geometry) || m.lod != lod)
    {
        *cached = Some(CachedMesh {
            geometry: geometry.clone(),
            lod,
            density: gpu::Renderer::density_shared(&geometry.scene, camera, vp),
            edges: gpu::Renderer::edge_density_shared(&geometry.scene, camera, vp),
            mesh: renderer.upload_studio_shared(&geometry.scene, camera, vp, geometry.reference),
        });
    }
    renderer.set_section_plane(view.plane);
    let pixel = pick_pixel(request.point, view.bounds, [width, height]);
    let hit = pixel
        .filter(|_| filter.allows(PickKind::Face))
        .and_then(|[x, y]| renderer.pick_entity(&cached.as_ref()?.mesh, matrix, x, y))
        .map(|h| (h.entity_id.to_string(), h.face_index));
    let edge = if pixel.is_some() && !request.pin && hit.is_none() && filter.allows(PickKind::Edge)
    {
        crate::session::resolve_pick_with_section(
            &geometry.flat_scene(),
            camera,
            Viewport::new(view.bounds[0], view.bounds[1]),
            cadio_viewer::Point2::new(request.point[0], request.point[1]),
            PickFilter::Edges,
            6.,
            view.plane,
        )
        .map(|p| (p.entity.to_string(), p.index, p.depth))
    } else {
        None
    };
    Some(json!({"request":request,"hit":hit,"edge":edge}))
}

pub(super) fn dispatch_pick_result(
    state: &Shared,
    changed: Signal<u64>,
    request: PickRequest,
    view: &CameraView,
    edge: Option<(String, usize, f32)>,
    hit: Option<(String, u32)>,
) {
    let [x, y] = request.point;
    let wb = state.borrow();
    let s = wb.session();
    if wb.active_tab_id() != view.tab
        || wb.document_generation() != view.document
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

    if request.click && std::env::var_os("CADIO_TRACE_VIEW").is_some() {
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!("CADIO_VIEWPORT id-pick {:?} edge={edge:?}\n", hit),
        );
    }
    if let Some((entity, index, depth)) = edge {
        drop(wb);
        let pick = cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&entity),
            kind: PickKind::Edge,
            index,
            depth,
        };
        if let Err(error) = state
            .borrow_mut()
            .select_frame_edge(pick, request.click.then_some(request.additive))
        {
            tracing::warn!(%error, "viewport edge selection failed");
        }
        changed.update(|n| *n = n.wrapping_add(1));
        return;
    }
    if !request.click {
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
        Some((entity, index)) => {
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
        None => command(
            state,
            changed,
            if request.click {
                "select.entity"
            } else {
                "select.hover_entity"
            },
            json!({ "entity": null, "additive": request.additive }),
        ),
    }
}
