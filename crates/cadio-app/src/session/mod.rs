//! Document state, undo, and the read-only interface snapshot a command may
//! observe. No windowing type appears in this module tree on purpose.

use std::collections::BTreeMap;

use cadio_model::{Unit, commands::CUT};
use cadio_viewer::{CameraState, NamedView, Pick, PickFilter, Selection, Viewport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod booleans;
pub mod brep_scope;
pub mod builtin;
pub mod command;
mod custom_features;
pub mod design;
mod design_source;
pub mod display;
pub mod display_instancing;
mod document;
pub mod drawing;
pub mod drawing_polish;
pub mod driver;
mod features;
mod finishes;
pub mod fixture;
mod focus_params;
mod history;
mod imports;
mod interference;
mod linked_assemblies;
pub mod links;
mod mates;
mod occurrences;
mod parameters;
mod pending;
mod placement;
mod profiles;
mod recipes;
mod selection;
mod snapshot;
use placement::compose_occurrence_placements;
pub mod m4;
pub mod m5;
mod mass;
pub mod mate_solver;
pub mod measure;
pub mod params;
pub mod partition;
pub mod plan;
mod primitives;
mod scene;

pub mod program;
pub(crate) mod projection;
pub mod rebuild;
pub mod rebuild_cache;
pub mod sheet_metal;
pub mod sketch3d;
pub mod sketch_constraints;
mod stress_overlay;
mod surface_diagnostics;
pub mod weldment;

pub use builtin::builtin;
pub use command::{
    CallCtx, CallOutcome, Command, CommandError, Group, ParamCheck, Registry, Requirement,
};
pub use linked_assemblies::*;
pub use m4::{DatumGeometry, TangentChainObservation};
pub use m5::{
    HealResult, HealRuleStatsSummary, RecognizedFeatureEntry, RecognizedFeaturesInfo,
    body_is_closed, body_open_edges,
};
pub use measure::{
    MeasureDetail, MeasureReport, PlanarFaceFrame, SketchFaceTarget, derive_topology_anchor,
};
pub use program::ProgramError;
pub use rebuild::{
    EvaluatedDocument, MAX_REBUILD_DELAY_MS, RebuildCompletion, RebuildError, RebuildPhase,
    RebuildProgress, RebuildScheduler, RebuildSink, replay_document_cancellable,
};
use selection::apply_radial_explode;
pub use sketch3d::*;
pub use snapshot::*;
pub use stress_overlay::{StressHeatmapOverlay, StressHeatmapVertex};
pub use surface_diagnostics::{
    CurvatureCombConfig, CurvatureCombMetric, CurvatureCombOverlay, CurvatureCombSamplePoint,
    CurvatureCombStrandOverlay, ZebraAxis, ZebraConfig,
};

/// What the document's content came from. The desktop shell reads this to label
/// the document honestly: fixture geometry is labelled as such, and a kernel body
/// is labelled with the evidence level its capabilities actually have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Nothing is drawn yet. An empty document is not "fixture geometry": it has no
    /// geometry, and saying otherwise told a person their empty document was fake.
    Empty,
    /// Every body was built by the kernel.
    Kernel,
    /// Geometry authored in code for shell development, not read from a file.
    Fixture,
    /// A document holding both, which is what a document looks like while the
    /// kernel gains capabilities and the fixture is still used for the rest.
    Mixed,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Empty => "empty",
            Source::Kernel => "kernel",
            Source::Fixture => "fixture",
            Source::Mixed => "kernel + fixture",
        }
    }
}

/// How the sheet presents the model. A look, not a document fact: it changes
/// nothing about the bodies and is not an undo step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DisplayStyle {
    /// Faces only, no edge lines.
    Shaded,
    /// Faces and their visible edges.
    #[default]
    ShadedEdges,
    /// Edges only, the way a wireframe drawing reads.
    Wireframe,
    /// Faces drawn translucent, still depth-tested: the nearest surface wins, so nothing behind it
    /// is blended over it. What it is not: physically transparent, and not a way to see a far edge
    /// through a near face — that needed the depth test abandoned, and abandoning it made a
    /// near face read as smaller than a far one (`docs/adr/0027-see-through-is-a-drawing-convention.md`).
    SeeThrough,
}

impl DisplayStyle {
    pub fn label(self) -> &'static str {
        match self {
            DisplayStyle::Shaded => "shaded",
            DisplayStyle::ShadedEdges => "shaded_edges",
            DisplayStyle::Wireframe => "wireframe",
            DisplayStyle::SeeThrough => "see_through",
        }
    }

    /// Whether the faces are drawn translucent and the hidden edges with them.
    pub fn see_through(self) -> bool {
        matches!(self, DisplayStyle::SeeThrough)
    }

    /// What geometry the sheet paints in this style.
    pub fn paints_faces(self) -> bool {
        !matches!(self, DisplayStyle::Wireframe)
    }

    pub fn paints_edges(self) -> bool {
        !matches!(self, DisplayStyle::Shaded)
    }

    /// What a pointer may pick while the sheet looks like this. A face that is
    /// not painted is not pickable: a click has to be able to land on what a
    /// person can see.
    pub fn pick_filter(self) -> cadio_viewer::PickFilter {
        match self {
            DisplayStyle::Wireframe => cadio_viewer::PickFilter::Edges,
            DisplayStyle::Shaded => cadio_viewer::PickFilter::Faces,
            DisplayStyle::ShadedEdges | DisplayStyle::SeeThrough => cadio_viewer::PickFilter::Both,
        }
    }
}

/// Viewport studio shading material preset. A display-only look, not a document
/// fact: it changes nothing about the bodies and is not an undo step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaterialPreset {
    #[default]
    Clay,
    Aluminum,
    Slate,
    Acrylic,
    BrushedAluminum,
    AnodizedBlack,
    CarbonFiber,
    MatteAbs,
    KnurledSteel,
    RubberGrip,
}

impl MaterialPreset {
    pub fn label(self) -> &'static str {
        match self {
            MaterialPreset::Clay => "clay",
            MaterialPreset::Aluminum => "aluminum",
            MaterialPreset::Slate => "slate",
            MaterialPreset::Acrylic => "acrylic",
            MaterialPreset::BrushedAluminum => "brushed_aluminum",
            MaterialPreset::AnodizedBlack => "anodized_black",
            MaterialPreset::CarbonFiber => "carbon_fiber",
            MaterialPreset::MatteAbs => "matte_abs",
            MaterialPreset::KnurledSteel => "knurled_steel",
            MaterialPreset::RubberGrip => "rubber_grip",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "clay" => Some(Self::Clay),
            "aluminum" => Some(Self::Aluminum),
            "slate" => Some(Self::Slate),
            "acrylic" => Some(Self::Acrylic),
            "brushed_aluminum" | "brushed-aluminum" => Some(Self::BrushedAluminum),
            "anodized_black" | "anodized-black" => Some(Self::AnodizedBlack),
            "carbon_fiber" | "carbon-fiber" => Some(Self::CarbonFiber),
            "matte_abs" | "matte-abs" => Some(Self::MatteAbs),
            "knurled_steel" | "knurled-steel" => Some(Self::KnurledSteel),
            "rubber_grip" | "rubber-grip" => Some(Self::RubberGrip),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Feature {
    pub id: String,
    pub name: String,
    pub suppressed: bool,
    /// Hidden from the viewport because something else stands for it.
    ///
    /// A definition an assembly places is not drawn at its own coordinates — the instances are —
    /// but it is still in the model, so it is hidden rather than suppressed: a suppression is a
    /// person saying "not in this document", and the bill of materials honours that, while a
    /// definition behind an instance is very much in it.
    #[serde(default)]
    pub hidden: bool,
    /// Edge length of the fixture cube, in world units.
    pub size: f32,
    /// A top-edge fillet: one convex edge between the top face and a wall, rounded.
    pub top_fillet: Option<TopFillet>,
    /// The four top edges rounded, by radius. A box either has this or a `top_fillet`, not both:
    /// they are different closures over the same edges.
    #[serde(default)]
    pub four_edge: Option<f64>,
    /// The fillet on this feature, when it has one.
    ///
    /// It belongs to the feature rather than to a separate record: a fillet is not a
    /// body of its own, and an edit to the feature's parameters must not quietly undo it.
    #[serde(default)]
    pub fillet: Option<Fillet>,
    /// Whether this feature states geometry at all.
    ///
    /// A record can state intent rather than a shape — a fit says two parts must land in a gap —
    /// and such a record must not be drawn as a fixture body or counted as one: it has no body
    /// because it has no shape, not because the shell is drawing a placeholder for it.
    #[serde(default = "default_geometry")]
    pub geometry: bool,
    /// The body the kernel built for this feature, when it built one.
    ///
    /// `None` means the feature is fixture geometry: a shape the shell draws so
    /// the viewport can be developed before modelling exists. The distinction is
    /// visible everywhere it matters, starting with [`Source`].
    ///
    /// Not serialised: precise geometry is not a presentation payload, and a
    /// document's saved form records the commands that built it.
    #[serde(skip)]
    #[schemars(skip)]
    pub body: Option<std::sync::Arc<cadio_model::Body>>,
    /// How to build the body again. A feature is a command with parameters; the
    /// body above is only a cache. See `docs/adr/0008`.
    #[schemars(skip)]
    pub recipe: Option<Recipe>,
    /// Where the body sits. Not a kernel concern: see `docs/adr/0009`.
    #[serde(default)]
    pub placement: Placement,
    /// Persistent 2D geometric/dimensional constraints attached to a `doc.create_profile` feature.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch_constraints: Vec<sketch_constraints::SketchConstraint>,
    /// Resolved construction datum plane or axis payload when `geometry == false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<DatumGeometry>,
}

/// Every command a feature's recipe can be, and the parameters that command reads.
///
/// One table for two jobs: `set_params` refuses a name that is not here, and a test
/// compares it with each command's own schema — in both directions — so a recipe command
/// whose numbers cannot be edited, or a name that no command has, is a red test rather than
/// a panel that offers a row whose edit is refused.
const RECIPE_PARAMS: &[(&str, &[&str])] = &[
    (
        cadio_model::commands::CREATE_BODY,
        &["width", "height", "below", "above", "plane"],
    ),
    ("doc.create_slot", &["length", "width", "height", "plane"]),
    ("doc.create_cylinder", &["radius", "height"]),
    (
        "doc.torus",
        &["major_radius", "minor_radius", "inner_radius"],
    ),
    (
        "doc.cut_hole",
        &[
            "width", "height", "below", "above", "hole_x", "hole_y", "radius",
        ],
    ),
    (
        "doc.union_rod",
        &[
            "width", "height", "below", "above", "hole_x", "hole_y", "radius", "reach",
        ],
    ),
    (
        "doc.revolve",
        &["inner", "outer", "top", "height", "axis", "angle"],
    ),
    (
        cadio_model::commands::CREATE_PROFILE,
        &[
            "points",
            "arcs",
            "dimensions",
            "projections",
            "holes",
            "width",
            "height",
            "below",
            "above",
            "plane",
        ],
    ),
];

fn boolean_params(recipe: &Recipe) -> Result<cadio_model::commands::BooleanParams, String> {
    serde_json::from_value(recipe.params.clone()).map_err(|e| e.to_string())
}

/// A feature states geometry unless its record says otherwise.
fn default_geometry() -> bool {
    true
}

/// Everything a drawn outline is defined by: its points, its holes, its size and its depth.
///
/// One struct rather than eight arguments, so a caller cannot swap two lengths and get a
/// body that is merely wrong.
pub struct DrawnProfile {
    pub points: Vec<[f64; 2]>,
    /// The segments that bulge: `after` is the index of the point the arc starts at, and
    /// `through` is a point it passes through.
    pub arcs: Vec<(usize, [f64; 2])>,
    /// The dimensions it is pulled to: which segment, `length` or `radius`, and the number.
    pub dimensions: Vec<(usize, String, f64)>,
    pub projections: Vec<cadio_model::sketch::ProfileProjection>,
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Zero means the width the points span.
    pub width: f64,
    /// Zero means the height the points span.
    pub height: f64,
    pub plane: Option<String>,
    pub below: f64,
    pub above: f64,
    /// How far the plane sits along its own normal; zero is the plane through the origin.
    pub at: f64,
}

/// One bulging segment of a drawn outline, as `observe.sketch` reports it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchArc {
    /// The point the arc starts at, counted from zero.
    pub after: usize,
    /// A point it passes through.
    pub through: [f64; 2],
}

/// Extracted profile state returned when opening an existing `doc.create_profile`
/// feature for interactive sketch editing (`sketch.edit`).
#[derive(Clone, Debug, PartialEq)]
pub struct SketchEditData {
    pub id: String,
    pub plane: String,
    pub at: f64,
    pub depth: f64,
    pub points: Vec<[f64; 2]>,
    pub arcs: Vec<SketchArc>,
}

/// One colliding body pair reported by pairwise interference evaluation.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClashPair {
    pub a: String,
    pub b: String,
    /// The shared volume this pair holds.
    pub overlap: f64,
    /// The grid spacing the measurement came from, or the tolerance of an exact one.
    pub resolution: f64,
    /// Grid samples that fell inside both bodies; zero when the volume is exact.
    pub samples: usize,
    /// The shared volume as the exact B-Rep intersection measured it, in model units cubed. It
    /// equals `overlap` unless the exact route fell back to the grid.
    #[serde(default)]
    pub overlap_volume: f64,
    /// Whether the B-Rep intersection refused the pair and the grid estimate answered instead.
    #[serde(default)]
    pub fallback_used: bool,
}

/// Summary of pairwise interference evaluation across active bodies.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClashReport {
    pub clashes: Vec<ClashPair>,
    pub entities: Vec<String>,
}

/// One dimension a drawn outline is pulled to, as `observe.sketch` reports it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct SketchDimension {
    pub segment: usize,
    /// `length` or `radius`.
    pub kind: String,
    pub value: f64,
}

/// A drawn outline, read-only.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct SketchReport {
    pub id: String,
    pub name: String,
    /// How many points the loop has, which is also how many segments it has.
    pub points: usize,
    pub arcs: Vec<SketchArc>,
    pub dimensions: Vec<SketchDimension>,
    /// The area the loop bounds, in the document's unit squared.
    pub area: f64,
    /// Canonical solver DOF status (`under_constrained`, `well_constrained`, `over_constrained`, or `inconsistent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint_status: Option<String>,
    /// Remaining degrees of freedom reported by the 2D geometric constraint solver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dof: Option<usize>,
    /// Jacobian rank of the active constraint system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<usize>,
    /// Minimal conflicting constraint indices when the system is inconsistent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicting_constraints: Vec<usize>,
    /// Redundant constraint indices when the system is over-constrained.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redundant_constraints: Vec<usize>,
}

/// The numbers a body of revolution is defined by.
#[derive(Clone, Debug)]
pub struct Revolve {
    /// Signed sweep angle in degrees.
    pub angle: f64,
    /// The radius of the bore.
    pub inner: f64,
    /// The outer radius at the foot.
    pub outer: f64,
    /// The outer radius at the top; zero means the same as `outer`.
    pub top: f64,
    pub height: f64,
    /// The axis to turn about: `x`, `y` or `z`; absent means z.
    pub axis: Option<String>,
}

/// A top-edge fillet on a swept prism: which edge, and how far it reaches.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct TopFillet {
    /// The profile segment whose top edge is rounded, from zero in the outline's order.
    pub segment: usize,
    pub radius: f64,
}

/// A fillet on a feature: a radius, and the edges it was put on.
///
/// `edges: None` means every vertical edge of the body. Indices name entries of
/// [`cadio_kernel::fillet::vertical_edges`], which is what a pick in the viewport
/// resolves to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fillet {
    pub radius: f64,
    #[serde(default)]
    pub edges: Option<Vec<usize>>,
}

/// Where a feature's body sits in the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Degrees about the world z axis, applied first.
    #[serde(default)]
    pub spin: f64,
    /// Degrees about the world x axis, applied after the spin — the tilt that lays a
    /// part on its side.
    #[serde(default)]
    pub tilt: f64,
    /// Degrees about the world y axis, applied last — the roll that stands a part up.
    #[serde(default)]
    pub roll: f64,
}

impl Placement {
    /// A placement from degrees, normalised so a turn past half a circle reads as its
    /// own negative — which is what a person means by -90.
    pub fn from_degrees(x: f64, y: f64, z: f64, spin: f64, tilt: f64, roll: f64) -> Self {
        Self {
            x,
            y,
            z,
            spin,
            tilt,
            roll,
        }
        .normalised()
    }

    /// The same orientation with every angle in (-180, 180].
    pub fn normalised(&self) -> Self {
        let wrap = |angle: f64| ((angle + 180.0).rem_euclid(360.0)) - 180.0;
        Self {
            spin: wrap(self.spin),
            tilt: wrap(self.tilt),
            roll: wrap(self.roll),
            ..*self
        }
    }

    pub fn at(x: f64, y: f64, z: f64) -> Self {
        Self {
            x,
            y,
            z,
            spin: 0.0,
            tilt: 0.0,
            roll: 0.0,
        }
    }

    /// The placed position of a point in the body's own frame.
    ///
    /// Three angles in a stated order: spin about z, then tilt about x, then roll about
    /// y, then the translation. The order is part of the meaning — the same three
    /// numbers in another order are another orientation — so it is written here and in
    /// ADR 0009 rather than left to whichever product happens to be computed first.
    pub fn apply(&self, point: cadio_model::Point3) -> cadio_model::Point3 {
        let (sz, cz) = self.spin.to_radians().sin_cos();
        let (sx, cx) = self.tilt.to_radians().sin_cos();
        let (sy, cy) = self.roll.to_radians().sin_cos();

        // spin about z
        let (mut x, mut y, mut z) = (
            point.x * cz - point.y * sz,
            point.x * sz + point.y * cz,
            point.z,
        );
        // tilt about x
        let (y1, z1) = (y * cx - z * sx, y * sx + z * cx);
        y = y1;
        z = z1;
        // roll about y
        let (x2, z2) = (x * cy + z * sy, -x * sy + z * cy);
        x = x2;
        z = z2;

        cadio_model::Point3::new(x + self.x, y + self.y, z + self.z)
    }

    pub(crate) fn apply_plane(&self, plane: cadio_model::Plane) -> cadio_model::Plane {
        let origin = self.apply(plane.origin);
        cadio_model::Plane::new(
            origin,
            self.apply(plane.origin + plane.normal) - origin,
            self.apply(plane.origin + plane.x_axis) - origin,
        )
    }

    /// Convert to the engineering model's canonical occurrence placement.
    pub fn to_occurrence_placement(self) -> cadio_model::OccurrencePlacement {
        cadio_model::OccurrencePlacement {
            x: self.x,
            y: self.y,
            z: self.z,
            spin: self.spin,
            tilt: self.tilt,
            roll: self.roll,
        }
    }

    /// Apply this placement to a `Body` in `spin (Z) -> tilt (X) -> roll (Y) -> translate` order.
    pub fn apply_body<'a>(
        &self,
        body: &'a cadio_model::Body,
    ) -> std::borrow::Cow<'a, cadio_model::Body> {
        let occ = self.to_occurrence_placement();
        if occ.x == 0.0
            && occ.y == 0.0
            && occ.z == 0.0
            && occ.spin == 0.0
            && occ.tilt == 0.0
            && occ.roll == 0.0
        {
            return std::borrow::Cow::Borrowed(body);
        }
        let mut placed = body.clone();
        if occ.spin != 0.0 {
            placed = placed.rotated_about(cadio_model::Axis::Z, occ.spin);
        }
        if occ.tilt != 0.0 {
            placed = placed.rotated_about(cadio_model::Axis::X, occ.tilt);
        }
        if occ.roll != 0.0 {
            placed = placed.rotated_about(cadio_model::Axis::Y, occ.roll);
        }
        if occ.x != 0.0 || occ.y != 0.0 || occ.z != 0.0 {
            placed = placed.translated([occ.x, occ.y, occ.z]);
        }
        std::borrow::Cow::Owned(placed)
    }

    /// Invert `apply_body`, transforming a world-frame `Body` back into this placement's local frame.
    pub fn unapply_body<'a>(
        &self,
        body: &'a cadio_model::Body,
    ) -> std::borrow::Cow<'a, cadio_model::Body> {
        let occ = self.to_occurrence_placement();
        if occ.x == 0.0
            && occ.y == 0.0
            && occ.z == 0.0
            && occ.spin == 0.0
            && occ.tilt == 0.0
            && occ.roll == 0.0
        {
            return std::borrow::Cow::Borrowed(body);
        }
        let mut local = body.clone();
        if occ.x != 0.0 || occ.y != 0.0 || occ.z != 0.0 {
            local = local.translated([-occ.x, -occ.y, -occ.z]);
        }
        if occ.roll != 0.0 {
            local = local.rotated_about(cadio_model::Axis::Y, -occ.roll);
        }
        if occ.tilt != 0.0 {
            local = local.rotated_about(cadio_model::Axis::X, -occ.tilt);
        }
        if occ.spin != 0.0 {
            local = local.rotated_about(cadio_model::Axis::Z, -occ.spin);
        }
        std::borrow::Cow::Owned(local)
    }
}

/// A part seen in a position, as the model states it.
///
/// The session reads it out of the feature's own recipe, because that record is how an
/// occurrence persists, replays and diffs:
/// `doc.occurrence { definition, x, y, z, spin, tilt, roll, quantity }`.
pub use cadio_model::Occurrence;

/// One line of the bill of materials: a definition, how many of it the document holds,
/// and what they add up to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BomRow {
    /// The definition's identity, which is what the occurrences name.
    pub definition: String,
    /// The definition's name, as the tree shows it.
    pub name: String,
    /// The occurrences' quantities added up.
    pub quantity: i64,
    /// The document's unit, which the volume and the area are written in.
    pub unit: String,
    /// Every instance's volume added up, in the document's unit cubed.
    pub volume: Option<f64>,
    /// Every instance's area added up, in the document's unit squared.
    pub area: Option<f64>,
    pub mass_unavailable: Option<String>,
    /// The external file this part is read from, when it is not this document's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// The configuration requested by the component link, when explicitly selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_configuration: Option<String>,
    /// The label the part carries where it is defined, when that is not its row name here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_label: Option<String>,
    /// Structural profile designation for weldment cut-list rows (e.g. `"SHS 40x40x3"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Cut length in millimetres for weldment cut-list rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_length_mm: Option<f64>,
    /// Canonical start end-treatment for weldment cut-list rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_treatment: Option<String>,
    /// Canonical end end-treatment for weldment cut-list rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_treatment: Option<String>,
    /// Computed mass in grams for weldment cut-list rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_g: Option<f64>,
}

/// The command and parameters a feature is rebuilt from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    /// Runtime evidence travels with the candidate geometry, including undo
    /// and dependent rebuilds. The program itself stores only the source path.
    #[serde(skip)]
    inputs: std::sync::Arc<[imports::Input]>,
    pub command: String,
    pub params: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    direct_edits: Vec<m5::DirectEdit>,
}

impl Recipe {
    fn is_boolean(&self) -> bool {
        matches!(self.command.as_str(), cadio_model::commands::BOOLEAN | CUT)
    }

    pub fn new(command: impl Into<String>, params: serde_json::Value) -> Self {
        Self {
            command: command.into(),
            params,
            inputs: Default::default(),
            direct_edits: Vec::new(),
        }
    }
}

impl Feature {
    /// How many faces the feature has, when the kernel built it.
    pub fn face_count(&self) -> Option<usize> {
        self.body.as_ref().map(|body| body.face_count())
    }

    pub fn edge_count(&self) -> Option<usize> {
        self.body.as_ref().map(|body| body.edges.len())
    }

    pub fn vertex_count(&self) -> Option<usize> {
        self.body.as_ref().map(|body| body.vertices.len())
    }

    /// Where the feature's body balances and how it resists turning, when the kernel can measure
    /// them: exact for a body of planar faces, absent for a body with a curved face, which has no
    /// polyhedral decomposition. One call, because both come from the same walk over the faces.
    pub fn moments(&self) -> Option<([f64; 3], [[f64; 3]; 3])> {
        let body = self.body.as_ref()?;
        let measured = cadio_kernel::mass::moments(body.as_ref()).ok()?;
        Some((
            [
                measured.centroid.x,
                measured.centroid.y,
                measured.centroid.z,
            ],
            measured.inertia,
        ))
    }

    /// The part this feature is an occurrence of, when it is one.
    pub fn occurrence(&self) -> Option<Occurrence> {
        let recipe = self.recipe.as_ref()?;
        if recipe.command != cadio_model::commands::OCCURRENCE {
            return None;
        }
        Occurrence::from_params(&recipe.params).ok()
    }

    fn occurrence_definition(&self) -> Option<&str> {
        let recipe = self.recipe.as_ref()?;
        if recipe.command != cadio_model::commands::OCCURRENCE {
            return None;
        }
        recipe.params.get("definition")?.as_str()
    }
}

/// A feature being built, before it is part of the document.
///
/// Preview moves these numbers and nothing else: the document, its revision and
/// the undo history stay as they were until the feature is committed, which is
/// what lets a person change their mind for free.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// The evaluated recipe, including the sources used to build this preview.
    pub recipe: Recipe,
    /// The body built from those parameters, if the last build succeeded.
    pub body: Option<std::sync::Arc<cadio_model::Body>>,
    /// Why the last build failed, if it did. The preview keeps the last body it
    /// had and reports this, so a person sees the reason and the model together.
    pub error: Option<String>,
}

impl Pending {
    /// The pending feature's numbers, keyed as the command's parameters are.
    pub fn values(&self) -> serde_json::Value {
        self.recipe.params.clone()
    }

    /// What a panel calls this operation.
    pub fn label(&self) -> &str {
        &self.recipe.command
    }

    /// The length a panel shows for this preview: how far the body runs along the
    /// profile normal. One number, because a panel row needs one number.
    pub fn size(&self) -> f32 {
        self.recipe
            .params
            .get("above")
            .or_else(|| self.recipe.params.get("height"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0) as f32
    }
}

/// The size range a fixture body may take, in world units.
pub const SIZE_RANGE: std::ops::RangeInclusive<f32> = 0.05..=20.0;

/// The identity a preview body carries while it is not yet in the document.
pub const PENDING_ID: &str = "pending";

/// Evaluated scalar parameter and binding tables returned by `Session::apply_parameter_changes`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EvaluatedParameters {
    pub parameters: std::collections::BTreeMap<String, f64>,
    pub bindings: std::collections::BTreeMap<String, f64>,
}

/// The document as one undo step sees it. Feature numbering is part of the
/// snapshot, so undo rolls it back with the document and ids are never reused
/// by anything else.
#[derive(Clone, Debug, PartialEq)]
struct Document {
    id: cadio_model::DocumentId,
    name: String,
    /// Dock widths this document remembers, if it has been arranged.
    layout: Option<cadio_model::document::Layout>,
    /// The unit this document's numbers are written in. It is part of the undo
    /// snapshot because it changes what a bare number means, so undoing a unit
    /// change must bring the old meaning back.
    units: Unit,
    source: Source,
    features: Vec<Feature>,
    /// Design statements that edit a feature name the same entity in this document.
    feature_aliases: std::collections::BTreeMap<String, String>,
    next_feature: u32,
    parameters: std::collections::BTreeMap<String, String>,
    bindings: std::collections::BTreeMap<String, String>,
    configurations: std::collections::BTreeMap<String, cadio_model::Configuration>,
    active_configuration: Option<String>,
    evaluated_parameters: std::collections::BTreeMap<String, f64>,
    evaluated_bindings: std::collections::BTreeMap<String, f64>,
    authored_rust_source: Option<String>,
    ast_bindings: Option<cadio_design::AstBindingMap>,
    declared_params: Vec<cadio_design::DeclaredParam>,
    mates: Vec<cadio_model::mate::AssemblyMate>,
    solved_mates: Option<cadio_model::mate::SolvedMateTree>,
    base_placements: std::collections::BTreeMap<String, cadio_model::OccurrencePlacement>,
    subassemblies: Vec<cadio_model::SubassemblyRef>,
    title_block: cadio_kernel::hlr::TitleBlock,
    /// Production drawing sheets this document states, by name. Part of the undo snapshot: a
    /// sheet a person authored is document state, not interface state.
    drawing_sheets: std::collections::BTreeMap<String, cadio_model::drawing::DrawingSheet>,
    /// Custom feature instances persisted alongside their lowered program records.
    custom_features: Vec<cadio_model::CustomFeatureInstance>,
    /// Persisted per-entity material assignments (entity id -> preset or loaded pack name).
    entity_materials: std::collections::BTreeMap<String, String>,
    /// Persisted semantic weld callouts (AWS A2.4 / ISO 2553).
    weld_callouts: Vec<cadio_model::WeldCallout>,
    /// Tracks which ends `(start_is_butt, end_is_butt)` of a structural member were butt-trimmed.
    weld_butt_ends: std::collections::BTreeMap<String, (bool, bool)>,
    /// Persisted sheet metal flange/bend graphs keyed by feature ID (part of undo snapshots).
    sheet_metals: std::collections::BTreeMap<String, cadio_model::SheetMetalModel>,
    sketches_3d: std::collections::BTreeMap<String, cadio_model::Sketch3D>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            id: cadio_model::DocumentId::new("document")
                .unwrap_or_else(|e| panic!("constant document id invalid: {e}")),
            name: "Untitled document".to_owned(),
            layout: None,
            units: Unit::Millimetre,
            source: Source::Fixture,
            features: Vec::new(),
            feature_aliases: std::collections::BTreeMap::new(),
            next_feature: 1,
            parameters: std::collections::BTreeMap::new(),
            bindings: std::collections::BTreeMap::new(),
            configurations: std::collections::BTreeMap::new(),
            active_configuration: None,
            evaluated_parameters: std::collections::BTreeMap::new(),
            evaluated_bindings: std::collections::BTreeMap::new(),
            authored_rust_source: None,
            ast_bindings: None,
            declared_params: Vec::new(),
            mates: Vec::new(),
            solved_mates: None,
            base_placements: std::collections::BTreeMap::new(),
            subassemblies: Vec::new(),
            title_block: cadio_kernel::hlr::TitleBlock::default(),
            drawing_sheets: std::collections::BTreeMap::new(),
            custom_features: Vec::new(),
            entity_materials: std::collections::BTreeMap::new(),
            weld_callouts: Vec::new(),
            weld_butt_ends: std::collections::BTreeMap::new(),
            sheet_metals: std::collections::BTreeMap::new(),
            sketches_3d: std::collections::BTreeMap::new(),
        }
    }
}

pub struct Session {
    primitives: primitives::PrimitiveBodies,
    document: Document,
    undo: Vec<history::Checkpoint>,
    /// Whether the operator asked the agent channel to stop before its next command. A boundary, not
    /// an interrupt: a command already inside the kernel is not cancelled.
    stop_requested: bool,
    /// What the window should do with its agent channel: open it, close it, or nothing.
    agent_requested: Option<bool>,
    /// The drawn scene, kept until what it depends on changes. `None` until the first frame.
    scene_cache: std::cell::RefCell<Option<scene::CachedScene>>,
    /// Cached body-local mass properties keyed by `Arc<Body>` identity.
    mass_cache: mass::BodyMassCache,
    /// Cached interfering entity IDs keyed by scene + clash highlight state.
    clash_cache: std::cell::RefCell<Option<(u64, Vec<String>)>>,
    /// Scope `(model_key, a, b)` from the last `observe.clash` highlight evaluation so edits clear stale highlights.
    clash_eval: Option<(u64, Option<String>, Option<String>)>,
    redo: Vec<history::Checkpoint>,
    revision: u64,
    dirty: bool,
    view: ViewState,
    pending: Option<Pending>,
    /// An edit group, so a drag is one undo step. See `begin_edit`.
    editing: bool,
    edit_snapshot: bool,
    edit_dirty: bool,
    /// How many features the model includes, from the front. Everything after
    /// it is rolled back: still in the document, still undoable, not computed.
    /// Never past the end, so a new feature is always visible.
    rollback: usize,
    /// The authored history: what this session was asked to change, and what it
    /// created. This is the document's saved form; view and selection are not
    /// here because they cannot be replayed from text.
    program: Vec<cadio_model::Record>,
    /// Whether calls append to the program. Replay turns this off while it
    /// re-applies records it already has.
    recording: bool,
    /// Where the document was last saved, if anywhere.
    path: Option<String>,
    /// The design project the window opened, with the answer its own check printed.
    design: Option<self::design::Project>,
    /// Canonical project directories whose `Cadio.toml` builder command has been explicitly
    /// trusted in this session, keyed by directory -> exact builder command string.
    trusted_design_builders: std::collections::BTreeMap<std::path::PathBuf, String>,
    custom_feature_registry: cadio_design::CustomFeatureRegistry,
    /// The source line the last finding press landed on: file, line, and what it says.
    design_reveal: Option<(String, usize, String)>,
    /// The source text before each action this session wrote, newest last: one entry per action,
    /// which is one file for an edit and two when a rename moves the project file with the source.
    /// The document's own undo does not cover files: a source edit is a write.
    design_history: Vec<Vec<(std::path::PathBuf, String)>>,
    design_replay_note: Option<String>,
    /// The identity the next created feature takes, when replay names one. A design
    /// source writes its own identities (`frame/wall`), and a replay that renumbered them
    /// would break the join between the source, the program and a check result.
    expected_id: Option<String>,
    /// Whether the feature being built is a statement of a design source rather than a click.
    ///
    /// A statement states its own coordinates, so its body is not placed beside the last one,
    /// and its boolean combines two solids where a click's boolean combines two outlines: the
    /// record a design writes names the bodies its own statements built.
    statement_record: bool,
    defer_mate_solve: bool,
    deferred_mates_pending: bool,
    beside: Option<String>,
    /// Persistent per-feature B-Rep topological lineage scope backed by `CellTracker`.
    brep_scope: brep_scope::BRepScope,
    rebuild_cache: rebuild_cache::IncrementalRebuildCache,
    location: program::ReplayLocation,
}

/// How close a pointer has to be to an edge to pick it, in logical window points.
const PICK_TOLERANCE: f32 = 6.0;

/// Where the document is being looked at from.
///
/// Canonical world axis for the live 3D section clipping plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SectionAxis {
    X,
    Y,
    #[default]
    Z,
}

impl SectionAxis {
    pub fn as_str(self) -> &'static str {
        match self {
            SectionAxis::X => "x",
            SectionAxis::Y => "y",
            SectionAxis::Z => "z",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SectionAxis::X => "X",
            SectionAxis::Y => "Y",
            SectionAxis::Z => "Z",
        }
    }

    pub fn unit_vector(self) -> [f32; 3] {
        match self {
            SectionAxis::X => [1.0, 0.0, 0.0],
            SectionAxis::Y => [0.0, 1.0, 0.0],
            SectionAxis::Z => [0.0, 0.0, 1.0],
        }
    }
}

/// Interactive section plane state stored on [`ViewState`] (never persisted as model geometry).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct SectionPlane {
    pub enabled: bool,
    pub axis: SectionAxis,
    pub offset: f32,
    pub flip: bool,
}

impl SectionPlane {
    /// Plane equation `[nx, ny, nz, w]` where fragments with `dot(pos, n) + w > 0` are discarded.
    pub fn clip_plane_equation(&self) -> [f32; 4] {
        if !self.enabled {
            return [0.0; 4];
        }
        let [ux, uy, uz] = self.axis.unit_vector();
        let sign = if self.flip { -1.0 } else { 1.0 };
        let offset = if self.offset.is_finite() {
            self.offset
        } else {
            0.0
        };
        [ux * sign, uy * sign, uz * sign, -sign * offset]
    }
}

/// Cached decoded external PBR texture pack with monotonic registration generation.
#[derive(Clone, Debug)]
pub struct LoadedPbrPack {
    pub generation: u64,
    pub pack: std::sync::Arc<crate::gpu::PbrTexturePack>,
}

impl PartialEq for LoadedPbrPack {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

/// Not part of the document and not an undo step: orbiting and fitting are how
/// a person moves, not what they changed. Commands mutate it directly so an
/// agent can drive the view without a pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    camera: CameraState,
    viewport: Viewport,
    selection: Selection,
    /// Whether the sheet draws its grid. A look, not a document fact.
    grid: bool,
    /// How the sheet presents the model.
    display: DisplayStyle,
    /// Viewport rendering mode (`Interactive` rasterizer vs `StudioRt` path tracer).
    render_mode: cadio_viewer::RenderMode,
    /// Studio shading material preset. A look, not a document fact.
    material: MaterialPreset,
    /// Optional custom global PBR pack name overriding `material`.
    material_override: Option<String>,
    /// Loaded external PBR texture packs (canonical name -> cached decoded pack + generation).
    pbr_packs: BTreeMap<String, LoadedPbrPack>,
    next_pbr_generation: u64,
    /// Interactive GPU section plane configuration.
    section: SectionPlane,
    /// Display-only isolated feature ID; hides all other features without mutating `feature.hidden`.
    isolated: Option<String>,
    /// Display-only radial assembly explode percentage (`0.0..=100.0`).
    explode: f32,
    /// Whether viewport interference highlight from `observe.clash` is active.
    clash_highlight: bool,
    /// Entity IDs marked as interfering by the latest `observe.clash` evaluation.
    clash_entities: Vec<String>,
    /// Transient display-only FEA stress heatmap overlay from `observe.stress_estimate`.
    stress_heatmap: Option<std::sync::Arc<StressHeatmapOverlay>>,
    next_stress_heatmap_generation: u64,
    /// Display-only Zebra stripes and Curvature Comb surface quality diagnostics.
    surface_diagnostics: surface_diagnostics::SurfaceDiagnosticsState,
}

impl Default for ViewState {
    fn default() -> Self {
        // An isometric view of the origin: the view a person expects a new
        // document to open in, and a sensible place to stand before fitting.
        let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 6.0);
        camera.set_named_view(NamedView::Iso);
        Self {
            camera,
            viewport: Viewport::new(0.0, 0.0),
            selection: Selection::new(PickFilter::Both),
            grid: true,
            display: DisplayStyle::default(),
            render_mode: cadio_viewer::RenderMode::Interactive,
            material: MaterialPreset::default(),
            material_override: None,
            pbr_packs: BTreeMap::new(),
            next_pbr_generation: 1,
            section: SectionPlane::default(),
            isolated: None,
            explode: 0.0,
            clash_highlight: false,
            clash_entities: Vec::new(),
            stress_heatmap: None,
            next_stress_heatmap_generation: 1,
            surface_diagnostics: surface_diagnostics::SurfaceDiagnosticsState::default(),
        }
    }
}

impl ViewState {
    pub fn camera(&self) -> &CameraState {
        &self.camera
    }

    pub fn camera_mut(&mut self) -> &mut CameraState {
        &mut self.camera
    }

    /// What the last painted frame covered, in logical window points. The host reports
    /// it each frame; fitting and panning need it to reason in pixels.
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = Viewport::new(width, height);
    }

    pub fn grid(&self) -> bool {
        self.grid
    }

    pub fn display(&self) -> DisplayStyle {
        self.display
    }

    pub fn render_mode(&self) -> cadio_viewer::RenderMode {
        self.render_mode
    }

    /// Switch between Interactive rasterizer and Studio RT path tracer; returns whether it changed.
    pub fn set_render_mode(&mut self, mode: cadio_viewer::RenderMode) -> bool {
        if self.render_mode == mode {
            return false;
        }
        self.render_mode = mode;
        true
    }

    /// Change the style and the pick filter together: what is not painted is
    /// not pickable, so the two cannot be allowed to disagree.
    pub fn set_display(&mut self, style: DisplayStyle) {
        self.display = style;
        self.selection.set_filter(style.pick_filter());
    }

    pub fn material(&self) -> MaterialPreset {
        self.material
    }

    /// Active global material name (loaded pack override if set, otherwise built-in preset label).
    pub fn material_name(&self) -> &str {
        self.material_override
            .as_deref()
            .unwrap_or_else(|| self.material.label())
    }

    pub fn material_override(&self) -> Option<&str> {
        self.material_override.as_deref()
    }

    /// Switch the viewport studio material preset; returns whether it changed.
    pub fn set_material(&mut self, material: MaterialPreset) -> bool {
        if self.material == material && self.material_override.is_none() {
            return false;
        }
        self.material = material;
        self.material_override = None;
        true
    }

    /// Switch the global viewport material to a loaded external PBR pack name.
    pub fn set_material_override(&mut self, name: String) -> bool {
        if self.material_override.as_deref() == Some(name.as_str()) {
            return false;
        }
        self.material_override = Some(name);
        true
    }

    pub fn pbr_packs(&self) -> &BTreeMap<String, LoadedPbrPack> {
        &self.pbr_packs
    }

    /// Cache a decoded external PBR texture pack under `name` with a fresh generation counter.
    pub fn register_pbr_pack(
        &mut self,
        name: String,
        pack: std::sync::Arc<crate::gpu::PbrTexturePack>,
    ) {
        let generation = self.next_pbr_generation;
        self.next_pbr_generation = self.next_pbr_generation.wrapping_add(1).max(1);
        self.pbr_packs
            .insert(name, LoadedPbrPack { generation, pack });
    }

    /// Turn the grid on or off; returns whether it changed.
    pub fn set_grid(&mut self, visible: bool) -> bool {
        if self.grid == visible {
            return false;
        }
        self.grid = visible;
        true
    }

    /// Point the camera along a canonical direction.
    pub fn set_named_view(&mut self, view: NamedView) {
        self.camera.set_named_view(view);
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    pub fn selection_mut(&mut self) -> &mut Selection {
        &mut self.selection
    }

    pub fn section(&self) -> SectionPlane {
        self.section
    }

    pub fn section_mut(&mut self) -> &mut SectionPlane {
        &mut self.section
    }

    pub fn set_section(&mut self, section: SectionPlane) {
        self.section = section;
    }

    pub fn isolated(&self) -> Option<&str> {
        self.isolated.as_deref()
    }

    /// Set or clear display-only isolate mode; returns whether it changed.
    pub fn set_isolated(&mut self, isolated: Option<String>) -> bool {
        if self.isolated == isolated {
            return false;
        }
        self.isolated = isolated;
        true
    }

    pub fn explode(&self) -> f32 {
        self.explode
    }

    /// Set display-only radial explode factor (`0.0..=100.0`); returns whether it changed.
    pub fn set_explode(&mut self, factor: f32) -> bool {
        if !factor.is_finite() {
            return false;
        }
        let clamped = factor.clamp(0.0, 100.0);
        let normalized = if clamped == 0.0 { 0.0 } else { clamped };
        if self.explode.to_bits() == normalized.to_bits() {
            return false;
        }
        self.explode = normalized;
        true
    }

    pub fn clash_highlight(&self) -> bool {
        self.clash_highlight
    }

    pub fn set_clash_highlight(&mut self, enabled: bool) {
        self.clash_highlight = enabled;
    }

    pub fn clash_entities(&self) -> &[String] {
        &self.clash_entities
    }

    pub fn set_clash_entities(&mut self, entities: Vec<String>) {
        self.clash_entities = entities;
    }

    /// Reset transient Wave 10 inspection state (`isolated`, `explode`, and clash highlights).
    pub fn reset_inspection(&mut self) {
        self.isolated = None;
        self.explode = 0.0;
        self.clash_highlight = false;
        self.clash_entities.clear();
        self.stress_heatmap = None;
        self.surface_diagnostics.reset();
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{RECIPE_PARAMS, Session};
    use crate::session::{Registry, builtin};

    /// One feature of each recipe kind, so the table is compared with the params a real
    /// recipe carries rather than with a command's whole schema — a command also takes
    /// selectors like `id`, which are arguments and not recipe parameters.
    fn one_of_each() -> Vec<(String, serde_json::Map<String, serde_json::Value>)> {
        let mut session = Session::new();
        let mut made = Vec::new();
        let mut record = |session: &mut Session, command: &str| {
            let feature = session.features().last().expect("a feature").clone();
            let recipe = feature.recipe.expect("a recipe");
            assert_eq!(recipe.command, command);
            made.push((
                command.to_owned(),
                recipe.params.as_object().cloned().unwrap_or_default(),
            ));
        };
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("a box");
        record(&mut session, cadio_model::commands::CREATE_BODY);
        session
            .create_slot(30.0, 8.0, 10.0, None, None)
            .expect("a slot");
        record(&mut session, "doc.create_slot");
        session.create_cylinder(2.0, 5.0, None).expect("a cylinder");
        record(&mut session, "doc.create_cylinder");
        session.create_torus(7.0, 2.0, None).expect("a torus");
        record(&mut session, "doc.torus");
        // A hole and a rod are modifications of a box, so each gets its own box: the
        // recipe they record is the whole cutting operation, shape included.
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("a box to cut");
        let id = session.features().last().expect("a feature").id.clone();
        session.cut_hole(&id, 1.0).expect("a hole");
        record(&mut session, "doc.cut_hole");
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("a box to merge");
        let id = session.features().last().expect("a feature").id.clone();
        session.union_rod(&id, 1.0, 2.0).expect("a rod");
        record(&mut session, "doc.union_rod");
        session
            .create_revolve(
                crate::session::Revolve {
                    angle: 360.0,
                    inner: 1.0,
                    outer: 3.0,
                    top: 0.0,
                    height: 4.0,
                    axis: None,
                },
                None,
            )
            .expect("a revolve");
        record(&mut session, "doc.revolve");
        made
    }

    #[test]
    fn every_recipe_parameter_is_one_the_command_actually_knows() {
        // The table lists what a command reads when it rebuilds, which is not the same set
        // as its schema: a hole's recipe carries the box's width, and the command takes it
        // from the recipe rather than from an argument. So a listed name must be either
        // declared by the schema or demonstrably stored by that command's recipe.
        let registry = Registry::new(builtin());
        let recipes = one_of_each();
        for (command, listed) in RECIPE_PARAMS {
            let schema = registry
                .commands()
                .iter()
                .find(|entry| entry.id == *command)
                .unwrap_or_else(|| panic!("`{command}` is a command"))
                .params_schema();
            let declared = schema
                .get("properties")
                .and_then(serde_json::Value::as_object)
                .cloned()
                .unwrap_or_default();
            let stored = recipes
                .iter()
                .find(|(id, _)| id == command)
                .map(|(_, params)| params.clone())
                .unwrap_or_default();
            for name in listed.iter() {
                assert!(
                    declared.contains_key(*name) || stored.contains_key(*name),
                    "the edit table lists `{name}` for `{command}`, which neither declares it \
                     nor stores it"
                );
            }
            // And nothing a recipe stores may be missing from the table: that is the
            // regression that made a cylinder's radius row refuse its own edit.
            for name in stored.keys() {
                assert!(
                    listed.contains(&name.as_str()),
                    "`{command}` stores `{name}` but the edit table does not list it, so the \
                     panel's row for it would be refused"
                );
            }
        }
    }

    #[test]
    fn every_stored_parameter_can_be_edited_through_set_params() {
        // The regression this table exists for: a row is drawn from the schema, the edit
        // runs `doc.set_params`, and if the table does not list the name the edit is
        // refused while the row is still on screen. Every recipe, every stored key.
        let mut session = Session::new();
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("a box");
        session
            .create_slot(30.0, 8.0, 10.0, None, None)
            .expect("a slot");
        session.create_cylinder(2.0, 5.0, None).expect("a cylinder");
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("a box to cut");
        let id = session.features().last().expect("a feature").id.clone();
        session.cut_hole(&id, 1.0).expect("a hole");
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("a box to merge");
        let id = session.features().last().expect("a feature").id.clone();
        session.union_rod(&id, 1.0, 2.0).expect("a rod");
        session
            .create_revolve(
                crate::session::Revolve {
                    angle: 360.0,
                    inner: 1.0,
                    outer: 3.0,
                    top: 0.0,
                    height: 4.0,
                    axis: None,
                },
                None,
            )
            .expect("a revolve");

        for feature in session.features().to_vec() {
            let Some(recipe) = feature.recipe.as_ref() else {
                continue;
            };
            let params = recipe.params.as_object().cloned().unwrap_or_default();
            for (key, value) in params {
                session
                    .set_feature_params(&feature.id, serde_json::json!({ key.clone(): value }))
                    .unwrap_or_else(|error| {
                        panic!(
                            "editing `{key}` on `{}` ({}) was refused: {error}",
                            feature.id, recipe.command
                        )
                    });
            }
        }
    }
}
