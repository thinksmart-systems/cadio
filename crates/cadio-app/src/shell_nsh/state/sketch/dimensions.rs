//! Editing a dimension updates its existing constraint. Formula bindings are written only on Finish.
use super::*;
use crate::session::sketch_constraints::{ConstraintKind as K, ConstraintStatus, SketchConstraint};
use std::collections::BTreeMap;

impl Draft {
    fn set_dimension(&mut self, kind: K, expr: Option<&str>) -> Result<(), CommandError> {
        crate::session::sketch_constraints::validate_constraint(
            kind,
            &self.points,
            &self.arcs,
            &self.projected_circles,
        )
        .map_err(refusal)?;
        let index =
            if let Some(i) = self.constraints.iter().position(|c| {
                crate::sketch_tools::constraints::same_constraint_target(c.kind, kind)
            }) {
                self.constraints[i].kind = kind;
                i
            } else {
                self.constraints.push(SketchConstraint::new(kind));
                self.constraints.len() - 1
            };
        if let Some(expr) = expr {
            self.freeform.bindings.insert(index, expr.into());
        } else {
            self.freeform.bindings.remove(&index);
        }
        Ok(())
    }
    pub(super) fn dimension_input(
        &mut self,
        raw: &str,
        parameters: &BTreeMap<String, f64>,
    ) -> Result<(), CommandError> {
        let expr = raw.trim().strip_prefix('=').map(str::trim);
        let scalar = if let Some(expr) = expr {
            Some(
                cadio_model::evaluate_expression(expr, parameters)
                    .map_err(|e| refusal(e.to_string()))?,
            )
        } else {
            match parse_sketch_input(raw).map_err(refusal)? {
                SketchInputValue::Single(v) => Some(v),
                _ => None,
            }
        };
        if let Some(index) = self.freeform.editing {
            let val = scalar
                .filter(|x| x.is_finite() && *x > 0.)
                .ok_or_else(|| refusal("enter a positive distance or radius"))?;
            let next = match self.constraints.get(index).map(|c| c.kind) {
                Some(K::Distance { a, b, .. }) => K::Distance { a, b, value: val },
                Some(K::Radius { arc, .. }) => K::Radius { arc, value: val },
                _ => return Err(refusal("this constraint has no editable dimension")),
            };
            self.set_dimension(next, expr)?;
            if self.solve(None).status == ConstraintStatus::Inconsistent {
                return Err(refusal("this value makes the sketch inconsistent"));
            }
            self.freeform.editing = None;
            self.freeform.typed.clear();
            return Ok(());
        }
        let on_edge = !self.selected_segments.is_empty()
            && self
                .selected_segments
                .iter()
                .all(|&i| self.contour().segment_endpoints(i).is_some());
        if expr.is_none() && !on_edge {
            self.numeric(raw)?;
            self.freeform.typed.clear();
            return Ok(());
        };
        let val = scalar
            .filter(|x| x.is_finite() && *x > 0.)
            .ok_or_else(|| refusal("enter a positive dimension or expression"))?;
        if on_edge {
            let &[i] = self.selected_segments.as_slice() else {
                return Err(refusal("select one edge to dimension"));
            };
            let (a, b) = self
                .contour()
                .segment_endpoints(i)
                .ok_or_else(|| refusal("no such segment"))?;
            let kind = if self.arcs.iter().any(|(after, _)| *after == i) {
                K::Radius { arc: i, value: val }
            } else {
                K::Distance { a, b, value: val }
            };
            self.set_dimension(kind, expr)?;
            if self.solve(None).status == ConstraintStatus::Inconsistent {
                return Err(refusal("this value makes the sketch inconsistent"));
            }
            self.freeform.typed.clear();
            return Ok(());
        }
        let Some(expr) = expr else {
            return Err(refusal("enter an expression"));
        };
        let previous = self.points.len();
        let tool = self.tool.clone();
        let final_slot = self.freeform.slot_end.is_some();
        let anchor_before = self.anchor;
        let anchor_target_before = self.anchor_target;
        self.numeric(&val.to_string())?;
        if !self.freeform.construction {
            match tool.as_str() {
                "line" if previous > 0 && self.points.len() > previous => self.set_dimension(
                    K::Distance {
                        a: previous - 1,
                        b: previous,
                        value: val,
                    },
                    Some(expr),
                )?,
                "rect" | "center_rect" if self.points.len() == 4 => {
                    self.constraints.clear();
                    self.freeform.bindings.clear();
                    self.constraints.extend(
                        [
                            K::Horizontal { segment: 0 },
                            K::Vertical { segment: 1 },
                            K::Horizontal { segment: 2 },
                            K::Vertical { segment: 3 },
                        ]
                        .map(SketchConstraint::new),
                    );
                    for (a, b) in [(0, 1), (1, 2)] {
                        self.set_dimension(
                            K::Distance {
                                a,
                                b,
                                value: self.points[a].distance(self.points[b]),
                            },
                            Some(expr),
                        )?;
                    }
                    if let (Some(origin), Some(anchor_target)) =
                        (anchor_before, anchor_target_before)
                    {
                        self.commit_inferred_for_pointer_add(
                            &tool,
                            false,
                            false,
                            Some(origin),
                            Some(anchor_target),
                            0,
                            origin,
                            None,
                            false,
                        );
                    }
                }
                "circle" if self.arcs.len() == 2 => {
                    self.constraints.clear();
                    self.freeform.bindings.clear();
                    for arc in 0..2 {
                        self.set_dimension(K::Radius { arc, value: val }, Some(expr))?;
                    }
                    self.set_dimension(
                        K::Distance {
                            a: 0,
                            b: 1,
                            value: 2. * val,
                        },
                        Some(&format!("({expr}) * 2")),
                    )?;
                    if let (Some(center), Some(anchor_target)) =
                        (anchor_before, anchor_target_before)
                    {
                        self.commit_inferred_for_pointer_add(
                            "circle",
                            false,
                            false,
                            Some(center),
                            Some(anchor_target),
                            0,
                            center,
                            None,
                            false,
                        );
                    }
                }
                "slot" if final_slot => self.set_dimension(
                    K::Radius {
                        arc: 1,
                        value: 0.5 * val,
                    },
                    Some(&format!("({expr}) * 0.5")),
                )?,
                _ => {}
            }
        }
        self.freeform.typed.clear();
        Ok(())
    }
}

impl Workbench {
    /// Validate the complete compound edit and every underlying policy check before altering the
    /// tab. The real Registry, including parameter recalculation and its recorded ids, runs in both.
    pub(super) fn finish_profile(
        &mut self,
        (command, mut payload): (&'static str, Value),
        constraints: Option<Vec<SketchConstraint>>,
        bindings: BTreeMap<usize, String>,
        copies: Vec<Value>,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        if constraints.is_none() && copies.is_empty() {
            return self.dispatch(command, payload, policy);
        }
        let editing = command == "doc.set_params";
        if editing && let Some(constraints) = &constraints {
            payload["constraints"] = json!(constraints);
        }
        let ui = self.command_snapshot();
        let mut stage = self.session().clone_document();
        stage.set_recording(true);
        let mut actions = vec![];
        let add = |stage: &mut crate::session::Session,
                   actions: &mut Vec<(&'static str, Value)>,
                   id: &'static str,
                   p: Value|
         -> Result<Value, CommandError> {
            if let Some(policy) = policy {
                let cmd = self
                    .registry
                    .get(id)
                    .ok_or_else(|| CommandError::UnknownCommand(id.to_owned()))?;
                policy
                    .check_command(&cmd.params_schema(), &p, id, stage)
                    .map_err(refusal)?;
            }
            let v = self.registry.call(id, p.clone(), stage, &ui)?.result;
            actions.push((id, p));
            Ok(v)
        };
        let out = add(&mut stage, &mut actions, command, payload)?;
        if let Some(constraints) = constraints {
            let id = out["id"]
                .as_str()
                .ok_or_else(|| refusal("the committed profile has no feature id"))?;
            if !editing {
                add(
                    &mut stage,
                    &mut actions,
                    "doc.set_constraints",
                    json!({"id":id,"constraints":constraints}),
                )?;
            }
            if !bindings.is_empty() {
                let record = stage
                    .program()
                    .iter()
                    .rev()
                    .find(|r| is_constraint_record(r, id))
                    .map(|r| r.id.clone())
                    .ok_or_else(|| refusal("the profile has no constraint record to bind"))?;
                for (i, expr) in bindings {
                    add(
                        &mut stage,
                        &mut actions,
                        "doc.bind_parameter",
                        json!({"record_id":record,"field":format!("constraints[{i}].value"),"expr":expr}),
                    )?;
                }
            }
        }
        for p in copies {
            add(
                &mut stage,
                &mut actions,
                cadio_model::commands::CREATE_PROFILE,
                p,
            )?;
        }
        let base = self.session().undo_depth();
        let mut first = None;
        for (id, p) in actions {
            let out = self.dispatch(id, p, policy)?;
            if first.is_none() {
                first = Some(out);
            }
            while self.session().undo_depth() > base + 1
                && self.session_mut().coalesce_last_undo_step()
            {}
        }
        first.ok_or_else(|| refusal("empty profile edit"))
    }
}

#[derive(Clone, PartialEq)]
pub(in crate::shell_nsh) struct Badge {
    pub(in crate::shell_nsh) name: String,
    pub(in crate::shell_nsh) label: String,
    pub(in crate::shell_nsh) x: f32,
    pub(in crate::shell_nsh) y: f32,
}
impl Draft {
    pub(in crate::shell_nsh) fn badges(&self, camera: &CameraState, vp: Viewport) -> Vec<Badge> {
        let place = |name, label, p: Point2| {
            let pt = camera
                .project(super::world(self.plane.point_at(p.x, p.y, 0.)), vp)?
                .screen;
            Some(Badge {
                name,
                label,
                x: pt.x,
                y: pt.y,
            })
        };
        self.constraints
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                place(
                    format!("sketch:constraint:{i}"),
                    c.glyph_label(),
                    c.anchor_point(&self.points, &self.arcs)?,
                )
            })
            .chain(self.links.iter().enumerate().filter_map(|(i, link)| {
                let pt = *link.points.get(link.points.len() / 2)?;
                place(
                    format!("sketch:projection:{i}"),
                    format!("{} · edge {}", link.entity, link.edge),
                    pt,
                )
            }))
            .collect()
    }
    pub(in crate::shell_nsh) fn input_context(&self) -> (Option<usize>, String) {
        let value = self
            .freeform
            .editing
            .and_then(|i| {
                self.constraints.get(i).map(|c| {
                    self.freeform
                        .bindings
                        .get(&i)
                        .map(|s| format!("={s}"))
                        .unwrap_or_else(|| c.glyph_label().trim_start_matches('R').into())
                })
            })
            .unwrap_or_default();
        (self.freeform.editing, value)
    }
}
impl Workbench {
    pub(in crate::shell_nsh) fn auto_constraints_enabled(&self) -> bool {
        self.sketch_auto_constrain
    }
    pub(in crate::shell_nsh) fn sketch_ui_action(
        &mut self,
        name: &str,
    ) -> Option<Result<CallOutcome, CommandError>> {
        let d = self.tabs[self.active].sketch.as_mut()?;
        if matches!(name, "sketch:auto_constrain" | "focus:sketch:constraint") {
            self.sketch_auto_constrain = !self.sketch_auto_constrain;
            d.auto_constrain = self.sketch_auto_constrain;
            return Some(Ok(done(json!({"enabled":d.auto_constrain}))));
        }
        if let Some(i) = name
            .strip_prefix("sketch:projection:")
            .and_then(|n| n.parse::<usize>().ok())
        {
            let link = d.links.get(i)?;
            d.selected_segments.clear();
            d.freeform.projection = Some(i);
            d.freeform.editing = None;
            return Some(Ok(done(json!({"entity":link.entity,"edge":link.edge}))));
        }
        d.inspect_relation(name)
    }
}
pub(super) fn existing_bindings(
    session: &crate::session::Session,
    id: &str,
) -> BTreeMap<usize, String> {
    let Some(record) = session
        .program()
        .iter()
        .rev()
        .find(|r| is_constraint_record(r, id))
    else {
        return BTreeMap::new();
    };
    let start = format!("{}.constraints[", record.id);
    session
        .bindings()
        .iter()
        .filter_map(|(k, expr)| {
            Some((
                k.strip_prefix(&start)?
                    .strip_suffix("].value")?
                    .parse()
                    .ok()?,
                expr.clone(),
            ))
        })
        .collect()
}

fn is_constraint_record(record: &cadio_model::Record, id: &str) -> bool {
    matches!(
        record.command.as_str(),
        "doc.set_constraints" | "doc.set_params"
    ) && record.params["id"] == id
        && record.params["constraints"].is_array()
}

impl Workbench {
    pub(in crate::shell_nsh) fn sketch_buffer(&self) -> &str {
        self.sketch_draft()
            .map(|d| d.freeform.typed.as_str())
            .unwrap_or("")
    }
    pub(in crate::shell_nsh) fn set_sketch_buffer(&mut self, text: &str) {
        let tab = &mut self.tabs[self.active];
        if let Some(d) = tab.sketch.as_mut() {
            text.clone_into(&mut d.freeform.typed);
            d.frame_input(&mut tab.session);
        }
    }
    pub(in crate::shell_nsh) fn dismiss_dimension(&mut self) -> bool {
        let Some(d) = self.tabs[self.active].sketch.as_mut() else {
            return false;
        };
        if d.freeform.editing.is_none() && d.freeform.typed.is_empty() {
            return false;
        }
        d.freeform.editing = None;
        d.freeform.typed.clear();
        true
    }
    /// Only the focused canvas forwards printable keys. Return/Escape use the window's existing
    /// registry shortcuts so that the same native key never submits or dismisses twice.
    pub(in crate::shell_nsh) fn sketch_character(&mut self, key: &str) -> bool {
        let tab = &mut self.tabs[self.active];
        let Some(d) = tab.sketch.as_mut() else {
            return false;
        };
        if !d.accepts_input() {
            return false;
        }
        let text = &mut d.freeform.typed;
        if key == "Backspace" {
            let changed = text.pop().is_some();
            d.frame_input(&mut tab.session);
            return changed;
        }
        let mut chars = key.chars();
        let Some(c) = chars.next() else {
            return false;
        };
        if chars.next().is_some() || c.is_control() {
            return false;
        }
        if c.is_ascii_digit()
            || matches!(c, '.' | '-' | '=')
            || text.starts_with('=')
            || (!text.is_empty() && crate::session::sketch_constraints::input_separator(c))
        {
            text.push(c);
            d.frame_input(&mut tab.session);
            true
        } else {
            false
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focused_canvas_typing_edits_a_buffer_and_escape_only_dismisses_the_pending_input() {
        let mut w = Workbench::new();
        w.call("sketch.begin", json!({})).unwrap();
        for key in ["0", ",", "1", "Backspace", "2"] {
            assert!(w.sketch_character(key));
        }
        assert_eq!(w.sketch_buffer(), "0,2");
        let (id, p) = crate::shell_nsh::shortcuts::action(&w, "doc.commit_body").unwrap();
        assert_eq!(id, "sketch.input");
        w.call(id, p).unwrap();
        assert!(w.sketch_buffer().is_empty());
        for key in ["=", "p", "i", "t", "c", "h"] {
            assert!(w.sketch_character(key));
        }
        assert!(crate::shell_nsh::shortcuts::action(&w, "view.fit").is_none());
        assert_eq!(
            w.call("ui.escape", json!({})).unwrap().result["escaped"],
            "sketch_input"
        );
        assert!(w.sketch_open());
        assert!(!w.sketch_character("f"));
        assert!(w.sketch_buffer().is_empty());
    }
}
