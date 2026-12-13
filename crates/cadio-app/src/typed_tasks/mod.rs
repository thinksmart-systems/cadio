//! Desktop task commands merge and validate parameters before evaluating geometry.
use crate::session::{CallOutcome, CommandError, Session};
use serde_json::{Value, json};
mod assembly;
mod chamfer;
mod draft;
mod loft;
mod mirror;
pub(crate) use assembly::MateWizardState;
mod pattern;
mod preview;
pub(crate) use preview::preview_tone;
mod push_pull;
/// Interactive Mirror task card state mounted in `task:mirror`.
#[derive(Clone, Debug)]
pub(crate) struct MirrorTaskState {
    pub id: Option<String>,
    pub plane: crate::session::builtin::MirrorPlaneName,
    pub offset: f64,
    pub name: Option<String>,
}

impl MirrorTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginMirrorInfo {
        crate::session::builtin::BeginMirrorInfo {
            active: true,
            id: self.id.clone(),
            name: self.name.clone(),
            plane: self.plane,
            offset: self.offset,
            committed: false,
        }
    }
}

/// Interactive Pattern task card state mounted in `task:pattern`.
#[derive(Clone, Debug)]
pub(crate) struct PatternTaskState {
    pub mode: crate::session::builtin::PatternMode,
    pub definition: Option<String>,
    pub axis: crate::session::builtin::PatternAxis,
    pub count: i64,
    pub spacing: f64,
    pub angle_degrees: f64,
}

impl PatternTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginPatternInfo {
        crate::session::builtin::BeginPatternInfo {
            active: true,
            mode: self.mode,
            definition: self.definition.clone(),
            axis: self.axis,
            count: self.count,
            spacing: self.spacing,
            angle_degrees: self.angle_degrees,
            committed: false,
        }
    }
}

/// Interactive Chamfer task card state mounted in `task:chamfer`.
#[derive(Clone, Debug)]
pub(crate) struct ChamferTaskState {
    pub id: Option<String>,
    pub mode: crate::session::builtin::ChamferMode,
    pub edges: Vec<usize>,
    pub seed_edge: Option<usize>,
    pub tangent_chain: bool,
    pub distance: f64,
    pub distance_a: f64,
    pub distance_b: f64,
    pub angle: f64,
    pub face_a: Option<u64>,
}

impl ChamferTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginChamferInfo {
        crate::session::builtin::BeginChamferInfo {
            active: true,
            id: self.id.clone(),
            mode: self.mode,
            edges: self.edges.clone(),
            seed_edge: self.seed_edge,
            tangent_chain: self.tangent_chain,
            distance: self.distance,
            distance_a: (self.mode == crate::session::builtin::ChamferMode::Asymmetric)
                .then_some(self.distance_a),
            distance_b: (self.mode == crate::session::builtin::ChamferMode::Asymmetric)
                .then_some(self.distance_b),
            angle: (self.mode == crate::session::builtin::ChamferMode::DistanceAngle)
                .then_some(self.angle),
            face_a: self.face_a,
            committed: false,
        }
    }
}

/// Interactive Draft task card state mounted in `task:draft`.
#[derive(Clone, Debug)]
pub(crate) struct DraftTaskState {
    pub id: Option<String>,
    pub faces: Vec<usize>,
    pub neutral_plane: String,
    pub pull_direction: String,
    pub angle_degrees: f64,
}

impl DraftTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginDraftInfo {
        crate::session::builtin::BeginDraftInfo {
            active: true,
            id: self.id.clone(),
            faces: self.faces.clone(),
            neutral_plane: self.neutral_plane.clone(),
            pull_direction: self.pull_direction.clone(),
            angle_degrees: self.angle_degrees,
            committed: false,
        }
    }
}

/// Interactive Loft task card state mounted in `task:loft`.
#[derive(Clone, Debug)]
pub(crate) struct LoftTaskState {
    pub sections: Vec<String>,
    pub start_tangent: Option<cadio_model::commands::DirectionRef>,
    pub end_tangent: Option<cadio_model::commands::DirectionRef>,
    pub start_magnitude: f64,
    pub end_magnitude: f64,
    pub name: Option<String>,
}

/// Interactive Push-Pull task card state mounted in `task:push_pull`.
#[derive(Clone, Debug)]
pub(crate) struct PushPullTaskState {
    pub id: Option<String>,
    pub mode: crate::session::builtin::PushPullMode,
    pub faces: Vec<u64>,
    pub distance: f64,
    pub translation: [f64; 3],
}

impl PushPullTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginPushPullInfo {
        crate::session::builtin::BeginPushPullInfo {
            active: true,
            id: self.id.clone(),
            mode: self.mode,
            faces: self.faces.clone(),
            distance: self.distance,
            translation: self.translation,
            committed: false,
        }
    }
}

impl LoftTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginLoftInfo {
        crate::session::builtin::BeginLoftInfo {
            active: true,
            sections: self.sections.clone(),
            start_tangent: self.start_tangent.clone(),
            end_tangent: self.end_tangent.clone(),
            start_magnitude: Some(self.start_magnitude),
            end_magnitude: Some(self.end_magnitude),
            name: self.name.clone(),
            committed: false,
        }
    }
}

#[cfg(feature = "nsh-workbench")]
#[derive(Clone)]
pub(crate) struct FieldDraft {
    pub text: String,
    pub error: Option<String>,
}

/// A draft may block Apply only while its parameter belongs to this mode.
#[cfg(feature = "nsh-workbench")]
pub(crate) fn field_in_mode(command: &str, mode: &str, key: &str) -> bool {
    match (command, key) {
        ("ui.begin_push_pull" | "ui.begin_chamfer", "mode") => false,
        ("ui.begin_push_pull", "distance") => mode == "offset",
        ("ui.begin_push_pull", "dx" | "dy" | "dz" | "translation") => mode == "move",
        ("ui.begin_chamfer", "face_a") => mode != "symmetric",
        ("ui.begin_chamfer", "distance_a" | "distance_b") => mode == "asymmetric",
        ("ui.begin_chamfer", "angle") => mode == "distance_angle",
        ("ui.begin_chamfer", "distance") => mode != "asymmetric",
        _ => true,
    }
}

#[derive(Clone, Default)]
pub(crate) struct TypedTasks {
    #[cfg(feature = "nsh-workbench")]
    pub(crate) inputs: std::collections::BTreeMap<String, FieldDraft>,
    pub(crate) mate_wizard: Option<MateWizardState>,
    pub(crate) config_draft: Option<String>,
    pub(crate) mirror_task: Option<MirrorTaskState>,
    pub(crate) pattern_task: Option<PatternTaskState>,
    pub(crate) chamfer_task: Option<ChamferTaskState>,
    pub(crate) draft_task: Option<DraftTaskState>,
    pub(crate) loft_task: Option<LoftTaskState>,
    pub(crate) push_pull_task: Option<PushPullTaskState>,
}
pub(crate) trait Host {
    fn session(&self) -> &Session;
    fn session_mut(&mut self) -> &mut Session;
    fn clear_parameter_edit(&mut self) {}
    fn run(&mut self, id: &str, params: Value) -> Result<CallOutcome, CommandError>;
    fn clear_other_tasks(&mut self);
    fn default_task_body_id(&self) -> Option<String> {
        self.session()
            .selected_feature_id()
            .and_then(|id| {
                self.session()
                    .computed_features()
                    .iter()
                    .find(|f| f.id == id && f.body.is_some() && !f.suppressed)
                    .map(|f| f.id.clone())
            })
            .or_else(|| {
                self.session()
                    .computed_features()
                    .iter()
                    .rev()
                    .find(|f| f.body.is_some() && !f.suppressed)
                    .map(|f| f.id.clone())
            })
    }

    fn is_loft_section_feature(&self, id: &str) -> bool {
        self.session().features().iter().any(|f| {
            f.id == id
                && f.recipe.as_ref().is_some_and(|r| {
                    matches!(
                        r.command.as_str(),
                        cadio_model::commands::CREATE_PROFILE
                            | "doc.create_body"
                            | "doc.create_cylinder"
                            | "doc.create_slot"
                    )
                })
        })
    }
}
impl TypedTasks {
    fn replace_task(&mut self, host: &mut impl Host) {
        self.cancel_mate_wizard(host.session_mut());
        host.clear_other_tasks();
        *self = Self::default();
    }

    pub(crate) fn run(
        &mut self,
        host: &mut impl Host,
        id: &str,
        params: &Value,
    ) -> Result<CallOutcome, CommandError> {
        match id {
            "ui.mate_wizard" => self.apply_mate_wizard(host, params),
            "ui.config_draft" => self.apply_config_draft(host, params),
            "ui.begin_mirror" => self.apply_begin_mirror(host, params),
            "ui.begin_pattern" => self.apply_begin_pattern(host, params),
            "ui.begin_chamfer" => self.apply_begin_chamfer(host, params),
            "ui.begin_draft" => self.apply_begin_draft(host, params),
            "ui.begin_loft" => self.apply_begin_loft(host, params),
            "ui.begin_push_pull" => self.apply_begin_push_pull(host, params),
            _ => Err(CommandError::UnknownCommand(id.into())),
        }
    }
    #[cfg(feature = "nsh-workbench")]
    pub(crate) fn active(&self) -> Option<(&'static str, Value)> {
        if let Some(w) = &self.mate_wizard {
            return Some(("ui.mate_wizard", json!(w.info())));
        }
        if let Some(name) = &self.config_draft {
            return Some(("ui.config_draft", json!({"name":name,"active":true})));
        }
        if let Some(t) = &self.mirror_task {
            return Some(("ui.begin_mirror", json!(t.info())));
        }
        if let Some(t) = &self.pattern_task {
            return Some(("ui.begin_pattern", json!(t.info())));
        }
        if let Some(t) = &self.chamfer_task {
            return Some(("ui.begin_chamfer", json!(t.info())));
        }
        if let Some(t) = &self.draft_task {
            return Some(("ui.begin_draft", json!(t.info())));
        }
        if let Some(t) = &self.loft_task {
            return Some(("ui.begin_loft", json!(t.info())));
        }
        if let Some(t) = &self.push_pull_task {
            let mut info = json!(t.info());
            for (axis, delta) in ["dx", "dy", "dz"].into_iter().zip(t.translation) {
                info[axis] = json!(delta);
            }
            return Some(("ui.begin_push_pull", info));
        }
        None
    }
}
