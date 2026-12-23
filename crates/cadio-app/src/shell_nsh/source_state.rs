//! Per-document editor state. Previews replay in a scratch session and never write the active file.
use super::*;
use crate::source::{self, authored_rust_line_items, format_source_literal, parse_source_lines};
use builtin::SourceMode;
use cadio_viewer::SceneEntity;

struct Scrub {
    line: usize,
    nth: usize,
    revision: u64,
    original: String,
    candidate: String,
    value: f64,
    target: Target,
}
enum Target {
    Program(crate::source::SourceLiteralToken),
    Rust(cadio_design::AstOwnership),
}

#[derive(Default)]
pub(in crate::shell_nsh) struct SourceWorkbench {
    pub(in crate::shell_nsh) mode: SourceMode,
    pub(in crate::shell_nsh) editing: bool,
    pub(super) rust_dirty: bool,
    rust_draft: Option<String>,
    rust_origin: String,
    pub(in crate::shell_nsh) line: Option<usize>,
    hover: Vec<String>,
    scrub: Option<Scrub>,
    preview: Option<Vec<SceneEntity>>,
    pub(in crate::shell_nsh) refusal: Option<String>,
    generation: u64,
    pub(in crate::shell_nsh) edits: u64,
    affected: Vec<String>,
}

impl SourceWorkbench {
    pub(super) fn cancel_scrub(&mut self) -> bool {
        if self.scrub.take().is_none() {
            return false;
        }
        self.preview = None;
        self.affected.clear();
        self.refusal = None;
        self.generation = self.generation.wrapping_add(1);
        true
    }
}

impl Workbench {
    pub(in crate::shell_nsh) fn source(&self) -> &SourceWorkbench {
        &self.tabs[self.active].source
    }
    pub(in crate::shell_nsh) fn source_tints(&self) -> (&[String], bool) {
        (&self.source().affected, self.source().refusal.is_some())
    }
    pub(super) fn displayed_program(&self) -> String {
        if let Some(s) = &self.source().scrub
            && matches!(s.target, Target::Program(_))
        {
            s.candidate.clone()
        } else {
            self.source_text()
        }
    }
    pub(in crate::shell_nsh) fn source_hover_ids(&self) -> &[String] {
        &self.source().hover
    }
    pub(in crate::shell_nsh) fn source_generation(&self) -> u64 {
        self.source().generation
    }
    pub(in crate::shell_nsh) fn source_preview_scene(&self) -> Option<&[SceneEntity]> {
        self.source().preview.as_deref()
    }
    pub(in crate::shell_nsh) fn source_scrubbing(&self) -> bool {
        self.source().scrub.is_some()
    }

    pub(in crate::shell_nsh) fn edit_rust_buffer(&mut self, text: &str) {
        let s = &mut self.tabs[self.active].source;
        if s.editing {
            s.edits = s.edits.wrapping_add(1);
            s.rust_draft = Some(text.to_owned());
            s.rust_dirty = text != s.rust_origin;
        }
    }

    pub(in crate::shell_nsh) fn clear_source_jump(&mut self) {
        self.tabs[self.active].source.line = None;
    }

    pub(in crate::shell_nsh) fn scrub_target(&self) -> Option<(usize, usize, f64)> {
        self.source()
            .scrub
            .as_ref()
            .map(|s| (s.line, s.nth, s.value))
    }

    pub(in crate::shell_nsh) fn source_display(&self) -> String {
        let s = self.source();
        if let Some(edit) = &s.scrub {
            if s.mode == SourceMode::Rust && matches!(edit.target, Target::Program(_)) {
                return source::rust_source_snapshot(self.session(), &edit.candidate).0;
            }
            return edit.candidate.clone();
        }
        if s.mode == SourceMode::Rust {
            if s.editing
                && let Some(text) = &s.rust_draft
            {
                return text.clone();
            }
            return source::rust_source_snapshot(self.session(), &self.source_text()).0;
        }
        self.source_text()
    }

    pub(super) fn cancel_source_scrub(&mut self) -> bool {
        self.tabs[self.active].source.cancel_scrub()
    }

    pub(super) fn escape_source(&mut self) -> Option<&'static str> {
        if self.cancel_source_scrub() {
            return Some("source_edit");
        }
        let tab = &mut self.tabs[self.active];
        if tab.panels.source && tab.source.editing {
            tab.source.editing = false;
            tab.source.refusal = None;
            return Some("rust_edit");
        }
        None
    }

    pub(super) fn reset_source(&mut self) {
        let s = &mut self.tabs[self.active].source;
        let next = s.generation.wrapping_add(1);
        let mode = s.mode;
        *s = SourceWorkbench {
            mode,
            generation: next,
            ..Default::default()
        };
        self.tabs[self.active].panels.source_draft = None;
    }

    pub(super) fn finish_document_replacement(&mut self, id: &str) {
        let replaced = matches!(id, "doc.new" | "doc.open" | "doc.recover");
        if !replaced
            && !matches!(
                id,
                "doc.load_text" | "doc.apply_patch" | "doc.apply_rust_dsl"
            )
        {
            return;
        }
        if replaced {
            // The saved wizard selection belongs to the document just replaced.
            self.typed = Default::default();
            self.dismiss();
            let tab = &mut self.tabs[self.active];
            tab.sketch = None;
            tab.reports = Default::default();
            if let Some(rebuild) = &mut tab.rebuild {
                rebuild.scheduler.cancel();
            }
        }
        self.tabs[self.active].document_generation += 1;
        self.dismiss_review();
        self.reset_source();
        if id == "doc.open" && self.session().authored_rust_source().is_some() {
            self.tabs[self.active].source.mode = SourceMode::Rust;
        }
    }

    fn editor_source(&mut self) -> Result<String, CommandError> {
        let (text, visible, _) = source::rust_source_snapshot(self.session(), &self.source_text());
        // A staged Program or a project file can describe a different model.
        // Reuse the visible lift only when it came from the live session.
        let live = (self.panels().source_draft.is_some() || visible.is_none())
            .then(|| cadio_design::lift_document(&crate::session::program::save(self.session())));
        if let Some(record) = live
            .iter()
            .chain(&visible)
            .find_map(|lift| lift.unlifted.first())
        {
            let reason = format!(
                "Read-only Rust view. Edit {} in Program. {}",
                record.record_id, record.reason
            );
            self.tabs[self.active].source.refusal = Some(reason.clone());
            return Err(refusal(reason));
        }
        Ok(text)
    }

    pub(super) fn source_command(
        &mut self,
        id: &str,
        params: &Value,
        policy: Option<&Policy>,
    ) -> Option<Result<CallOutcome, CommandError>> {
        // A drawing or other unsupported operation can be added while a draft is open.
        if id == "doc.apply_rust_dsl"
            && self.source().editing
            && let Err(error) = self.editor_source()
        {
            return Some(Err(error));
        }
        if !matches!(
            id,
            "ui.source_mode"
                | "ui.rust_edit"
                | "ui.jump_source_line"
                | "ui.source_hover"
                | "ui.source_scrub"
                | "ui.source_scrub_cancel"
        ) {
            return None;
        }
        Some(self.run_source(id, params, policy))
    }
    fn run_source(
        &mut self,
        id: &str,
        params: &Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.command_snapshot();
        let tab = &mut self.tabs[self.active];
        let mut out = self
            .registry
            .call(id, params.clone(), &mut tab.session, &ui)?;
        match id {
            "ui.source_mode" => {
                let mode = parsed(out.result["mode"].clone())?;
                self.cancel_source_scrub();
                let tab = &mut self.tabs[self.active];
                tab.panels.source = mode != SourceMode::Inspector;
                if tab.panels.source {
                    tab.source.mode = mode;
                }
                tab.source.editing = false;
                tab.source.line = None;
                if !tab.source.hover.is_empty() {
                    tab.source.hover.clear();
                    tab.session.view_mut().selection_mut().hover(None);
                }
            }
            "ui.rust_edit" => {
                let editing = out.result["editing"].as_bool().unwrap_or(true);
                if !editing {
                    let source = &mut self.tabs[self.active].source;
                    source.editing = false;
                    source.refusal = None;
                    return Ok(out);
                }
                let authored = self.editor_source()?;
                self.cancel_source_scrub();
                let trim = |s: &str| {
                    s.strip_suffix("\r\n")
                        .or_else(|| s.strip_suffix('\n'))
                        .unwrap_or(s)
                        .to_owned()
                };
                let tab = &mut self.tabs[self.active];
                tab.panels.source = true;
                tab.source.mode = SourceMode::Rust;
                if let Some(explicit) = params["text"].as_str() {
                    tab.source.rust_dirty = trim(explicit) != trim(&authored);
                    tab.source.rust_draft = Some(trim(explicit));
                } else if !tab.source.rust_dirty {
                    tab.source.rust_draft = Some(trim(&authored));
                }
                tab.source.edits = tab.source.edits.wrapping_add(1);
                tab.source.rust_origin = trim(&authored);
                tab.source.editing = true;
                tab.source.refusal = None;
            }
            "ui.jump_source_line" => {
                self.cancel_source_scrub();
                let tab = &mut self.tabs[self.active];
                tab.panels.source = true;
                tab.source.mode = SourceMode::Rust;
                tab.source.editing = false;
                tab.source.line = out.result["line"].as_u64().map(|v| v as usize);
            }
            "ui.source_hover" => {
                let line = params["line"].as_u64().map(|v| v as usize);
                let program = self.source_text();
                let tab = &mut self.tabs[self.active];
                let ids = line
                    .map(|n| {
                        if tab.panels.source && tab.source.mode == SourceMode::Rust {
                            source::rust_line_entities(&tab.session, &program, n)
                        } else if !tab.panels.source && tab.session.design().is_some() {
                            source::design_line_entities(&tab.session, n)
                        } else {
                            source::source_line_entities(&tab.session, &program, n)
                        }
                    })
                    .unwrap_or_default();
                let pick = ids
                    .first()
                    .map(|id| cadio_viewer::Pick::entity(cadio_viewer::EntityId::new(id)));
                tab.session.view_mut().selection_mut().hover(pick);
                out.result = json!({"line":line,"entities":ids});
                tab.source.hover = ids;
            }
            "ui.source_scrub_cancel" => {
                out.result = json!({"cancelled":self.cancel_source_scrub()})
            }
            "ui.source_scrub" => return self.run_scrub(parsed(params.clone())?, policy),
            _ => unreachable!(),
        }
        Ok(out)
    }
    fn run_scrub(
        &mut self,
        p: builtin::SourceScrubParams,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        match (p.line, p.nth) {
            (Some(line), Some(nth))
                if self
                    .source()
                    .scrub
                    .as_ref()
                    .is_none_or(|s| (s.line, s.nth) != (line, nth)) =>
            {
                self.cancel_source_scrub();
                let tab = &self.tabs[self.active];
                let (original, target, val) = if tab.source.mode == SourceMode::Rust
                    && let Some(authored) = tab.session.authored_rust_source()
                {
                    let (tokens, locks) = authored_rust_line_items(&tab.session, authored, line);
                    let tok = tokens.into_iter().nth(nth).ok_or_else(|| {
                        refusal(
                            locks
                                .first()
                                .map(|l| l.error_message.clone())
                                .unwrap_or_else(|| {
                                    format!("no writable Rust binding at line {line} index {nth}")
                                }),
                        )
                    })?;
                    let val = tok.ownership.value();
                    (authored.to_owned(), Target::Rust(tok.ownership), val)
                } else {
                    let original = self.source_text();
                    let token = parse_source_lines(&original)
                        .into_iter()
                        .nth(line - 1)
                        .and_then(|m| m.literals.into_iter().nth(nth))
                        .ok_or_else(|| {
                            refusal(format!("no numeric literal at line {line} index {nth}"))
                        })?;
                    let val = token.value;
                    (original, Target::Program(token), val)
                };
                let revision = tab.session.revision();
                self.tabs[self.active].source.scrub = Some(Scrub {
                    line,
                    nth,
                    revision,
                    candidate: original.clone(),
                    original,
                    target,
                    value: val,
                });
            }
            (None, Some(_)) | (Some(_), None) => {
                return Err(refusal("specify both line and nth to select a literal"));
            }
            _ => {}
        }
        let tab = &mut self.tabs[self.active];
        let s = tab
            .source
            .scrub
            .as_mut()
            .ok_or_else(|| refusal("no active source scrub"))?;
        if s.revision != tab.session.revision() {
            return Err(refusal(
                "document changed since preview; cancel and review the current source",
            ));
        }
        if let Some(value) = p.value {
            s.value = value;
            s.candidate = match &s.target {
                Target::Program(tok) => {
                    let mut v = s.original.clone();
                    v.replace_range(
                        tok.byte_start..tok.byte_end,
                        &format_source_literal(value, &tok.literal),
                    );
                    v
                }
                Target::Rust(own) => cadio_design::rewrite_ast_binding(&s.original, own, value)
                    .map_err(|e| refusal(e.to_string()))?,
            };
        }
        let (line, nth, value) = (s.line, s.nth, s.value);
        let rust = matches!(s.target, Target::Rust(_));
        let candidate = s.candidate.clone();
        let mut warnings = Vec::new();
        if p.commit {
            let (id, params) = if rust {
                ("doc.apply_rust_dsl", json!({"source":candidate}))
            } else {
                ("doc.load_text", json!({"text":candidate}))
            };
            warnings = self.dispatch(id, params, policy)?.warnings;
        } else {
            let doc = if rust {
                crate::session::program::rust_edit(&tab.session, &candidate)
                    .map(|(document, _, _)| document)
            } else {
                cadio_model::Document::parse(&candidate).map_err(|e| e.to_string())
            };
            let preview = doc.and_then(|d| {
                crate::session::program::replay(&self.registry, &d).map_err(|e| e.to_string())
            });
            match preview {
                Ok(scratch) => {
                    tab.source.affected = scratch
                        .features()
                        .iter()
                        .filter(|f| {
                            !f.hidden
                                && !f.suppressed
                                && tab.session.features().iter().find(|old| old.id == f.id)
                                    != Some(*f)
                        })
                        .map(|f| f.id.clone())
                        .collect();
                    tab.source.preview = Some(tab.session.preview_scene(&scratch));
                    tab.source.refusal = None;
                }
                Err(error) => {
                    tab.source.preview = None;
                    tab.source.affected = if rust {
                        source::rust_line_entities(&tab.session, &s.original, line)
                    } else {
                        source::source_line_entities(&tab.session, &s.original, line)
                    };
                    tab.source.refusal = Some(error);
                }
            }
            tab.source.generation = tab.source.generation.wrapping_add(1);
        }
        Ok(CallOutcome {
            result: json!({"line":line,"nth":nth,"value":value,"active":!p.commit,"committed":p.commit}),
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_drops_the_source_preview_from_the_displayed_scene() {
        let mut wb = Workbench::new();
        wb.call("doc.create_body", json!({"above":10.})).unwrap();
        let line = wb
            .source_text()
            .lines()
            .position(|s| s.contains("doc.create_body"))
            .unwrap()
            + 1;
        wb.call("ui.source_mode", json!({"mode":"program"}))
            .unwrap();
        wb.call("ui.source_scrub", json!({"line":line,"nth":0,"value":30.}))
            .unwrap();
        wb.call("view.orbit", json!({"yaw":0.1,"pitch":0.}))
            .unwrap();
        assert!(wb.source_preview_scene().is_some());

        wb.call("doc.create_cylinder", json!({})).unwrap();
        let scene = crate::shell_nsh::viewport::displayed_scene(&wb);
        assert_eq!(scene.len(), 2);
        assert!(!wb.source_scrubbing());
        assert!(wb.call("ui.source_scrub", json!({"commit":true})).is_err());
        assert_eq!(wb.session().undo_depth(), 2);
    }

    #[test]
    fn preview_scene_and_refusal_tints_use_the_same_body_without_mutating_it() {
        let mut b = Workbench::new();
        let id = b
            .call(
                "doc.create_body",
                json!({"above":10.,"below":1.,"height":10.,"width":10.}),
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let revision = b.session().revision();
        let line = b
            .source_text()
            .lines()
            .position(|s| s.contains("doc.create_body"))
            .unwrap()
            + 1;
        b.call("ui.source_mode", json!({"mode":"program"})).unwrap();
        b.call("ui.source_scrub", json!({"line":line,"nth":0,"value":30.}))
            .unwrap();
        let bound = b
            .source_preview_scene()
            .unwrap()
            .iter()
            .find(|e| e.id.to_string() == id)
            .unwrap()
            .bounds()
            .unwrap();
        assert!((bound.max.z - 30.).abs() < 1e-4);
        assert_eq!(b.source_tints(), (&[id.clone()][..], false));
        b.call("ui.source_scrub", json!({"value":-20.})).unwrap();
        assert!(b.source_preview_scene().is_none());
        assert_eq!(b.source_tints(), (&[id][..], true));
        assert!(b.call("ui.source_scrub", json!({"commit":true})).is_err());
        assert_eq!(b.session().revision(), revision);
        b.call("ui.source_scrub_cancel", json!({})).unwrap();
        assert!(b.source_tints().0.is_empty() && b.source().refusal.is_none());
    }

    #[test]
    fn rust_scrubbing_previews_the_selected_variant_and_commits_the_base_change() {
        let mut w = Workbench::new();
        let source = "use cadio_design::Part;\npub fn plate() -> Part {\n let span=60.0;\n Part::new(\"plate\").box_(\"body\",span,36.0,4.0,4.0)\n}";
        for (command, params) in [
            ("doc.apply_rust_dsl", json!({"source":source})),
            (
                "doc.set_configuration",
                json!({"name":"wide","parameters":{"span":70}}),
            ),
            ("doc.activate_configuration", json!({"name":"wide"})),
            ("doc.apply_rust_dsl", json!({"source":source})),
            ("ui.source_mode", json!({"mode":"rust"})),
        ] {
            w.call(command, params).unwrap();
        }
        let undo = w.session().undo_depth();
        w.call("ui.source_scrub", json!({"line":3,"nth":0,"value":62.}))
            .unwrap();
        let bounds = w.source_preview_scene().unwrap()[0].bounds().unwrap();
        assert!((bounds.max.x - bounds.min.x - 70.).abs() < 1e-4);
        assert_eq!(w.session().undo_depth(), undo);
        w.call("ui.source_scrub", json!({"commit":true})).unwrap();
        assert_eq!(w.session().undo_depth(), undo + 1);
        assert_eq!(w.session().evaluated_parameters()["span"], 70.);
        w.call("doc.remove_configuration", json!({"name":"wide"}))
            .unwrap();
        assert_eq!(w.session().evaluated_parameters()["span"], 62.);
    }
}
