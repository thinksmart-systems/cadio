//! Viewport Pin-to-Agent spatial annotation state, Rust DSL `SourceLocation` / `AstBindingMap`
//! joining, and GPU ID-buffer pick resolution.

use serde_json::json;

use super::Workbench;
use crate::agent::{PinAnnotation, PinRefusal, PinSourceLocation, PinTarget};
use crate::session::Session;

const MAX_PIN_ANNOTATIONS: usize = 64;

#[derive(Default)]
pub(super) struct PinState {
    pub active_target: Option<PinTarget>,
    pub annotations: Vec<PinAnnotation>,
    pub last_refusal: Option<PinRefusal>,
    headless_picker: Option<crate::gpu::ScenePicker>,
}

fn ownership_line(ownership: &cadio_design::AstOwnership) -> usize {
    match ownership {
        cadio_design::AstOwnership::DirectLiteral { line, .. }
        | cadio_design::AstOwnership::FormulaLocked { line, .. } => *line,
        cadio_design::AstOwnership::SingleVar { def_line, .. } => *def_line,
        cadio_design::AstOwnership::LoopLocked { loop_line, .. } => *loop_line,
    }
}

fn find_program_record_index(program: &[cadio_model::Record], entity_id: &str) -> Option<usize> {
    program
        .iter()
        .rposition(|record| record.id == entity_id)
        .or_else(|| {
            program.iter().rposition(|record| {
                record
                    .resolved
                    .get("created")
                    .is_some_and(|ids| ids.iter().any(|id| id == entity_id))
            })
        })
        .or_else(|| {
            program.iter().rposition(|record| {
                record
                    .resolved
                    .get("target")
                    .is_some_and(|ids| ids.iter().any(|id| id == entity_id))
            })
        })
}

fn record_line(session: &Session, record_index: usize) -> Option<(Option<String>, u32)> {
    let record = session.program().get(record_index)?;
    if let Some(at) = record.at.as_ref()
        && at.line > 0
    {
        let explicit_file = (at.file != "src/lib.rs").then(|| at.file.clone());
        return Some((explicit_file, at.line));
    }
    let line = session.ast_bindings().and_then(|map| {
        map.for_record(record_index)
            .into_iter()
            .map(|(_, own)| ownership_line(own))
            .filter(|&l| l > 0)
            .min()
    })?;
    u32::try_from(line).ok().map(|l| (None, l))
}

/// Resolve the owning Rust design source file and 1-based line number for `entity_id`
/// (including placed assembly occurrences) via `Project::source_of`, `Record::at`, and
/// `AstBindingMap`. Never fabricates an unrelated parameter line when unmapped.
pub(in crate::shell_nsh) fn resolve_source_location_for_entity(
    session: &Session,
    entity_id: &str,
) -> Option<PinSourceLocation> {
    if let Some(project) = session.design()
        && let Some(raw) = project.source_of(entity_id)
        && let Some(parsed) = cadio_model::SourceLocation::parse(&raw)
    {
        return Some(PinSourceLocation::from(&parsed));
    }
    session.authored_rust_source()?;
    let default_file =
        super::super::focus::source_sync_label(session).unwrap_or_else(|| "design.rs".to_owned());
    let program = session.program();
    let direct = find_program_record_index(program, entity_id)
        .and_then(|record_index| record_line(session, record_index));
    let resolved = direct.or_else(|| {
        let feature = session
            .computed_features()
            .iter()
            .find(|f| f.id == entity_id)
            .or_else(|| session.document_feature(entity_id))?;
        let def_id = feature.occurrence().map(|occ| occ.definition)?;
        let def_index = find_program_record_index(program, &def_id)?;
        record_line(session, def_index)
    })?;
    let file = resolved.0.unwrap_or(default_file);
    Some(PinSourceLocation::new(file, resolved.1))
}

/// Build a structured [`PinTarget`] joining GPU-picked `(entity_id, face_id)` with B-Rep face
/// identity, placed occurrence definition, and Rust DSL source location.
pub(in crate::shell_nsh) fn resolve_pin_target(
    session: &Session,
    entity_id: &str,
    face_id: u32,
) -> PinTarget {
    let feature = session
        .computed_features()
        .iter()
        .find(|f| f.id == entity_id)
        .or_else(|| session.document_feature(entity_id));
    let placed =
        feature.and_then(|f| crate::session::links::placed_body(session, f, |feat| feat.placement));
    let occurrence_definition = feature.filter(|f| f.occurrence().is_some()).and_then(|f| {
        placed
            .as_ref()
            .map(|p| p.definition.to_owned())
            .or_else(|| f.occurrence().map(|occ| occ.definition))
    });
    let topology_face_id = placed
        .as_ref()
        .map(|p| p.body)
        .or_else(|| feature.and_then(|f| f.body.as_ref()))
        .and_then(|body| {
            body.shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .nth(face_id as usize)
                .map(|face| face.id.value())
        });
    let source_location = resolve_source_location_for_entity(session, entity_id);
    PinTarget {
        entity_id: entity_id.to_owned(),
        face_id,
        topology_face_id,
        occurrence_definition,
        source_location,
    }
}

fn round_point(point: [f32; 2]) -> [i32; 2] {
    [point[0].round() as i32, point[1].round() as i32]
}

impl Workbench {
    /// Whether interactive viewport Pin-to-Agent annotation mode is active on the current tab.
    pub fn pin_mode(&self) -> bool {
        self.tabs[self.active].panels.pin_mode
    }

    /// Enable or disable interactive viewport Pin-to-Agent annotation mode.
    pub fn set_pin_mode(&mut self, active: bool) {
        self.start = false;
        let tab = &mut self.tabs[self.active];
        tab.panels.pin_mode = active;
        if active {
            tab.panels.marquee = false;
            tab.pin.last_refusal = None;
            self.focus_create = false;
            self.status = "Pin mode: click any 3D face to attach an Agent annotation".to_owned();
        } else {
            tab.pin.last_refusal = None;
        }
    }

    /// Toggle viewport Pin-to-Agent annotation mode.
    pub fn toggle_pin_mode(&mut self) {
        let next = !self.pin_mode();
        self.set_pin_mode(next);
    }

    /// Active GPU-picked topology face target awaiting a user comment, when present.
    pub fn active_pin_target(&self) -> Option<&PinTarget> {
        self.tabs[self.active].pin.active_target.as_ref()
    }

    /// Clear the active pending pin target and any pin refusal card without mutating the document.
    pub fn clear_active_pin(&mut self) {
        let tab = &mut self.tabs[self.active];
        tab.pin.active_target = None;
        tab.pin.last_refusal = None;
        if tab
            .refusal
            .as_ref()
            .is_some_and(|card| card.command == "ui.pin_annotation")
        {
            tab.refusal = None;
        }
    }

    /// Structured spatial pin annotations dispatched to the Agent channel on the active tab.
    pub fn pin_annotations(&self) -> &[PinAnnotation] {
        &self.tabs[self.active].pin.annotations
    }

    /// Most recent typed refusal produced by a viewport Pin action, if any.
    pub fn last_pin_refusal(&self) -> Option<&PinRefusal> {
        self.tabs[self.active].pin.last_refusal.as_ref()
    }

    /// How many GPU ID-buffer passes the headless Pin picker has executed on the active tab.
    pub fn gpu_pin_pick_passes(&self) -> u64 {
        self.tabs[self.active]
            .pin
            .headless_picker
            .as_ref()
            .map_or(0, crate::gpu::ScenePicker::pick_passes)
    }

    fn record_pin_refusal(&mut self, point: Option<[f32; 2]>, refusal: PinRefusal) -> PinRefusal {
        let params = match point {
            Some([x, y]) => json!({ "x": x, "y": y, "kind": refusal.kind() }),
            None => json!({ "kind": refusal.kind() }),
        };
        let message = refusal.to_string();
        self.tabs[self.active].pin.active_target = None;
        self.tabs[self.active].pin.last_refusal = Some(refusal.clone());
        self.record_refusal("ui.pin_annotation", &params, &message);
        self.workspace.agent_bar_expanded = true;
        self.status = message;
        refusal
    }

    /// Record a typed refusal produced before GPU hit resolution on the live compositor path
    /// (for example, Wireframe mode where face picking is disabled, or out-of-bounds clicks),
    /// matching [`Workbench::pin_at_viewport`].
    pub(in crate::shell_nsh) fn refuse_pin_at(
        &mut self,
        point: [f32; 2],
        refusal: PinRefusal,
    ) -> PinRefusal {
        self.record_pin_refusal(Some(point), refusal)
    }

    /// Apply a GPU ID-buffer pick outcome from either the live compositor thread or the headless
    /// GPU `ScenePicker`. Clicking empty background refuses cleanly without fabricating a target.
    pub fn apply_gpu_pin_result(
        &mut self,
        point: [f32; 2],
        hit: Option<(String, u32)>,
    ) -> Result<PinTarget, PinRefusal> {
        let Some((entity_id, face_id)) = hit else {
            return Err(self.record_pin_refusal(
                Some(point),
                PinRefusal::EmptyBackground {
                    point: round_point(point),
                },
            ));
        };
        let target = resolve_pin_target(self.session(), &entity_id, face_id);
        {
            let session = self.session_mut();
            session.select_face(&entity_id, face_id as usize);
            session.view_mut().selection_mut().click(false);
        }
        let tab = &mut self.tabs[self.active];
        tab.pin.active_target = Some(target.clone());
        tab.pin.last_refusal = None;
        if tab
            .refusal
            .as_ref()
            .is_some_and(|card| card.command == "ui.pin_annotation")
        {
            tab.refusal = None;
        }
        self.workspace.agent_bar_expanded = true;
        self.workspace.agent_bar_refine = false;
        self.status = format!("Pinned {}", target.display_badge());
        Ok(target)
    }

    /// Resolve a viewport Pin click at logical coordinates `point` strictly through the GPU
    /// `R32Uint` ID-buffer pass (zero CPU `pick_at` fallback).
    pub fn pin_at_viewport(&mut self, point: [f32; 2]) -> Result<PinTarget, PinRefusal> {
        let viewport = self.session().view().viewport();
        if !viewport.width.is_finite()
            || !viewport.height.is_finite()
            || viewport.width <= 0.0
            || viewport.height <= 0.0
            || !(0.0..viewport.width).contains(&point[0])
            || !(0.0..viewport.height).contains(&point[1])
        {
            return Err(self.record_pin_refusal(
                Some(point),
                PinRefusal::OutOfViewportBounds {
                    point: round_point(point),
                },
            ));
        }
        if !self
            .session()
            .view()
            .selection()
            .filter()
            .allows(cadio_viewer::PickKind::Face)
        {
            return Err(self.record_pin_refusal(Some(point), PinRefusal::FacePickingDisabled));
        }
        let scene = super::super::viewport::displayed_scene_shared(self);
        let camera = *self.session().view().camera();
        let section_plane = self.session().view().section().clip_plane_equation();
        let reference = self.motor_visible();
        let width = viewport.width.round().max(1.0) as u32;
        let height = viewport.height.round().max(1.0) as u32;
        let tab = &mut self.tabs[self.active];
        if tab.pin.headless_picker.is_none() {
            tab.pin.headless_picker = crate::gpu::ScenePicker::new(width, height);
        }
        let Some(picker) = tab.pin.headless_picker.as_mut() else {
            return Err(self.record_pin_refusal(Some(point), PinRefusal::GpuPickerUnavailable));
        };
        let hit = picker
            .pick_shared(&scene, &camera, viewport, section_plane, reference, point)
            .map(|h| (h.entity_id.to_string(), h.face_index));
        self.apply_gpu_pin_result(point, hit)
    }

    /// Bind `comment` to the active GPU-picked [`PinTarget`] and deliver the structured
    /// [`PinAnnotation`] payload to both the Agent Bar and the observable Agent channel.
    pub fn submit_pin_annotation(&mut self, comment: &str) -> Result<PinAnnotation, PinRefusal> {
        let trimmed = comment.trim();
        if trimmed.is_empty() {
            return Err(self.record_pin_refusal(None, PinRefusal::EmptyComment));
        }
        let Some(target) = self.tabs[self.active].pin.active_target.clone() else {
            return Err(self.record_pin_refusal(None, PinRefusal::NoActivePinTarget));
        };
        let annotation = target.into_annotation(trimmed);
        let formatted_prompt = annotation.format_agent_prompt();
        let rev = self.session().revision();
        let depth = self.session().undo_depth();
        let origin = self.document_origin();
        let _ = self
            .alan_bar
            .request_submit(&formatted_prompt, rev, depth, origin);
        let tab = &mut self.tabs[self.active];
        tab.pin.annotations.push(annotation.clone());
        if tab.pin.annotations.len() > MAX_PIN_ANNOTATIONS {
            let overflow = tab.pin.annotations.len() - MAX_PIN_ANNOTATIONS;
            tab.pin.annotations.drain(..overflow);
        }
        tab.pin.active_target = None;
        tab.pin.last_refusal = None;
        if tab
            .refusal
            .as_ref()
            .is_some_and(|card| card.command == "ui.pin_annotation")
        {
            tab.refusal = None;
        }
        self.agent.pin_annotations = self.tabs[self.active].pin.annotations.clone();
        self.agent_bar_prompt.clear();
        self.workspace.agent_bar_expanded = true;
        self.workspace.agent_bar_refine = false;
        self.status = format!("Sent pin {} to Agent", annotation.display_badge());
        Ok(annotation)
    }

    /// Resolve a GPU ID-buffer pick at `point` and immediately deliver a structured
    /// [`PinAnnotation`] with `comment`. Empty background clicks refuse before dispatching.
    pub fn pin_and_submit(
        &mut self,
        point: [f32; 2],
        comment: &str,
    ) -> Result<PinAnnotation, PinRefusal> {
        self.pin_at_viewport(point)?;
        self.submit_pin_annotation(comment)
    }
}
