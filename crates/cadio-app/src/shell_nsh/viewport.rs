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
use nsh_core::{PointerEvents, element::NativeEvent, prelude::*};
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
use diagnostics::{Diagnostics, FrameBudgetRecorder};

struct Geometry {
    key: u64,
    reference: bool,
    scene: Vec<SceneEntity>,
    ids: Vec<EntityId>,
    id_strings: Vec<String>,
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
    paint_revision: u64,
    epoch: u64,
    rt_scene_rev: u64,
    geometry: Arc<Geometry>,
    view: CameraView,
    highlights: Vec<gpu::Highlight>,
    gizmos: Vec<gpu::GizmoPrimitive>,
    display: DisplayStyle,
    render_mode: RenderMode,
    material: MaterialPreset,
    material_override: Option<String>,
    entity_materials: std::collections::BTreeMap<String, String>,
    pbr_packs: std::collections::BTreeMap<String, crate::session::LoadedPbrPack>,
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
                let scene = displayed_scene(wb).into_owned();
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
        highlights.truncate(gpu::MAX_HIGHLIGHTS);
        let gizmos = wb.gizmo_primitives(&geometry.scene);
        let material_override = v.material_override().map(str::to_owned);
        let entity_materials = session.entity_materials().clone();
        let pbr_packs = v.pbr_packs().clone();
        let unit_scale_mm = session.unit().millimetres_per_unit() as f32;
        let render_mode = v.render_mode();
        let rt_scene_rev = old.map_or(1, |s| {
            s.rt_scene_rev.wrapping_add(u64::from(
                !Arc::ptr_eq(&s.geometry, &geometry)
                    || s.display != v.display()
                    || s.material != v.material()
                    || s.material_override != material_override
                    || s.entity_materials != entity_materials
                    || s.pbr_packs != pbr_packs
                    || s.dark != dark,
            ))
        });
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
                    || s.entity_materials != entity_materials
                    || s.pbr_packs != pbr_packs
                    || s.unit_scale_mm.to_bits() != unit_scale_mm.to_bits(),
            ))
        });
        Self {
            paint_revision,
            gizmos,
            epoch,
            rt_scene_rev,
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
}

struct Mailbox {
    snapshot: Arc<Snapshot>,
    clicks: Vec<PickRequest>,
    hover: Option<PickRequest>,
    serial: u64,
    interacting: bool,
}

type SharedFrame = Arc<Mutex<Mailbox>>;

struct ModelRenderer {
    shared: SharedFrame,
    renderer: Option<gpu::Renderer>,
    path_tracer: Option<gpu::pathtrace::StudioPathTracer>,
    mesh: Option<(Arc<Geometry>, usize, usize, gpu::Mesh)>,
    last_paint: Option<(u64, u32, u32, u32)>,
    first: bool,
    frame_budget: FrameBudgetRecorder,
}

impl GpuRenderer for ModelRenderer {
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
            gpu::Renderer::on_device(frame.device(), frame.queue(), width, height)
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
            && !interacting
            && snapshot.display.paints_faces()
            && !snapshot.display.see_through();
        let mut presented_rt = false;
        if rt_eligible {
            let tracer = self.path_tracer.get_or_insert_with(|| {
                gpu::pathtrace::StudioPathTracer::on_device(
                    frame.device().clone(),
                    frame.queue().clone(),
                    width,
                    height,
                )
            });
            tracer.resize(width, height);
            let rt_style = crate::session::CaptureStyle {
                display: snapshot.display,
                material: snapshot.material,
                material_override: snapshot.material_override.clone(),
                entity_materials: snapshot.entity_materials.clone(),
                pbr_packs: snapshot.pbr_packs.clone(),
                unit_scale_mm: snapshot.unit_scale_mm,
                section_plane: snapshot.view.plane,
                ground_shadow: snapshot.view.plane == [0.; 4],
                dark_theme: Some(snapshot.dark),
                render_mode: RenderMode::StudioRt,
                spp: MAX_PROGRESSIVE_RT_SPP,
            };
            let bg_tok = crate::theme::tokens(snapshot.dark).viewport;
            let byte = |x: f32| (255. * x).round() as u8;
            let bg = [byte(bg_tok.r), byte(bg_tok.g), byte(bg_tok.b)];
            tracer.update_scene(
                &geometry.scene,
                camera,
                vp,
                &rt_style,
                snapshot.rt_scene_rev,
            );
            if self.last_paint == Some(paint_key) && tracer.sample_count() >= MAX_PROGRESSIVE_RT_SPP
            {
                tracer.encode_present(frame.encoder(), &target, format);
                presented_rt = true;
            } else if let gpu::pathtrace::ProgressiveStep::Accumulated { sample_count } =
                tracer.encode_progressive_step(frame.encoder(), camera, bg, &rt_style, false)
            {
                tracer.encode_present(frame.encoder(), &target, format);
                self.last_paint = Some(paint_key);
                presented_rt = true;
                frame.emit(
                    "rt_progress",
                    json!({"spp": sample_count, "target": MAX_PROGRESSIVE_RT_SPP}),
                );
            }
        } else if let Some(tracer) = self.path_tracer.as_mut() {
            tracer.reset_accumulation();
        }
        if !presented_rt {
            if self.last_paint == Some(paint_key)
                && self
                    .mesh
                    .as_ref()
                    .is_some_and(|(g, _, _, _)| Arc::ptr_eq(g, geometry))
            {
                renderer.encode_present(&target, format, frame.encoder());
            } else {
                let density = gpu::Renderer::density(&geometry.scene, camera, vp);
                let edges = gpu::Renderer::edge_density(&geometry.scene, camera, vp);
                if self.mesh.as_ref().is_none_or(|(g, d, e, _)| {
                    !Arc::ptr_eq(g, geometry) || *d != density || *e != edges
                }) {
                    self.mesh = Some((
                        geometry.clone(),
                        density,
                        edges,
                        renderer.upload_studio(&geometry.scene, camera, vp, geometry.reference),
                    ));
                }
                let Some((_, _, _, mesh)) = self.mesh.as_ref() else {
                    return;
                };
                let style = snapshot.display;
                renderer.set_line_scale(frame.scale());
                renderer.set_camera(camera);
                renderer.sync_pbr_packs(&snapshot.pbr_packs, snapshot.unit_scale_mm);
                renderer.set_material(
                    gpu::MaterialPreset::parse(snapshot.material.label()).unwrap_or_default(),
                );
                if let Some(ref custom) = snapshot.material_override {
                    renderer.set_material_by_name(custom);
                }
                renderer.apply_entity_materials(&geometry.scene, &snapshot.entity_materials);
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
                renderer.set_ground_shadow(
                    style.paints_faces() && !style.see_through() && snapshot.view.plane == [0.; 4],
                );
                renderer.set_highlights(&snapshot.highlights);
                renderer.set_gizmos(&snapshot.gizmos);
                renderer.encode_display(mesh, matrix, &target, format, frame.encoder());
                self.last_paint = Some(paint_key);
            }
        }
        if !requests.is_empty()
            && self
                .mesh
                .as_ref()
                .is_none_or(|(g, _, _, _)| !Arc::ptr_eq(g, geometry))
        {
            let density = gpu::Renderer::density(&geometry.scene, camera, vp);
            let edges = gpu::Renderer::edge_density(&geometry.scene, camera, vp);
            self.mesh = Some((
                geometry.clone(),
                density,
                edges,
                renderer.upload_studio(&geometry.scene, camera, vp, geometry.reference),
            ));
        }
        let Some((_, _, _, mesh)) = self.mesh.as_ref() else {
            return;
        };
        if self.first {
            frame.emit("ready", json!({"width":width,"height":height,"entities":geometry.ids.len(),"format":format!("{format:?}")}));
            self.first = false;
        }
        for request in requests.into_iter().filter(|r| r.epoch == snapshot.epoch) {
            let pixel = pick_pixel(request.point, snapshot.view.bounds, [width, height]);
            let hit = pixel
                .filter(|_| snapshot.view.filter.allows(PickKind::Face))
                .and_then(|[x, y]| renderer.pick(mesh, matrix, x, y))
                .and_then(|(i, f)| geometry.ids.get(i as usize).map(|id| (id.to_string(), f)));
            frame.emit("pick", json!({"request":request,"hit":hit}));
        }
    }
}

fn command(state: &Shared, changed: Signal<u64>, id: &str, params: Value) {
    if let Err(e) = state.borrow_mut().call(id, params) {
        eprintln!("{id}: {e}");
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
    rt_spp: Signal<Option<(u32, u32)>>,
}

impl Interaction {
    fn pick(&self, point: [f32; 2], click: bool, shift: bool) {
        if self.state.borrow().previewed_task().is_some() {
            return;
        }
        if self.state.borrow().sketch_open() {
            command(
                &self.state,
                self.changed,
                if click { "sketch.add" } else { "sketch.hover" },
                json!({"x":point[0],"y":point[1],"shift":shift}),
            );
            return;
        }
        if !self.ready.get_untracked() {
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
                additive: shift,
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
                eprintln!("CADIO_VIEWPORT native-gpu {}", event.data);
            }
            self.ready.set(true);
            return;
        }
        if event.name.as_ref() == "rt_progress" {
            let spp = event.data["spp"].as_u64().unwrap_or(0) as u32;
            let target = event.data["target"]
                .as_u64()
                .unwrap_or(u64::from(MAX_PROGRESSIVE_RT_SPP)) as u32;
            self.rt_spp.set(Some((spp, target)));
            if spp < target {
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
        let view = {
            let m = self.frame.lock().unwrap_or_else(|e| e.into_inner());
            if m.snapshot.epoch != request.epoch || (!request.click && request.serial != m.serial) {
                return;
            }
            m.snapshot.view.clone()
        };
        let [x, y] = request.point;
        let wb = self.state.borrow();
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
        let hit = serde_json::from_value::<Option<(String, u32)>>(event.data["hit"].clone())
            .unwrap_or_default();
        let edge = view.filter.allows(PickKind::Edge)
            && s.pick_at(x, y).is_some_and(|p| p.kind == PickKind::Edge);
        if request.click && std::env::var_os("CADIO_TRACE_VIEW").is_some() {
            eprintln!("CADIO_VIEWPORT id-pick {:?} edge={edge}", hit);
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
                        json!({ "entity":entity,"index":index,"additive":request.additive }),
                    )
                } else {
                    ("select.hover_face", json!({"entity":entity,"index":index}))
                };
                command(&self.state, self.changed, id, params);
            }
            None if !edge => command(
                &self.state,
                self.changed,
                if request.click {
                    "select.entity"
                } else {
                    "select.hover_entity"
                },
                json!({"entity":null,"additive":request.additive}),
            ),
            _ if request.click => command(
                &self.state,
                self.changed,
                "select.at",
                json!({"x":x,"y":y,"additive":request.additive}),
            ),
            _ => command(
                &self.state,
                self.changed,
                "select.hover",
                json!({"x":x,"y":y}),
            ),
        }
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
    let traced_software = std::cell::Cell::new(false);
    nsh_core::element::set_timeout(Duration::from_secs(3), move || {
        if !ready.get_untracked() {
            fallback.set(true);
        }
    });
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
        move || ModelRenderer {
            shared: frame.clone(),
            renderer: None,
            path_tracer: None,
            mesh: None,
            last_paint: None,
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
        let (sketch_open, box_mode, preview) = {
            let state = press_state.borrow();
            (
                state.sketch_open(),
                state.panels().marquee,
                state.previewed_task().is_some(),
            )
        };
        if sketch_open {
            surface.focus();
        }
        let vertex = press_state.borrow().sketch_vertex_at(point);
        if !box_mode && vertex.is_none() && press_state.borrow_mut().begin_ring_at(point) {
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        let marquee =
            (!preview && !sketch_open && (box_mode || e.modifiers.shift || e.modifiers.alt))
                .then_some(e.modifiers.shift);
        down.borrow_mut().down(point, marquee, vertex);
    });
    let gpu = gpu.on_mouse_move(move |e: &MouseEvent| {
        let p = [e.position.x.0, e.position.y.0];
        if move_input.state.borrow().gizmo().drag.is_some() {
            if let Err(e) = move_input
                .state
                .borrow_mut()
                .move_gizmo(cadio_viewer::Point2::new(p[0], p[1]), e.modifiers.shift)
            {
                eprintln!("gizmo drag: {e}");
            }
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        let button = match e.pressed_button {
            Some(MouseButton::Left) => Some(Button::Left),
            Some(MouseButton::Middle) => Some(Button::Middle),
            _ => None,
        };
        let motion = move_pointer.borrow_mut().moved(p, button);
        match motion {
            Some(Motion::Vertex(index, point)) => {
                if let Err(e) = move_input
                    .state
                    .borrow_mut()
                    .move_sketch_vertex_at(index, point)
                {
                    eprintln!("sketch drag: {e}");
                }
                changed.update(|n| *n = n.wrapping_add(1));
            }
            Some(Motion::Pan([dx, dy])) => {
                move_input
                    .frame
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .interacting = true;
                command(
                    &move_input.state,
                    camera_rev,
                    "view.pan",
                    json!({"dx":dx,"dy":dy}),
                );
            }
            Some(Motion::Orbit([dx, dy])) => {
                move_input
                    .frame
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .interacting = true;
                command(
                    &move_input.state,
                    camera_rev,
                    "view.orbit",
                    json!({"yaw":-dx*0.01,"pitch":-dy*0.01}),
                );
            }
            Some(Motion::Marquee(start, end)) => marquee.set(Some((start, end))),
            None if e.pressed_button.is_none() => move_input.pick(p, false, e.modifiers.shift),
            _ => {}
        }
    });
    let gpu = gpu.on_mouse_leave(move |_: &MouseEvent| {
        leave.state.borrow_mut().end_sketch_vertex_drag();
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
    let gpu = gpu.on_press_up(move |e: &PressEvent| {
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
        if input.state.borrow().gizmo().drag.is_some() {
            if let Err(e) = input.state.borrow_mut().end_gizmo() {
                eprintln!("gizmo release: {e}");
            }
            changed.update(|n| *n = n.wrapping_add(1));
            return;
        }
        let release = up_pointer
            .borrow_mut()
            .up([e.position.x.0, e.position.y.0], e.modifiers.shift);
        match release {
            Some(Release::Pick(p, additive)) => input.pick(p, true, additive),
            Some(Release::Vertex(index, point)) => {
                let mut state = input.state.borrow_mut();
                if let Err(e) = state.move_sketch_vertex_at(index, point) {
                    eprintln!("sketch release: {e}");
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
    let schedule_settle = {
        let frame = frame.clone();
        let state = state.clone();
        let settle_gen = wheel_settle_gen.clone();
        move || {
            frame.lock().unwrap_or_else(|e| e.into_inner()).interacting = true;
            let next_gen = settle_gen.get().wrapping_add(1);
            settle_gen.set(next_gen);
            let gen_ref = settle_gen.clone();
            let f = frame.clone();
            let s = state.clone();
            nsh_core::element::set_timeout(Duration::from_millis(180), move || {
                if gen_ref.get() == next_gen {
                    f.lock().unwrap_or_else(|e| e.into_inner()).interacting = false;
                    if s.borrow().session().view().render_mode() == RenderMode::StudioRt {
                        wake.update(|n| *n = n.wrapping_add(1));
                    }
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
    let under_key = computed(move || {
        let tick = changed.get();
        let size = bounds.get();
        let software_active = fallback.get() && !ready.get();
        let wb = under_key_state.borrow();
        (
            size,
            wb.dark,
            wb.session().view().grid(),
            wb.sketch_open(),
            software_active.then(|| (tick, camera_rev.get())),
        )
    });
    let under = canvas(move || {
        let (size, is_dark, grid_enabled, sketch_open, software_tick) = under_key.get();
        let t = crate::theme::tokens(is_dark);
        let vp = Viewport::new(size[0], size[1]);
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
        if software_tick.is_some() {
            let wb = state.borrow();
            paint = software_model(paint, &wb, vp, is_dark);
            paint = super::gizmo::paint(paint, &wb);
            if size[0] > 0.
                && size[1] > 0.
                && !traced_software.replace(true)
                && std::env::var_os("CADIO_TRACE_VIEW").is_some()
            {
                eprintln!("CADIO_VIEWPORT software {}x{}", size[0], size[1]);
            }
        }
        paint
    })
    .absolute()
    .left(px(0.))
    .top(px(0.))
    .right(px(0.))
    .bottom(px(0.))
    .pointer_events(PointerEvents::None);
    let marker_key_state = overlay_state.clone();
    let marker_key = computed(move || {
        let tick = changed.get();
        let wb = marker_key_state.borrow();
        let has_patch = wb.review().pending.is_some();
        (
            has_patch.then(|| (tick, camera_rev.get(), bounds.get())),
            marquee.get(),
            wb.dark,
        )
    });
    let marker = canvas(move || {
        let (patch_state, marquee_rect, is_dark) = marker_key.get();
        let mut p = Painter::new();
        if let Some((_, _, [w, h])) = patch_state {
            let wb = overlay_state.borrow();
            if let Some(patch) = wb.review().pending.as_ref() {
                let t = crate::theme::tokens(is_dark);
                p = p
                    .begin_path()
                    .line_dash(&[px(4.), px(3.)])
                    .stroke_color(color!(t, axis_x));
                for wire in &patch.removed_wireframes {
                    let mut start = true;
                    for v in wire {
                        if let Some(projected) = wb
                            .session()
                            .view()
                            .camera()
                            .project(*v, Viewport::new(w, h))
                        {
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
    .absolute()
    .left(px(0.))
    .top(px(0.))
    .right(px(0.))
    .bottom(px(0.))
    .pointer_events(PointerEvents::None);
    view()
        .flex_1()
        .relative()
        .overflow_hidden()
        .bg(move || color!(colors(), viewport))
        .child(under)
        .child(gpu)
        .child(marker)
        .child(
            view()
                .absolute()
                .left(px(6.))
                .bottom(px(6.))
                .pointer_events(PointerEvents::None)
                .child(
                    text(move || {
                        if ready.get() {
                            changed.get();
                            let base = caption.get();
                            let rt_on = rt_caption_state.borrow().session().view().render_mode()
                                == RenderMode::StudioRt;
                            if rt_on {
                                let rt_label = match rt_spp.get() {
                                    Some((spp, target)) if spp >= target => {
                                        format!("Studio RT · {spp} spp")
                                    }
                                    Some((spp, target)) => {
                                        format!("Studio RT · {spp}/{target} spp")
                                    }
                                    None => "Studio RT".into(),
                                };
                                if base.is_empty() {
                                    rt_label
                                } else {
                                    format!("{base} · {rt_label}")
                                }
                            } else {
                                base
                            }
                        } else if fallback.get() {
                            format!("{} · Software", caption.get())
                        } else {
                            "Starting graphics…".into()
                        }
                    })
                    .text_size(px(colors().text_micro))
                    .text_color(move || color!(colors(), muted)),
                ),
        )
}

fn geometry_caption(session: &crate::session::Session) -> String {
    if let Some(pending) = session.pending() {
        return match pending.error.as_deref() {
            Some(error) => format!("cannot build: {error}"),
            None => {
                let size = pending.size();
                format!("preview · {size:.2} · not in the document yet")
            }
        };
    }
    let count = session.features().len();
    if count == 0 {
        return "empty document · nothing built yet".into();
    }
    let bodies = if count == 1 { "body" } else { "bodies" };
    match session.source() {
        Source::Empty => format!("no geometry yet · {count} {bodies}"),
        Source::Kernel => String::new(),
        Source::Fixture => format!("fixture geometry · {count} {bodies} · not a modelled solid"),
        Source::Mixed => format!("kernel + fixture · {count} {bodies}"),
    }
}

fn source_tint(
    wb: &Workbench,
    id: &str,
    t: &crate::theme::Tokens,
) -> Option<(nsh_core::Rgba, f32)> {
    let (affected, refused) = wb.source_tints();
    if affected.iter().any(|entity| entity == id) {
        Some((
            if refused {
                color!(t, axis_x)
            } else {
                color!(t, ok)
            },
            0.38,
        ))
    } else if wb.source_hover_ids().iter().any(|entity| entity == id) {
        Some((color!(t, accent), 0.32))
    } else {
        None
    }
}

fn patch_tint(
    patch: &crate::review::PendingPatchReview,
    id: &str,
    t: &crate::theme::Tokens,
) -> Option<(nsh_core::Rgba, f32)> {
    if id.starts_with(crate::review::PATCH_ADDED_PREFIX) {
        Some((color!(t, ok), 0.34))
    } else if id.starts_with(crate::review::PATCH_MODIFIED_PREFIX) {
        Some((color!(t, warning), 0.34))
    } else if patch.removed_ids.iter().any(|removed| removed == id) {
        Some((color!(t, axis_x), 0.28))
    } else {
        None
    }
}

/// Both presenters must display the same non-mutating preview.
pub(super) fn displayed_scene(wb: &Workbench) -> Cow<'_, [SceneEntity]> {
    if let Some(p) = &wb.review().rollback_preview {
        return Cow::Borrowed(&p.scene);
    }
    let mut scene = wb
        .source_preview_scene()
        .or_else(|| wb.gizmo_preview_scene())
        .or_else(|| wb.task_preview_scene())
        .or_else(|| wb.sweep_scene())
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(wb.session().scene()));
    if let Some(patch) = &wb.review().pending {
        patch.project(scene.to_mut());
    }
    scene
}

fn software_model(mut paint: Painter, wb: &Workbench, vp: Viewport, dark: bool) -> Painter {
    let v = wb.session().view();
    let style = v.display();
    let patch = wb.review().pending.as_ref();
    let scene = displayed_scene(wb);
    let diagnostics = Diagnostics::read(
        wb,
        scene
            .iter()
            .filter(|e| gpu::drawn(e))
            .map(|e| Cow::Owned(e.id.to_string())),
    );
    let frame = if style.paints_faces() {
        cadio_viewer::Frame::build(&scene, v.camera(), vp)
    } else {
        cadio_viewer::Frame::wireframe(&scene, v.camera(), vp)
    };
    let Some(frame) = frame else {
        return paint;
    };
    let t = crate::theme::tokens(dark);
    for mut item in frame.items {
        let id = item.entity.to_string();
        let diff = source_tint(wb, &id, &t)
            .or_else(|| patch.and_then(|p| patch_tint(p, &id, &t)))
            .map(|(c, _)| c);
        let tint = |kind, index| {
            let matches = |p: &cadio_viewer::Pick| {
                wb.previewed_task().is_none()
                    && p.entity == item.entity
                    && (p.kind == PickKind::Entity || (p.kind == kind && p.index == index))
            };
            if let Some((c, _)) = diagnostics.tint(&id, &t) {
                Some(c)
            } else if v.selection().picks().iter().any(matches)
                || wb
                    .review()
                    .rollback_preview
                    .as_ref()
                    .and_then(|p| p.bore)
                    .is_some_and(|b| kind == PickKind::Face && index == b.face)
            {
                Some(color!(t, accent))
            } else if v.selection().preselect().is_some_and(matches) {
                Some(color!(t, accent_ink))
            } else {
                diff
            }
        };
        if style.paints_faces() {
            item.faces.sort_by(|a, b| b.depth.total_cmp(&a.depth));
            // A planar model face can contain hundreds of adjacent polygons. A
            // separate antialiased fill on each leaves dark internal seams. Fill
            // consecutive pieces of the same face and shade as one compound path;
            // boundaries of holes remain boundaries and painter order is preserved.
            for group in item.faces.chunk_by(|a, b| {
                a.face_index == b.face_index && (a.shade * 255.).round() == (b.shade * 255.).round()
            }) {
                let first = &group[0];
                let base = tint(PickKind::Face, first.face_index).unwrap_or(color!(t, body_face));
                let color = nsh_core::Rgba {
                    r: base.r * first.shade,
                    g: base.g * first.shade,
                    b: base.b * first.shade,
                    a: if style.see_through() { 0.36 } else { base.a },
                };
                paint = paint.begin_path().fill_color(color);
                for face in group {
                    if let Some((a, rest)) = face.points.split_first() {
                        paint = paint.move_to(a.x, a.y);
                        for p in rest {
                            paint = paint.line_to(p.x, p.y);
                        }
                        paint = paint.close_path();
                    }
                }
                paint = paint.fill();
            }
        }
        if style.paints_edges() {
            for edge in item.edges {
                let ink =
                    tint(PickKind::Edge, edge.edge_index).unwrap_or(if style.paints_faces() {
                        color!(t, body_edge)
                    } else {
                        color!(t, ink)
                    });
                paint = paint.begin_path().stroke_color(ink);
                if let Some((a, rest)) = edge.points.split_first() {
                    paint = paint.move_to(a.x, a.y);
                    for p in rest {
                        paint = paint.line_to(p.x, p.y);
                    }
                    paint = paint.stroke();
                }
            }
        }
    }
    paint
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_nsh::state::Workbench;

    #[test]
    fn dragging_a_slot_dimension_displays_the_drag_geometry_over_the_task_preview() {
        let mut wb = Workbench::new();
        wb.resize_viewport(800., 600.);
        let camera = wb.session_mut().view_mut().camera_mut();
        *camera = CameraState::new(cadio_viewer::Vec3::ZERO, 50.);
        camera.set_named_view(cadio_viewer::NamedView::Iso);
        wb.call(
            "ui.task",
            json!({"command":"doc.create_slot","params":{"length":15.,"width":4.,"height":3.}}),
        )
        .unwrap();
        assert!(wb.task_preview_scene().is_some());
        let handle = wb
            .projected_gizmos()
            .into_iter()
            .find(|p| p.handle.name == "gizmo:length")
            .unwrap();
        wb.begin_gizmo(&handle.handle.name, handle.tip).unwrap();
        let point = cadio_viewer::Point2::new(
            handle.tip.x + handle.screen_dir.x * 36.,
            handle.tip.y + handle.screen_dir.y * 36.,
        );
        wb.move_gizmo(point, false).unwrap();

        let drag = wb.gizmo().drag.as_ref().unwrap();
        assert_ne!(drag.current_value, drag.start_value);
        assert!(std::ptr::eq(
            displayed_scene(&wb).as_ref(),
            wb.gizmo_preview_scene().unwrap()
        ));
        assert_eq!(wb.session().undo_depth(), 0);
        assert!(wb.session().features().is_empty());

        wb.call("doc.create_body", json!({})).unwrap();
        assert!(wb.gizmo_preview_scene().is_none());
        assert_eq!(displayed_scene(&wb).len(), 2);
    }

    #[test]
    fn only_geometry_changes_replace_the_scene_and_only_view_changes_invalidate_picks() {
        let mut wb = Workbench::new();
        wb.call(
            "doc.create_body",
            json!({"width":12.,"height":10.,"above":2.,"below":1.}),
        )
        .unwrap();
        let size = [800., 600.];
        let first = Snapshot::new(&wb, size, None);
        assert_eq!(first.geometry.ids.len(), 1);
        wb.call("ui.toggle_agent", json!({})).unwrap();
        let same_model = Snapshot::new(&wb, size, Some(&first));
        assert_eq!(
            same_model.paint_revision, first.paint_revision,
            "opening a panel must not schedule a GPU model frame"
        );
        wb.call("select.face", json!({"entity":"f1","index":0}))
            .unwrap();
        let selected = Snapshot::new(&wb, size, Some(&first));
        assert!(Arc::ptr_eq(&first.geometry, &selected.geometry));
        assert_eq!(first.epoch, selected.epoch);
        assert!(!selected.highlights.is_empty());
        wb.call("view.render_mode", json!({"mode":"rt"})).unwrap();
        let rt_snap = Snapshot::new(&wb, size, Some(&selected));
        assert_eq!(rt_snap.render_mode, RenderMode::StudioRt);
        assert_ne!(rt_snap.paint_revision, selected.paint_revision);
        assert!(Arc::ptr_eq(&selected.geometry, &rt_snap.geometry));
        wb.call("view.orbit", json!({"yaw":0.1,"pitch":0.2}))
            .unwrap();
        let orbited = Snapshot::new(&wb, size, Some(&selected));
        assert!(Arc::ptr_eq(&selected.geometry, &orbited.geometry));
        assert_ne!(orbited.epoch, selected.epoch);
        wb.call("doc.undo", json!({})).unwrap();
        let undone = Snapshot::new(&wb, size, Some(&orbited));
        assert!(undone.geometry.ids.is_empty());
        assert!(!Arc::ptr_eq(&undone.geometry, &orbited.geometry));
        assert_ne!(undone.epoch, orbited.epoch);
    }
}
