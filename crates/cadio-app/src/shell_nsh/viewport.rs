//! A single GPU source lives as long as the viewport. The engine publishes immutable
//! geometry and camera state; the render thread alone owns the mesh and attachments.
use std::{
    borrow::Cow,
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use cadio_viewer::{
    CameraState, EntityId, PickFilter, PickKind, RenderMode, SceneEntity, Viewport,
};
use nsh_core::{
    PointerEvents, ResizeMode,
    element::{ImageSrc, NativeEvent, image},
    prelude::*,
};
use nsh_gpu::{GpuFrame, GpuRenderer, renderer_source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Shared,
    input::{Button, Motion, Pointer, Release, pick_pixel},
    state::Workbench,
};
use crate::{
    gpu,
    session::{DisplayStyle, HandleInfo, MaterialPreset, Source},
};

mod diagnostics;
mod direct_callout;
pub(in crate::shell_nsh) mod direct_gizmo;
pub(super) mod glint_trace;
pub(in crate::shell_nsh) mod joint_gizmo;
mod pin;
mod studio_rt;
#[cfg(not(target_arch = "wasm32"))]
mod studio_rt_offload;
mod surface_diagnostics;
pub(in crate::shell_nsh) mod tag_input;
use diagnostics::displayed_scene_with_rt;
use diagnostics::{
    Diagnostics, FrameBudgetRecorder, GPU_DEVICE_OPEN_TIMEOUT, GPU_READY_SAFETY_TIMEOUT,
    MeshLodKey, geometry_caption, patch_tint, should_activate_software_fallback,
    software_viewport_image, source_tint, viewport_status_caption,
};
pub(super) use diagnostics::{displayed_scene, displayed_scene_shared};

struct Geometry {
    key: u64,
    reference: bool,
    scene: Arc<Vec<Arc<SceneEntity>>>,
    rt_scene: Arc<gpu::pathtrace_instancing::RtScene>,
    rt_structure_sig: u64,
    ids: Vec<EntityId>,
    id_strings: Vec<String>,
}

impl Geometry {
    fn flat_scene(&self) -> Vec<SceneEntity> {
        self.scene.iter().map(|e| (**e).clone()).collect()
    }
}

#[derive(Clone, PartialEq)]
struct CameraView {
    tab: u64,
    scene: u64,
    review: u64,
    previews: [u64; 4],
    camera: CameraState,
    bounds: [f32; 2],
    plane: [f32; 4],
    filter: PickFilter,
}

const MAX_PROGRESSIVE_RT_SPP: u32 = 64;

struct Snapshot {
    trace_input: u64,
    paint_revision: u64,
    epoch: u64,
    rt_scene_rev: u64,
    rt_material_rev: u64,
    geometry: Arc<Geometry>,
    view: CameraView,
    highlights: Vec<gpu::Highlight>,
    gizmos: Vec<gpu::GizmoPrimitive>,
    ghost_preview: Vec<gpu::GhostPreviewEntry>,
    stress_heatmap: Option<Arc<crate::session::StressHeatmapOverlay>>,
    surface_diag: surface_diagnostics::SurfaceDiagnosticsSnapshot,
    display: DisplayStyle,
    render_mode: RenderMode,
    material: MaterialPreset,
    material_override: Option<String>,
    entity_materials: Arc<std::collections::BTreeMap<String, String>>,
    pbr_packs: Arc<std::collections::BTreeMap<String, crate::session::LoadedPbrPack>>,
    unit_scale_mm: f32,
    dark: bool,
}

impl Snapshot {
    fn new(wb: &super::state::Workbench, bounds: [f32; 2], old: Option<&Self>) -> Self {
        let session = wb.session();
        let dark = wb.dark;
        let tab = wb.active_tab_id();
        let review = wb.review();
        let v = session.view();
        let key = session.scene_key();
        let previews = [
            wb.source_generation(),
            wb.task_generation(),
            wb.gizmo_generation(),
            wb.sweep_generation(),
        ];
        let reference = wb.motor_visible();
        let geometry = old
            .filter(|s| {
                s.geometry.key == key
                    && s.geometry.reference == reference
                    && s.view.tab == tab
                    && s.view.review == review.generation
                    && s.view.previews == previews
            })
            .map(|s| s.geometry.clone())
            .unwrap_or_else(|| {
                let (scene, rt_scene) = displayed_scene_with_rt(wb);
                let rt_structure_sig = rt_scene.structure_signature();
                let ids: Vec<EntityId> = scene
                    .iter()
                    .filter(|e| gpu::drawn(e))
                    .map(|e| e.id.clone())
                    .collect();
                let id_strings = ids.iter().map(ToString::to_string).collect();
                Arc::new(Geometry {
                    key,
                    reference,
                    scene,
                    rt_scene,
                    rt_structure_sig,
                    ids,
                    id_strings,
                })
            });
        let view = CameraView {
            tab,
            scene: key,
            review: review.generation,
            previews,
            camera: *v.camera(),
            bounds,
            plane: v.section().clip_plane_equation(),
            filter: v.selection().filter(),
        };
        let epoch = old.map_or(1, |s| s.epoch + u64::from(s.view != view));
        let selection = v.selection();
        let t = crate::theme::tokens(dark);
        let diagnostics = Diagnostics::read(
            wb,
            geometry
                .id_strings
                .iter()
                .map(|s| Cow::Borrowed(s.as_str())),
        );
        let mut highlights = Vec::new();
        if !diagnostics.is_empty() {
            for (i, id) in geometry.id_strings.iter().enumerate() {
                if let Some((c, alpha)) = diagnostics.tint(id, &t) {
                    highlights.push(gpu::Highlight {
                        kind: gpu::HighlightKind::Entity,
                        entity: i as u32,
                        index: 0,
                        rgba: gpu::linear(c.r, c.g, c.b, alpha),
                    });
                }
            }
        }
        if let Some(bore) = review.rollback_preview.as_ref().and_then(|p| p.bore) {
            // The motor mount is a single solid. Only its rebuilt face is highlighted.
            highlights.push(gpu::Highlight {
                entity: 0,
                index: bore.face as u32,
                kind: gpu::HighlightKind::Face,
                rgba: gpu::linear(1., 0.35, 0.10, 0.98),
            });
        }
        highlights.extend(
            selection
                .preselect()
                .into_iter()
                .map(|p| (p, true))
                .chain(selection.picks().iter().map(|p| (p, false)))
                .filter_map(|(p, hover)| {
                    if review.rollback_preview.is_some() {
                        return None;
                    }
                    let entity = geometry.ids.iter().position(|id| id == &p.entity)? as u32;
                    let (kind, alpha) = match p.kind {
                        PickKind::Entity => {
                            (gpu::HighlightKind::Entity, if hover { 0.26 } else { 0.38 })
                        }
                        PickKind::Face => {
                            (gpu::HighlightKind::Face, if hover { 0.26 } else { 0.38 })
                        }
                        PickKind::Edge => {
                            (gpu::HighlightKind::Edge, if hover { 0.90 } else { 0.95 })
                        }
                    };
                    let c = crate::theme::tokens(dark).accent;
                    Some(gpu::Highlight {
                        kind,
                        entity,
                        index: p.index as u32,
                        rgba: if !hover && wb.bore_selected() {
                            gpu::linear(1., 0.35, 0.10, 0.98)
                        } else {
                            gpu::linear(c.r, c.g, c.b, alpha)
                        },
                    })
                })
                .take(gpu::MAX_HIGHLIGHTS),
        );
        if !wb.source_tints().0.is_empty()
            || !wb.source_hover_ids().is_empty()
            || review.pending.is_some()
        {
            for (i, id) in geometry.id_strings.iter().enumerate() {
                let tint = source_tint(wb, id, &t)
                    .or_else(|| review.pending.as_ref().and_then(|p| patch_tint(p, id, &t)));
                if let Some((c, alpha)) = tint {
                    highlights.push(gpu::Highlight {
                        kind: gpu::HighlightKind::Entity,
                        entity: i as u32,
                        index: 0,
                        rgba: gpu::linear(c.r, c.g, c.b, alpha),
                    });
                }
            }
        }
        super::print_preview::append_highlights(wb, &geometry.id_strings, &t, &mut highlights);
        highlights.truncate(gpu::MAX_HIGHLIGHTS);
        let mut gizmos = if wb.gizmo().drag.is_some()
            || wb.previewed_task().is_some()
            || !selection.picks().is_empty()
        {
            wb.gizmo_primitives(&geometry.flat_scene())
        } else {
            Vec::new()
        };
        gizmos.extend(joint_gizmo::primitives(wb));
        gizmos.extend(direct_gizmo::primitives(wb));
        let material_override = v.material_override().map(str::to_owned);
        let session_materials = session.entity_materials();
        let (entity_materials, materials_changed) = match old {
            Some(s) if s.entity_materials.as_ref() == session_materials => {
                (s.entity_materials.clone(), false)
            }
            _ => (Arc::new(session_materials.clone()), true),
        };
        let session_packs = v.pbr_packs();
        let (pbr_packs, packs_changed) = match old {
            Some(s) if s.pbr_packs.as_ref() == session_packs => (s.pbr_packs.clone(), false),
            _ => (Arc::new(session_packs.clone()), true),
        };
        let unit_scale_mm = session.unit().millimetres_per_unit() as f32;
        let render_mode = v.render_mode();
        let rt_material_changed = old.is_some_and(|s| {
            s.display != v.display()
                || s.material != v.material()
                || s.material_override != material_override
                || materials_changed
                || packs_changed
                || s.dark != dark
                || s.unit_scale_mm.to_bits() != unit_scale_mm.to_bits()
        });
        let rt_material_rev = old.map_or(1, |s| {
            s.rt_material_rev
                .wrapping_add(u64::from(rt_material_changed))
        });
        let rt_scene_rev = old.map_or(1, |s| {
            s.rt_scene_rev.wrapping_add(u64::from(
                !Arc::ptr_eq(&s.geometry, &geometry) || rt_material_changed,
            ))
        });
        let stress_heatmap = v.active_stress_heatmap(session.revision()).cloned();
        let stress_heatmap_changed = old.is_some_and(|s| {
            s.stress_heatmap
                .as_ref()
                .map(|h| (h.generation, h.document_revision))
                != stress_heatmap
                    .as_ref()
                    .map(|h| (h.generation, h.document_revision))
        });
        let surface_diag = surface_diagnostics::SurfaceDiagnosticsSnapshot::capture(session);
        let surface_diag_changed = old.is_some_and(|s| surface_diag.changed_since(&s.surface_diag));
        let paint_revision = old.map_or(1, |s| {
            s.paint_revision.wrapping_add(u64::from(
                s.view != view
                    || s.geometry.reference != reference
                    || s.highlights != highlights
                    || s.gizmos != gizmos
                    || s.dark != dark
                    || s.display != v.display()
                    || s.render_mode != render_mode
                    || s.material != v.material()
                    || s.material_override != material_override
                    || materials_changed
                    || packs_changed
                    || stress_heatmap_changed
                    || surface_diag_changed
                    || s.unit_scale_mm.to_bits() != unit_scale_mm.to_bits(),
            ))
        });
        let ghost_preview = review
            .pending
            .as_ref()
            .map(|p| p.ghost_preview_entries(dark))
            .unwrap_or_default();
        Self {
            trace_input: glint_trace::input_sequence(),
            paint_revision,
            gizmos,
            ghost_preview,
            stress_heatmap,
            surface_diag,
            epoch,
            rt_scene_rev,
            rt_material_rev,
            geometry,
            view,
            highlights,
            display: v.display(),
            render_mode,
            material: v.material(),
            material_override,
            entity_materials,
            pbr_packs,
            unit_scale_mm,
            dark,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct PickRequest {
    epoch: u64,
    serial: u64,
    point: [f32; 2],
    click: bool,
    additive: bool,
    #[serde(default)]
    pin: bool,
}

struct Mailbox {
    snapshot: Arc<Snapshot>,
    clicks: Vec<PickRequest>,
    hover: Option<PickRequest>,
    serial: u64,
    interacting: bool,
}

type SharedFrame = Arc<Mutex<Mailbox>>;

struct CachedMesh {
    geometry: Arc<Geometry>,
    lod: MeshLodKey,
    density: usize,
    edges: usize,
    mesh: gpu::Mesh,
}

struct ModelRenderer {
    shared: SharedFrame,
    device_opened: Arc<std::sync::atomic::AtomicBool>,
    renderer: Option<gpu::Renderer>,
    studio_rt: studio_rt::StudioRtViewport,
    mesh: Option<CachedMesh>,
    last_paint: Option<(u64, u32, u32, u32)>,
    last_materials_rev: Option<u64>,
    first: bool,
    frame_budget: FrameBudgetRecorder,
}

impl GpuRenderer for ModelRenderer {
    fn prepare(&mut self, cx: &nsh_gpu::GpuContext<'_>) {
        // Signal that the host opened a real GPU device so the viewport never prematurely
        // drops into 2D software fallback while the first frame compiles/uploads.
        self.device_opened
            .store(true, std::sync::atomic::Ordering::Release);
        // Drop any swapchain-device-bound pipelines, buffers, or cached meshes before
        // binding to a newly opened GPU device (NSH 0.11 multi-window / device recreation).
        self.renderer = None;
        self.mesh = None;
        self.last_paint = None;
        self.last_materials_rev = None;
        self.studio_rt.prepare(cx);
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let budget_start = self.frame_budget.begin_frame();
        self.render_inner(frame);
        self.frame_budget.finish_frame(budget_start);
    }
}

impl ModelRenderer {
    fn render_inner(&mut self, frame: &mut GpuFrame<'_>) {
        let _frame_span = tracing::debug_span!(
            "cadio.frame",
            width = frame.width(),
            height = frame.height(),
        )
        .entered();
        crate::trace::frame_gap();
        let _encode = crate::trace::Guard::new(crate::trace::start(), "native viewport encode");
        let (snapshot, requests, interacting) = {
            let mut mailbox = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let mut requests = std::mem::take(&mut mailbox.clicks);
            requests.extend(mailbox.hover.take());
            (mailbox.snapshot.clone(), requests, mailbox.interacting)
        };
        let (width, height) = (frame.width(), frame.height());
        let renderer = self.renderer.get_or_insert_with(|| {
            let started = crate::time::Instant::now();
            let r = gpu::Renderer::on_device(frame.device(), frame.queue(), width, height);
            if std::env::var_os("CADIO_TRACE_VIEW").is_some() {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr(),
                    format_args!(
                        "CADIO_VIEWPORT on_device {}ms\n",
                        started.elapsed().as_millis()
                    ),
                );
            }
            r
        });
        if renderer.size() != (width, height) {
            renderer.resize(width, height);
        }
        let camera = &snapshot.view.camera;
        let vp = Viewport::new(width as f32, height as f32);
        let Some(matrix) = camera.view_projection(vp) else {
            return;
        };
        let geometry = &snapshot.geometry;
        let paint_key = (
            snapshot.paint_revision,
            width,
            height,
            frame.scale().to_bits(),
        );
        let target = frame.target().clone();
        let format = frame.format();
        let rt_eligible = snapshot.render_mode == RenderMode::StudioRt
            && snapshot.display.paints_faces()
            && !snapshot.display.see_through()
            && snapshot.ghost_preview.is_empty()
            && snapshot.stress_heatmap.is_none()
            && !snapshot.surface_diag.blocks_studio_rt()
            && (!interacting
                || self
                    .studio_rt
                    .supports_interactive_orbit(frame.device(), &snapshot));
        let mut presented_rt = false;
        if rt_eligible {
            presented_rt = self.studio_rt.render(
                frame,
                &snapshot,
                geometry,
                camera,
                vp,
                &target,
                format,
                interacting,
            );
        } else {
            self.studio_rt.reset();
        }
        if !presented_rt {
            let lod = MeshLodKey::from(camera, vp);
            if self.last_paint == Some(paint_key)
                && self.mesh.as_ref().is_some_and(|m| {
                    Arc::ptr_eq(&m.geometry, geometry) && (interacting || m.lod == lod)
                })
            {
                renderer.encode_present(&target, format, frame.encoder());
            } else {
                let needs_upload = match self.mesh.as_mut() {
                    Some(cached) if Arc::ptr_eq(&cached.geometry, geometry) => {
                        if interacting || cached.lod == lod {
                            false
                        } else {
                            let density =
                                gpu::Renderer::density_shared(&geometry.scene, camera, vp);
                            let edges =
                                gpu::Renderer::edge_density_shared(&geometry.scene, camera, vp);
                            if cached.density == density && cached.edges == edges {
                                cached.lod = lod;
                                false
                            } else {
                                true
                            }
                        }
                    }
                    _ => true,
                };
                if needs_upload {
                    let updated_in_place = if let Some(cached) = self.mesh.as_mut()
                        && cached.lod == lod
                        && renderer.update_studio_shared(
                            &mut cached.mesh,
                            &cached.geometry.scene,
                            &geometry.scene,
                            camera,
                            vp,
                            geometry.reference,
                        ) {
                        cached.geometry = geometry.clone();
                        true
                    } else {
                        false
                    };
                    if !updated_in_place {
                        let density = gpu::Renderer::density_shared(&geometry.scene, camera, vp);
                        let edges = gpu::Renderer::edge_density_shared(&geometry.scene, camera, vp);
                        self.mesh = Some(CachedMesh {
                            geometry: geometry.clone(),
                            lod,
                            density,
                            edges,
                            mesh: renderer.upload_studio_shared(
                                &geometry.scene,
                                camera,
                                vp,
                                geometry.reference,
                            ),
                        });
                    }
                }
                let Some(cached) = self.mesh.as_ref() else {
                    return;
                };
                let style = snapshot.display;
                renderer.set_line_scale(frame.scale());
                renderer.set_camera(camera);
                if self.last_materials_rev != Some(snapshot.rt_scene_rev) {
                    renderer.sync_pbr_packs(&snapshot.pbr_packs, snapshot.unit_scale_mm);
                    renderer.set_material(
                        gpu::MaterialPreset::parse(snapshot.material.label()).unwrap_or_default(),
                    );
                    if let Some(ref custom) = snapshot.material_override {
                        renderer.set_material_by_name(custom);
                    }
                    renderer
                        .apply_entity_materials(&geometry.flat_scene(), &snapshot.entity_materials);
                    self.last_materials_rev = Some(snapshot.rt_scene_rev);
                }
                renderer.set_parts(style.paints_faces(), style.paints_edges());
                renderer.set_ghost(style.see_through());
                let t = crate::theme::tokens(snapshot.dark);
                let edge = if style.paints_faces() {
                    t.body_edge
                } else {
                    t.ink
                };
                let byte = |x: f32| (255. * x).round() as u8;
                renderer.set_edge_colour((byte(edge.r), byte(edge.g), byte(edge.b)));
                renderer.set_section_plane(snapshot.view.plane);
                let (ground_shadow, crevice_ao) =
                    raster_viewport_shadow_and_ao(style, snapshot.view.plane);
                renderer.set_ground_shadow(ground_shadow);
                renderer.set_crevice_ao(Some(crevice_ao));
                renderer.set_dark_theme(snapshot.dark);
                renderer.set_studio_backdrop(snapshot.render_mode == RenderMode::StudioRt);
                renderer.set_highlights(&snapshot.highlights);
                renderer.set_stress_heatmap(snapshot.stress_heatmap.as_deref());
                snapshot.surface_diag.apply(renderer);
                renderer.set_ghost_preview(&snapshot.ghost_preview, camera, vp);
                renderer.set_gizmos(&snapshot.gizmos);
                renderer.encode_display(&cached.mesh, matrix, &target, format, frame.encoder());
                self.last_paint = Some(paint_key);
            }
            glint_trace::encoded(
                frame,
                || json!({"path":"raster","state":glint_trace::pose(&snapshot)}),
            );
        }
        if !requests.is_empty()
            && self
                .mesh
                .as_ref()
                .is_none_or(|m| !Arc::ptr_eq(&m.geometry, geometry))
        {
            let lod = MeshLodKey::from(camera, vp);
            let density = gpu::Renderer::density_shared(&geometry.scene, camera, vp);
            let edges = gpu::Renderer::edge_density_shared(&geometry.scene, camera, vp);
            self.mesh = Some(CachedMesh {
                geometry: geometry.clone(),
                lod,
                density,
                edges,
                mesh: renderer.upload_studio_shared(
                    &geometry.scene,
                    camera,
                    vp,
                    geometry.reference,
                ),
            });
        }
        let Some(cached) = self.mesh.as_ref() else {
            return;
        };
        let mesh = &cached.mesh;
        if self.first {
            frame.emit("ready", json!({"width":width,"height":height,"entities":geometry.ids.len(),"format":format!("{format:?}")}));
            self.first = false;
        }
        if !requests.is_empty() {
            renderer.set_section_plane(snapshot.view.plane);
        }
        for request in requests.into_iter().filter(|r| r.epoch == snapshot.epoch) {
            let pixel = pick_pixel(request.point, snapshot.view.bounds, [width, height]);
            let hit = pixel
                .filter(|_| snapshot.view.filter.allows(PickKind::Face))
                .and_then(|[x, y]| renderer.pick_entity(mesh, matrix, x, y))
                .map(|hit| (hit.entity_id.to_string(), hit.face_index));
            frame.emit("pick", json!({"request":request,"hit":hit}));
        }
    }
}

fn raster_viewport_shadow_and_ao(style: DisplayStyle, section_plane: [f32; 4]) -> (bool, bool) {
    let ground_shadow = false;
    let crevice_ao = style.paints_faces() && !style.see_through() && section_plane == [0.; 4];
    (ground_shadow, crevice_ao)
}

fn command(state: &Shared, changed: Signal<u64>, id: &str, params: Value) {
    if let Err(e) = state.borrow_mut().call(id, params) {
        tracing::warn!(target: "cadio::viewport", command = id, error = %e, "viewport command failed");
    }
    changed.update(|n| *n = n.wrapping_add(1));
}

#[derive(Clone)]
struct Interaction {
    state: Shared,
    frame: SharedFrame,
    changed: Signal<u64>,
    wake: Signal<u64>,
    ready: Signal<bool>,
    fallback: Signal<bool>,
    rt_spp: Signal<Option<(u32, u32)>>,
}

impl Interaction {
    fn pick(&self, point: [f32; 2], click: bool, shift: bool, alt: bool) {
        if self.state.borrow().previewed_task().is_some() {
            return;
        }
        if self.state.borrow().sketch_open() {
            command(
                &self.state,
                self.changed,
                if click { "sketch.add" } else { "sketch.hover" },
                json!({"x":point[0],"y":point[1],"shift":shift,"alt":alt}),
            );
            return;
        }
        let pin_mode = self.state.borrow().pin_mode();
        if cfg!(target_arch = "wasm32") || !self.ready.get_untracked() {
            if pin_mode && click {
                let _ = self.state.borrow_mut().pin_at_viewport(point);
                self.changed.update(|n| *n = n.wrapping_add(1));
                return;
            }
            command(
                &self.state,
                self.changed,
                if click { "select.at" } else { "select.hover" },
                if click {
                    json!({"x":point[0],"y":point[1],"additive":shift})
                } else {
                    json!({"x":point[0],"y":point[1]})
                },
            );
            return;
        }
        {
            let mut m = self.frame.lock().unwrap_or_else(|e| e.into_inner());
            m.serial = m.serial.wrapping_add(1);
            let r = PickRequest {
                point,
                click,
                additive: shift && !pin_mode,
                pin: pin_mode && click,
                epoch: m.snapshot.epoch,
                serial: m.serial,
            };
            if click {
                m.hover = None;
                m.clicks.push(r);
            } else {
                m.hover = Some(r);
            }
        }
        self.wake.update(|n| *n = n.wrapping_add(1));
    }

    fn result(&self, event: &NativeEvent) {
        if event.name.as_ref() == "ready" {
            if std::env::var_os("CADIO_TRACE_VIEW").is_some() {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr(),
                    format_args!("CADIO_VIEWPORT native-gpu {}\n", event.data),
                );
            }
            batch(|| {
                self.ready.set(true);
                self.fallback.set(false);
            });
            return;
        }
        if event.name.as_ref() == "rt_progress" {
            let spp = event.data["spp"].as_u64().unwrap_or(0) as u32;
            let target = event.data["target"]
                .as_u64()
                .unwrap_or(u64::from(MAX_PROGRESSIVE_RT_SPP)) as u32;
            let auto_wake = event.data["auto_wake"].as_bool().unwrap_or(false);
            let interactive = event.data["interactive"].as_bool().unwrap_or(false);
            self.rt_spp
                .set(Some((if interactive { 0 } else { spp }, target)));
            if !interactive && spp < target && !auto_wake {
                let state = self.state.clone();
                let frame = self.frame.clone();
                let wake = self.wake;
                nsh_core::element::set_timeout(Duration::from_millis(16), move || {
                    let rt_on =
                        state.borrow().session().view().render_mode() == RenderMode::StudioRt;
                    let interacting = frame.lock().unwrap_or_else(|e| e.into_inner()).interacting;
                    if rt_on && !interacting {
                        wake.update(|n| *n = n.wrapping_add(1));
                    }
                });
            }
            return;
        }
        if event.name.as_ref() != "pick" {
            return;
        }
        let Ok(request) = serde_json::from_value::<PickRequest>(event.data["request"].clone())
        else {
            return;
        };
        let (view, geometry) = {
            let m = self.frame.lock().unwrap_or_else(|e| e.into_inner());
            if m.snapshot.epoch != request.epoch || (!request.click && request.serial != m.serial) {
                return;
            }
            (m.snapshot.view.clone(), m.snapshot.geometry.clone())
        };
        let hit = serde_json::from_value::<Option<(String, u32)>>(event.data["hit"].clone())
            .unwrap_or_default();
        pin::dispatch_pick_result(&self.state, self.changed, request, &view, &geometry, hit);
    }
}

pub(super) fn viewport(
    state: Shared,
    changed: Signal<u64>,
    camera_rev: Signal<u64>,
) -> impl IntoElement {
    let ready = signal(false);
    let software = std::env::var("CADIO_SOFTWARE_RENDERING").as_deref() == Ok("1");
    let fallback = signal(software);
    let device_opened = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let traced_software = std::cell::Cell::new(false);
    if !software {
        let opened_fast = device_opened.clone();
        nsh_core::element::set_timeout(GPU_DEVICE_OPEN_TIMEOUT, move || {
            let opened = opened_fast.load(std::sync::atomic::Ordering::Acquire);
            if should_activate_software_fallback(
                ready.get_untracked(),
                opened,
                GPU_DEVICE_OPEN_TIMEOUT,
            ) {
                fallback.set(true);
            }
        });
        let opened_safety = device_opened.clone();
        nsh_core::element::set_timeout(GPU_READY_SAFETY_TIMEOUT, move || {
            let opened = opened_safety.load(std::sync::atomic::Ordering::Acquire);
            if should_activate_software_fallback(
                ready.get_untracked(),
                opened,
                GPU_READY_SAFETY_TIMEOUT,
            ) {
                fallback.set(true);
            }
        });
    }
    let wake = signal(0_u64);
    let rt_spp = signal(None::<(u32, u32)>);
    let wheel_settle_gen = Rc::new(std::cell::Cell::new(0_u64));
    let bounds = signal([0.0_f32; 2]);
    let first = {
        let wb = state.borrow();
        Snapshot::new(&wb, [0.; 2], None)
    };
    let frame = Arc::new(Mutex::new(Mailbox {
        snapshot: Arc::new(first),
        clicks: vec![],
        hover: None,
        serial: 0,
        interacting: false,
    }));
    let source = renderer_source({
        let frame = frame.clone();
        let device_opened = device_opened.clone();
        move || ModelRenderer {
            shared: frame.clone(),
            device_opened: device_opened.clone(),
            renderer: None,
            studio_rt: studio_rt::StudioRtViewport::new(),
            mesh: None,
            last_paint: None,
            last_materials_rev: None,
            first: true,
            frame_budget: FrameBudgetRecorder::new(),
        }
    });
    let controller = Interaction {
        state: state.clone(),
        frame: frame.clone(),
        changed,
        wake,
        ready,
        fallback,
        rt_spp,
    };
    let theme_state = state.clone();
    let dark = computed(move || {
        changed.get();
        theme_state.borrow().dark
    });
    let colors = move || crate::theme::tokens(dark.get());
    let caption_state = state.clone();
    let caption = computed(move || {
        changed.get();
        let wb = caption_state.borrow();
        if wb.sketch_open()
            && wb.session().features().is_empty()
            && wb.session().pending().is_none()
        {
            String::new()
        } else {
            geometry_caption(wb.session())
        }
    });
    let pointer = Rc::new(RefCell::new(Pointer::default()));
    let drag_active = Rc::new(std::cell::Cell::new(false));
    let marquee = signal(None::<([f32; 2], [f32; 2])>);
    let surface = element_ref();
    let size_state = state.clone();
    let press_state = state.clone();
    let input = controller.clone();
    let up_pointer = pointer.clone();
    let move_pointer = pointer.clone();
    let move_input = controller.clone();
    let events = controller.clone();
    let wheel_state = state.clone();
    let old_frame = frame.clone();
    let publish = state.clone();
    let down = pointer.clone();
    let down_drag = drag_active.clone();
    let down_frame = frame.clone();
    let move_drag = drag_active.clone();
    let leave_drag = drag_active.clone();
    let leave = controller.clone();
    let pinch = state.clone();
    let gpu = if software {
        gpu_view()
    } else {
        gpu_view().source(source)
    };
    let keys = state.clone();
    let focus_state = state.clone();
    // UI commands and agent reads wake the workbench, but only changes in the painted CAD
    // scene invalidate a GPU frame. Pointer picks have their own serial and still wake it.
    let paint_revision = computed(move || {
        changed.get();
        camera_rev.get();
        let size = bounds.get();
        let mut wb = publish.borrow_mut();
        if size[0] > 0. && size[1] > 0. {
            wb.resize_viewport(size[0], size[1]);
        }
        let old = old_frame
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .clone();
        let next = Snapshot::new(&wb, size, Some(&old));
        let revision = next.paint_revision;
        if next.paint_revision != old.paint_revision
            || next.epoch != old.epoch
            || !Arc::ptr_eq(&next.geometry, &old.geometry)
        {
            glint_trace::event("snapshot", || glint_trace::pose(&next));
            old_frame.lock().unwrap_or_else(|e| e.into_inner()).snapshot = Arc::new(next);
        }
        revision
    });
    let gpu = gpu
        .test_id("viewport")
        .focusable(move || {
            changed.get();
            focus_state.borrow().sketch_open()
        })
        .on_key_down(move |e: &nsh_core::KeyEvent| {
            if !e.modifiers.ctrl
                && !e.modifiers.cmd
                && !e.modifiers.alt
                && keys.borrow_mut().sketch_character(e.key.as_str())
            {
                changed.update(|n| *n = n.wrapping_add(1));
            }
        })
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .element_ref(&surface)
        .prop("revision", move || json!(paint_revision.get()));
    let gpu = gpu.prop("pointer", move || json!(wake.get()));
    let gpu = gpu.on_layout(move |b: &nsh_core::geometry::Bounds<Points>| {
        // The layout pass can run after a workspace change. Publish the final size to
        // both the overlay and renderer before measuring projected controls again.
        let size = [b.size.width.0, b.size.height.0];
        if bounds.get_untracked() != size {
            size_state.borrow_mut().resize_viewport(size[0], size[1]);
            batch(|| {
                bounds.set(size);
                changed.update(|n| *n = n.wrapping_add(1));
            });
        }
        let state = size_state.clone();
        spawn(async move {
            if let Some(measured) = surface.measure().await {
                let handle = HandleInfo {
                    name: "viewport".into(),
                    x: measured.page.x.0,
                    y: measured.page.y.0,
                    width: measured.frame.size.width.0,
                    height: measured.frame.size.height.0,
                    enabled: false,
                    command: None,
                    params: None,
                };
                state.borrow_mut().handles.insert("viewport".into(), handle);
            }
        });
    });
    let gpu = gpu.on_press_down(move |e: &PressEvent| {
        let point = [e.position.x.0, e.position.y.0];
        let (sketch_open, box_mode, pin_mode, preview) = {
            let state = press_state.borrow();
            (
                state.sketch_open(),
                state.panels().marquee,
                state.pin_mode(),
                state.previewed_task().is_some(),
            )
        };
        if sketch_open {
            surface.focus();
        }
        let vertex = press_state.borrow().sketch_vertex_at(point);
        if !box_mode
            && !pin_mode
            && vertex.is_none()
            && press_state.borrow_mut().begin_viewport_gizmo_at(point)
        {
            down_drag.set(true);
            down_frame
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .interacting = true;
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        if !box_mode
            && !pin_mode
            && vertex.is_none()
            && press_state.borrow_mut().begin_ring_at(point)
        {
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        let marquee = (!preview && !sketch_open && !pin_mode && (box_mode || e.modifiers.alt))
            .then_some(e.modifiers.shift);
        down_drag.set(false);
        down.borrow_mut().down(point, marquee, vertex);
    });
    let gpu = gpu.on_mouse_move(move |e: &MouseEvent| {
        let p = [e.position.x.0, e.position.y.0];
        if move_input.state.borrow().viewport_gizmo_active() {
            if e.pressed_button.is_none() {
                move_drag.set(false);
                let was_interacting = {
                    let mut m = move_input.frame.lock().unwrap_or_else(|e| e.into_inner());
                    std::mem::replace(&mut m.interacting, false)
                };
                if let Err(err) = move_input.state.borrow_mut().end_viewport_gizmo() {
                    tracing::warn!(target: "cadio::viewport", %err, "viewport gizmo release failed");
                }
                if was_interacting
                    && move_input.state.borrow().session().view().render_mode()
                        == RenderMode::StudioRt
                {
                    move_input.wake.update(|n| *n = n.wrapping_add(1));
                }
            } else if let Err(err) = move_input
                .state
                .borrow_mut()
                .move_viewport_gizmo(p, e.modifiers.shift)
            {
                tracing::warn!(target: "cadio::viewport", %err, "viewport gizmo drag failed");
            }
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        if move_input.state.borrow().gizmo().drag.is_some() {
            if let Err(e) = move_input
                .state
                .borrow_mut()
                .move_gizmo(cadio_viewer::Point2::new(p[0], p[1]), e.modifiers.shift)
            {
                tracing::warn!(target: "cadio::viewport", error = %e, "gizmo drag failed");
            }
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        let button = match e.pressed_button {
            Some(MouseButton::Middle) | Some(MouseButton::Right) => Some(Button::Middle),
            Some(MouseButton::Left)
                if e.modifiers.shift
                    && !move_input.state.borrow().panels().marquee
                    && !move_input.state.borrow().sketch_open() =>
            {
                Some(Button::ShiftLeft)
            }
            Some(MouseButton::Left) => Some(Button::Left),
            _ => None,
        };
        if button.is_none() && move_drag.replace(false) {
            marquee.set(None);
            let was_interacting = {
                let mut m = move_input.frame.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut m.interacting, false)
            };
            if was_interacting
                && move_input.state.borrow().session().view().render_mode() == RenderMode::StudioRt
            {
                move_input.wake.update(|n| *n = n.wrapping_add(1));
            }
        }
        let motion = move_pointer.borrow_mut().moved(p, button);
        match motion {
            Some(Motion::Vertex(index, point)) => {
                move_drag.set(true);
                if let Err(e) = move_input
                    .state
                    .borrow_mut()
                    .move_sketch_vertex_at(index, point)
                {
                    tracing::warn!(target: "cadio::viewport", error = %e, "sketch drag failed");
                }
                changed.update(|n| *n = n.wrapping_add(1));
            }
            Some(Motion::Pan([dx, dy])) => {
                move_drag.set(true);
                move_input
                    .frame
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .interacting = true;
                {
                    let mut wb = move_input.state.borrow_mut();
                    let v = wb.session_mut().view_mut();
                    let vp = v.viewport();
                    v.camera_mut().pan(dx, dy, vp);
                }
                camera_rev.update(|n| *n = n.wrapping_add(1));
            }
            Some(Motion::Orbit([dx, dy])) => {
                move_drag.set(true);
                move_input
                    .frame
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .interacting = true;
                move_input
                    .state
                    .borrow_mut()
                    .session_mut()
                    .view_mut()
                    .camera_mut()
                    .orbit(-dx * 0.01, -dy * 0.01);
                camera_rev.update(|n| *n = n.wrapping_add(1));
            }
            Some(Motion::Marquee(start, end)) => {
                move_drag.set(true);
                marquee.set(Some((start, end)));
            }
            None if e.pressed_button.is_none() => {
                if move_input.state.borrow_mut().update_viewport_gizmo_hover(p) {
                    changed.update(|n| *n = n.wrapping_add(1));
                }
                move_input.pick(p, false, e.modifiers.shift, e.modifiers.alt);
            }
            _ => {}
        }
    });
    let gpu = gpu.on_mouse_leave(move |e: &MouseEvent| {
        // Keep an active drag alive if the pointer briefly crosses a viewport overlay
        // (compass, HUD, motion bar) while the mouse button is still held down.
        if e.pressed_button.is_some() {
            let mut m = leave.frame.lock().unwrap_or_else(|e| e.into_inner());
            m.serial = m.serial.wrapping_add(1);
            m.hover = None;
            return;
        }
        leave_drag.set(false);
        let mut leave_wb = leave.state.borrow_mut();
        leave_wb.end_sketch_vertex_drag();
        let gizmo_changed = leave_wb.leave_viewport_gizmo();
        drop(leave_wb);
        if gizmo_changed {
            changed.update(|n| *n = n.wrapping_add(1));
        }
        *pointer.borrow_mut() = Pointer::default();
        marquee.set(None);
        let was_interacting = {
            let mut m = leave.frame.lock().unwrap_or_else(|e| e.into_inner());
            m.serial = m.serial.wrapping_add(1);
            m.hover = None;
            std::mem::replace(&mut m.interacting, false)
        };
        if was_interacting
            && leave.state.borrow().session().view().render_mode() == RenderMode::StudioRt
        {
            leave.wake.update(|n| *n = n.wrapping_add(1));
        }
        if leave.state.borrow().previewed_task().is_none()
            && leave
                .state
                .borrow()
                .session()
                .view()
                .selection()
                .preselect()
                .is_some()
        {
            command(
                &leave.state,
                changed,
                "select.hover_entity",
                json!({"entity":null}),
            );
        }
    });
    let finish_release = Rc::new(move |point: [f32; 2], shift: bool, alt: bool| {
        marquee.set(None);
        let was_interacting = {
            let mut m = input.frame.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut m.interacting, false)
        };
        if was_interacting
            && input.state.borrow().session().view().render_mode() == RenderMode::StudioRt
        {
            input.wake.update(|n| *n = n.wrapping_add(1));
        }
        if input.state.borrow().viewport_gizmo_active() {
            if let Err(e) = input.state.borrow_mut().end_viewport_gizmo() {
                tracing::warn!(target: "cadio::viewport", error = %e, "viewport gizmo release failed");
            }
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        if input.state.borrow().gizmo().drag.is_some() {
            if let Err(e) = input.state.borrow_mut().end_gizmo() {
                tracing::warn!(target: "cadio::viewport", error = %e, "gizmo release failed");
            }
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        let release = up_pointer.borrow_mut().up(point, shift);
        match release {
            Some(Release::Pick(p, additive)) => input.pick(p, true, additive, alt),
            Some(Release::Vertex(index, point)) => {
                let mut state = input.state.borrow_mut();
                if let Err(e) = state.move_sketch_vertex_at(index, point) {
                    tracing::warn!(target: "cadio::viewport", error = %e, "sketch release failed");
                }
                state.end_sketch_vertex_drag();
                drop(state);
                changed.update(|n| *n = n.wrapping_add(1));
            }
            Some(Release::Box([x0, y0], [x1, y1], additive)) => command(
                &input.state,
                changed,
                "select.box",
                json!({"x0":x0,"y0":y0,"x1":x1,"y1":y1,"additive":additive}),
            ),
            None => {}
        }
    });
    let mouse_up_release = finish_release.clone();
    let mouse_up_drag = drag_active.clone();
    let gpu = gpu.on_mouse_up(move |e: &MouseEvent| {
        mouse_up_drag.set(false);
        mouse_up_release(
            [e.position.x.0, e.position.y.0],
            e.modifiers.shift,
            e.modifiers.alt,
        );
    });
    let press_up_state = state.clone();
    let gpu = gpu.on_press_up(move |e: &PressEvent| {
        // On macOS (`nsh-platform-macos`), dragging past `PRESS_SLOP` (10pt) cancels the
        // press and fires `on_press_up` mid-drag while the mouse button is still held.
        // Ignore `on_press_up` while a drag or gizmo interaction is active; `on_mouse_up`
        // handles the real button release.
        if drag_active.get()
            || press_up_state.borrow().viewport_gizmo_active()
            || press_up_state.borrow().gizmo().drag.is_some()
        {
            return;
        }
        finish_release(
            [e.position.x.0, e.position.y.0],
            e.modifiers.shift,
            e.modifiers.alt,
        );
    });
    let schedule_settle = {
        let frame = frame.clone();
        let settle_gen = wheel_settle_gen.clone();
        move || {
            frame.lock().unwrap_or_else(|e| e.into_inner()).interacting = true;
            let next_gen = settle_gen.get().wrapping_add(1);
            settle_gen.set(next_gen);
            let gen_ref = settle_gen.clone();
            let f = frame.clone();
            nsh_core::element::set_timeout(Duration::from_millis(180), move || {
                if gen_ref.get() == next_gen {
                    f.lock().unwrap_or_else(|e| e.into_inner()).interacting = false;
                    wake.update(|n| *n = n.wrapping_add(1));
                }
            });
        }
    };
    let wheel_settle = schedule_settle.clone();
    let gpu = gpu.on_wheel(move |e: &WheelEvent| {
        let lines = match e.delta {
            WheelDelta::Lines(p) => p.y,
            WheelDelta::Points(p) => p.y.0 / 40.,
        };
        if lines != 0. {
            wheel_settle();
            command(
                &wheel_state,
                camera_rev,
                "view.zoom",
                json!({"factor":(-lines*0.12).exp(),"x":e.position.x.0,"y":e.position.y.0}),
            );
        }
    });
    let gpu = gpu.on_pinch(move |e: &PinchEvent| {
        if e.delta.0 != 0.0 {
            schedule_settle();
            command(
                &pinch,
                camera_rev,
                "view.zoom",
                json!({"factor":1./(1.+e.delta.0).max(0.01),"x":e.position.x.0,"y":e.position.y.0}),
            );
        }
    });
    let gpu = gpu.on_native_event(move |e: &NativeEvent| events.result(e));
    let rt_caption_state = state.clone();
    let overlay_state = state.clone();
    let under_key_state = state.clone();
    let software_active = computed(move || fallback.get() && !ready.get());
    let under_key = computed(move || {
        changed.get();
        let size = bounds.get();
        let wb = under_key_state.borrow();
        (size, wb.dark, wb.session().view().grid(), wb.sketch_open())
    });
    let under = canvas(move || {
        let (size, is_dark, grid_enabled, sketch_open) = under_key.get();
        let t = crate::theme::tokens(is_dark);
        let mut paint = Painter::new();
        if grid_enabled {
            let spacing = 20.;
            paint = paint
                .begin_path()
                .stroke_color(color!(t, grid_major))
                .line_width(1.25);
            if sketch_open {
                paint = paint.stroke_color(color!(t, sketch_grid)).line_width(1.);
                let [cx, cy] = size.map(|span| (span * 0.5 + spacing * 0.5) % spacing);
                for i in 0..=(size[0].max(size[1]) / spacing) as usize {
                    let k = i as f32 * spacing;
                    paint = paint
                        .move_to(k + cx + 0.5, 0.)
                        .line_to(k + cx + 0.5, size[1])
                        .move_to(0., k + cy - 0.5)
                        .line_to(size[0], k + cy - 0.5);
                }
            } else {
                let [cx, cy] = size.map(|span| (span * 0.5) % spacing);
                for x in 0..=(size[0] / spacing) as usize {
                    for y in 0..=(size[1] / spacing) as usize {
                        let (u, v) = (cx + x as f32 * spacing, cy + y as f32 * spacing);
                        paint = paint.move_to(u - 0.75, v).line_to(u + 0.75, v);
                    }
                }
            }
            paint = paint.stroke();
        }
        paint
    })
    .absolute()
    .left(px(0.))
    .top(px(0.))
    .right(px(0.))
    .bottom(px(0.))
    .pointer_events(PointerEvents::None);
    let sw_state = state.clone();
    let software_src = computed(move || {
        if !software_active.get() {
            return ImageSrc::from("");
        }
        paint_revision.get();
        let size = bounds.get();
        let wb = sw_state.borrow();
        let Some(img) = software_viewport_image(&wb, size, wb.dark) else {
            return ImageSrc::from("");
        };
        if !traced_software.replace(true) && std::env::var_os("CADIO_TRACE_VIEW").is_some() {
            let _ = std::io::Write::write_fmt(
                &mut std::io::stderr(),
                format_args!("CADIO_VIEWPORT software {}x{}\n", size[0], size[1]),
            );
        }
        ImageSrc::rgba(img.width, img.height, img.rgba).size(Size::new(px(size[0]), px(size[1])))
    });
    let software_layer = image(move || software_src.get())
        .test_id("viewport:software")
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .object_fit(ResizeMode::Stretch)
        .pointer_events(PointerEvents::None)
        .style_when(
            move || !software_active.get() || software_src.get().is_empty(),
            |v| v.hidden(),
        );
    let marker_key_state = overlay_state.clone();
    let marker_key = computed(move || {
        let tick = changed.get();
        let wb = marker_key_state.borrow();
        let sw_active = software_active.get();
        let has_patch = wb.review().pending.is_some();
        let has_leader = direct_gizmo::has_active_leader(&wb);
        (
            (sw_active || has_patch || has_leader).then(|| (tick, camera_rev.get(), bounds.get())),
            sw_active,
            marquee.get(),
            wb.dark,
        )
    });
    let marker = canvas(move || {
        let (overlay_state_key, sw_active, marquee_rect, is_dark) = marker_key.get();
        let mut p = Painter::new();
        if let Some((_, _, [w, h])) = overlay_state_key {
            let wb = overlay_state.borrow();
            let t = crate::theme::tokens(is_dark);
            let vp = Viewport::new(w, h);
            if sw_active {
                p = super::gizmo::paint(p, &wb);
                p = joint_gizmo::paint_software(p, &wb);
                p = direct_gizmo::paint_software(p, &wb);
            }
            if let Some(patch) = wb.review().pending.as_ref() {
                p = p
                    .begin_path()
                    .line_dash(&[px(4.), px(3.)])
                    .stroke_color(color!(t, axis_x));
                for wire in &patch.removed_wireframes {
                    let mut start = true;
                    for v in wire {
                        if let Some(projected) = wb.session().view().camera().project(*v, vp) {
                            let a = projected.screen;
                            p = if start {
                                p.move_to(a.x, a.y)
                            } else {
                                p.line_to(a.x, a.y)
                            };
                            start = false;
                        } else {
                            start = true;
                        }
                    }
                }
                p = p.stroke().line_dash(&[]);
            }
            p = direct_gizmo::paint_all_leaders(p, &wb, vp, is_dark);
        }
        if let Some(([x, y], [u, v])) = marquee_rect {
            let t = crate::theme::tokens(is_dark);
            p.begin_path()
                .stroke_color(color!(t, accent))
                .move_to(x, y)
                .line_to(u, y)
                .line_to(u, v)
                .line_to(x, v)
                .close_path()
                .stroke()
        } else {
            p
        }
    })
    .test_id("viewport:overlay")
    .absolute()
    .left(px(0.))
    .top(px(0.))
    .right(px(0.))
    .bottom(px(0.))
    .pointer_events(PointerEvents::None);
    let joint_tag = joint_gizmo::tag_overlay(rt_caption_state.clone(), changed, camera_rev, bounds);
    let direct_tag =
        direct_gizmo::tag_overlay(rt_caption_state.clone(), changed, camera_rev, bounds);
    let surface_diag_hud = surface_diagnostics::overlay(rt_caption_state.clone(), changed);
    view()
        .flex_1()
        .relative()
        .overflow_hidden()
        .bg(move || color!(colors(), viewport))
        .child(under)
        .child(software_layer)
        .child(gpu)
        .child(marker)
        .child(joint_tag)
        .child(direct_tag)
        .child(surface_diag_hud)
        .child(
            view()
                .absolute()
                .left(px(6.))
                .bottom(px(6.))
                .pointer_events(PointerEvents::None)
                .child(
                    text(move || {
                        let is_ready = ready.get();
                        let is_fallback = fallback.get();
                        if is_ready {
                            changed.get();
                            let rt_on = rt_caption_state.borrow().session().view().render_mode()
                                == RenderMode::StudioRt;
                            viewport_status_caption(
                                true,
                                is_fallback,
                                caption.get(),
                                rt_on,
                                rt_spp.get(),
                            )
                        } else {
                            viewport_status_caption(false, is_fallback, caption.get(), false, None)
                        }
                    })
                    .text_size(px(colors().text_micro))
                    .text_color(move || color!(colors(), muted)),
                ),
        )
}

#[cfg(test)]
mod tests;
