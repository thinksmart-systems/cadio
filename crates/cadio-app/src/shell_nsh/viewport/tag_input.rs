//! Shared `0px` Swiss borderless inline numeric editor for 3D 45° leader tags.
//!
//! Backed by `nsh_ui_sdk::use_number_field_parts` so both human click-to-type
//! and agent `ui.sdk_act` can commit exact values without stealing OS focus.

use cadio_viewer::Point2;
use nsh_core::{PointerEvents, element::input, prelude::*};
use nsh_ui_sdk::{RangePartsConfig, use_number_field_parts};
use serde_json::json;

use super::super::state::Workbench;
use super::direct_gizmo::{self, ActiveDirectTarget, DirectCommandPlan, DirectKind};
use super::joint_gizmo::{self, ActiveJoint, JointDriveTarget, JointKind};
use crate::session::CommandError;

/// Active click-to-type state for a direct face/edge 45° leader tag.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct DirectInlineEdit {
    pub target: ActiveDirectTarget,
    pub text: String,
    pub initial_value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub revision: u64,
}

/// Active click-to-type state for a joint 45° leader tag.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct JointInlineEdit {
    pub joint: ActiveJoint,
    pub text: String,
}

/// Configuration for an inline borderless numeric tag input anchored at a 3D leader tag.
pub(in crate::shell_nsh) struct TagInputSpec {
    pub sdk_id: String,
    pub label: String,
    pub test_id: &'static str,
    pub pos: Point2,
    pub width: f32,
    pub height: f32,
    pub text_size: f32,
    pub initial_value: f64,
    pub initial_text: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

/// Render a sharp `0px` Swiss borderless numeric input anchored directly over a 3D leader tag.
///
/// Typing a finite number + `Enter` invokes `on_commit`; `Esc` is handled by `ui.escape`
/// (`Workbench::cancel_gizmo`) without mutating the document.
pub(in crate::shell_nsh) fn inline_tag_input<FChange, FCommit>(
    spec: TagInputSpec,
    on_change: FChange,
    on_commit: FCommit,
) -> View
where
    FChange: Fn(&str) + Clone + 'static,
    FCommit: Fn(f64) -> Result<(), String> + Clone + Send + Sync + 'static,
{
    let live_value = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(
        spec.initial_value.to_bits(),
    ));
    let get_value = std::sync::Arc::clone(&live_value);
    let set_value = std::sync::Arc::clone(&live_value);
    let commit_sdk = {
        let on_commit = on_commit.clone();
        move |val: f64| {
            on_commit(val)?;
            set_value.store(val.to_bits(), std::sync::atomic::Ordering::Relaxed);
            Ok(())
        }
    };
    let number_field = use_number_field_parts(
        RangePartsConfig::new(
            spec.sdk_id,
            spec.label,
            move || f64::from_bits(get_value.load(std::sync::atomic::Ordering::Relaxed)),
            commit_sdk,
        )
        .bounds(spec.min, spec.max, spec.step),
    );
    let field = number_field.bind_input(
        input()
            .test_id(spec.test_id)
            .w_full()
            .h_full()
            .px(px(6.))
            .auto_focus(true)
            .default_value(spec.initial_text)
            .font_family("monospace")
            .tabular_nums()
            .text_size(px(spec.text_size))
            .text_color(crate::theme::nsh::foreground)
            .bg(crate::theme::nsh::card)
            .on_change(move |raw: &str| {
                on_change(raw);
            })
            .on_submit(move |raw: &str| {
                if let Ok(val) = raw.trim().parse::<f64>()
                    && val.is_finite()
                {
                    let _ = on_commit(val);
                }
            }),
    );

    view()
        .absolute()
        .left(px(spec.pos.x))
        .top(px(spec.pos.y))
        .w(px(spec.width.max(76.)))
        .h(px(spec.height))
        .flex()
        .flex_row()
        .items_center()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::accent)
        .bg(crate::theme::nsh::card)
        .pointer_events(PointerEvents::Auto)
        .child(field)
}

/// Render the inline numeric editor anchored over an active direct face/edge leader tag.
pub(in crate::shell_nsh) fn direct_tag_inline_view(
    state: super::super::Shared,
    changed: Signal<u64>,
    geom: &direct_gizmo::DirectLeaderGeometry,
    text_ui: f32,
    edit: DirectInlineEdit,
) -> View {
    let saved_change = stored(state.clone());
    let saved_commit = stored(state);
    inline_tag_input(
        TagInputSpec {
            sdk_id: "cadio.direct:leader_tag".into(),
            label: "Direct dimension".into(),
            test_id: "direct:inline_input",
            pos: geom.tag_pos,
            width: geom.tag_size[0],
            height: geom.tag_size[1],
            text_size: text_ui,
            initial_value: edit.initial_value,
            initial_text: edit.text,
            min: edit.min,
            max: edit.max,
            step: edit.step,
        },
        move |raw| saved_change.with(|s| s.borrow_mut().type_direct_inline(raw)),
        move |val| {
            let res = saved_commit.with(|s| s.borrow_mut().commit_direct_inline(val));
            changed.update(|n| *n = n.wrapping_add(1));
            res.map_err(|e| e.to_string())
        },
    )
}

fn clean_zero(v: f64) -> f64 {
    if v.abs() < 1e-4 { 0.0 } else { v }
}

fn resolve_direct_inline_plan(
    session: &crate::session::Session,
    target: &ActiveDirectTarget,
    typed_value: f64,
) -> Result<Option<DirectCommandPlan>, String> {
    if !typed_value.is_finite() {
        return Err("Direct manipulation value must be finite".into());
    }
    match &target.kind {
        DirectKind::FacePushPull { .. } => {
            if typed_value.abs() < 1e-6 {
                return Ok(None);
            }
            direct_gizmo::resolve_command(session, target, typed_value).map(Some)
        }
        DirectKind::EdgeBlend {
            feature_id,
            edge_ids,
            vertical_edges,
            current_radius,
            existing_fillet_edges,
            ..
        } => {
            let has_vertical = vertical_edges.as_ref().is_some_and(|v| !v.is_empty());
            if typed_value > 0.0 {
                let radius = typed_value.clamp(0.05, 50.0);
                if has_vertical && *current_radius > 0.0 && (radius - *current_radius).abs() < 1e-6
                {
                    return Ok(None);
                }
                if let Some(source) = session.authored_rust_source() {
                    if has_vertical
                        && *current_radius > 0.0
                        && let Some((rec_idx, ast_owner)) =
                            session.ast_ownership_for_feature_param(feature_id, "radius")
                        && session
                            .program()
                            .get(rec_idx)
                            .is_some_and(|r| r.command == cadio_model::commands::FILLET)
                        && ast_owner.is_writable()
                    {
                        let next_source =
                            cadio_design::rewrite_ast_binding(source, ast_owner, radius)
                                .map_err(|e| e.to_string())?;
                        return Ok(Some(DirectCommandPlan {
                            command: "doc.apply_rust_dsl",
                            params: json!({ "source": next_source }),
                            status_note: None,
                        }));
                    }
                    return Err(
                        "Authored Rust source is read-only for direct edge fillets: add or edit .fillet() in Rust source"
                            .into(),
                    );
                }
                let mut params = json!({ "id": feature_id, "radius": radius });
                if has_vertical && *current_radius > 0.0 {
                    if let Some(edges) = existing_fillet_edges {
                        params["edges"] = json!(edges);
                    }
                } else if let Some(v) = vertical_edges.as_ref().filter(|v| !v.is_empty()) {
                    params["edges"] = json!(v);
                } else {
                    params["edge_ids"] = json!(edge_ids);
                }
                Ok(Some(DirectCommandPlan {
                    command: cadio_model::commands::FILLET,
                    params,
                    status_note: None,
                }))
            } else if typed_value < 0.0 {
                direct_gizmo::resolve_command(session, target, typed_value).map(Some)
            } else {
                Ok(None)
            }
        }
        DirectKind::Callout { .. } => Err("Callout tag is read-only".into()),
    }
}

impl Workbench {
    pub(in crate::shell_nsh) fn open_direct_inline(&mut self, target: ActiveDirectTarget) -> bool {
        let (initial_value, text, min, max, step) = match &target.kind {
            DirectKind::FacePushPull { param_owner, .. } => {
                if let Some(owner) = param_owner
                    && !owner.writable
                {
                    let note = owner.locked_reason.as_deref().map_or_else(
                        || {
                            "Read-only source parameter: edit in Parameters or Rust source"
                                .to_owned()
                        },
                        |r| format!("{r}: edit the driving parameter in Parameters or Rust source"),
                    );
                    self.status = note;
                    return false;
                }
                (0.0, "0.00".to_owned(), -500.0, 500.0, 0.5)
            }
            DirectKind::EdgeBlend {
                current_radius,
                vertical_edges,
                ..
            } => {
                let has_vertical = vertical_edges.as_ref().is_some_and(|v| !v.is_empty());
                let init = if has_vertical && *current_radius > 0.0 {
                    *current_radius
                } else {
                    2.0
                };
                (init, format!("{init:.2}"), -50.0, 50.0, 0.5)
            }
            DirectKind::Callout { .. } => return false,
        };
        let revision = self.session().revision();
        self.gizmo_mut().direct.inline = Some(DirectInlineEdit {
            target,
            text,
            initial_value,
            min,
            max,
            step,
            revision,
        });
        true
    }

    pub(in crate::shell_nsh) fn type_direct_inline(&mut self, raw: &str) {
        if let Some(inline) = self.gizmo_mut().direct.inline.as_mut() {
            inline.text = raw.to_owned();
        }
    }

    pub(in crate::shell_nsh) fn commit_direct_inline(
        &mut self,
        value: f64,
    ) -> Result<(), CommandError> {
        let Some(inline) = self.gizmo_mut().direct.inline.take() else {
            return Ok(());
        };
        if inline.revision != self.session().revision() {
            return Err(CommandError::Refused(
                "model changed during direct manipulation".into(),
            ));
        }
        let plan = match resolve_direct_inline_plan(self.session(), &inline.target, value) {
            Ok(Some(plan)) => plan,
            Ok(None) => return Ok(()),
            Err(msg) => {
                self.status = msg.clone();
                return Err(CommandError::Refused(msg));
            }
        };
        self.call(plan.command, plan.params)?;
        if let Some(note) = plan.status_note {
            self.status = note;
        }
        Ok(())
    }

    pub(in crate::shell_nsh) fn open_joint_inline(&mut self, joint: ActiveJoint) -> bool {
        let v = clean_zero(joint.value);
        let text = format!("{v:.1}");
        self.gizmo_mut().joint.inline = Some(JointInlineEdit { joint, text });
        true
    }

    pub(in crate::shell_nsh) fn type_joint_inline(&mut self, raw: &str) {
        if let Some(inline) = self.gizmo_mut().joint.inline.as_mut() {
            inline.text = raw.to_owned();
        }
    }

    pub(in crate::shell_nsh) fn commit_joint_inline(
        &mut self,
        value: f64,
    ) -> Result<(), CommandError> {
        let Some(inline) = self.gizmo_mut().joint.inline.take() else {
            return Ok(());
        };
        if !value.is_finite() {
            return Err(CommandError::Refused("Joint value must be finite".into()));
        }
        let final_val = clean_zero(match inline.joint.bounds {
            Some((min, max))
                if inline.joint.kind == JointKind::Revolute && (max - min - 360.0).abs() < 1e-3 =>
            {
                min + (value - min).rem_euclid(360.0)
            }
            Some((min, max)) => value.clamp(min, max),
            None => value,
        });
        if (final_val - inline.joint.value).abs() < 1e-6 {
            return Ok(());
        }
        self.session_mut().begin_edit();
        self.session_mut().capture_motion_drag_checkpoint();
        let res = joint_gizmo::apply_motion_value(self, &inline.joint.target, final_val);
        if res.is_ok() {
            let param_name = match &inline.joint.target {
                JointDriveTarget::Parameter { name, .. } => Some(name.as_str()),
                JointDriveTarget::Mate { .. } => None,
            };
            self.session_mut()
                .sync_motion_param_to_authored_source(param_name, final_val);
        }
        self.session_mut().end_edit();
        if res.is_ok() {
            self.finish_fast_motion_edit(true);
        }
        res
    }
}
