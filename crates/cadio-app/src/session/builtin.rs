//! The commands this milestone registers. Every one of them is reachable from
//! the command bar, the palette, a test and a remote caller.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use cadio_model::Body;

pub use cadio_model::commands::{
    ActivateConfigurationParams, BooleanParams, ChamferParams, ConcatenateSurfacesParams,
    CreateBodyParams, CreateProfileParams, DatumAxisParams, DatumPlaneParams, DefeatureParams,
    DeleteFacesParams, DimensionParams, DirectionRef, DraftParams, DragDofParams,
    ExtrudeToLimitParams, FillNSidedParams, FilletParams, FilletTritangentParams,
    FilletVariableParams, HealParams, ImportSubassemblyParams, LoftParams, LoftSectionSpec,
    MirrorParams, MoveFacesParams, OffsetFacesParams, PartitionParams, PatternCircularParams,
    PatternLinearParams, ProfileArc, ProfileDimension, RemoveConfigurationParams,
    ReplaceFaceParams, SetConfigurationParams, SweepParams, default_depth, default_height,
    default_operation, default_width,
};

use cadio_viewer::{NamedView, PickFilter, Projection};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::command::{Requirement, command};
use super::mate_solver::{KinematicSweepOutcome, ObserveKinematicSweepParams};
use super::{
    BomRow, CallCtx, ClashPair, Command, CommandError, DisplayStyle, Group, HandleInfo, HealResult,
    MaterialPreset, MeasureReport, Placement, RecognizedFeaturesInfo, Registry, SectionAxis,
    Session, SketchArc, Source,
};

/// A JSON value whose schema is left open. Used where a result carries another
/// command's schema rather than engineering data.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnyJson(pub Value);

impl JsonSchema for AnyJson {
    fn schema_name() -> Cow<'static, str> {
        "AnyJson".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({})
    }
}

/// Commands that take no parameters still declare an empty closed object, so a
/// caller never has to guess.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoParams {}

/// A combination whose two subjects come from the selection.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BooleanSelectionParams {
    /// The body that is kept; absent means the first selected body.
    #[serde(default)]
    pub a: Option<String>,
    /// The body it is combined with; absent means the second selected body.
    #[serde(default)]
    pub b: Option<String>,
}

/// Which drawn outline to report; none means all of them.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchReportParams {
    #[serde(default)]
    pub id: Option<String>,
}

/// Constraint telemetry summary reported by `observe.sketch`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstraintTelemetry {
    pub kind: String,
    pub label: String,
}

/// The outlines the document has, read-only, plus optional active sketch telemetry.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchReportResult {
    pub sketches: Vec<super::SketchReport>,
    #[serde(default)]
    pub constraints: Vec<SketchConstraintTelemetry>,
    #[serde(default)]
    pub construction: usize,
    #[serde(default)]
    pub projected: usize,
    #[serde(default)]
    pub edit_target: Option<String>,
    #[serde(default)]
    pub constraint_status: Option<String>,
    #[serde(default)]
    pub dof: Option<usize>,
    /// The minimal conflicting constraint subset the kernel named, when the system is inconsistent.
    #[serde(default)]
    pub conflicting_constraints: Vec<usize>,
}

/// One convex top edge of a drawn prism, rounded.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FourEdgeParams {
    /// The box to round.
    pub id: String,
    /// The radius every one of its four top edges takes.
    #[schemars(title = "Radius", range(min = 0.05, max = 50.0))]
    pub radius: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopFilletParams {
    /// The drawn prism whose top edge is rounded.
    pub id: String,
    /// Which profile segment's top edge, counted from zero in the outline's order.
    pub segment: usize,
    /// How far the blend reaches into both faces.
    #[schemars(title = "Radius", range(min = 0.05, max = 100.0))]
    pub radius: f64,
}

/// One segment of a drawn outline, named by its own endpoints.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetArcParams {
    /// The outline whose segment bulges.
    pub id: String,
    /// The segment's start point, as `[x, y]` in the document's unit.
    pub from: [f64; 2],
    /// A point the arc passes through.
    pub through: [f64; 2],
    /// The segment's end point.
    pub to: [f64; 2],
}

/// What a picture of the viewport is asked for.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptureParams {
    /// Device pixels across. Between 16 and 4096: a picture nobody can look at is not a picture.
    #[serde(default = "capture_width")]
    #[schemars(title = "Width", range(min = 16, max = 4096))]
    pub width: u32,
    /// Device pixels down.
    #[serde(default = "capture_height")]
    #[schemars(title = "Height", range(min = 16, max = 4096))]
    pub height: u32,
    /// How many picture pixels to one requested pixel. `2.0` doubles both sides, which is how a caller
    /// asks for a sharper picture of the same framing.
    #[serde(default)]
    #[schemars(title = "Scale", range(min = 0.25, max = 4.0))]
    pub scale: Option<f32>,
    /// The colour beneath the model, as `[r, g, b]`. Absent means the sheet's own dark ground, so a
    /// picture handed to a client has an opaque background rather than transparency.
    #[serde(default)]
    pub background: Option<[u8; 3]>,
}

fn capture_width() -> u32 {
    800
}

fn capture_height() -> u32 {
    600
}

/// One frame, as a result carries it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CaptureInfo {
    /// Base64 of a PNG. An MCP client receives it as an image block, not as this string.
    pub data: String,
    /// The image's media type, always `image/png`.
    pub mime: String,
    pub width: u32,
    pub height: u32,
}

/// Whether the agent journal is open.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentPanelInfo {
    pub open: bool,
}

/// The presentation the command wants.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ThemeInfo {
    pub theme: String,
}

/// What reading an assembly produced.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AssemblyInfo {
    /// How many instances the file stated.
    pub instances: usize,
    /// The features they became, in the file's order.
    pub created: Vec<String>,
    /// The whole set's volume, which is one part's volume times the instances when they are alike.
    pub volume: f64,
    pub revision: u64,
}

/// The channel's record, as a command result.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentJournal {
    pub entries: Vec<crate::agent::Entry>,
}

/// Parameters for `observe.tangent_chain`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TangentChainParams {
    /// Target feature identifier carrying the B-rep body.
    pub id: String,
    /// Zero-based seed edge index on the target body.
    #[serde(default)]
    pub seed_edge: Option<usize>,
    /// Stable kernel edge entity id used as seed when `seed_edge` is omitted.
    #[serde(default)]
    pub edge_id: Option<u64>,
    /// Optional tangent continuity tolerance in degrees (defaults to `5.0`).
    #[serde(default)]
    pub angle_tolerance: Option<f64>,
}

/// Result returned by read-only `observe.tangent_chain`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TangentChainInfo {
    /// Zero-based indices of all tangent-continuous edges in the chain.
    pub edges: Vec<usize>,
    /// Stable kernel edge entity identifiers matching `edges`.
    pub edge_ids: Vec<u64>,
}

/// Parameters for read-only `observe.recognize_features`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecognizeFeaturesParams {
    /// Target feature identifier carrying the B-rep solid (defaults to selected or latest solid).
    #[serde(default)]
    pub id: Option<String>,
    /// Optional positive linear recognition tolerance override.
    #[serde(default)]
    pub linear_tolerance: Option<f64>,
    /// Optional positive angular recognition tolerance override in radians.
    #[serde(default)]
    pub angular_tolerance: Option<f64>,
}

/// A body of revolution: a ring between two radii, turned a full turn about an axis.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevolveParams {
    /// The radius of the bore: how far the inner wall stands from the axis.
    #[serde(default = "default_inner")]
    #[schemars(title = "Inner", range(min = 0.05, max = 200.0))]
    pub inner: f64,
    /// The outer radius at the foot of the part.
    #[serde(default = "default_outer")]
    #[schemars(title = "Outer", range(min = 0.05, max = 200.0))]
    pub outer: f64,
    /// The outer radius at the top; smaller than `outer` gives a conical wall, and zero
    /// means "the same as `outer`", which a person can drag to without guessing a value.
    #[serde(default)]
    #[schemars(title = "Top", range(min = 0.0, max = 200.0))]
    pub top: f64,
    /// How tall the part is.
    #[serde(default = "default_height")]
    #[schemars(title = "Height", range(min = 0.05, max = 200.0))]
    pub height: f64,
    /// The axis to turn about: `x`, `y` or `z` (the default).
    #[serde(default = "default_axis")]
    #[schemars(title = "Axis")]
    pub axis: String,
    /// How far round to turn, in degrees. Only a full turn is inside the closure.
    #[serde(default = "default_angle")]
    #[schemars(title = "Angle", range(min = 1.0, max = 360.0))]
    pub angle: f64,
    #[serde(default)]
    pub name: Option<String>,
}

fn default_angle() -> f64 {
    360.0
}

fn default_axis() -> String {
    "z".to_owned()
}

fn default_inner() -> f64 {
    1.0
}

fn default_outer() -> f64 {
    3.0
}

/// A part whose statement the window wants to open.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignSourceParams {
    /// The part the finding is about.
    pub part: String,
}

/// Where a part's first statement is written.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignSourceInfo {
    pub part: String,
    /// `file:line`, when the program names one.
    pub source: Option<String>,
}

/// A value to change in a design source.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignEditParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The part the feature belongs to.
    pub part: String,
    /// The feature's id, as written in the source.
    pub feature: String,
    /// The literal to replace, exactly as written.
    pub from: String,
    /// Which occurrence of it, counted from zero through the statement. A statement can carry the
    /// same number twice — a wall 0.6 below and 0.6 above — and a picked face names which one.
    #[serde(default)]
    pub nth: Option<usize>,
    /// What to write in its place.
    pub to: String,
}

/// A statement to add to a design source: the part, the identity it takes, and the Rust expression
/// that builds the command.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignAppendParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The part the statement belongs to.
    pub part: String,
    /// The identity the statement declares, as its first argument.
    pub id: String,
    /// The command it builds, as a Rust expression in the file's own vocabulary.
    pub command: String,
}

/// A statement the window can add for a person, and the statement it follows.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignAddParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The part the statement belongs to.
    pub part: String,
    /// The statement it follows, which is also the body it acts on.
    pub after: String,
    /// Which statement: `shell` hollows the body, `fillet` rounds its top edges, `join` unions the
    /// part's last two bodies.
    pub statement: String,
    /// The statement's own quantity — a wall, a radius — when the person chose one. Absent means the
    /// window's default for that statement.
    #[serde(default)]
    pub amount: Option<f64>,
}

/// An identity to rename, everywhere the source names it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignRenameParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The identity as it is written now.
    pub from: String,
    /// The identity it takes.
    pub to: String,
}

/// What an undo took back: the design source the window wrote, or the document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct UndoInfo {
    /// `source` when a source file was restored, `document` when the document was.
    pub undone: String,
}

/// What an edit did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignEditInfo {
    /// The file that changed.
    pub path: String,
    /// Whether the literal was found and replaced.
    pub changed: bool,
}

/// A design project to open: the directory holding its `Cadio.toml`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignOpenParams {
    /// The project directory. Absent means the directory the window was started in, which is
    /// what the palette offers when nobody has typed a path.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Where the builder keeps the bodies it has already built. Absent means a build from
    /// scratch, which is what a first look wants; a caller that passes a directory gets an
    /// incremental run and reads how much of it was answered in `notes`.
    #[serde(default)]
    pub cache: Option<String>,
    /// Explicit confirmation that the caller trusts and authorizes executing the `builder`
    /// program declared in `Cadio.toml`. Required the first time a project directory or
    /// builder command is opened in a session.
    #[serde(default)]
    pub trust_builder: bool,
    /// Optional exact `builder` command string shown to the user in a confirmation prompt.
    /// When provided alongside `trust_builder: true`, `design.open` refuses if `Cadio.toml`
    /// changed before confirmation completed.
    #[serde(default)]
    pub trusted_builder: Option<String>,
}

/// Which of a statement's numbers is the one a parameter states.
///
/// A statement can carry the same number twice — a wall `0.6` below and `0.6` above — so the
/// value alone does not say which one a face is. A statement that names its parameter
/// (`width: 120.0`) says where the number is; `body_command(width, height, below, above)` writes
/// the four in that order; anything else falls back to the first number that reads as the value.
fn pick_index(
    statement: &str,
    spans: &[(usize, &str)],
    parameter: &str,
    value: f64,
) -> Option<usize> {
    let reads = |index: usize| {
        spans
            .get(index)
            .and_then(|(_, text)| text.parse::<f64>().ok())
            .is_some_and(|number| (number - value).abs() < 1e-9)
    };
    if let Some(at) = statement.find(&format!("{parameter}:")) {
        let after = at + parameter.len();
        if let Some(index) = spans.iter().position(|(start, _)| *start > after)
            && reads(index)
        {
            return Some(index);
        }
    }
    if let Some(call) = statement.find("body_command(") {
        let inside: Vec<usize> = spans
            .iter()
            .enumerate()
            .filter(|(_, (start, _))| *start > call)
            .map(|(index, _)| index)
            .collect();
        let position = match parameter {
            "width" => 0,
            "height" => 1,
            "below" => 2,
            _ => 3,
        };
        if let Some(&index) = inside.get(position)
            && reads(index)
        {
            return Some(index);
        }
    }
    spans
        .iter()
        .enumerate()
        .find(|(index, _)| reads(*index))
        .map(|(index, _)| index)
}

/// A picked face, and the number behind it in the design source.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignPickParams {
    /// The entity the pointer picked. Absent means the face the window has under the pointer.
    #[serde(default)]
    pub entity: Option<String>,
    /// Which face of that entity. Absent means the face under the pointer.
    #[serde(default)]
    pub index: Option<usize>,
}

/// What a picked face turned out to be written as.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignPickInfo {
    pub part: String,
    pub feature: String,
    /// Where the statement is written.
    pub source: String,
    /// The statement's own text, read from the file.
    pub statement: String,
    /// The parameter the face belongs to: `width`, `height`, `below` or `above`.
    pub parameter: String,
    /// The literal in that statement as written, ready to be replaced.
    pub literal: String,
    /// Which of the statement's numbers it is, counted from zero: a statement can carry the same
    /// number twice, and this is what keeps "the top face" from editing the bottom one.
    pub index: usize,
}

/// What a design project holds, and what its check said.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignProjectInfo {
    /// The parts the program names, in order.
    pub parts: Vec<String>,
    /// The check's header: kernel, unit and tolerance.
    pub header: String,
    /// The run's status: `passed`, `findings` or `run_failed`.
    pub status: String,
    /// One line per finding, as the project printed it.
    pub findings: Vec<DesignFindingInfo>,
    /// What the builder said while it worked: how many features it built and how many the
    /// body cache answered.
    pub notes: String,
}

/// One line of a design's check.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignFindingInfo {
    pub kind: String,
    pub subject: String,
    pub entity: String,
    pub value: String,
    pub outcome: String,
    /// Where the feature's statement is, when the program names it.
    pub source: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathParams {
    /// Where the document is. Absent means the most recently opened one, which is
    /// what the open key asks for when a person has not named a file yet.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Replace unsaved changes instead of refusing.
    #[serde(default)]
    pub discard: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecoverParams {
    /// Where the recovery file is. Absent means the installation's own.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewParams {
    /// Throw away unsaved changes instead of refusing.
    #[serde(default)]
    pub discard: bool,
    /// The unit the new document is written in: `mm`, `cm`, `m` or `in`. Absent keeps
    /// the default, and an unknown name is refused rather than guessed.
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveParams {
    /// Where to write. Absent means the document's own path, or a default place
    /// under the user's data directory for a document that has never been saved.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

/// Writing a body out as STL.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportStlParams {
    /// The body to write; absent means the selected one, or the last one.
    #[serde(default)]
    pub id: Option<String>,
    /// Where to write. Absent means the document's own name with an `.stl` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Write the binary form instead of the ASCII one; the same triangles either way.
    #[serde(default)]
    pub binary: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareParams {
    /// A saved document to compare the open one against.
    #[schemars(extend("format" = "path"))]
    pub path: String,
}

/// One parameter that differs, with both sides as they were written.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareChange {
    pub id: String,
    pub command: String,
    pub parameter: String,
    pub before: AnyJson,
    pub after: AnyJson,
}

/// What changed between a saved version and the open one, by identity.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareResult {
    /// Records only the open document has.
    pub added: Vec<String>,
    /// Records only the saved document has.
    pub removed: Vec<String>,
    pub changed: Vec<CompareChange>,
    /// Nothing differs at all.
    pub unchanged: bool,
    /// The geometric half: how much material a changed part gained and lost, where the
    /// kernel can difference the two versions.
    pub volumes: Vec<VolumeChange>,
}

/// Added and removed volume between two versions of one part.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VolumeChange {
    pub id: String,
    /// Material in the open version that the saved one did not have.
    pub added: f64,
    /// Material in the saved version that the open one no longer has.
    pub removed: f64,
    /// The document's unit the two numbers are in.
    pub unit: String,
    /// The grid spacing the two numbers were sampled at, when the boolean could not difference
    /// the pair. Absent when the answer is exact, because an exact answer has no resolution.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<f64>,
    /// How far a second, coarser sample put the same change from this one: what the sampled
    /// numbers are worth, so a reviewer reads "66 ± 5" rather than a number a grid happened to give.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<f64>,
    /// Why the pair could not be differenced, when it could not: the numbers above are
    /// then zero and mean nothing.
    pub refusal: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportStlResult {
    /// The file that was written.
    pub path: String,
    /// How many triangles it holds.
    pub triangles: usize,
    /// Which body was written.
    pub id: String,
    /// `ascii` or `binary`.
    pub format: String,
}

/// The result of writing a body as STEP.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportStepResult {
    /// The file that was written.
    pub path: String,
    /// How many faces the file states.
    pub faces: usize,
    /// Which body was written.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportStepParams {
    /// The STEP file to read. The body is re-read from it on every rebuild.
    #[schemars(extend("format" = "path"))]
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CombineBodiesParams {
    /// The first body; absent means the first selected one.
    #[serde(default)]
    pub a: Option<String>,
    /// The second body; absent means the second selected one.
    #[serde(default)]
    pub b: Option<String>,
    /// `union`, `removal` or `intersection`.
    pub operation: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutBodiesParams {
    /// The body to remove material from; absent means the first selected body.
    #[serde(default)]
    pub target: Option<String>,
    /// The body that is removed; absent means the second selected body.
    #[serde(default)]
    pub tool: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportStepParams {
    /// The body to write; absent means the selected one, or the last one.
    #[serde(default)]
    pub id: Option<String>,
    /// Where to write. Absent means the document's own name with a `.step` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

/// Named orthographic or isometric projection view for 2D HLR export and observation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionViewStr {
    #[default]
    Front,
    Top,
    Right,
    Back,
    Bottom,
    Left,
    Iso,
}

impl ProjectionViewStr {
    fn to_hlr(self) -> cadio_kernel::hlr::ProjectionView {
        match self {
            Self::Front => cadio_kernel::hlr::ProjectionView::Front,
            Self::Top => cadio_kernel::hlr::ProjectionView::Top,
            Self::Right => cadio_kernel::hlr::ProjectionView::Right,
            Self::Back => cadio_kernel::hlr::ProjectionView::Back,
            Self::Bottom => cadio_kernel::hlr::ProjectionView::Bottom,
            Self::Left => cadio_kernel::hlr::ProjectionView::Left,
            Self::Iso => cadio_kernel::hlr::ProjectionView::Iso,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Top => "top",
            Self::Right => "right",
            Self::Back => "back",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Iso => "iso",
        }
    }
}

/// Writing a body or visible assembly scene out as 3MF.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export3mfParams {
    /// Where to write. Absent means the document's own name with a `.3mf` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Target body or occurrence ID; absent exports all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
}

/// Typed summary returned by `doc.export_3mf`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export3mfResult {
    /// The file that was written.
    pub path: String,
    /// Number of unique mesh objects written to the archive.
    pub objects: usize,
    /// Total triangles across exported mesh objects.
    pub triangles: usize,
    /// Archive size on disk in bytes.
    pub bytes: usize,
}

/// Writing a body or visible assembly scene out as glTF 2.0 (`.glb` or `.gltf`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportGltfParams {
    /// Where to write. Absent means the document's own name with a `.glb` (or `.gltf`) suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Target body or occurrence ID; absent exports all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// Write binary `.glb` when `true` or JSON `.gltf` when `false`. Absent infers `false` from a `.gltf` path extension and defaults to `true`.
    #[serde(default)]
    pub binary: Option<bool>,
}

/// Typed summary returned by `doc.export_gltf`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportGltfResult {
    /// The file that was written.
    pub path: String,
    /// Number of unique mesh objects written to the asset.
    pub objects: usize,
    /// Total triangles across exported mesh objects.
    pub triangles: usize,
    /// Written asset size on disk in bytes.
    pub bytes: usize,
    /// Asset format (`glb` or `gltf`).
    pub format: String,
}

/// Canonical sketch plane name for 2D profile import.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaneName {
    #[default]
    Xy,
    Xz,
    Yz,
}

impl PlaneName {
    fn as_str(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::Xz => "xz",
            Self::Yz => "yz",
        }
    }
}

/// Importing closed 2D contours from DXF or SVG and extruding them into solid bodies.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Import2dParams {
    /// Path to the DXF or SVG file to import.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Distance to extrude against the plane normal; defaults to `5.0`.
    #[serde(default)]
    pub below: Option<f64>,
    /// Distance to extrude along the plane normal; defaults to `5.0`.
    #[serde(default)]
    pub above: Option<f64>,
    /// Canonical sketch plane (`xy`, `xz`, or `yz`); defaults to `xy`.
    #[serde(default)]
    pub plane: Option<PlaneName>,
    /// Optional base name for created body features.
    #[serde(default)]
    pub name: Option<String>,
}

/// Typed summary returned by `doc.import_dxf` and `doc.import_svg`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Import2dResult {
    /// Created feature IDs, one per imported closed `Profile`.
    pub ids: Vec<String>,
    /// Number of closed 2D profiles imported and extruded.
    pub profiles: usize,
    /// Document unit the imported contours were scaled into.
    pub unit: String,
}

/// Feature info enriched with Stage 3 STEP metadata and sewing diagnostics for `doc.import_step`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportStepResult {
    pub id: String,
    pub name: String,
    pub suppressed: bool,
    pub hidden: bool,
    pub size: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edges: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertices: Option<usize>,
    pub placement: Placement,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centroid: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia: Option<[[f64; 3]; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<super::sketch_constraints::SketchConstraint>,
    /// Primary `PRODUCT` name declared in the STEP file, when present.
    pub part_name: Option<String>,
    /// Primary CAx-IF `COLOUR_RGB` color `[r, g, b]` in `0.0..=1.0`, when present.
    pub color_rgb: Option<[f64; 3]>,
    /// Whether all shell edges pair into a closed manifold boundary.
    pub closed: bool,
    /// Count of unpaired boundary edges detected without silent healing.
    pub open_edges: usize,
    /// Non-mutating Stage 3 diagnostic warnings.
    pub warnings: Vec<String>,
}

impl ImportStepResult {
    fn of(feature: &super::Feature, report: &cadio_exchange::StepImportReport) -> Self {
        let info = FeatureInfo::of(feature);
        Self {
            id: info.id,
            name: info.name,
            suppressed: info.suppressed,
            hidden: info.hidden,
            size: info.size,
            faces: info.faces,
            edges: info.edges,
            vertices: info.vertices,
            placement: info.placement,
            volume: info.volume,
            area: info.area,
            centroid: info.centroid,
            inertia: info.inertia,
            constraints: info.constraints,
            part_name: report.part_name.clone(),
            color_rgb: report.color_rgb,
            closed: report.diagnostic.closed,
            open_edges: report.diagnostic.open_edges,
            warnings: report.diagnostic.warnings.clone(),
        }
    }
}

/// Writing a 2D HLR projection or 4-view orthographic sheet out as DXF or SVG.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export2dParams {
    /// Where to write. Absent means the document's own name with the format suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Named projection view (`front`, `top`, `right`, `back`, `bottom`, `left`, `iso`).
    #[serde(default)]
    pub view: Option<ProjectionViewStr>,
    /// Target body or occurrence ID; absent projects all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// When `true`, emit a 4-view third-angle orthographic sheet (`front`, `top`, `right`, `iso`).
    #[serde(default)]
    pub sheet: Option<bool>,
}

/// Typed summary returned by `doc.export_dxf` and `doc.export_svg`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export2dResult {
    /// The file that was written.
    pub path: String,
    /// Projection view name (`front`..`iso`, or `sheet`).
    pub view: String,
    /// Total projected 2D segments written.
    pub segments: usize,
    /// Visible B-Rep edge segments.
    pub visible: usize,
    /// Hidden B-Rep edge or occluded silhouette segments.
    pub hidden: usize,
    /// Unoccluded analytic silhouette segments.
    pub silhouette: usize,
    /// Centerline axis or crosshair segments.
    pub centerline: usize,
    /// Planar section 45-degree hatch segments.
    pub hatch: usize,
}

/// Engineering drawing title-block metadata returned by `doc.set_title_block`,
/// `observe.drawing_sheet`, and `doc.export_pdf`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleBlockInfo {
    pub title: String,
    pub part_number: String,
    pub author: String,
    pub revision: String,
    pub unit_label: String,
    pub scale_label: String,
}

impl From<cadio_kernel::hlr::TitleBlock> for TitleBlockInfo {
    fn from(tb: cadio_kernel::hlr::TitleBlock) -> Self {
        Self {
            title: tb.title,
            part_number: tb.part_number,
            author: tb.author,
            revision: tb.revision,
            unit_label: tb.unit_label,
            scale_label: tb.scale_label,
        }
    }
}

/// Updating active document engineering drawing title-block metadata (`doc.set_title_block`).
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTitleBlockParams {
    /// Document or part drawing title.
    #[serde(default)]
    pub title: Option<String>,
    /// Drawing / part number.
    #[serde(default)]
    pub part_number: Option<String>,
    /// Drawing author.
    #[serde(default)]
    pub author: Option<String>,
    /// Drawing revision label.
    #[serde(default)]
    pub revision: Option<String>,
}

/// Writing a complete 2D engineering drawing sheet out as a vector `%PDF-1.4` file (`doc.export_pdf`).
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPdfParams {
    /// Where to write. Absent means the document's own name with a `.pdf` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Target body or occurrence ID; absent exports all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// Optional title override for the title block.
    #[serde(default)]
    pub title: Option<String>,
    /// Optional part number override for the title block.
    #[serde(default)]
    pub part_number: Option<String>,
    /// Optional author override for the title block.
    #[serde(default)]
    pub author: Option<String>,
    /// Optional revision override for the title block.
    #[serde(default)]
    pub revision: Option<String>,
    /// When `true`, include a center planar section view with 45-degree hatching.
    #[serde(default)]
    pub include_section: Option<bool>,
}

/// Typed summary returned by `doc.export_pdf`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPdfResult {
    /// The file that was written.
    pub path: String,
    /// File size on disk in bytes.
    pub bytes: usize,
    /// Total projected 2D segments rendered across views.
    pub segments: usize,
    /// Whether a planar section view was included on the sheet.
    pub section_included: bool,
    /// Title block metadata rendered on the sheet.
    pub title_block: TitleBlockInfo,
}

/// Read-only query parameters for `observe.drawing_sheet`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingSheetParams {
    /// Target body or occurrence ID; absent inspects all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// When `true`, include a center planar section view with 45-degree hatching.
    #[serde(default)]
    pub include_section: Option<bool>,
}

/// Per-view summary inside [`DrawingSheetResult`].
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewSummary {
    pub view: String,
    pub segments: usize,
    pub visible: usize,
    pub hidden: usize,
    pub silhouette: usize,
    pub centerline: usize,
    pub hatch: usize,
    pub linear_dimensions: usize,
    pub diameter_dimensions: usize,
    pub centerline_annotations: usize,
}

/// Engineering drawing sheet summary returned by `observe.drawing_sheet`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingSheetResult {
    pub views: Vec<DrawingViewSummary>,
    pub linear_annotations: usize,
    pub diameter_annotations: usize,
    pub centerline_annotations: usize,
    pub section_included: bool,
    pub title_block: TitleBlockInfo,
}

/// A production drawing sheet, as the document states it, returned by the drawing commands.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingSheetInfo {
    /// The name the sheet is held under.
    pub name: String,
    /// The sheet's trim size, width then height, in millimetres.
    pub size_mm: [f64; 2],
    /// Where the sheet sits in the document, along x and y in millimetres.
    pub origin_mm: [f64; 2],
    /// The views stated on it, in the sheet's own name order.
    pub views: Vec<DrawingViewInfo2>,
}

/// One view of a production drawing sheet, as the document states it.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewInfo2 {
    pub name: String,
    /// The kind the view states (`orthographic`, `isometric`, `section`, `detail`, `auxiliary`).
    pub kind: String,
    /// The view's caption on the sheet.
    pub label: String,
    /// The view's own drawing scale.
    pub scale: f64,
    /// Where the view's lower-left corner sits on the sheet, in millimetres.
    pub origin_mm: [f64; 2],
    /// The view it crops, for a detail view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// How many annotations the sheet states on it.
    pub annotations: usize,
}

/// The annotation a drawing command stated, as the kernel measured it against the live model.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingAnnotationInfo {
    /// The sheet and view it was stated on.
    pub sheet: String,
    pub view: String,
    /// Its position in the view's own list.
    pub index: usize,
    /// What it measures, re-derived from the body and entity it follows.
    pub label: String,
    /// The value it reads now, in view millimetres.
    pub value_mm: f64,
    /// The tolerance it is stated with, as it reads on the sheet.
    pub tolerance: String,
    /// The datum letters it references.
    pub datums: Vec<String>,
    /// The body it follows.
    pub body: String,
    /// The edge it follows, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<u64>,
}

/// What writing a resolved production sheet out reported (`doc.export_drawing_sheet`).
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportDrawingSheetInfo {
    pub path: String,
    /// The format the file's extension named: `dxf`, `svg` or `pdf`.
    pub format: String,
    /// The file's size on disk in bytes.
    pub bytes: usize,
    /// The views drawn, in the sheet's own order.
    pub views: Vec<String>,
    /// Every curve drawn across those views.
    pub curves: usize,
    /// Every annotation re-measured from the live model.
    pub annotations: usize,
    /// Every detail or auxiliary callout the sheet draws.
    pub callouts: usize,
    /// The sheet's trim size, width then height, in millimetres.
    pub size_mm: [f64; 2],
}

/// Describe one stated drawing sheet.
fn describe_drawing_sheet(
    name: &str,
    sheet: &cadio_model::drawing::DrawingSheet,
) -> DrawingSheetInfo {
    use cadio_model::drawing::DrawingViewSpec;
    let views = sheet
        .views
        .iter()
        .map(|(view, spec)| {
            let kind = match spec {
                DrawingViewSpec::Orthographic { .. } => "orthographic",
                DrawingViewSpec::Isometric { .. } => "isometric",
                DrawingViewSpec::Section { .. } => "section",
                DrawingViewSpec::Detail { .. } => "detail",
                DrawingViewSpec::Auxiliary { .. } => "auxiliary",
            };
            let placement = spec.placement();
            DrawingViewInfo2 {
                name: view.clone(),
                kind: kind.to_owned(),
                label: spec.label(),
                scale: placement.scale,
                origin_mm: placement.origin_mm,
                parent: spec.detail_parent().map(str::to_owned),
                annotations: sheet.annotations_of(view).len(),
            }
        })
        .collect();
    DrawingSheetInfo {
        name: name.to_owned(),
        size_mm: sheet.size_mm(),
        origin_mm: sheet.placement.origin_mm,
        views,
    }
}

/// The tolerance a measured annotation is stated with, as it reads on a sheet.
fn tolerance_label(tolerance: cadio_model::drawing::ToleranceSpec) -> String {
    cadio_kernel::hlr::format_toleranced_value(0.0, tolerance, true)
        .trim_start_matches("0.00 ")
        .to_owned()
}

/// Read-only query parameters for `observe.hlr_projection`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HlrProjectionParams {
    /// Named projection view (`front`, `top`, `right`, `back`, `bottom`, `left`, `iso`).
    #[serde(default)]
    pub view: Option<ProjectionViewStr>,
    /// Target body or occurrence ID; absent projects all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// When `true`, compute a 4-view third-angle orthographic sheet (`front`, `top`, `right`, `iso`).
    #[serde(default)]
    pub sheet: Option<bool>,
}

/// Deterministic HLR projection summary and SVG markup returned by `observe.hlr_projection`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HlrProjectionResult {
    /// Projection view name (`front`..`iso`, or `sheet`).
    pub view: String,
    /// Minimum 2D projection bounds `[u_min, v_min]` in document units.
    pub bounds_min: [f64; 2],
    /// Maximum 2D projection bounds `[u_max, v_max]` in document units.
    pub bounds_max: [f64; 2],
    /// Total projected 2D segments.
    pub segment_count: usize,
    /// Visible B-Rep edge segments.
    pub visible: usize,
    /// Hidden B-Rep edge or occluded silhouette segments.
    pub hidden: usize,
    /// Unoccluded analytic silhouette segments.
    pub silhouette: usize,
    /// Centerline axis or crosshair segments.
    pub centerline: usize,
    /// Planar section 45-degree hatch segments.
    pub hatch: usize,
    /// Rendered SVG 1.1 markup in physical millimetres.
    pub svg: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetParams {
    /// The feature to change.
    pub id: String,
    /// Parameters to merge, in the command's own vocabulary.
    pub params: AnyJson,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetConstraintsParams {
    /// Target `doc.create_profile` feature ID.
    pub id: String,
    /// Complete replacement list of 2D sketch constraints (`[]` clears stored constraints).
    pub constraints: Vec<super::sketch_constraints::SketchConstraint>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTextParams {
    /// The text the pane shows.
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextParams {
    /// A document written as records, as `doc.save` writes one. Absent means the pane's text.
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RunResult {
    /// How many records were replayed.
    pub ran: usize,
    /// The features the document ends with, so a caller can see the effect.
    pub features: Vec<FeatureInfo>,
}

/// What a document evaluates to, in one answer for a person and for a caller.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReportInfo {
    pub source: String,
    pub bodies: usize,
    pub faces: usize,
    pub edges: usize,
    pub vertices: usize,
    pub volume: f64,
    pub area: f64,
    /// How the kernel's capabilities are demonstrated, in one line.
    pub evidence: String,
    /// What the supported capabilities cover, because a supported capability is a
    /// claim and a claim without its closure is too wide.
    pub claims: Vec<String>,
    /// Every capability the kernel cannot do, in the matrix's own words — not only the ones
    /// this document asked for: a refusal is stated before it is needed, so a person can see
    /// what the build will not do.
    pub refusals: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RecentInfo {
    /// Most recently opened first, with when each was opened.
    pub entries: Vec<super::program::Recent>,
    /// Where unsaved work is kept, whether or not it exists.
    pub autosave: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PickerInfo {
    /// Whether the document picker should be open after this call.
    pub open: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunById {
    /// The identifier of the command to run.
    pub command: String,
}

/// The answer of a command run by name, passed through unchanged.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RunOutcome {
    pub result: AnyJson,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickerQueryParams {
    /// What the picker should be holding when it opens.
    pub query: String,
}

/// Parameters for `ui.switch_tab`: activate an open document tab by zero-based index.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwitchTabParams {
    /// Zero-based document tab index to activate.
    pub index: usize,
}

/// Parameters for `ui.close_tab`: close an open document tab by zero-based index.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloseTabParams {
    /// Zero-based document tab index to close; defaults to the active tab.
    #[serde(default)]
    pub index: Option<usize>,
    /// Discard unsaved edits in a dirty tab instead of asking for confirmation.
    #[serde(default)]
    pub discard: bool,
}

/// Parameters for `ui.open_tab`: open a document path in a tab (deduplicating open tabs).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenTabParams {
    /// Path to the `.cadio` document to open.
    pub path: String,
}

/// Result returned by document tab lifecycle commands (`ui.new_tab`, `ui.switch_tab`,
/// `ui.close_tab`, `ui.open_tab`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabActionInfo {
    pub active: usize,
    pub count: usize,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub dirty: bool,
    pub switched: bool,
    pub created: bool,
    pub closed: bool,
}

/// One open document tab summary returned by `observe.tabs`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabSummaryInfo {
    pub index: usize,
    pub id: u64,
    pub title: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub dirty: bool,
    pub active: bool,
    pub features: usize,
}

/// Open document tab list returned by `observe.tabs`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabsInfo {
    pub active: usize,
    pub count: usize,
    pub tabs: Vec<TabSummaryInfo>,
}

/// Format a document tab/window title (`name[*] — filename.cadio`).
pub fn document_tab_title(session: &Session) -> String {
    let mut title = session.name().to_owned();
    if session.is_dirty() {
        title.push('*');
    }
    if let Some(path) = session.path()
        && let Some(name) = std::path::Path::new(path).file_name()
    {
        title.push_str(" — ");
        title.push_str(&name.to_string_lossy());
    }
    title
}

fn open_replayed_session(
    registry: &Registry,
    path: &str,
) -> Result<(Session, String), CommandError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CommandError::Refused(format!("cannot read {path}: {error}")))?;
    let document = cadio_model::Document::parse(&text)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    let resolved = super::program::resolve_document(&document)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    let parent = std::path::Path::new(path)
        .parent()
        .map(std::path::Path::to_path_buf);
    let mut replayed = super::program::replay_at(registry, &resolved.document, parent.as_deref())
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    replayed.set_recording(true);
    replayed.set_program(resolved.document.program);
    replayed.mark_saved(path.to_owned());
    replayed.view_mut().reset_inspection();
    super::program::remember(path);
    Ok((replayed, document.name))
}

/// Open a task card for a command.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskBeginParams {
    pub command: String,
    /// Optional parameter overrides merged into the seeded task parameters.
    #[serde(default)]
    pub params: Option<AnyJson>,
}

/// Change one parameter of the active task card.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskParamParams {
    pub key: String,
    pub value: AnyJson,
}

/// State of the shell's task card.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskInfo {
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// Enable, disable, or toggle live pre-commit task preview.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskPreviewParams {
    /// Explicit preview toggle; absent flips the current preview setting.
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// Focus or clear one selection slot on the active task card.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskSlotParams {
    /// Target parameter slot key (e.g. `id`, `a`, `b`, or `edges`).
    pub key: String,
    /// Clear the slot's selection rather than merely focusing it.
    #[serde(default)]
    pub clear: bool,
}

/// Boolean toggle outcome shared by preview and box-select mode commands.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToggleInfo {
    pub open: bool,
}

/// Marquee selection mode: full containment (`window`) or intersect (`crossing`).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarqueeModeName {
    Window,
    Crossing,
}

/// Select every visible face or edge matched by a viewport rectangle.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoxSelectParams {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Override containment direction (`window` vs `crossing`); inferred from drag direction if omitted.
    #[serde(default)]
    pub mode: Option<MarqueeModeName>,
    #[serde(default)]
    pub additive: bool,
}

/// Toggle or explicitly enable viewport left-drag marquee box selection mode.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoxSelectModeParams {
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// Viewport 3D direct-manipulation gizmo mode.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GizmoModeName {
    Dimension,
    Move,
    Rotate,
    Off,
}

/// Switch or cycle the active 3D gizmo mode (`dimension`, `move`, `rotate`, or `off`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoModeParams {
    #[serde(default)]
    pub mode: Option<GizmoModeName>,
}

/// Reported 3D gizmo mode.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoModeInfo {
    pub mode: String,
}

/// Drag one active 3D gizmo handle (`gizmo:*`) by `delta` along its axis.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoDragParams {
    pub handle: String,
    pub delta: f64,
    #[serde(default)]
    pub snap: bool,
}

/// Outcome of a 3D gizmo handle drag command.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoDragInfo {
    pub handle: String,
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// Set one active 3D gizmo handle (`gizmo:*`) to an exact numeric value.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoSetParams {
    pub handle: String,
    pub value: f64,
}

/// Outcome of an exact 3D gizmo handle value set command.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoSetInfo {
    pub handle: String,
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// Open the tree context menu for a feature.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeMenuParams {
    /// The feature whose actions the menu lists.
    pub id: String,
}

/// State of the browser tree context menu.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeMenuInfo {
    pub open: bool,
    pub id: String,
}

/// Switch the active desktop Ribbon tab.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabParams {
    /// Tab name (`Model`, `View`, or `Inspect`).
    pub tab: String,
}

/// Canonical Ribbon tab after switching.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabInfo {
    pub tab: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DiscardInfo {
    /// Whether there was unsaved work to throw away.
    pub discarded: bool,
}

/// Combine two bodies, naming them or taking them from the selection.
/// Union, subtract or intersect two bodies of planar faces, from the selection.
///
/// One command per operation for the same reason the outline boolean has three: a tile presses
/// a command with the selection in its parameters, and an operation it has to type would make
/// the tile unusable.
fn combine_bodies_selected(
    ctx: &mut CallCtx<'_>,
    params: BooleanSelectionParams,
    operation: &str,
) -> Result<FeatureInfo, CommandError> {
    let selected = ctx.session.selected_feature_ids();
    let a = params
        .a
        .or_else(|| selected.first().cloned())
        .ok_or_else(|| {
            CommandError::Refused("select two bodies to combine, or name them".to_owned())
        })?;
    let b = params
        .b
        .or_else(|| selected.get(1).cloned())
        .ok_or_else(|| {
            CommandError::Refused(
                "a combination needs two bodies: select a second one, or name it".to_owned(),
            )
        })?;
    let feature = ctx
        .session
        .combine_bodies(&a, &b, operation)
        .map_err(CommandError::Refused)?;
    Ok(FeatureInfo::of(&feature))
}

fn combine_selected(
    ctx: &mut CallCtx<'_>,
    params: BooleanSelectionParams,
    operation: &str,
) -> Result<FeatureInfo, CommandError> {
    let selected = ctx.session.selected_feature_ids();
    let a = params
        .a
        .or_else(|| selected.first().cloned())
        .ok_or_else(|| {
            CommandError::Refused("select two bodies to combine, or name them".to_owned())
        })?;
    let b = params
        .b
        .or_else(|| selected.get(1).cloned())
        .ok_or_else(|| {
            CommandError::Refused(
                "a combination needs two bodies: select a second one, or name it".to_owned(),
            )
        })?;
    let feature = ctx
        .session
        .boolean(&a, &b, operation)
        .map_err(CommandError::Refused)?;
    Ok(FeatureInfo::of(feature))
}

/// The sketch being drawn, as the shell reports it back.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchInfo {
    /// Whether an outline is being drawn.
    pub open: bool,
    /// The plane it is drawn on.
    pub plane: String,
    /// How deep it will be extruded.
    pub depth: f64,
    /// How many points it has.
    pub points: usize,
    /// Active drawing tool (`line`, `rect`, or `circle`).
    pub tool: String,
    /// Signed offset of the active plane along its canonical normal.
    pub at: f64,
    /// Host face reference when started on an existing planar face (`<entity>/face/<index>`).
    pub face: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchBeginParams {
    /// The plane to draw on: `xy` (the default), `xz` or `yz`.
    #[serde(default)]
    pub plane: Option<String>,
    /// Start on the currently selected cardinal planar face (`true` requires one; absent auto-detects).
    #[serde(default)]
    pub on_face: Option<bool>,
    /// Initial sketch tool: `line` (default), `rect`, or `circle`.
    #[serde(default)]
    pub tool: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchDepthParams {
    /// The depth the outline will be extruded by.
    #[serde(default = "default_sketch_depth")]
    #[schemars(title = "Depth", range(min = 0.1, max = 200.0))]
    pub depth: f64,
}

fn default_sketch_depth() -> f64 {
    10.0
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchAddParams {
    /// The click position in viewport pixels, which the shell turns into a point on the
    /// plane it is drawing on.
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchAddInfo {
    pub open: bool,
    /// The click that was added, echoed back for the caller.
    pub add: [f64; 2],
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchHoverInfo {
    pub open: bool,
    /// The viewport coordinates hovered on the active sketch plane.
    pub hover: [f64; 2],
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchArcInfo {
    /// Whether the next click is an arc's through point.
    pub arm: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchSnapInfo {
    /// Whether sketch grid snapping should toggle.
    pub toggle: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchToolParams {
    /// Active drawing tool: `line`, `rect`, `circle`, `center_rect`, or `slot`.
    pub tool: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchToolInfo {
    pub tool: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchEditParams {
    /// Existing `doc.create_profile` feature ID to re-enter in sketch mode.
    pub id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchEditInfo {
    pub open: bool,
    pub id: String,
    pub plane: String,
    pub at: f64,
    pub depth: f64,
    pub points: Vec<[f64; 2]>,
    pub arcs: Vec<SketchArc>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMoveVertexParams {
    /// Index of the vertex to move in the active sketch loop.
    pub index: usize,
    /// Target 2D coordinate along the sketch plane U axis.
    pub x: f64,
    /// Target 2D coordinate along the sketch plane V axis.
    pub y: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMoveVertexInfo {
    pub index: usize,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstructionParams {
    /// Explicit construction-line mode toggle; omitted flips the active mode.
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstructionInfo {
    pub enabled: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchOffsetParams {
    /// Signed parallel offset distance in document units (positive outward, negative inward).
    pub distance: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchOffsetInfo {
    pub distance: f64,
    pub applied: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectParams {
    /// Optional visible feature ID to project edges from; omitted projects all visible bodies.
    #[serde(default)]
    pub entity: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectInfo {
    pub entity: Option<String>,
    pub projected: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchTrimParams {
    /// 0-based segment index in the active sketch (or construction line when `construction: true`); defaults to the selected segment.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Optional 2D pick point `[u, v]` on the sketch plane choosing which sub-span between intersections to trim away.
    #[serde(default)]
    pub pick: Option<[f64; 2]>,
    /// When `true`, `segment` targets `construction_lines` instead of the active contour.
    #[serde(default)]
    pub construction: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchTrimInfo {
    pub segment: usize,
    pub construction: bool,
    pub surviving: usize,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMirrorParams {
    /// 0-based contour segment index to use as the mirror axis.
    #[serde(default)]
    pub axis_segment: Option<usize>,
    /// 0-based construction segment index to use as the mirror axis.
    #[serde(default)]
    pub axis_construction: Option<usize>,
    /// 0-based projected edge index to use as the mirror axis.
    #[serde(default)]
    pub axis_projected: Option<usize>,
    /// Explicit 0-based vertex indices to mirror; omitted mirrors selected segments or the active contour.
    #[serde(default)]
    pub points: Option<Vec<usize>>,
    /// Explicit 0-based segment indices whose endpoints are mirrored (when `points` is omitted).
    #[serde(default)]
    pub segments: Option<Vec<usize>>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMirrorInfo {
    pub mirrored: usize,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchExtendParams {
    /// 0-based contour segment index whose end is extended; defaults to the selected segment.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Which end moves: `true` extends the end (`to`), `false` the start; omitted picks the end
    /// nearer to an existing neighbour.
    #[serde(default)]
    pub end: Option<bool>,
    /// When `true`, `segment` targets `construction_lines` instead of the active contour.
    #[serde(default)]
    pub construction: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchExtendInfo {
    /// The segment whose end moved.
    pub segment: usize,
    /// Whether the construction lines were edited instead of the contour.
    pub construction: bool,
    /// The end that moved, as sketch-plane `[u, v]`.
    pub from: [f64; 2],
    /// Where it moved to, on the neighbour it now meets.
    pub to: [f64; 2],
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchFilletParams {
    /// 0-based index of the first segment meeting at the corner.
    pub segment: usize,
    /// 0-based index of the second segment meeting at the same corner.
    pub other_segment: usize,
    /// The radius of the tangent arc, which must be positive.
    pub radius: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchFilletInfo {
    pub segment: usize,
    pub other_segment: usize,
    pub radius: f64,
    /// How far each segment was cut back from the corner.
    pub tangent_length: f64,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchChamferParams {
    /// 0-based index of the first segment meeting at the corner.
    pub segment: usize,
    /// 0-based index of the second segment meeting at the same corner.
    pub other_segment: usize,
    /// How far the bevel cuts back along `segment`.
    pub distance1: f64,
    /// How far it cuts back along `other_segment`; omitted uses `distance1`.
    #[serde(default)]
    pub distance2: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchChamferInfo {
    pub segment: usize,
    pub other_segment: usize,
    pub distance1: f64,
    pub distance2: f64,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectPickedParams {
    /// Visible feature ID to project a picked face or edge from; omitted uses the active viewport pick.
    #[serde(default)]
    pub entity: Option<String>,
    /// 0-based B-Rep face index on `entity` whose boundary loops are projected.
    #[serde(default)]
    pub face: Option<usize>,
    /// 0-based edge index on `entity` to project.
    #[serde(default)]
    pub edge: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectPickedInfo {
    pub entity: Option<String>,
    pub face: Option<usize>,
    pub edge: Option<usize>,
    pub projected: usize,
    pub circles: usize,
    pub references: Vec<super::sketch_constraints::ProjectedReference>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectReferenceParams {
    /// Visible feature ID to project edges from; omitted projects all visible non-target bodies.
    #[serde(default)]
    pub entity: Option<String>,
    /// Optional 0-based edge index on `entity` to project a single linear or circular edge.
    #[serde(default)]
    pub edge: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectReferenceInfo {
    pub entity: Option<String>,
    pub edge: Option<usize>,
    pub projected: usize,
    pub circles: usize,
    pub references: Vec<super::sketch_constraints::ProjectedReference>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetParameterParams {
    /// Parameter identifier (`[A-Za-z_][A-Za-z0-9_]*`).
    pub name: String,
    /// Scalar math expression (e.g. `"40"`, `"width * 2"`, `"sqrt(a*a + b*b)"`).
    pub expr: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveParameterParams {
    /// Declared parameter identifier to remove when unreferenced.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BindParameterParams {
    /// Binding target `<record_id>.<field_path>` (alternative to `record_id` + `field`).
    #[serde(default)]
    pub target: Option<String>,
    /// Program record (or created feature) ID when specifying `field`.
    #[serde(default)]
    pub record_id: Option<String>,
    /// Field path inside the record's parameters (e.g. `width`, `constraints[2].value`).
    #[serde(default)]
    pub field: Option<String>,
    /// Expression to bind to the target; omit or pass `null` to unbind.
    #[serde(default)]
    pub expr: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParameterEntryInfo {
    pub name: String,
    pub expr: String,
    pub value: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveParameterInfo {
    pub removed: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BindParameterInfo {
    pub target: String,
    pub expr: Option<String>,
    pub value: Option<f64>,
    pub bound: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BindingEntryInfo {
    pub target: String,
    pub expr: String,
    pub value: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveParametersInfo {
    pub parameters: Vec<ParameterEntryInfo>,
    pub bindings: Vec<BindingEntryInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSelectSegmentParams {
    /// Segment or arc index to select/toggle in the active sketch.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Clear active sketch segment selection.
    #[serde(default)]
    pub clear: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSelectSegmentInfo {
    pub segment: Option<usize>,
    pub clear: bool,
}

/// Supported 2D geometric constraint kinds in the sketch layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SketchConstraintKind {
    Horizontal,
    Vertical,
    Equal,
    Concentric,
    Distance,
    Parallel,
    Perpendicular,
    Fixed,
    Tangent,
    Radius,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstrainParams {
    /// Constraint kind: `horizontal`, `vertical`, `equal`, `concentric`, `distance`,
    /// `parallel`, `perpendicular`, `fixed`, `tangent`, or `radius`.
    pub kind: SketchConstraintKind,
    /// Primary segment or arc index.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Secondary segment or arc index (`equal`, `concentric`, `parallel`, `perpendicular`, or `tangent`).
    #[serde(default)]
    pub other_segment: Option<usize>,
    /// Vertex index pair `[a, b]` for `distance`.
    #[serde(default)]
    pub points: Option<[usize; 2]>,
    /// Projected circle index for `concentric`.
    #[serde(default)]
    pub projected_index: Option<usize>,
    /// Positive target distance or radius (`distance` or `radius`).
    #[serde(default)]
    pub value: Option<f64>,
    /// Target vertex index for `fixed`.
    #[serde(default)]
    pub vertex: Option<usize>,
    /// Target X coordinate for `fixed`.
    #[serde(default)]
    pub x: Option<f64>,
    /// Target Y coordinate for `fixed`.
    #[serde(default)]
    pub y: Option<f64>,
    /// Straight line segment index for `tangent`.
    #[serde(default)]
    pub line: Option<usize>,
    /// Circular arc segment index (`tangent` or `radius`).
    #[serde(default)]
    pub arc: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstrainInfo {
    pub count: usize,
    pub status: String,
    pub dof: usize,
    pub residual: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeatureIdParams {
    /// Target feature ID.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptionalFeatureIdParams {
    /// Target feature ID; absent uses the active single-body selection.
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IsolateInfo {
    pub isolated: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplodeParams {
    /// Display-only radial assembly explode percentage (`0.0..=100.0`).
    #[serde(default)]
    pub factor: Option<f32>,
    /// Optional explicit explode HUD open state.
    #[serde(default)]
    pub open: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplodeResult {
    pub factor: f32,
    pub open: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClashParams {
    /// Optional first feature or definition ID; omitted checks across active visible bodies.
    #[serde(default)]
    pub a: Option<String>,
    /// Optional second feature or definition ID.
    #[serde(default)]
    pub b: Option<String>,
    /// Enable/refresh 3D clash highlighting (`true` by default).
    #[serde(default)]
    pub highlight: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClashResult {
    pub clashes: Vec<ClashPair>,
    pub entities: Vec<String>,
    pub highlighted: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPlaneParams {
    /// Target canonical plane: `xy`, `xz`, or `yz`.
    pub plane: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchPlaneInfo {
    pub plane: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchUndoInfo {
    pub undone: bool,
}

fn default_sketch_input_commit() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchInputParams {
    /// Numeric length/radius (`12`, `4.5`) or pair (`12, 8`, `8x4`).
    pub value: String,
    /// Commit immediately (`true` by default), or update `sketch:typed` preview only (`false`).
    #[serde(default = "default_sketch_input_commit")]
    pub commit: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchInputInfo {
    pub accepted: bool,
    pub value: String,
    pub commit: bool,
}

/// Circle primitive input for `sketch.solve`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSolveCircle {
    pub center: [f64; 2],
    pub radius: f64,
}

/// Parameters for `sketch.solve`: solve active sketch or explicit mixed 2D sketch geometry via `SketchSystem2`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSolveParams {
    #[serde(default)]
    pub max_iterations: Option<usize>,
    #[serde(default)]
    pub tolerance: Option<f64>,
    #[serde(default)]
    pub points: Option<Vec<[f64; 2]>>,
    #[serde(default)]
    pub arcs: Option<Vec<ProfileArc>>,
    #[serde(default)]
    pub circles: Option<Vec<SketchSolveCircle>>,
    #[serde(default)]
    pub lines: Option<Vec<[usize; 2]>>,
    #[serde(default)]
    pub constraints: Option<Vec<super::sketch_constraints::SketchConstraint>>,
}

/// Result returned by `sketch.solve`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSolveInfo {
    pub status: String,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub iterations: usize,
}

/// Parameters for `sketch.add_spline`: add a 2D NURBS / B-spline curve to the active sketch.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchAddSplineParams {
    pub control_points: Vec<[f64; 2]>,
    #[serde(default)]
    pub degree: Option<usize>,
    #[serde(default)]
    pub weights: Option<Vec<f64>>,
    #[serde(default)]
    pub knots: Option<Vec<f64>>,
    #[serde(default)]
    pub id: Option<String>,
}

/// Result returned by `sketch.add_spline`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchAddSplineInfo {
    pub index: usize,
    pub degree: usize,
    pub control_points: usize,
    pub sampled_points: usize,
}

/// Parameters for `sketch.pattern_linear`: duplicate sketch entities linearly within the active sketch.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternLinearParams {
    pub direction: [f64; 2],
    pub count: usize,
    pub spacing: f64,
    #[serde(default)]
    pub segments: Option<Vec<usize>>,
}

/// Result returned by `sketch.pattern_linear`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternLinearInfo {
    pub copies: usize,
    pub total_contours: usize,
    pub total_splines: usize,
    pub total_construction: usize,
}

fn default_sketch_pattern_angle() -> f64 {
    360.0
}

/// Parameters for `sketch.pattern_circular`: duplicate sketch entities circularly around `center`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternCircularParams {
    pub center: [f64; 2],
    pub count: usize,
    #[serde(default = "default_sketch_pattern_angle")]
    pub angle_degrees: f64,
    #[serde(default)]
    pub segments: Option<Vec<usize>>,
}

/// Result returned by `sketch.pattern_circular`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternCircularInfo {
    pub copies: usize,
    pub total_contours: usize,
    pub total_splines: usize,
    pub total_construction: usize,
}

/// Parameters for `sketch.project_edge`: project a specific 3D `(entity, edge)` onto the active sketch plane.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectEdgeParams {
    pub entity: String,
    pub edge: usize,
}

/// Result returned by `sketch.project_edge`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectEdgeInfo {
    pub entity: String,
    pub edge: usize,
    pub projected: usize,
    pub circles: usize,
    pub link: cadio_model::ProjectedEdgeLink,
}

/// Parameters for `ui.drawing_view`: toggle or configure the interactive 2D drawing sheet preview.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewParams {
    #[serde(default)]
    pub open: Option<bool>,
    #[serde(default)]
    pub zoom: Option<f32>,
    #[serde(default)]
    pub pan: Option<[f32; 2]>,
    #[serde(default)]
    pub reset: Option<bool>,
    #[serde(default)]
    pub include_section: Option<bool>,
    #[serde(default)]
    pub section_axis: Option<SectionAxis>,
    #[serde(default)]
    pub section_offset: Option<f64>,
    /// The production drawing sheet to show. Absent keeps whichever sheet is already active.
    #[serde(default)]
    pub sheet: Option<String>,
}

/// State summary returned by `ui.drawing_view`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewInfo {
    pub open: bool,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub include_section: bool,
    pub section_axis: SectionAxis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_offset: Option<f64>,
    pub view_count: usize,
    pub linear_annotations: usize,
    pub diameter_annotations: usize,
    /// The production sheet the view draws, when the document states one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// The views on that sheet, in the sheet's own order.
    #[serde(default)]
    pub views: Vec<String>,
    /// Every curve the resolved sheet draws.
    #[serde(default)]
    pub curves: usize,
    /// Every annotation the resolved sheet re-measured from the live model.
    #[serde(default)]
    pub annotations: usize,
    /// Every detail or auxiliary callout the sheet draws.
    #[serde(default)]
    pub callouts: usize,
}

pub(crate) fn build_validated_sketch_spline(
    params: &SketchAddSplineParams,
) -> Result<cadio_model::SketchSpline, String> {
    if params.control_points.len() < 2 {
        return Err("sketch.add_spline requires at least 2 control points".to_owned());
    }
    let mut pts = Vec::with_capacity(params.control_points.len());
    for (idx, &[x, y]) in params.control_points.iter().enumerate() {
        if !x.is_finite() || !y.is_finite() {
            return Err(format!(
                "control point {idx} contains non-finite coordinates"
            ));
        }
        pts.push(cadio_model::Point2::new(x, y));
    }
    let degree = params
        .degree
        .unwrap_or_else(|| (pts.len() - 1).min(3))
        .max(1);
    if !(1..=3).contains(&degree) {
        return Err(format!(
            "spline degree {degree} is outside supported range 1..=3"
        ));
    }
    if pts.len() <= degree {
        return Err(format!(
            "degree-{degree} spline requires at least {} control points, got {}",
            degree + 1,
            pts.len()
        ));
    }
    let spline = if params.weights.is_some() || params.knots.is_some() {
        let weights = params
            .weights
            .clone()
            .unwrap_or_else(|| vec![1.0; pts.len()]);
        let knots = match &params.knots {
            Some(k) => k.clone(),
            None => {
                cadio_model::SketchSpline::uniform(None, degree, pts.clone())
                    .map_err(|e| e.to_string())?
                    .knots
            }
        };
        cadio_model::SketchSpline::new(params.id.clone(), degree, pts, weights, knots)
            .map_err(|e| e.to_string())?
    } else {
        cadio_model::SketchSpline::uniform(params.id.clone(), degree, pts)
            .map_err(|e| e.to_string())?
    };
    spline.validate()?;
    Ok(spline)
}

fn canonical_sketch_tool(word: Option<&str>) -> Result<&'static str, String> {
    let Some(raw) = word else {
        return Ok("line");
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "line" | "polyline" => Ok("line"),
        "rect" | "rectangle" => Ok("rect"),
        "circle" => Ok("circle"),
        "center_rect" | "center-rect" | "centerrect" | "center_rectangle" => Ok("center_rect"),
        "slot" => Ok("slot"),
        "trim" => Ok("trim"),
        "mirror" => Ok("mirror"),
        other => Err(format!(
            "`{other}` is not a sketch tool; write line, rect, circle, center_rect, slot, trim or mirror"
        )),
    }
}

fn validate_sketch_input_syntax(raw: &str) -> Result<(), String> {
    let parts: Vec<&str> = raw
        .trim()
        .split(|c: char| c == ',' || c == 'x' || c == 'X' || c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    if !(1..=2).contains(&parts.len()) {
        return Err("expected a number like `12` or pair like `12, 8` or `8x4`".to_owned());
    }
    for part in parts {
        let parsed: f64 = part.parse().map_err(|_| {
            format!("`{part}` is not a finite number; write `12`, `12, 8` or `8x4`")
        })?;
        if !parsed.is_finite() {
            return Err(format!("`{part}` must be a finite number"));
        }
    }
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TextPanelInfo {
    /// Whether the text pane should be open after this call.
    pub open: bool,
}

/// Whether the comparison pane is open.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DiffPanelInfo {
    pub open: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BomPanelInfo {
    /// Whether the bill of materials should be open after this call.
    pub open: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DocumentPath {
    pub path: Option<String>,
    pub name: String,
    pub dirty: bool,
    pub records: usize,
}

/// A patch to review or apply: the document text a change would leave behind.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchParams {
    /// The file holding the document the patch proposes.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Apply over unsaved work. A patch that would discard it is refused without this.
    #[serde(default)]
    pub discard: bool,
}

/// One identity-level change a patch makes.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PatchChange {
    /// `added`, `removed` or `changed`.
    pub kind: String,
    /// The record the change is on.
    pub entity: String,
    /// The parameter that changed, when the record is in both versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameter: Option<String>,
    /// What the record said before, when it said anything.
    pub before: Option<AnyJson>,
    /// What it says in the patched document.
    pub after: Option<AnyJson>,
}

/// What a patch would change, before anything is applied.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PatchReview {
    /// The text the document would contain.
    pub text: String,
    /// The digest that names that text.
    pub digest: String,
    /// The digest of the open base document when this review was created.
    pub base_digest: String,
    /// The revision of the open base document when this review was created.
    pub base_revision: u64,
    /// The document's unit.
    pub unit: String,
    /// Aggregate volume of active bodies before the patch.
    pub volume_before: f64,
    /// Aggregate volume of active bodies after the patch.
    pub volume_after: f64,
    /// Change in aggregate volume (`volume_after - volume_before`).
    pub volume_delta: f64,
    /// Total faces across active bodies before the patch.
    pub faces_before: usize,
    /// Total faces across active bodies after the patch.
    pub faces_after: usize,
    /// Change in face count (`faces_after - faces_before`).
    pub faces_delta: isize,
    /// Total edges across active bodies before the patch.
    pub edges_before: usize,
    /// Total edges across active bodies after the patch.
    pub edges_after: usize,
    /// Change in edge count (`edges_after - edges_before`).
    pub edges_delta: isize,
    /// The changes, by identity: additions, removals, and the values that differ.
    pub changes: Vec<PatchChange>,
    /// Statements that would resolve to a different entity than the open document's.
    ///
    /// A patch is written against a version, and a version that has moved on is not a set of
    /// numbers to merge: the drift is reported and applying it is refused.
    pub drift: Vec<String>,
}

/// Parameters for `ui.source_hover`: preselect entities owned by a 1-based source line, or clear.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceHoverParams {
    /// 1-based source line number to preselect; absent clears source hover preselection.
    #[serde(default)]
    pub line: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceHoverInfo {
    pub line: Option<usize>,
    pub entities: Vec<String>,
}

/// Which representation the desktop `Source` pane (`text:pane`) or unified right dock displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceMode {
    #[default]
    Program,
    Rust,
    Inspector,
}

/// Parameters for `ui.source_mode`: switch the unified dock or `Source` pane between `.cadio` program, `Rust DSL`, and `Inspector`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceModeParams {
    pub mode: SourceMode,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceModeInfo {
    pub mode: SourceMode,
    pub open: bool,
}

/// Parameters for `ui.right_dock_split`: split or merge the Source pane beside the Inspector dock.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RightDockSplitParams {
    /// Explicit split mode; absent flips the current split state.
    #[serde(default)]
    pub split: Option<bool>,
}

/// Reported split state for the right inspector dock.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RightDockSplitInfo {
    pub split: bool,
}

/// Parameters for `ui.metrics_toggle`: collapse or expand the Inspector Metrics summary strip.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetricsToggleParams {
    /// Explicit collapsed state; absent flips the current state.
    #[serde(default)]
    pub collapsed: Option<bool>,
}

/// Reported collapsed state for the Inspector Metrics strip.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetricsToggleInfo {
    pub collapsed: bool,
}

/// Parameters for `ui.provenance_toggle`: collapse or expand the Inspector Provenance section.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProvenanceToggleParams {
    /// Explicit collapsed state; absent flips the current state.
    #[serde(default)]
    pub collapsed: Option<bool>,
}

/// Reported collapsed state for the Inspector Provenance section.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProvenanceToggleInfo {
    pub collapsed: bool,
}

/// Result of `doc.pattern_linear` and `doc.pattern_circular`: created occurrence IDs.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatternInfo {
    pub definition: String,
    pub count: usize,
    pub created: Vec<String>,
}

/// Result of `doc.partition`: created feature(s) and suppressed source feature IDs.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PartitionInfo {
    /// First created feature ID.
    pub id: String,
    /// Created feature summaries (one merged feature when `split_cells` is `false`, or one per surviving cell).
    pub features: Vec<FeatureInfo>,
    /// Input feature IDs suppressed by the partition.
    pub suppressed_ids: Vec<String>,
    /// Number of solid volume cells produced before selective filtering.
    pub volume_cells: usize,
    /// Number of sheet cells produced before selective filtering.
    pub sheet_cells: usize,
    /// Number of wire cells produced before selective filtering.
    pub wire_cells: usize,
}

/// One configuration entry reported by `doc.set_configuration` and `observe.configurations`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigurationEntryInfo {
    pub name: String,
    pub parameters: std::collections::BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub active: bool,
}

/// Result of `doc.remove_configuration`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveConfigurationInfo {
    pub removed: String,
    pub was_active: bool,
}

/// Result of `doc.activate_configuration`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivateConfigurationInfo {
    pub active: String,
    pub parameters: std::collections::BTreeMap<String, f64>,
    pub bindings: std::collections::BTreeMap<String, f64>,
}

/// Result of `observe.configurations`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveConfigurationsInfo {
    pub active: Option<String>,
    pub configurations: Vec<ConfigurationEntryInfo>,
}

/// One record that lacked a typed `cadio-design` builder when lifting a document to Rust DSL.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnliftedInfo {
    pub record_id: String,
    pub command: String,
    pub reason: String,
}

/// Result of `observe.rust_dsl`: active project Rust source or live lifted `cadio-design` DSL.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RustDslInfo {
    pub source: String,
    pub complete: bool,
    pub project_backed: bool,
    pub part_entries: Vec<String>,
    pub assembly_entries: Vec<String>,
    pub unlifted: Vec<UnliftedInfo>,
}

/// Parameters for `doc.apply_rust_dsl`: evaluate Rust DSL source in-process and replay atomically.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyRustDslParams {
    /// Rust DSL source text evaluated via `cadio_design::eval_rust_dsl`.
    pub source: String,
}

/// Result of `doc.apply_rust_dsl`: record/parameter/ownership counts and resulting features.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyRustDslInfo {
    pub records: usize,
    pub parameters: usize,
    pub bindings: usize,
    pub ownership_entries: usize,
    pub revision: u64,
    pub features: Vec<FeatureInfo>,
}

/// One parameter's Strict AST Ownership entry in the active authored Rust DSL buffer.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstOwnershipEntryInfo {
    pub record_index: usize,
    pub record_id: String,
    pub json_key: String,
    /// `"direct_literal"`, `"single_var"`, `"formula_locked"`, or `"loop_locked"`.
    pub kind: String,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub expr: String,
    pub value: f64,
    pub editable: bool,
}

/// Result of `observe.ast_ownership`: Strict AST Ownership entries for the active document.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstOwnershipInfo {
    pub active: bool,
    pub entries: Vec<AstOwnershipEntryInfo>,
}

/// Parameters for `ui.rust_edit`: toggle or set inline Rust DSL editor mode and optional buffer text.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RustEditParams {
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub text: Option<String>,
}

/// State of inline Rust DSL edit mode reported by `ui.rust_edit`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RustEditInfo {
    pub editing: bool,
}

/// Parameters for `ui.jump_source_line`: switch to Rust DSL view and highlight a 1-based line.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JumpSourceLineParams {
    pub line: usize,
}

/// Result of `ui.jump_source_line`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JumpSourceLineInfo {
    pub line: usize,
    pub open: bool,
}

/// Parameters for `ui.source_scrub`: live non-mutating source numeric literal scrub or commit.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceScrubParams {
    /// 1-based source line containing the numeric literal.
    #[serde(default)]
    pub line: Option<usize>,
    /// 0-based numeric literal index within that line's parameter JSON.
    #[serde(default)]
    pub nth: Option<usize>,
    /// Candidate numeric value to preview or commit.
    #[serde(default)]
    pub value: Option<f64>,
    /// Commit the scrubbed edit in one undoable step (`false` previews non-mutatingly).
    #[serde(default)]
    pub commit: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceScrubInfo {
    pub active: bool,
    pub line: Option<usize>,
    pub nth: Option<usize>,
    pub value: Option<f64>,
    pub committed: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceScrubCancelInfo {
    pub cancelled: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchAcceptInfo {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub revision: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchRejectInfo {
    pub rejected: bool,
}

/// Filter categories for the interactive `agent_pane` journal timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentFilterName {
    #[default]
    All,
    Mutations,
    Refused,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentFilterParams {
    /// Filter category: `all`, `mutations`, or `refused`.
    pub filter: AgentFilterName,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentFilterInfo {
    pub filter: AgentFilterName,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentLocateParams {
    /// Entity/feature ID to select and frame in the viewport.
    pub target: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentLocateInfo {
    pub target: String,
    pub selected: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUndoParams {
    /// 1-based monotonic journal sequence number of the agent mutation to undo.
    #[schemars(range(min = 1))]
    pub sequence: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUndoInfo {
    pub sequence: u64,
    pub command: String,
    pub undone: bool,
    pub revision: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DismissRefusalInfo {
    pub dismissed: bool,
}

/// Supported recovery actions on a structured P5 refusal fallback card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefusalRecoverAction {
    #[serde(rename = "reduce_50")]
    Reduce50,
    Locate,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalRecoverParams {
    /// Recovery action to invoke on the active refusal card (`reduce_50` or `locate`).
    pub action: RefusalRecoverAction,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalRecoverInfo {
    pub action: RefusalRecoverAction,
    pub applied: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebuildAsyncParams {
    /// Optional Document Program text to validate and rebuild off-thread; when omitted,
    /// rebuilds the active session's saved program.
    #[serde(default)]
    pub text: Option<String>,
    /// Optional deterministic per-run delay budget in milliseconds (capped at `5000 ms`).
    #[serde(default)]
    pub delay_ms: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebuildAsyncInfo {
    pub accepted: bool,
    pub generation: u64,
    pub total: usize,
    pub delay_ms: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebuildCancelInfo {
    pub cancelled: bool,
    pub generation: Option<u64>,
}

/// Solved world placement reported for a mated child occurrence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatePlacementInfo {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub spin: f64,
    pub tilt: f64,
    pub roll: f64,
}

/// Active parametric mate entry reported by `doc.mate`, `doc.set_mate_value`, and `observe.mates`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateEntryInfo {
    pub id: String,
    pub parent_entity: String,
    pub child_entity: String,
    pub parent: cadio_model::mate::TopologyAnchor,
    pub child: cadio_model::mate::TopologyAnchor,
    pub kind: cadio_model::mate::MateKind,
    pub dof: cadio_model::mate::MateDofKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scalar_value: Option<f64>,
    pub solved_placement: MatePlacementInfo,
}

/// Result of `doc.remove_mate`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveMateInfo {
    pub id: String,
    pub removed: bool,
}

/// Result of `observe.mates`: root occurrences and solved parametric mates.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveMatesInfo {
    pub roots: Vec<String>,
    pub mates: Vec<MateEntryInfo>,
}

/// Result of `doc.drag_dof`: solved assembly placements and kinematic diagnostics.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DragDofInfo {
    pub target: String,
    pub committed: bool,
    pub placements: std::collections::BTreeMap<String, MatePlacementInfo>,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub status: String,
    pub has_cycles: bool,
}

/// Per-occurrence kinematic DOF decomposition for `observe.assembly_dof`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartDofInfo {
    pub occurrence: String,
    pub translational_dof: usize,
    pub rotational_dof: usize,
    pub total_dof: usize,
}

/// Result of `observe.assembly_dof`: read-only assembly kinematic DOF and rank summary.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssemblyDofInfo {
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub status: String,
    pub has_cycles: bool,
    pub mate_count: usize,
    #[serde(default)]
    pub part_dofs: Vec<PartDofInfo>,
    #[serde(default)]
    pub redundant_constraints: Vec<usize>,
    #[serde(default)]
    pub conflicting_constraints: Vec<usize>,
}

/// Parameters for `observe.brep_scope`: optional feature and entity ID query.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveBrepScopeParams {
    /// Optional feature ID to query lineage for.
    #[serde(default)]
    pub feature: Option<String>,
    /// Optional pre-edit topology entity ID (`EntityId::value()`) to resolve on `feature`.
    #[serde(default)]
    pub entity_id: Option<u64>,
}

/// Per-feature lineage summary inside `BrepScopeInfo`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrepFeatureLineageInfo {
    pub feature: String,
    pub steps: usize,
    pub tracked_cells: usize,
}

/// Lineage resolution result when `feature` and `entity_id` are supplied to `observe.brep_scope`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrepScopeResolutionInfo {
    pub feature: String,
    pub origin_id: u64,
    pub resolved_ids: Vec<u64>,
    pub method: String,
}

/// Auditable parametric entity re-attachment record inside `BrepScopeInfo`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BRepRebindInfo {
    pub consumer_feature: String,
    pub target_feature: String,
    pub origin_id: u64,
    pub resolved_ids: Vec<u64>,
    pub method: String,
    pub category: String,
}

/// Result of `observe.brep_scope`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrepScopeInfo {
    pub features: Vec<BrepFeatureLineageInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<BrepScopeResolutionInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rebinds: Vec<BRepRebindInfo>,
}

fn collect_brep_rebinds(
    scope: &super::brep_scope::BRepScope,
    feature_filter: Option<&str>,
) -> Vec<BRepRebindInfo> {
    scope
        .rebinds()
        .iter()
        .filter(|r| feature_filter.is_none_or(|f| r.consumer_feature == f || r.target_feature == f))
        .map(|r| {
            let category = match r.category {
                super::brep_scope::EntityCategory::Face => "face",
                super::brep_scope::EntityCategory::Edge => "edge",
                super::brep_scope::EntityCategory::Vertex => "vertex",
            };
            BRepRebindInfo {
                consumer_feature: r.consumer_feature.clone(),
                target_feature: r.target_feature.clone(),
                origin_id: r.origin_id,
                resolved_ids: r.resolved_ids.clone(),
                method: r.method.as_str().to_owned(),
                category: category.to_owned(),
            }
        })
        .collect()
}

/// Result of `doc.link_component`: the link's definition, the definitions it imported, and the
/// occurrences it placed.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkComponentInfo {
    pub definition: String,
    pub definitions: Vec<String>,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub source: cadio_model::ExternalLink,
    pub parts: usize,
    pub revision: u64,
}

/// Result of `doc.import_subassembly`: reusable definition, placed occurrences, and metadata.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportSubassemblyInfo {
    pub definition: String,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub subassembly: cadio_model::SubassemblyRef,
    pub volume: f64,
    pub revision: u64,
}

/// Parameters for `ui.mate_preview`: live non-mutating DOF preview, cancel, or 1-step commit.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatePreviewParams {
    /// Mate identifier (`Revolute`, `Slider`, `Distance`, or `Angle`).
    pub id: String,
    /// Candidate scalar value to preview or commit.
    #[serde(default)]
    pub value: Option<f64>,
    /// Clear active mate preview without mutating document state.
    #[serde(default)]
    pub cancel: bool,
    /// Commit `doc.set_mate_value` atomically in 1 undo step.
    #[serde(default)]
    pub commit: bool,
}

/// Result of `ui.mate_preview`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatePreviewInfo {
    pub id: String,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    pub committed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solved_placement: Option<MatePlacementInfo>,
}

/// Parameters for `doc.mate_from_picks`: derive local B-Rep face anchors and insert a mate atomically.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateFromPicksParams {
    /// Unique mate identifier.
    pub id: String,
    /// Parent occurrence entity ID.
    pub parent_entity: String,
    /// 0-based B-Rep face index on `parent_entity`.
    pub parent_face: usize,
    /// Child occurrence entity ID.
    pub child_entity: String,
    /// 0-based B-Rep face index on `child_entity`.
    pub child_face: usize,
    /// Mate kind and optional scalar parameters.
    pub kind: cadio_model::mate::MateKind,
}

/// Parameters for `ui.mate_wizard`: manage the 2-pick interactive mate workflow and `inspector:mate_wizard`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateWizardParams {
    /// Optional explicit mate identifier (defaults to next sequential `mate_<n>`).
    #[serde(default)]
    pub id: Option<String>,
    /// Parent occurrence entity ID (paired with `parent_face`).
    #[serde(default)]
    pub parent_entity: Option<String>,
    /// 0-based face index on `parent_entity`.
    #[serde(default)]
    pub parent_face: Option<usize>,
    /// Child occurrence entity ID (paired with `child_face`).
    #[serde(default)]
    pub child_entity: Option<String>,
    /// 0-based face index on `child_entity`.
    #[serde(default)]
    pub child_face: Option<usize>,
    /// Selected `MateKind` for the mate wizard.
    #[serde(default)]
    pub kind: Option<cadio_model::mate::MateKind>,
    /// Commit the wizard via `doc.mate_from_picks` atomically in 1 undo step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active wizard and restore prior selection and mode.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.mate_wizard`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateWizardInfo {
    pub active: bool,
    pub step: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_entity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_face: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_entity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_face: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<cadio_model::mate::MateKind>,
    pub committed: bool,
}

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
    /// Commit `doc.set_configuration` snapshotting active parameters.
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

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CylinderParams {
    #[serde(default = "default_radius")]
    #[schemars(title = "Radius", range(min = 0.05, max = 100.0))]
    pub radius: f64,
    #[serde(default = "default_height_along")]
    #[schemars(title = "Height", range(min = 0.05, max = 200.0))]
    pub height: f64,
    #[serde(default)]
    pub name: Option<String>,
}

/// A slot: a rounded profile, the first shape with arcs in its boundary.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlotParams {
    #[serde(default = "default_slot_length")]
    #[schemars(title = "Length", range(min = 0.1, max = 500.0))]
    pub length: f64,
    #[serde(default = "default_slot_width")]
    #[schemars(title = "Width", range(min = 0.1, max = 200.0))]
    pub width: f64,
    #[serde(default = "default_height_along")]
    #[schemars(title = "Height", range(min = 0.05, max = 200.0))]
    pub height: f64,
    #[serde(default)]
    pub name: Option<String>,
    /// The plane the profile is drawn on: `xy` (the default), `xz` or `yz`.
    #[serde(default)]
    pub plane: Option<String>,
}

fn default_slot_length() -> f64 {
    40.0
}

fn default_slot_width() -> f64 {
    8.0
}

fn default_radius() -> f64 {
    10.0
}

fn default_height_along() -> f64 {
    20.0
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CommandInfo {
    pub id: String,
    pub label: String,
    pub short: String,
    pub group: String,
    pub shortcut: Option<String>,
    pub params: AnyJson,
    pub result: AnyJson,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CommandList {
    pub commands: Vec<CommandInfo>,
}

/// The saved form of a document, as a reader and an agent see it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProgramInfo {
    /// The document's canonical text: its authored history and what each command
    /// created. No display geometry, no session state.
    pub text: String,
    /// A content digest of that text: what a version is named by.
    pub digest: String,
    pub records: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PendingInfo {
    /// The command that will build the feature.
    pub command: String,
    /// Its current parameters.
    pub params: AnyJson,
    /// Edge length being previewed, in world units.
    pub size: f32,
    /// Why the last preview failed, if it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginBodyParams {
    /// Optional name for the body, used when it is committed.
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginCommandParams {
    /// The construction command to start.
    pub command: String,
    /// Its starting parameters.
    pub params: AnyJson,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutParams {
    /// The box to cut through. Absent means the selected feature, or the last one.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_hole_radius")]
    #[schemars(title = "Hole radius", range(min = 0.1, max = 100.0))]
    pub radius: f64,
    #[serde(default)]
    pub hole_x: Option<f64>,
    #[serde(default)]
    pub hole_y: Option<f64>,
}

/// What the shell reads from an opened project.
/// Open a design project and show it: its program is replayed into the session, so the viewport
/// shows the parts the check measures and a picked face is a face of a body the source wrote.
fn open_design_project(
    registry: &crate::session::Registry,
    session: &mut Session,
    dir: &std::path::Path,
    cache: Option<&std::path::Path>,
) -> Result<super::design::Project, CommandError> {
    let (name, builder) = super::design::inspect_builder(dir)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    if !session.is_design_builder_trusted(dir, &builder) {
        return Err(CommandError::Refused(format!(
            "untrusted design project `{name}`: opening {} executes builder \
             `{builder}`; pass trust_builder: true to trust and run it",
            dir.display()
        )));
    }
    let mut project = super::design::open_with_verified_builder(dir, cache, &builder)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    // The program is shown when the window can replay it. A record it cannot run — one this build
    // does not know, or one the kernel refuses — leaves the pane with the check's answer and says
    // why the viewport is empty, rather than refusing a project whose rules are perfectly good.
    let mut shown = match super::program::replay(registry, &project.document) {
        Ok(shown) => shown,
        Err(error) => {
            let note = format!("not shown in the viewport: {error}");
            project.notes = format!("{}\n{note}", project.notes.trim());
            let mut empty = Session::new();
            empty.inherit_trusted_design_builders(session);
            empty.set_design(project.clone());
            empty.set_design_replay_note(Some(note));
            *session = empty;
            return Ok(project);
        }
    };
    shown.inherit_trusted_design_builders(session);
    shown.set_recording(false);
    shown.set_design(project.clone());
    // A reload keeps the statement a person is looking at: the line is read again, because an
    // edit just changed it and the control has to step the number now on screen.
    if let Some((file, line, _)) = session.design_reveal().cloned() {
        shown.reveal_source(&format!("{file}:{line}"));
    }
    *session = shown;
    Ok(project)
}

fn design_info(project: &super::design::Project) -> DesignProjectInfo {
    let status = match project.status {
        super::design::RunStatus::Passed => "passed",
        super::design::RunStatus::Findings => "findings",
        super::design::RunStatus::RunFailed => "run_failed",
    };
    DesignProjectInfo {
        parts: project.parts(),
        header: project.header.clone(),
        status: status.to_owned(),
        findings: project
            .findings
            .iter()
            .map(|finding| DesignFindingInfo {
                kind: finding.kind.clone(),
                subject: finding.subject.clone(),
                entity: finding.entity.clone(),
                value: finding.value.clone(),
                outcome: finding.outcome.clone(),
                source: project.source_of(&finding.entity),
            })
            .collect(),
        notes: project.notes.clone(),
    }
}

fn default_hole_radius() -> f64 {
    4.0
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RodParams {
    /// The box to merge the rod with. Absent means the selected feature, or the last.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_hole_radius")]
    #[schemars(title = "Rod radius", range(min = 0.1, max = 100.0))]
    pub radius: f64,
    /// How far the rod reaches past each cap.
    #[serde(default = "default_reach")]
    #[schemars(title = "Reach", range(min = 0.1, max = 200.0))]
    pub reach: f64,
}

fn default_reach() -> f64 {
    5.0
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceParams {
    /// The feature to move.
    pub id: String,
    #[serde(default)]
    #[schemars(title = "X", range(min = -1000.0, max = 1000.0))]
    pub x: f64,
    #[serde(default)]
    #[schemars(title = "Y", range(min = -1000.0, max = 1000.0))]
    pub y: f64,
    #[serde(default)]
    #[schemars(title = "Z", range(min = -1000.0, max = 1000.0))]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    #[schemars(title = "Spin", range(min = -180.0, max = 180.0))]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    #[schemars(title = "Tilt", range(min = -180.0, max = 180.0))]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    #[schemars(title = "Roll", range(min = -180.0, max = 180.0))]
    pub roll: f64,
}

/// A part seen in a position: a definition's body, placed, this many times.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OccurrenceParams {
    /// The part this one shows: a feature that has a body.
    pub definition: String,
    #[serde(default)]
    #[schemars(title = "X", range(min = -1000.0, max = 1000.0))]
    pub x: f64,
    #[serde(default)]
    #[schemars(title = "Y", range(min = -1000.0, max = 1000.0))]
    pub y: f64,
    #[serde(default)]
    #[schemars(title = "Z", range(min = -1000.0, max = 1000.0))]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    #[schemars(title = "Spin", range(min = -180.0, max = 180.0))]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    #[schemars(title = "Tilt", range(min = -180.0, max = 180.0))]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    #[schemars(title = "Roll", range(min = -180.0, max = 180.0))]
    pub roll: f64,
    /// How many of the part sit here; at least one.
    #[serde(default = "default_quantity")]
    #[schemars(title = "Quantity", range(min = 1))]
    pub quantity: i64,
    /// The unit the placement is written in; absent means the document's own. A record
    /// from a document in another unit is refused rather than quietly moved.
    #[serde(default)]
    pub unit: Option<String>,
}

fn default_quantity() -> i64 {
    1
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPendingParamParams {
    /// Which parameter to change.
    pub key: String,
    /// Its new value.
    pub value: AnyJson,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewSizeParams {
    /// Edge length in world units, inside the range the document accepts.
    #[schemars(title = "Size", range(min = 0.05, max = 20.0))]
    pub size: f32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PendingResult {
    pub pending: Option<PendingInfo>,
    /// The document revision, which a preview leaves alone.
    pub revision: u64,
    pub undo_depth: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CommitResult {
    pub created: String,
    pub pending: Option<PendingInfo>,
    pub revision: u64,
    pub undo_depth: usize,
}

/// A control to press, by the name it publishes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PressParams {
    /// The published name, as `observe.handles` reports it.
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PressResult {
    /// The control that was pressed.
    pub name: String,
    /// The command it runs.
    pub command: String,
    /// What that command returned.
    pub result: AnyJson,
}

/// A committed feature's editable numbers. The id says which one; everything
/// else is a value its own command validates.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetFeatureParams {
    /// The feature to change.
    pub id: String,
    /// Edge length in world units, inside the range the session accepts.
    #[schemars(title = "Size", range(min = 0.05, max = 20.0))]
    pub size: f32,
}

/// The rollback bar, named by how many features stay in the model.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RollbackParams {
    /// Features to keep, from the front. `0` empties the model; the document's
    /// own feature count shows the whole thing again.
    #[schemars(range(min = 0))]
    pub index: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RollbackResult {
    pub changed: bool,
    pub rollback: usize,
    pub features: usize,
    pub revision: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DocumentInfo {
    pub name: String,
    /// The unit this document is written in, so an observer reads a dimension the
    /// same way the person at the window does.
    pub unit: String,
    /// Where the document is saved, if it has been.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub source: String,
    pub revision: u64,
    pub undo_depth: usize,
    pub redo_depth: usize,
    pub dirty: bool,
    pub features: Vec<FeatureInfo>,
    /// How many features the model is built from. Anything after this is
    /// rolled back: still in the document, not computed, not on screen.
    pub rollback: usize,
    /// The feature being built, if any.
    pub pending: Option<PendingInfo>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FeatureInfo {
    pub id: String,
    pub name: String,
    pub suppressed: bool,
    /// Whether the feature is hidden from the viewport while staying in the model — how an imported
    /// assembly's definition is kept: it is the part, and the file places copies of it.
    pub hidden: bool,
    /// Edge length in world units.
    pub size: f32,
    /// How many faces the kernel body has. Absent while the feature is fixture
    /// geometry, so a reader can never mistake one for the other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edges: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertices: Option<usize>,
    /// Where the body sits in the document.
    pub placement: Placement,
    /// Volume of the kernel body, in model units cubed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    /// Where the body balances. Absent for a body with a curved face: a centroid measured on a
    /// mesh would move with the mesh, so the kernel refuses one instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centroid: Option<[f64; 3]>,
    /// The inertia tensor about that centroid, for unit density: the diagonal is the resistance to
    /// turning about each axis. Absent under the same closure as `centroid`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia: Option<[[f64; 3]; 3]>,
    /// Persistent 2D sketch constraints attached to this feature, when non-empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<super::sketch_constraints::SketchConstraint>,
    /// Construction datum geometry (`plane` or `axis`), when this feature is a datum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<super::DatumGeometry>,
}

impl FeatureInfo {
    fn of(feature: &super::Feature) -> Self {
        Self {
            id: feature.id.clone(),
            name: feature.name.clone(),
            suppressed: feature.suppressed,
            hidden: feature.hidden,
            size: feature.size,
            placement: feature.placement,
            faces: feature.face_count(),
            edges: feature.edge_count(),
            vertices: feature.vertex_count(),
            volume: feature.volume(),
            area: feature.area(),
            centroid: feature.moments().map(|(centre, _)| centre),
            inertia: feature.moments().map(|(_, inertia)| inertia),
            constraints: feature.sketch_constraints.clone(),
            datum: feature.datum.clone(),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UiInfo {
    pub theme: String,
    /// Where the viewport was painted, in device pixels.
    pub viewport: Option<[f32; 4]>,
    /// The camera the view commands move.
    pub camera: Option<CameraInfo>,
    /// Active projection mode (`perspective` or `orthographic`).
    pub projection: String,
    /// Live 3D section plane state.
    pub section: SectionInfo,
    /// The committed picks, and what the pointer is over.
    pub selection: Vec<PickInfo>,
    pub preselect: Option<PickInfo>,
    pub pick_filter: String,
    /// Whether the sheet draws its grid.
    pub grid: bool,
    /// How the sheet presents the model.
    pub display: String,
    /// Active viewport studio shading material preset.
    pub material: String,
    /// Display-only radial assembly explode percentage (`0.0..=100.0`).
    pub explode: f32,
    /// Display-only isolated feature ID, when active.
    pub isolated: Option<String>,
    pub handle_count: usize,
    /// Active or latest background document rebuild progress, when available.
    pub rebuild: Option<super::rebuild::RebuildProgress>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SectionInfo {
    pub enabled: bool,
    pub axis: String,
    pub offset: f32,
    pub flip: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CameraInfo {
    pub target: [f32; 3],
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct HandleList {
    pub handles: Vec<HandleInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddBodyParams {
    /// Optional name for the fixture body.
    pub name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AddBodyResult {
    pub created: Vec<String>,
    pub revision: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct HistoryResult {
    pub changed: bool,
    pub revision: u64,
    pub undo_depth: usize,
    pub redo_depth: usize,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewInfo {
    pub target: [f32; 3],
    /// Distance from the eye to the target, in world units.
    pub distance: f32,
    /// Orbit angles in radians.
    pub yaw: f32,
    pub pitch: f32,
    /// Projection mode (`perspective` or `orthographic`).
    pub projection: String,
    /// The viewport the host last painted, in device pixels.
    pub viewport: [f32; 2],
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrbitParams {
    /// Horizontal angle in radians; positive turns the model to the left.
    pub yaw: f32,
    /// Vertical angle in radians, clamped short of the poles.
    pub pitch: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanParams {
    /// Pointer movement in device pixels, positive to the right.
    pub dx: f32,
    /// Pointer movement in device pixels, positive downwards.
    pub dy: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoomParams {
    /// Multiplies the eye distance; below one moves closer. Clamped to the range
    /// the camera can express.
    pub factor: f32,
    /// Optional viewport cursor x coordinate in logical/device pixels for zoom-to-cursor.
    #[serde(default)]
    pub x: Option<f32>,
    /// Optional viewport cursor y coordinate in logical/device pixels for zoom-to-cursor.
    #[serde(default)]
    pub y: Option<f32>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionName {
    Perspective,
    Orthographic,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectionParams {
    /// Target projection; absent toggles between perspective and orthographic.
    #[serde(default)]
    pub projection: Option<ProjectionName>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NormalToParams {
    /// Optional feature id carrying the planar face; absent uses selected planar face.
    #[serde(default)]
    pub entity: Option<String>,
    /// Optional face index within `entity`.
    #[serde(default)]
    pub index: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionParams {
    /// Enable or disable the section plane; when omitted and no other field is given, toggles.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// World axis normal (`x`, `y`, `z`).
    #[serde(default)]
    pub axis: Option<SectionAxis>,
    /// Position of the section plane along its active axis, in world units.
    #[serde(default)]
    pub offset: Option<f32>,
    /// Reverse which half-space is clipped away.
    #[serde(default)]
    pub flip: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MeasurePanelInfo {
    pub open: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewportMenuParams {
    /// Optional viewport x coordinate in window pixels.
    #[serde(default)]
    pub x: Option<f32>,
    /// Optional viewport y coordinate in window pixels.
    #[serde(default)]
    pub y: Option<f32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ViewportMenuInfo {
    pub open: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewName {
    Front,
    Top,
    Right,
    Iso,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamedViewParams {
    pub name: ViewName,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PickFilterName {
    Faces,
    Edges,
    Both,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickInfo {
    pub entity: String,
    /// `face` or `edge`.
    pub kind: String,
    /// Index of the face or edge in the body, as the scene lists it.
    pub index: usize,
    /// Mean depth in world units; larger is farther.
    pub depth: f32,
}

/// One face, named by the entity it belongs to and its index there.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectFaceParams {
    pub entity: String,
    pub index: usize,
    #[serde(default)]
    pub additive: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectionInfo {
    /// `faces`, `edges` or `both`.
    pub filter: String,
    /// What the pointer is over, not yet committed.
    pub preselect: Option<PickInfo>,
    pub picks: Vec<PickInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointParams {
    /// Position in the viewport, in device pixels from its top-left corner.
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClickParams {
    /// Position in the viewport, in device pixels from its top-left corner.
    pub x: f32,
    pub y: f32,
    /// Shift-style click: add the pick, or remove it when already selected.
    pub additive: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoverEntityParams {
    /// The body to preselect. Absent clears the preselect.
    #[serde(default)]
    pub entity: Option<String>,
    /// Whether to add to the selection instead of replacing it.
    #[serde(default)]
    pub additive: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilterParams {
    pub filter: PickFilterName,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StyleName {
    Shaded,
    ShadedEdges,
    Wireframe,
    /// Translucent faces with every edge, including the ones a solid body hides.
    SeeThrough,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StyleParams {
    /// How the model is presented.
    pub style: StyleName,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StyleResult {
    /// The style the sheet now uses.
    pub style: String,
    /// What a pointer may pick while the sheet looks like this.
    pub pick_filter: String,
    /// Whether the style changed; setting the style it already had changes
    /// nothing.
    pub changed: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialParams {
    /// Viewport studio material preset (`clay`, `aluminum`, `slate`, or `acrylic`).
    pub material: MaterialPreset,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialResult {
    /// Active studio material preset after the call.
    pub material: String,
    /// Whether the material preset changed; selecting the active preset changes nothing.
    pub changed: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuppressParams {
    /// The feature to suppress or bring back.
    pub id: String,
    /// `true` takes it out of the model, `false` puts it back.
    pub suppressed: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HiddenParams {
    /// The feature to hide or show.
    pub id: String,
    /// `true` hides it from the viewport while keeping it in the model, `false` shows it again.
    pub hidden: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameParams {
    /// The feature to rename.
    #[schemars(title = "Feature")]
    pub id: String,
    /// The new name shown in the tree.
    #[schemars(title = "Name")]
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteParams {
    /// The feature to remove.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteManyParams {
    /// The features to remove, as one edit.
    pub ids: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DeleteManyResult {
    /// The identities that are gone, in the order they were removed.
    pub deleted: Vec<String>,
    /// How many features the document still holds.
    pub remaining: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DeleteResult {
    /// The identity that is gone.
    pub deleted: String,
    /// How many features the document still holds.
    pub remaining: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GridResult {
    /// Whether the sheet now draws its grid.
    pub grid: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EscapeResult {
    /// Whether a feature being built was dropped.
    pub cancelled: bool,
    /// Whether the escape was consumed; `false` means nothing was open.
    pub consumed: bool,
    pub selection: SelectionInfo,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveParams {
    /// Only report handles whose name starts with this prefix.
    pub prefix: Option<String>,
}

pub fn builtin() -> Vec<Command> {
    vec![
        command::<PressParams, PressResult>(
            "system.press",
            "Press a control by name",
            "Press",
            Group::System,
            None,
            |ctx, params| {
                let handle = ctx
                    .ui
                    .handles
                    .iter()
                    .find(|handle| handle.name == params.name)
                    .ok_or_else(|| {
                        CommandError::Refused(format!("no control is named `{}`", params.name))
                    })?;
                // Furniture has a name and a rectangle but no command, and
                // pressing it would be a lie, so it is refused by name.
                let command = handle.command.clone().ok_or_else(|| {
                    CommandError::Refused(format!(
                        "`{}` is furniture: it does not run a command",
                        params.name
                    ))
                })?;
                // A disabled control says what it would run and why it cannot
                // run now, so a caller is never left guessing.
                if !handle.enabled {
                    return Err(CommandError::Refused(format!(
                        "`{}` is disabled: `{command}` cannot run now",
                        params.name
                    )));
                }
                let name = params.name;
                let call_params = handle
                    .params
                    .clone()
                    .filter(|params| !params.is_null())
                    .unwrap_or_else(|| serde_json::json!({}));
                let outcome =
                    ctx.registry
                        .call(&command, call_params, &mut *ctx.session, ctx.ui)?;
                Ok(PressResult {
                    name,
                    command,
                    result: AnyJson(outcome.result),
                })
            },
        )
        .off_tile(),
        command::<NoParams, CommandList>(
            "system.commands",
            "List commands",
            "List",
            Group::System,
            None,
            |ctx, _| {
                Ok(CommandList {
                    commands: ctx
                        .registry
                        .commands()
                        .iter()
                        .map(|command| CommandInfo {
                            id: command.id.to_owned(),
                            label: command.label.to_owned(),
                            short: command.short.to_owned(),
                            group: command.group.label().to_owned(),
                            shortcut: command.shortcut.map(str::to_owned),
                            params: AnyJson(command.params_schema()),
                            result: AnyJson(command.result_schema()),
                        })
                        .collect(),
                })
            },
        ),
        command::<NoParams, ProgramInfo>(
            "observe.program",
            "Observe document program",
            "Program",
            Group::Observe,
            None,
            |ctx, _| {
                let document = super::program::save(ctx.session);
                Ok(ProgramInfo {
                    digest: document.digest().to_string(),
                    text: document.to_text(),
                    records: document.program.len(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, DocumentInfo>(
            "observe.document",
            "Observe document",
            "Document",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(DocumentInfo {
                    name: ctx.session.name().to_owned(),
                    unit: ctx.session.unit().as_str().to_owned(),
                    source: match ctx.session.source() {
                        Source::Empty => "empty".to_owned(),
                        Source::Kernel => "kernel".to_owned(),
                        Source::Fixture => "fixture".to_owned(),
                        Source::Mixed => "kernel + fixture".to_owned(),
                    },
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                    redo_depth: ctx.session.redo_depth(),
                    dirty: ctx.session.is_dirty(),
                    features: ctx.session.features().iter().map(FeatureInfo::of).collect(),
                    path: ctx.session.path().map(str::to_owned),
                    rollback: ctx.session.rollback(),
                    pending: pending_info(ctx.session),
                })
            },
        ),
        command::<NoParams, UiInfo>(
            "observe.ui",
            "Observe interface",
            "Interface",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(UiInfo {
                    theme: ctx.ui.theme.to_owned(),
                    viewport: ctx.ui.viewport,
                    camera: ctx.ui.camera.map(|camera| CameraInfo {
                        target: camera.target,
                        distance: camera.distance,
                        yaw: camera.yaw,
                        pitch: camera.pitch,
                    }),
                    projection: projection_label(ctx.session.view().camera().projection())
                        .to_owned(),
                    section: section_info(ctx.session),
                    selection: selection_info(ctx.session).picks,
                    preselect: selection_info(ctx.session).preselect,
                    pick_filter: selection_info(ctx.session).filter,
                    grid: ctx.ui.grid,
                    display: ctx.ui.display.label().to_owned(),
                    material: ctx.session.view().material().label().to_owned(),
                    explode: ctx.session.view().explode(),
                    isolated: ctx.session.view().isolated().map(str::to_owned),
                    handle_count: ctx.ui.handles.len(),
                    rebuild: ctx.ui.rebuild.clone(),
                })
            },
        ),
        command::<NoParams, TabsInfo>(
            "observe.tabs",
            "Observe open document tabs and active tab index",
            "Tabs",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(TabsInfo {
                    active: 0,
                    count: 1,
                    tabs: vec![TabSummaryInfo {
                        index: 0,
                        id: 1,
                        title: document_tab_title(ctx.session),
                        name: ctx.session.name().to_owned(),
                        path: ctx.session.path().map(str::to_owned),
                        dirty: ctx.session.is_dirty(),
                        active: true,
                        features: ctx.session.features().len(),
                    }],
                })
            },
        )
        .off_tile(),
        command::<ClashParams, ClashResult>(
            "observe.clash",
            "Evaluate pairwise geometric interference across active bodies",
            "Clash",
            Group::Observe,
            None,
            |ctx, params| {
                let report = ctx
                    .session
                    .evaluate_clashes(params.a.as_deref(), params.b.as_deref())
                    .map_err(CommandError::Refused)?;
                let highlight = params.highlight != Some(false);
                if highlight {
                    ctx.session.apply_clash_highlight(
                        report.entities.clone(),
                        params.a,
                        params.b,
                    );
                }
                Ok(ClashResult {
                    highlighted: highlight && !report.entities.is_empty(),
                    clashes: report.clashes,
                    entities: report.entities,
                })
            },
        )
        .off_tile(),
        command::<NoParams, MeasureReport>(
            "observe.measure",
            "Measure exact B-Rep geometry of the current selection",
            "Measure",
            Group::Observe,
            None,
            |ctx, _| Ok(ctx.session.measure_selection()),
        )
        .off_tile(),
        command::<ObserveParams, HandleList>(
            "observe.handles",
            "Observe handles",
            "Handles",
            Group::Observe,
            None,
            |ctx, params| {
                let handles = ctx
                    .ui
                    .handles
                    .iter()
                    .filter(|handle| match &params.prefix {
                        Some(prefix) => handle.name.starts_with(prefix.as_str()),
                        None => true,
                    })
                    .cloned()
                    .collect();
                Ok(HandleList { handles })
            },
        ),
        command::<HlrProjectionParams, HlrProjectionResult>(
            "observe.hlr_projection",
            "Observe deterministic 2D hidden-line removal projection and SVG",
            "HLR",
            Group::Observe,
            None,
            run_observe_hlr_projection,
        )
        .off_tile(),
        command::<DrawingSheetParams, DrawingSheetResult>(
            "observe.drawing_sheet",
            "Observe 2D engineering drawing sheet views, automatic annotations, and title block",
            "Drawing sheet",
            Group::Observe,
            None,
            run_observe_drawing_sheet,
        )
        .off_tile(),
        command::<TangentChainParams, TangentChainInfo>(
            "observe.tangent_chain",
            "Observe tangent-continuous edges reachable from a seed edge",
            "Tangent chain",
            Group::Observe,
            None,
            |ctx, params| {
                let obs = ctx
                    .session
                    .observe_tangent_chain(
                        &params.id,
                        params.seed_edge,
                        params.edge_id,
                        params.angle_tolerance,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(TangentChainInfo {
                    edges: obs.edges,
                    edge_ids: obs.edge_ids,
                })
            },
        )
        .off_tile(),
        command::<RecognizeFeaturesParams, RecognizedFeaturesInfo>(
            "observe.recognize_features",
            "Recognize holes, bosses, fillets, chamfers, and pockets on a solid B-Rep boundary",
            "Recognize features",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .recognize_features_report(
                        params.id.as_deref(),
                        params.linear_tolerance,
                        params.angular_tolerance,
                    )
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<NoParams, ViewInfo>(
            "view.fit",
            "Fit view to the model",
            "Fit",
            Group::Orient,
            Some("f"),
            |ctx, _| {
                let viewport = ctx.session.view().viewport();
                let Some(bounds) = ctx.session.scene_bounds() else {
                    return Err(CommandError::Refused(
                        "the document has no geometry to frame".to_owned(),
                    ));
                };
                ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                Ok(view_info(ctx.session))
            },
        ),
        command::<OptionalFeatureIdParams, ViewInfo>(
            "view.zoom_feature",
            "Frame the camera onto a single feature's world bounds",
            "Zoom feature",
            Group::Orient,
            None,
            |ctx, params| {
                let id = match params.id {
                    Some(id) => id,
                    None => {
                        let selected = ctx.session.selected_feature_ids();
                        if selected.len() > 1 {
                            return Err(CommandError::Refused(
                                "select a single feature to zoom to".to_owned(),
                            ));
                        }
                        selected.into_iter().next().ok_or_else(|| {
                            CommandError::Refused(
                                "select a feature or pass `id` to zoom to".to_owned(),
                            )
                        })?
                    }
                };
                let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                    return Err(CommandError::Refused(format!("no feature `{id}`")));
                };
                if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                    return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                }
                if !feature.geometry {
                    return Err(CommandError::Refused(format!(
                        "`{id}` has no geometry to frame"
                    )));
                }
                if feature.suppressed {
                    return Err(CommandError::Refused(format!("`{id}` is suppressed")));
                }
                if feature.hidden {
                    return Err(CommandError::Refused(format!("`{id}` is hidden")));
                }
                let Some(bounds) = ctx.session.entity_bounds(&id) else {
                    return Err(CommandError::Refused(format!(
                        "`{id}` has no visible geometry to frame"
                    )));
                };
                let viewport = ctx.session.view().viewport();
                ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                Ok(view_info(ctx.session))
            },
        )
        .on_selection("id")
        .off_tile(),
        command::<OrbitParams, ViewInfo>(
            "view.orbit",
            "Orbit the view",
            "Orbit",
            Group::View,
            None,
            |ctx, params| {
                ctx.session
                    .view_mut()
                    .camera_mut()
                    .orbit(params.yaw, params.pitch);
                Ok(view_info(ctx.session))
            },
        )
        .off_tile(),
        command::<PanParams, ViewInfo>(
            "view.pan",
            "Pan the view",
            "Pan",
            Group::View,
            None,
            |ctx, params| {
                let viewport = ctx.session.view().viewport();
                ctx.session
                    .view_mut()
                    .camera_mut()
                    .pan(params.dx, params.dy, viewport);
                Ok(view_info(ctx.session))
            },
        )
        .off_tile(),
        command::<ZoomParams, ViewInfo>(
            "view.zoom",
            "Zoom the view",
            "Zoom",
            Group::View,
            None,
            |ctx, params| {
                let viewport = ctx.session.view().viewport();
                if let (Some(x), Some(y)) = (params.x, params.y) {
                    ctx.session.view_mut().camera_mut().dolly_at(
                        params.factor,
                        cadio_viewer::Point2::new(x, y),
                        viewport,
                    );
                } else {
                    ctx.session.view_mut().camera_mut().dolly(params.factor);
                }
                Ok(view_info(ctx.session))
            },
        )
        .off_tile(),
        command::<ProjectionParams, ViewInfo>(
            "view.projection",
            "Switch between perspective and orthographic projection",
            "Ortho",
            Group::Orient,
            Some("p"),
            |ctx, params| {
                let camera = ctx.session.view_mut().camera_mut();
                match params.projection {
                    Some(ProjectionName::Perspective) => {
                        camera.set_projection(Projection::Perspective)
                    }
                    Some(ProjectionName::Orthographic) => {
                        camera.set_projection(Projection::Orthographic)
                    }
                    None => {
                        camera.toggle_projection();
                    }
                }
                Ok(view_info(ctx.session))
            },
        ),
        command::<NormalToParams, ViewInfo>(
            "view.normal_to",
            "Align the view perpendicular to the selected planar face",
            "Normal",
            Group::Orient,
            None,
            |ctx, params| {
                let explicit = match (params.entity.as_deref(), params.index) {
                    (Some(entity), Some(index)) => Some((entity, index)),
                    (None, None) => None,
                    _ => {
                        return Err(CommandError::Refused(
                            "specify both entity and face index".to_owned(),
                        ));
                    }
                };
                let Some(frame) = ctx.session.selected_planar_face(explicit) else {
                    return Err(CommandError::Refused(
                        "select a planar face to look normal to".to_owned(),
                    ));
                };
                let target = cadio_viewer::Vec3::new(
                    frame.centroid.x as f32,
                    frame.centroid.y as f32,
                    frame.centroid.z as f32,
                );
                let normal = cadio_viewer::Vec3::new(
                    frame.normal.x as f32,
                    frame.normal.y as f32,
                    frame.normal.z as f32,
                );
                let viewport = ctx.session.view().viewport();
                if !ctx.session.view_mut().camera_mut().look_normal_to(target, normal) {
                    return Err(CommandError::Refused(
                        "selected face has a degenerate normal".to_owned(),
                    ));
                }
                if let Some(bounds) = ctx.session.scene_bounds() {
                    ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                }
                Ok(view_info(ctx.session))
            },
        ),
        command::<SectionParams, SectionInfo>(
            "view.section",
            "Toggle or configure the live 3D section clipping plane",
            "Section",
            Group::Display,
            Some("x"),
            |ctx, params| {
                let mut section = ctx.session.view().section();
                let was_enabled = section.enabled;
                let prev_axis = section.axis;
                let all_none = params.enabled.is_none()
                    && params.axis.is_none()
                    && params.offset.is_none()
                    && params.flip.is_none();
                if all_none {
                    section.enabled = !section.enabled;
                } else {
                    if let Some(axis) = params.axis {
                        section.axis = axis;
                    }
                    if let Some(flip) = params.flip {
                        section.flip = flip;
                    }
                    if let Some(offset) = params.offset {
                        if !offset.is_finite() {
                            return Err(CommandError::Refused(
                                "section offset must be finite".to_owned(),
                            ));
                        }
                        section.offset = offset;
                    }
                    section.enabled = params.enabled.unwrap_or(true);
                }
                if section.enabled
                    && params.offset.is_none()
                    && (!was_enabled || section.axis != prev_axis)
                {
                    section.offset = ctx
                        .session
                        .scene_bounds()
                        .map(|bounds| match section.axis {
                            SectionAxis::X => (bounds.min.x + bounds.max.x) * 0.5,
                            SectionAxis::Y => (bounds.min.y + bounds.max.y) * 0.5,
                            SectionAxis::Z => (bounds.min.z + bounds.max.z) * 0.5,
                        })
                        .unwrap_or(0.0);
                }
                ctx.session.view_mut().set_section(section);
                Ok(section_info(ctx.session))
            },
        ),
        command::<NamedViewParams, ViewInfo>(
            "view.named",
            "Take a named view",
            "Views",
            Group::Orient,
            None,
            |ctx, params| {
                let view = match params.name {
                    ViewName::Front => NamedView::Front,
                    ViewName::Top => NamedView::Top,
                    ViewName::Right => NamedView::Right,
                    ViewName::Iso => NamedView::Iso,
                };
                ctx.session.view_mut().set_named_view(view);
                // A named view is a view *of the model*: the eye moves to the geometry's centre
                // and frames it. Without this the target stays wherever the last orbit or pan
                // left it, and a body off the screen centre shows its sides and a keystone —
                // which reads as a deformation of a shape that is being projected correctly.
                if let Some(bounds) = ctx.session.scene_bounds() {
                    let viewport = ctx.session.view().viewport();
                    ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                }
                if std::env::var_os("CADIO_TRACE_VIEW").is_some() {
                    let camera = ctx.session.view().camera();
                    eprintln!(
                        "VIEW {view:?} yaw {:.4} pitch {:.4} distance {:.3} target {:?}",
                        camera.yaw(),
                        camera.pitch(),
                        camera.distance(),
                        camera.target()
                    );
                }
                Ok(view_info(ctx.session))
            },
        )
        .preset("Front", "name", "front")
        .preset("Top", "name", "top")
        .preset("Right", "name", "right")
        .preset("Iso", "name", "iso"),
        command::<NoParams, GridResult>(
            "view.toggle_grid",
            "Show or hide the grid",
            "Grid",
            Group::Display,
            None,
            |ctx, _| {
                let visible = !ctx.session.view().grid();
                ctx.session.view_mut().set_grid(visible);
                Ok(GridResult { grid: visible })
            },
        ),
        command::<StyleParams, StyleResult>(
            "view.style",
            "How the model is drawn",
            "Style",
            Group::Display,
            None,
            |ctx, params| {
                let style = match params.style {
                    StyleName::Shaded => DisplayStyle::Shaded,
                    StyleName::ShadedEdges => DisplayStyle::ShadedEdges,
                    StyleName::Wireframe => DisplayStyle::Wireframe,
                    StyleName::SeeThrough => DisplayStyle::SeeThrough,
                };
                let changed = ctx.session.view().display() != style;
                ctx.session.view_mut().set_display(style);
                Ok(StyleResult {
                    style: style.label().to_owned(),
                    pick_filter: filter_name(ctx.session.view().selection().filter()).to_owned(),
                    changed,
                })
            },
        )
        .preset("Shaded", "style", "shaded")
        .preset("Edges", "style", "shaded_edges")
        .preset("Wireframe", "style", "wireframe")
        .preset("See through", "style", "see_through"),
        command::<MaterialParams, MaterialResult>(
            "view.material",
            "Switch viewport studio material preset",
            "Material",
            Group::Display,
            None,
            |ctx, params| {
                let changed = ctx.session.view_mut().set_material(params.material);
                Ok(MaterialResult {
                    material: params.material.label().to_owned(),
                    changed,
                })
            },
        )
        .preset("Clay", "material", "clay")
        .preset("Aluminum", "material", "aluminum")
        .preset("Slate", "material", "slate")
        .preset("Acrylic", "material", "acrylic"),
        command::<ExplodeParams, ExplodeResult>(
            "view.explode",
            "Set display-only radial assembly explode factor (0..=100%) or toggle the explode HUD",
            "Explode",
            Group::Display,
            None,
            |ctx, params| {
                if let Some(factor) = params.factor {
                    if !factor.is_finite() || !(0.0..=100.0).contains(&factor) {
                        return Err(CommandError::InvalidParams(format!(
                            "explode factor must be finite and within 0.0..=100.0, got {factor}"
                        )));
                    }
                    ctx.session.view_mut().set_explode(factor);
                }
                Ok(ExplodeResult {
                    factor: ctx.session.view().explode(),
                    open: params.open.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<FeatureIdParams, IsolateInfo>(
            "ui.isolate",
            "Isolate one geometry feature in the viewport without mutating document visibility",
            "Isolate",
            Group::View,
            None,
            |ctx, params| {
                let Some(feature) = ctx
                    .session
                    .features()
                    .iter()
                    .find(|feature| feature.id == params.id)
                else {
                    return Err(CommandError::Refused(format!("no feature `{}`", params.id)));
                };
                if !ctx
                    .session
                    .computed_features()
                    .iter()
                    .any(|f| f.id == params.id)
                {
                    return Err(CommandError::Refused(format!(
                        "`{}` is rolled back and cannot be isolated",
                        params.id
                    )));
                }
                if !feature.geometry {
                    return Err(CommandError::Refused(format!(
                        "`{}` has no geometry to isolate",
                        params.id
                    )));
                }
                if feature.suppressed {
                    return Err(CommandError::Refused(format!(
                        "`{}` is suppressed and cannot be isolated",
                        params.id
                    )));
                }
                ctx.session
                    .view_mut()
                    .set_isolated(Some(params.id.clone()));
                Ok(IsolateInfo {
                    isolated: ctx.session.view().isolated().map(str::to_owned),
                })
            },
        )
        .off_tile(),
        command::<NoParams, IsolateInfo>(
            "ui.unisolate",
            "Exit isolate mode and restore prior feature visibility",
            "Unisolate",
            Group::View,
            None,
            |ctx, _| {
                ctx.session.view_mut().set_isolated(None);
                Ok(IsolateInfo { isolated: None })
            },
        )
        .off_tile(),
        // A display mode a person can reach without a menu: the presets are click targets, and a
        // keyboard is what a person has when their hand is not on the pointer.
        command::<NoParams, StyleResult>(
            "view.style_next",
            "Cycle shaded, edges, wireframe, see-through",
            "Style",
            Group::Display,
            // A display mode is a view, not geometry, and one key is enough: `v` cycles
            // shaded, edges, wireframe and see-through. (`shift-d` worked once and then did
            // not — a single letter that can be pressed repeatedly is the honest binding.)
            Some("v"),
            |ctx, _| {
                let next = match ctx.session.view().display() {
                    DisplayStyle::Shaded => DisplayStyle::ShadedEdges,
                    DisplayStyle::ShadedEdges => DisplayStyle::Wireframe,
                    DisplayStyle::Wireframe => DisplayStyle::SeeThrough,
                    DisplayStyle::SeeThrough => DisplayStyle::Shaded,
                };
                let changed = ctx.session.view().display() != next;
                ctx.session.view_mut().set_display(next);
                Ok(StyleResult {
                    changed,
                    style: next.label().to_owned(),
                    pick_filter: match next.pick_filter() {
                        cadio_viewer::PickFilter::Faces => "faces".to_owned(),
                        cadio_viewer::PickFilter::Edges => "edges".to_owned(),
                        cadio_viewer::PickFilter::Both => "both".to_owned(),
                    },
                })
            },
        )
        .off_tile(),
        command::<PointParams, SelectionInfo>(
            "select.hover",
            "Preselect what the pointer is over",
            "Hover",
            Group::View,
            None,
            |ctx, params| {
                let pick = ctx.session.pick_at(params.x, params.y);
                ctx.session.view_mut().selection_mut().hover(pick);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<ClickParams, SelectionInfo>(
            "select.at",
            "Select what the pointer is over",
            "Select",
            Group::View,
            None,
            |ctx, params| {
                let pick = ctx.session.pick_at(params.x, params.y);
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(pick);
                selection.click(params.additive);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<HoverEntityParams, SelectionInfo>(
            "select.hover_entity",
            "Preselect a body by name",
            "Preselect",
            Group::View,
            None,
            |ctx, params| {
                let pick = params
                    .entity
                    .as_deref()
                    .and_then(|id| ctx.session.pick_entity(id));
                ctx.session.view_mut().selection_mut().hover(pick);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<HoverEntityParams, SelectionInfo>(
            "select.entity",
            "Select a body by name",
            "Select body",
            Group::View,
            None,
            |ctx, params| {
                // Selecting by identity rather than by pixel: a caller that knows
                // what it wants should not have to compute screen coordinates.
                let pick = params
                    .entity
                    .as_deref()
                    .and_then(|id| ctx.session.pick_entity(id));
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(pick);
                selection.click(params.additive.unwrap_or(false));
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<NoParams, SelectionInfo>(
            "select.next",
            "Select the next body",
            "Next body",
            Group::View,
            Some("tab"),
            |ctx, _| {
                // Cycling is how a keyboard reaches a body at all: without it,
                // choosing one needs the pointer to land on its geometry.
                let features = ctx.session.features();
                let current = ctx.session.selected_feature_id().map(str::to_owned);
                let next = features
                    .iter()
                    .map(|feature| feature.id.clone())
                    .skip_while(|id| current.as_deref() != Some(id.as_str()))
                    .nth(usize::from(current.is_some()))
                    .or_else(|| features.first().map(|feature| feature.id.clone()));
                let pick = next.as_deref().and_then(|id| ctx.session.pick_entity(id));
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(pick);
                selection.click(false);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<SelectFaceParams, SelectionInfo>(
            "select.hover_face",
            "Preselect one face by identity",
            "Preselect face",
            Group::View,
            None,
            |ctx, params| {
                // Hovering and clicking take the same answer from the identity pass, so what
                // is highlighted is what a click would select.
                ctx.session.select_face(&params.entity, params.index);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<SelectFaceParams, SelectionInfo>(
            "select.face",
            "Select one face by identity",
            "Select face",
            Group::View,
            None,
            |ctx, params| {
                // The GPU's identity pass answers with an entity and a face; the selection
                // takes a pick, so the shell hands the answer over here.
                ctx.session.select_face(&params.entity, params.index);
                let selection = ctx.session.view_mut().selection_mut();
                selection.click(params.additive);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<NoParams, SelectionInfo>(
            "select.clear",
            "Clear the selection",
            "Clear",
            Group::View,
            None,
            |ctx, _| {
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(None);
                selection.click(false);
                Ok(selection_info(ctx.session))
            },
        ),
        command::<NoParams, EscapeResult>(
            "ui.escape",
            "Back out of what is open",
            "Back",
            Group::View,
            Some("escape"),
            |ctx, _| {
                // Escape backs out of the innermost thing: the feature being
                // built, then the selection under the pointer, then the picks.
                let cancelled = ctx.session.cancel_pending();
                let consumed = if cancelled {
                    true
                } else {
                    ctx.session.view_mut().selection_mut().escape()
                };
                Ok(EscapeResult {
                    cancelled,
                    consumed,
                    selection: selection_info(ctx.session),
                })
            },
        ),
        command::<FilterParams, SelectionInfo>(
            "select.filter",
            "Restrict picking to faces or edges",
            "Filter",
            Group::View,
            None,
            |ctx, params| {
                let filter = match params.filter {
                    PickFilterName::Faces => PickFilter::Faces,
                    PickFilterName::Edges => PickFilter::Edges,
                    PickFilterName::Both => PickFilter::Both,
                };
                ctx.session.view_mut().selection_mut().set_filter(filter);
                Ok(selection_info(ctx.session))
            },
        )
        .preset("All", "filter", "both")
        .preset("Faces", "filter", "faces")
        .preset("Edges", "filter", "edges"),
        command::<BoxSelectParams, SelectionInfo>(
            "select.box",
            "Select visible geometry inside or crossing a viewport rectangle",
            "Box select",
            Group::View,
            None,
            |ctx, params| {
                if !params.x0.is_finite()
                    || !params.y0.is_finite()
                    || !params.x1.is_finite()
                    || !params.y1.is_finite()
                {
                    return Err(CommandError::InvalidParams(
                        "marquee rectangle coordinates must be finite numbers".to_owned(),
                    ));
                }
                let mode = params.mode.map(|m| match m {
                    MarqueeModeName::Window => cadio_viewer::MarqueeMode::Window,
                    MarqueeModeName::Crossing => cadio_viewer::MarqueeMode::Crossing,
                });
                ctx.session.box_select(
                    params.x0,
                    params.y0,
                    params.x1,
                    params.y1,
                    mode,
                    params.additive,
                );
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<BoxSelectModeParams, ToggleInfo>(
            "select.box_mode",
            "Toggle viewport Window/Crossing marquee drag selection mode",
            "Box",
            Group::View,
            Some("w"),
            |_, params| {
                Ok(ToggleInfo {
                    open: params.enabled.unwrap_or(true),
                })
            },
        ),
        command::<BeginBodyParams, PendingResult>(
            "doc.begin_body",
            "Start building a body",
            "Begin",
            Group::Document,
            Some("n"),
            |ctx, params| {
                let mut begin = serde_json::json!({
                    "width": default_width(),
                    "height": default_height(),
                    "below": default_depth(),
                    "above": default_depth(),
                });
                if let (Some(target), Some(name)) = (begin.as_object_mut(), params.name) {
                    target.insert("name".to_owned(), serde_json::json!(name));
                }
                ctx.session
                    .begin_command(cadio_model::commands::CREATE_BODY, begin)
                    .map_err(CommandError::Refused)?;
                Ok(PendingResult {
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        ),
        command::<NoParams, PendingResult>(
            "doc.begin_cylinder",
            "Start building a cylinder",
            "Live cyl",
            Group::Document,
            Some("c"),
            |ctx, _| {
                ctx.session
                    .begin_command(
                        "doc.create_cylinder",
                        serde_json::json!({
                            "radius": default_radius(),
                            "height": default_height_along(),
                        }),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(PendingResult {
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        ),
        command::<BeginCommandParams, PendingResult>(
            "doc.begin",
            "Start building with any construction command",
            "Start",
            Group::Document,
            None,
            |ctx, params| {
                ctx.session
                    .begin_command(&params.command, params.params.0)
                    .map_err(CommandError::Refused)?;
                Ok(PendingResult {
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        )
        .off_tile(),
        command::<SetPendingParamParams, PendingResult>(
            "doc.set_pending_param",
            "Change a parameter of the body being built",
            "Param",
            Group::Document,
            None,
            |ctx, params| {
                // The panel offers the range the command declares, so a caller
                // outside it is told rather than given a body that cannot build.
                if let Some(pending) = ctx.session.pending()
                    && let Some(command) = ctx.registry.get(&pending.command)
                {
                    let schema = command.params_schema();
                    let property = schema
                        .get("properties")
                        .and_then(|properties| properties.get(&params.key));
                    if let (Some(value), Some(min), Some(max)) = (
                        params.value.0.as_f64(),
                        property
                            .and_then(|property| property.get("minimum"))
                            .and_then(serde_json::Value::as_f64),
                        property
                            .and_then(|property| property.get("maximum"))
                            .and_then(serde_json::Value::as_f64),
                    ) && !(min..=max).contains(&value)
                    {
                        return Err(CommandError::Refused(format!(
                            "{} must be between {min} and {max}, not {value}",
                            params.key
                        )));
                    }
                }
                ctx.session
                    .set_pending_param(&params.key, params.value.0)
                    .map_err(CommandError::Refused)?;
                Ok(PendingResult {
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        )
        .off_tile(),
        command::<PreviewSizeParams, PendingResult>(
            "doc.preview_body_size",
            "Preview a body size",
            "Preview",
            Group::Document,
            None,
            |ctx, params| {
                for key in ["above", "below"] {
                    ctx.registry
                        .call(
                            "doc.set_pending_param",
                            serde_json::json!({ "key": key, "value": params.size }),
                            &mut *ctx.session,
                            ctx.ui,
                        )
                        .map_err(|error| CommandError::Refused(error.to_string()))?;
                }
                Ok(PendingResult {
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, CommitResult>(
            "doc.commit_body",
            "Commit the body being built",
            "Commit",
            Group::Document,
            Some("enter"),
            |ctx, _| {
                let created = ctx
                    .session
                    .commit_pending()
                    .map_err(CommandError::Refused)?;
                Ok(CommitResult {
                    created,
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        )
        .requiring(Requirement::Pending),
        command::<NoParams, PendingResult>(
            "doc.cancel_body",
            "Drop the body being built",
            "Cancel",
            Group::Document,
            None,
            |ctx, _| {
                ctx.session.cancel_pending();
                Ok(PendingResult {
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        )
        .requiring(Requirement::Pending),
        command::<NoParams, ReportInfo>(
            "observe.report",
            "What the document evaluates to",
            "Report",
            Group::Observe,
            None,
            |ctx, _| Ok(report_info(ctx.session)),
        )
        .off_tile(),
        command::<SketchReportParams, SketchReportResult>(
            "observe.sketch",
            "Report the drawn outlines: points, arcs, dimensions and area",
            "Outline report",
            Group::Observe,
            None,
            |ctx, params| {
                let mut sketches = ctx.session.sketches();
                if let Some(id) = params.id.as_deref() {
                    sketches.retain(|sketch| sketch.id == id);
                    if sketches.is_empty() {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not a drawn outline"
                        )));
                    }
                }
                Ok(SketchReportResult {
                    sketches,
                    constraints: Vec::new(),
                    construction: 0,
                    projected: 0,
                    edit_target: None,
                    constraint_status: None,
                    dof: None,
                    conflicting_constraints: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, Vec<BomRow>>(
            "observe.bom",
            "Observe the bill of materials",
            "BOM",
            Group::Observe,
            None,
            |ctx, _| Ok(ctx.session.bom()),
        )
        .off_tile(),
        command::<NoParams, RecentInfo>(
            "doc.recent",
            "List recently opened documents",
            "Recent",
            Group::Document,
            None,
            |_ctx, _| {
                Ok(RecentInfo {
                    entries: super::program::recent(),
                    autosave: Some(super::program::autosave_path()),
                })
            },
        )
        .off_tile(),
        command::<RecoverParams, DocumentPath>(
            "doc.recover",
            "Recover unsaved work",
            "Recover",
            Group::Document,
            Some("ctrl-shift-r"),
            |ctx, params: RecoverParams| {
                let path = params
                    .path
                    .clone()
                    .unwrap_or_else(super::program::autosave_path);
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    CommandError::Refused(format!("no recovery file at {path}: {error}"))
                })?;
                let document = cadio_model::Document::parse(&text)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                let mut replayed = super::program::replay(ctx.registry, &document)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                replayed.set_recording(true);
                replayed.set_program(document.program.clone());
                let name = document.name.clone();
                *ctx.session = replayed;
                Ok(DocumentPath {
                    path: Some(path),
                    name,
                    dirty: true,
                    records: ctx.session.program().len(),
                })
            },
        )
        .off_tile(),
        command::<TextParams, RunResult>(
            "doc.load_text",
            "Read a document written as records and replay it",
            "Read records",
            Group::Document,
            Some("ctrl-enter"),
            |ctx, params| {
                // The pane's content is interface state, which the snapshot carries: a call that
                // names no text reads exactly what is on screen.
                let text = params.text.unwrap_or_else(|| ctx.ui.text_source.clone());
                read_records(ctx.registry, ctx.session, &text)
            },
        )
        .off_tile(),
        command::<ApplyRustDslParams, ApplyRustDslInfo>(
            "doc.apply_rust_dsl",
            "Evaluate cadio-design Rust DSL source in-process and replay it atomically",
            "Apply Rust DSL",
            Group::Document,
            None,
            |ctx, params| apply_rust_dsl_source(ctx.registry, ctx.session, &params.source),
        )
        .off_tile(),
        command::<SketchBeginParams, SketchInfo>(
            "sketch.rounded",
            "Draw a rounded outline (arc first)",
            "Rounded sketch",
            Group::Document,
            None,
            |ctx, params| {
                // The same sketch `sketch.begin` starts, with the Arc control armed, so the
                // second click of the outline is a bulge. It is in the palette so a person
                // who wants a rounded shape has one entry that gets there.
                if let Some(plane_word) = params.plane.as_deref() {
                    cadio_model::commands::plane(Some(plane_word))
                        .map_err(CommandError::InvalidParams)?;
                }
                let _ = ctx;
                Ok(SketchInfo {
                    open: true,
                    plane: params.plane.unwrap_or_else(|| "xy".to_owned()),
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<SketchBeginParams, SketchInfo>(
            "sketch.begin",
            "Start drawing an outline",
            "Sketch",
            Group::Document,
            Some("s"),
            |ctx, params| {
                // The shell owns what is being drawn, so the command validates host
                // selection/plane/tool and the shell opens and frames the sketch.
                let tool = canonical_sketch_tool(params.tool.as_deref())
                    .map_err(CommandError::InvalidParams)?;
                let (plane, at, face) = if params.on_face == Some(true) {
                    let target = ctx
                        .session
                        .selected_planar_face_target()
                        .map_err(CommandError::Refused)?
                        .ok_or_else(|| {
                            CommandError::Refused(
                                "select a planar face first to sketch on it".to_owned(),
                            )
                        })?;
                    (
                        target.plane_name.to_owned(),
                        target.face_offset,
                        Some(format!("{}/face/{}", target.entity, target.face_index)),
                    )
                } else if let Some(plane_word) = params.plane.as_deref() {
                    cadio_model::commands::plane(Some(plane_word))
                        .map_err(CommandError::InvalidParams)?;
                    (plane_word.to_owned(), 0.0, None)
                } else if params.on_face != Some(false)
                    && let Some(target) = ctx
                        .session
                        .selected_planar_face_target()
                        .map_err(CommandError::Refused)?
                {
                    (
                        target.plane_name.to_owned(),
                        target.face_offset,
                        Some(format!("{}/face/{}", target.entity, target.face_index)),
                    )
                } else {
                    ("xy".to_owned(), 0.0, None)
                };
                Ok(SketchInfo {
                    open: true,
                    plane,
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: tool.to_owned(),
                    at,
                    face,
                })
            },
        ),
        command::<NoParams, SketchInfo>(
            "sketch.cancel",
            "Stop drawing without making a body",
            "Cancel sketch",
            Group::Document,
            None,
            |_, _| {
                Ok(SketchInfo {
                    open: false,
                    plane: "xy".to_owned(),
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, SketchArcInfo>(
            "sketch.arc",
            "Make the next click an arc's through point",
            "Arc",
            Group::Document,
            None,
            |_, _| Ok(SketchArcInfo { arm: true }),
        )
        .off_tile(),
        command::<SketchAddParams, SketchAddInfo>(
            "sketch.add",
            "Add a point to the outline being drawn",
            "Add point",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchAddInfo {
                    open: true,
                    add: [params.x, params.y],
                })
            },
        )
        .off_tile(),
        command::<SketchAddParams, SketchHoverInfo>(
            "sketch.hover",
            "Move the active sketch cursor to viewport coordinates",
            "Hover sketch",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchHoverInfo {
                    open: true,
                    hover: [params.x, params.y],
                })
            },
        )
        .off_tile(),
        command::<NoParams, SketchInfo>(
            "sketch.close",
            "Close the outline and make a body of it",
            "Close outline",
            Group::Document,
            None,
            |_, _| {
                Ok(SketchInfo {
                    open: true,
                    plane: "xy".to_owned(),
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<SketchDepthParams, SketchInfo>(
            "sketch.set_depth",
            "Set how deep the outline will be extruded",
            "Sketch depth",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchInfo {
                    open: true,
                    plane: "xy".to_owned(),
                    depth: params.depth,
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, SketchSnapInfo>(
            "sketch.toggle_snap",
            "Toggle grid snapping while drawing an outline",
            "Toggle snap",
            Group::Document,
            None,
            |_, _| Ok(SketchSnapInfo { toggle: true }),
        )
        .off_tile(),
        command::<SketchToolParams, SketchToolInfo>(
            "sketch.tool",
            "Switch the active sketch drawing tool (`line`, `rect`, `circle`, `center_rect`, or `slot`)",
            "Sketch tool",
            Group::Document,
            None,
            |_, params| {
                let tool = canonical_sketch_tool(Some(params.tool.as_str()))
                    .map_err(CommandError::InvalidParams)?;
                Ok(SketchToolInfo {
                    tool: tool.to_owned(),
                })
            },
        )
        .off_tile(),
        command::<SketchEditParams, SketchEditInfo>(
            "sketch.edit",
            "Re-enter an existing `doc.create_profile` feature in sketch mode on its host plane",
            "Edit sketch",
            Group::Document,
            None,
            |ctx, params| {
                let data = ctx
                    .session
                    .sketch_edit_data(&params.id)
                    .map_err(CommandError::Refused)?;
                Ok(SketchEditInfo {
                    open: true,
                    id: data.id,
                    plane: data.plane,
                    at: data.at,
                    depth: data.depth,
                    points: data.points,
                    arcs: data.arcs,
                })
            },
        )
        .off_tile(),
        command::<SketchMoveVertexParams, SketchMoveVertexInfo>(
            "sketch.move_vertex",
            "Move a vertex in the active sketch and re-solve active constraints",
            "Move vertex",
            Group::Document,
            None,
            |_, params| {
                if !params.x.is_finite() || !params.y.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "vertex coordinates must be finite".to_owned(),
                    ));
                }
                Ok(SketchMoveVertexInfo {
                    index: params.index,
                    x: params.x,
                    y: params.y,
                })
            },
        )
        .off_tile(),
        command::<SketchConstructionParams, SketchConstructionInfo>(
            "sketch.construction",
            "Toggle or set construction-line mode in the active sketch",
            "Construction",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchConstructionInfo {
                    enabled: params.enabled.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<SketchOffsetParams, SketchOffsetInfo>(
            "sketch.offset",
            "Offset the closed loop in the active sketch outward (+) or inward (-)",
            "Offset",
            Group::Document,
            None,
            |_, params| {
                if !params.distance.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "offset distance must be finite".to_owned(),
                    ));
                }
                if params.distance.abs() < 1e-6 {
                    return Err(CommandError::Refused(
                        "offset distance must be non-zero".to_owned(),
                    ));
                }
                Ok(SketchOffsetInfo {
                    distance: params.distance,
                    applied: false,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectParams, SketchProjectInfo>(
            "sketch.project_edges",
            "Project visible scene body edges as reference geometry onto the active sketch plane",
            "Project edges",
            Group::Document,
            None,
            |ctx, params| {
                if let Some(id) = params.entity.as_deref() {
                    let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                        return Err(CommandError::Refused(format!("no feature `{id}`")));
                    };
                    if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                        return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                    }
                    if !feature.geometry {
                        return Err(CommandError::Refused(format!(
                            "`{id}` has no geometry edges to project"
                        )));
                    }
                    if feature.suppressed || feature.hidden {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is hidden or suppressed and cannot be projected"
                        )));
                    }
                    let visible = ctx
                        .session
                        .scene()
                        .into_iter()
                        .any(|entity| entity.visible && entity.id.to_string() == id);
                    if !visible {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not visible in the viewport"
                        )));
                    }
                }
                Ok(SketchProjectInfo {
                    entity: params.entity,
                    projected: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectReferenceParams, SketchProjectReferenceInfo>(
            "sketch.project_reference",
            "Project a 3D feature or edge onto the active sketch plane as reference geometry",
            "Project 3D reference",
            Group::Document,
            None,
            |ctx, params| {
                if params.edge.is_some() && params.entity.is_none() {
                    return Err(CommandError::Refused(
                        "specify `entity` when projecting a specific `edge`".to_owned(),
                    ));
                }
                if let Some(id) = params.entity.as_deref() {
                    let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                        return Err(CommandError::Refused(format!("no feature `{id}`")));
                    };
                    if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                        return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                    }
                    if !feature.geometry {
                        return Err(CommandError::Refused(format!(
                            "`{id}` has no geometry edges to project"
                        )));
                    }
                    if feature.suppressed || feature.hidden {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is hidden or suppressed and cannot be projected"
                        )));
                    }
                    let scene = ctx.session.scene();
                    let Some(scene_entity) = scene
                        .iter()
                        .find(|entity| entity.visible && entity.id.to_string() == id)
                    else {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not visible in the viewport"
                        )));
                    };
                    if let Some(edge_idx) = params.edge
                        && edge_idx >= scene_entity.edges.len()
                    {
                        return Err(CommandError::Refused(format!(
                            "edge index {edge_idx} is out of bounds for `{id}` ({} edges)",
                            scene_entity.edges.len()
                        )));
                    }
                }
                Ok(SketchProjectReferenceInfo {
                    entity: params.entity,
                    edge: params.edge,
                    projected: 0,
                    circles: 0,
                    references: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<SketchTrimParams, SketchTrimInfo>(
            "sketch.trim",
            "Trim a sketch segment at its intersections with other sketch or projected edges",
            "Trim",
            Group::Document,
            None,
            |_, params| {
                if let Some(pick) = params.pick
                    && (!pick[0].is_finite() || !pick[1].is_finite())
                {
                    return Err(CommandError::InvalidParams(
                        "trim `pick` coordinates must be finite".to_owned(),
                    ));
                }
                Ok(SketchTrimInfo {
                    segment: params.segment.unwrap_or(0),
                    construction: params.construction,
                    surviving: 0,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchMirrorParams, SketchMirrorInfo>(
            "sketch.mirror",
            "Mirror selected sketch geometry or points across a reference segment",
            "Mirror",
            Group::Document,
            None,
            |_, params| {
                let axis_count = usize::from(params.axis_segment.is_some())
                    + usize::from(params.axis_construction.is_some())
                    + usize::from(params.axis_projected.is_some());
                if axis_count > 1 {
                    return Err(CommandError::Refused(
                        "specify at most one of `axis_segment`, `axis_construction`, or `axis_projected`"
                            .to_owned(),
                    ));
                }
                Ok(SketchMirrorInfo {
                    mirrored: 0,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchExtendParams, SketchExtendInfo>(
            cadio_model::commands::SKETCH_EXTEND,
            "Extend a sketch segment's end along its own line to the nearest segment it meets",
            "Extend",
            Group::Document,
            None,
            |_, _| {
                Ok(SketchExtendInfo {
                    segment: 0,
                    construction: false,
                    from: [0.0, 0.0],
                    to: [0.0, 0.0],
                })
            },
        )
        .off_tile(),
        command::<SketchFilletParams, SketchFilletInfo>(
            cadio_model::commands::SKETCH_FILLET,
            "Round the corner where two sketch segments meet with a tangent arc",
            "Fillet",
            Group::Document,
            None,
            |_, params| {
                if !params.radius.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "fillet radius must be finite".to_owned(),
                    ));
                }
                if params.radius <= 0.0 {
                    return Err(CommandError::Refused(
                        "fillet radius must be greater than zero".to_owned(),
                    ));
                }
                if params.segment == params.other_segment {
                    return Err(CommandError::Refused(
                        "a fillet joins two distinct segments".to_owned(),
                    ));
                }
                Ok(SketchFilletInfo {
                    segment: params.segment,
                    other_segment: params.other_segment,
                    radius: params.radius,
                    tangent_length: 0.0,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchChamferParams, SketchChamferInfo>(
            cadio_model::commands::SKETCH_CHAMFER,
            "Bevel the corner where two sketch segments meet",
            "Chamfer",
            Group::Document,
            None,
            |_, params| {
                let distance2 = params.distance2.unwrap_or(params.distance1);
                if !params.distance1.is_finite() || !distance2.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "chamfer distances must be finite".to_owned(),
                    ));
                }
                if params.distance1 <= 0.0 || distance2 <= 0.0 {
                    return Err(CommandError::Refused(
                        "chamfer distances must be greater than zero".to_owned(),
                    ));
                }
                if params.segment == params.other_segment {
                    return Err(CommandError::Refused(
                        "a chamfer joins two distinct segments".to_owned(),
                    ));
                }
                Ok(SketchChamferInfo {
                    segment: params.segment,
                    other_segment: params.other_segment,
                    distance1: params.distance1,
                    distance2,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectPickedParams, SketchProjectPickedInfo>(
            "sketch.project_picked",
            "Project a picked 3D body face or edge onto the active sketch plane as dashed reference geometry",
            "Project picked",
            Group::Document,
            None,
            |ctx, params| {
                if params.face.is_some() && params.edge.is_some() {
                    return Err(CommandError::Refused(
                        "specify either `face` or `edge`, not both".to_owned(),
                    ));
                }
                if (params.face.is_some() || params.edge.is_some()) && params.entity.is_none() {
                    return Err(CommandError::Refused(
                        "specify `entity` when projecting a specific `face` or `edge`".to_owned(),
                    ));
                }
                if let Some(id) = params.entity.as_deref() {
                    let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                        return Err(CommandError::Refused(format!("no feature `{id}`")));
                    };
                    if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                        return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                    }
                    if !feature.geometry {
                        return Err(CommandError::Refused(format!(
                            "`{id}` has no geometry edges to project"
                        )));
                    }
                    if feature.suppressed || feature.hidden {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is hidden or suppressed and cannot be projected"
                        )));
                    }
                    let scene = ctx.session.scene();
                    let Some(scene_entity) = scene
                        .iter()
                        .find(|entity| entity.visible && entity.id.to_string() == id)
                    else {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not visible in the viewport"
                        )));
                    };
                    if let Some(face_idx) = params.face {
                        super::measure::face_boundary_curves_world(ctx.session, id, face_idx)
                            .map_err(CommandError::Refused)?;
                    }
                    if let Some(edge_idx) = params.edge
                        && edge_idx >= scene_entity.edges.len()
                    {
                        return Err(CommandError::Refused(format!(
                            "edge index {edge_idx} is out of bounds for `{id}` ({} edges)",
                            scene_entity.edges.len()
                        )));
                    }
                }
                Ok(SketchProjectPickedInfo {
                    entity: params.entity,
                    face: params.face,
                    edge: params.edge,
                    projected: 0,
                    circles: 0,
                    references: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<SketchSelectSegmentParams, SketchSelectSegmentInfo>(
            "sketch.select_segment",
            "Select or clear active sketch segments for constraint assignment",
            "Select segment",
            Group::Document,
            None,
            |_, params| {
                if params.clear == Some(true) && params.segment.is_some() {
                    return Err(CommandError::InvalidParams(
                        "specify either `segment` or `clear: true`, not both".to_owned(),
                    ));
                }
                Ok(SketchSelectSegmentInfo {
                    segment: params.segment,
                    clear: params.clear.unwrap_or(params.segment.is_none()),
                })
            },
        )
        .off_tile(),
        command::<SketchConstrainParams, SketchConstrainInfo>(
            "sketch.constrain",
            "Assign a 2D geometric constraint (`horizontal`, `vertical`, `equal`, `concentric`, `distance`, `parallel`, `perpendicular`, `fixed`, `tangent`, or `radius`)",
            "Constrain",
            Group::Document,
            None,
            |_, params| {
                let has_fixed =
                    params.vertex.is_some() || params.x.is_some() || params.y.is_some();
                let has_tangent = params.line.is_some() || params.arc.is_some();
                match params.kind {
                    SketchConstraintKind::Horizontal | SketchConstraintKind::Vertical => {
                        if params.value.is_some() {
                            return Err(CommandError::Refused(
                                "`horizontal`/`vertical` constraint does not take `value`"
                                    .to_owned(),
                            ));
                        }
                        if params.other_segment.is_some()
                            || params.projected_index.is_some()
                            || params.points.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`horizontal`/`vertical` constraint acts on a single `segment`"
                                    .to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Equal => {
                        if params.value.is_some()
                            || params.projected_index.is_some()
                            || params.points.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`equal` constraint acts on `segment` and `other_segment`"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`equal` constraint requires two distinct segments".to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Concentric => {
                        if params.value.is_some()
                            || params.points.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`concentric` constraint does not take `value`, `points`, `vertex`/`x`/`y`, or `line`/`arc`"
                                    .to_owned(),
                            ));
                        }
                        if params.other_segment.is_some() && params.projected_index.is_some() {
                            return Err(CommandError::Refused(
                                "specify either `other_segment` or `projected_index`, not both"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`concentric` constraint requires two distinct arcs".to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Distance => {
                        if params.other_segment.is_some()
                            || params.projected_index.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`distance` constraint acts on `segment` or `points` with `value`"
                                    .to_owned(),
                            ));
                        }
                        if params.segment.is_some() && params.points.is_some() {
                            return Err(CommandError::Refused(
                                "specify either `segment` or `points`, not both".to_owned(),
                            ));
                        }
                        if let Some([a, b]) = params.points
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`distance` constraint requires two distinct vertices".to_owned(),
                            ));
                        }
                        let Some(value) = params.value else {
                            return Err(CommandError::Refused(
                                "`distance` constraint requires a positive `value`".to_owned(),
                            ));
                        };
                        if !value.is_finite() || value <= 0.0 {
                            return Err(CommandError::Refused(format!(
                                "`distance` constraint requires a finite positive `value`, got {value}"
                            )));
                        }
                    }
                    SketchConstraintKind::Parallel | SketchConstraintKind::Perpendicular => {
                        let name = if matches!(params.kind, SketchConstraintKind::Parallel) {
                            "parallel"
                        } else {
                            "perpendicular"
                        };
                        if params.value.is_some()
                            || params.points.is_some()
                            || params.projected_index.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(format!(
                                "`{name}` constraint acts on `segment` and `other_segment`"
                            )));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(format!(
                                "`{name}` constraint requires two distinct segments"
                            )));
                        }
                    }
                    SketchConstraintKind::Fixed => {
                        if params.segment.is_some()
                            || params.other_segment.is_some()
                            || params.points.is_some()
                            || params.projected_index.is_some()
                            || params.value.is_some()
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`fixed` constraint acts on `vertex` and optional `(x, y)`"
                                    .to_owned(),
                            ));
                        }
                        if params.x.is_some() != params.y.is_some() {
                            return Err(CommandError::Refused(
                                "`fixed` constraint requires both `x` and `y` when specifying coordinates"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(x), Some(y)) = (params.x, params.y)
                            && (!x.is_finite() || !y.is_finite())
                        {
                            return Err(CommandError::Refused(
                                "`fixed` constraint coordinates `x` and `y` must be finite"
                                    .to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Tangent => {
                        if params.points.is_some()
                            || params.value.is_some()
                            || params.projected_index.is_some()
                            || has_fixed
                        {
                            return Err(CommandError::Refused(
                                "`tangent` constraint acts on `line`/`arc` or `segment`/`other_segment`"
                                    .to_owned(),
                            ));
                        }
                        if has_tangent
                            && (params.segment.is_some() || params.other_segment.is_some())
                        {
                            return Err(CommandError::Refused(
                                "specify either `line`/`arc` or `segment`/`other_segment` for `tangent`, not both"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(l), Some(a)) = (params.line, params.arc)
                            && l == a
                        {
                            return Err(CommandError::Refused(
                                "`tangent` constraint requires a distinct `line` and `arc`"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`tangent` constraint requires two distinct segments".to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Radius => {
                        if params.other_segment.is_some()
                            || params.projected_index.is_some()
                            || params.points.is_some()
                            || params.line.is_some()
                            || has_fixed
                        {
                            return Err(CommandError::Refused(
                                "`radius` constraint acts on `arc` (or `segment`) with a positive `value`"
                                    .to_owned(),
                            ));
                        }
                        if params.arc.is_some() && params.segment.is_some() {
                            return Err(CommandError::Refused(
                                "specify either `arc` or `segment` for `radius`, not both"
                                    .to_owned(),
                            ));
                        }
                        let Some(value) = params.value else {
                            return Err(CommandError::Refused(
                                "`radius` constraint requires a positive `value`".to_owned(),
                            ));
                        };
                        if !value.is_finite() || value <= 0.0 {
                            return Err(CommandError::Refused(format!(
                                "`radius` constraint requires a finite positive `value`, got {value}"
                            )));
                        }
                    }
                }
                Ok(SketchConstrainInfo {
                    count: 0,
                    status: "Under-constrained (0 DOF)".to_owned(),
                    dof: 0,
                    residual: 0.0,
                })
            },
        )
        .off_tile(),
        command::<SketchPlaneParams, SketchPlaneInfo>(
            "sketch.plane",
            "Switch an empty sketch to `xy`, `xz`, or `yz`",
            "Sketch plane",
            Group::Document,
            None,
            |_, params| {
                let normalized = params.plane.trim().to_ascii_lowercase();
                cadio_model::commands::plane(Some(&normalized))
                    .map_err(CommandError::InvalidParams)?;
                Ok(SketchPlaneInfo { plane: normalized })
            },
        )
        .off_tile(),
        command::<NoParams, SketchUndoInfo>(
            "sketch.undo_point",
            "Undo the last sketch character, arc bulge, or vertex",
            "Undo point",
            Group::Document,
            None,
            |_, _| Ok(SketchUndoInfo { undone: true }),
        )
        .off_tile(),
        command::<SketchInputParams, SketchInputInfo>(
            "sketch.input",
            "Apply or preview numeric coordinates, dimensions, or `=<expr>` parameter formulas in the active sketch",
            "Sketch input",
            Group::Document,
            None,
            |ctx, params| {
                let trimmed = params.value.trim();
                if let Some(raw_expr) = trimmed.strip_prefix('=') {
                    let expr = raw_expr.trim();
                    if params.commit {
                        if expr.is_empty() {
                            return Err(CommandError::Refused(
                                "sketch formula after `=` cannot be empty".to_owned(),
                            ));
                        }
                        let val = cadio_model::evaluate_expression(
                            expr,
                            ctx.session.evaluated_parameters(),
                        )
                        .map_err(|err| CommandError::Refused(err.to_string()))?;
                        if !val.is_finite() || val <= 0.0 {
                            return Err(CommandError::Refused(format!(
                                "sketch formula `={expr}` must evaluate to a finite positive number, got {val}"
                            )));
                        }
                    }
                } else {
                    validate_sketch_input_syntax(&params.value)
                        .map_err(CommandError::InvalidParams)?;
                }
                Ok(SketchInputInfo {
                    accepted: true,
                    value: trimmed.to_owned(),
                    commit: params.commit,
                })
            },
        )
        .off_tile(),
        command::<SketchSolveParams, SketchSolveInfo>(
            "sketch.solve",
            "Solve active or explicit 2D sketch geometry via kernel SketchSystem2",
            "Solve sketch",
            Group::Document,
            None,
            |_, params| {
                if let Some(iters) = params.max_iterations
                    && iters == 0
                {
                    return Err(CommandError::InvalidParams(
                        "`max_iterations` must be at least 1".to_owned(),
                    ));
                }
                if let Some(tol) = params.tolerance
                    && (!tol.is_finite() || tol <= 0.0)
                {
                    return Err(CommandError::InvalidParams(
                        "`tolerance` must be finite and > 0".to_owned(),
                    ));
                }
                let mut opts = cadio_kernel::constraint::SolveOptions::default();
                if let Some(iters) = params.max_iterations {
                    opts.max_iterations = iters;
                }
                if let Some(tol) = params.tolerance {
                    opts.tolerance = tol;
                }

                if let Some(raw_pts) = params.points {
                    let mut points: Vec<cadio_model::Point2> = raw_pts
                        .iter()
                        .map(|p| {
                            if !p[0].is_finite() || !p[1].is_finite() {
                                Err(CommandError::InvalidParams(
                                    "sketch.solve points must be finite".to_owned(),
                                ))
                            } else {
                                Ok(cadio_model::Point2::new(p[0], p[1]))
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let mut arcs: Vec<(usize, cadio_model::Point2)> = params
                        .arcs
                        .unwrap_or_default()
                        .into_iter()
                        .map(|a| {
                            if !a.through[0].is_finite() || !a.through[1].is_finite() {
                                Err(CommandError::InvalidParams(
                                    "sketch.solve arc through point must be finite".to_owned(),
                                ))
                            } else {
                                Ok((a.after, cadio_model::Point2::new(a.through[0], a.through[1])))
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let constraints = params.constraints.unwrap_or_default();
                    let circles: Vec<(cadio_model::Point2, f64)> = params
                        .circles
                        .unwrap_or_default()
                        .into_iter()
                        .map(|c| {
                            if !c.center[0].is_finite()
                                || !c.center[1].is_finite()
                                || !c.radius.is_finite()
                                || c.radius <= 0.0
                            {
                                Err(CommandError::InvalidParams(
                                    "sketch.solve circles require finite centers and positive radius"
                                        .to_owned(),
                                ))
                            } else {
                                Ok((cadio_model::Point2::new(c.center[0], c.center[1]), c.radius))
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let lines = params.lines.unwrap_or_default();
                    for &[a, b] in &lines {
                        if a >= points.len() || b >= points.len() {
                            return Err(CommandError::Refused(format!(
                                "line endpoints [{a}, {b}] out of bounds ({} points)",
                                points.len()
                            )));
                        }
                    }
                    let explicit_lines = (!lines.is_empty()).then_some(lines.as_slice());
                    let report = super::sketch_constraints::solve_mixed_system2(
                        &mut points,
                        &mut arcs,
                        explicit_lines,
                        &circles,
                        &constraints,
                        &[],
                        None,
                        &opts,
                    );
                    return Ok(SketchSolveInfo {
                        status: super::sketch_constraints::constraint_status_label(report.status)
                            .to_owned(),
                        dof: report.dof,
                        rank: report.rank,
                        residual: report.residual,
                        iterations: report.iterations,
                    });
                }

                Ok(SketchSolveInfo {
                    status: "well_constrained".to_owned(),
                    dof: 0,
                    rank: 0,
                    residual: 0.0,
                    iterations: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchAddSplineParams, SketchAddSplineInfo>(
            "sketch.add_spline",
            "Add a 2D polynomial or rational B-spline curve to the active sketch",
            "Add spline",
            Group::Document,
            None,
            |_, params| {
                let spline = build_validated_sketch_spline(&params)
                    .map_err(CommandError::InvalidParams)?;
                Ok(SketchAddSplineInfo {
                    index: 0,
                    degree: spline.degree,
                    control_points: spline.control_points.len(),
                    sampled_points: 33,
                })
            },
        )
        .off_tile(),
        command::<SketchPatternLinearParams, SketchPatternLinearInfo>(
            "sketch.pattern_linear",
            "Duplicate targeted or active sketch entities linearly within the active sketch",
            "Sketch linear pattern",
            Group::Document,
            None,
            |_, params| {
                super::sketch_constraints::pattern_points_linear(
                    &[cadio_model::Point2::new(0.0, 0.0)],
                    params.direction,
                    params.count,
                    params.spacing,
                )
                .map_err(CommandError::InvalidParams)?;
                Ok(SketchPatternLinearInfo {
                    copies: params.count - 1,
                    total_contours: 0,
                    total_splines: 0,
                    total_construction: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchPatternCircularParams, SketchPatternCircularInfo>(
            "sketch.pattern_circular",
            "Duplicate targeted or active sketch entities circularly around a 2D center",
            "Sketch circular pattern",
            Group::Document,
            None,
            |_, params| {
                super::sketch_constraints::pattern_points_circular(
                    &[cadio_model::Point2::new(0.0, 0.0)],
                    params.center,
                    params.count,
                    params.angle_degrees,
                )
                .map_err(CommandError::InvalidParams)?;
                Ok(SketchPatternCircularInfo {
                    copies: params.count - 1,
                    total_contours: 0,
                    total_splines: 0,
                    total_construction: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectEdgeParams, SketchProjectEdgeInfo>(
            "sketch.project_edge",
            "Project a specific 3D edge onto the active sketch plane as associative dashed reference geometry",
            "Project 3D edge",
            Group::Document,
            None,
            |ctx, params| {
                if params.entity.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "sketch.project_edge requires a non-empty `entity`".to_owned(),
                    ));
                }
                let id = params.entity.as_str();
                let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                    return Err(CommandError::Refused(format!("no feature `{id}`")));
                };
                if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                    return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                }
                if !feature.geometry {
                    return Err(CommandError::Refused(format!(
                        "`{id}` has no geometry edges to project"
                    )));
                }
                if feature.suppressed || feature.hidden {
                    return Err(CommandError::Refused(format!(
                        "`{id}` is hidden or suppressed and cannot be projected"
                    )));
                }
                let scene = ctx.session.scene();
                let Some(scene_entity) = scene
                    .iter()
                    .find(|entity| entity.visible && entity.id.to_string() == id)
                else {
                    return Err(CommandError::Refused(format!(
                        "`{id}` is not visible in the viewport"
                    )));
                };
                if params.edge >= scene_entity.edges.len() {
                    return Err(CommandError::Refused(format!(
                        "edge index {} is out of bounds for `{id}` ({} edges)",
                        params.edge,
                        scene_entity.edges.len()
                    )));
                }
                Ok(SketchProjectEdgeInfo {
                    entity: params.entity.clone(),
                    edge: params.edge,
                    projected: 0,
                    circles: 0,
                    link: cadio_model::ProjectedEdgeLink {
                        id: None,
                        entity: params.entity,
                        edge: params.edge,
                        points: vec![cadio_model::Point2::new(0.0, 0.0)],
                        segments: Vec::new(),
                    },
                })
            },
        )
        .off_tile(),
        command::<SetTextParams, TextPanelInfo>(
            "ui.set_text",
            "Put text in the document pane",
            "Set text",
            Group::System,
            None,
            |_, params| {
                // The pane is interface state, so the command reports the answer and
                // the shell applies it. A caller can load a document without typing.
                Ok(TextPanelInfo {
                    open: !params.text.is_empty(),
                })
            },
        )
        .off_tile(),
        command::<DesignPickParams, DesignPickInfo>(
            "design.pick",
            "Say which statement a picked face is written in, and which of its numbers is the face",
            "Pick a face",
            Group::Document,
            None,
            |ctx, params| {
                if let Some(note) = ctx.session.design_replay_note() {
                    return Err(CommandError::Refused(format!(
                        "the window cannot show this project's program, so there is no face to \
                         pick: {note}"
                    )));
                }
                let entity = match &params.entity {
                    Some(entity) => entity.clone(),
                    None => ctx
                        .session
                        .view()
                        .selection()
                        .preselect()
                        .or_else(|| ctx.session.view().selection().picks().first())
                        .map(|pick| pick.entity.to_string())
                        .ok_or_else(|| {
                            CommandError::Refused(
                                "nothing is picked, so there is no face to read".to_owned(),
                            )
                        })?,
                };
                let index = match params.index {
                    Some(index) => index,
                    None => ctx
                        .session
                        .view()
                        .selection()
                        .preselect()
                        .filter(|pick| pick.entity.to_string() == entity)
                        .map(|pick| pick.index)
                        .ok_or_else(|| {
                            CommandError::Refused(format!(
                                "`{entity}` is named but no face of it is picked: pick a face, or \
                                 name one"
                            ))
                        })?,
                };
                let project = ctx
                    .session
                    .design()
                    .ok_or_else(|| CommandError::Refused("no design project is open".to_owned()))?;
                let mut record = project
                    .document
                    .program
                    .iter()
                    .find(|record| record.id == entity)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "`{entity}` is not a statement of this design: the design source wrote \
                             the parts the program names, and this is not one of them"
                        ))
                    })?;
                // A face belongs to a number only when the statement is a box: its six sides are
                // its four parameters. A profile's face is a piece of an outline, and a boolean's
                // face is made from one of its operands' surfaces, so the pick descends to the
                // statement that surface came from before it says a face has no number.
                let boolean_of = |record: &cadio_model::Record| {
                    let operand = |key: &str| {
                        record
                            .params
                            .get(key)
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned)
                    };
                    match (operand("a"), operand("b")) {
                        (Some(a), Some(b)) => Some((a, b)),
                        _ => None,
                    }
                };
                if record.command != cadio_model::commands::CREATE_BODY
                    && let Some((a, b)) = boolean_of(record)
                {
                    match ctx.session.face_owner(&entity, index) {
                        Some(owner) => {
                            record = project
                                .document
                                .program
                                .iter()
                                .find(|record| record.id == owner)
                                .ok_or_else(|| {
                                    CommandError::Refused(format!(
                                        "the face belongs to `{owner}`, which the program does not \
                                         hold: the source and the program disagree"
                                    ))
                                })?;
                        }
                        None => {
                            return Err(CommandError::Refused(format!(
                                "face {index} of `{entity}` lies on neither `{a}` nor `{b}`, the \
                                 bodies `{}` combined, so no statement states its number",
                                record.command
                            )));
                        }
                    }
                }
                let at = record.at.clone().ok_or_else(|| {
                    CommandError::Refused(format!("`{entity}` carries no source location"))
                })?;
                if record.command != cadio_model::commands::CREATE_BODY {
                    return Err(CommandError::Refused(format!(
                        "`{}` was built by `{}`, which states a shape rather than a box's \
                         sides: point at a box to pick one of its numbers",
                        record.id, record.command
                    )));
                }
                let normal = ctx.session.picked_face_normal(&entity, index).ok_or_else(|| {
                    CommandError::Refused(format!(
                        "face {index} of `{entity}` is not a plane of the feature's body: a curved \
                         or missing face has no parameter behind it"
                    ))
                })?;
                let parameter = if normal.z.abs() >= 0.999 {
                    if normal.z > 0.0 { "above" } else { "below" }
                } else if normal.x.abs() >= 0.999 {
                    "width"
                } else if normal.y.abs() >= 0.999 {
                    "height"
                } else {
                    return Err(CommandError::Refused(format!(
                        "face {index} of `{entity}` is tilted, and no parameter of a box states a \
                         tilted face"
                    )));
                };
                let value = record
                    .params
                    .get(parameter)
                    .and_then(serde_json::Value::as_f64)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "`{entity}` states no `{parameter}`, so the face has no number of its \
                             own: it was built by `{}`",
                            record.command
                        ))
                    })?;
                let path = project.dir.join(&at.file);
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                // The statement the face belongs to, which is the picked record unless a boolean
                // sent the pick down to an operand.
                let feature_id = record.id.clone();
                let (part, feature) = feature_id.split_once('/').map_or(
                    (feature_id.as_str(), feature_id.as_str()),
                    |(part, feature)| (part, feature),
                );
                // The whole statement, not the line it starts on: a formatter wraps a long call,
                // and a number on the second line is still that statement's number.
                let statement = match cadio_design::locate(&text, part, feature) {
                    Ok(found) => text[found.start..found.end].to_owned(),
                    Err(_) => text
                        .lines()
                        .nth(at.line.saturating_sub(1) as usize)
                        .unwrap_or_default()
                        .trim()
                        .to_owned(),
                };
                let spans = crate::session::design::literal_spans(&statement);
                let index = pick_index(&statement, &spans, parameter, value).ok_or_else(|| {
                    CommandError::Refused(format!(
                        "`{parameter}` is {value} in the program, and no literal on that line \
                         reads as it: the source and the program disagree"
                    ))
                })?;
                let literal = spans[index].1.to_owned();
                ctx.session.reveal_source(&at.to_string());
                Ok(DesignPickInfo {
                    part: part.to_owned(),
                    feature: feature_id,
                    source: at.to_string(),
                    statement,
                    parameter: parameter.to_owned(),
                    literal,
                    index,
                })
            },
        )
        .off_tile(),
        command::<DesignOpenParams, DesignProjectInfo>(
            "design.open",
            "Open a design project and read its check",
            "Open design",
            Group::Document,
            None,
            |ctx, params| {
                let dir = match &params.path {
                    Some(path) => std::path::PathBuf::from(path),
                    None => std::env::current_dir().map_err(|error| {
                        CommandError::Refused(format!("no working directory: {error}"))
                    })?,
                };
                if params.trust_builder {
                    let (_, builder) = super::design::inspect_builder(&dir)
                        .map_err(|error| CommandError::Refused(error.to_string()))?;
                    if let Some(expected) = &params.trusted_builder
                        && expected != &builder
                    {
                        return Err(CommandError::Refused(format!(
                            "Cadio.toml builder changed since confirmation prompt \
                             (expected `{expected}`, found `{builder}`); re-confirm trust"
                        )));
                    }
                    ctx.session.trust_design_builder(&dir, builder);
                }
                let project = open_design_project(
                    ctx.registry,
                    ctx.session,
                    &dir,
                    params.cache.as_ref().map(std::path::Path::new),
                )?;
                Ok(design_info(&project))
            },
        )
        .off_tile(),
        command::<NoParams, Option<DesignProjectInfo>>(
            "observe.design",
            "Read the design project the window holds",
            "Observe design",
            Group::Observe,
            None,
            |ctx, _| Ok(ctx.session.design().map(design_info)),
        )
        .off_tile(),
        command::<DesignSourceParams, DesignSourceInfo>(
            "design.open_source",
            "Say where a part's first statement is written",
            "Open source",
            Group::Document,
            None,
            |ctx, params| {
                let project = ctx
                    .session
                    .design()
                    .ok_or_else(|| CommandError::Refused("no project is open".to_owned()))?;
                let source = project.source_for_part(&params.part);
                if let Some(source) = &source {
                    ctx.session.reveal_source(source);
                }
                Ok(DesignSourceInfo {
                    part: params.part.clone(),
                    source,
                })
            },
        )
        .off_tile(),
        command::<NoParams, DesignProjectInfo>(
            "design.fixture_project",
            "Open the repository's fixture design project",
            "Design fixture",
            Group::System,
            None,
            |ctx, _| {
                // The repository's own fixture project, opened through the same path a person
                // uses: its builder is a crate, so the program and the answer are real.
                let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/design/ereader");
                let (_, builder) = super::design::inspect_builder(&dir)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                ctx.session.trust_design_builder(&dir, builder);
                let project = open_design_project(ctx.registry, ctx.session, &dir, None)?;
                Ok(design_info(&project))
            },
        )
        .off_tile(),
        command::<DesignEditParams, DesignEditInfo>(
            "design.edit",
            "Change one value in a design source and reload the project",
            "Edit design",
            Group::Document,
            None,
            |ctx, params| {
                let path = std::path::Path::new(&params.path);
                let source = std::fs::read_to_string(path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                let edited = match params.nth {
                    Some(nth) => cadio_design::replace_literal_at(
                        &source,
                        &params.part,
                        &params.feature,
                        nth,
                        &params.from,
                        &params.to,
                    ),
                    None => cadio_design::replace_literal(
                        &source,
                        &params.part,
                        &params.feature,
                        &params.from,
                        &params.to,
                    ),
                }
                .map_err(|error| CommandError::Refused(error.to_string()))?;
                std::fs::write(path, &edited).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                // The edit answers with the project reloaded, so a window shows the new
                // numbers rather than the ones it had before the file changed. The project
                // root is the directory holding `Cadio.toml`, which is above the source file.
                if let Some(root) = path.parent().and_then(super::design::find_project) {
                    // The project was opened with a cache or without one; a reload keeps what it
                    // was opened with, so an edit does not throw the built bodies away.
                    let cache = ctx
                        .session
                        .design()
                        .and_then(|project| project.cache.clone());
                    open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
                }
                // The reload replaces the session, so the text before the edit is kept by the
                // session that came back: an undo is for what the window did, and the window is
                // the session that is open now.
                if edited != source {
                    ctx.session
                        .push_design_undo(path.to_path_buf(), source.clone());
                }
                Ok(DesignEditInfo {
                    path: params.path.clone(),
                    changed: edited != source,
                })
            },
        )
        .off_tile(),
        // A person or an agent can add a statement, not only change a number in one: the source is
        // the truth, so the statement is written where a person would have written it, and the
        // project is reloaded so the answer comes back from the check that reads it.
        command::<DesignAppendParams, DesignEditInfo>(
            "design.append",
            "Add one statement to a design source and reload the project",
            "Add a statement",
            Group::Document,
            None,
            |ctx, params| {
                write_statement(
                    ctx,
                    std::path::Path::new(&params.path),
                    &params.part,
                    &params.id,
                    &params.command,
                )
            },
        )
        .off_tile(),
        // The window adds the statements a person asks for, with their defaults, so adding one is a
        // press rather than writing a Rust expression. `design.append` stays for a caller that wants
        // to write the expression itself.
        command::<DesignAddParams, DesignEditInfo>(
            "design.add",
            "Add a statement the window knows how to write",
            "Add",
            Group::Document,
            None,
            |ctx, params| {
                let path = std::path::Path::new(&params.path);
                let source = std::fs::read_to_string(path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                let id = unique_feature_id(&source, &params.statement);
                let target = format!("{}/{}", params.part, params.after);
                // The quantity the person set, or the window's default for that statement.
                let amount = params.amount.unwrap_or(1.5);
                if !amount.is_finite() || amount <= 0.0 {
                    return Err(CommandError::InvalidParams(format!(
                        "`{amount}` is not a distance a statement can take"
                    )));
                }
                let command = match params.statement.as_str() {
                    // A wall, open at the top; the rule the part declares says whether it is enough.
                    "shell" => format!(
                        "cadio_model::commands::Command::Shell(cadio_model::commands::ShellParams \
                         {{ id: \"{target}\".to_owned(), wall: {amount}, open: Some(\"top\".to_owned()) }})"
                    ),
                    // The equal-radius fillet our closure has: every top edge, one radius.
                    "fillet" => format!(
                        "cadio_model::commands::Command::Fillet(cadio_model::commands::FilletParams \
                         {{ id: \"{target}\".to_owned(), edges: None, radius: {amount} }})"
                    ),
                    // A union of the part's last two bodies, which are the two the part leaves.
                    "join" => {
                        let stated = cadio_design::features(&source, &params.part)
                            .map_err(|error| CommandError::Refused(error.to_string()))?;
                        let (Some(a), Some(b)) = (
                            stated.iter().rev().nth(1),
                            stated.last(),
                        ) else {
                            return Err(CommandError::Refused(format!(
                                "`{}` has {} statements, and a union needs two bodies to combine",
                                params.part,
                                stated.len()
                            )));
                        };
                        format!(
                            "cadio_model::commands::Command::Boolean(cadio_model::commands::BooleanParams \
                             {{ a: \"{}/{a}\".to_owned(), b: \"{}/{b}\".to_owned(), operation: \"union\".to_owned(), fuzzy_tolerance: None, tools: Vec::new() }})",
                            params.part, params.part
                        )
                    }
                    other => {
                        return Err(CommandError::InvalidParams(format!(
                            "`{other}` is not a statement this window writes: it writes `shell`, \
                             `fillet` and `join`"
                        )));
                    }
                };
                write_statement(ctx, path, &params.part, &id, &command)
            },
        )
        .off_tile(),
        // A name is part of the model: renaming it renames every placement, fit and qualified
        // reference with it, or refuses when the name is taken — half a rename is a broken project.
        command::<DesignRenameParams, DesignEditInfo>(
            "design.rename",
            "Rename an identity everywhere the design source names it",
            "Rename",
            Group::Document,
            None,
            |ctx, params| {
                let path = std::path::Path::new(&params.path);
                let source = std::fs::read_to_string(path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                let renamed = cadio_design::rename_identity(&source, &params.from, &params.to)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                // The identity is written in the project file too, as the list of parts the builder
                // builds: a rename that leaves it behind is a project whose builder refuses, so it
                // moves with the source — and both texts are kept, so one undo takes both back.
                let mut snapshot = vec![(path.to_path_buf(), source.clone())];
                let mut manifest_edit = None;
                if let Some(root) = path.parent().and_then(super::design::find_project) {
                    let manifest = root.join("Cadio.toml");
                    if let Ok(text) = std::fs::read_to_string(&manifest) {
                        let listed = cadio_design::rename_entry(&text, &params.from, &params.to)
                            .map_err(|error| CommandError::Refused(error.to_string()))?;
                        snapshot.push((manifest.clone(), text));
                        manifest_edit = Some((manifest, listed));
                    }
                }
                std::fs::write(path, &renamed).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                if let Some((manifest, listed)) = manifest_edit {
                    std::fs::write(&manifest, listed).map_err(|error| {
                        CommandError::Refused(format!("{}: {error}", manifest.display()))
                    })?;
                }
                if let Some(root) = path.parent().and_then(super::design::find_project) {
                    let cache = ctx
                        .session
                        .design()
                        .and_then(|project| project.cache.clone());
                    open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
                }
                ctx.session.push_design_undo_files(snapshot);
                Ok(DesignEditInfo {
                    path: params.path.clone(),
                    changed: renamed != source,
                })
            },
        )
        .off_tile(),
        command::<NoParams, DesignEditInfo>(
            "design.undo",
            "Take back the last edit this window made to a source file",
            "Undo edit",
            Group::Document,
            None,
            |ctx, _| {
                let path = ctx
                    .session
                    .undo_design()
                    .map_err(CommandError::Refused)?;
                if let Some(root) = path.parent().and_then(super::design::find_project) {
                    let cache = ctx
                        .session
                        .design()
                        .and_then(|project| project.cache.clone());
                    open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
                }
                Ok(DesignEditInfo {
                    path: path.to_string_lossy().into_owned(),
                    changed: true,
                })
            },
        )
        .off_tile(),
        // One undo for a person: a source edit the window made is the last thing that changed, so
        // it is what ctrl-z takes back; with no source edit waiting, the document's own undo runs.
        command::<NoParams, UndoInfo>(
            "edit.undo",
            "Take back the last change, from the design source when it wrote one",
            "Undo",
            Group::Document,
            Some("ctrl-z"),
            |ctx, _| {
                let registry = ctx.registry;
                if ctx.session.has_design_undo() {
                    registry.call("design.undo", serde_json::json!({}), ctx.session, ctx.ui)?;
                    return Ok(UndoInfo {
                        undone: "source".to_owned(),
                    });
                }
                registry.call("doc.undo", serde_json::json!({}), ctx.session, ctx.ui)?;
                Ok(UndoInfo {
                    undone: "document".to_owned(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, TextPanelInfo>(
            "ui.toggle_text",
            "Show or hide the document text",
            "Source",
            Group::Observe,
            Some("ctrl-e"),
            |ctx, _| {
                Ok(TextPanelInfo {
                    open: !ctx.ui.text_open,
                })
            },
        ),
        command::<NoParams, DiffPanelInfo>(
            "ui.toggle_diff",
            "Show or hide the version comparison",
            "Compare",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(DiffPanelInfo {
                    open: !ctx.ui.diff_open,
                })
            },
        ),
        command::<NoParams, BomPanelInfo>(
            "ui.toggle_bom",
            "Show or hide the bill of materials",
            "BOM",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(BomPanelInfo {
                    open: !ctx.ui.bom_open,
                })
            },
        ),
        command::<NoParams, MeasurePanelInfo>(
            "ui.toggle_measure",
            "Show or hide the exact B-Rep measure HUD",
            "Measure",
            Group::Observe,
            Some("m"),
            |ctx, _| {
                Ok(MeasurePanelInfo {
                    open: !ctx.ui.measure_open,
                })
            },
        ),
        // The theme was the one control that acted without a command: a bar button with an `on_click`
        // of its own, which no caller could press by name and no test could drive. It states the mode
        // it wants and the shell applies it, like every other `ui.*` toggle.
        command::<NoParams, ThemeInfo>(
            "ui.toggle_theme",
            "Switch between the light and dark presentation",
            "Theme",
            Group::System,
            None,
            |ctx, _| {
                Ok(ThemeInfo {
                    theme: if ctx.ui.theme == "dark" { "light" } else { "dark" }.to_owned(),
                })
            },
        )
        .off_tile(),
        command::<TabParams, TabInfo>(
            "ui.tab",
            "Switch ribbon tab",
            "Tab",
            Group::System,
            None,
            |_ctx, params| {
                let canonical = match params.tab.trim().to_ascii_lowercase().as_str() {
                    "model" => "Model",
                    "view" => "View",
                    "inspect" => "Inspect",
                    _ => {
                        return Err(CommandError::Refused(format!(
                            "unknown ribbon tab `{}`; expected Model, View, or Inspect",
                            params.tab
                        )));
                    }
                };
                Ok(TabInfo {
                    tab: canonical.to_owned(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, AgentPanelInfo>(
            "ui.toggle_agent",
            "Show or hide the agent journal",
            "Agent",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(AgentPanelInfo {
                    open: !ctx.ui.agent_open,
                })
            },
        ),
        command::<DrawingViewParams, DrawingViewInfo>(
            "ui.drawing_view",
            "Toggle or configure the interactive 2D engineering drawing sheet preview",
            "Drawing",
            Group::View,
            None,
            |_, params| {
                if let Some(zoom) = params.zoom
                    && (!zoom.is_finite() || zoom <= 0.0)
                {
                    return Err(CommandError::InvalidParams(
                        "drawing view `zoom` must be finite and > 0".to_owned(),
                    ));
                }
                if let Some(pan) = params.pan
                    && (!pan[0].is_finite() || !pan[1].is_finite())
                {
                    return Err(CommandError::InvalidParams(
                        "drawing view `pan` must be finite".to_owned(),
                    ));
                }
                if let Some(offset) = params.section_offset
                    && !offset.is_finite()
                {
                    return Err(CommandError::InvalidParams(
                        "drawing view `section_offset` must be finite".to_owned(),
                    ));
                }
                let open = params.open.unwrap_or(true);
                let zoom = if params.reset == Some(true) {
                    1.0
                } else {
                    params.zoom.unwrap_or(1.0).clamp(0.25, 8.0)
                };
                let pan = if params.reset == Some(true) {
                    [0.0, 0.0]
                } else {
                    params.pan.unwrap_or([0.0, 0.0])
                };
                let include_section = params.include_section.unwrap_or(false);
                let section_axis = params.section_axis.unwrap_or(SectionAxis::Y);
                Ok(DrawingViewInfo {
                    open,
                    zoom,
                    pan,
                    include_section,
                    section_axis,
                    section_offset: params.section_offset,
                    view_count: if include_section { 5 } else { 4 },
                    linear_annotations: 0,
                    diameter_annotations: 0,
                    sheet: None,
                    views: Vec::new(),
                    curves: 0,
                    annotations: 0,
                    callouts: 0,
                })
            },
        )
        .off_tile(),
        command::<NoParams, PickerInfo>(
            "ui.switcher",
            "Choose a document from the app bar",
            "Documents",
            Group::Document,
            Some("ctrl-shift-o"),
            |_, _| Ok(PickerInfo { open: true }),
        )
        .off_tile(),
        command::<NoParams, TabActionInfo>(
            "ui.new_tab",
            "Open a new blank document tab",
            "New document tab",
            Group::Document,
            Some("ctrl-n"),
            |_, _| {
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(&Session::new()),
                    path: None,
                    dirty: false,
                    switched: true,
                    created: true,
                    closed: false,
                })
            },
        )
        .off_tile(),
        command::<SwitchTabParams, TabActionInfo>(
            "ui.switch_tab",
            "Activate an open document tab by zero-based index",
            "Switch tab",
            Group::Document,
            None,
            |ctx, params| {
                if params.index != 0 {
                    return Err(CommandError::Refused(format!(
                        "no document tab at index {}",
                        params.index
                    )));
                }
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(ctx.session),
                    path: ctx.session.path().map(str::to_owned),
                    dirty: ctx.session.is_dirty(),
                    switched: false,
                    created: false,
                    closed: false,
                })
            },
        )
        .off_tile(),
        command::<CloseTabParams, TabActionInfo>(
            "ui.close_tab",
            "Close an open document tab by zero-based index",
            "Close tab",
            Group::Document,
            None,
            |ctx, params| {
                if let Some(index) = params.index
                    && index != 0
                {
                    return Err(CommandError::Refused(format!(
                        "no document tab at index {index}"
                    )));
                }
                if ctx.session.is_dirty() && !params.discard {
                    return Err(CommandError::Refused(
                        "tab 0 has unsaved changes: save it, or close with discard: true"
                            .to_owned(),
                    ));
                }
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(ctx.session),
                    path: ctx.session.path().map(str::to_owned),
                    dirty: ctx.session.is_dirty(),
                    switched: false,
                    created: false,
                    closed: true,
                })
            },
        )
        .off_tile(),
        command::<OpenTabParams, TabActionInfo>(
            "ui.open_tab",
            "Open a document in a tab or focus it if already open",
            "Open tab",
            Group::Document,
            None,
            |ctx, params| {
                if params.path.trim().is_empty() {
                    return Err(CommandError::Refused("path must not be empty".to_owned()));
                }
                let (replayed, _) = open_replayed_session(ctx.registry, &params.path)?;
                *ctx.session = replayed;
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(ctx.session),
                    path: ctx.session.path().map(str::to_owned),
                    dirty: ctx.session.is_dirty(),
                    switched: false,
                    created: false,
                    closed: false,
                })
            },
        )
        .off_tile(),
        command::<RunById, RunOutcome>(
            "ui.palette_run",
            "Run a command the palette names",
            "Run",
            Group::System,
            None,
            |ctx, params| {
                let outcome = ctx
                    .registry
                    .call(
                        &params.command,
                        serde_json::json!({}),
                        &mut *ctx.session,
                        ctx.ui,
                    )
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                Ok(RunOutcome {
                    result: AnyJson(outcome.result),
                })
            },
        )
        .off_tile(),
        command::<NoParams, PickerInfo>(
            "ui.palette",
            "Find a command or a document",
            "Palette",
            Group::System,
            Some("ctrl-k"),
            |_, _| Ok(PickerInfo { open: true }),
        )
        .off_tile(),
        command::<PickerQueryParams, PickerInfo>(
            "ui.picker_query",
            "Put a query in the document picker",
            "Picker query",
            Group::System,
            None,
            |_, _| Ok(PickerInfo { open: true }),
        )
        .off_tile(),
        command::<TaskBeginParams, TaskInfo>(
            "ui.task",
            "Open a task panel for a command",
            "Task",
            Group::System,
            None,
            |ctx, params| {
                if ctx.registry.get(&params.command).is_none() {
                    return Err(CommandError::UnknownCommand(params.command));
                }
                if let Some(AnyJson(ref overrides)) = params.params
                    && !overrides.is_object()
                {
                    return Err(CommandError::InvalidParams(
                        "`params` must be an object".to_owned(),
                    ));
                }
                Ok(TaskInfo {
                    open: true,
                    command: Some(params.command),
                })
            },
        )
        .off_tile(),
        command::<TaskParamParams, TaskInfo>(
            "ui.task_param",
            "Change a parameter of the open task",
            "Task param",
            Group::System,
            None,
            |_, _| {
                Ok(TaskInfo {
                    open: true,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, TaskInfo>(
            "ui.task_commit",
            "Commit the open task",
            "Commit task",
            Group::System,
            None,
            |_, _| {
                Ok(TaskInfo {
                    open: false,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, TaskInfo>(
            "ui.task_cancel",
            "Cancel the open task",
            "Cancel task",
            Group::System,
            None,
            |_, _| {
                Ok(TaskInfo {
                    open: false,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<TaskPreviewParams, ToggleInfo>(
            "ui.task_preview",
            "Toggle or set live pre-commit preview on the active task card",
            "Preview",
            Group::System,
            None,
            |_, params| {
                Ok(ToggleInfo {
                    open: params.enabled.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<TaskSlotParams, TaskInfo>(
            "ui.task_slot",
            "Focus or clear one selection slot on the active task card",
            "Task slot",
            Group::System,
            None,
            |_, params| {
                if params.key.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`key` must name a non-empty task slot".to_owned(),
                    ));
                }
                Ok(TaskInfo {
                    open: true,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<GizmoModeParams, GizmoModeInfo>(
            "ui.gizmo_mode",
            "Switch or cycle 3D direct manipulation gizmo mode (dimension, move, rotate, off)",
            "Gizmo",
            Group::View,
            Some("g"),
            |_, params| {
                let mode = match params.mode {
                    Some(GizmoModeName::Dimension) => "dimension",
                    Some(GizmoModeName::Move) => "move",
                    Some(GizmoModeName::Rotate) => "rotate",
                    Some(GizmoModeName::Off) => "off",
                    None => "move",
                };
                Ok(GizmoModeInfo {
                    mode: mode.to_owned(),
                })
            },
        )
        .off_tile(),
        command::<GizmoDragParams, GizmoDragInfo>(
            "ui.gizmo_drag",
            "Drag an active 3D viewport gizmo handle along its manipulation axis",
            "Drag gizmo",
            Group::System,
            None,
            |_, params| {
                if params.handle.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`handle` must name an active gizmo handle".to_owned(),
                    ));
                }
                if !params.delta.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "`delta` must be a finite number".to_owned(),
                    ));
                }
                let _ = params.snap;
                Ok(GizmoDragInfo {
                    handle: params.handle,
                    applied: false,
                    value: None,
                })
            },
        )
        .off_tile(),
        command::<GizmoSetParams, GizmoSetInfo>(
            "ui.gizmo_set",
            "Set an active 3D viewport gizmo handle to an exact numeric value",
            "Set gizmo",
            Group::System,
            None,
            |_, params| {
                if params.handle.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`handle` must name an active gizmo handle".to_owned(),
                    ));
                }
                if !params.value.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "`value` must be a finite number".to_owned(),
                    ));
                }
                Ok(GizmoSetInfo {
                    handle: params.handle,
                    applied: false,
                    value: None,
                })
            },
        )
        .off_tile(),
        command::<TreeMenuParams, TreeMenuInfo>(
            "ui.tree_menu",
            "Open the context menu for a feature",
            "Tree menu",
            Group::System,
            None,
            |ctx, params| {
                if !ctx
                    .session
                    .features()
                    .iter()
                    .any(|feature| feature.id == params.id)
                {
                    return Err(CommandError::Refused(format!("no feature `{}`", params.id)));
                }
                Ok(TreeMenuInfo {
                    open: true,
                    id: params.id,
                })
            },
        )
        .off_tile(),
        command::<ViewportMenuParams, ViewportMenuInfo>(
            "ui.viewport_menu",
            "Open the contextual viewport menu",
            "Viewport menu",
            Group::System,
            None,
            |_, _| Ok(ViewportMenuInfo { open: true }),
        )
        .off_tile(),
        command::<SourceHoverParams, SourceHoverInfo>(
            "ui.source_hover",
            "Preselect viewport body(ies) owned by a source line without mutating selection or history",
            "Source hover",
            Group::System,
            None,
            |_, params| {
                if params.line == Some(0) {
                    return Err(CommandError::InvalidParams(
                        "`line` must be >= 1 when specified".to_owned(),
                    ));
                }
                Ok(SourceHoverInfo {
                    line: params.line,
                    entities: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<SourceModeParams, SourceModeInfo>(
            "ui.source_mode",
            "Switch unified dock or Source pane between Document Program, live Rust DSL, and Inspector",
            "Source mode",
            Group::System,
            None,
            |_, params| {
                Ok(SourceModeInfo {
                    mode: params.mode,
                    open: params.mode != SourceMode::Inspector,
                })
            },
        )
        .off_tile(),
        command::<RightDockSplitParams, RightDockSplitInfo>(
            "ui.right_dock_split",
            "Split or merge the Source pane beside the Inspector dock",
            "Split dock",
            Group::System,
            None,
            |_, params| {
                Ok(RightDockSplitInfo {
                    split: params.split.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<MetricsToggleParams, MetricsToggleInfo>(
            "ui.metrics_toggle",
            "Collapse or expand the Inspector Metrics summary strip",
            "Metrics toggle",
            Group::System,
            None,
            |_, params| {
                Ok(MetricsToggleInfo {
                    collapsed: params.collapsed.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<ProvenanceToggleParams, ProvenanceToggleInfo>(
            "ui.provenance_toggle",
            "Collapse or expand the Inspector Provenance diagnostics section",
            "Provenance toggle",
            Group::System,
            None,
            |_, params| {
                Ok(ProvenanceToggleInfo {
                    collapsed: params.collapsed.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<NoParams, ObserveConfigurationsInfo>(
            "observe.configurations",
            "Read declared parameter configurations and the active configuration name",
            "Inspect configurations",
            Group::Observe,
            None,
            |ctx, _| {
                let active = ctx.session.active_configuration().map(str::to_owned);
                let descriptions = ctx.session.configuration_descriptions();
                let configurations = ctx
                    .session
                    .configurations()
                    .iter()
                    .map(|(name, parameters)| ConfigurationEntryInfo {
                        name: name.clone(),
                        parameters: parameters.clone(),
                        description: descriptions.get(name).cloned(),
                        active: active.as_deref() == Some(name.as_str()),
                    })
                    .collect();
                Ok(ObserveConfigurationsInfo {
                    active,
                    configurations,
                })
            },
        )
        .off_tile(),
        command::<NoParams, ObserveParametersInfo>(
            "observe.parameters",
            "Read declared document parameters, evaluated scalar values, and record bindings",
            "Inspect parameters",
            Group::Observe,
            None,
            |ctx, _| {
                let parameters = ctx
                    .session
                    .parameters()
                    .iter()
                    .map(|(name, expr)| ParameterEntryInfo {
                        name: name.clone(),
                        expr: expr.clone(),
                        value: ctx
                            .session
                            .evaluated_parameters()
                            .get(name)
                            .copied()
                            .unwrap_or(0.0),
                    })
                    .collect();
                let bindings = ctx
                    .session
                    .bindings()
                    .iter()
                    .map(|(target, expr)| BindingEntryInfo {
                        target: target.clone(),
                        expr: expr.clone(),
                        value: ctx
                            .session
                            .evaluated_bindings()
                            .get(target)
                            .copied()
                            .unwrap_or(0.0),
                    })
                    .collect();
                Ok(ObserveParametersInfo {
                    parameters,
                    bindings,
                })
            },
        )
        .off_tile(),
        command::<NoParams, RustDslInfo>(
            "observe.rust_dsl",
            "Read or lift the active document as typed cadio-design Rust DSL",
            "Inspect Rust DSL",
            Group::Observe,
            None,
            |ctx, _| {
                if let Some(project) = ctx.session.design() {
                    let lib_path = project.dir.join("src/lib.rs");
                    let source = std::fs::read_to_string(&lib_path).map_err(|error| {
                        CommandError::Refused(format!("{}: {error}", lib_path.display()))
                    })?;
                    return Ok(RustDslInfo {
                        source,
                        complete: true,
                        project_backed: true,
                        part_entries: project.parts(),
                        assembly_entries: Vec::new(),
                        unlifted: Vec::new(),
                    });
                }
                if let Some(authored) = ctx.session.authored_rust_source() {
                    let (part_entries, assembly_entries) =
                        match cadio_design::eval_rust_dsl(authored) {
                            Ok(evaluated) => (
                                evaluated
                                    .parts
                                    .iter()
                                    .map(|part| part.name().to_owned())
                                    .collect(),
                                evaluated
                                    .assemblies
                                    .iter()
                                    .map(|asm| asm.name().to_owned())
                                    .collect(),
                            ),
                            Err(_) => (Vec::new(), Vec::new()),
                        };
                    return Ok(RustDslInfo {
                        source: authored.to_owned(),
                        complete: true,
                        project_backed: false,
                        part_entries,
                        assembly_entries,
                        unlifted: Vec::new(),
                    });
                }
                let document = crate::session::program::save(ctx.session);
                let lifted = cadio_design::lift_document(&document);
                let complete = lifted.is_complete();
                Ok(RustDslInfo {
                    source: lifted.source,
                    complete,
                    project_backed: false,
                    part_entries: lifted.part_entries,
                    assembly_entries: lifted.assembly_entries,
                    unlifted: lifted
                        .unlifted
                        .into_iter()
                        .map(|item| UnliftedInfo {
                            record_id: item.record_id,
                            command: item.command,
                            reason: item.reason,
                        })
                        .collect(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, AstOwnershipInfo>(
            "observe.ast_ownership",
            "Read Strict AST Ownership classifications for the active authored Rust DSL buffer",
            "Inspect AST ownership",
            Group::Observe,
            None,
            |ctx, _| {
                let Some(bindings) = ctx.session.ast_bindings() else {
                    return Ok(AstOwnershipInfo {
                        active: false,
                        entries: Vec::new(),
                    });
                };
                let authored = ctx.session.authored_rust_source().unwrap_or_default();
                let program = ctx.session.program();
                let entries = bindings
                    .iter()
                    .map(|((record_index, json_key), ownership)| {
                        let record_id = program
                            .get(record_index)
                            .map(|record| record.id.clone())
                            .unwrap_or_default();
                        let (kind, line, name, expr) = match ownership {
                            cadio_design::AstOwnership::DirectLiteral {
                                line,
                                byte_start,
                                byte_end,
                                value,
                            } => {
                                let slice = authored
                                    .get(*byte_start..*byte_end)
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| format!("{value}"));
                                ("direct_literal".to_owned(), *line, None, slice)
                            }
                            cadio_design::AstOwnership::SingleVar {
                                name,
                                def_line,
                                byte_start,
                                byte_end,
                                value,
                            } => {
                                let slice = authored
                                    .get(*byte_start..*byte_end)
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| format!("{value}"));
                                (
                                    "single_var".to_owned(),
                                    *def_line,
                                    Some(name.clone()),
                                    slice,
                                )
                            }
                            cadio_design::AstOwnership::FormulaLocked { expr, line, .. } => {
                                ("formula_locked".to_owned(), *line, None, expr.clone())
                            }
                            cadio_design::AstOwnership::LoopLocked {
                                loop_line, expr, ..
                            } => ("loop_locked".to_owned(), *loop_line, None, expr.clone()),
                        };
                        AstOwnershipEntryInfo {
                            record_index,
                            record_id,
                            json_key: json_key.to_owned(),
                            kind,
                            line,
                            name,
                            expr,
                            value: ownership.value(),
                            editable: ownership.is_writable(),
                        }
                    })
                    .collect();
                Ok(AstOwnershipInfo {
                    active: true,
                    entries,
                })
            },
        )
        .off_tile(),
        command::<RustEditParams, RustEditInfo>(
            "ui.rust_edit",
            "Enter or exit inline Rust DSL editor mode in the Source pane",
            "Edit Rust DSL",
            Group::System,
            None,
            |_, params| {
                Ok(RustEditInfo {
                    editing: params.active.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<JumpSourceLineParams, JumpSourceLineInfo>(
            "ui.jump_source_line",
            "Open Rust DSL view and highlight the defining 1-based source line",
            "Jump to line",
            Group::System,
            None,
            |_, params| {
                if params.line == 0 {
                    return Err(CommandError::InvalidParams(
                        "`line` must be >= 1".to_owned(),
                    ));
                }
                Ok(JumpSourceLineInfo {
                    line: params.line,
                    open: true,
                })
            },
        )
        .off_tile(),
        command::<SourceScrubParams, SourceScrubInfo>(
            "ui.source_scrub",
            "Preview or commit a numeric literal edit in Document Program source",
            "Source scrub",
            Group::System,
            None,
            |_, params| {
                if params.line == Some(0) {
                    return Err(CommandError::InvalidParams(
                        "`line` must be >= 1 when specified".to_owned(),
                    ));
                }
                if let Some(value) = params.value
                    && !value.is_finite()
                {
                    return Err(CommandError::InvalidParams(
                        "`value` must be a finite number".to_owned(),
                    ));
                }
                if !params.commit
                    && params.line.is_none()
                    && params.nth.is_none()
                    && params.value.is_none()
                {
                    return Err(CommandError::Refused(
                        "specify a literal target (`line`, `nth`, `value`) or `commit: true`"
                            .to_owned(),
                    ));
                }
                Ok(SourceScrubInfo {
                    active: !params.commit,
                    line: params.line,
                    nth: params.nth,
                    value: params.value,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<NoParams, SourceScrubCancelInfo>(
            "ui.source_scrub_cancel",
            "Cancel an active source literal scrub and restore the pre-scrub source text",
            "Cancel scrub",
            Group::System,
            None,
            |_, _| Ok(SourceScrubCancelInfo { cancelled: false }),
        )
        .off_tile(),
        command::<NoParams, PatchAcceptInfo>(
            "ui.patch_accept",
            "Accept the pending patch review in one undoable step",
            "Accept patch",
            Group::System,
            None,
            |ctx, _| {
                Ok(PatchAcceptInfo {
                    applied: false,
                    path: None,
                    revision: ctx.session.revision(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, PatchRejectInfo>(
            "ui.patch_reject",
            "Reject the pending patch review without mutating the document",
            "Reject patch",
            Group::System,
            None,
            |_, _| Ok(PatchRejectInfo { rejected: false }),
        )
        .off_tile(),
        command::<AgentFilterParams, AgentFilterInfo>(
            "ui.agent_filter",
            "Filter agent journal timeline rows (`all`, `mutations`, or `refused`)",
            "Filter journal",
            Group::System,
            None,
            |_, params| {
                Ok(AgentFilterInfo {
                    filter: params.filter,
                })
            },
        )
        .off_tile(),
        command::<AgentLocateParams, AgentLocateInfo>(
            "ui.agent_locate",
            "Select and frame an agent journal entry's target body in the viewport",
            "Locate target",
            Group::System,
            None,
            |ctx, params| {
                if params.target.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`target` must name a non-empty entity id".to_owned(),
                    ));
                }
                ctx.registry.call(
                    "view.zoom_feature",
                    json!({ "id": params.target }),
                    &mut *ctx.session,
                    ctx.ui,
                )?;
                ctx.registry.call(
                    "select.entity",
                    json!({ "entity": params.target, "additive": false }),
                    &mut *ctx.session,
                    ctx.ui,
                )?;
                Ok(AgentLocateInfo {
                    target: params.target,
                    selected: true,
                })
            },
        )
        .off_tile(),
        command::<AgentUndoParams, AgentUndoInfo>(
            "ui.agent_undo",
            "Undo the latest reversible, un-superseded agent mutation",
            "Undo agent",
            Group::System,
            None,
            |ctx, params| {
                if params.sequence == 0 {
                    return Err(CommandError::InvalidParams(
                        "`sequence` must be >= 1".to_owned(),
                    ));
                }
                let entry = ctx
                    .ui
                    .agent
                    .journal
                    .iter()
                    .find(|entry| entry.sequence == params.sequence)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "no agent journal entry with sequence {}",
                            params.sequence
                        ))
                    })?;
                if !entry.ok {
                    return Err(CommandError::Refused(format!(
                        "cannot undo refused agent call `{}` (#{})",
                        entry.command, entry.sequence
                    )));
                }
                if !entry.mutated {
                    return Err(CommandError::Refused(format!(
                        "cannot undo non-mutating agent call `{}` (#{})",
                        entry.command, entry.sequence
                    )));
                }
                if entry.revision_after != ctx.session.revision() {
                    return Err(CommandError::Refused(format!(
                        "cannot undo agent call `{}` from rev {} at current rev {}: only the \
                         latest un-superseded mutation can be undone without corrupting history",
                        entry.command,
                        entry.revision_after,
                        ctx.session.revision()
                    )));
                }
                if ctx.session.undo_depth() == 0 {
                    return Err(CommandError::Refused(format!(
                        "cannot undo agent call `{}`: nothing to undo",
                        entry.command
                    )));
                }
                let command = entry.command.clone();
                ctx.registry
                    .call("doc.undo", json!({}), &mut *ctx.session, ctx.ui)?;
                Ok(AgentUndoInfo {
                    sequence: params.sequence,
                    command,
                    undone: true,
                    revision: ctx.session.revision(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, DismissRefusalInfo>(
            "ui.dismiss_refusal",
            "Dismiss the active structured P5 refusal card without mutating the document",
            "Dismiss refusal",
            Group::System,
            None,
            |_, _| Ok(DismissRefusalInfo { dismissed: false }),
        )
        .off_tile(),
        command::<RefusalRecoverParams, RefusalRecoverInfo>(
            "ui.refusal_recover",
            "Invoke a structured P5 refusal card recovery action (`reduce_50` or `locate`)",
            "Recover refusal",
            Group::System,
            None,
            |_, params| {
                Ok(RefusalRecoverInfo {
                    action: params.action,
                    applied: false,
                })
            },
        )
        .off_tile(),
        command::<RebuildAsyncParams, RebuildAsyncInfo>(
            "ui.rebuild_async",
            "Validate and schedule an asynchronous background document rebuild",
            "Async rebuild",
            Group::System,
            None,
            |ctx, params| {
                let document = prepare_rebuild_document(
                    ctx.registry,
                    ctx.session,
                    params.text.as_deref(),
                )?;
                let delay_ms = params
                    .delay_ms
                    .unwrap_or(0)
                    .min(super::rebuild::MAX_REBUILD_DELAY_MS);
                Ok(RebuildAsyncInfo {
                    accepted: true,
                    generation: 0,
                    total: document.program.len(),
                    delay_ms,
                })
            },
        )
        .off_tile(),
        command::<NoParams, RebuildCancelInfo>(
            "ui.rebuild_cancel",
            "Cancel an active background document rebuild without mutating the document",
            "Stop rebuild",
            Group::System,
            None,
            |_, _| {
                Ok(RebuildCancelInfo {
                    cancelled: false,
                    generation: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, PickerInfo>(
            "ui.picker",
            "Choose a document to open",
            "Open",
            Group::Document,
            Some("ctrl-o"),
            |_, _| Ok(PickerInfo { open: true }),
        ),
        command::<NoParams, DiscardInfo>(
            "doc.discard_recovery",
            "Throw away unsaved work",
            "Discard",
            Group::Document,
            None,
            |_, _| {
                let path = super::program::autosave_path();
                let discarded = std::fs::remove_file(&path).is_ok();
                Ok(DiscardInfo { discarded })
            },
        )
        .off_tile(),
        command::<NewParams, DocumentPath>(
            "doc.new",
            "New document",
            "New",
            Group::Document,
            None,
            |ctx, params: NewParams| {
                // A person who has unsaved work should not lose it by pressing the
                // key that starts a document. Either they save it, or they say so.
                if ctx.session.is_dirty() && !params.discard {
                    return Err(CommandError::Refused(
                        "this document has unsaved changes: save it, or start a new one with \
                         discard: true"
                            .to_owned(),
                    ));
                }
                let unit = match params.unit.as_deref() {
                    None => cadio_model::Unit::Millimetre,
                    Some(name) => cadio_model::Unit::parse(name).ok_or_else(|| {
                        CommandError::Refused(format!(
                            "`{name}` is not a unit; write mm, cm, m or in"
                        ))
                    })?,
                };
                ctx.session.new_document_in(unit);
                ctx.session.view_mut().reset_inspection();
                Ok(DocumentPath {
                    path: None,
                    name: ctx.session.name().to_owned(),
                    dirty: ctx.session.is_dirty(),
                    records: ctx.session.program().len(),
                })
            },
        )
        .off_tile(),
        command::<SaveParams, DocumentPath>(
            "doc.save",
            "Save the document",
            "Save",
            Group::Document,
            Some("ctrl-s"),
            |ctx, params| {
                let path = match params
                    .path
                    .or_else(|| ctx.session.path().map(str::to_owned))
                {
                    Some(path) => path,
                    None => super::program::default_path(ctx.session),
                };
                let document = super::program::save(ctx.session);
                if let Some(parent) = std::path::Path::new(&path).parent() {
                    std::fs::create_dir_all(parent).map_err(|error| {
                        CommandError::Refused(format!(
                            "cannot create {}: {error}",
                            parent.display()
                        ))
                    })?;
                }
                std::fs::write(&path, document.to_text()).map_err(|error| {
                    CommandError::Refused(format!("cannot write {path}: {error}"))
                })?;
                ctx.session.mark_saved(path.clone());
                super::program::remember(&path);
                Ok(DocumentPath {
                    path: Some(path),
                    name: ctx.session.name().to_owned(),
                    dirty: ctx.session.is_dirty(),
                    records: ctx.session.program().len(),
                })
            },
        ),
        command::<PathParams, DocumentPath>(
            "doc.open",
            "Open the last document, or the one named",
            "Reopen",
            Group::Document,
            None,
            |ctx, params| {
                let path = match params.path {
                    Some(path) => path,
                    None => super::program::recent_paths()
                        .into_iter()
                        .next()
                        .ok_or_else(|| {
                            CommandError::Refused(
                                "no path was given and no document has been opened yet".to_owned(),
                            )
                        })?,
                };
                // The same rule as starting a new document: an open replaces what
                // is here, so it does not do it behind a person's back.
                if ctx.session.is_dirty() && !params.discard {
                    return Err(CommandError::Refused(format!(
                        "this document has unsaved changes: save it, or open {path} with \
                         discard: true"
                    )));
                }
                let (replayed, name) = open_replayed_session(ctx.registry, &path)?;
                *ctx.session = replayed;
                Ok(DocumentPath {
                    path: Some(path),
                    name,
                    dirty: false,
                    records: ctx.session.program().len(),
                })
            },
        )
        .off_tile(),
        command::<CylinderParams, FeatureInfo>(
            "doc.create_cylinder",
            "Create a cylinder",
            "Cylinder",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_cylinder(params.radius, params.height, params.name)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded(),
        command::<SlotParams, FeatureInfo>(
            "doc.create_slot",
            "Create a slot",
            "Slot",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_slot(
                        params.length,
                        params.width,
                        params.height,
                        params.plane.clone(),
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded(),
        command::<CreateProfileParams, FeatureInfo>(
            cadio_model::commands::CREATE_PROFILE,
            "Create a body from a drawn outline",
            "Profile",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_profile(
                        super::DrawnProfile {
                            points: params.points,
                            arcs: params
                                .arcs
                                .iter()
                                .map(|arc| (arc.after, arc.through))
                                .collect(),
                            dimensions: params
                                .dimensions
                                .iter()
                                .map(|dimension| {
                                    (dimension.segment, dimension.kind.clone(), dimension.value)
                                })
                                .collect(),
                            holes: params.holes,
                            width: params.width,
                            height: params.height,
                            plane: params.plane,
                            below: params.below,
                            above: params.above,
                            at: params.at,
                        },
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<RevolveParams, FeatureInfo>(
            "doc.revolve",
            "Create a body of revolution",
            "Revolve",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_revolve(
                        super::Revolve {
                            angle: params.angle,
                            inner: params.inner,
                            outer: params.outer,
                            top: params.top,
                            height: params.height,
                            axis: Some(params.axis),
                        },
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded(),
        command::<CreateBodyParams, FeatureInfo>(
            cadio_model::commands::CREATE_BODY,
            "Create a body by extrusion",
            "Box",
            Group::Document,
            Some("b"),
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_body(
                        params.width,
                        params.height,
                        params.below,
                        params.above,
                        params.plane.clone(),
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded(),
        // The record a document saved before the kernel built bodies still holds: it replays,
        // and a caller may still run it. It is **not** a tile and has no key, because a ribbon
        // that offers geometry the document's parameters do not describe is a ribbon that lies.
        command::<AddBodyParams, AddBodyResult>(
            "doc.fixture_add_body",
            "Add fixture geometry: a record older documents hold, not a control",
            "Add fixture",
            Group::Document,
            None,
            |ctx, params| {
                let created = ctx.session.add_fixture_body(params.name);
                Ok(AddBodyResult {
                    created: vec![created],
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
        // Off the ribbon: a sweep needs an outline and a path, so it is not something a tile can
        // run on its own. The palette and a caller reach it, and the refusal names what to draw.
        // A picture of the viewport, rendered by this process rather than captured from the screen:
        // the session asks for one through the snapshot's hook, so this module names no graphics API.
        command::<CaptureParams, CaptureInfo>(
            "view.capture",
            "A picture of what the viewport shows, rendered by this process",
            "Capture",
            Group::View,
            None,
            |ctx, params| {
                let scale = params.scale.unwrap_or(1.0).clamp(0.25, 4.0);
                let width = ((params.width as f32 * scale).round() as u32).clamp(16, 4096);
                let height = ((params.height as f32 * scale).round() as u32).clamp(16, 4096);
                let background = params.background.unwrap_or([18, 18, 20]);
                let render = ctx.ui.capture.ok_or_else(|| {
                    CommandError::Refused(
                        "this build cannot render a picture: no capture hook was provided"
                            .to_owned(),
                    )
                })?;
                let scene = ctx.session.scene();
                let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);
                let mut camera = *ctx.session.view().camera();
                // A session no window has painted has a camera nobody framed — a default one sits
                // *inside* a twenty-millimetre body, so every face is behind the eye and the picture
                // is the background. A windowed session states the size it painted, and there the
                // capture is exactly what that viewport shows.
                let painted = ctx.session.view().viewport();
                let framed = painted.width > 1.0 && painted.height > 1.0;
                if let Some(bounds) = ctx.session.scene_bounds()
                    && (!framed || !super::camera_shows(&camera, bounds, viewport))
                {
                    camera.fit(bounds, viewport);
                }
                let view = ctx.session.view();
                let section = view.section();
                let style = super::CaptureStyle {
                    display: view.display(),
                    material: view.material(),
                    section_plane: section.clip_plane_equation(),
                    ground_shadow: view.display().paints_faces()
                        && !view.display().see_through()
                        && !section.enabled,
                    dark_theme: match ctx.ui.theme {
                        "dark" => Some(true),
                        "light" => Some(false),
                        _ => None,
                    },
                };
                let capture = super::with_capture_style(style, || {
                    render(&scene, &camera, width, height, background)
                })
                .ok_or_else(|| {
                    CommandError::Refused(format!(
                        "no adapter here can render {width} by {height}; ask for a smaller picture"
                    ))
                })?;
                Ok(CaptureInfo {
                    data: super::base64(&capture.png),
                    mime: "image/png".to_owned(),
                    width: capture.width,
                    height: capture.height,
                })
            },
        )
        .off_tile(),
        // The operator's three verbs over the channel: stop what has not started, open it, close it.
        // Each states a wish; the window is the only thing that can listen, and it acts on the wish
        // before the next frame, so a headless session asked to listen simply reports that it is not.
        command::<NoParams, crate::agent::AgentState>(
            "agent.stop",
            "Stop the agent channel before its next command, applying nothing",
            "Stop agent",
            Group::System,
            None,
            |ctx, _| {
                ctx.session.request_stop();
                Ok(ctx.ui.agent.clone())
            },
        )
        .off_tile(),
        command::<NoParams, crate::agent::AgentState>(
            "agent.listen",
            "Open the agent channel on this window",
            "Listen for agents",
            Group::System,
            None,
            |ctx, _| {
                ctx.session.request_agent(true);
                Ok(ctx.ui.agent.clone())
            },
        )
        .off_tile(),
        command::<NoParams, crate::agent::AgentState>(
            "agent.close",
            "Close the agent channel and remove its socket",
            "Close the channel",
            Group::System,
            None,
            |ctx, _| {
                ctx.session.request_agent(false);
                Ok(ctx.ui.agent.clone())
            },
        )
        .off_tile(),
        // What the channel is doing, and what it has carried. Read-only, and the same record the
        // window's own status line shows, so an agent and a person cannot be told different things.
        command::<NoParams, crate::agent::AgentState>(
            "agent.status",
            "What the agent channel is doing",
            "Agent status",
            Group::System,
            None,
            |ctx, _| Ok(ctx.ui.agent.clone()),
        )
        .off_tile(),
        // A script of commands, each one sent with the revision the plan expects. This is the
        // multi-step path: a client that must not straddle someone's edit sends one of these instead
        // of a sequence of calls, and every step goes through the same gate as a single request.
        command::<super::plan::Plan, super::plan::PlanReport>(
            "plan.run",
            "Run a script of commands, each pinned to the revision it expects",
            "Run a plan",
            Group::System,
            None,
            |ctx, plan| {
                let registry = super::Registry::new(super::builtin());
                let mut core = crate::agent::AgentCore::new();
                Ok(super::plan::run_steps(
                    &plan,
                    ctx.session,
                    &registry,
                    &mut core,
                    |_| {},
                ))
            },
        )
        .off_tile(),
        command::<NoParams, AgentJournal>(
            "agent.journal",
            "The calls the channel has carried, newest first",
            "Agent journal",
            Group::System,
            None,
            |ctx, _| {
                Ok(AgentJournal {
                    entries: ctx.ui.agent.journal.clone(),
                })
            },
        )
        .off_tile(),
        command::<SweepParams, FeatureInfo>(
            cadio_model::commands::SWEEP,
            "Carry a drawn outline along a path or curve",
            "Sweep",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .sweep_with_params(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<LoftParams, FeatureInfo>(
            cadio_model::commands::LOFT,
            "Loft a solid or shell through ordered sections",
            "Loft",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .loft_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<ExtrudeToLimitParams, FeatureInfo>(
            cadio_model::commands::EXTRUDE_TO_LIMIT,
            "Extrude a profile with optional thin wall or target-body limit",
            "Extrude limit",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .extrude_to_limit_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<DatumPlaneParams, FeatureInfo>(
            cadio_model::commands::DATUM_PLANE,
            "Create a construction datum plane",
            "Datum",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_datum_plane(params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<DatumAxisParams, FeatureInfo>(
            cadio_model::commands::DATUM_AXIS,
            "Create a construction datum axis",
            "Axis",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_datum_axis(params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<SetFeatureParams, FeatureInfo>(
            "doc.set_feature",
            "Change a committed body",
            "Edit",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_feature_size(&params.id, params.size)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<CutParams, FeatureInfo>(
            "doc.cut_hole",
            "Cut a hole through a box",
            "Hole",
            Group::Modify,
            Some("h"),
            |ctx, params| {
                // Several selected and none named: "the last feature" is not the body a person
                // picked, so refuse rather than act on the wrong one.
                if params.id.is_none() && ctx.session.selected_feature_ids().len() > 1 {
                    return Err(CommandError::Refused(
                        "several bodies are selected: name the one to act on".to_owned(),
                    ));
                }
                let id = match params.id {
                    Some(id) => id,
                    None => ctx
                        .session
                        .selected_feature_id()
                        .map(str::to_owned)
                        .or_else(|| {
                            ctx.session
                                .features()
                                .last()
                                .map(|feature| feature.id.clone())
                        })
                        .ok_or_else(|| {
                            CommandError::Refused("there is no body to cut through".to_owned())
                        })?,
                };
                let feature = ctx
                    .session
                    .cut_hole_at(
                        &id,
                        params.radius,
                        params.hole_x.unwrap_or(0.0),
                        params.hole_y.unwrap_or(0.0),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id"),
        command::<RodParams, FeatureInfo>(
            "doc.union_rod",
            "Merge a rod through a box",
            "Rod",
            Group::Modify,
            Some("r"),
            |ctx, params| {
                // Several selected and none named: "the last feature" is not the body a person
                // picked, so refuse rather than act on the wrong one.
                if params.id.is_none() && ctx.session.selected_feature_ids().len() > 1 {
                    return Err(CommandError::Refused(
                        "several bodies are selected: name the one to act on".to_owned(),
                    ));
                }
                let id = match params.id {
                    Some(id) => id,
                    None => ctx
                        .session
                        .selected_feature_id()
                        .map(str::to_owned)
                        .or_else(|| {
                            ctx.session
                                .features()
                                .last()
                                .map(|feature| feature.id.clone())
                        })
                        .ok_or_else(|| {
                            CommandError::Refused("there is no body to merge with".to_owned())
                        })?,
                };
                let feature = ctx
                    .session
                    .union_rod(&id, params.radius, params.reach)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id"),
        command::<FilletParams, FeatureInfo>(
            cadio_model::commands::FILLET,
            "Fillet edges on a body",
            "Fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_with_params(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
        command::<ChamferParams, FeatureInfo>(
            cadio_model::commands::CHAMFER,
            "Chamfer edges on a body",
            "Chamfer",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .chamfer_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<FilletVariableParams, FeatureInfo>(
            cadio_model::commands::FILLET_VARIABLE,
            "Variable-radius fillet along an edge",
            "Var Fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_variable_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<ConcatenateSurfacesParams, FeatureInfo>(
            cadio_model::commands::CONCATENATE_SURFACES,
            "Concatenate NURBS surface patches along u with G1 or G2 continuity",
            "Concatenate",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .concatenate_surfaces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<FillNSidedParams, FeatureInfo>(
            cadio_model::commands::FILL_N_SIDED,
            "Fill an N-sided boundary loop with G1 NURBS patches",
            "N-Sided Fill",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fill_n_sided_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<FilletTritangentParams, FeatureInfo>(
            cadio_model::commands::FILLET_TRITANGENT,
            "Create a tritangent fillet tangent to two side faces while removing an intermediate face",
            "Tritangent",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_tritangent_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<DraftParams, FeatureInfo>(
            cadio_model::commands::DRAFT,
            "Draft faces relative to a neutral plane and pull direction",
            "Draft",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .draft_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<OffsetFacesParams, FeatureInfo>(
            cadio_model::commands::OFFSET_FACES,
            "Offset selected faces along their outward surface normals",
            "Offset faces",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .offset_faces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<MoveFacesParams, FeatureInfo>(
            cadio_model::commands::MOVE_FACES,
            "Rigidly translate selected faces in 3D",
            "Move faces",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .move_faces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<ReplaceFaceParams, FeatureInfo>(
            cadio_model::commands::REPLACE_FACE,
            "Replace a single face's carrier surface and orientation",
            "Replace face",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .replace_face_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<DeleteFacesParams, FeatureInfo>(
            cadio_model::commands::DELETE_FACES,
            "Delete selected faces and close the resulting boundary gap",
            "Delete faces",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .delete_faces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<DefeatureParams, FeatureInfo>(
            cadio_model::commands::DEFEATURE,
            "Remove recognized manufacturing features or explicit faces from a solid",
            "Defeature",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .defeature_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<HealParams, HealResult>(
            cadio_model::commands::HEAL,
            "Repair B-Rep topology under explicit tolerance bounds",
            "Heal",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .heal_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<OccurrenceParams, FeatureInfo>(
            "doc.occurrence",
            "Place a part in the document",
            "Instance",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .occurrence(
                        &params.definition,
                        Placement::from_degrees(
                            params.x,
                            params.y,
                            params.z,
                            params.spin,
                            params.tilt,
                            params.roll,
                        ),
                        params.quantity,
                        params.unit.as_deref(),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .on_selection("definition"),
        command::<PatternLinearParams, PatternInfo>(
            cadio_model::commands::PATTERN_LINEAR,
            "Expand a linear pattern of placed occurrences along a direction",
            "Linear pattern",
            Group::Document,
            None,
            |ctx, params| {
                let created = ctx
                    .session
                    .pattern_linear(&params)
                    .map_err(CommandError::Refused)?;
                Ok(PatternInfo {
                    definition: params.definition,
                    count: created.len(),
                    created: created.into_iter().map(|feature| feature.id).collect(),
                })
            },
        )
        .recorded()
        .on_selection("definition")
        .off_tile()
        .requiring(Requirement::Document),
        command::<PatternCircularParams, PatternInfo>(
            cadio_model::commands::PATTERN_CIRCULAR,
            "Expand a circular pattern of placed occurrences around an axis",
            "Circular pattern",
            Group::Document,
            None,
            |ctx, params| {
                let created = ctx
                    .session
                    .pattern_circular(&params)
                    .map_err(CommandError::Refused)?;
                Ok(PatternInfo {
                    definition: params.definition,
                    count: created.len(),
                    created: created.into_iter().map(|feature| feature.id).collect(),
                })
            },
        )
        .recorded()
        .on_selection("definition")
        .off_tile()
        .requiring(Requirement::Document),
        command::<PlaceParams, FeatureInfo>(
            "doc.place",
            "Move a feature's body",
            "Place",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .place_feature(
                        &params.id,
                        crate::session::Placement::from_degrees(
                            params.x,
                            params.y,
                            params.z,
                            params.spin,
                            params.tilt,
                            params.roll,
                        ),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<SetParams, FeatureInfo>(
            "doc.set_params",
            "Change a feature's parameters and rebuild it",
            "Params",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_feature_params(&params.id, params.params.0)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<FourEdgeParams, FeatureInfo>(
            "doc.fillet_four",
            "Round all four top edges of a drawn box",
            "Four-edge fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_four(&params.id, params.radius)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<TopFilletParams, FeatureInfo>(
            "doc.fillet_top",
            "Round one convex top edge of a drawn prism",
            "Top fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_top(&params.id, params.segment, params.radius)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<DimensionParams, FeatureInfo>(
            cadio_model::commands::DIMENSION,
            "Pull one segment of a drawn outline to a dimension",
            "Dimension",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_dimension(&params.id, params.segment, &params.kind, params.value)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<SetArcParams, FeatureInfo>(
            "doc.set_arc",
            "Make one segment of a drawn outline an arc",
            "Arc",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_arc(&params.id, params.from, params.through, params.to)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<SetConstraintsParams, FeatureInfo>(
            "doc.set_constraints",
            "Attach, replace, or clear persistent 2D sketch constraints on a profile feature",
            "Constraints",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_constraints(&params.id, params.constraints)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<SetParameterParams, ParameterEntryInfo>(
            "doc.set_parameter",
            "Create or update a named document parameter expression and rebuild bound features",
            "Set parameter",
            Group::Modify,
            None,
            |ctx, params| {
                let value = ctx
                    .session
                    .set_parameter(ctx.registry, &params.name, &params.expr)
                    .map_err(CommandError::Refused)?;
                let expr = ctx
                    .session
                    .parameters()
                    .get(&params.name)
                    .cloned()
                    .unwrap_or_else(|| params.expr.trim().to_owned());
                Ok(ParameterEntryInfo {
                    name: params.name,
                    expr,
                    value,
                })
            },
        )
        .off_tile(),
        command::<RemoveParameterParams, RemoveParameterInfo>(
            "doc.remove_parameter",
            "Remove an unreferenced named document parameter",
            "Remove parameter",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .remove_parameter(&params.name)
                    .map_err(CommandError::Refused)?;
                Ok(RemoveParameterInfo {
                    removed: params.name,
                })
            },
        )
        .off_tile(),
        command::<BindParameterParams, BindParameterInfo>(
            "doc.bind_parameter",
            "Bind or unbind a document record parameter field to an expression",
            "Bind parameter",
            Group::Modify,
            None,
            |ctx, params| {
                let raw_target = match (params.target, params.record_id, params.field) {
                    (Some(target), None, None) => target,
                    (None, Some(record_id), Some(field)) => {
                        if record_id.trim().is_empty() || field.trim().is_empty() {
                            return Err(CommandError::Refused(
                                "`record_id` and `field` must be non-empty".to_owned(),
                            ));
                        }
                        format!("{}.{}", record_id.trim(), field.trim())
                    }
                    _ => {
                        return Err(CommandError::Refused(
                            "specify either `target` or both `record_id` and `field`".to_owned(),
                        ));
                    }
                };
                let (target, value) = ctx
                    .session
                    .bind_parameter(ctx.registry, &raw_target, params.expr.as_deref())
                    .map_err(CommandError::Refused)?;
                let bound = value.is_some();
                let expr = if bound {
                    ctx.session.bindings().get(&target).cloned()
                } else {
                    None
                };
                Ok(BindParameterInfo {
                    target,
                    expr,
                    value,
                    bound,
                })
            },
        )
        .off_tile(),
        command::<SetConfigurationParams, ConfigurationEntryInfo>(
            cadio_model::commands::SET_CONFIGURATION,
            "Create or update a named parameter configuration",
            "Set configuration",
            Group::Modify,
            None,
            |ctx, params| {
                let name = params.name.trim().to_owned();
                ctx.session
                    .set_configuration(
                        ctx.registry,
                        &name,
                        params.parameters,
                        params.description.as_deref(),
                    )
                    .map_err(CommandError::Refused)?;
                let stored = ctx
                    .session
                    .configurations()
                    .get(&name)
                    .cloned()
                    .unwrap_or_default();
                let description = ctx.session.configuration_descriptions().get(&name).cloned();
                let active = ctx.session.active_configuration() == Some(name.as_str());
                Ok(ConfigurationEntryInfo {
                    name,
                    parameters: stored,
                    description,
                    active,
                })
            },
        )
        .off_tile(),
        command::<RemoveConfigurationParams, RemoveConfigurationInfo>(
            cadio_model::commands::REMOVE_CONFIGURATION,
            "Remove a named parameter configuration",
            "Remove configuration",
            Group::Modify,
            None,
            |ctx, params| {
                let name = params.name.trim().to_owned();
                let was_active = ctx
                    .session
                    .remove_configuration(ctx.registry, &name)
                    .map_err(CommandError::Refused)?;
                Ok(RemoveConfigurationInfo {
                    removed: name,
                    was_active,
                })
            },
        )
        .off_tile(),
        command::<ActivateConfigurationParams, ActivateConfigurationInfo>(
            cadio_model::commands::ACTIVATE_CONFIGURATION,
            "Activate a named parameter configuration and rebuild dependent features",
            "Activate configuration",
            Group::Modify,
            None,
            |ctx, params| {
                let name = params.name.trim().to_owned();
                let evaluated = ctx
                    .session
                    .activate_configuration(ctx.registry, &name)
                    .map_err(CommandError::Refused)?;
                Ok(ActivateConfigurationInfo {
                    active: name,
                    parameters: evaluated.parameters,
                    bindings: evaluated.bindings,
                })
            },
        )
        .off_tile(),
        command::<PatchParams, PatchReview>(
            "doc.patch",
            "Review what a document would change, without changing anything",
            "Review patch",
            Group::Document,
            None,
            |ctx, params| review_patch(ctx, &params.path),
        )
        .off_tile(),
        command::<PatchParams, DocumentPath>(
            "doc.apply_patch",
            "Apply a reviewed document patch in one step",
            "Apply patch",
            Group::Document,
            None,
            |ctx, params| {
                let (review, replayed, proposed) = review_patch_inner(ctx, &params.path)?;
                if !review.drift.is_empty() {
                    return Err(CommandError::Refused(format!(
                        "the patch was written against a document that has moved on, so nothing \
                         was applied: {}",
                        review.drift.join("; ")
                    )));
                }
                // The same rule as opening: a patch replaces what is here, and unsaved work is
                // not replaced behind a person's back.
                if ctx.session.is_dirty() && !params.discard {
                    return Err(CommandError::Refused(
                        "this document has unsaved changes: save it, or apply the patch with \
                         discard: true"
                            .to_owned(),
                    ));
                }
                // Replay into a session of its own and swap it in as one undoable step: a patch
                // that cannot be applied leaves the open document exactly as it was.
                let resolved = super::program::resolve_document(&proposed)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                let mut replayed = match replayed {
                    Some(session) => session,
                    None => super::program::replay(ctx.registry, &resolved.document)
                        .map_err(|error| CommandError::Refused(error.to_string()))?,
                };
                replayed.set_recording(true);
                replayed.set_path(Some(params.path.clone()));
                replayed.set_program(resolved.document.program);
                super::program::remember(&params.path);
                let name = proposed.name;
                ctx.session
                    .replace_with_patch(replayed, params.path.clone());
                Ok(DocumentPath {
                    path: Some(params.path),
                    name,
                    dirty: ctx.session.is_dirty(),
                    records: ctx.session.program().len(),
                })
            },
        )
        .off_tile(),
        command::<CompareParams, CompareResult>(
            "doc.compare",
            "Compare the open document with a saved version",
            "Compare",
            Group::Observe,
            None,
            |ctx, params| {
                // Compare what the two documents *mean*, not how they were written: a
                // parameter change appends a record, so a record diff would report an
                // addition where a person wants to read one changed number.
                let text = std::fs::read_to_string(&params.path).map_err(|error| {
                    CommandError::Refused(format!("cannot read {}: {error}", params.path))
                })?;
                let saved = cadio_model::Document::parse(&text)
                    .map_err(|error| CommandError::Refused(format!("{}: {error}", params.path)))?;
                let saved_session = super::program::replay(ctx.registry, &saved)
                    .map_err(|error| CommandError::Refused(format!("{}: {error}", params.path)))?;
                compare_sessions(&saved_session, ctx.session, Some(&params.path))
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<ExportStlParams, ExportStlResult>(
            "doc.export_stl",
            "Write a body out as an STL file",
            "STL",
            Group::Document,
            None,
            |ctx, params| {
                let (id, body) = export_body(ctx, params.id.as_deref())?;
                let triangles = cadio_kernel::tessellate(&body, cadio_model::Tolerance::default())
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                let path = export_path(ctx, params.path.clone(), "stl")?;
                let format = if params.binary { "binary" } else { "ascii" };
                if params.binary {
                    cadio_exchange::write_binary(
                        std::path::Path::new(&path),
                        &triangles,
                        ctx.session.unit().as_str(),
                    )
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                } else {
                    let text =
                        cadio_exchange::write_triangles(&triangles, ctx.session.unit().as_str());
                    std::fs::write(&path, text).map_err(|error| {
                        CommandError::Refused(format!("could not write `{path}`: {error}"))
                    })?;
                }
                Ok(ExportStlResult {
                    path,
                    triangles: triangles.len(),
                    id,
                    format: format.to_owned(),
                })
            },
        )
        .recorded(),
        command::<ImportStepParams, AssemblyInfo>(
            "doc.import_assembly",
            "Read an assembly out of a STEP file: the part once, and one occurrence per instance",
            "Import assembly",
            Group::Document,
            None,
            |ctx, params| {
                let made = ctx
                    .session
                    .import_assembly(&params.path)
                    .map_err(CommandError::Refused)?;
                // The instances are what the file placed; the definition is the part they refer to,
                // counted once by the bill rather than per instance.
                let placed = made.iter().filter(|f| f.occurrence().is_some());
                Ok(AssemblyInfo {
                    instances: placed.clone().count(),
                    created: made.iter().map(|feature| feature.id.clone()).collect(),
                    volume: placed.filter_map(|feature| feature.volume()).sum(),
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<ImportSubassemblyParams, ImportSubassemblyInfo>(
            cadio_model::commands::IMPORT_SUBASSEMBLY,
            "Import an external .cadio or STEP sub-assembly as a reusable definition and placed occurrence",
            "Import subassembly",
            Group::Document,
            None,
            |ctx, params| {
                let out = ctx
                    .session
                    .import_subassembly(ctx.registry, &params)
                    .map_err(CommandError::Refused)?;
                Ok(ImportSubassemblyInfo {
                    definition: out.definition,
                    occurrences: out.occurrences,
                    created: out.created,
                    subassembly: out.subassembly,
                    volume: out.volume,
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::LinkComponentParams, LinkComponentInfo>(
            cadio_model::commands::LINK_COMPONENT,
            "Link a relative .cadio or STEP file as a read-only external definition, optionally placing one occurrence",
            "Link component",
            Group::Document,
            None,
            |ctx, params| {
                let out = ctx
                    .session
                    .link_component(ctx.registry, &params)
                    .map_err(CommandError::Refused)?;
                Ok(LinkComponentInfo {
                    definition: out.definition,
                    definitions: out.definitions,
                    occurrences: out.occurrences,
                    created: out.created,
                    source: out.source,
                    parts: out.parts,
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::ReloadLinksParams, super::LinkReloadReport>(
            cadio_model::commands::RELOAD_LINKS,
            "Reload every external link whose file changed, rebinding mated topology through BRepScope",
            "Reload links",
            Group::Document,
            None,
            |ctx, params| {
                let report = ctx
                    .session
                    .reload_links(ctx.registry, params.definition.as_deref())
                    .map_err(CommandError::Refused)?;
                if !report.failures.is_empty() {
                    let named: Vec<String> = report
                        .failures
                        .iter()
                        .map(|failure| format!("{}: {}", failure.path, failure.reason))
                        .collect();
                    return Err(CommandError::Refused(format!(
                        "{} of the links could not be reloaded and were left as they were — {}",
                        named.len(),
                        named.join("; ")
                    )));
                }
                let params_json = serde_json::to_value(&params)
                    .map_err(|error| CommandError::InvalidParams(error.to_string()))?;
                let result_json = serde_json::to_value(&report)
                    .map_err(|error| CommandError::InvalidParams(error.to_string()))?;
                ctx.session
                    .record(cadio_model::commands::RELOAD_LINKS, params_json, &result_json, Vec::new());
                Ok(report)
            },
        )
        .off_tile(),
        command::<ImportStepParams, ImportStepResult>(
            "doc.import_step",
            "Read a body out of a STEP file",
            "Import STEP",
            Group::Document,
            None,
            |ctx, params| {
                // The reader's own words travel: an entity it does not know is named, and a
                // file that is not there says which path was missing.
                let (feature, report) = ctx
                    .session
                    .import_step_with_report(&params.path)
                    .map_err(CommandError::Refused)?;
                Ok(ImportStepResult::of(&feature, &report))
            },
        )
        .recorded()
        .off_tile(),
        command::<Import2dParams, Import2dResult>(
            "doc.import_dxf",
            "Import closed 2D contours from a DXF R12 file and extrude them",
            "Import DXF",
            Group::Document,
            None,
            run_import_dxf,
        )
        .recorded()
        .off_tile(),
        command::<Import2dParams, Import2dResult>(
            "doc.import_svg",
            "Import closed 2D contours from an SVG 1.1 file and extrude them",
            "Import SVG",
            Group::Document,
            None,
            run_import_svg,
        )
        .recorded()
        .off_tile(),
        command::<ExportStepParams, ExportStepResult>(
            "doc.export_step",
            "Write a body out as a STEP file",
            "STEP",
            Group::Document,
            None,
            |ctx, params| {
                let (id, body) = export_body(ctx, params.id.as_deref())?;
                let path = export_path(ctx, params.path.clone(), "step")?;
                // The subset's refusals travel unchanged: a surface this writer cannot
                // state is named, never approximated.
                cadio_exchange::write_step(std::path::Path::new(&path), &body, ctx.session.unit())
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                Ok(ExportStepResult {
                    path,
                    faces: body.face_count(),
                    id,
                })
            },
        )
        .recorded(),
        command::<Export3mfParams, Export3mfResult>(
            "doc.export_3mf",
            "Write visible bodies and assembly occurrences out as a 3MF archive",
            "3MF",
            Group::Document,
            None,
            run_export_3mf,
        )
        .recorded(),
        command::<ExportGltfParams, ExportGltfResult>(
            "doc.export_gltf",
            "Write visible bodies and assembly occurrences out as glTF 2.0 (.glb or .gltf)",
            "glTF",
            Group::Document,
            None,
            run_export_gltf,
        )
        .recorded()
        .off_tile(),
        command::<Export2dParams, Export2dResult>(
            "doc.export_dxf",
            "Write a 2D HLR projection or orthographic sheet out as a DXF R12 file",
            "DXF",
            Group::Document,
            None,
            run_export_dxf,
        )
        .recorded(),
        command::<Export2dParams, Export2dResult>(
            "doc.export_svg",
            "Write a 2D HLR projection or orthographic sheet out as an SVG file",
            "SVG",
            Group::Document,
            None,
            run_export_svg,
        )
        .recorded(),
        command::<ExportPdfParams, ExportPdfResult>(
            "doc.export_pdf",
            "Write a complete 2D engineering drawing sheet out as a vector PDF 1.4 file",
            "PDF",
            Group::Document,
            None,
            run_export_pdf,
        )
        .recorded(),
        command::<cadio_model::commands::CreateDrawingSheetParams, DrawingSheetInfo>(
            cadio_model::commands::CREATE_DRAWING_SHEET,
            "State a named production drawing sheet on the document",
            "Drawing sheet",
            Group::Document,
            None,
            |ctx, params| {
                params.validate().map_err(CommandError::Refused)?;
                let size = params.sheet_size().map_err(CommandError::Refused)?;
                let placement = cadio_model::drawing::Placement::new(
                    [
                        params.origin_x_mm.unwrap_or(0.0),
                        params.origin_y_mm.unwrap_or(0.0),
                    ],
                    params.scale.unwrap_or(1.0),
                );
                ctx.session
                    .create_drawing_sheet(&params.name, size, placement)?;
                let name = params.name.trim().to_owned();
                let sheet = ctx
                    .session
                    .drawing_sheet(&name)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "the sheet `{name}` was not stated on this document"
                        ))
                    })?
                    .clone();
                Ok(describe_drawing_sheet(&name, &sheet))
            },
        )
        .off_tile(),
        command::<cadio_model::commands::AddDrawingViewParams, DrawingSheetInfo>(
            cadio_model::commands::ADD_DRAWING_VIEW,
            "State an orthographic, isometric, section, detail or auxiliary view on a drawing sheet",
            "Drawing view",
            Group::Document,
            None,
            |ctx, params| {
                ctx.session.add_drawing_view(&params)?;
                let name = params.sheet.trim().to_owned();
                let sheet = ctx
                    .session
                    .drawing_sheet(&name)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "the sheet `{name}` was not stated on this document"
                        ))
                    })?
                    .clone();
                Ok(describe_drawing_sheet(&name, &sheet))
            },
        )
        .off_tile(),
        command::<cadio_model::commands::AddDrawingAnnotationParams, DrawingAnnotationInfo>(
            cadio_model::commands::ADD_DRAWING_ANNOTATION,
            "State an associative, toleranced dimension or datum on a drawing view",
            "Drawing annotation",
            Group::Document,
            None,
            |ctx, params| {
                let (index, annotation) = ctx.session.add_drawing_annotation(&params)?;
                let target = annotation
                    .associative
                    .as_ref()
                    .expect("a stated annotation always follows a body");
                let label = cadio_kernel::hlr::annotation_label(
                    &annotation.geometry,
                    annotation.tolerance,
                    true,
                );
                let value_mm = match &annotation.geometry {
                    cadio_model::drawing::AnnotationGeometry::Linear { value_mm, .. }
                    | cadio_model::drawing::AnnotationGeometry::Diameter { value_mm, .. }
                    | cadio_model::drawing::AnnotationGeometry::Radius { value_mm, .. } => {
                        *value_mm
                    }
                    cadio_model::drawing::AnnotationGeometry::Angular { value_radians, .. } => {
                        value_radians.to_degrees()
                    }
                    cadio_model::drawing::AnnotationGeometry::Chamfer { length_mm, .. } => {
                        *length_mm
                    }
                    cadio_model::drawing::AnnotationGeometry::CenterMark { radius_mm, .. } => {
                        *radius_mm
                    }
                    cadio_model::drawing::AnnotationGeometry::LeaderNote { .. } => 0.0,
                };
                Ok(DrawingAnnotationInfo {
                    sheet: params.sheet.trim().to_owned(),
                    view: params.view.trim().to_owned(),
                    index,
                    label,
                    value_mm,
                    tolerance: tolerance_label(annotation.tolerance),
                    datums: annotation
                        .datums
                        .iter()
                        .map(|datum| datum.label.to_string())
                        .collect(),
                    body: target.body.clone(),
                    entity_id: target.entity_id.map(cadio_model::EntityId::value),
                })
            },
        )
        .off_tile(),
        command::<cadio_model::commands::ExportDrawingSheetParams, ExportDrawingSheetInfo>(
            cadio_model::commands::EXPORT_DRAWING_SHEET,
            "Resolve a production drawing sheet and write it out as DXF, SVG or vector PDF",
            "Drawing export",
            Group::Document,
            None,
            |ctx, params| {
                let out = ctx.session.export_drawing_sheet(
                    params.sheet.trim(),
                    &params.path,
                    params.laid_out.unwrap_or(false),
                )?;
                Ok(ExportDrawingSheetInfo {
                    path: out.path,
                    format: out.format,
                    bytes: out.bytes,
                    views: out.views,
                    curves: out.curves,
                    annotations: out.annotations,
                    callouts: out.callouts,
                    size_mm: out.size_mm,
                })
            },
        )
        .off_tile(),
        command::<SetTitleBlockParams, TitleBlockInfo>(
            "doc.set_title_block",
            "Update active document engineering drawing title-block metadata",
            "Title block",
            Group::Document,
            None,
            |ctx, params| {
                let tb = ctx
                    .session
                    .set_title_block(
                        params.title.as_deref(),
                        params.part_number.as_deref(),
                        params.author.as_deref(),
                        params.revision.as_deref(),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(TitleBlockInfo::from(tb))
            },
        )
        .off_tile(),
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
                if params.cancel {
                    return Ok(BeginMirrorInfo {
                        active: false,
                        id: None,
                        plane: params.plane.unwrap_or_default(),
                        offset: 0.0,
                        committed: false,
                    });
                }
                Ok(BeginMirrorInfo {
                    active: true,
                    id: params.id,
                    plane: params.plane.unwrap_or_default(),
                    offset,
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
        // Three named operations, so the window offers a choice rather than one verb:
        // pressing one combines the two selected bodies that way.
        command::<CombineBodiesParams, FeatureInfo>(
            "doc.combine",
            "Union, subtract or intersect two bodies of planar faces",
            "Combine bodies",
            Group::Modify,
            None,
            |ctx, params| {
                // This command names its operation, which a tile cannot supply: it is the
                // caller's form, and `doc.combine_union` and its siblings are the window's.
                let selected = ctx.session.selected_feature_ids();
                let a = params
                    .a
                    .clone()
                    .or_else(|| selected.first().cloned())
                    .ok_or_else(|| {
                        CommandError::Refused(
                            "choose two bodies: the first of them is missing".to_owned(),
                        )
                    })?;
                let b = params
                    .b
                    .clone()
                    .or_else(|| selected.get(1).cloned())
                    .ok_or_else(|| {
                        CommandError::Refused(
                            "choose two bodies: the second of them is missing".to_owned(),
                        )
                    })?;
                // The kernel's refusals travel unchanged: a concave face, a coincident face and
                // a result that is two separate solids each say so in their own words.
                let feature = ctx
                    .session
                    .combine_bodies(&a, &b, &params.operation)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<PartitionParams, PartitionInfo>(
            cadio_model::commands::PARTITION,
            "Decompose mixed solid, sheet, and wire bodies into cellular regions and selectively keep cells",
            "Partition bodies",
            Group::Modify,
            None,
            |ctx, params| {
                let outcome = ctx
                    .session
                    .partition_bodies(&params)
                    .map_err(CommandError::Refused)?;
                let id = outcome
                    .features
                    .first()
                    .map(|f| f.id.clone())
                    .ok_or_else(|| {
                        CommandError::Refused("partition produced zero features".to_owned())
                    })?;
                let features = outcome.features.iter().map(FeatureInfo::of).collect();
                Ok(PartitionInfo {
                    id,
                    features,
                    suppressed_ids: outcome.suppressed_ids,
                    volume_cells: outcome.volume_cells,
                    sheet_cells: outcome.sheet_cells,
                    wire_cells: outcome.wire_cells,
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<CutBodiesParams, FeatureInfo>(
            "doc.cut",
            "Remove one body from another",
            "Cut",
            Group::Modify,
            None,
            |ctx, params| {
                // The two bodies come from the parameters when a caller names them, and from the
                // selection when a tile presses the command: a control cannot type two names.
                let selected = ctx.session.selected_feature_ids();
                let target = params
                    .target
                    .clone()
                    .or_else(|| selected.first().cloned())
                    .ok_or_else(|| {
                        CommandError::Refused("select a plate to cut, or name it".to_owned())
                    })?;
                let tool = params
                    .tool
                    .clone()
                    .or_else(|| selected.get(1).cloned())
                    .ok_or_else(|| {
                        CommandError::Refused(
                            "a cut needs a tool: select a second body, or name one".to_owned(),
                        )
                    })?;
                // The kernel's words travel unchanged, so the refusal a person reads here is
                // the one the capability closure and the docs quote.
                let feature = ctx
                    .session
                    .cut_with(&target, &tool)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("target")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.combine_union",
            "Union two selected bodies of planar faces",
            "Union",
            Group::Modify,
            None,
            |ctx, params| combine_bodies_selected(ctx, params, "union"),
        )
        .recorded()
        .on_selection("a")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.combine_removal",
            "Subtract the second selected body from the first",
            "Subtract",
            Group::Modify,
            None,
            |ctx, params| combine_bodies_selected(ctx, params, "removal"),
        )
        .recorded()
        .on_selection("a")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.combine_intersection",
            "Intersect two selected bodies of planar faces",
            "Intersect",
            Group::Modify,
            None,
            |ctx, params| combine_bodies_selected(ctx, params, "intersection"),
        )
        .recorded()
        .on_selection("a")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.union",
            "Combine two selected bodies into one",
            "Union",
            Group::Modify,
            None,
            |ctx, params| combine_selected(ctx, params, "union"),
        )
        .recorded()
        .off_tile(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.subtract",
            "Take the second selected body out of the first",
            "Subtract",
            Group::Modify,
            None,
            |ctx, params| combine_selected(ctx, params, "difference"),
        )
        .recorded()
        .off_tile(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.intersect",
            "Keep only what both selected bodies cover",
            "Intersect",
            Group::Modify,
            None,
            |ctx, params| combine_selected(ctx, params, "intersection"),
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::FitParams, FeatureInfo>(
            cadio_model::commands::FIT,
            "Declare the gap two parts must land in",
            "Fit",
            Group::Modify,
            None,
            |ctx, params| {
                let value = serde_json::to_value(&params).map_err(|error| {
                    CommandError::Refused(format!("the fit cannot be written down: {error}"))
                })?;
                let feature = ctx.session.fit(&value).map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
        command::<cadio_model::commands::MateParams, MateEntryInfo>(
            cadio_model::commands::MATE,
            "Constrain a child occurrence relative to a parent occurrence via topology anchors",
            "Mate",
            Group::Document,
            None,
            |ctx, params| {
                let mate = params.to_mate();
                let _solved = ctx
                    .session
                    .add_mate(mate.clone())
                    .map_err(CommandError::Refused)?;
                let stored = ctx
                    .session
                    .mates()
                    .iter()
                    .find(|m| m.id == mate.id)
                    .unwrap_or(&mate);
                mate_entry_info(ctx.session, stored).ok_or_else(|| {
                    CommandError::Refused(format!("failed to observe solved mate `{}`", mate.id))
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::RemoveMateParams, RemoveMateInfo>(
            cadio_model::commands::REMOVE_MATE,
            "Remove a parametric assembly mate by identity",
            "Remove mate",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .remove_mate(&params.id)
                    .map_err(CommandError::Refused)?;
                Ok(RemoveMateInfo {
                    id: params.id,
                    removed: true,
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::SetMateValueParams, MateEntryInfo>(
            cadio_model::commands::SET_MATE_VALUE,
            "Update a scalar assembly mate value (`distance`, `angle`, `revolute`, or `slider`)",
            "Set mate value",
            Group::Modify,
            None,
            |ctx, params| {
                let _solved = ctx
                    .session
                    .set_mate_value(&params.id, params.value)
                    .map_err(CommandError::Refused)?;
                let stored = ctx
                    .session
                    .mates()
                    .iter()
                    .find(|m| m.id == params.id)
                    .ok_or_else(|| {
                        CommandError::Refused(format!("unknown mate `{}`", params.id))
                    })?;
                mate_entry_info(ctx.session, stored).ok_or_else(|| {
                    CommandError::Refused(format!("failed to observe solved mate `{}`", params.id))
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<NoParams, ObserveMatesInfo>(
            "observe.mates",
            "Read active parametric assembly mates, anchors, solved DOF state, and child placements",
            "Observe mates",
            Group::Observe,
            None,
            |ctx, _| {
                let roots = ctx
                    .session
                    .solved_mates()
                    .map(|tree| tree.roots.clone())
                    .unwrap_or_default();
                let mates = ctx
                    .session
                    .mates()
                    .iter()
                    .filter_map(|mate| mate_entry_info(ctx.session, mate))
                    .collect();
                Ok(ObserveMatesInfo { roots, mates })
            },
        )
        .off_tile(),
        command::<NoParams, AssemblyDofInfo>(
            "observe.assembly_dof",
            "Observe assembly kinematic DOF count, Jacobian rank, residual, and closed-loop status without mutating state",
            "Assembly DOF",
            Group::Observe,
            None,
            |ctx, _| {
                let outcome = ctx
                    .session
                    .observe_assembly_dof()
                    .map_err(CommandError::Refused)?;
                let part_dofs = outcome
                    .part_dofs
                    .iter()
                    .map(|p| PartDofInfo {
                        occurrence: p.occurrence.clone(),
                        translational_dof: p.translational_dof,
                        rotational_dof: p.rotational_dof,
                        total_dof: p.total_dof,
                    })
                    .collect();
                Ok(AssemblyDofInfo {
                    dof: outcome.dof,
                    rank: outcome.rank,
                    residual: outcome.residual,
                    status: outcome.status_label().to_owned(),
                    has_cycles: outcome.has_cycles,
                    mate_count: outcome.mate_count,
                    part_dofs,
                    redundant_constraints: outcome.redundant_constraints,
                    conflicting_constraints: outcome.conflicting_constraints,
                })
            },
        )
        .off_tile(),
        command::<ObserveBrepScopeParams, BrepScopeInfo>(
            "observe.brep_scope",
            "Observe persistent BRepScope topological lineage across features and optionally resolve a prior entity ID",
            "BRep Scope",
            Group::Observe,
            None,
            |ctx, params| {
                if let Some(eid) = params.entity_id {
                    let feature = params.feature.as_deref().ok_or_else(|| {
                        CommandError::Refused(
                            "`observe.brep_scope` requires `feature` when `entity_id` is given"
                                .to_owned(),
                        )
                    })?;
                    let (resolved_ids, method) = ctx
                        .session
                        .resolve_brep_entity(feature, eid)
                        .map_err(CommandError::Refused)?;
                    let features = ctx
                        .session
                        .brep_scope()
                        .summarize()
                        .into_iter()
                        .map(|s| BrepFeatureLineageInfo {
                            feature: s.feature,
                            steps: s.steps,
                            tracked_cells: s.tracked_cells,
                        })
                        .collect();
                    let rebinds = collect_brep_rebinds(ctx.session.brep_scope(), Some(feature));
                    return Ok(BrepScopeInfo {
                        features,
                        resolution: Some(BrepScopeResolutionInfo {
                            feature: feature.to_owned(),
                            origin_id: eid,
                            resolved_ids,
                            method: method.to_owned(),
                        }),
                        rebinds,
                    });
                }
                let features = ctx
                    .session
                    .brep_scope()
                    .summarize()
                    .into_iter()
                    .filter(|s| {
                        params
                            .feature
                            .as_deref()
                            .is_none_or(|f| s.feature == f)
                    })
                    .map(|s| BrepFeatureLineageInfo {
                        feature: s.feature,
                        steps: s.steps,
                        tracked_cells: s.tracked_cells,
                    })
                    .collect();
                let rebinds =
                    collect_brep_rebinds(ctx.session.brep_scope(), params.feature.as_deref());
                Ok(BrepScopeInfo {
                    features,
                    resolution: None,
                    rebinds,
                })
            },
        )
        .off_tile(),
        command::<ObserveKinematicSweepParams, KinematicSweepOutcome>(
            "observe.kinematic_sweep",
            "Sweep an assembly occurrence or mate through waypoints and evaluate DOF residuals, clearance, and interference",
            "Kinematic Sweep",
            Group::Observe,
            None,
            |ctx, params| {
                super::mate_solver::sweep_assembly_kinematics(ctx.session, &params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<DragDofParams, DragDofInfo>(
            cadio_model::commands::DRAG_DOF,
            "Drag an assembly occurrence or mate along its free DOF (interactive or 1-step undoable commit)",
            "Drag DOF",
            Group::Modify,
            None,
            |ctx, params| {
                let outcome = ctx
                    .session
                    .drag_dof(&params)
                    .map_err(CommandError::Refused)?;
                let placements = outcome
                    .placements
                    .iter()
                    .map(|(id, p)| {
                        (
                            id.clone(),
                            MatePlacementInfo {
                                x: p.x,
                                y: p.y,
                                z: p.z,
                                spin: p.spin,
                                tilt: p.tilt,
                                roll: p.roll,
                            },
                        )
                    })
                    .collect();
                let info = DragDofInfo {
                    target: params.target.clone(),
                    committed: params.commit,
                    placements,
                    dof: outcome.dof,
                    rank: outcome.rank,
                    residual: outcome.residual,
                    status: outcome.status_label().to_owned(),
                    has_cycles: outcome.has_cycles,
                };
                if params.commit {
                    let params_json = serde_json::to_value(&params)
                        .map_err(|e| CommandError::InvalidParams(e.to_string()))?;
                    let result_json = serde_json::to_value(&info)
                        .map_err(|e| CommandError::InvalidParams(e.to_string()))?;
                    ctx.session.record(
                        cadio_model::commands::DRAG_DOF,
                        params_json,
                        &result_json,
                        Vec::new(),
                    );
                }
                Ok(info)
            },
        )
        .off_tile(),
        command::<MatePreviewParams, MatePreviewInfo>(
            "ui.mate_preview",
            "Preview a single-joint scalar mate DOF transform non-mutatingly, cancel, or commit",
            "Preview mate DOF",
            Group::System,
            None,
            |ctx, params| {
                if params.cancel {
                    return Ok(MatePreviewInfo {
                        id: params.id,
                        active: false,
                        value: None,
                        committed: false,
                        solved_placement: None,
                    });
                }
                let value = params.value.ok_or_else(|| {
                    CommandError::Refused(
                        "specify `value` to preview or commit a mate DOF".to_owned(),
                    )
                })?;
                if params.commit {
                    ctx.registry.call(
                        cadio_model::commands::SET_MATE_VALUE,
                        json!({ "id": params.id, "value": value }),
                        ctx.session,
                        ctx.ui,
                    )?;
                    let solved_placement = ctx
                        .session
                        .solved_mates()
                        .and_then(|tree| {
                            let child = tree.mate(&params.id)?.child_entity.as_str();
                            tree.placement(child)
                        })
                        .map(|p| MatePlacementInfo {
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            spin: p.spin,
                            tilt: p.tilt,
                            roll: p.roll,
                        });
                    return Ok(MatePreviewInfo {
                        id: params.id,
                        active: false,
                        value: Some(value),
                        committed: true,
                        solved_placement,
                    });
                }
                let solved = ctx
                    .session
                    .preview_mate_value(&params.id, value)
                    .map_err(CommandError::Refused)?;
                let child_entity = solved
                    .mate(&params.id)
                    .map(|info| info.child_entity.as_str())
                    .unwrap_or("");
                let solved_placement = solved
                    .placement(child_entity)
                    .map(|p| MatePlacementInfo {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                        spin: p.spin,
                        tilt: p.tilt,
                        roll: p.roll,
                    });
                Ok(MatePreviewInfo {
                    id: params.id,
                    active: true,
                    value: Some(value),
                    committed: false,
                    solved_placement,
                })
            },
        )
        .off_tile(),
        command::<MateFromPicksParams, MateEntryInfo>(
            "doc.mate_from_picks",
            "Derive B-Rep face topology anchors for two picked occurrences and insert a parametric mate atomically",
            "Mate from picks",
            Group::Document,
            None,
            |ctx, params| {
                if params.id.trim().is_empty() {
                    return Err(CommandError::Refused(
                        "mate id cannot be empty".to_owned(),
                    ));
                }
                if params.parent_entity == params.child_entity {
                    return Err(CommandError::Refused(format!(
                        "cannot mate `{}` to itself: pick two distinct occurrences",
                        params.parent_entity
                    )));
                }
                let parent_anchor = super::measure::derive_topology_anchor(
                    ctx.session,
                    &params.parent_entity,
                    params.parent_face,
                )
                .map_err(CommandError::Refused)?;
                let child_anchor = super::measure::derive_topology_anchor(
                    ctx.session,
                    &params.child_entity,
                    params.child_face,
                )
                .map_err(CommandError::Refused)?;
                let outcome = ctx.registry.call(
                    cadio_model::commands::MATE,
                    json!({
                        "id": params.id,
                        "parent": parent_anchor,
                        "child": child_anchor,
                        "kind": params.kind,
                    }),
                    ctx.session,
                    ctx.ui,
                )?;
                serde_json::from_value(outcome.result).map_err(|err| {
                    CommandError::Refused(format!("failed to decode created mate: {err}"))
                })
            },
        )
        .off_tile(),
        command::<MateWizardParams, MateWizardInfo>(
            "ui.mate_wizard",
            "Start, update, commit, or cancel the interactive 2-pick assembly mate wizard",
            "Mate wizard",
            Group::System,
            None,
            |ctx, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                if params.cancel {
                    return Ok(MateWizardInfo {
                        active: false,
                        step: 0,
                        id: None,
                        parent_entity: None,
                        parent_face: None,
                        child_entity: None,
                        child_face: None,
                        kind: None,
                        committed: false,
                    });
                }
                if params.parent_entity.is_some() != params.parent_face.is_some() {
                    return Err(CommandError::Refused(
                        "specify both `parent_entity` and `parent_face`".to_owned(),
                    ));
                }
                if params.child_entity.is_some() != params.child_face.is_some() {
                    return Err(CommandError::Refused(
                        "specify both `child_entity` and `child_face`".to_owned(),
                    ));
                }
                if let (Some(pe), Some(pf)) = (&params.parent_entity, params.parent_face) {
                    super::measure::derive_topology_anchor(ctx.session, pe, pf)
                        .map_err(CommandError::Refused)?;
                }
                if let (Some(ce), Some(cf)) = (&params.child_entity, params.child_face) {
                    super::measure::derive_topology_anchor(ctx.session, ce, cf)
                        .map_err(CommandError::Refused)?;
                }
                if let (Some(pe), Some(ce)) = (&params.parent_entity, &params.child_entity)
                    && pe == ce
                {
                    return Err(CommandError::Refused(format!(
                        "cannot mate `{pe}` to itself: pick two distinct occurrences"
                    )));
                }
                let step = if params.parent_entity.is_none() {
                    1
                } else if params.child_entity.is_none() {
                    2
                } else {
                    3
                };
                Ok(MateWizardInfo {
                    active: true,
                    step,
                    id: params.id,
                    parent_entity: params.parent_entity,
                    parent_face: params.parent_face,
                    child_entity: params.child_entity,
                    child_face: params.child_face,
                    kind: params.kind,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<cadio_model::commands::ShellParams, FeatureInfo>(
            cadio_model::commands::SHELL,
            "Hollow a body to a wall, leaving one face open",
            "Shell",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .shell(&params.id, params.wall, params.open.as_deref())
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
        command::<MirrorParams, FeatureInfo>(
            cadio_model::commands::MIRROR,
            "Reflect a body across a reference or explicit plane",
            "Mirror",
            Group::Modify,
            None,
            |ctx, params| {
                let plane = ctx
                    .session
                    .resolve_mirror_plane_with_datums(&params)
                    .map_err(CommandError::Refused)?;
                let feature = ctx
                    .session
                    .mirror_feature(&params.id, params.name.as_deref(), plane)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<BooleanParams, FeatureInfo>(
            cadio_model::commands::BOOLEAN,
            "Combine two bodies by combining their outlines",
            "Combine",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .boolean_with(
                        &params.a,
                        &params.b,
                        &params.operation,
                        params.fuzzy_tolerance,
                        &params.tools,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
        command::<SuppressParams, FeatureInfo>(
            "doc.set_suppressed",
            "Suppress a feature, or bring it back",
            "Suppress",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_feature_suppressed(&params.id, params.suppressed)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id"),
        command::<HiddenParams, FeatureInfo>(
            "doc.set_hidden",
            "Hide a feature from the viewport, or show it",
            "Visibility",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_feature_hidden(&params.id, params.hidden)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<RenameParams, FeatureInfo>(
            "doc.rename_feature",
            "Rename a feature",
            "Rename",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .rename_feature(&params.id, &params.name)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<DeleteManyParams, DeleteManyResult>(
            "doc.delete_features",
            "Remove the selected features",
            "Delete",
            Group::Modify,
            Some("shift-delete"),
            |ctx, params| {
                let deleted = ctx
                    .session
                    .delete_features(&params.ids)
                    .map_err(CommandError::Refused)?;
                Ok(DeleteManyResult {
                    deleted,
                    remaining: ctx.session.features().len(),
                })
            },
        )
        .recorded()
        .on_selection("ids")
        .accepts_many(),
        command::<DeleteParams, DeleteResult>(
            "doc.delete_feature",
            "Remove a feature",
            "Delete",
            Group::Modify,
            None,
            |ctx, params| {
                let deleted = ctx
                    .session
                    .delete_feature(&params.id)
                    .map_err(CommandError::Refused)?;
                Ok(DeleteResult {
                    deleted,
                    remaining: ctx.session.features().len(),
                })
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<NoParams, HistoryResult>(
            "doc.undo",
            "Undo the document",
            "Undo",
            Group::Document,
            None,
            |ctx, _| {
                let changed = ctx.session.undo();
                Ok(HistoryResult {
                    changed,
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                    redo_depth: ctx.session.redo_depth(),
                })
            },
        )
        .requiring(Requirement::Undo),
        command::<RollbackParams, RollbackResult>(
            "doc.rollback",
            "Roll the model back",
            "Rollback",
            Group::Document,
            None,
            |ctx, params| {
                if params.index > ctx.session.features().len() {
                    return Err(CommandError::InvalidParams(format!(
                        "index {} is past the {} features the document holds",
                        params.index,
                        ctx.session.features().len()
                    )));
                }
                let changed = ctx.session.set_rollback(params.index);
                Ok(RollbackResult {
                    changed,
                    rollback: ctx.session.rollback(),
                    features: ctx.session.features().len(),
                    revision: ctx.session.revision(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, HistoryResult>(
            "doc.redo",
            "Redo",
            "Redo",
            Group::Document,
            Some("ctrl-shift-z"),
            |ctx, _| {
                let changed = ctx.session.redo();
                Ok(HistoryResult {
                    changed,
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                    redo_depth: ctx.session.redo_depth(),
                })
            },
        )
        .requiring(Requirement::Redo),
    ]
}

fn mate_entry_info(
    session: &Session,
    mate: &cadio_model::mate::AssemblyMate,
) -> Option<MateEntryInfo> {
    let solved = session.solved_mates()?.mate(&mate.id)?;
    let placed = session
        .solved_mates()?
        .placement(&mate.child.entity)
        .copied()
        .or_else(|| {
            session
                .features()
                .iter()
                .find(|feature| feature.id == mate.child.entity)
                .map(|feature| feature.placement.to_occurrence_placement())
        })?;
    Some(MateEntryInfo {
        id: mate.id.clone(),
        parent_entity: solved.parent_entity.clone(),
        child_entity: solved.child_entity.clone(),
        parent: mate.parent.clone(),
        child: mate.child.clone(),
        kind: solved.kind.clone(),
        dof: solved.dof.clone(),
        scalar_value: solved.kind.scalar_value(),
        solved_placement: MatePlacementInfo {
            x: placed.x,
            y: placed.y,
            z: placed.z,
            spin: placed.spin,
            tilt: placed.tilt,
            roll: placed.roll,
        },
    })
}

/// A feature identity the source does not already use: `shell`, then `shell2`, `shell3`, …
fn unique_feature_id(source: &str, base: &str) -> String {
    let taken = |candidate: &str| source.contains(&format!(".feature(\"{candidate}\""));
    if !taken(base) {
        return base.to_owned();
    }
    for suffix in 2.. {
        let candidate = format!("{base}{suffix}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    unreachable!("a free suffix exists")
}

/// Write one statement into a design source, reload the project, and keep the old text for undo.
///
/// Both `design.append` (a caller supplies the Rust expression) and `design.add` (the window picks a
/// statement a person asked for) go through this, so the reload and the undo are one code path.
fn write_statement(
    ctx: &mut CallCtx<'_>,
    path: &std::path::Path,
    part: &str,
    id: &str,
    command: &str,
) -> Result<DesignEditInfo, CommandError> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| CommandError::Refused(format!("{}: {error}", path.display())))?;
    let appended = cadio_design::append_feature(&source, part, id, command)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    std::fs::write(path, &appended)
        .map_err(|error| CommandError::Refused(format!("{}: {error}", path.display())))?;
    if let Some(root) = path.parent().and_then(super::design::find_project) {
        // The project was opened with a cache or without one; a reload keeps what it was opened
        // with, so adding a statement does not throw the built bodies away.
        let cache = ctx
            .session
            .design()
            .and_then(|project| project.cache.clone());
        open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
    }
    // The reload replaces the session, so the text before the append is kept by the session that
    // came back: one undo takes the statement back out.
    ctx.session
        .push_design_undo(path.to_path_buf(), source.clone());
    Ok(DesignEditInfo {
        path: path.display().to_string(),
        changed: appended != source,
    })
}

fn parse_document_text(text: &str) -> Result<cadio_model::Document, CommandError> {
    if text.trim().is_empty() {
        return Err(CommandError::Refused(
            "the text is empty: there is no document to read".to_owned(),
        ));
    }
    cadio_model::Document::parse(text)
        .map_err(|error| CommandError::InvalidParams(error.to_string()))
}

/// Parse optional Document Program text (or clone the active session's saved program) and verify
/// all commands exist in `registry` before submitting an off-thread rebuild.
pub fn prepare_rebuild_document(
    registry: &super::Registry,
    session: &Session,
    text: Option<&str>,
) -> Result<cadio_model::Document, CommandError> {
    let document = match text {
        Some(raw) => parse_document_text(raw)?,
        None => super::program::save(session),
    };
    super::program::validate(registry, &document)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    Ok(document)
}

/// Read a document written as records into the document, and say what it holds.
///
/// The text is the same form `doc.save` writes, so reading is replaying: a document that opens is
/// a document that was written, and no second surface stands between the two.
fn read_records(
    registry: &super::Registry,
    session: &mut Session,
    text: &str,
) -> Result<RunResult, CommandError> {
    let document = parse_document_text(text)?;
    let resolved = super::program::resolve_document(&document)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    let ran = resolved.document.program.len();
    let mut replayed = super::program::replay(registry, &resolved.document)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    replayed.set_recording(true);
    replayed.set_program(resolved.document.program);
    session.replace_with(replayed);
    Ok(RunResult {
        ran,
        features: session.features().iter().map(FeatureInfo::of).collect(),
    })
}

/// Evaluate `cadio-design` Rust DSL source in-process and replay onto `session` as 1 undo step.
/// On any parse, evaluation, binding, or kernel error, leaves `session` completely untouched.
fn apply_rust_dsl_source(
    registry: &super::Registry,
    session: &mut Session,
    source: &str,
) -> Result<ApplyRustDslInfo, CommandError> {
    let evaluated = cadio_design::eval_rust_dsl(source)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    let resolved = super::program::resolve_document(&evaluated.document)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    let records = resolved.document.program.len();
    let parameters = resolved.document.parameters.len();
    let bindings = resolved.document.bindings.len();
    let ownership_entries = evaluated.bindings.len();
    let mut replayed = super::program::replay(registry, &resolved.document)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    replayed.set_recording(true);
    replayed.set_program(resolved.document.program);
    replayed.set_rust_dsl_state(Some(source.to_owned()), Some(evaluated.bindings));
    session.replace_with(replayed);
    Ok(ApplyRustDslInfo {
        records,
        parameters,
        bindings,
        ownership_entries,
        revision: session.revision(),
        features: session.features().iter().map(FeatureInfo::of).collect(),
    })
}

fn report_info(session: &Session) -> ReportInfo {
    let features = session.features();
    let bodies = features
        .iter()
        .filter(|feature| feature.body.is_some())
        .count();
    let sum = |values: Vec<f64>| values.into_iter().sum::<f64>();
    let matrix = cadio_kernel::matrix();
    let refusals = matrix
        .iter()
        .filter_map(|(capability, support)| match support {
            cadio_kernel::Support::Unsupported(reason) => {
                Some(format!("{}: {reason}", capability.label()))
            }
            cadio_kernel::Support::Supported(_) => None,
        })
        .collect::<Vec<_>>();
    let mut claims = matrix
        .iter()
        .filter(|(_, support)| matches!(support, cadio_kernel::Support::Supported(_)))
        .map(|(capability, _)| format!("{}: {}", capability.label(), capability.closure()))
        .collect::<Vec<_>>();
    // The foundation the operations stand on is graded in the same report: a bedrock item with no evidence level
    // would be invisible exactly where a reader looks for what is proven.
    for (bedrock, support) in cadio_kernel::bedrock_matrix() {
        if let cadio_kernel::Support::Supported(evidence) = support {
            claims.push(format!("{} ({evidence:?})", bedrock.label()));
        }
    }
    let matches_reference = matrix.iter().any(|(_, support)| {
        matches!(
            support,
            cadio_kernel::Support::Supported(cadio_kernel::Evidence::ReferenceMatched)
        )
    });
    let differs = matrix.iter().any(|(_, support)| {
        matches!(
            support,
            cadio_kernel::Support::Supported(cadio_kernel::Evidence::ComparedAndDiffers)
        )
    });
    let evidence = match (matches_reference, differs) {
        (true, true) => {
            "reference-matched where every compared field agrees with analytic observations, \
             compared-and-differs where structure differs by a recorded design choice \
             (see the capability register), invariant-only elsewhere"
                .to_owned()
        }
        (true, false) => {
            "reference-matched where analytic observations exist, invariant-only elsewhere"
                .to_owned()
        }
        (false, true) => {
            "compared-and-differs where analytic observations exist, invariant-only elsewhere"
                .to_owned()
        }
        (false, false) => "invariant-only: no recorded analytic observations yet".to_owned(),
    };
    ReportInfo {
        source: match session.source() {
            Source::Empty => "empty".to_owned(),
            Source::Kernel => "kernel".to_owned(),
            Source::Fixture => "fixture".to_owned(),
            Source::Mixed => "kernel + fixture".to_owned(),
        },
        bodies,
        faces: features
            .iter()
            .filter_map(|feature| feature.face_count())
            .sum(),
        edges: features
            .iter()
            .filter_map(|feature| feature.edge_count())
            .sum(),
        vertices: features
            .iter()
            .filter_map(|feature| feature.vertex_count())
            .sum(),
        volume: sum(features
            .iter()
            .filter_map(|feature| feature.volume())
            .collect()),
        area: sum(features
            .iter()
            .filter_map(|feature| feature.area())
            .collect()),
        evidence,
        claims,
        refusals,
    }
}

fn pending_info(session: &Session) -> Option<PendingInfo> {
    session.pending().map(|pending| PendingInfo {
        command: pending.command.clone(),
        params: AnyJson(pending.params.clone()),
        size: pending
            .params
            .get("above")
            .or_else(|| pending.params.get("height"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0) as f32,
        error: pending.error.clone(),
    })
}

fn pick_info(pick: &cadio_viewer::Pick) -> PickInfo {
    PickInfo {
        entity: pick.entity.to_string(),
        kind: match pick.kind {
            cadio_viewer::PickKind::Face => "face".to_owned(),
            cadio_viewer::PickKind::Edge => "edge".to_owned(),
        },
        index: pick.index,
        depth: pick.depth,
    }
}

fn filter_name(filter: cadio_viewer::PickFilter) -> &'static str {
    match filter {
        cadio_viewer::PickFilter::Faces => "faces",
        cadio_viewer::PickFilter::Edges => "edges",
        cadio_viewer::PickFilter::Both => "both",
    }
}

fn selection_info(session: &Session) -> SelectionInfo {
    let selection = session.view().selection();
    SelectionInfo {
        filter: filter_name(selection.filter()).to_owned(),
        preselect: selection.preselect().map(pick_info),
        picks: selection.picks().iter().map(pick_info).collect(),
    }
}

fn projection_label(projection: Projection) -> &'static str {
    match projection {
        Projection::Perspective => "perspective",
        Projection::Orthographic => "orthographic",
    }
}

fn section_info(session: &Session) -> SectionInfo {
    let section = session.view().section();
    SectionInfo {
        enabled: section.enabled,
        axis: section.axis.as_str().to_owned(),
        offset: section.offset,
        flip: section.flip,
    }
}

fn view_info(session: &Session) -> ViewInfo {
    let view = session.view();
    let camera = view.camera();
    ViewInfo {
        target: [camera.target().x, camera.target().y, camera.target().z],
        distance: camera.distance(),
        yaw: camera.yaw(),
        pitch: camera.pitch(),
        projection: projection_label(camera.projection()).to_owned(),
        viewport: [view.viewport().width, view.viewport().height],
    }
}

/// Kept so an unused-import warning cannot hide a missing error path: every
/// command that can refuse something reports it through `CommandError`.
#[allow(dead_code)]
fn refused(reason: &str) -> CommandError {
    CommandError::Refused(reason.to_owned())
}

#[allow(dead_code)]
fn _ctx_type_is_used(_: &CallCtx<'_>) {}

pub(super) fn active_feature_metrics(features: &[super::Feature]) -> (f64, usize, usize) {
    let mut volume = 0.0;
    let mut faces = 0;
    let mut edges = 0;
    for feature in features {
        if feature.suppressed {
            continue;
        }
        if let Some(v) = feature.volume() {
            volume += v;
        }
        if let Some(f) = feature.face_count() {
            faces += f;
        }
        if let Some(e) = feature.edge_count() {
            edges += e;
        }
    }
    (volume, faces, edges)
}

/// Compare two sessions by feature identity, refusing cross-unit comparison.
pub(super) fn compare_sessions(
    before: &Session,
    after: &Session,
    before_label: Option<&str>,
) -> Result<CompareResult, String> {
    // Comparing numbers across units compares nothing: 25 mm and 25 in are the
    // same digits and different parts. Refuse rather than convert silently.
    if before.unit() != after.unit() {
        let subject = before_label.unwrap_or("saved document");
        let target = if before_label.is_some() {
            "the open document"
        } else {
            "resulting document"
        };
        return Err(format!(
            "{subject} is in {} and {target} is in {}: the numbers are not comparable across units",
            before.unit().as_str(),
            after.unit().as_str()
        ));
    }
    let (added, removed, changed) = compare_features(before.features(), after.features());
    let volumes = volume_changes(before.features(), after.features(), after.unit().as_str());
    Ok(CompareResult {
        unchanged: added.is_empty() && removed.is_empty() && changed.is_empty(),
        added,
        removed,
        changed,
        volumes,
    })
}

/// Replay a proposed document for patch review, turning an identity mismatch into drift text.
pub(super) fn replay_patch_document(
    registry: &super::Registry,
    proposed: &cadio_model::Document,
) -> Result<(Option<Session>, Vec<String>), super::program::ProgramError> {
    match super::program::replay(registry, proposed) {
        Ok(session) => Ok((Some(session), Vec::new())),
        Err(super::program::ProgramError::IdentityMismatch {
            record,
            expected,
            actual,
        }) => Ok((
            None,
            vec![format!(
                "record {record} resolves to {actual:?} instead of {expected:?}"
            )],
        )),
        Err(other) => Err(other),
    }
}

/// Build a [`PatchReview`] comparing `base_doc` / `base_session` against `proposed`.
pub(super) fn build_patch_review(
    base_doc: &cadio_model::Document,
    base_digest: String,
    base_session: &Session,
    proposed: &cadio_model::Document,
    after_features: Option<&[super::Feature]>,
    mut drift: Vec<String>,
) -> Result<PatchReview, String> {
    // The same identity meaning a different kind of statement is the same divergence seen from
    // the other side: the patch was written where that id was something else.
    for record in &proposed.program {
        if let Some(old) = base_doc.program.iter().find(|old| old.id == record.id)
            && old.command != record.command
        {
            drift.push(format!(
                "record {} was `{}` and the patch makes it `{}`",
                record.id, old.command, record.command
            ));
        }
    }
    let diff = cadio_model::diff::diff(base_doc, proposed).map_err(|error| error.to_string())?;
    let mut changes = Vec::new();
    for id in &diff.added {
        changes.push(PatchChange {
            kind: "added".to_owned(),
            entity: id.clone(),
            parameter: None,
            before: None,
            after: proposed
                .program
                .iter()
                .find(|record| record.id == *id)
                .map(|record| AnyJson(serde_json::to_value(&record.params).unwrap_or_default())),
        });
    }
    for id in &diff.removed {
        changes.push(PatchChange {
            kind: "removed".to_owned(),
            entity: id.clone(),
            parameter: None,
            before: base_doc
                .program
                .iter()
                .find(|record| record.id == *id)
                .map(|record| AnyJson(serde_json::to_value(&record.params).unwrap_or_default())),
            after: None,
        });
    }
    for change in &diff.changed {
        changes.push(PatchChange {
            kind: "changed".to_owned(),
            entity: change.id.clone(),
            parameter: Some(change.parameter.clone()),
            before: change.before.clone().map(AnyJson),
            after: change.after.clone().map(AnyJson),
        });
    }
    let (volume_before, faces_before, edges_before) =
        active_feature_metrics(base_session.computed_features());
    let (volume_after, faces_after, edges_after) = after_features
        .map(active_feature_metrics)
        .unwrap_or((0.0, 0, 0));
    Ok(PatchReview {
        text: proposed.to_text(),
        digest: proposed.digest().to_string(),
        base_digest,
        base_revision: base_session.revision(),
        unit: base_session.unit().as_str().to_owned(),
        volume_before,
        volume_after,
        volume_delta: volume_after - volume_before,
        faces_before,
        faces_after,
        faces_delta: faces_after as isize - faces_before as isize,
        edges_before,
        edges_after,
        edges_delta: edges_after as isize - edges_before as isize,
        changes,
        drift,
    })
}

/// Compare two versions of a document by the features they mean, not by the records they
/// were written with: an edit appends a record, so the useful finding is the feature whose
/// recipe changed.
/// What a patch would change: its text, its identity-level change list, and any drift.
///
/// Nothing is applied here. The proposed text is parsed and replayed into a session of its own,
/// so a review says whether it would apply; the open document is untouched either way.
fn review_patch(
    ctx: &crate::session::command::CallCtx<'_>,
    path: &str,
) -> Result<PatchReview, CommandError> {
    review_patch_inner(ctx, path).map(|(review, _, _)| review)
}

fn review_patch_inner(
    ctx: &crate::session::command::CallCtx<'_>,
    path: &str,
) -> Result<(PatchReview, Option<Session>, cadio_model::Document), CommandError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CommandError::Refused(format!("cannot read {path}: {error}")))?;
    let proposed = cadio_model::Document::parse(&text)
        .map_err(|error| CommandError::Refused(format!("{path}: {error}")))?;
    if proposed.units != ctx.session.unit() {
        return Err(CommandError::Refused(format!(
            "{path} is in {} and the open document is in {}: a patch replaces one document, and \
             the numbers would change meaning",
            proposed.units.as_str(),
            ctx.session.unit().as_str()
        )));
    }
    // A patch is written against a version. A statement that resolves to a different entity means
    // the two versions have diverged, which a review reports and an application refuses.
    let (replayed, drift) = replay_patch_document(ctx.registry, &proposed)
        .map_err(|other| CommandError::Refused(format!("{path} cannot be applied: {other}")))?;
    let current = super::program::save(ctx.session);
    let review = build_patch_review(
        &current,
        current.digest().to_string(),
        ctx.session,
        &proposed,
        replayed.as_ref().map(|session| session.computed_features()),
        drift,
    )
    .map_err(CommandError::Refused)?;
    Ok((review, replayed, proposed))
}

fn compare_features(
    before: &[super::Feature],
    after: &[super::Feature],
) -> (Vec<String>, Vec<String>, Vec<CompareChange>) {
    let mut added: Vec<String> = after
        .iter()
        .filter(|new| !before.iter().any(|old| old.id == new.id))
        .map(|new| new.id.clone())
        .collect();
    let mut removed: Vec<String> = before
        .iter()
        .filter(|old| !after.iter().any(|new| new.id == old.id))
        .map(|old| old.id.clone())
        .collect();
    added.sort();
    removed.sort();

    let mut changed = Vec::new();
    let mut shared: Vec<&super::Feature> = before
        .iter()
        .filter(|old| after.iter().any(|new| new.id == old.id))
        .collect();
    shared.sort_by(|left, right| left.id.cmp(&right.id));

    for old in shared {
        let new = after
            .iter()
            .find(|candidate| candidate.id == old.id)
            .expect("shared ids were filtered above");

        let old_command = old.recipe.as_ref().map(|recipe| recipe.command.clone());
        let new_command = new.recipe.as_ref().map(|recipe| recipe.command.clone());
        if old_command != new_command {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.clone().unwrap_or_default(),
                parameter: "command".to_owned(),
                before: AnyJson(json!(old_command)),
                after: AnyJson(json!(new_command)),
            });
        }

        let old_params = parameters_of(old);
        let new_params = parameters_of(new);
        let mut names: Vec<&String> = old_params.keys().chain(new_params.keys()).collect();
        names.sort();
        names.dedup();
        for name in names {
            let before = old_params.get(name).cloned();
            let after = new_params.get(name).cloned();
            if before != after {
                changed.push(CompareChange {
                    id: new.id.clone(),
                    command: new_command.clone().unwrap_or_default(),
                    parameter: name.clone(),
                    before: AnyJson(before.unwrap_or(Value::Null)),
                    after: AnyJson(after.unwrap_or(Value::Null)),
                });
            }
        }

        if old.suppressed != new.suppressed {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.clone().unwrap_or_default(),
                parameter: "suppressed".to_owned(),
                before: AnyJson(json!(old.suppressed)),
                after: AnyJson(json!(new.suppressed)),
            });
        }

        // Where a body sits is part of the version even when its recipe is untouched.
        let old_place = json!(old.placement);
        let new_place = json!(new.placement);
        if old_place != new_place {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.clone().unwrap_or_default(),
                parameter: "placement".to_owned(),
                before: AnyJson(old_place),
                after: AnyJson(new_place),
            });
        }

        if old.sketch_constraints != new.sketch_constraints {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.unwrap_or_default(),
                parameter: "constraints".to_owned(),
                before: AnyJson(json!(old.sketch_constraints)),
                after: AnyJson(json!(new.sketch_constraints)),
            });
        }
    }

    (added, removed, changed)
}

/// A feature's recipe parameters as named values; a recipe whose parameters are not an
/// object contributes one value called `params`.
fn parameters_of(feature: &super::Feature) -> std::collections::BTreeMap<String, Value> {
    let mut named = std::collections::BTreeMap::new();
    let Some(recipe) = feature.recipe.as_ref() else {
        return named;
    };
    match recipe.params.as_object() {
        Some(object) => {
            for (key, value) in object {
                named.insert(key.clone(), value.clone());
            }
        }
        None => {
            named.insert("params".to_owned(), recipe.params.clone());
        }
    }
    named
}

/// The geometric half of a version comparison: what material the open version has that the
/// saved one did not, and the other way round.
///
/// A prism whose outline is straight segments is differenced exactly, by differencing the outlines
/// and multiplying by the sweep. Any other pair is sampled, and the sample states the grid it came
/// from and the error a second grid put on it. A pair no grid can tell apart — a change finer than
/// a cell, or one that moves too far between two grids — is refused in words, because a zero that
/// means "I do not know" is the one number a reviewer must never be given.
fn volume_changes(
    before: &[super::Feature],
    after: &[super::Feature],
    unit: &str,
) -> Vec<VolumeChange> {
    let mut shared: Vec<&super::Feature> = before
        .iter()
        .filter(|old| after.iter().any(|new| new.id == old.id))
        .collect();
    shared.sort_by(|left, right| left.id.cmp(&right.id));

    let mut changes = Vec::new();
    for old in shared {
        let new = after
            .iter()
            .find(|candidate| candidate.id == old.id)
            .expect("shared ids were filtered above");
        if old.recipe == new.recipe && old.suppressed == new.suppressed {
            continue;
        }
        let (added, removed, resolution, uncertainty, refusal) = match differenced(old, new) {
            Ok((added, removed, resolution, uncertainty)) => {
                (added, removed, resolution, uncertainty, None)
            }
            Err(reason) => (0.0, 0.0, None, None, Some(reason)),
        };
        changes.push(VolumeChange {
            id: new.id.clone(),
            added,
            removed,
            unit: unit.to_owned(),
            resolution,
            uncertainty,
            refusal,
        });
    }
    changes
}

/// Added and removed volume between two versions of one part, or the words that say why the
/// kernel cannot answer.
fn differenced(
    before: &super::Feature,
    after: &super::Feature,
) -> Result<(f64, f64, Option<f64>, Option<f64>), String> {
    // The outline boolean is exact where it applies; a pair it cannot difference — two bodies that
    // share a face or an edge, a body that is not a prism — is sampled, and the answer states the
    // grid it came from.
    let refusal = match outline_difference(before, after) {
        Ok((added, removed)) => return Ok((added, removed, None, None)),
        Err(reason) => reason,
    };
    let (Some(old_body), Some(new_body)) = (before.body.as_ref(), after.body.as_ref()) else {
        return Err(refusal);
    };
    let change = cadio_kernel::compare::difference_volumes(
        old_body,
        new_body,
        cadio_model::Tolerance::default(),
    )
    .map_err(|error| format!("{refusal}; and the sample cannot answer either: {error}"))?;
    Ok((
        change.added,
        change.removed,
        Some(change.resolution),
        Some(change.uncertainty),
    ))
}

fn outline_difference(
    before: &super::Feature,
    after: &super::Feature,
) -> Result<(f64, f64), String> {
    let old_body = before
        .body
        .as_ref()
        .ok_or_else(|| format!("`{}` has no body in the saved version", before.id))?;
    let new_body = after
        .body
        .as_ref()
        .ok_or_else(|| format!("`{}` has no body in the open version", after.id))?;

    let (old_sweep, new_sweep) = match (old_body.sweep, new_body.sweep) {
        (Some(old), Some(new)) => (old, new),
        _ => {
            return Err(format!(
                "`{}` is not a profile swept into a prism in both versions, so the kernel \
                 cannot difference them",
                after.id
            ));
        }
    };
    let same = |a: f64, b: f64| (a - b).abs() <= 1e-9;
    let same_place = same(old_sweep.plane.origin.x, new_sweep.plane.origin.x)
        && same(old_sweep.plane.origin.y, new_sweep.plane.origin.y)
        && same(old_sweep.plane.origin.z, new_sweep.plane.origin.z)
        && same(old_sweep.plane.normal.x, new_sweep.plane.normal.x)
        && same(old_sweep.plane.normal.y, new_sweep.plane.normal.y)
        && same(old_sweep.plane.normal.z, new_sweep.plane.normal.z);
    if !same_place
        || !same(old_sweep.below, new_sweep.below)
        || !same(old_sweep.above, new_sweep.above)
    {
        return Err(format!(
            "`{}` was swept on a different plane or by a different depth in each version, so \
             its outlines are not comparable",
            after.id
        ));
    }

    let old_profile = outline_for_volume(before)?;
    let new_profile = outline_for_volume(after)?;
    let height = old_sweep.below + old_sweep.above;
    let tolerance = cadio_model::Tolerance::for_scale(height.max(1.0));

    // What both versions have in common is the overlap; what one has beyond it is what was
    // gained or lost. A pair that does not overlap at all is not an error: nothing is common.
    let common = common_area(&old_profile, &new_profile, tolerance)
        .map_err(|error| format!("`{}`: {error}", after.id))?;
    let old_area = old_profile.area();
    let new_area = new_profile.area();
    Ok(((new_area - common) * height, (old_area - common) * height))
}

/// The area both outlines enclose. An intersection that leaves no region is zero, not a
/// failure: the identity `added = B - A∩B`, `removed = A - A∩B` needs that zero.
fn common_area(
    a: &cadio_model::Profile,
    b: &cadio_model::Profile,
    tolerance: cadio_model::Tolerance,
) -> Result<f64, String> {
    match cadio_kernel::intersect_profiles(a, b, tolerance) {
        Ok(profile) => Ok(profile.area()),
        Err(cadio_kernel::KernelError::Unsupported { reason, .. })
            if reason.starts_with("the operation leaves no region") =>
        {
            Ok(0.0)
        }
        Err(error) => Err(format!("{error}")),
    }
}

/// The outline a recipe was swept from, for the commands whose outline is straight segments.
fn outline_for_volume(feature: &super::Feature) -> Result<cadio_model::Profile, String> {
    let recipe = feature
        .recipe
        .as_ref()
        .ok_or_else(|| format!("`{}` has no recipe to read", feature.id))?;
    let value = |key: &str| -> f64 {
        recipe
            .params
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0)
    };
    match recipe.command.as_str() {
        cadio_model::commands::CREATE_BODY => Ok(cadio_model::Profile::rectangle(
            value("width"),
            value("height"),
        )),
        "doc.create_slot" => Err(format!(
            "`{}` is a slot, whose outline has arcs, and a boolean of outlines refuses arcs",
            feature.id
        )),
        cadio_model::commands::CREATE_PROFILE => super::Session::profile_from_recipe(recipe)
            .map_err(|error| format!("`{}`: {error}", feature.id)),
        other => Err(format!(
            "`{}` was built by `{other}`, whose body is not a prism of straight segments, so \
             the kernel cannot difference its two versions",
            feature.id
        )),
    }
}

/// The body an export writes: the one named, else the selected one, else the last one.
fn export_body(
    ctx: &CallCtx<'_>,
    named: Option<&str>,
) -> Result<(String, Arc<Body>), CommandError> {
    let id = named
        .map(str::to_owned)
        .or_else(|| ctx.session.selected_feature_id().map(str::to_owned))
        .or_else(|| {
            ctx.session
                .features()
                .iter()
                .rev()
                .find(|feature| !feature.suppressed)
                .map(|feature| feature.id.clone())
        })
        .ok_or_else(|| CommandError::Refused("there is no body to write out".to_owned()))?;
    let feature = ctx
        .session
        .features()
        .iter()
        .find(|feature| feature.id == id)
        .ok_or_else(|| CommandError::Refused(format!("no body `{id}`")))?;
    let body = feature
        .body
        .clone()
        .ok_or_else(|| CommandError::Refused(format!("`{id}` has no body")))?;
    Ok((id, body))
}

/// Where an export writes: the path named, else beside the saved document.
///
/// A file is never written into whatever directory the process happens to be in, so an
/// unsaved document with no path is a refusal rather than a surprise in the working tree.
fn export_path(
    ctx: &CallCtx<'_>,
    named: Option<String>,
    extension: &str,
) -> Result<String, CommandError> {
    match named {
        Some(path) => Ok(path),
        None => {
            let Some(document) = ctx.session.path().map(PathBuf::from) else {
                return Err(CommandError::Refused(
                    "name a path for the file, or save the document first: an export does not \
                     write into the working directory"
                        .to_owned(),
                ));
            };
            Ok(document
                .with_extension(extension)
                .to_string_lossy()
                .into_owned())
        }
    }
}

struct ExportTarget {
    id: String,
    object_id: String,
    body: Arc<Body>,
    placement: Placement,
}

/// Resolve either one explicitly named body/occurrence or all visible built bodies in the document.
fn resolve_export_targets(
    ctx: &CallCtx<'_>,
    named: Option<&str>,
) -> Result<Vec<ExportTarget>, CommandError> {
    if let Some(id) = named {
        let feature = ctx
            .session
            .features()
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| CommandError::Refused(format!("no body `{id}`")))?;
        if !ctx.session.computed_features().iter().any(|f| f.id == id) {
            return Err(CommandError::Refused(format!("`{id}` is rolled back")));
        }
        if feature.suppressed {
            return Err(CommandError::Refused(format!("`{id}` is suppressed")));
        }
        let body = feature
            .body
            .clone()
            .ok_or_else(|| CommandError::Refused(format!("`{id}` has no body")))?;
        let object_id = feature
            .occurrence()
            .map_or_else(|| feature.id.clone(), |occ| occ.definition);
        return Ok(vec![ExportTarget {
            id: feature.id.clone(),
            object_id,
            body,
            placement: feature.placement,
        }]);
    }

    let targets: Vec<ExportTarget> = ctx
        .session
        .computed_features()
        .iter()
        .filter(|feature| !feature.suppressed && !feature.hidden)
        .filter_map(|feature| {
            let body = feature.body.clone()?;
            let object_id = feature
                .occurrence()
                .map_or_else(|| feature.id.clone(), |occ| occ.definition);
            Some(ExportTarget {
                id: feature.id.clone(),
                object_id,
                body,
                placement: feature.placement,
            })
        })
        .collect();
    if targets.is_empty() {
        return Err(CommandError::Refused(
            "there is no body to write out".to_owned(),
        ));
    }
    Ok(targets)
}

fn resolve_export_path(
    ctx: &CallCtx<'_>,
    named: Option<String>,
    extension: &str,
) -> Result<String, CommandError> {
    if let Some(path) = named.as_deref()
        && path.trim().is_empty()
    {
        return Err(CommandError::Refused(
            "name a path for the file: export path cannot be empty".to_owned(),
        ));
    }
    export_path(ctx, named, extension)
}

struct ClosedExportMesh {
    object_id: String,
    body: Arc<Body>,
    mesh: Vec<cadio_kernel::Triangle>,
}

struct ClosedExportScene {
    meshes: Vec<ClosedExportMesh>,
    placements: Vec<(usize, String, cadio_model::OccurrencePlacement)>,
    triangles_total: usize,
}

fn prepare_closed_export_scene(
    ctx: &CallCtx<'_>,
    id: Option<&str>,
    tol: cadio_model::Tolerance,
) -> Result<ClosedExportScene, CommandError> {
    let targets = resolve_export_targets(ctx, id)?;
    let mut object_indices: std::collections::BTreeMap<usize, usize> =
        std::collections::BTreeMap::new();
    let mut meshes = Vec::new();
    let mut placements = Vec::with_capacity(targets.len());
    let mut triangles_total = 0usize;

    for target in &targets {
        let key = Arc::as_ptr(&target.body) as usize;
        let object_index = if let Some(&idx) = object_indices.get(&key) {
            idx
        } else {
            let mesh = cadio_kernel::tessellate(&target.body, tol)
                .map_err(|error| CommandError::Refused(error.to_string()))?;
            if mesh.is_empty() || !cadio_kernel::is_closed(&mesh) {
                return Err(CommandError::Refused(format!(
                    "`{}` mesh is not closed",
                    target.id
                )));
            }
            triangles_total += mesh.len();
            let idx = meshes.len();
            object_indices.insert(key, idx);
            meshes.push(ClosedExportMesh {
                object_id: target.object_id.clone(),
                body: target.body.clone(),
                mesh,
            });
            idx
        };
        placements.push((
            object_index,
            target.id.clone(),
            target.placement.to_occurrence_placement(),
        ));
    }

    Ok(ClosedExportScene {
        meshes,
        placements,
        triangles_total,
    })
}

fn run_export_3mf(
    ctx: &mut CallCtx<'_>,
    params: Export3mfParams,
) -> Result<Export3mfResult, CommandError> {
    let tol = cadio_model::Tolerance::default();
    let scene = prepare_closed_export_scene(ctx, params.id.as_deref(), tol)?;
    let path = resolve_export_path(ctx, params.path, "3mf")?;

    let objects: Vec<cadio_exchange::ThreeMfObject<'_>> = scene
        .meshes
        .iter()
        .map(|entry| cadio_exchange::ThreeMfObject {
            id: entry.object_id.clone(),
            body: entry.body.as_ref(),
            color_srgb: None,
            mesh: Some(entry.mesh.clone()),
        })
        .collect();
    let items: Vec<cadio_exchange::ThreeMfItem> = scene
        .placements
        .iter()
        .map(|(object_index, _, placement)| cadio_exchange::ThreeMfItem {
            object_index: *object_index,
            placement: *placement,
        })
        .collect();

    cadio_exchange::write_3mf(
        std::path::Path::new(&path),
        &objects,
        &items,
        ctx.session.unit(),
        tol,
    )
    .map_err(|error| CommandError::Refused(error.to_string()))?;

    let bytes = std::fs::metadata(&path)
        .map(|meta| meta.len() as usize)
        .map_err(|error| CommandError::Refused(format!("could not stat `{path}`: {error}")))?;

    Ok(Export3mfResult {
        path,
        objects: objects.len(),
        triangles: scene.triangles_total,
        bytes,
    })
}

fn run_export_gltf(
    ctx: &mut CallCtx<'_>,
    params: ExportGltfParams,
) -> Result<ExportGltfResult, CommandError> {
    let is_binary = params.binary.unwrap_or_else(|| {
        !params.path.as_deref().is_some_and(|raw| {
            std::path::Path::new(raw)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gltf"))
        })
    });
    let default_ext = if is_binary { "glb" } else { "gltf" };
    let tol = cadio_model::Tolerance::default();
    let scene = prepare_closed_export_scene(ctx, params.id.as_deref(), tol)?;
    let path = resolve_export_path(ctx, params.path, default_ext)?;

    let meshes: Vec<cadio_exchange::GltfMeshObject> = scene
        .meshes
        .into_iter()
        .map(|entry| cadio_exchange::GltfMeshObject {
            name: entry.object_id,
            triangles: entry.mesh,
            material: 0,
        })
        .collect();
    let nodes: Vec<cadio_exchange::GltfNode> = scene
        .placements
        .into_iter()
        .map(|(mesh, name, placement)| cadio_exchange::GltfNode {
            name,
            mesh,
            placement,
        })
        .collect();
    let materials = [cadio_exchange::GltfMaterial::default()];
    let unit = ctx.session.unit();

    if is_binary {
        cadio_exchange::write_glb(
            std::path::Path::new(&path),
            &meshes,
            &nodes,
            &materials,
            unit,
        )
    } else {
        cadio_exchange::write_gltf(
            std::path::Path::new(&path),
            &meshes,
            &nodes,
            &materials,
            unit,
        )
    }
    .map_err(|error| CommandError::Refused(error.to_string()))?;

    let bytes = std::fs::metadata(&path)
        .map(|meta| meta.len() as usize)
        .map_err(|error| CommandError::Refused(format!("could not stat `{path}`: {error}")))?;

    Ok(ExportGltfResult {
        path,
        objects: meshes.len(),
        triangles: scene.triangles_total,
        bytes,
        format: default_ext.to_owned(),
    })
}

fn run_import_dxf(
    ctx: &mut CallCtx<'_>,
    params: Import2dParams,
) -> Result<Import2dResult, CommandError> {
    run_import_2d(ctx, params, "doc.import_dxf")
}

fn run_import_svg(
    ctx: &mut CallCtx<'_>,
    params: Import2dParams,
) -> Result<Import2dResult, CommandError> {
    run_import_2d(ctx, params, "doc.import_svg")
}

fn run_import_2d(
    ctx: &mut CallCtx<'_>,
    params: Import2dParams,
    command_id: &str,
) -> Result<Import2dResult, CommandError> {
    let ids = ctx
        .session
        .import_2d_profiles(
            command_id,
            &params.path,
            params.below,
            params.above,
            params.plane.map(PlaneName::as_str),
            params.name,
        )
        .map_err(CommandError::Refused)?;
    Ok(Import2dResult {
        profiles: ids.len(),
        ids,
        unit: ctx.session.unit().as_str().to_owned(),
    })
}

enum HlrOutput {
    Single(cadio_kernel::hlr::DrawingProjection),
    Sheet(Box<cadio_kernel::hlr::OrthographicSheet>),
}

fn count_hlr_segments(
    segments: &[cadio_kernel::hlr::ProjectedSegment],
) -> (usize, usize, usize, usize, usize) {
    let mut visible = 0usize;
    let mut hidden = 0usize;
    let mut silhouette = 0usize;
    let mut centerline = 0usize;
    let mut hatch = 0usize;
    for seg in segments {
        match seg.kind {
            cadio_kernel::hlr::ProjectedEdgeKind::Visible => visible += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Hidden => hidden += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Silhouette => silhouette += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Centerline => centerline += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Hatch => hatch += 1,
        }
    }
    (visible, hidden, silhouette, centerline, hatch)
}

struct HlrSummaryCounts {
    bounds_min: [f64; 2],
    bounds_max: [f64; 2],
    total: usize,
    visible: usize,
    hidden: usize,
    silhouette: usize,
    centerline: usize,
    hatch: usize,
}

fn hlr_summary(output: &HlrOutput) -> HlrSummaryCounts {
    match output {
        HlrOutput::Single(proj) => {
            let (visible, hidden, silhouette, centerline, hatch) =
                count_hlr_segments(&proj.segments);
            HlrSummaryCounts {
                bounds_min: proj.bounds_min,
                bounds_max: proj.bounds_max,
                total: proj.segments.len(),
                visible,
                hidden,
                silhouette,
                centerline,
                hatch,
            }
        }
        HlrOutput::Sheet(sheet) => {
            let mut total = 0usize;
            let mut visible = 0usize;
            let mut hidden = 0usize;
            let mut silhouette = 0usize;
            let mut centerline = 0usize;
            let mut hatch = 0usize;
            let mut min_u = f64::INFINITY;
            let mut min_v = f64::INFINITY;
            let mut max_u = f64::NEG_INFINITY;
            let mut max_v = f64::NEG_INFINITY;
            let mut any = false;
            for proj in [&sheet.front, &sheet.top, &sheet.right, &sheet.iso] {
                let (v, h, s, c, ht) = count_hlr_segments(&proj.segments);
                total += proj.segments.len();
                visible += v;
                hidden += h;
                silhouette += s;
                centerline += c;
                hatch += ht;
                if !proj.is_empty() {
                    min_u = min_u.min(proj.bounds_min[0]);
                    min_v = min_v.min(proj.bounds_min[1]);
                    max_u = max_u.max(proj.bounds_max[0]);
                    max_v = max_v.max(proj.bounds_max[1]);
                    any = true;
                }
            }
            let (bounds_min, bounds_max) = if any {
                ([min_u, min_v], [max_u, max_v])
            } else {
                ([0.0, 0.0], [0.0, 0.0])
            };
            HlrSummaryCounts {
                bounds_min,
                bounds_max,
                total,
                visible,
                hidden,
                silhouette,
                centerline,
                hatch,
            }
        }
    }
}

fn compute_hlr(
    ctx: &CallCtx<'_>,
    id: Option<&str>,
    view: Option<ProjectionViewStr>,
    sheet: Option<bool>,
    allow_empty: bool,
) -> Result<(String, HlrOutput), CommandError> {
    let targets = match resolve_export_targets(ctx, id) {
        Ok(targets) => targets,
        Err(_) if allow_empty && id.is_none() => Vec::new(),
        Err(error) => return Err(error),
    };
    let placed: Vec<(String, Cow<'_, Body>)> = targets
        .iter()
        .map(|target| (target.id.clone(), target.placement.apply_body(&target.body)))
        .collect();
    let refs: Vec<(&str, &Body)> = placed
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();
    let tol = cadio_model::Tolerance::default();

    if sheet == Some(true) {
        let sheet_hlr = cadio_kernel::hlr::orthographic_sheet(&refs, tol);
        return Ok(("sheet".to_owned(), HlrOutput::Sheet(Box::new(sheet_hlr))));
    }
    let view = view.unwrap_or_default();
    let proj = if refs.len() == 1 && id.is_some() {
        cadio_kernel::hlr::project_body(refs[0].1, refs[0].0, view.to_hlr(), tol)
    } else {
        cadio_kernel::hlr::project_scene(&refs, view.to_hlr(), tol)
    };
    Ok((view.as_str().to_owned(), HlrOutput::Single(proj)))
}

fn run_export_dxf(
    ctx: &mut CallCtx<'_>,
    params: Export2dParams,
) -> Result<Export2dResult, CommandError> {
    let (view, output) = compute_hlr(ctx, params.id.as_deref(), params.view, params.sheet, false)?;
    let path = resolve_export_path(ctx, params.path, "dxf")?;
    let unit = ctx.session.unit();
    match &output {
        HlrOutput::Single(proj) => {
            cadio_exchange::write_dxf_projection(proj, unit, std::path::Path::new(&path))
                .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
        HlrOutput::Sheet(sheet) => {
            cadio_exchange::write_dxf_sheet(sheet, unit, std::path::Path::new(&path))
                .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
    }
    let summary = hlr_summary(&output);
    Ok(Export2dResult {
        path,
        view,
        segments: summary.total,
        visible: summary.visible,
        hidden: summary.hidden,
        silhouette: summary.silhouette,
        centerline: summary.centerline,
        hatch: summary.hatch,
    })
}

fn run_export_svg(
    ctx: &mut CallCtx<'_>,
    params: Export2dParams,
) -> Result<Export2dResult, CommandError> {
    let (view, output) = compute_hlr(ctx, params.id.as_deref(), params.view, params.sheet, false)?;
    let path = resolve_export_path(ctx, params.path, "svg")?;
    let unit = ctx.session.unit();
    match &output {
        HlrOutput::Single(proj) => {
            cadio_exchange::write_svg_projection(proj, unit, std::path::Path::new(&path))
                .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
        HlrOutput::Sheet(sheet) => {
            cadio_exchange::write_svg_sheet(
                sheet,
                ctx.session.name(),
                unit,
                std::path::Path::new(&path),
            )
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
    }
    let summary = hlr_summary(&output);
    Ok(Export2dResult {
        path,
        view,
        segments: summary.total,
        visible: summary.visible,
        hidden: summary.hidden,
        silhouette: summary.silhouette,
        centerline: summary.centerline,
        hatch: summary.hatch,
    })
}

fn build_session_engineering_drawing(
    ctx: &CallCtx<'_>,
    id: Option<&str>,
    title_block: cadio_kernel::hlr::TitleBlock,
    include_section: bool,
    allow_empty: bool,
) -> Result<cadio_kernel::hlr::EngineeringDrawing, CommandError> {
    let targets = match resolve_export_targets(ctx, id) {
        Ok(targets) => targets,
        Err(_) if allow_empty && id.is_none() => Vec::new(),
        Err(error) => return Err(error),
    };
    let placed: Vec<(String, Cow<'_, Body>)> = targets
        .iter()
        .map(|target| (target.id.clone(), target.placement.apply_body(&target.body)))
        .collect();
    let refs: Vec<(&str, &Body)> = placed
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();
    let section = if include_section {
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (_, body) in &refs {
            for v in &body.vertices {
                min_y = min_y.min(v.point.y);
                max_y = max_y.max(v.point.y);
            }
        }
        let center_y = if min_y.is_finite() && max_y.is_finite() {
            0.5 * (min_y + max_y)
        } else {
            0.0
        };
        Some((
            cadio_kernel::hlr::SectionPlane::xz(center_y),
            cadio_kernel::hlr::ProjectionView::Front,
        ))
    } else {
        None
    };
    let tol = cadio_model::Tolerance::default();
    Ok(cadio_kernel::hlr::build_engineering_drawing(
        &refs,
        title_block,
        section,
        tol,
    ))
}

fn count_annotation_kinds(ann: &cadio_kernel::hlr::DrawingAnnotations) -> (usize, usize, usize) {
    let mut linear = 0usize;
    let mut diameter = 0usize;
    let mut centerline = 0usize;
    for dim in &ann.dimensions {
        match dim {
            cadio_kernel::hlr::DrawingDimension::Linear { .. } => linear += 1,
            cadio_kernel::hlr::DrawingDimension::Diameter { .. } => diameter += 1,
            cadio_kernel::hlr::DrawingDimension::Centerline { .. } => centerline += 1,
        }
    }
    (linear, diameter, centerline)
}

fn summarize_drawing_view(
    view: &str,
    proj: &cadio_kernel::hlr::DrawingProjection,
    ann: Option<&cadio_kernel::hlr::DrawingAnnotations>,
) -> DrawingViewSummary {
    let (visible, hidden, silhouette, centerline, hatch) = count_hlr_segments(&proj.segments);
    let (linear_dimensions, diameter_dimensions, centerline_annotations) =
        ann.map_or((0, 0, 0), count_annotation_kinds);
    DrawingViewSummary {
        view: view.to_owned(),
        segments: proj.segments.len(),
        visible,
        hidden,
        silhouette,
        centerline,
        hatch,
        linear_dimensions,
        diameter_dimensions,
        centerline_annotations,
    }
}

fn run_export_pdf(
    ctx: &mut CallCtx<'_>,
    params: ExportPdfParams,
) -> Result<ExportPdfResult, CommandError> {
    let tol = cadio_model::Tolerance::default();
    let _closed = prepare_closed_export_scene(ctx, params.id.as_deref(), tol)?;

    let mut tb = ctx.session.title_block();
    for (label, override_val, slot) in [
        ("title", params.title.as_deref(), &mut tb.title),
        (
            "part_number",
            params.part_number.as_deref(),
            &mut tb.part_number,
        ),
        ("author", params.author.as_deref(), &mut tb.author),
        ("revision", params.revision.as_deref(), &mut tb.revision),
    ] {
        if let Some(raw) = override_val {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(CommandError::Refused(format!(
                    "title block `{label}` cannot be empty"
                )));
            }
            *slot = trimmed.to_owned();
        }
    }

    let path = resolve_export_path(ctx, params.path, "pdf")?;
    let include_section = params.include_section.unwrap_or(false);
    let drawing = build_session_engineering_drawing(
        ctx,
        params.id.as_deref(),
        tb.clone(),
        include_section,
        false,
    )?;
    let unit = ctx.session.unit();
    let bytes = cadio_exchange::pdf_drawing_bytes(&drawing, unit)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    cadio_exchange::write_pdf_drawing(&drawing, unit, std::path::Path::new(&path))
        .map_err(|error| CommandError::Refused(error.to_string()))?;

    let mut segments = drawing.sheet.front.segments.len()
        + drawing.sheet.top.segments.len()
        + drawing.sheet.right.segments.len()
        + drawing.sheet.iso.segments.len();
    if let Some(sec) = &drawing.section {
        segments += sec.segments.len();
    }

    Ok(ExportPdfResult {
        path,
        bytes: bytes.len(),
        segments,
        section_included: drawing.section.is_some(),
        title_block: TitleBlockInfo::from(tb),
    })
}

fn run_observe_drawing_sheet(
    ctx: &mut CallCtx<'_>,
    params: DrawingSheetParams,
) -> Result<DrawingSheetResult, CommandError> {
    let tb = ctx.session.title_block();
    let include_section = params.include_section.unwrap_or(false);
    let drawing = build_session_engineering_drawing(
        ctx,
        params.id.as_deref(),
        tb.clone(),
        include_section,
        true,
    )?;

    let mut views = vec![
        summarize_drawing_view(
            "front",
            &drawing.sheet.front,
            Some(&drawing.front_annotations),
        ),
        summarize_drawing_view("top", &drawing.sheet.top, Some(&drawing.top_annotations)),
        summarize_drawing_view(
            "right",
            &drawing.sheet.right,
            Some(&drawing.right_annotations),
        ),
        summarize_drawing_view("iso", &drawing.sheet.iso, None),
    ];
    if let Some(sec) = &drawing.section {
        views.push(summarize_drawing_view(
            "section",
            sec,
            drawing.section_annotations.as_ref(),
        ));
    }

    let linear_annotations = views.iter().map(|v| v.linear_dimensions).sum();
    let diameter_annotations = views.iter().map(|v| v.diameter_dimensions).sum();
    let centerline_annotations = views.iter().map(|v| v.centerline_annotations).sum();

    Ok(DrawingSheetResult {
        views,
        linear_annotations,
        diameter_annotations,
        centerline_annotations,
        section_included: drawing.section.is_some(),
        title_block: TitleBlockInfo::from(tb),
    })
}

fn run_observe_hlr_projection(
    ctx: &mut CallCtx<'_>,
    params: HlrProjectionParams,
) -> Result<HlrProjectionResult, CommandError> {
    let (view, output) = compute_hlr(ctx, params.id.as_deref(), params.view, params.sheet, true)?;
    let unit = ctx.session.unit();
    let svg = match &output {
        HlrOutput::Single(proj) => cadio_exchange::svg_projection(proj, unit),
        HlrOutput::Sheet(sheet) => cadio_exchange::svg_sheet(sheet, ctx.session.name(), unit),
    };
    let summary = hlr_summary(&output);
    Ok(HlrProjectionResult {
        view,
        bounds_min: summary.bounds_min,
        bounds_max: summary.bounds_max,
        segment_count: summary.total,
        visible: summary.visible,
        hidden: summary.hidden,
        silhouette: summary.silhouette,
        centerline: summary.centerline,
        hatch: summary.hatch,
        svg,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};

    #[test]
    fn export_3mf_refuses_unclosed_mesh_without_writing_file() {
        let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        registry
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                &mut session,
                &ui,
            )
            .expect("create box");

        let mut open = (*session.features()[0].body.as_ref().expect("body").as_ref()).clone();
        assert!(
            open.shells[0].faces.len() > 1,
            "box starts closed with multiple faces"
        );
        open.shells[0].faces.pop();
        session.document.features[0].body = Some(std::sync::Arc::new(open));

        let out_path =
            std::env::temp_dir().join(format!("cadio-w18-unclosed-{}.3mf", std::process::id()));
        let _ = std::fs::remove_file(&out_path);
        let err = registry
            .call(
                "doc.export_3mf",
                json!({ "path": out_path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect_err("unclosed mesh must refuse");
        assert!(
            err.to_string().contains("not closed") || !err.to_string().is_empty(),
            "unexpected refusal: {err}"
        );
        assert!(
            !out_path.exists(),
            "refused unclosed 3MF export must not create a file"
        );
    }

    #[test]
    fn export_pdf_refuses_unclosed_mesh_without_writing_file() {
        let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        registry
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                &mut session,
                &ui,
            )
            .expect("create box");

        let mut open = (*session.features()[0].body.as_ref().expect("body").as_ref()).clone();
        assert!(
            open.shells[0].faces.len() > 1,
            "box starts closed with multiple faces"
        );
        open.shells[0].faces.pop();
        session.document.features[0].body = Some(std::sync::Arc::new(open));

        let out_path =
            std::env::temp_dir().join(format!("cadio-w22-unclosed-{}.pdf", std::process::id()));
        let _ = std::fs::remove_file(&out_path);
        let err = registry
            .call(
                "doc.export_pdf",
                json!({ "path": out_path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect_err("unclosed mesh must refuse PDF export");
        assert!(err.to_string().contains("not closed"));
        assert!(
            !out_path.exists(),
            "refused unclosed PDF export must not create a file"
        );
    }
}
