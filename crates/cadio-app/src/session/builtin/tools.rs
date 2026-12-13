use super::*;

/// Canonical mirror plane choice for `ui.begin_mirror` and `task:mirror`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MirrorPlaneName {
    #[serde(alias = "XY")]
    Xy,
    #[serde(alias = "XZ")]
    Xz,
    #[default]
    #[serde(alias = "YZ")]
    Yz,
}

impl MirrorPlaneName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::Xz => "xz",
            Self::Yz => "yz",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Xy => "XY",
            Self::Xz => "XZ",
            Self::Yz => "YZ",
        }
    }

    pub fn normal(self) -> [f64; 3] {
        match self {
            Self::Xy => [0.0, 0.0, 1.0],
            Self::Xz => [0.0, 1.0, 0.0],
            Self::Yz => [1.0, 0.0, 0.0],
        }
    }
}

/// Parameters for `ui.begin_mirror`: open, update, commit, or cancel the `task:mirror` card.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginMirrorParams {
    /// Source body feature ID (defaults to current selection or latest body in the shell).
    #[serde(default)]
    pub id: Option<String>,
    /// Mirror plane (`xy`, `xz`, or `yz`); defaults to `yz`.
    #[serde(default)]
    pub plane: Option<MirrorPlaneName>,
    /// Signed offset along the mirror plane normal in document units; defaults to `0.0`.
    #[serde(default)]
    pub offset: Option<f64>,
    /// Optional name for the mirrored body feature.
    #[serde(default)]
    pub name: Option<String>,
    /// Commit `doc.mirror` atomically in one undoable step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active `task:mirror` card without mutating the document.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.begin_mirror`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginMirrorInfo {
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub plane: MirrorPlaneName,
    pub offset: f64,
    pub committed: bool,
}

/// Mode selection for `ui.begin_pattern` and `task:pattern`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PatternMode {
    #[default]
    #[serde(alias = "Linear")]
    Linear,
    #[serde(alias = "Circular")]
    Circular,
}

impl PatternMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Circular => "Circular",
        }
    }
}

/// Canonical axis selection for `ui.begin_pattern` and `task:pattern`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PatternAxis {
    #[default]
    #[serde(alias = "X")]
    X,
    #[serde(alias = "Y")]
    Y,
    #[serde(alias = "Z")]
    Z,
}

impl PatternAxis {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }

    pub fn vector(self) -> [f64; 3] {
        match self {
            Self::X => [1.0, 0.0, 0.0],
            Self::Y => [0.0, 1.0, 0.0],
            Self::Z => [0.0, 0.0, 1.0],
        }
    }
}

/// Parameters for `ui.begin_pattern`: open, update, commit, or cancel the `task:pattern` card.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginPatternParams {
    /// Pattern mode (`linear` or `circular`).
    #[serde(default)]
    pub mode: Option<PatternMode>,
    /// Toggle between `linear` and `circular` mode when `mode` is omitted.
    #[serde(default)]
    pub toggle_mode: bool,
    /// Source definition feature ID (defaults to current selection or latest body in the shell).
    #[serde(default)]
    pub definition: Option<String>,
    /// Pattern axis (`x`, `y`, or `z`).
    #[serde(default)]
    pub axis: Option<PatternAxis>,
    /// Number of instances (`>= 2`).
    #[serde(default)]
    pub count: Option<i64>,
    /// Spacing between consecutive instances for `linear` mode.
    #[serde(default)]
    pub spacing: Option<f64>,
    /// Total sweep angle in degrees for `circular` mode.
    #[serde(default)]
    pub angle_degrees: Option<f64>,
    /// Commit `doc.pattern_linear` or `doc.pattern_circular` atomically in one undoable step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active `task:pattern` card without mutating the document.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.begin_pattern`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginPatternInfo {
    pub active: bool,
    pub mode: PatternMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    pub axis: PatternAxis,
    pub count: i64,
    pub spacing: f64,
    pub angle_degrees: f64,
    pub committed: bool,
}

/// Interactive bevel mode for `ui.begin_chamfer` (`task:chamfer`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChamferMode {
    #[default]
    Symmetric,
    Asymmetric,
    DistanceAngle,
}

impl ChamferMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Symmetric => "Symmetric",
            Self::Asymmetric => "Asymmetric",
            Self::DistanceAngle => "Dist x Angle",
        }
    }
}

/// Parameters for `ui.begin_chamfer`: opens/updates/commits/cancels `task:chamfer`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginChamferParams {
    /// Target body feature id. Defaults to selected feature or last body when omitted.
    #[serde(default)]
    pub id: Option<String>,
    /// Chamfer mode (`symmetric`, `asymmetric`, or `distance_angle`).
    #[serde(default)]
    pub mode: Option<ChamferMode>,
    /// Explicit zero-based edge indices to chamfer.
    #[serde(default)]
    pub edges: Option<Vec<usize>>,
    /// Seed edge index used when propagating a tangent chain.
    #[serde(default)]
    pub seed_edge: Option<usize>,
    /// Expand selection across tangent-continuous edges from `seed_edge`.
    #[serde(default)]
    pub tangent_chain: Option<bool>,
    /// Chamfer setback distance (mm, `> 0.0`).
    #[serde(default)]
    pub distance: Option<f64>,
    /// First asymmetric setback distance along `face_a` (mm, `> 0.0`).
    #[serde(default)]
    pub distance_a: Option<f64>,
    /// Second asymmetric setback distance along the adjacent face (mm, `> 0.0`).
    #[serde(default)]
    pub distance_b: Option<f64>,
    /// Bevel angle in degrees (`0 < angle < 180`) for `distance_angle` mode.
    #[serde(default)]
    pub angle: Option<f64>,
    /// Optional reference face entity ID or 0-based index for asymmetric/distance-angle chamfer.
    #[serde(default)]
    pub face_a: Option<u64>,
    /// Commit `doc.chamfer` atomically in one undoable step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active `task:chamfer` card without mutating the document.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.begin_chamfer`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginChamferInfo {
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub mode: ChamferMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_edge: Option<usize>,
    pub tangent_chain: bool,
    pub distance: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_a: Option<u64>,
    pub committed: bool,
}

/// Parameters for `ui.begin_draft`: opens/updates/commits/cancels `task:draft`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginDraftParams {
    /// Target body feature id. Defaults to selected feature or last body when omitted.
    #[serde(default)]
    pub id: Option<String>,
    /// Zero-based face indices to draft.
    #[serde(default)]
    pub faces: Option<Vec<usize>>,
    /// Neutral plane (`xy`, `xz`, `yz`, or datum plane name).
    #[serde(default)]
    pub neutral_plane: Option<String>,
    /// Pull direction (`x`, `y`, `z`, or datum axis name).
    #[serde(default)]
    pub pull_direction: Option<String>,
    /// Draft angle in degrees (`> 0.0`, `< 45.0`).
    #[serde(default)]
    pub angle_degrees: Option<f64>,
    /// Commit `doc.draft` atomically in one undoable step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active `task:draft` card without mutating the document.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.begin_draft`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginDraftInfo {
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<usize>,
    pub neutral_plane: String,
    pub pull_direction: String,
    pub angle_degrees: f64,
    pub committed: bool,
}

/// Parameters for `ui.begin_loft`: opens/updates/commits/cancels `task:loft`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginLoftParams {
    /// Ordered list of profile/section feature ids to loft through.
    #[serde(default)]
    pub sections: Option<Vec<String>>,
    /// Optional start section tangent direction (`x`, `y`, `z`, datum, or `[dx, dy, dz]`).
    #[serde(default)]
    pub start_tangent: Option<DirectionRef>,
    /// Optional end section tangent direction (`x`, `y`, `z`, datum, or `[dx, dy, dz]`).
    #[serde(default)]
    pub end_tangent: Option<DirectionRef>,
    /// Start tangent scale factor (`> 0.0`).
    #[serde(default)]
    pub start_magnitude: Option<f64>,
    /// End tangent scale factor (`> 0.0`).
    #[serde(default)]
    pub end_magnitude: Option<f64>,
    /// Optional feature name for the created loft.
    #[serde(default)]
    pub name: Option<String>,
    /// Commit `doc.loft` atomically in one undoable step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active `task:loft` card without mutating the document.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.begin_loft`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginLoftInfo {
    pub active: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_tangent: Option<DirectionRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_tangent: Option<DirectionRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_magnitude: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_magnitude: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub committed: bool,
}

/// Interactive direct push-pull edit mode for `ui.begin_push_pull` (`task:push_pull`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PushPullMode {
    #[default]
    Offset,
    Move,
    Delete,
}

impl PushPullMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Offset => "Offset",
            Self::Move => "Move",
            Self::Delete => "Delete",
        }
    }
}

/// Parameters for `ui.begin_push_pull`: opens/updates/commits/cancels `task:push_pull`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginPushPullParams {
    /// Target body feature id. Defaults to selected feature or last solid body when omitted.
    #[serde(default)]
    pub id: Option<String>,
    /// Direct editing mode (`offset`, `move`, or `delete`).
    #[serde(default)]
    pub mode: Option<PushPullMode>,
    /// Selected face entity IDs or 0-based face indices.
    #[serde(default)]
    pub faces: Option<Vec<u64>>,
    /// Signed offset distance along outward face normals (for `offset` mode).
    #[serde(default)]
    pub distance: Option<f64>,
    /// Rigid 3D translation `[dx, dy, dz]` (for `move` mode).
    #[serde(default)]
    pub translation: Option<[f64; 3]>,
    /// Individual X translation delta override (for `move` mode).
    #[serde(default)]
    pub dx: Option<f64>,
    /// Individual Y translation delta override (for `move` mode).
    #[serde(default)]
    pub dy: Option<f64>,
    /// Individual Z translation delta override (for `move` mode).
    #[serde(default)]
    pub dz: Option<f64>,
    /// Commit `doc.offset_faces`, `doc.move_faces`, or `doc.delete_faces` in 1 undo step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active `task:push_pull` card without mutating the document.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.begin_push_pull`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginPushPullInfo {
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub mode: PushPullMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<u64>,
    pub distance: f64,
    pub translation: [f64; 3],
    pub committed: bool,
}

/// Parameters for `ui.config_draft`: inline `+ Config` creation in `CONFIGURATIONS`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigDraftParams {
    /// Open or focus the inline `+ Config` name input.
    #[serde(default)]
    pub open: Option<bool>,
    /// Draft configuration name.
    #[serde(default)]
    pub name: Option<String>,
    /// Commit `doc.set_configuration` snapshotting independent inputs and explicit overrides.
    #[serde(default)]
    pub commit: bool,
    /// Cancel inline configuration creation.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.config_draft`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigDraftInfo {
    pub active: bool,
    pub name: String,
    pub committed: bool,
}

pub(super) fn begin(commands: &mut Vec<Command>) {
    commands.extend([
        command::<BeginMirrorParams, BeginMirrorInfo>(
            "ui.begin_mirror",
            "Open, update, commit, or cancel the interactive Mirror task card",
            "Mirror",
            Group::System,
            None,
            |_, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                let offset = params.offset.unwrap_or(0.0);
                if !offset.is_finite() {
                    return Err(CommandError::Refused(
                        "mirror offset must be finite".to_owned(),
                    ));
                }
                Ok(BeginMirrorInfo {
                    active: !params.cancel,
                    id: params.id.filter(|_| !params.cancel),
                    name: params
                        .name
                        .filter(|s| !params.cancel && !s.trim().is_empty()),
                    plane: params.plane.unwrap_or_default(),
                    offset: if params.cancel { 0.0 } else { offset },
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<BeginPatternParams, BeginPatternInfo>(
            "ui.begin_pattern",
            "Open, update, commit, or cancel the interactive Pattern task card",
            "Pattern",
            Group::System,
            None,
            |_, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                let count = params.count.unwrap_or(3);
                if count < 2 {
                    return Err(CommandError::Refused(
                        "pattern count must be at least 2".to_owned(),
                    ));
                }
                let spacing = params.spacing.unwrap_or(25.0);
                if !spacing.is_finite() || spacing <= 0.0 {
                    return Err(CommandError::Refused(
                        "pattern spacing must be positive and finite".to_owned(),
                    ));
                }
                let angle_degrees = params.angle_degrees.unwrap_or(360.0);
                if !angle_degrees.is_finite() || angle_degrees.abs() <= 1e-9 {
                    return Err(CommandError::Refused(
                        "pattern angle_degrees must be non-zero and finite".to_owned(),
                    ));
                }
                if params.cancel {
                    return Ok(BeginPatternInfo {
                        active: false,
                        mode: params.mode.unwrap_or_default(),
                        definition: None,
                        axis: params.axis.unwrap_or_default(),
                        count,
                        spacing,
                        angle_degrees,
                        committed: false,
                    });
                }
                Ok(BeginPatternInfo {
                    active: true,
                    mode: params.mode.unwrap_or_default(),
                    definition: params.definition,
                    axis: params.axis.unwrap_or_default(),
                    count,
                    spacing,
                    angle_degrees,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<BeginChamferParams, BeginChamferInfo>(
            "ui.begin_chamfer",
            "Open, update, commit, or cancel the interactive Chamfer task card",
            "Chamfer",
            Group::System,
            None,
            |_, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                let distance = params.distance.unwrap_or(1.5);
                if !distance.is_finite() || distance <= 0.0 {
                    return Err(CommandError::Refused(
                        "chamfer distance must be positive and finite".to_owned(),
                    ));
                }
                if let Some(d_a) = params.distance_a
                    && (!d_a.is_finite() || d_a <= 0.0)
                {
                    return Err(CommandError::Refused(
                        "chamfer distance_a must be positive and finite".to_owned(),
                    ));
                }
                if let Some(d_b) = params.distance_b
                    && (!d_b.is_finite() || d_b <= 0.0)
                {
                    return Err(CommandError::Refused(
                        "chamfer distance_b must be positive and finite".to_owned(),
                    ));
                }
                if let Some(angle) = params.angle
                    && (!angle.is_finite() || angle <= 0.0 || angle >= 180.0)
                {
                    return Err(CommandError::Refused(
                        "chamfer angle must be in (0, 180) degrees".to_owned(),
                    ));
                }
                let mode = params.mode.unwrap_or_default();
                if params.cancel {
                    return Ok(BeginChamferInfo {
                        active: false,
                        mode,
                        distance,
                        ..Default::default()
                    });
                }
                Ok(BeginChamferInfo {
                    active: true,
                    id: params.id,
                    mode,
                    edges: params.edges.unwrap_or_default(),
                    seed_edge: params.seed_edge,
                    tangent_chain: params.tangent_chain.unwrap_or(false),
                    distance,
                    distance_a: params.distance_a,
                    distance_b: params.distance_b,
                    angle: params.angle,
                    face_a: params.face_a,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<BeginDraftParams, BeginDraftInfo>(
            "ui.begin_draft",
            "Open, update, commit, or cancel the interactive Draft task card",
            "Draft",
            Group::System,
            None,
            |_, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                let angle_degrees = params.angle_degrees.unwrap_or(5.0);
                if !angle_degrees.is_finite() || angle_degrees <= 0.0 || angle_degrees >= 45.0 {
                    return Err(CommandError::Refused(
                        "draft angle_degrees must be in (0, 45) degrees".to_owned(),
                    ));
                }
                let neutral_plane = params.neutral_plane.unwrap_or_else(|| "xy".to_owned());
                let pull_direction = params.pull_direction.unwrap_or_else(|| "z".to_owned());
                if params.cancel {
                    return Ok(BeginDraftInfo {
                        active: false,
                        id: None,
                        faces: Vec::new(),
                        neutral_plane,
                        pull_direction,
                        angle_degrees,
                        committed: false,
                    });
                }
                Ok(BeginDraftInfo {
                    active: true,
                    id: params.id,
                    faces: params.faces.unwrap_or_default(),
                    neutral_plane,
                    pull_direction,
                    angle_degrees,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<BeginLoftParams, BeginLoftInfo>(
            "ui.begin_loft",
            "Open, update, commit, or cancel the interactive Loft task card",
            "Loft",
            Group::System,
            None,
            |_, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                if let Some(m) = params.start_magnitude
                    && (!m.is_finite() || m <= 0.0)
                {
                    return Err(CommandError::Refused(
                        "loft start_magnitude must be positive and finite".to_owned(),
                    ));
                }
                if let Some(m) = params.end_magnitude
                    && (!m.is_finite() || m <= 0.0)
                {
                    return Err(CommandError::Refused(
                        "loft end_magnitude must be positive and finite".to_owned(),
                    ));
                }
                if params.cancel {
                    return Ok(BeginLoftInfo {
                        active: false,
                        ..Default::default()
                    });
                }
                Ok(BeginLoftInfo {
                    active: true,
                    sections: params.sections.unwrap_or_default(),
                    start_tangent: params.start_tangent,
                    end_tangent: params.end_tangent,
                    start_magnitude: params.start_magnitude,
                    end_magnitude: params.end_magnitude,
                    name: params.name,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<BeginPushPullParams, BeginPushPullInfo>(
            "ui.begin_push_pull",
            "Open, update, commit, or cancel the interactive Direct Push-Pull task card",
            "Direct",
            Group::System,
            None,
            |_, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                let distance = params.distance.unwrap_or(1.0);
                if !distance.is_finite() {
                    return Err(CommandError::Refused(
                        "offset distance must be finite".to_owned(),
                    ));
                }
                let mut translation = params.translation.unwrap_or([0.0, 0.0, 1.0]);
                if let Some(dx) = params.dx {
                    translation[0] = dx;
                }
                if let Some(dy) = params.dy {
                    translation[1] = dy;
                }
                if let Some(dz) = params.dz {
                    translation[2] = dz;
                }
                if translation.iter().any(|v| !v.is_finite()) {
                    return Err(CommandError::Refused(
                        "translation coordinates must be finite".to_owned(),
                    ));
                }
                let mode = params.mode.unwrap_or_default();
                if params.cancel {
                    return Ok(BeginPushPullInfo {
                        active: false,
                        id: None,
                        mode,
                        faces: Vec::new(),
                        distance,
                        translation,
                        committed: false,
                    });
                }
                Ok(BeginPushPullInfo {
                    active: true,
                    id: params.id,
                    mode,
                    faces: params.faces.unwrap_or_default(),
                    distance,
                    translation,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<ConfigDraftParams, ConfigDraftInfo>(
            "ui.config_draft",
            "Open, edit, commit, or cancel inline configuration creation",
            "+ Config",
            Group::System,
            None,
            |_, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                if params.cancel {
                    return Ok(ConfigDraftInfo {
                        active: false,
                        name: String::new(),
                        committed: false,
                    });
                }
                Ok(ConfigDraftInfo {
                    active: params.open.unwrap_or(true),
                    name: params.name.unwrap_or_default(),
                    committed: false,
                })
            },
        )
        .off_tile(),
    ]);
}
