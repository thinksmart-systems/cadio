//! Document state, undo, and the read-only interface snapshot a command may
//! observe. No windowing type appears in this module tree on purpose.

use cadio_model::Unit;
use cadio_viewer::{CameraState, NamedView, Pick, PickFilter, Selection, Viewport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub mod brep_scope;
pub mod builtin;
pub mod command;
pub mod design;
pub mod display;
pub mod drawing;
pub mod driver;
pub mod fixture;
pub mod links;
pub mod m4;
pub mod m5;
pub mod mate_solver;
pub mod measure;
pub mod params;
pub mod partition;
pub mod plan;

pub mod program;
pub mod rebuild;
pub mod sketch_constraints;

pub use builtin::builtin;
pub use command::{
    CallCtx, CallOutcome, Command, CommandError, Group, ParamCheck, Registry, Requirement,
};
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
}

impl MaterialPreset {
    pub fn label(self) -> &'static str {
        match self {
            MaterialPreset::Clay => "clay",
            MaterialPreset::Aluminum => "aluminum",
            MaterialPreset::Slate => "slate",
            MaterialPreset::Acrylic => "acrylic",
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
            "holes",
            "width",
            "height",
            "below",
            "above",
            "plane",
        ],
    ),
];

/// The outline a feature was swept from, and how deep.
struct Outline {
    profile: cadio_model::Profile,
    plane_name: String,
    below: f64,
    above: f64,
}

/// A point inside a face, taken from the middle of its largest triangle.
///
/// The mean of the mesh is not inside a face with a hole in it — an annulus's mean falls in the
/// hole — while the middle of one triangle is inside that triangle, and so on the face.
fn inner_point(triangles: &[cadio_kernel::tessellate::Triangle]) -> Option<cadio_model::Point3> {
    let largest = triangles.iter().max_by(|one, other| {
        let area = |triangle: &cadio_kernel::tessellate::Triangle| {
            let ab = cadio_model::Vector3::new(
                triangle.b.x - triangle.a.x,
                triangle.b.y - triangle.a.y,
                triangle.b.z - triangle.a.z,
            );
            let ac = cadio_model::Vector3::new(
                triangle.c.x - triangle.a.x,
                triangle.c.y - triangle.a.y,
                triangle.c.z - triangle.a.z,
            );
            let cross = cadio_model::Vector3::new(
                ab.y * ac.z - ab.z * ac.y,
                ab.z * ac.x - ab.x * ac.z,
                ab.x * ac.y - ab.y * ac.x,
            );
            cross.x * cross.x + cross.y * cross.y + cross.z * cross.z
        };
        area(one).total_cmp(&area(other))
    })?;
    Some(cadio_model::Point3::new(
        (largest.a.x + largest.b.x + largest.c.x) / 3.0,
        (largest.a.y + largest.b.y + largest.c.y) / 3.0,
        (largest.a.z + largest.b.z + largest.c.z) / 3.0,
    ))
}

/// Whether a triangle holds the point, facing the way the point's face does.
///
/// The slack is the tolerance two meshes of the same surface agree to: the operand's mesh and
/// the composed body's may split one face differently, so the point can sit on an edge.
fn triangle_holds(
    triangle: &cadio_kernel::tessellate::Triangle,
    point: cadio_model::Point3,
    normal: Option<cadio_model::Vector3>,
) -> bool {
    let (a, b, c) = (triangle.a, triangle.b, triangle.c);
    let edge = |from: cadio_model::Point3, to: cadio_model::Point3| {
        cadio_model::Vector3::new(to.x - from.x, to.y - from.y, to.z - from.z)
    };
    let (ab, ac) = (edge(a, b), edge(a, c));
    let cross = cadio_model::Vector3::new(
        ab.y * ac.z - ab.z * ac.y,
        ab.z * ac.x - ab.x * ac.z,
        ab.x * ac.y - ab.y * ac.x,
    );
    let length = (cross.x * cross.x + cross.y * cross.y + cross.z * cross.z).sqrt();
    if length <= 0.0 {
        return false;
    }
    if let Some(normal) = normal {
        let facing = cross.x * normal.x + cross.y * normal.y + cross.z * normal.z;
        if facing.abs() / length < 0.99 {
            return false;
        }
        // The triangle's plane, not only its outline: a point above a big face is not on it.
        let to_point = edge(a, point);
        let off = (to_point.x * cross.x + to_point.y * cross.y + to_point.z * cross.z) / length;
        if off.abs() > 1e-6 {
            return false;
        }
    }
    // Twice the area, and the three sub-areas, by the same cross products.
    let twice_area = length;
    let sub = |u: cadio_model::Point3, v: cadio_model::Point3, p: cadio_model::Point3| {
        let (uv, up) = (edge(u, v), edge(u, p));
        let k = cadio_model::Vector3::new(
            uv.y * up.z - uv.z * up.y,
            uv.z * up.x - uv.x * up.z,
            uv.x * up.y - uv.y * up.x,
        );
        (k.x * cross.x + k.y * cross.y + k.z * cross.z) / twice_area
    };
    let (first, second, third) = (sub(a, b, point), sub(b, c, point), sub(c, a, point));
    let slack = 1e-6;
    first >= -slack && second >= -slack && third >= -slack
}

/// Whether two surfaces are the same one, within a tolerance.
fn same_surface(
    one: &cadio_model::SurfaceDef,
    other: &cadio_model::SurfaceDef,
    tolerance: f64,
) -> bool {
    use cadio_model::SurfaceDef;
    let parallel = |a: cadio_model::Vector3, b: cadio_model::Vector3| {
        let dot = a.x * b.x + a.y * b.y + a.z * b.z;
        let lengths =
            (a.x * a.x + a.y * a.y + a.z * a.z).sqrt() * (b.x * b.x + b.y * b.y + b.z * b.z).sqrt();
        lengths > 0.0 && (dot.abs() / lengths - 1.0).abs() <= 1e-9
    };
    let apart =
        |point: cadio_model::Point3, from: cadio_model::Point3, along: cadio_model::Vector3| {
            let d = cadio_model::Vector3::new(point.x - from.x, point.y - from.y, point.z - from.z);
            let t = d.x * along.x + d.y * along.y + d.z * along.z;
            let closest = cadio_model::Point3::new(
                from.x + along.x * t,
                from.y + along.y * t,
                from.z + along.z * t,
            );
            let off = cadio_model::Vector3::new(
                point.x - closest.x,
                point.y - closest.y,
                point.z - closest.z,
            );
            (off.x * off.x + off.y * off.y + off.z * off.z).sqrt()
        };
    match (one, other) {
        (
            SurfaceDef::Plane {
                origin: one_origin,
                normal: one_normal,
            },
            SurfaceDef::Plane {
                origin: other_origin,
                normal: other_normal,
            },
        ) => {
            parallel(*one_normal, *other_normal)
                && apart(*other_origin, *one_origin, *one_normal) <= tolerance
        }
        (
            SurfaceDef::Cylinder {
                origin: one_origin,
                axis: one_axis,
                radius: one_radius,
            },
            SurfaceDef::Cylinder {
                origin: other_origin,
                axis: other_axis,
                radius: other_radius,
            },
        ) => {
            parallel(*one_axis, *other_axis)
                && (one_radius - other_radius).abs() <= tolerance
                && apart(*other_origin, *one_origin, *one_axis) <= tolerance
        }
        _ => false,
    }
}

/// A feature states geometry unless its record says otherwise.
fn default_geometry() -> bool {
    true
}

fn operation_name(operation: cadio_kernel::capability::BooleanOperation) -> &'static str {
    match operation {
        cadio_kernel::capability::BooleanOperation::Union => "union",
        cadio_kernel::capability::BooleanOperation::Intersection => "intersection",
        cadio_kernel::capability::BooleanOperation::Removal => "difference",
    }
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
}

/// The numbers a body of revolution is defined by.
#[derive(Clone, Debug)]
pub struct Revolve {
    /// How far round to turn, in degrees. Only a full turn is inside the closure.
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
    pub volume: f64,
    /// Every instance's area added up, in the document's unit squared.
    pub area: f64,
    /// The external file this part is read from, when it is not this document's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// The label the part carries where it is defined, when that is not its row name here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_label: Option<String>,
}

/// The command and parameters a feature is rebuilt from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub command: String,
    pub params: serde_json::Value,
}

impl Recipe {
    pub fn new(command: impl Into<String>, params: serde_json::Value) -> Self {
        Self {
            command: command.into(),
            params,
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

    /// The volume of the feature's body, when the kernel built it.
    pub fn volume(&self) -> Option<f64> {
        self.body
            .as_ref()
            .map(|body| cadio_kernel::mass::volume(body.as_ref()))
    }

    pub fn area(&self) -> Option<f64> {
        self.body
            .as_ref()
            .map(|body| cadio_kernel::mass::area(body.as_ref()))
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
        if recipe.command != "doc.occurrence" {
            return None;
        }
        Occurrence::from_params(&recipe.params).ok()
    }
}

/// A feature being built, before it is part of the document.
///
/// Preview moves these numbers and nothing else: the document, its revision and
/// the undo history stay as they were until the feature is committed, which is
/// what lets a person change their mind for free.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// The command that will build the feature when it is committed.
    pub command: String,
    /// Its parameters, which the panel edits.
    pub params: serde_json::Value,
    /// The body built from those parameters, if the last build succeeded.
    pub body: Option<std::sync::Arc<cadio_model::Body>>,
    /// Why the last build failed, if it did. The preview keeps the last body it
    /// had and reports this, so a person sees the reason and the model together.
    pub error: Option<String>,
}

impl Pending {
    /// The pending feature's numbers, keyed as the command's parameters are.
    pub fn values(&self) -> serde_json::Value {
        self.params.clone()
    }

    /// What a panel calls this operation.
    pub fn label(&self) -> &str {
        &self.command
    }

    /// The length a panel shows for this preview: how far the body runs along the
    /// profile normal. One number, because a panel row needs one number.
    pub fn size(&self) -> f32 {
        self.params
            .get("above")
            .or_else(|| self.params.get("height"))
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
    name: String,
    /// Dock widths this document remembers, if it has been arranged.
    layout: Option<cadio_model::document::Layout>,
    /// The unit this document's numbers are written in. It is part of the undo
    /// snapshot because it changes what a bare number means, so undoing a unit
    /// change must bring the old meaning back.
    units: Unit,
    source: Source,
    features: Vec<Feature>,
    next_feature: u32,
    parameters: std::collections::BTreeMap<String, String>,
    bindings: std::collections::BTreeMap<String, String>,
    configurations: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
    configuration_descriptions: std::collections::BTreeMap<String, String>,
    active_configuration: Option<String>,
    evaluated_parameters: std::collections::BTreeMap<String, f64>,
    evaluated_bindings: std::collections::BTreeMap<String, f64>,
    authored_rust_source: Option<String>,
    ast_bindings: Option<cadio_design::AstBindingMap>,
    mates: Vec<cadio_model::mate::AssemblyMate>,
    solved_mates: Option<cadio_model::mate::SolvedMateTree>,
    base_placements: std::collections::BTreeMap<String, cadio_model::OccurrencePlacement>,
    subassemblies: Vec<cadio_model::SubassemblyRef>,
    title_block: cadio_kernel::hlr::TitleBlock,
    /// Production drawing sheets this document states, by name. Part of the undo snapshot: a
    /// sheet a person authored is document state, not interface state.
    drawing_sheets: std::collections::BTreeMap<String, cadio_model::drawing::DrawingSheet>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            name: "Untitled document".to_owned(),
            layout: None,
            units: Unit::Millimetre,
            source: Source::Fixture,
            features: Vec::new(),
            next_feature: 1,
            parameters: std::collections::BTreeMap::new(),
            bindings: std::collections::BTreeMap::new(),
            configurations: std::collections::BTreeMap::new(),
            configuration_descriptions: std::collections::BTreeMap::new(),
            active_configuration: None,
            evaluated_parameters: std::collections::BTreeMap::new(),
            evaluated_bindings: std::collections::BTreeMap::new(),
            authored_rust_source: None,
            ast_bindings: None,
            mates: Vec::new(),
            solved_mates: None,
            base_placements: std::collections::BTreeMap::new(),
            subassemblies: Vec::new(),
            title_block: cadio_kernel::hlr::TitleBlock::default(),
            drawing_sheets: std::collections::BTreeMap::new(),
        }
    }
}

pub struct Session {
    document: Document,
    undo: Vec<(Document, Vec<cadio_model::Record>, brep_scope::BRepScope)>,
    /// Whether the operator asked the agent channel to stop before its next command. A boundary, not
    /// an interrupt: a command already inside the kernel is not cancelled.
    stop_requested: bool,
    /// What the window should do with its agent channel: open it, close it, or nothing.
    agent_requested: Option<bool>,
    /// The drawn scene, kept until what it depends on changes. `None` until the first frame.
    scene_cache: std::cell::RefCell<Option<(u64, std::rc::Rc<Vec<cadio_viewer::SceneEntity>>)>>,
    /// Cached interfering entity IDs keyed by scene + clash highlight state.
    clash_cache: std::cell::RefCell<Option<(u64, Vec<String>)>>,
    /// Scope `(model_key, a, b)` from the last `observe.clash` highlight evaluation so edits clear stale highlights.
    clash_eval: Option<(u64, Option<String>, Option<String>)>,
    redo: Vec<(Document, Vec<cadio_model::Record>, brep_scope::BRepScope)>,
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
    /// Maps design-source edit feature aliases (e.g. `part/off` -> `part/b`) during replay.
    feature_aliases: std::collections::BTreeMap<String, String>,
    /// Persistent per-feature B-Rep topological lineage scope backed by `CellTracker`.
    brep_scope: brep_scope::BRepScope,
    /// Where this document's own relative external links resolve, when a caller knows and the
    /// document has not been saved yet. A saved document uses its own folder instead.
    link_base: Option<std::path::PathBuf>,
    /// The outermost folder a project's links may read, when a document is one file of a project
    /// whose parts live beside it: a sub-assembly may link `../parts/pin.cadio` and stay inside.
    link_root: Option<std::path::PathBuf>,
}

/// How close a pointer has to be to an edge to pick it, in device pixels.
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
    /// Studio shading material preset. A look, not a document fact.
    material: MaterialPreset,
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
            material: MaterialPreset::default(),
            section: SectionPlane::default(),
            isolated: None,
            explode: 0.0,
            clash_highlight: false,
            clash_entities: Vec::new(),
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

    /// What the last painted frame covered, in device pixels. The host reports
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

    /// Change the style and the pick filter together: what is not painted is
    /// not pickable, so the two cannot be allowed to disagree.
    pub fn set_display(&mut self, style: DisplayStyle) {
        self.display = style;
        self.selection.set_filter(style.pick_filter());
    }

    pub fn material(&self) -> MaterialPreset {
        self.material
    }

    /// Switch the viewport studio material preset; returns whether it changed.
    pub fn set_material(&mut self, material: MaterialPreset) -> bool {
        if self.material == material {
            return false;
        }
        self.material = material;
        true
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
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            document: Document::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            stop_requested: false,
            agent_requested: None,
            scene_cache: std::cell::RefCell::new(None),
            clash_cache: std::cell::RefCell::new(None),
            clash_eval: None,
            revision: 0,
            dirty: false,
            view: ViewState::default(),
            pending: None,
            rollback: 0,
            program: Vec::new(),
            recording: true,
            path: None,
            design: None,
            trusted_design_builders: std::collections::BTreeMap::new(),
            design_reveal: None,
            design_history: Vec::new(),
            design_replay_note: None,
            expected_id: None,
            statement_record: false,
            feature_aliases: std::collections::BTreeMap::new(),
            brep_scope: brep_scope::BRepScope::default(),
            link_base: None,
            link_root: None,
            editing: false,
            edit_snapshot: false,
            edit_dirty: false,
        }
    }

    /// Whether `(dir, builder)` has been explicitly trusted to execute in this session.
    pub fn is_design_builder_trusted(&self, dir: &std::path::Path, builder: &str) -> bool {
        let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.trusted_design_builders
            .get(&key)
            .is_some_and(|trusted| trusted == builder)
    }

    /// Record explicit user/caller trust for running `builder` in `dir`.
    pub fn trust_design_builder(&mut self, dir: &std::path::Path, builder: String) {
        let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.trusted_design_builders.insert(key, builder);
    }

    /// Carry trusted design builders forward when a session is replaced on project reload.
    pub fn inherit_trusted_design_builders(&mut self, from: &Session) {
        self.trusted_design_builders
            .extend(from.trusted_design_builders.clone());
    }

    /// Read-only access to the session's persistent `BRepScope`.
    pub fn brep_scope(&self) -> &brep_scope::BRepScope {
        &self.brep_scope
    }

    /// The folder this document's relative external links resolve against, when it is not simply
    /// the folder the document was saved into.
    pub fn link_root(&self) -> Option<std::path::PathBuf> {
        self.link_root.clone()
    }

    /// The folder this document's own relative links resolve in: the folder it lives in, or the
    /// one a caller named for a document that has not been saved yet.
    pub fn link_base(&self) -> Option<std::path::PathBuf> {
        if let Some(base) = &self.link_base {
            return Some(base.clone());
        }
        if let Some(path) = self.path() {
            let path = std::path::Path::new(path);
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                return Some(parent.to_path_buf());
            }
        }
        self.link_root.clone()
    }

    /// Read this document's own relative links in `base` until it is saved somewhere.
    pub fn set_link_base(&mut self, base: Option<std::path::PathBuf>) {
        self.link_base = base;
    }

    /// Allow links to read anywhere inside `root`, which is the project this document is one file
    /// of. A sub-assembly beside its parts needs it; a document linked from outside a project
    /// without one may only read its own folder.
    pub fn set_link_root(&mut self, root: Option<std::path::PathBuf>) {
        self.link_root = root;
    }

    /// Seed pre-edit topological signatures and prior rebind audit records from an earlier
    /// [`brep_scope::BRepScope`] before replaying a document.
    pub fn seed_prior_scope(&mut self, prior: &brep_scope::BRepScope) {
        self.brep_scope.seed_prior_scope(prior);
        for record in prior.rebinds() {
            self.brep_scope.record_rebind(record.clone());
        }
    }

    /// Seed persisted geometric signature anchors into [`brep_scope::BRepScope`] before replay.
    pub fn seed_signature_anchors(&mut self, anchors: &[cadio_model::SignatureAnchor]) {
        self.brep_scope.seed_anchors(anchors);
    }

    /// Resolve a prior `origin_id` on `feature` onto currently live entity IDs via `BRepScope`.
    pub fn resolve_brep_entity(
        &self,
        feature: &str,
        origin_id: u64,
    ) -> Result<(Vec<u64>, &'static str), String> {
        let feat = self
            .document
            .features
            .iter()
            .find(|f| f.id == feature)
            .ok_or_else(|| format!("unknown feature `{feature}`"))?;
        let body = feat
            .body
            .as_ref()
            .ok_or_else(|| format!("feature `{feature}` has no B-Rep body"))?;
        let (ids, method) =
            self.brep_scope
                .resolve_entity(feature, cadio_model::EntityId::new(origin_id), body);
        Ok((ids.into_iter().map(|id| id.value()).collect(), method))
    }

    /// The authored history, in order.
    pub fn program(&self) -> &[cadio_model::Record] {
        &self.program
    }

    /// Where the document lives on disk, once it has been saved or opened.
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: Option<String>) {
        self.path = path;
    }

    /// Replace the authored history, used when a document is opened: replay
    /// rebuilds the model, and the program it came from is then the history the
    /// next save writes.
    pub fn set_program(&mut self, program: Vec<cadio_model::Record>) {
        self.program = program;
    }

    /// A copy of this session with the same document, for a caller that must ask
    /// a command a read-only question without taking the session away from the
    /// interface.
    pub fn clone_document(&self) -> Session {
        let mut copy = Session::new();
        copy.document = self.document.clone();
        copy.program = self.program.clone();
        copy.rollback = self.rollback;
        copy.revision = self.revision;
        copy.path = self.path.clone();
        copy.link_base = self.link_base.clone();
        copy.link_root = self.link_root.clone();
        copy.feature_aliases = self.feature_aliases.clone();
        copy.brep_scope = self.brep_scope.clone();
        copy.recording = false;
        copy
    }

    fn apply_document_state(
        &mut self,
        document: Document,
        program: Vec<cadio_model::Record>,
        brep_scope: brep_scope::BRepScope,
    ) {
        self.checkpoint();
        self.document = document;
        self.program = program;
        self.pending = None;
        self.rollback = self.document.features.len();
        self.feature_aliases.clear();
        self.brep_scope = brep_scope;
        self.prune_stale_view_refs();
        *self.scene_cache.borrow_mut() = None;
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
    }

    /// Adopt another session's document as one undo step.
    ///
    /// Running a program replaces the model rather than adding to it: the text is
    /// the source, so re-running it must produce the same document, not a second
    /// copy of everything.
    pub fn replace_with(&mut self, other: Session) {
        self.apply_document_state(other.document, other.program, other.brep_scope);
    }

    /// Adopt an evaluated background document in one undoable step without re-running
    /// kernel evaluation on the UI thread.
    pub fn apply_evaluated(&mut self, evaluated: rebuild::EvaluatedDocument) {
        let document = Document {
            name: evaluated.name,
            layout: evaluated.layout,
            units: evaluated.units,
            source: evaluated.source,
            features: evaluated.features,
            next_feature: evaluated.next_feature,
            parameters: evaluated.parameters,
            bindings: evaluated.bindings,
            configurations: evaluated.configurations,
            configuration_descriptions: std::collections::BTreeMap::new(),
            active_configuration: evaluated.active_configuration,
            evaluated_parameters: evaluated.evaluated_parameters,
            evaluated_bindings: evaluated.evaluated_bindings,
            authored_rust_source: None,
            ast_bindings: None,
            mates: evaluated.mate_state.mates,
            solved_mates: evaluated.mate_state.solved_mates,
            base_placements: evaluated.mate_state.base_placements,
            subassemblies: self.document.subassemblies.clone(),
            title_block: self.document.title_block.clone(),
            drawing_sheets: evaluated.drawing_sheets,
        };
        self.apply_document_state(document, evaluated.program, *evaluated.brep_scope);
    }

    /// Adopt a reviewed patch session as one undo step, preserving `dirty = false`
    /// and updating the saved path.
    pub fn replace_with_patch(&mut self, other: Session, path: String) {
        self.replace_with(other);
        self.path = Some(path);
        self.dirty = false;
    }

    fn prune_stale_view_refs(&mut self) {
        let stale: Vec<cadio_viewer::EntityId> = self
            .view
            .selection()
            .picks()
            .iter()
            .map(|pick| pick.entity.clone())
            .filter(|entity| {
                !self
                    .document
                    .features
                    .iter()
                    .any(|feature| feature.id == entity.to_string())
            })
            .collect();
        for entity in stale {
            self.view.selection_mut().forget(&entity);
        }
        if let Some(isolated) = self.view.isolated.as_deref()
            && !self
                .document
                .features
                .iter()
                .any(|feature| feature.id == isolated)
        {
            self.view.isolated = None;
        }
    }

    /// Start a new, empty document.
    pub fn new_document(&mut self) {
        self.new_document_in(Unit::Millimetre);
    }

    /// Start a new document written in `units`.
    pub fn new_document_in(&mut self, units: Unit) {
        self.document = Document {
            units,
            ..Document::default()
        };
        self.undo.clear();
        self.redo.clear();
        self.pending = None;
        self.rollback = 0;
        self.program.clear();
        self.brep_scope.clear();
        self.path = None;
        self.revision = 0;
        self.dirty = false;
        self.view = ViewState::default();
        *self.scene_cache.borrow_mut() = None;
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
    }

    /// Mark the document as saved somewhere.
    ///
    /// The folder travels with the path: relative external links resolve beside the file, so a
    /// document that has just been saved links its neighbours from then on.
    pub fn mark_saved(&mut self, path: String) {
        self.path = Some(path);
        self.link_base = None;
        self.dirty = false;
    }

    /// Stop or resume appending to the program. Replay disables it.
    pub fn set_recording(&mut self, recording: bool) {
        self.recording = recording;
    }

    /// Append what a recorded command was asked for and what it created.
    ///
    /// Called from the one dispatch path, so no command can change the document
    /// without appearing in the history.
    pub fn record(
        &mut self,
        command: &str,
        params: serde_json::Value,
        result: &serde_json::Value,
        created: Vec<String>,
    ) {
        if !self.recording {
            return;
        }
        let id = format!("h{}", self.program.len() + 1);
        let mut record = cadio_model::Record::new(id, command, params);
        if !created.is_empty() {
            record
                .resolved
                .insert("created".to_owned(), created.clone());
        }
        for kind in ["created", "deleted"] {
            if let Some(value) = result.get(kind) {
                let mut identities: Vec<String> = match value {
                    serde_json::Value::String(one) => vec![one.clone()],
                    serde_json::Value::Array(all) => all
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect(),
                    _ => Vec::new(),
                };
                if !identities.is_empty() {
                    record
                        .resolved
                        .insert(kind.to_owned(), std::mem::take(&mut identities));
                }
            }
        }
        // The entity the command acted on: named in its parameters, or chosen by
        // the command itself and reported in the result. A record that names only
        // what it created cannot say what it edited.
        if !record.resolved.contains_key("target") {
            let acted_on = record
                .params
                .get("id")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
                .or_else(|| {
                    result
                        .get("id")
                        .and_then(|value| value.as_str())
                        .map(str::to_owned)
                });
            if let Some(id) = acted_on {
                record.resolved.insert("target".to_owned(), vec![id]);
            }
        }
        self.program.push(record);
    }

    pub fn name(&self) -> &str {
        &self.document.name
    }

    /// The name the document is saved under. Set when one is opened, so the
    /// window and the file agree about what it is called.
    pub fn set_name(&mut self, name: String) {
        self.document.name = name;
    }

    /// What the document's bodies came from.
    ///
    /// Computed from the features rather than stored, so it cannot drift from what
    /// the viewport is actually drawing.
    pub fn source(&self) -> Source {
        let drawn: Vec<&Feature> = self
            .document
            .features
            .iter()
            .filter(|feature| feature.geometry)
            .collect();
        let kernel = drawn
            .iter()
            .filter(|feature| feature.body.is_some())
            .count();
        if drawn.is_empty() {
            Source::Empty
        } else if kernel == 0 {
            Source::Fixture
        } else if kernel == drawn.len() {
            Source::Kernel
        } else {
            Source::Mixed
        }
    }

    pub fn features(&self) -> &[Feature] {
        &self.document.features
    }

    /// The features the model is currently built from: everything up to the
    /// rollback bar. A clamped read, so undo cannot leave the bar past the end.
    /// One feature by identity, computed or not.
    pub fn document_feature(&self, id: &str) -> Option<&Feature> {
        self.document
            .features
            .iter()
            .find(|feature| feature.id == id)
    }

    pub fn computed_features(&self) -> &[Feature] {
        &self.document.features[..self.rollback.min(self.document.features.len())]
    }

    /// How many features are computed, and how many the document holds.
    pub fn rollback(&self) -> usize {
        self.rollback.min(self.document.features.len())
    }

    /// Move the rollback bar. `index` counts the features to keep, so `0` is an
    /// empty model and `features().len()` is the whole one.
    pub fn set_rollback(&mut self, index: usize) -> bool {
        if index > self.document.features.len() || index == self.rollback() {
            return false;
        }
        self.rollback = index;
        if !self.document.mates.is_empty() {
            self.resolve_mates();
        }
        // A pick of a hidden body addresses geometry that is no longer there.
        let shown: Vec<cadio_viewer::EntityId> = self
            .scene()
            .iter()
            .map(|entity| entity.id.clone())
            .collect();
        let stale: Vec<cadio_viewer::EntityId> = self
            .view
            .selection()
            .picks()
            .iter()
            .map(|pick| pick.entity.clone())
            .filter(|entity| !shown.contains(entity))
            .collect();
        for entity in stale {
            self.view.selection_mut().forget(&entity);
        }
        true
    }

    pub fn view(&self) -> &ViewState {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut ViewState {
        &mut self.view
    }

    /// The geometry the document shows: its bodies, plus the feature being
    /// built while there is one. The preview is not in the document, so this is
    /// the only place it enters the picture.
    pub fn scene(&self) -> Vec<cadio_viewer::SceneEntity> {
        let _guard = crate::trace::Guard::new(crate::trace::start(), "scene");
        // Building it is the most expensive thing a frame does — every body sampled, banded and
        // triangulated — and it was being rebuilt for every reader, every frame: picking, the
        // compass, the bounds and the paint all asked. The key names only what the scene depends on,
        // so a camera move does not throw it away.
        let key = self.scene_key();
        let mut cache = self.scene_cache.borrow_mut();
        if let Some((cached, scene)) = cache.as_ref()
            && *cached == key
        {
            return (**scene).clone();
        }
        let scene = std::rc::Rc::new(self.build_scene_with_overrides(None));
        *cache = Some((key, std::rc::Rc::clone(&scene)));
        (*scene).clone()
    }

    /// Build a read-only scene snapshot with temporary per-entity placement overrides (used by
    /// live single-joint DOF drag previews without mutating `Session`).
    pub fn scene_with_placement_overrides(
        &self,
        overrides: &std::collections::BTreeMap<String, Placement>,
    ) -> Vec<cadio_viewer::SceneEntity> {
        self.build_scene_with_overrides(Some(overrides))
    }

    /// What the drawn scene depends on: the bodies and where they sit, the preview being dragged,
    /// and display-only isolate/explode state.
    fn scene_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.clash_model_key_into(&mut hasher);
        self.pending
            .as_ref()
            .map(|pending| pending.params.to_string())
            .hash(&mut hasher);
        self.view.isolated.hash(&mut hasher);
        let explode = if self.view.explode == 0.0 {
            0.0_f32
        } else {
            self.view.explode
        };
        explode.to_bits().hash(&mut hasher);
        hasher.finish()
    }

    /// Hash of the model features, placements, bodies, and rollback (independent of display-only
    /// isolate/explode/camera) for detecting when model edits resolve or introduce clashes.
    fn clash_model_key(&self) -> u64 {
        use std::hash::Hasher;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.clash_model_key_into(&mut hasher);
        hasher.finish()
    }

    fn clash_model_key_into(&self, hasher: &mut std::collections::hash_map::DefaultHasher) {
        use std::hash::Hash;
        self.document.features.len().hash(hasher);
        for feature in &self.document.features {
            feature.id.hash(hasher);
            feature.suppressed.hash(hasher);
            feature.hidden.hash(hasher);
            feature.geometry.hash(hasher);
            feature.placement.x.to_bits().hash(hasher);
            feature.placement.y.to_bits().hash(hasher);
            feature.placement.z.to_bits().hash(hasher);
            feature.placement.spin.to_bits().hash(hasher);
            feature.placement.tilt.to_bits().hash(hasher);
            feature.placement.roll.to_bits().hash(hasher);
            // A rebuilt body is a different allocation, which is what `Arc::as_ptr` says.
            feature
                .body
                .as_ref()
                .map(|body| std::sync::Arc::as_ptr(body) as usize)
                .hash(hasher);
        }
        self.rollback().hash(hasher);
    }

    fn build_scene_with_overrides(
        &self,
        overrides: Option<&std::collections::BTreeMap<String, Placement>>,
    ) -> Vec<cadio_viewer::SceneEntity> {
        let features = self.computed_features();
        // A feature being built already takes its place, so the committed bodies
        // make room for it instead of being pushed aside when it lands.
        let slots = features.len() + usize::from(self.pending.is_some());
        // Fixture features are laid out as a group, so their positions still make
        // room for a preview; kernel bodies stand where the kernel put them.
        let fixtures: Vec<Feature> = features
            .iter()
            .filter(|feature| feature.body.is_none() && feature.geometry)
            .cloned()
            .collect();
        let mut placed = fixture::bodies(&fixtures, slots).into_iter();
        let entity_visible = |feature: &Feature| -> bool {
            match self.view.isolated.as_deref() {
                Some(target) => !feature.suppressed && feature.id == target,
                None => !feature.suppressed && !feature.hidden,
            }
        };
        let mut scene: Vec<cadio_viewer::SceneEntity> = features
            .iter()
            .filter_map(|feature| match feature.body.as_ref() {
                Some(body) => {
                    let placement = overrides
                        .and_then(|map| map.get(&feature.id).copied())
                        .unwrap_or(feature.placement);
                    Some(display::entity(
                        body,
                        &feature.id,
                        entity_visible(feature),
                        placement,
                    ))
                }
                None if feature.geometry => placed.next().map(|mut entity| {
                    entity.visible = entity_visible(feature);
                    entity
                }),
                None => None,
            })
            .collect();
        if self.view.explode > 0.0 {
            apply_radial_explode(&mut scene, self.view.explode);
        }
        if let Some(pending) = self.pending.as_ref()
            && let Some(body) = pending.body.as_ref()
        {
            let mut entity = display::entity(body, PENDING_ID, true, Placement::default());
            entity.emphasis = cadio_viewer::Emphasis::Preselected;
            scene.push(entity);
        }
        scene
    }

    /// Exact B-Rep measurement summary for the active selection.
    pub fn measure_selection(&self) -> measure::MeasureReport {
        measure::measure_selection(self)
    }

    /// World centroid and outward normal of the explicit or first selected planar face.
    pub fn selected_planar_face(
        &self,
        explicit: Option<(&str, usize)>,
    ) -> Option<measure::PlanarFaceFrame> {
        measure::selected_planar_face(self, explicit)
    }

    /// Classify the selected planar face as a cardinal sketch host plane, or refuse tilted faces.
    pub fn selected_planar_face_target(&self) -> Result<Option<measure::SketchFaceTarget>, String> {
        measure::selected_planar_face_target(self)
    }

    /// The world box the viewport has to show: every visible body, plus the feature
    /// being built, which is on screen and therefore has to be framed too.
    pub fn scene_bounds(&self) -> Option<cadio_viewer::Bounds> {
        let mut bounds: Option<cadio_viewer::Bounds> = None;
        for entity in self.scene().into_iter().filter(|entity| entity.visible) {
            if let Some(entity_bounds) = entity.bounds() {
                bounds = Some(match bounds {
                    None => entity_bounds,
                    Some(current) => union_bounds(current, entity_bounds),
                });
            }
        }
        bounds
    }

    /// Axis-aligned world bounds of one visible scene entity by feature ID.
    pub fn entity_bounds(&self, id: &str) -> Option<cadio_viewer::Bounds> {
        self.scene()
            .into_iter()
            .find(|entity| entity.visible && entity.id.to_string() == id)
            .and_then(|entity| entity.bounds())
    }

    /// Extract profile geometry and plane parameters for editing a `doc.create_profile` feature.
    pub fn sketch_edit_data(&self, id: &str) -> Result<SketchEditData, String> {
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = feature.recipe.as_ref().ok_or_else(|| {
            format!("`{id}` is fixture geometry and cannot be edited as a sketch")
        })?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` was created by `{}` (not `{}`), so it cannot be edited as a sketch",
                recipe.command,
                cadio_model::commands::CREATE_PROFILE
            ));
        }
        let profile = Self::profile_from_recipe(recipe)?;
        let outer = profile
            .loops()
            .first()
            .ok_or_else(|| format!("`{id}` has no outer profile loop"))?;
        let mut points = Vec::with_capacity(outer.len());
        let mut arcs = Vec::new();
        for (index, segment) in outer.iter().enumerate() {
            let start = segment.start();
            points.push([start.x, start.y]);
            if let cadio_model::Segment::Arc {
                centre,
                radius,
                from,
                ..
            } = *segment
            {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let mid = a0 + 0.5 * segment.sweep();
                arcs.push(SketchArc {
                    after: index,
                    through: [centre.x + radius * mid.cos(), centre.y + radius * mid.sin()],
                });
            }
        }
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let plane = recipe
            .params
            .get("plane")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("xy")
            .to_owned();
        let at = value("at", 0.0);
        let depth = value("below", 1.0) + value("above", 1.0);
        Ok(SketchEditData {
            id: feature.id.clone(),
            plane,
            at,
            depth,
            points,
            arcs,
        })
    }

    /// Resolve a feature ID or definition name to active, visible body features for clash checks.
    fn resolve_clash_targets(&self, name: &str) -> Result<Vec<&Feature>, String> {
        let computed = self.computed_features();
        let direct: Vec<&Feature> = computed
            .iter()
            .filter(|feature| {
                feature.id == name
                    && !feature.suppressed
                    && !feature.hidden
                    && feature.body.is_some()
            })
            .collect();
        if !direct.is_empty() {
            return Ok(direct);
        }
        let occurrences: Vec<&Feature> = computed
            .iter()
            .filter(|feature| {
                !feature.suppressed
                    && !feature.hidden
                    && feature.body.is_some()
                    && feature
                        .occurrence()
                        .is_some_and(|occ| occ.definition == name)
            })
            .collect();
        if !occurrences.is_empty() {
            return Ok(occurrences);
        }
        let Some(feature) = self.document.features.iter().find(|f| f.id == name) else {
            return Err(format!("no feature `{name}`"));
        };
        if !computed.iter().any(|f| f.id == name) {
            return Err(format!("`{name}` is rolled back"));
        }
        if feature.suppressed {
            return Err(format!("`{name}` is suppressed"));
        }
        if feature.hidden {
            return Err(format!("`{name}` is hidden"));
        }
        Err(format!("`{name}` has no body to check for interference"))
    }

    fn resolve_fit_targets(&self, name: &str) -> Vec<&Feature> {
        self.resolve_clash_targets(name).unwrap_or_default()
    }

    /// Evaluate pairwise geometric interference across specified or all active visible bodies.
    pub fn evaluate_clashes(
        &self,
        a: Option<&str>,
        b: Option<&str>,
    ) -> Result<ClashReport, String> {
        let active: Vec<&Feature> = self
            .computed_features()
            .iter()
            .filter(|feature| !feature.suppressed && !feature.hidden && feature.body.is_some())
            .collect();
        let mut pairs: Vec<(&Feature, &Feature)> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        fn push_unique<'a>(
            pairs: &mut Vec<(&'a Feature, &'a Feature)>,
            seen: &mut std::collections::BTreeSet<(String, String)>,
            fa: &'a Feature,
            fb: &'a Feature,
        ) {
            if fa.id == fb.id {
                return;
            }
            let key = if fa.id <= fb.id {
                (fa.id.clone(), fb.id.clone())
            } else {
                (fb.id.clone(), fa.id.clone())
            };
            if seen.insert(key) {
                pairs.push((fa, fb));
            }
        }
        match (a, b) {
            (Some(a_name), Some(b_name)) => {
                let left = self.resolve_clash_targets(a_name)?;
                let right = self.resolve_clash_targets(b_name)?;
                if left.len() == 1 && right.len() == 1 && left[0].id == right[0].id {
                    return Err("cannot check interference of a body against itself".to_owned());
                }
                for fa in &left {
                    for fb in &right {
                        push_unique(&mut pairs, &mut seen, fa, fb);
                    }
                }
            }
            (Some(name), None) | (None, Some(name)) => {
                let left = self.resolve_clash_targets(name)?;
                for fa in &left {
                    for fb in &active {
                        push_unique(&mut pairs, &mut seen, fa, fb);
                    }
                }
            }
            (None, None) => {
                for (i, fa) in active.iter().enumerate() {
                    for fb in active.iter().skip(i + 1) {
                        push_unique(&mut pairs, &mut seen, fa, fb);
                    }
                }
            }
        }

        let tolerance = cadio_model::Tolerance::default();
        let mut clashes = Vec::new();
        let mut entities = std::collections::BTreeSet::new();
        for (fa, fb) in pairs {
            let (Some(body_a), Some(body_b)) = (fa.body.as_ref(), fb.body.as_ref()) else {
                continue;
            };
            let placed_a = fa.placement.apply_body(body_a);
            let placed_b = fb.placement.apply_body(body_b);
            if let Ok(Some(hit)) =
                cadio_kernel::interference::exact_interference(&placed_a, &placed_b, tolerance)
                && hit.overlap_volume > 0.0
            {
                entities.insert(fa.id.clone());
                entities.insert(fb.id.clone());
                clashes.push(ClashPair {
                    a: fa.id.clone(),
                    b: fb.id.clone(),
                    overlap: hit.overlap_volume,
                    resolution: hit.resolution.unwrap_or(tolerance.linear),
                    samples: 0,
                    overlap_volume: hit.overlap_volume,
                    fallback_used: hit.fallback_used,
                });
            }
        }
        Ok(ClashReport {
            clashes,
            entities: entities.into_iter().collect(),
        })
    }

    /// Record clash highlight entities and scope from `observe.clash`.
    pub fn apply_clash_highlight(
        &mut self,
        entities: Vec<String>,
        a: Option<String>,
        b: Option<String>,
    ) {
        self.view.set_clash_highlight(true);
        self.view.set_clash_entities(entities);
        self.clash_eval = Some((self.clash_model_key(), a, b));
        *self.clash_cache.borrow_mut() = None;
    }

    /// All entity IDs currently interfering from unsuppressed `doc.fit` pairs and active
    /// `observe.clash` highlights, cached against `scene_key` and clash highlight state.
    pub fn interfering_entities(&self) -> Vec<String> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.scene_key().hash(&mut hasher);
        self.view.clash_highlight.hash(&mut hasher);
        self.view.clash_entities.hash(&mut hasher);
        self.clash_eval.hash(&mut hasher);
        let cache_key = hasher.finish();
        if let Some((cached_key, cached)) = self.clash_cache.borrow().as_ref()
            && *cached_key == cache_key
        {
            return cached.clone();
        }

        let mut interfering = std::collections::BTreeSet::new();
        let tolerance = cadio_model::Tolerance::default();
        for feature in self.computed_features() {
            if feature.suppressed {
                continue;
            }
            let Some(recipe) = feature.recipe.as_ref() else {
                continue;
            };
            if recipe.command != cadio_model::commands::FIT {
                continue;
            }
            let (Some(a_name), Some(b_name)) = (
                recipe.params.get("a").and_then(serde_json::Value::as_str),
                recipe.params.get("b").and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            let targets_a = self.resolve_fit_targets(a_name);
            let targets_b = self.resolve_fit_targets(b_name);
            for fa in &targets_a {
                for fb in &targets_b {
                    if fa.id == fb.id {
                        continue;
                    }
                    let (Some(body_a), Some(body_b)) = (fa.body.as_ref(), fb.body.as_ref()) else {
                        continue;
                    };
                    let placed_a = fa.placement.apply_body(body_a);
                    let placed_b = fb.placement.apply_body(body_b);
                    if let Ok(Some(hit)) = cadio_kernel::interference::exact_interference(
                        &placed_a, &placed_b, tolerance,
                    ) && hit.overlap_volume > 0.0
                    {
                        interfering.insert(fa.id.clone());
                        interfering.insert(fb.id.clone());
                    }
                }
            }
        }

        if self.view.clash_highlight {
            if let Some((eval_key, scope_a, scope_b)) = self.clash_eval.as_ref() {
                if *eval_key == self.clash_model_key() {
                    for id in &self.view.clash_entities {
                        if self
                            .computed_features()
                            .iter()
                            .any(|f| f.id == *id && !f.suppressed && !f.hidden && f.body.is_some())
                        {
                            interfering.insert(id.clone());
                        }
                    }
                } else if let Ok(report) =
                    self.evaluate_clashes(scope_a.as_deref(), scope_b.as_deref())
                {
                    for id in report.entities {
                        interfering.insert(id);
                    }
                }
            } else {
                for id in &self.view.clash_entities {
                    interfering.insert(id.clone());
                }
            }
        }

        let result: Vec<String> = interfering.into_iter().collect();
        *self.clash_cache.borrow_mut() = Some((cache_key, result.clone()));
        result
    }

    /// A pick of a body by identity, for a caller that names geometry rather
    /// than pointing at it: a row in the tree or the timeline. The first face
    /// of the body, or its first edge when it has no faces.
    pub fn pick_entity(&self, id: &str) -> Option<cadio_viewer::Pick> {
        use cadio_viewer::{Pick, PickKind};
        let entity = self
            .scene()
            .into_iter()
            .find(|entity| entity.visible && entity.id.to_string() == id)?;
        let (kind, index) = if entity.faces.is_empty() {
            (PickKind::Edge, 0)
        } else {
            (PickKind::Face, 0)
        };
        if entity.faces.is_empty() && entity.edges.is_empty() {
            return None;
        }
        Some(Pick {
            entity: entity.id,
            kind,
            index,
            depth: 0.0,
        })
    }

    /// What is under a point in the viewport, in viewport pixels.
    ///
    /// The scene, the camera and the filter all come from the session, so a
    /// pointer position means the same thing to a click and to an agent asking
    /// what is under it.
    pub fn pick_at(&self, x: f32, y: f32) -> Option<Pick> {
        let scene = self.scene();
        Pick::resolve(
            &scene,
            &self.view.camera,
            self.view.viewport,
            cadio_viewer::Point2::new(x, y),
            self.view.selection.filter(),
            PICK_TOLERANCE,
        )
    }

    fn resolve_marquee_mode(
        x0: f32,
        x1: f32,
        mode: Option<cadio_viewer::MarqueeMode>,
    ) -> cadio_viewer::MarqueeMode {
        mode.unwrap_or(if x1 >= x0 {
            cadio_viewer::MarqueeMode::Window
        } else {
            cadio_viewer::MarqueeMode::Crossing
        })
    }

    /// Resolve every visible face or edge matched by the viewport marquee rectangle
    /// from `(x0, y0)` to `(x1, y1)`. When `mode` is omitted, left-to-right implies
    /// [`cadio_viewer::MarqueeMode::Window`] and right-to-left implies
    /// [`cadio_viewer::MarqueeMode::Crossing`].
    pub fn pick_rect(
        &self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        mode: Option<cadio_viewer::MarqueeMode>,
    ) -> Vec<Pick> {
        let resolved = Self::resolve_marquee_mode(x0, x1, mode);
        let scene = self.scene();
        Pick::in_rect(
            &scene,
            &self.view.camera,
            self.view.viewport,
            cadio_viewer::Point2::new(x0, y0),
            cadio_viewer::Point2::new(x1, y1),
            resolved,
            self.view.selection.filter(),
        )
    }

    /// Apply a viewport marquee selection (`Window` when `x1 >= x0`, `Crossing` when `x1 < x0`).
    pub fn box_select(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        mode: Option<cadio_viewer::MarqueeMode>,
        additive: bool,
    ) -> (cadio_viewer::MarqueeMode, usize) {
        let resolved = Self::resolve_marquee_mode(x0, x1, mode);
        let hits = self.pick_rect(x0, y0, x1, y1, Some(resolved));
        self.view.selection_mut().apply_box(hits, additive);
        (resolved, self.view.selection().picks().len())
    }

    /// Put one face under the pointer, by identity rather than by position.
    ///
    /// The GPU's identity pass names an entity and a face; this is where that answer becomes a
    /// selection. The depth is left at zero because nothing here sorts by it: the pass already
    /// decided what is in front.
    pub fn select_face(&mut self, entity: &str, index: usize) {
        let pick = cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(entity),
            kind: cadio_viewer::PickKind::Face,
            index,
            depth: 0.0,
        };
        let selection = self.view_mut().selection_mut();
        selection.hover(Some(pick));
    }

    /// Ask the agent channel to stop before its next command.
    pub fn request_stop(&mut self) {
        self.stop_requested = true;
    }

    /// Take the stop, if one was asked for: reading it is the same act as honouring it.
    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.stop_requested)
    }

    /// Ask the window to open or close its agent channel.
    pub fn request_agent(&mut self, listen: bool) {
        self.agent_requested = Some(listen);
    }

    pub fn take_agent_request(&mut self) -> Option<bool> {
        self.agent_requested.take()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// One command is one undo step: the previous document and program are stored whole.
    fn checkpoint(&mut self) {
        if self.editing {
            // A drag is one edit: the first change in the group takes the
            // snapshot, the rest only move the value.
            if !self.edit_snapshot {
                self.undo.push((
                    self.document.clone(),
                    self.program.clone(),
                    self.brep_scope.clone(),
                ));
                self.redo.clear();
                self.edit_snapshot = true;
            }
            self.document.authored_rust_source = None;
            self.document.ast_bindings = None;
            self.edit_dirty = true;
            return;
        }
        self.undo.push((
            self.document.clone(),
            self.program.clone(),
            self.brep_scope.clone(),
        ));
        self.redo.clear();
        self.document.authored_rust_source = None;
        self.document.ast_bindings = None;
        self.dirty = true;
        self.revision += 1;
    }

    /// Open an edit group: everything until [`Session::end_edit`] is one undo
    /// step. Dragging a value is a single change however many steps the pointer
    /// takes, so the history says what a person did, not what the mouse did.
    pub fn begin_edit(&mut self) {
        self.editing = true;
        self.edit_snapshot = false;
        self.edit_dirty = false;
    }

    /// Close the group, keeping exactly one undo step if anything changed and
    /// none if the drag came back to where it started.
    pub fn end_edit(&mut self) {
        if !self.editing {
            return;
        }
        self.editing = false;
        if self.edit_dirty {
            self.dirty = true;
            self.revision += 1;
        } else if self.edit_snapshot {
            self.undo.pop();
        }
        self.edit_snapshot = false;
        self.edit_dirty = false;
    }

    /// Adds a fixture body and returns the identity it created.
    /// Build a body with the kernel: one rectangle profile, two offset limits.
    ///
    /// One undo step, like any other committed change. A refusal carries the
    /// kernel's own reason, so a caller learns why rather than that it failed.
    pub fn create_body(
        &mut self,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
        plane: Option<String>,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let mut params = serde_json::json!({
            "width": width,
            "height": height,
            "below": below,
            "above": above,
        });
        if let Some(plane) = plane {
            params["plane"] = serde_json::Value::from(plane);
        }
        self.create_from(
            Recipe::new(cadio_model::commands::CREATE_BODY, params),
            name,
        )
    }

    /// Build a body from an outline a person drew, point by point.
    ///
    /// The points are in the document's unit and in order; the loop closes itself, and a
    /// loop that is not a region is refused with the profile's own words.
    pub fn create_profile(
        &mut self,
        spec: DrawnProfile,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let DrawnProfile {
            points,
            arcs,
            dimensions,
            holes,
            width,
            height,
            plane,
            below,
            above,
            at,
        } = spec;
        let mut params = serde_json::json!({
            "points": points
                .iter()
                .map(|point| serde_json::json!([point[0], point[1]]))
                .collect::<Vec<_>>(),
            "below": below,
            "above": above,
            "at": at,
        });
        if !dimensions.is_empty() {
            params["dimensions"] = serde_json::json!(
                dimensions
                    .iter()
                    .map(|(segment, kind, value)| serde_json::json!({
                        "segment": segment,
                        "kind": kind,
                        "value": value,
                    }))
                    .collect::<Vec<_>>()
            );
        }
        if !arcs.is_empty() {
            params["arcs"] = serde_json::json!(
                arcs.iter()
                    .map(|(after, through)| serde_json::json!({
                        "after": after,
                        "through": [through[0], through[1]],
                    }))
                    .collect::<Vec<_>>()
            );
        }
        if !holes.is_empty() {
            params["holes"] = serde_json::json!(
                holes
                    .iter()
                    .map(|hole| hole
                        .iter()
                        .map(|point| serde_json::json!([point[0], point[1]]))
                        .collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            );
        }
        if let Some(plane) = plane {
            params["plane"] = serde_json::Value::from(plane);
        }
        // A drawn outline has a size, and the panel edits it: width and height start at the
        // bounds the points span, and a row that is changed scales the outline to it. The
        // rows therefore come from the points, which is what makes them honest.
        let corners: Vec<cadio_model::Point2> = points
            .iter()
            .map(|point| cadio_model::Point2::new(point[0], point[1]))
            .collect();
        let arc_points: Vec<(usize, cadio_model::Point2)> = arcs
            .iter()
            .map(|(after, through)| (*after, cadio_model::Point2::new(through[0], through[1])))
            .collect();
        let outline =
            cadio_model::Profile::from_segments(Self::segments_of(&corners, &arc_points)?);
        outline
            .check()
            .map_err(|problem| problem.words().to_owned())?;
        let (natural_width, natural_height) = Self::span_of(&corners);
        params["width"] = serde_json::Value::from(if width > 0.0 { width } else { natural_width });
        params["height"] =
            serde_json::Value::from(if height > 0.0 { height } else { natural_height });
        self.create_from(
            Recipe::new(cadio_model::commands::CREATE_PROFILE, params),
            name,
        )
    }

    /// The outline a `doc.create_profile` recipe means: its points, its holes, and the size
    /// its rows say, which may differ from what the points span.
    ///
    /// One function for the body and for the outline a boolean reads, so a size edit cannot
    /// scale the body a person sees and leave the boolean working from the old points.
    /// Make one segment of a drawn outline an arc through a third point.
    ///
    /// The segment is named by its own endpoints, which is how a person points at it on
    /// screen, and the profile's own check still decides whether the bulged loop is a
    /// region — a bulge that crosses the outline is refused in the profile's words.
    pub fn set_arc(
        &mut self,
        id: &str,
        from: [f64; 2],
        through: [f64; 2],
        to: [f64; 2],
    ) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to rebuild"))?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` is not a drawn outline, so it has no segment to arc"
            ));
        }
        let points: Vec<[f64; 2]> = Self::pairs_of(recipe.params.get("points"));
        let same =
            |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() <= 1e-9 && (a[1] - b[1]).abs() <= 1e-9;
        let count = points.len();
        let start = (0..count)
            .find(|after| same(points[*after], from) && same(points[(after + 1) % count], to))
            .ok_or_else(|| {
                format!(
                    "`{id}` has no segment from {},{} to {},{}",
                    from[0], from[1], to[0], to[1]
                )
            })?;
        let mut arcs: Vec<(usize, [f64; 2])> = Self::arcs_of(recipe.params.get("arcs"))
            .into_iter()
            .filter(|(after, _)| *after != start)
            .collect();
        arcs.push((start, through));
        let params = serde_json::json!({
            "arcs": arcs
                .iter()
                .map(|(after, through)| serde_json::json!({
                    "after": after,
                    "through": [through[0], through[1]],
                }))
                .collect::<Vec<_>>(),
        });
        self.set_feature_params(id, params)
    }

    /// Every drawn outline in the document, as data: its points, the segments that bulge,
    /// the dimensions it is pulled to, and the area it bounds.
    ///
    /// Read-only, and computed from the same recipe the body is built from, so a report can
    /// never describe an outline the model does not have.
    pub fn sketches(&self) -> Vec<SketchReport> {
        self.computed_features()
            .iter()
            .filter_map(|feature| {
                let recipe = feature.recipe.as_ref()?;
                if recipe.command != cadio_model::commands::CREATE_PROFILE {
                    return None;
                }
                let points = Self::pairs_of(recipe.params.get("points"));
                let arcs = Self::arcs_of(recipe.params.get("arcs"))
                    .into_iter()
                    .map(|(after, through)| SketchArc {
                        after,
                        through: [through[0], through[1]],
                    })
                    .collect();
                let dimensions = recipe
                    .params
                    .get("dimensions")
                    .and_then(serde_json::Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(|entry| {
                                Some(SketchDimension {
                                    segment: entry.get("segment")?.as_u64()? as usize,
                                    kind: entry.get("kind")?.as_str()?.to_owned(),
                                    value: entry.get("value")?.as_f64()?,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Some(SketchReport {
                    id: feature.id.clone(),
                    name: feature.name.clone(),
                    points: points.len(),
                    arcs,
                    dimensions,
                    area: Self::profile_from_recipe(recipe)
                        .map(|profile| profile.area())
                        .unwrap_or(f64::NAN),
                })
            })
            .collect()
    }

    /// Pull one segment of a drawn outline to a dimension.
    ///
    /// A length moves the segment's end along the segment's own direction; a radius moves both
    /// ends of a half-turn arc away from its centre, which is what keeps it a half-turn arc.
    /// This closure satisfies one dimension per point: two would need a solver, so the second
    /// one is refused rather than fought over.
    pub fn set_dimension(
        &mut self,
        id: &str,
        segment: usize,
        kind: &str,
        value: f64,
    ) -> Result<Feature, String> {
        // The model owns the range and the sentence for a dimension's value and kind.
        cadio_model::commands::validate_record(
            cadio_model::commands::DIMENSION,
            &serde_json::json!({ "id": id, "segment": segment, "kind": kind, "value": value }),
        )?;
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to rebuild"))?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` is not a drawn outline, so it has no segment to dimension"
            ));
        }
        let mut points: Vec<[f64; 2]> = Self::pairs_of(recipe.params.get("points"));
        let mut arcs: Vec<(usize, [f64; 2])> = Self::arcs_of(recipe.params.get("arcs"));
        let count = points.len();
        if count < 3 {
            return Err(format!("`{id}` has no loop to dimension"));
        }
        if segment >= count {
            return Err(format!(
                "`{id}` has {count} segments, so there is no segment {segment}"
            ));
        }
        let bulges = arcs.iter().any(|(after, _)| *after == segment);
        let kind = match kind {
            "" => {
                if bulges {
                    "radius"
                } else {
                    "length"
                }
            }
            other => other,
        };
        match (kind, bulges) {
            ("length", true) => {
                return Err(format!(
                    "segment {segment} of `{id}` is an arc: its dimension is a radius"
                ));
            }
            ("radius", false) => {
                return Err(format!(
                    "segment {segment} of `{id}` is a straight segment: its dimension is a length"
                ));
            }
            ("length" | "radius", _) => {}
            (other, _) => {
                cadio_model::commands::dimension_kind(other)?;
            }
        }
        if value <= 0.0 || !value.is_finite() {
            return Err(format!(
                "a {} is a positive number, not {value}",
                if kind == "length" { "length" } else { "radius" }
            ));
        }

        // Which points this dimension moves, and which ones an earlier one already moves.
        let moved_by = |segment: usize, kind: &str| -> Vec<usize> {
            if kind == "length" {
                vec![(segment + 1) % count]
            } else {
                vec![segment, (segment + 1) % count]
            }
        };
        let carried: Vec<(usize, String, f64)> = recipe
            .params
            .get("dimensions")
            .and_then(serde_json::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|entry| {
                        Some((
                            entry.get("segment")?.as_u64()? as usize,
                            entry.get("kind")?.as_str()?.to_owned(),
                            entry.get("value")?.as_f64()?,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let already: Vec<usize> = carried
            .iter()
            .flat_map(|(segment, kind, _)| moved_by(*segment, kind))
            .collect();
        if moved_by(segment, kind)
            .iter()
            .any(|point| already.contains(point))
        {
            return Err(
                "this closure satisfies one dimension per point; two would need a solver"
                    .to_owned(),
            );
        }

        if kind == "length" {
            let from = points[segment];
            let to = points[(segment + 1) % count];
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let reach = (dx * dx + dy * dy).sqrt();
            if reach <= 0.0 {
                return Err("the segment has no direction to be measured along".to_owned());
            }
            let (ux, uy) = (dx / reach, dy / reach);
            points[(segment + 1) % count] = [from[0] + ux * value, from[1] + uy * value];
        } else {
            let through = arcs
                .iter()
                .find(|(after, _)| *after == segment)
                .map(|(_, through)| *through)
                .ok_or_else(|| format!("segment {segment} of `{id}` has no arc"))?;
            let from = points[segment];
            let to = points[(segment + 1) % count];
            let arc = cadio_model::Segment::arc_through(
                cadio_model::Point2::new(from[0], from[1]),
                cadio_model::Point2::new(through[0], through[1]),
                cadio_model::Point2::new(to[0], to[1]),
            )
            .map_err(|problem| problem.words().to_owned())?;
            let half_turn = std::f64::consts::PI;
            if (arc.sweep().abs() - half_turn).abs() > 1e-9 {
                return Err(format!(
                    "a radius drives a half-turn arc, and segment {segment} of `{id}` turns \
                     {:.1} degrees",
                    arc.sweep().to_degrees()
                ));
            }
            // The chord runs through the centre of a half-turn arc, so the ends are the centre
            // plus or minus the radius along it, and the bulge is the radius across it.
            let centre = [(from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5];
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let reach = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = (dx / reach, dy / reach);
            let across = (-uy, ux);
            let side = ((through[0] - centre[0]) * across.0 + (through[1] - centre[1]) * across.1)
                .signum();
            points[segment] = [centre[0] - ux * value, centre[1] - uy * value];
            points[(segment + 1) % count] = [centre[0] + ux * value, centre[1] + uy * value];
            for (after, through) in arcs.iter_mut() {
                if *after == segment {
                    *through = [
                        centre[0] + across.0 * value * side,
                        centre[1] + across.1 * value * side,
                    ];
                }
            }
        }

        let mut dimensions: Vec<serde_json::Value> = carried
            .iter()
            .map(|(segment, kind, value)| {
                serde_json::json!({ "segment": segment, "kind": kind, "value": value })
            })
            .collect();
        dimensions.push(serde_json::json!({
            "segment": segment,
            "kind": kind,
            "value": value,
        }));
        // The size rows follow the dimension: they say how big the outline is, and a
        // dimension has just changed that. Leaving the old size in place would scale the
        // points straight back to it, which is a dimension that silently does nothing.
        let (across, up) = Self::span_of(
            &points
                .iter()
                .map(|point| cadio_model::Point2::new(point[0], point[1]))
                .collect::<Vec<_>>(),
        );
        let params = serde_json::json!({
            "points": points
                .iter()
                .map(|point| serde_json::json!([point[0], point[1]]))
                .collect::<Vec<_>>(),
            "width": across,
            "height": up,
            "arcs": arcs
                .iter()
                .map(|(after, through)| {
                    serde_json::json!({ "after": after, "through": [through[0], through[1]] })
                })
                .collect::<Vec<_>>(),
            "dimensions": dimensions,
        });
        self.set_feature_params(id, params)
    }

    /// The points a `doc.create_profile` recipe names, in the document's unit.
    fn pairs_of(value: Option<&serde_json::Value>) -> Vec<[f64; 2]> {
        value
            .and_then(serde_json::Value::as_array)
            .map(|points| {
                points
                    .iter()
                    .filter_map(|point| {
                        let pair = point.as_array()?;
                        Some([pair.first()?.as_f64()?, pair.get(1)?.as_f64()?])
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The segments an outline's points and arcs describe: a line for every gap, an arc where
    /// a point pair names one.
    ///
    /// One place builds them, so a body, the outline a boolean reads and the size a width row
    /// starts from cannot read the same drawing three different ways.
    /// Extract `(points, arcs)` from a `doc.create_profile` recipe.
    fn recipe_profile_geometry(
        recipe: &Recipe,
    ) -> (Vec<cadio_model::Point2>, Vec<(usize, cadio_model::Point2)>) {
        let points = Self::pairs_of(recipe.params.get("points"))
            .into_iter()
            .map(|[x, y]| cadio_model::Point2::new(x, y))
            .collect();
        let arcs = Self::arcs_of(recipe.params.get("arcs"))
            .into_iter()
            .map(|(after, [x, y])| (after, cadio_model::Point2::new(x, y)))
            .collect();
        (points, arcs)
    }

    fn segments_of(
        points: &[cadio_model::Point2],
        arcs: &[(usize, cadio_model::Point2)],
    ) -> Result<Vec<cadio_model::Segment>, String> {
        let count = points.len();
        for (after, _) in arcs {
            if *after >= count {
                return Err(format!(
                    "an arc starts at point {after}, and the outline has {count} points"
                ));
            }
        }
        let mut segments = Vec::with_capacity(count);
        for index in 0..count {
            let from = points[index];
            let to = points[(index + 1) % count];
            let through = arcs
                .iter()
                .find(|(after, _)| *after == index)
                .map(|(_, through)| *through);
            segments.push(match through {
                Some(through) => cadio_model::Segment::arc_through(from, through, to)
                    .map_err(|problem| problem.words().to_owned())?,
                None => cadio_model::Segment::Line { from, to },
            });
        }
        Ok(segments)
    }

    /// The arcs a `doc.create_profile` recipe names: `[{"after": 2, "through": [x, y]}]`.
    fn arcs_of(value: Option<&serde_json::Value>) -> Vec<(usize, [f64; 2])> {
        value
            .and_then(serde_json::Value::as_array)
            .map(|arcs| {
                arcs.iter()
                    .filter_map(|arc| {
                        let after = arc.get("after")?.as_u64()? as usize;
                        let through = arc.get("through")?.as_array()?;
                        Some((
                            after,
                            [through.first()?.as_f64()?, through.get(1)?.as_f64()?],
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Carry the outline of `on` along a path, and keep the swept body in its place.
    ///
    /// The record keeps the outline's *recipe*, not its id, so a sweep rebuilts from the document
    /// alone — the same reason a cut carries both of its operands. The outline is suppressed rather
    /// than deleted: a sweep is one body, not an outline and a body.
    pub fn sweep(
        &mut self,
        on: Option<String>,
        path: &str,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let params = cadio_model::commands::SweepParams {
            on,
            path: Some(cadio_model::commands::SweepPath::Text(path.to_owned())),
            name,
            ..Default::default()
        };
        self.sweep_with_params(&params)
    }

    fn profile_from_recipe(recipe: &Recipe) -> Result<cadio_model::Profile, String> {
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let pairs = |value: &serde_json::Value| -> Vec<cadio_model::Point2> {
            value
                .as_array()
                .map(|points| {
                    points
                        .iter()
                        .filter_map(|point| {
                            let pair = point.as_array()?;
                            Some(cadio_model::Point2::new(
                                pair.first()?.as_f64()?,
                                pair.get(1)?.as_f64()?,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let (points, arcs) = Self::recipe_profile_geometry(recipe);
        let mut profile = cadio_model::Profile::from_segments(Self::segments_of(&points, &arcs)?);
        profile
            .check()
            .map_err(|problem| problem.words().to_owned())?;
        let holes: Vec<Vec<cadio_model::Segment>> = recipe
            .params
            .get("holes")
            .and_then(serde_json::Value::as_array)
            .map(|loops| {
                loops
                    .iter()
                    .filter_map(|hole| {
                        let points = pairs(hole);
                        if points.len() < 3 {
                            return None;
                        }
                        // A hole is written clockwise, so it is not a profile on its own;
                        // the segments are taken as given and the orientation is checked
                        // with the rest of the outline.
                        Some(
                            (0..points.len())
                                .map(|index| cadio_model::Segment::Line {
                                    from: points[index],
                                    to: points[(index + 1) % points.len()],
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !holes.is_empty() {
            profile = profile.with_holes(holes);
            profile
                .check()
                .map_err(|problem| problem.words().to_owned())?;
        }
        let (natural_width, natural_height) = Self::span_of(&points);
        let chosen_width = value("width", natural_width);
        let chosen_height = value("height", natural_height);
        // Zero is how a document says "the size the points span".
        let want_width = if chosen_width > 0.0 {
            chosen_width
        } else {
            natural_width
        };
        let want_height = if chosen_height > 0.0 {
            chosen_height
        } else {
            natural_height
        };
        if (want_width - natural_width).abs() > 1e-9 || (want_height - natural_height).abs() > 1e-9
        {
            let across = want_width / natural_width;
            let up = want_height / natural_height;
            // A rectangle stretched unevenly is still a region; an arc stretched unevenly is
            // an ellipse, which a profile of lines and arcs cannot carry. The row is refused
            // rather than silently turning the arc into something no longer circular.
            let has_arc = profile
                .loops()
                .iter()
                .flatten()
                .any(|segment| matches!(segment, cadio_model::Segment::Arc { .. }));
            if has_arc && (across - up).abs() > 1e-9 {
                const STRETCH_WORDS: &str = "an outline with an arc cannot be stretched unevenly: the arc would stop being a circular arc";
                return Err(STRETCH_WORDS.to_owned());
            }
            profile = Self::scaled(&profile, across, up);
            profile
                .check()
                .map_err(|problem| problem.words().to_owned())?;
        }
        Ok(profile)
    }

    /// A profile scaled about its own centre, which is what a width or height row means
    /// for an outline that was drawn rather than dimensioned.
    fn scaled(profile: &cadio_model::Profile, across: f64, up: f64) -> cadio_model::Profile {
        let extent = profile.bounds();
        let centre = [
            (extent.0[0] + extent.1[0]) * 0.5,
            (extent.0[1] + extent.1[1]) * 0.5,
        ];
        let map = |point: cadio_model::Point2| {
            cadio_model::Point2::new(
                centre[0] + (point.x - centre[0]) * across,
                centre[1] + (point.y - centre[1]) * up,
            )
        };
        let loops = profile
            .loops()
            .iter()
            .map(|loop_| {
                loop_
                    .iter()
                    .map(|segment| match *segment {
                        cadio_model::Segment::Line { from, to } => cadio_model::Segment::Line {
                            from: map(from),
                            to: map(to),
                        },
                        cadio_model::Segment::Arc {
                            centre,
                            radius,
                            from,
                            to,
                            turn,
                        } => cadio_model::Segment::Arc {
                            centre: map(centre),
                            // A scale that is not uniform turns an arc into an ellipse,
                            // which this profile cannot carry: the caller refuses instead.
                            radius: radius * across,
                            from: map(from),
                            to: map(to),
                            turn,
                        },
                    })
                    .collect()
            })
            .collect();
        cadio_model::Profile::from_loops(loops)
    }

    /// The width and height a set of points spans.
    ///
    /// The points, not the outline's bounds: an arc's own circle reaches beyond the points a
    /// person clicked, and using that would make adding an arc silently rescale the body.
    fn span_of(points: &[cadio_model::Point2]) -> (f64, f64) {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for point in points {
            low[0] = low[0].min(point.x);
            low[1] = low[1].min(point.y);
            high[0] = high[0].max(point.x);
            high[1] = high[1].max(point.y);
        }
        if low[0].is_finite() && high[0].is_finite() {
            ((high[0] - low[0]).max(0.1), (high[1] - low[1]).max(0.1))
        } else {
            (1.0, 1.0)
        }
    }

    /// Combine two prisms by combining their outlines.
    ///
    /// Both bodies must be prisms of the same depth on the same plane; the result is a new
    /// body whose outline is the combined one. The sources are suppressed rather than
    /// deleted, so the history shows what was combined, and the result records the outline
    /// it produced — editing a source afterwards does not recombine (that needs a live
    /// boolean feature, which is stated as deferred in ADR 0017).
    pub fn boolean(&mut self, a: &str, b: &str, operation: &str) -> Result<&Feature, String> {
        self.boolean_with(a, b, operation, None, &[])
    }

    /// Combine bodies with an optional pre-boolean fuzzy alignment and extra tool bodies.
    ///
    /// A fuzzy tolerance only means something to the general cell decomposition, so a pair that
    /// states one is routed there rather than to the analytic two-solid path; the extra tools are
    /// the kernel's own multi-body boolean, in the order the caller named them.
    pub fn boolean_with(
        &mut self,
        a: &str,
        b: &str,
        operation: &str,
        fuzzy_tolerance: Option<f64>,
        tools: &[String],
    ) -> Result<&Feature, String> {
        // One vocabulary, in the model: the canonical word is what the kernel is asked for, and
        // an alias or a typo meets the model's sentence.
        cadio_model::commands::validate_record(
            cadio_model::commands::BOOLEAN,
            &serde_json::json!({
                "a": a,
                "b": b,
                "operation": operation,
                "fuzzy_tolerance": fuzzy_tolerance,
                "tools": tools,
            }),
        )?;
        let operation = match cadio_model::commands::boolean_word(operation)? {
            "union" => cadio_kernel::capability::BooleanOperation::Union,
            "intersection" => cadio_kernel::capability::BooleanOperation::Intersection,
            _ => cadio_kernel::capability::BooleanOperation::Removal,
        };
        // A click combines two outlines when both operands carry drawn outlines (preserving the
        // same-plane / same-depth refusal); non-outline bodies fall through to solid boolean
        // (`combine_bodies` -> `general_fuse` fallback).
        if !self.statement_record {
            if tools.is_empty()
                && fuzzy_tolerance.is_none()
                && self.outline_of(a).is_ok()
                && self.outline_of(b).is_ok()
            {
                return self.boolean_outlines(a, b, operation);
            }
            return self.boolean_bodies_with(a, b, operation, fuzzy_tolerance, tools);
        }
        // A statement names the bodies its own statements built, so its boolean is the closure
        // the design's own build uses: the viewport then holds the body the check measured, and
        // a pair the kernel refuses is a pair the viewport does not show either.
        self.boolean_bodies_with(a, b, operation, fuzzy_tolerance, tools)
    }

    /// The clicked part's boolean: two outlines on one plane and depth, combined into pieces.
    fn boolean_outlines(
        &mut self,
        a: &str,
        b: &str,
        operation: cadio_kernel::capability::BooleanOperation,
    ) -> Result<&Feature, String> {
        let first = self.outline_of(a)?;
        let second = self.outline_of(b)?;
        if first.plane_name != second.plane_name
            || (first.below - second.below).abs() > 1e-9
            || (first.above - second.above).abs() > 1e-9
        {
            return Err(format!(
                "`{a}` and `{b}` are not prisms on the same plane and depth (`{}`, {} deep, \
                 against `{}`, {} deep), so their outlines cannot be combined",
                first.plane_name,
                first.below + first.above,
                second.plane_name,
                second.below + second.above
            ));
        }
        // One operation can leave more than one outline — a subtraction that cuts a plate
        // in two, a union of two boxes that do not touch — so each piece becomes its own
        // body rather than being forced into one profile.
        let pieces = cadio_kernel::combine_pieces(
            &first.profile,
            &second.profile,
            operation,
            cadio_model::Tolerance::default(),
        )
        .map_err(|error| error.to_string())?;
        let outline_points = |loop_: &[cadio_model::Segment]| -> Vec<serde_json::Value> {
            loop_
                .iter()
                .map(|segment| {
                    let start = segment.start();
                    serde_json::json!([start.x, start.y])
                })
                .collect()
        };
        let mut recipes = Vec::with_capacity(pieces.len());
        for (index, piece) in pieces.iter().enumerate() {
            let loops = piece.loops();
            let extent = piece.bounds();
            let mut params = serde_json::json!({
                "points": outline_points(&loops[0]),
                "width": (extent.1[0] - extent.0[0]).max(0.1),
                "height": (extent.1[1] - extent.0[1]).max(0.1),
                "below": first.below,
                "above": first.above,
                "plane": first.plane_name,
                "name": if pieces.len() == 1 {
                    format!("{a} {} {b}", operation_name(operation))
                } else {
                    format!("{a} {} {b} ({})", operation_name(operation), index + 1)
                },
            });
            if loops.len() > 1 {
                params["holes"] = serde_json::Value::Array(
                    loops[1..]
                        .iter()
                        .map(|hole| serde_json::Value::Array(outline_points(hole)))
                        .collect(),
                );
            }
            recipes.push(Recipe::new(cadio_model::commands::CREATE_PROFILE, params));
        }

        // One checkpoint for the whole operation: every piece is added and both sources
        // are suppressed between the same pair of states, so one undo puts the model back.
        let bodies = recipes
            .iter()
            .map(Self::build)
            .collect::<Result<Vec<_>, _>>()?;
        self.checkpoint();
        let mut made = Vec::with_capacity(recipes.len());
        for (recipe, body) in recipes.into_iter().zip(bodies) {
            made.push(self.push_feature(recipe, body, None));
        }
        for source in [a, b] {
            if let Some(feature) = self
                .document
                .features
                .iter_mut()
                .find(|feature| feature.id == source)
            {
                feature.suppressed = true;
            }
        }
        let first_made = made.first().cloned().unwrap_or_default();
        self.document
            .features
            .iter()
            .position(|feature| feature.id == first_made)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the combined body vanished".to_owned())
    }

    /// Combine two solids via the specialized analytic path, falling back to `general_fuse`
    /// when `solid_boolean::combine_bodies` returns `KernelError::Unsupported`.
    fn combine_solids_with_fuse_fallback(
        first: &cadio_model::Body,
        second: &cadio_model::Body,
        operation: cadio_kernel::capability::BooleanOperation,
    ) -> Result<(cadio_model::Body, Option<cadio_model::TopologyJournal>), String> {
        let tol = cadio_model::Tolerance::default();
        match cadio_kernel::solid_boolean::combine_bodies(first, second, operation, tol) {
            Ok(body) => Ok((body, None)),
            Err(unsupported @ cadio_kernel::KernelError::Unsupported { .. }) => {
                match cadio_kernel::fuse::general_fuse(first, second, operation, tol) {
                    Ok(result) => Ok((result.body, Some(result.journal))),
                    Err(cadio_kernel::KernelError::Unsupported { .. }) => {
                        Err(unsupported.to_string())
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// Combine two solids and any tool bodies under the stated fuzzy tolerance.
    ///
    /// A stated fuzzy tolerance only means something to the general cell decomposition, so it is
    /// stated there; without one the analytic pair keeps its place and its fallback.
    fn combine_solids_with_bodies(
        first: &cadio_model::Body,
        second: &cadio_model::Body,
        tools: &[std::sync::Arc<cadio_model::Body>],
        operation: cadio_kernel::capability::BooleanOperation,
        fuzzy_tolerance: Option<f64>,
    ) -> Result<(cadio_model::Body, Option<cadio_model::TopologyJournal>), String> {
        let tol = cadio_model::Tolerance::default();
        let options = cadio_kernel::fuse::FuseOptions {
            fuzzy_tolerance,
            ..Default::default()
        };
        if tools.is_empty() {
            if fuzzy_tolerance.is_none() {
                return Self::combine_solids_with_fuse_fallback(first, second, operation);
            }
            return match cadio_kernel::fuse::general_fuse_with_options(
                first, second, operation, options, tol,
            ) {
                Ok(result) => Ok((result.body, Some(result.journal))),
                // The analytic pair is still the honest answer when the decomposition refuses it.
                Err(cadio_kernel::KernelError::Unsupported { .. }) => {
                    Self::combine_solids_with_fuse_fallback(first, second, operation)
                }
                Err(error) => Err(error.to_string()),
            };
        }
        let mut bodies: Vec<&cadio_model::Body> = Vec::with_capacity(tools.len() + 2);
        bodies.push(first);
        bodies.push(second);
        bodies.extend(tools.iter().map(std::sync::Arc::as_ref));
        cadio_kernel::fuse::general_fuse_many(&bodies, operation, options, tol)
            .map(|result| (result.body, Some(result.journal)))
            .map_err(|error| error.to_string())
    }

    /// Combine the bodies the statements built, with the kernel's boolean of solids.
    ///
    /// The kernel states which pairs it combines and which it refuses; a pair outside the closure
    /// is reported in its words rather than approximated here. A stated fuzzy tolerance or a set
    /// of tool bodies is the general decomposition's work, not the analytic pair's.
    fn boolean_bodies_with(
        &mut self,
        a: &str,
        b: &str,
        operation: cadio_kernel::capability::BooleanOperation,
        fuzzy_tolerance: Option<f64>,
        tools: &[String],
    ) -> Result<&Feature, String> {
        let (first, first_recipe) = self.operand(a)?;
        let (second, second_recipe) = self.operand(b)?;
        let mut tool_bodies = Vec::with_capacity(tools.len());
        let mut tool_recipes = Vec::with_capacity(tools.len());
        for tool in tools {
            let (body, recipe) = self.operand(tool)?;
            tool_bodies.push(body);
            tool_recipes.push(recipe);
        }
        let (body, journal) = Self::combine_solids_with_bodies(
            &first,
            &second,
            &tool_bodies,
            operation,
            fuzzy_tolerance,
        )?;
        // The record this feature rebuilds from is the window's own body boolean, which carries
        // every operand's recipe: a later edit rebuilds the set without a session.
        let nested = |recipe: &Recipe| serde_json::json!({ "command": recipe.command, "params": recipe.params });
        let word = match operation {
            cadio_kernel::capability::BooleanOperation::Union => "union",
            cadio_kernel::capability::BooleanOperation::Intersection => "intersection",
            cadio_kernel::capability::BooleanOperation::Removal => "removal",
        };
        let mut params = serde_json::json!({
            "a": nested(&first_recipe),
            "b": nested(&second_recipe),
            "operation": word,
        });
        if let Some(fuzzy) = fuzzy_tolerance {
            params["fuzzy_tolerance"] = serde_json::json!(fuzzy);
        }
        if !tool_recipes.is_empty() {
            params["tools"] =
                serde_json::json!(tool_recipes.iter().map(nested).collect::<Vec<_>>());
        }
        let recipe = Recipe::new("doc.combine", params);
        self.checkpoint();
        let made = self.push_feature(
            recipe,
            body,
            Some(format!("{a} {} {b}", operation_name(operation))),
        );
        let a_resolved = self.resolve_feature_alias(a).to_owned();
        if let Some(made_body) = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == made)
            .and_then(|feature| feature.body.clone())
        {
            self.brep_scope.link_derived_feature(
                &a_resolved,
                &made,
                &first,
                made_body.as_ref(),
                journal.as_ref(),
            );
        }
        // One body survives, as after a boolean of outlines: the parts combined into it are
        // suppressed, so the viewport holds the solid the check measures rather than the pieces.
        for source in std::iter::once(a)
            .chain(std::iter::once(b))
            .chain(tools.iter().map(String::as_str))
        {
            let resolved = self.resolve_feature_alias(source).to_owned();
            if let Some(feature) = self
                .document
                .features
                .iter_mut()
                .find(|feature| feature.id == resolved)
            {
                feature.suppressed = true;
            }
        }
        self.document
            .features
            .iter()
            .position(|feature| feature.id == made)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the combined body vanished".to_owned())
    }

    /// A feature's body and the recipe that rebuilds it, for a boolean of two solids.
    fn operand(&self, id: &str) -> Result<(std::sync::Arc<cadio_model::Body>, Recipe), String> {
        let resolved_id = self.resolve_feature_alias(id);
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let raw_body = feature
            .body
            .clone()
            .ok_or_else(|| format!("`{id}` has no body to combine"))?;
        let body = match feature.placement.apply_body(raw_body.as_ref()) {
            std::borrow::Cow::Borrowed(_) => raw_body,
            std::borrow::Cow::Owned(placed) => std::sync::Arc::new(placed),
        };
        let recipe = feature
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be combined"))?;
        Ok((body, recipe))
    }

    /// The outline and sweep a feature was built from, when it is a prism of one loop.
    fn outline_of(&self, id: &str) -> Result<Outline, String> {
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let Some(body) = feature.body.as_ref() else {
            return Err(format!("`{id}` has no body to combine"));
        };
        let Some(sweep) = body.sweep else {
            return Err(format!(
                "`{id}` was not swept from an outline, so it cannot be combined"
            ));
        };
        let Some(recipe) = feature.recipe.as_ref() else {
            return Err(format!("`{id}` is fixture geometry and has no outline"));
        };
        let plane_name = recipe
            .params
            .get("plane")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("xy")
            .to_owned();
        // The outline is rebuilt from the recipe rather than read back from the body: the
        // recipe is what the feature means, and reading it back would guess.
        let profile = match recipe.command.as_str() {
            cadio_model::commands::CREATE_PROFILE => Self::profile_from_recipe(recipe)?,
            cadio_model::commands::CREATE_BODY => {
                let value = |key: &str, default: f64| -> f64 {
                    recipe
                        .params
                        .get(key)
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(default)
                };
                cadio_model::Profile::rectangle(value("width", 2.0), value("height", 3.0))
            }
            other => {
                return Err(format!(
                    "`{id}` was built by `{other}`, whose outline is not a straight-segment                      loop this closure combines"
                ));
            }
        };
        Ok(Outline {
            profile,
            plane_name,
            below: sweep.below,
            above: sweep.above,
        })
    }

    /// Build a body of revolution: one profile turned a full turn about a world axis.
    ///
    /// The profile is the one a part like this is drawn with — a ring between two radii,
    /// optionally tapering to a smaller radius at the top — on a plane through the axis,
    /// and the axis is part of the recipe so reopening rebuilds the same solid.
    pub fn create_revolve(
        &mut self,
        spec: Revolve,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let Revolve {
            angle,
            inner,
            outer,
            top,
            height,
            axis,
        } = spec;
        if (angle - 360.0).abs() > 1e-9 {
            return Err(
                "only a full turn is revolved; a partial turn needs caps at both ends of the \
                 sweep, which is a different construction"
                    .to_owned(),
            );
        }
        let mut params = serde_json::json!({
            "inner": inner,
            "outer": outer,
            "height": height,
            "angle": angle,
        });
        let top = if top > 0.0 { top } else { outer };
        params["top"] = serde_json::Value::from(top);
        if let Some(axis) = axis {
            params["axis"] = serde_json::Value::from(axis);
        }
        self.create_from(Recipe::new("doc.revolve", params), name)
    }

    /// The parameters each recipe command reads, so an edit cannot name a parameter that
    /// would be merged, saved and then ignored.
    fn known_params(command: &str) -> Option<&'static [&'static str]> {
        RECIPE_PARAMS
            .iter()
            .find(|(known, _)| *known == command)
            .map(|(_, params)| *params)
    }

    /// The part every creation shares: build, place beside what is there, and commit as
    /// one undo step.
    fn create_from(&mut self, recipe: Recipe, name: Option<String>) -> Result<&Feature, String> {
        let body = self.build_recipe(&recipe)?;
        self.checkpoint();
        let id = self.push_feature(recipe, body, name);
        self.document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the body vanished".to_owned())
    }

    /// Push a feature that has already been built, without a checkpoint of its own.
    ///
    /// The caller takes the checkpoint, so an operation that changes several things — a
    /// boolean, which adds a body and suppresses two — is still one undo step.
    /// Open a design project: its program, and the answer its own check printed.
    pub fn open_design(&mut self, dir: &std::path::Path) -> Result<(), String> {
        self.open_design_with(dir, None)
    }

    /// Open a design project whose builder keeps built bodies in `cache`.
    pub fn open_design_with(
        &mut self,
        dir: &std::path::Path,
        cache: Option<&std::path::Path>,
    ) -> Result<(), String> {
        let project =
            self::design::open_with_cache(dir, cache).map_err(|error| error.to_string())?;
        self.design = Some(project);
        // The revealed line may have changed on disk — an edit just did — so it is read again.
        // A stale line would show the old numbers and the next press would edit a different
        // literal than the one on screen.
        if let Some((file, line, _)) = self.design_reveal.clone() {
            self.design_reveal = None;
            self.reveal_source(&format!("{file}:{line}"));
        }
        Ok(())
    }

    /// Hold a design project, as an opened one would be.
    pub fn set_design(&mut self, project: self::design::Project) {
        self.design = Some(project);
    }

    /// The design project the window holds, if it opened one.
    pub fn design(&self) -> Option<&self::design::Project> {
        self.design.as_ref()
    }

    /// Go to the statement a finding came from: read the line and hold it, so a window can
    /// show the source rather than a path.
    pub fn reveal_source(&mut self, source: &str) -> Option<()> {
        let (file, line) = source.rsplit_once(':')?;
        let line: usize = line.parse().ok()?;
        let project = self.design.as_ref()?;
        let text = std::fs::read_to_string(project.dir.join(file)).ok()?;
        let snippet = text.lines().nth(line.checked_sub(1)?)?.trim().to_owned();
        self.design_reveal = Some((file.to_owned(), line, snippet));
        Some(())
    }

    /// The line the last reveal landed on.
    /// Why the window cannot show a design project's program, when it cannot.
    pub fn design_replay_note(&self) -> Option<&str> {
        self.design_replay_note.as_deref()
    }

    pub fn set_design_replay_note(&mut self, note: Option<String>) {
        self.design_replay_note = note;
    }

    pub fn design_reveal(&self) -> Option<&(String, usize, String)> {
        self.design_reveal.as_ref()
    }

    /// The identity the next created feature takes: the one a replay names, or the next
    /// free `f` number.
    fn take_id(&mut self) -> String {
        match self.expected_id.take() {
            Some(id) => {
                if let Some(number) = id
                    .strip_prefix('f')
                    .and_then(|digits| digits.parse::<u32>().ok())
                    && number >= self.document.next_feature
                {
                    self.document.next_feature = number + 1;
                }
                id
            }
            None => {
                let id = format!("f{}", self.document.next_feature);
                self.document.next_feature += 1;
                id
            }
        }
    }

    /// Name the identity the next created feature takes, and clear it afterwards.
    pub fn expect_id(&mut self, id: Option<String>) {
        self.expected_id = id;
    }

    /// Whether the feature being built is a statement of a design source.
    pub fn set_statement_record(&mut self, statement: bool) {
        self.statement_record = statement;
    }

    pub(super) fn register_feature_alias(&mut self, alias: &str, target: &str) {
        let resolved = self.resolve_feature_alias(target).to_owned();
        if alias != resolved {
            self.feature_aliases.insert(alias.to_owned(), resolved);
        }
    }

    pub(super) fn resolve_feature_alias<'a>(&'a self, id: &'a str) -> &'a str {
        let mut current = id;
        for _ in 0..16 {
            if self.document.features.iter().any(|f| f.id == current) {
                return current;
            }
            match self.feature_aliases.get(current) {
                Some(next) if next.as_str() != current => current = next.as_str(),
                _ => return current,
            }
        }
        current
    }

    fn push_feature(
        &mut self,
        recipe: Recipe,
        body: cadio_model::Body,
        name: Option<String>,
    ) -> String {
        // A statement already states where its body is: the source's own coordinates are the
        // frame the check measures in, so a placement on top would show the part somewhere the
        // rules never looked. A clicked body has no such frame, and goes beside the last one.
        let is_face_profile = recipe.command == cadio_model::commands::CREATE_PROFILE
            && recipe
                .params
                .get("at")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                .abs()
                > 1e-9;
        let placement = if self.statement_record || is_face_profile {
            Placement::default()
        } else {
            self.next_placement(Self::body_extent(&body))
        };
        let id = self.take_id();
        let name = name.unwrap_or_else(|| {
            // A design statement is named by its part: the source wrote `base/wall`, and a row
            // that reads "base" is what a person wrote down.
            if self.statement_record {
                id.split('/').next().unwrap_or(&id).to_owned()
            } else {
                format!("Body {id}")
            }
        });
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id: id.clone(),
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: Self::body_extent(&body) as f32,
            body: Some(std::sync::Arc::new(body)),
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        id
    }

    /// Where a newly built body goes: beside whatever is already there.
    ///
    /// A person's first act after creating two bodies is to look at both, so a new
    /// body is placed to the right of the last one instead of on top of it.
    fn next_placement(&self, extent: f64) -> Placement {
        let Some(last) = self.document.features.last() else {
            return Placement::default();
        };
        let Some(body) = last.body.as_ref() else {
            return Placement::default();
        };
        // Bodies are built about their own centre, so the gap is measured from
        // half of each body plus the space a person wants between them.
        let last_extent = Self::body_extent(body);
        Placement::at(
            last.placement.x + last_extent * 0.5 + extent * 0.5 + 10.0,
            0.0,
            0.0,
        )
    }

    /// How wide the docks were the last time this document was arranged.
    pub fn layout(&self) -> Option<(f32, f32)> {
        self.document.layout.map(|l| (l.browser, l.properties))
    }

    /// Remember the dock widths in the document, so reopening restores them.
    ///
    /// Deliberately not an edit: moving a dock does not change the model, so it does not
    /// bump the revision or mark the document dirty — a person who is only arranging the
    /// window should not be told they have unsaved work. The widths still travel with the
    /// next save, because saving writes them from here.
    pub fn set_layout(&mut self, browser: f32, properties: f32) {
        let layout = cadio_model::document::Layout {
            browser,
            properties,
        };
        self.document.layout = Some(layout);
    }

    /// The unit this document is written in.
    pub fn unit(&self) -> Unit {
        self.document.units
    }

    /// Take the unit from a document being replayed.
    pub fn set_units(&mut self, units: Unit) {
        self.document.units = units;
    }

    /// Engineering drawing title-block metadata for the active document.
    pub fn title_block(&self) -> cadio_kernel::hlr::TitleBlock {
        let mut tb = self.document.title_block.clone();
        tb.unit_label = self.unit().as_str().to_owned();
        tb
    }

    /// Update engineering drawing title-block fields in one undoable step.
    pub fn set_title_block(
        &mut self,
        title: Option<&str>,
        part_number: Option<&str>,
        author: Option<&str>,
        revision: Option<&str>,
    ) -> Result<cadio_kernel::hlr::TitleBlock, String> {
        if title.is_none() && part_number.is_none() && author.is_none() && revision.is_none() {
            return Err(
                "specify at least one title block field (`title`, `part_number`, `author`, or `revision`)"
                    .to_owned(),
            );
        }
        let check = |label: &str, value: Option<&str>| -> Result<Option<String>, String> {
            match value {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        Err(format!("title block `{label}` cannot be empty"))
                    } else {
                        Ok(Some(trimmed.to_owned()))
                    }
                }
                None => Ok(None),
            }
        };
        let next_title = check("title", title)?;
        let next_part_number = check("part_number", part_number)?;
        let next_author = check("author", author)?;
        let next_revision = check("revision", revision)?;

        self.checkpoint();
        if let Some(v) = next_title {
            self.document.title_block.title = v;
        }
        if let Some(v) = next_part_number {
            self.document.title_block.part_number = v;
        }
        if let Some(v) = next_author {
            self.document.title_block.author = v;
        }
        if let Some(v) = next_revision {
            self.document.title_block.revision = v;
        }
        self.document.title_block.unit_label = self.unit().as_str().to_owned();
        Ok(self.title_block())
    }

    /// Named parameter expressions declared on this document.
    pub fn parameters(&self) -> &std::collections::BTreeMap<String, String> {
        &self.document.parameters
    }

    /// Binding expressions (`<record_id>.<field_path> -> <expr>`) on this document.
    pub fn bindings(&self) -> &std::collections::BTreeMap<String, String> {
        &self.document.bindings
    }

    /// Cached evaluated scalar values for all declared parameters.
    pub fn evaluated_parameters(&self) -> &std::collections::BTreeMap<String, f64> {
        &self.document.evaluated_parameters
    }

    /// Cached evaluated scalar values for all active bindings.
    pub fn evaluated_bindings(&self) -> &std::collections::BTreeMap<String, f64> {
        &self.document.evaluated_bindings
    }

    pub(super) fn set_parameter_state(
        &mut self,
        parameters: std::collections::BTreeMap<String, String>,
        bindings: std::collections::BTreeMap<String, String>,
        evaluated_parameters: std::collections::BTreeMap<String, f64>,
        evaluated_bindings: std::collections::BTreeMap<String, f64>,
    ) {
        self.document.parameters = parameters;
        self.document.bindings = bindings;
        self.document.evaluated_parameters = evaluated_parameters;
        self.document.evaluated_bindings = evaluated_bindings;
    }

    /// Named parameter configurations declared on this document.
    pub fn configurations(
        &self,
    ) -> &std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>> {
        &self.document.configurations
    }

    /// Optional human-readable descriptions keyed by configuration name.
    pub fn configuration_descriptions(&self) -> &std::collections::BTreeMap<String, String> {
        &self.document.configuration_descriptions
    }

    /// Active configuration name whose parameter overrides apply during evaluation, if any.
    pub fn active_configuration(&self) -> Option<&str> {
        self.document.active_configuration.as_deref()
    }

    pub(super) fn set_configuration_state(
        &mut self,
        configurations: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
        active_configuration: Option<String>,
    ) {
        self.document.configurations = configurations;
        self.document.active_configuration = active_configuration;
    }

    /// User-authored Rust DSL source buffer when the active document came from `doc.apply_rust_dsl`.
    pub fn authored_rust_source(&self) -> Option<&str> {
        self.document.authored_rust_source.as_deref()
    }

    /// Strict AST ownership map classifying every emitted numeric parameter in `authored_rust_source`.
    pub fn ast_bindings(&self) -> Option<&cadio_design::AstBindingMap> {
        self.document.ast_bindings.as_ref()
    }

    /// Store or clear the user-authored Rust DSL source buffer and AST ownership map.
    pub fn set_rust_dsl_state(
        &mut self,
        authored_rust_source: Option<String>,
        ast_bindings: Option<cadio_design::AstBindingMap>,
    ) {
        self.document.authored_rust_source = authored_rust_source;
        self.document.ast_bindings = ast_bindings;
    }

    /// Look up the `(record_index, AstOwnership)` for `(feature_id, key)` when AST ownership is active.
    pub fn ast_ownership_for_feature_param(
        &self,
        feature_id: &str,
        key: &str,
    ) -> Option<(usize, &cadio_design::AstOwnership)> {
        let bindings = self.document.ast_bindings.as_ref()?;
        for (record_index, record) in self.program.iter().enumerate().rev() {
            let matches_record = record.id == feature_id
                || record
                    .resolved
                    .get("created")
                    .is_some_and(|ids| ids.iter().any(|id| id == feature_id))
                || record
                    .resolved
                    .get("target")
                    .is_some_and(|ids| ids.iter().any(|id| id == feature_id))
                || record.params.get("id").and_then(serde_json::Value::as_str) == Some(feature_id);
            if !matches_record {
                continue;
            }
            if let Some(ownership) = bindings.get(record_index, key) {
                return Some((record_index, ownership));
            }
        }
        None
    }

    /// Return `(binding_target, expr)` when a feature parameter row (`feature_id`, `key`) is
    /// driven by an active document parameter binding.
    pub fn binding_for_feature_param(&self, feature_id: &str, key: &str) -> Option<(&str, &str)> {
        for record in self.program.iter().rev() {
            let matches_record = record.id == feature_id
                || record
                    .resolved
                    .get("created")
                    .is_some_and(|ids| ids.iter().any(|id| id == feature_id))
                || record
                    .resolved
                    .get("target")
                    .is_some_and(|ids| ids.iter().any(|id| id == feature_id));
            if !matches_record {
                continue;
            }
            let direct = format!("{}.{key}", record.id);
            if let Some((target, expr)) = self.document.bindings.get_key_value(&direct) {
                return Some((target.as_str(), expr.as_str()));
            }
            let nested = format!("{}.params.{key}", record.id);
            if let Some((target, expr)) = self.document.bindings.get_key_value(&nested) {
                return Some((target.as_str(), expr.as_str()));
            }
        }
        let direct_feature = format!("{feature_id}.{key}");
        self.document
            .bindings
            .get_key_value(&direct_feature)
            .map(|(target, expr)| (target.as_str(), expr.as_str()))
    }

    fn resolve_binding_record_id(&self, raw_id: &str) -> Option<String> {
        if self.program.iter().any(|record| record.id == raw_id) {
            return Some(raw_id.to_owned());
        }
        self.program
            .iter()
            .find(|record| {
                record
                    .resolved
                    .get("created")
                    .is_some_and(|ids| ids.iter().any(|id| id == raw_id))
            })
            .map(|record| record.id.clone())
    }

    fn build_cadio_document(
        &self,
        parameters: std::collections::BTreeMap<String, String>,
        bindings: std::collections::BTreeMap<String, String>,
        configurations: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
        active_configuration: Option<String>,
    ) -> cadio_model::Document {
        let mut doc = cadio_model::Document::new(
            cadio_model::DocumentId::new("document").expect("a constant id is valid"),
            self.name(),
            self.unit(),
        );
        doc.layout = self
            .layout()
            .map(|(browser, properties)| cadio_model::document::Layout {
                browser,
                properties,
            });
        doc.parameters = parameters;
        doc.bindings = bindings;
        doc.configurations = configurations;
        doc.active_configuration = active_configuration;
        doc.program = self.program.clone();
        doc
    }

    fn apply_document_evaluation(
        &mut self,
        registry: &Registry,
        mut doc: cadio_model::Document,
        next_descriptions: std::collections::BTreeMap<String, String>,
    ) -> Result<EvaluatedParameters, String> {
        let eval_params = doc.evaluate_parameters().map_err(|err| err.to_string())?;
        let eval_bindings = doc.resolve_bindings().map_err(|err| err.to_string())?;

        if doc.program != self.program {
            let mut replayed =
                program::replay_with_prior_scope(registry, &doc, Some(&self.brep_scope))
                    .map_err(|err| err.to_string())?;
            replayed.document.parameters = doc.parameters;
            replayed.document.bindings = doc.bindings;
            replayed.document.configurations = doc.configurations;
            replayed.document.configuration_descriptions = next_descriptions;
            replayed.document.active_configuration = doc.active_configuration;
            replayed.document.evaluated_parameters = eval_params.clone();
            replayed.document.evaluated_bindings = eval_bindings.clone();
            replayed.document.title_block = self.document.title_block.clone();
            self.apply_document_state(replayed.document, doc.program, replayed.brep_scope);
        } else {
            self.checkpoint();
            self.document.parameters = doc.parameters;
            self.document.bindings = doc.bindings;
            self.document.configurations = doc.configurations;
            self.document.configuration_descriptions = next_descriptions;
            self.document.active_configuration = doc.active_configuration;
            self.document.evaluated_parameters = eval_params.clone();
            self.document.evaluated_bindings = eval_bindings.clone();
        }
        Ok(EvaluatedParameters {
            parameters: eval_params,
            bindings: eval_bindings,
        })
    }

    /// Validate parameters and bindings, resolve binding values into matching `program` records,
    /// and rebuild affected features atomically in one undo step.
    pub fn apply_parameter_changes(
        &mut self,
        registry: &Registry,
        next_parameters: std::collections::BTreeMap<String, String>,
        next_bindings: std::collections::BTreeMap<String, String>,
    ) -> Result<EvaluatedParameters, String> {
        let doc = self.build_cadio_document(
            next_parameters,
            next_bindings,
            self.document.configurations.clone(),
            self.document.active_configuration.clone(),
        );
        self.apply_document_evaluation(
            registry,
            doc,
            self.document.configuration_descriptions.clone(),
        )
    }

    /// Create or update a named parameter configuration and rebuild active bindings if this
    /// configuration is currently active, in one undo step.
    pub fn set_configuration(
        &mut self,
        registry: &Registry,
        name: &str,
        parameters: std::collections::BTreeMap<String, f64>,
        description: Option<&str>,
    ) -> Result<(), String> {
        let trimmed = name.trim();
        if trimmed.is_empty()
            || !trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return Err(format!("invalid configuration name `{name}`"));
        }
        let mut clean_params = std::collections::BTreeMap::new();
        for (key, value) in parameters {
            if !cadio_model::is_valid_identifier(&key) {
                return Err(format!("invalid parameter identifier `{key}`"));
            }
            if key == "pi" || key == "PI" {
                return Err(format!("cannot shadow built-in constant `{key}`"));
            }
            if !value.is_finite() {
                return Err(format!(
                    "configuration parameter `{key}` must have a finite value"
                ));
            }
            let clean = if value == 0.0 { 0.0 } else { value };
            clean_params.insert(key, clean);
        }
        let mut next_configs = self.document.configurations.clone();
        next_configs.insert(trimmed.to_owned(), clean_params);
        let mut next_descriptions = self.document.configuration_descriptions.clone();
        if let Some(desc) = description.map(str::trim).filter(|s| !s.is_empty()) {
            next_descriptions.insert(trimmed.to_owned(), desc.to_owned());
        } else if description.is_some() {
            next_descriptions.remove(trimmed);
        }

        if self.document.active_configuration.as_deref() == Some(trimmed) {
            let doc = self.build_cadio_document(
                self.document.parameters.clone(),
                self.document.bindings.clone(),
                next_configs,
                self.document.active_configuration.clone(),
            );
            self.apply_document_evaluation(registry, doc, next_descriptions)?;
        } else {
            self.checkpoint();
            self.document.configurations = next_configs;
            self.document.configuration_descriptions = next_descriptions;
        }
        Ok(())
    }

    /// Remove a named configuration in one undo step, clearing `active_configuration` and
    /// rebuilding dependent features when the removed configuration was active.
    pub fn remove_configuration(
        &mut self,
        registry: &Registry,
        name: &str,
    ) -> Result<bool, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("configuration removal names no configuration identity".to_owned());
        }
        if !self.document.configurations.contains_key(trimmed) {
            return Err(format!("no configuration `{trimmed}`"));
        }
        let mut next_configs = self.document.configurations.clone();
        next_configs.remove(trimmed);
        let mut next_descriptions = self.document.configuration_descriptions.clone();
        next_descriptions.remove(trimmed);
        let was_active = self.document.active_configuration.as_deref() == Some(trimmed);
        if was_active {
            let doc = self.build_cadio_document(
                self.document.parameters.clone(),
                self.document.bindings.clone(),
                next_configs,
                None,
            );
            self.apply_document_evaluation(registry, doc, next_descriptions)?;
        } else {
            self.checkpoint();
            self.document.configurations = next_configs;
            self.document.configuration_descriptions = next_descriptions;
        }
        Ok(was_active)
    }

    /// Activate a declared configuration, applying its parameter overrides and rebuilding
    /// dependent features atomically in one undo step.
    pub fn activate_configuration(
        &mut self,
        registry: &Registry,
        name: &str,
    ) -> Result<EvaluatedParameters, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("configuration activation names no configuration identity".to_owned());
        }
        if !self.document.configurations.contains_key(trimmed) {
            return Err(format!("unknown configuration `{trimmed}`"));
        }
        let mut doc = self.build_cadio_document(
            self.document.parameters.clone(),
            self.document.bindings.clone(),
            self.document.configurations.clone(),
            Some(trimmed.to_owned()),
        );
        if self.document.active_configuration.as_deref() == Some(trimmed) {
            let eval_params = doc.evaluate_parameters().map_err(|err| err.to_string())?;
            let eval_bindings = doc.resolve_bindings().map_err(|err| err.to_string())?;
            if doc.program == self.program
                && eval_params == self.document.evaluated_parameters
                && eval_bindings == self.document.evaluated_bindings
            {
                return Ok(EvaluatedParameters {
                    parameters: eval_params,
                    bindings: eval_bindings,
                });
            }
            let doc = self.build_cadio_document(
                self.document.parameters.clone(),
                self.document.bindings.clone(),
                self.document.configurations.clone(),
                Some(trimmed.to_owned()),
            );
            return self.apply_document_evaluation(
                registry,
                doc,
                self.document.configuration_descriptions.clone(),
            );
        }
        self.apply_document_evaluation(
            registry,
            doc,
            self.document.configuration_descriptions.clone(),
        )
    }

    /// Create or update a named parameter expression and rebuild any bound features atomically.
    pub fn set_parameter(
        &mut self,
        registry: &Registry,
        name: &str,
        expr: &str,
    ) -> Result<f64, String> {
        if !cadio_model::is_valid_identifier(name) {
            return Err(format!("invalid parameter identifier `{name}`"));
        }
        if name == "pi" || name == "PI" {
            return Err(format!("cannot shadow built-in constant `{name}`"));
        }
        let expr = expr.trim();
        if expr.is_empty() {
            return Err("parameter expression must not be empty".to_owned());
        }
        let mut next_parameters = self.document.parameters.clone();
        next_parameters.insert(name.to_owned(), expr.to_owned());
        let evaluated = self.apply_parameter_changes(
            registry,
            next_parameters,
            self.document.bindings.clone(),
        )?;
        evaluated
            .parameters
            .get(name)
            .copied()
            .ok_or_else(|| format!("parameter `{name}` failed to evaluate"))
    }

    /// Remove a declared parameter if it is not referenced by any other parameter or binding.
    pub fn remove_parameter(&mut self, name: &str) -> Result<(), String> {
        if !self.document.parameters.contains_key(name) {
            return Err(format!("no parameter `{name}`"));
        }
        for (other_name, expr) in &self.document.parameters {
            if other_name == name {
                continue;
            }
            if let Ok(refs) = cadio_model::referenced_identifiers(expr)
                && refs.iter().any(|ident| ident == name)
            {
                return Err(format!(
                    "parameter `{name}` is still referenced by parameter `{other_name}`"
                ));
            }
        }
        for (target, expr) in &self.document.bindings {
            if let Ok(refs) = cadio_model::referenced_identifiers(expr)
                && refs.iter().any(|ident| ident == name)
            {
                return Err(format!(
                    "parameter `{name}` is still referenced by binding `{target}`"
                ));
            }
        }
        self.checkpoint();
        self.document.parameters.remove(name);
        self.document.evaluated_parameters.remove(name);
        Ok(())
    }

    /// Bind or unbind `<record_id>.<field_path>` to an expression and rebuild atomically.
    pub fn bind_parameter(
        &mut self,
        registry: &Registry,
        raw_target: &str,
        expr: Option<&str>,
    ) -> Result<(String, Option<f64>), String> {
        let (raw_record, field_path) =
            cadio_model::parse_binding_target(raw_target).ok_or_else(|| {
                format!("binding target `{raw_target}` must be written `<record_id>.<field_path>`")
            })?;
        let mut next_bindings = self.document.bindings.clone();
        match expr {
            Some(expr_src) => {
                let expr_src = expr_src.trim();
                if expr_src.is_empty() {
                    return Err("binding expression must not be empty".to_owned());
                }
                let record_id = self
                    .resolve_binding_record_id(raw_record)
                    .ok_or_else(|| format!("no record with id `{raw_record}`"))?;
                let target = format!("{record_id}.{field_path}");
                next_bindings.insert(target.clone(), expr_src.to_owned());
                let evaluated = self.apply_parameter_changes(
                    registry,
                    self.document.parameters.clone(),
                    next_bindings,
                )?;
                let value = evaluated.bindings.get(&target).copied();
                Ok((target, value))
            }
            None => {
                let exact = raw_target.to_owned();
                let resolved = self
                    .resolve_binding_record_id(raw_record)
                    .map(|record_id| format!("{record_id}.{field_path}"));
                let removed_key = if next_bindings.remove(&exact).is_some() {
                    exact
                } else if let Some(key) = resolved.filter(|k| next_bindings.remove(k).is_some()) {
                    key
                } else {
                    return Err(format!("no binding for `{raw_target}`"));
                };
                self.apply_parameter_changes(
                    registry,
                    self.document.parameters.clone(),
                    next_bindings,
                )?;
                Ok((removed_key, None))
            }
        }
    }

    /// How wide a body is along x, in model units.
    ///
    /// Vertices alone are not enough: a cylinder's only vertices sit on its seam,
    /// so its width comes from the radius of its circular edges.
    pub fn body_extent(body: &cadio_model::Body) -> f64 {
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for vertex in &body.vertices {
            low = low.min(vertex.point.x);
            high = high.max(vertex.point.x);
        }
        for curve in &body.curves {
            if let cadio_model::CurveDef::Circle { centre, radius, .. } = curve {
                low = low.min(centre.x - radius);
                high = high.max(centre.x + radius);
            }
        }
        if low.is_finite() && high.is_finite() {
            (high - low).max(1.0)
        } else {
            1.0
        }
    }

    /// Cut a hole through a box feature.
    ///
    /// The feature's recipe becomes the cut, so the hole rebuilds with its
    /// parameters like any other shape, and replaying a document reproduces it.
    /// Union, subtract or intersect two bodies whose faces are planes.
    ///
    /// The sources are suppressed rather than deleted, as everywhere else, and the result
    /// carries both recipes so a saved document replays it.
    pub fn combine_bodies(&mut self, a: &str, b: &str, operation: &str) -> Result<Feature, String> {
        let recipe_of = |session: &Session, id: &str| -> Result<Recipe, String> {
            let feature = session
                .document
                .features
                .iter()
                .find(|feature| feature.id == id)
                .ok_or_else(|| format!("no feature `{id}`"))?;
            feature
                .recipe
                .clone()
                .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be combined"))
        };
        if a == b {
            return Err("a body cannot be combined with itself".to_owned());
        }
        let word = match operation {
            "union" | "removal" | "intersection" => operation,
            other => return Err(format!("`{other}` is not a boolean operation")),
        };
        let params = serde_json::json!({
            "a": serde_json::to_value(&recipe_of(self, a)?).map_err(|e| e.to_string())?,
            "b": serde_json::to_value(&recipe_of(self, b)?).map_err(|e| e.to_string())?,
            "operation": word,
        });
        let recipe = Recipe::new("doc.combine", params);
        let parent_body = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == a)
            .and_then(|feature| feature.body.clone());
        let body = self.build_recipe(&recipe)?;
        self.checkpoint();
        let id = self.push_feature(recipe, body, Some(format!("{a} {word} {b}")));
        if let (Some(parent), Some(made_body)) = (
            parent_body.as_deref(),
            self.document
                .features
                .iter()
                .find(|feature| feature.id == id)
                .and_then(|feature| feature.body.clone()),
        ) {
            self.brep_scope
                .link_derived_feature(a, &id, parent, made_body.as_ref(), None);
        }
        for source in [a, b] {
            if let Some(feature) = self
                .document
                .features
                .iter_mut()
                .find(|feature| feature.id == source)
            {
                feature.suppressed = true;
            }
        }
        self.document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .cloned()
            .ok_or_else(|| "the combined body vanished".to_owned())
    }

    /// Read a body out of a STEP file, keeping the path so a rebuild re-reads it.
    ///
    /// The file's unit has to be the document's: importing across units is a conversion this
    /// closure does not have, and a silent one would be a number nothing else agrees with.
    pub fn import_step(&mut self, path: &str) -> Result<Feature, String> {
        let (feature, _) = self.import_step_with_report(path)?;
        Ok(feature)
    }

    /// Read a body out of a STEP file together with its non-mutating Stage 3 diagnostic report.
    pub fn import_step_with_report(
        &mut self,
        path: &str,
    ) -> Result<(Feature, cadio_exchange::StepImportReport), String> {
        let (body, report) = cadio_exchange::read_step_with_report(std::path::Path::new(path))
            .map_err(|error| format!("{path}: {error}"))?;
        if report.unit != self.unit() {
            return Err(format!(
                "{path} is in {} and the document is in {}: importing across units needs a \
                 conversion this reader does not have",
                report.unit.as_str(),
                self.unit().as_str()
            ));
        }
        let recipe = Recipe::new("doc.import_step", serde_json::json!({ "path": path }));
        self.checkpoint();
        let id = self.push_feature(recipe, body, Some(format!("Imported {path}")));
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .cloned()
            .ok_or_else(|| "the imported body vanished".to_owned())?;
        Ok((feature, report))
    }

    /// Import closed 2D contours from DXF or SVG and extrude each `Profile` in one undo step.
    pub fn import_2d_profiles(
        &mut self,
        command_id: &str,
        path: &str,
        below: Option<f64>,
        above: Option<f64>,
        plane: Option<&str>,
        name: Option<String>,
    ) -> Result<Vec<String>, String> {
        if path.trim().is_empty() {
            return Err("name a path for the file: import path cannot be empty".to_owned());
        }
        let unit = self.unit();
        let below = below.unwrap_or_else(cadio_model::commands::default_depth);
        let above = above.unwrap_or_else(cadio_model::commands::default_depth);
        let plane_word = plane.unwrap_or("xy");
        let sketch_plane = cadio_model::commands::plane(Some(plane_word))?;

        let profiles = match command_id {
            "doc.import_dxf" => cadio_exchange::read_dxf_profiles(std::path::Path::new(path), unit)
                .map_err(|error| format!("{path}: {error}"))?,
            "doc.import_svg" => cadio_exchange::read_svg_profiles(std::path::Path::new(path), unit)
                .map_err(|error| format!("{path}: {error}"))?,
            other => return Err(format!("unsupported 2D profile import command `{other}`")),
        };
        if profiles.is_empty() {
            return Err(format!("{path}: contains no closed 2D contours"));
        }

        let tol = cadio_model::Tolerance::default();
        let mut bodies = Vec::with_capacity(profiles.len());
        for profile in &profiles {
            let body = cadio_kernel::extrude_on(
                profile,
                sketch_plane,
                cadio_kernel::Limit::offset(below),
                cadio_kernel::Limit::offset(above),
                tol,
            )
            .map_err(|error| format!("{path}: {error}"))?;
            bodies.push(body);
        }

        let count = bodies.len();
        self.checkpoint();
        let mut ids = Vec::with_capacity(count);
        for (index, body) in bodies.into_iter().enumerate() {
            let mut params = serde_json::json!({
                "path": path,
                "index": index,
                "below": below,
                "above": above,
                "plane": plane_word,
                "unit": unit.as_str(),
            });
            if let Some(base) = &name {
                params["name"] = serde_json::json!(base);
            }
            let feature_name = name.as_ref().map(|base| {
                if count == 1 {
                    base.clone()
                } else {
                    format!("{base} ({})", index + 1)
                }
            });
            let id = self.push_feature(Recipe::new(command_id, params), body, feature_name);
            ids.push(id);
        }
        Ok(ids)
    }

    /// Read an assembly: one **definition** and one **occurrence** per instance.
    ///
    /// The product chain states a part and where each copy of it sits, so that is what the document
    /// gets: the part once, hidden, and an occurrence of it at each placed position. Copying the body
    /// per instance would draw the right picture and lose the structure — `observe.bom` would answer
    /// nothing, because a bill is the occurrences of a definition summed, not a list of bodies.
    pub fn import_assembly(&mut self, path: &str) -> Result<Vec<Feature>, String> {
        let assembly = cadio_exchange::read_assembly(std::path::Path::new(path))
            .map_err(|error| format!("{path}: {error}"))?;
        if assembly.unit != self.unit() {
            return Err(format!(
                "{path} is in {} and the document is in {}: importing across units needs a \
                 conversion this reader does not have",
                assembly.unit.as_str(),
                self.unit().as_str()
            ));
        }
        let Some(first) = assembly.instances.first() else {
            return Err(format!(
                "{path} states no instance, so there is no part to place"
            ));
        };
        self.checkpoint();
        // The part itself, read from the file's own first instance and hidden: the file states where
        // its copies sit, not where the part lives, so drawing the definition too would draw a body
        // nobody placed.
        let definition = self.push_feature(
            Recipe::new(
                "doc.import_assembly",
                serde_json::json!({ "path": path, "instance": 0 }),
            ),
            first.body.clone(),
            Some(first.name.clone()),
        );
        if let Some(feature) = self
            .document
            .features
            .iter_mut()
            .find(|feature| feature.id == definition)
        {
            feature.placement = Placement::default();
            feature.hidden = true;
        }
        let mut made = Vec::with_capacity(assembly.instances.len() + 1);
        made.extend(
            self.document
                .features
                .iter()
                .find(|feature| feature.id == definition)
                .cloned(),
        );
        for instance in &assembly.instances {
            let placed = self
                .occurrence_inner(
                    &definition,
                    Placement {
                        x: instance.at[0],
                        y: instance.at[1],
                        z: instance.at[2],
                        spin: instance.spin,
                        tilt: 0.0,
                        roll: 0.0,
                    },
                    1,
                    None,
                    false,
                )?
                .clone();
            made.push(placed);
        }
        Ok(made)
    }

    /// Remove one body from another with the kernel's general removal.
    ///
    /// The two sources are suppressed rather than deleted, and the cut carries their
    /// recipes, so a saved document replays it and a reopen rebuilds it without guessing.
    pub fn cut_with(&mut self, target: &str, tool: &str) -> Result<Feature, String> {
        let recipe_and_body_of =
            |session: &Session,
             id: &str|
             -> Result<(Recipe, std::sync::Arc<cadio_model::Body>), String> {
                let feature = session
                    .document
                    .features
                    .iter()
                    .find(|feature| feature.id == id)
                    .ok_or_else(|| format!("no feature `{id}`"))?;
                let recipe = feature
                    .recipe
                    .clone()
                    .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to cut"))?;
                if recipe.command == "doc.occurrence" {
                    return Err(format!(
                        "`{id}` is a part seen in a position, not the part: cut the definition"
                    ));
                }
                let body = match feature.body.clone() {
                    Some(body) => body,
                    None => std::sync::Arc::new(Self::build(&recipe)?),
                };
                Ok((recipe, body))
            };
        let (target_recipe, target_body) = recipe_and_body_of(self, target)?;
        let (tool_recipe, tool_body) = recipe_and_body_of(self, tool)?;
        if target == tool {
            return Err("a body cannot be cut out of itself".to_owned());
        }
        let params = serde_json::json!({
            "target": serde_json::to_value(&target_recipe).map_err(|error| error.to_string())?,
            "tool": serde_json::to_value(&tool_recipe).map_err(|error| error.to_string())?,
        });
        let recipe = Recipe::new("doc.cut", params);
        let (body, journal) = cadio_kernel::boolean::cut_journalled(&target_body, &tool_body)
            .map_err(|error| error.to_string())?;

        self.checkpoint();
        let id = self.push_feature(recipe, body, Some(format!("{target} cut by {tool}")));
        if let Some(cut_body) = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .and_then(|feature| feature.body.clone())
        {
            self.brep_scope.link_derived_feature(
                target,
                &id,
                &target_body,
                cut_body.as_ref(),
                Some(&journal),
            );
        }
        for source in [target, tool] {
            if let Some(feature) = self
                .document
                .features
                .iter_mut()
                .find(|feature| feature.id == source)
            {
                feature.suppressed = true;
            }
        }
        self.document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .cloned()
            .ok_or_else(|| "the cut vanished".to_owned())
    }

    pub fn cut_hole(&mut self, id: &str, radius: f64) -> Result<Feature, String> {
        self.cut_hole_at(id, radius, 0.0, 0.0)
    }

    pub fn cut_hole_at(
        &mut self,
        id: &str,
        radius: f64,
        hole_x: f64,
        hole_y: f64,
    ) -> Result<Feature, String> {
        if !hole_x.is_finite() || !hole_y.is_finite() {
            return Err("the hole centre coordinates must be finite".to_owned());
        }
        let resolved_id = self.resolve_feature_alias(id).to_owned();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be cut"))?;
        if recipe.command == "doc.cut_hole" {
            return Err(format!("`{id}` already has a hole"));
        }
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "a hole can only be cut through a box, not through `{}`",
                recipe.command
            ));
        }

        let mut params = recipe.params.clone();
        let Some(object) = params.as_object_mut() else {
            return Err("parameters must be an object".to_owned());
        };
        object.insert("hole_x".to_owned(), serde_json::json!(hole_x));
        object.insert("hole_y".to_owned(), serde_json::json!(hole_y));
        object.insert("radius".to_owned(), serde_json::json!(radius));
        let next = Recipe::new("doc.cut_hole", params);
        let body = Self::build(&next)?;

        let old_body = self.document.features[index].body.clone();
        self.checkpoint();
        if let Some(old_body) = old_body.as_deref() {
            self.brep_scope
                .record_rebuild_transition(id, old_body, &body);
        } else {
            self.brep_scope.seed_body(id, &body);
        }
        let feature = &mut self.document.features[index];
        feature.recipe = Some(next);
        feature.body = Some(std::sync::Arc::new(body));
        self.refresh_occurrences();
        Ok(self.document.features[index].clone())
    }

    /// Merge a rod through a box feature.
    ///
    /// A union, in the one closure the kernel states: a z-parallel rod that passes
    /// entirely through the box with both ends outside it. The recipe becomes the
    /// union, so the rod rebuilds with its parameters.
    pub fn union_rod(&mut self, id: &str, radius: f64, reach: f64) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be merged with"))?;
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "a rod can only be merged with a box, not with `{}`",
                recipe.command
            ));
        }

        let mut params = recipe.params.clone();
        let Some(object) = params.as_object_mut() else {
            return Err("parameters must be an object".to_owned());
        };
        object.insert("hole_x".to_owned(), serde_json::json!(0.0));
        object.insert("hole_y".to_owned(), serde_json::json!(0.0));
        object.insert("radius".to_owned(), serde_json::json!(radius));
        object.insert("reach".to_owned(), serde_json::json!(reach));
        let next = Recipe::new("doc.union_rod", params);
        let body = Self::build(&next)?;

        let old_body = self.document.features[index].body.clone();
        self.checkpoint();
        if let Some(old_body) = old_body.as_deref() {
            self.brep_scope
                .record_rebuild_transition(id, old_body, &body);
        } else {
            self.brep_scope.seed_body(id, &body);
        }
        let feature = &mut self.document.features[index];
        feature.recipe = Some(next);
        feature.body = Some(std::sync::Arc::new(body));
        self.refresh_occurrences();
        Ok(self.document.features[index].clone())
    }

    /// Move a feature's body. One undo step, and no rebuild: moving a body is not
    /// re-modelling it.
    pub fn place_feature(&mut self, id: &str, placement: Placement) -> Result<Feature, String> {
        let resolved_id = self.resolve_feature_alias(id).to_owned();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        self.checkpoint();
        let normalised = placement.normalised();
        self.document
            .base_placements
            .insert(resolved_id, normalised.to_occurrence_placement());
        self.document.features[index].placement = normalised;
        self.refresh_occurrences();
        self.invalidate_scene_cache();
        Ok(self.document.features[index].clone())
    }

    fn unit_mm(unit: Unit) -> f64 {
        match unit {
            Unit::Millimetre => 1.0,
            Unit::Centimetre => 10.0,
            Unit::Metre => 1000.0,
            Unit::Inch => 25.4,
        }
    }

    fn resolve_unit_scale(unit: Option<&str>, doc_unit: Unit) -> Result<f64, String> {
        match unit {
            None => Ok(1.0),
            Some(raw) => {
                let stated = Unit::parse(raw)
                    .ok_or_else(|| format!("`{raw}` is not a unit; write mm, cm, m or in"))?;
                Ok(Self::unit_mm(stated) / Self::unit_mm(doc_unit))
            }
        }
    }

    /// Resolve a [`cadio_model::commands::MirrorParams`] plane into document-unit coordinates.
    pub fn resolve_mirror_plane(
        params: &cadio_model::commands::MirrorParams,
        doc_unit: Unit,
    ) -> Result<cadio_model::Plane, String> {
        let params_value = serde_json::to_value(params).map_err(|error| error.to_string())?;
        cadio_model::commands::validate_record(cadio_model::commands::MIRROR, &params_value)?;
        let base = cadio_model::commands::plane(params.plane.as_deref())?;
        let scale = Self::resolve_unit_scale(params.unit.as_deref(), doc_unit)?;
        let origin = params
            .origin
            .map(|[x, y, z]| cadio_model::Point3::new(x * scale, y * scale, z * scale))
            .unwrap_or(base.origin);
        let normal = params
            .normal
            .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
            .unwrap_or(base.normal);
        if !origin.x.is_finite() || !origin.y.is_finite() || !origin.z.is_finite() {
            return Err("mirror plane origin must have finite coordinates".to_owned());
        }
        if !normal.x.is_finite()
            || !normal.y.is_finite()
            || !normal.z.is_finite()
            || normal.normalized().is_none()
        {
            return Err("mirror plane normal must be finite and non-zero".to_owned());
        }
        Ok(cadio_model::Plane::new(origin, normal, base.x_axis))
    }

    fn build_mirrored_body(
        source: &Feature,
        plane: cadio_model::Plane,
    ) -> Result<cadio_model::Body, String> {
        let Some(body) = source.body.as_ref() else {
            return Err(format!(
                "`{}` is fixture geometry and has no solid body to mirror",
                source.id
            ));
        };
        let world_body = source.placement.apply_body(body);
        let mut mirrored = world_body.mirrored(plane);
        cadio_kernel::pcurve::fill_pcurves(&mut mirrored);
        cadio_kernel::validate::validate(&mirrored)
            .map_err(|error| format!("mirrored body failed validation: {}", error.check()))?;
        Ok(mirrored)
    }

    /// Reflect an existing body feature across `plane` using exact B-Rep mirroring, refilling
    /// pcurves and validating the reflected solid in one undo step.
    pub fn mirror_feature(
        &mut self,
        id: &str,
        name: Option<&str>,
        plane: cadio_model::Plane,
    ) -> Result<Feature, String> {
        if id.trim().is_empty() {
            return Err("a mirror names the body it reflects, and this one names none".to_owned());
        }
        if !plane.origin.x.is_finite() || !plane.origin.y.is_finite() || !plane.origin.z.is_finite()
        {
            return Err("mirror plane origin must have finite coordinates".to_owned());
        }
        if !plane.normal.x.is_finite()
            || !plane.normal.y.is_finite()
            || !plane.normal.z.is_finite()
            || plane.normal.normalized().is_none()
        {
            return Err("mirror plane normal must be finite and non-zero".to_owned());
        }
        let unit_normal = plane
            .normal
            .normalized()
            .ok_or_else(|| "mirror plane normal must be finite and non-zero".to_owned())?;
        let normalized_plane = cadio_model::Plane::new(plane.origin, unit_normal, plane.x_axis);
        let source = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?
            .clone();
        let mirrored = Self::build_mirrored_body(&source, normalized_plane)?;
        let mirror_params = cadio_model::commands::MirrorParams {
            id: id.to_owned(),
            name: name.map(str::to_owned),
            plane: None,
            origin: Some([
                normalized_plane.origin.x,
                normalized_plane.origin.y,
                normalized_plane.origin.z,
            ]),
            normal: Some([
                normalized_plane.normal.x,
                normalized_plane.normal.y,
                normalized_plane.normal.z,
            ]),
            unit: None,
        };
        let recipe = Recipe::new(
            cadio_model::commands::MIRROR,
            serde_json::to_value(&mirror_params).map_err(|error| error.to_string())?,
        );
        self.checkpoint();
        let feature_id = self.take_id();
        let feature_name = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} mirrored", source.name));
        let size = Self::body_extent(&mirrored) as f32;
        if let Some(source_body) = source.body.as_deref() {
            self.brep_scope
                .link_derived_feature(id, &feature_id, source_body, &mirrored, None);
        } else {
            self.brep_scope.seed_body(&feature_id, &mirrored);
        }
        self.document.features.push(Feature {
            id: feature_id.clone(),
            name: feature_name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body: Some(std::sync::Arc::new(mirrored)),
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| "the mirrored body vanished".to_owned())
    }

    fn resolve_pattern_definition(&self, definition: &str) -> Result<PatternDefinition, String> {
        let resolved_def = self.resolve_feature_alias(definition).to_owned();
        let definition = resolved_def.as_str();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == definition)
            .ok_or_else(|| format!("no definition `{definition}` to occur"))?;
        let chain = self.chain_from(definition);
        if chain.iter().filter(|id| *id == definition).count() > 1 {
            return Err(format!(
                "`{definition}` already contains itself: {}",
                chain.join(" → ")
            ));
        }
        let source = &self.document.features[index];
        let body = if source.occurrence().is_some() {
            None
        } else {
            source.body.clone()
        };
        if body.is_none() && source.occurrence().is_none() {
            return Err(format!(
                "`{definition}` has no body, so there is no part to place"
            ));
        }
        Ok(PatternDefinition {
            index,
            body,
            name: source.name.clone(),
            placement: source.placement,
        })
    }

    fn push_pattern_occurrence(
        &mut self,
        definition: &str,
        source_name: &str,
        body: Option<std::sync::Arc<cadio_model::Body>>,
        placement: Placement,
    ) -> Feature {
        let placement = placement.normalised();
        let params = serde_json::json!({
            "definition": definition,
            "x": placement.x,
            "y": placement.y,
            "z": placement.z,
            "spin": placement.spin,
            "tilt": placement.tilt,
            "roll": placement.roll,
            "quantity": 1,
        });
        let recipe = Recipe::new(cadio_model::commands::OCCURRENCE, params);
        let id = self.take_id();
        let size = body
            .as_ref()
            .map(|body| Self::body_extent(body) as f32)
            .unwrap_or_default();
        self.document.features.push(Feature {
            id,
            name: source_name.to_owned(),
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body,
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.document
            .features
            .last()
            .expect("occurrence pushed")
            .clone()
    }

    /// Expand a linear pattern into deterministic `doc.occurrence` features in one undo step.
    pub fn pattern_linear(
        &mut self,
        params: &cadio_model::commands::PatternLinearParams,
    ) -> Result<Vec<Feature>, String> {
        let params_value = serde_json::to_value(params).map_err(|error| error.to_string())?;
        cadio_model::commands::validate_record(
            cadio_model::commands::PATTERN_LINEAR,
            &params_value,
        )?;
        let scale = Self::resolve_unit_scale(params.unit.as_deref(), self.unit())?;
        let def = self.resolve_pattern_definition(&params.definition)?;
        let dir = cadio_model::Vector3::new(
            params.direction[0],
            params.direction[1],
            params.direction[2],
        )
        .normalized()
        .ok_or_else(|| "pattern direction must be finite and non-zero".to_owned())?;
        let offset = params.offset.unwrap_or([0.0, 0.0, 0.0]);
        let spacing = params.spacing * scale;
        let base_offset = [offset[0] * scale, offset[1] * scale, offset[2] * scale];

        self.checkpoint();
        if self.statement_record {
            self.document.features[def.index].hidden = true;
        }
        let mut created = Vec::with_capacity(params.count as usize);
        for idx in 0..params.count {
            let step = (idx as f64) * spacing;
            let placement = Placement::at(
                base_offset[0] + dir.x * step,
                base_offset[1] + dir.y * step,
                base_offset[2] + dir.z * step,
            );
            created.push(self.push_pattern_occurrence(
                &params.definition,
                &def.name,
                def.body.clone(),
                placement,
            ));
        }
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        Ok(created)
    }

    /// Expand a circular pattern around `(origin, axis)` into deterministic `doc.occurrence`
    /// features in one undo step.
    pub fn pattern_circular(
        &mut self,
        params: &cadio_model::commands::PatternCircularParams,
    ) -> Result<Vec<Feature>, String> {
        let params_value = serde_json::to_value(params).map_err(|error| error.to_string())?;
        cadio_model::commands::validate_record(
            cadio_model::commands::PATTERN_CIRCULAR,
            &params_value,
        )?;
        let scale = Self::resolve_unit_scale(params.unit.as_deref(), self.unit())?;
        let def = self.resolve_pattern_definition(&params.definition)?;
        let axis = cadio_model::Vector3::new(params.axis[0], params.axis[1], params.axis[2])
            .normalized()
            .ok_or_else(|| "circular pattern axis must be finite and non-zero".to_owned())?;
        let axis_origin = [
            params.origin[0] * scale,
            params.origin[1] * scale,
            params.origin[2] * scale,
        ];
        let step_degrees = if params.count <= 1 {
            0.0
        } else if (params.angle_degrees.abs() - 360.0).abs() <= 1e-6 {
            params.angle_degrees / (params.count as f64)
        } else {
            params.angle_degrees / ((params.count - 1) as f64)
        };
        let base_rel = [
            def.placement.x - axis_origin[0],
            def.placement.y - axis_origin[1],
            def.placement.z - axis_origin[2],
        ];
        let base_rot = pattern_placement_matrix(def.placement);

        self.checkpoint();
        if self.statement_record {
            self.document.features[def.index].hidden = true;
        }
        let mut created = Vec::with_capacity(params.count as usize);
        for idx in 0..params.count {
            let theta = ((idx as f64) * step_degrees).to_radians();
            let rot = pattern_axis_angle_matrix(axis, theta);
            let rotated_rel = pattern_mat_vec(rot, base_rel);
            let pos = [
                axis_origin[0] + rotated_rel[0],
                axis_origin[1] + rotated_rel[1],
                axis_origin[2] + rotated_rel[2],
            ];
            let combined = pattern_mat_mul(rot, base_rot);
            let (spin, tilt, roll) = pattern_matrix_to_euler(combined);
            let placement = Placement::from_degrees(pos[0], pos[1], pos[2], spin, tilt, roll);
            created.push(self.push_pattern_occurrence(
                &params.definition,
                &def.name,
                def.body.clone(),
                placement,
            ));
        }
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        Ok(created)
    }

    /// Put a part in the document: a definition's body, seen in a position, this many times.
    ///
    /// The occurrence is not a copy of the part. It is a feature like any other — in the
    /// tree, suppressible, placeable, undoable — whose body is the definition's, and the
    /// kernel is never asked to build the same part twice.
    pub fn occurrence(
        &mut self,
        definition: &str,
        placement: Placement,
        quantity: i64,
        unit: Option<&str>,
    ) -> Result<&Feature, String> {
        self.occurrence_inner(definition, placement, quantity, unit, true)
    }

    fn occurrence_inner(
        &mut self,
        definition: &str,
        placement: Placement,
        quantity: i64,
        unit: Option<&str>,
        checkpoint: bool,
    ) -> Result<&Feature, String> {
        // The placement numbers are in the document's unit unless the record says
        // otherwise, and a record that says otherwise is refused rather than quietly
        // moved into a unit it did not mean.
        if let Some(name) = unit {
            let stated = Unit::parse(name)
                .ok_or_else(|| format!("`{name}` is not a unit; write mm, cm, m or in"))?;
            if stated != self.unit() {
                return Err(format!(
                    "this occurrence is written in {}, and the document is in {}: a placement \
                     cannot be expressed in a unit the document does not use",
                    stated.as_str(),
                    self.unit().as_str()
                ));
            }
        }
        if quantity < 1 {
            // The model's own words, so the kernel, the command surface and the documentation
            // quote one sentence.
            return Err(cadio_model::OccurrenceError::BadQuantity { quantity }.to_string());
        }
        let resolved_def = self.resolve_feature_alias(definition).to_owned();
        let definition = resolved_def.as_str();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == definition)
            .ok_or_else(|| format!("no definition `{definition}` to occur"))?;
        // A definition may be an assembly: an occurrence of an occurrence is nesting, and the
        // bill resolves it down to the parts that have bodies. What is refused is a chain
        // that returns to where it started, because that has no bottom.
        let chain = self.chain_from(definition);
        if chain.iter().filter(|id| *id == definition).count() > 1 {
            return Err(format!(
                "`{definition}` already contains itself: {}",
                chain.join(" → ")
            ));
        }
        let (body, name) = {
            let source = &self.document.features[index];
            // An occurrence of an assembly is a grouping: the parts it holds are already
            // drawn by their own occurrences, so it carries no geometry of its own.
            let body = if source.occurrence().is_some() {
                None
            } else {
                source.body.clone()
            };
            if body.is_none() && source.occurrence().is_none() {
                return Err(format!(
                    "`{definition}` has no body, so there is no part to place"
                ));
            }
            // The name says how many of the part the row stands for, so the tree does not
            // list three identical rows a person has to open to tell apart.
            let name = if quantity > 1 {
                format!("{} ×{quantity}", source.name)
            } else {
                source.name.clone()
            };
            (body, name)
        };
        let placement = placement.normalised();
        let mut params = serde_json::json!({
            "definition": definition,
            "x": placement.x,
            "y": placement.y,
            "z": placement.z,
            "spin": placement.spin,
            "tilt": placement.tilt,
            "roll": placement.roll,
            "quantity": quantity,
        });
        if let Some(name) = unit {
            params["unit"] = serde_json::Value::from(name);
        }
        let recipe = Recipe::new("doc.occurrence", params);
        if checkpoint {
            self.checkpoint();
        }
        let id = self.take_id();
        let size = body
            .as_ref()
            .map(|body| Self::body_extent(body) as f32)
            .unwrap_or_default();
        // A statement that places a definition says where it is: the definition is not also
        // drawn at its own coordinates, or the viewport would hold the part twice. A click
        // keeps the definition visible, which is what a person is arranging.
        if self.statement_record {
            self.document.features[index].hidden = true;
        }
        self.document.features.push(Feature {
            id,
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body,
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.document
            .features
            .last()
            .ok_or_else(|| "the occurrence vanished".to_owned())
    }

    /// Record a fit between two parts: an intent, with no geometry of its own.
    ///
    /// The gap is measured by the check, which reads the same declaration; the record is what
    /// makes the intent part of the program, so a reviewer reads it in the saved text and the
    /// window replays it beside the parts it is about.
    pub fn fit(&mut self, params: &serde_json::Value) -> Result<&Feature, String> {
        cadio_model::commands::validate_record(cadio_model::commands::FIT, params)?;
        let fit: cadio_model::commands::FitParams =
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
        let recipe = Recipe::new(cadio_model::commands::FIT, params.clone());
        let id = self.take_id();
        self.checkpoint();
        self.document.features.push(Feature {
            id,
            name: format!("fit {} ↔ {}", fit.a, fit.b),
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.document
            .features
            .last()
            .ok_or_else(|| "the fit vanished".to_owned())
    }

    /// Hollow a body to a wall, leaving one face open.
    pub fn shell(
        &mut self,
        target: &str,
        wall: f64,
        open: Option<&str>,
    ) -> Result<&Feature, String> {
        let params = cadio_model::commands::ShellParams {
            id: target.to_owned(),
            wall,
            open: open.map(str::to_owned),
        };
        cadio_model::commands::validate_record(
            cadio_model::commands::SHELL,
            &serde_json::to_value(&params).map_err(|error| error.to_string())?,
        )?;
        let (body, _) = self.operand(target)?;
        let (hollow, journal) = cadio_kernel::shell::shell_journalled(
            &body,
            &params,
            cadio_model::Tolerance::default(),
        )
        .map_err(|error| error.to_string())?;
        let recipe = Recipe::new(
            cadio_model::commands::SHELL,
            serde_json::to_value(&params).map_err(|error| error.to_string())?,
        );
        self.checkpoint();
        let made = self.push_feature(recipe, hollow, Some(format!("{target} shelled")));
        if let Some(hollow_body) = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == made)
            .and_then(|feature| feature.body.clone())
        {
            self.brep_scope.link_derived_feature(
                target,
                &made,
                &body,
                hollow_body.as_ref(),
                Some(&journal),
            );
        }
        if let Some(feature) = self
            .document
            .features
            .iter_mut()
            .find(|feature| feature.id == target)
        {
            feature.suppressed = true;
        }
        self.document
            .features
            .iter()
            .position(|feature| feature.id == made)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the shelled body vanished".to_owned())
    }

    /// The bill of materials, computed from the structure: what the document holds, how
    /// many of each, and what they add up to.
    ///
    /// Never an entered list: every row is the occurrences of one definition summed, so
    /// editing the part changes the total and nothing here is maintained by hand. Rows
    /// come in the order the definitions are first placed, which is a stable order.
    pub fn bom(&self) -> Vec<BomRow> {
        let mut rows: Vec<BomRow> = Vec::new();
        // An occurrence that another occurrence names as its definition is inside an assembly:
        // its parts are counted through the parent, so counting it here too would count them
        // twice.
        let contained: Vec<String> = self
            .document
            .features
            .iter()
            .filter_map(|feature| feature.occurrence())
            .map(|occurrence| occurrence.definition)
            .collect();
        // A suppressed occurrence is not in the model, so it is not in the bill either.
        for feature in self
            .computed_features()
            .iter()
            .filter(|feature| !feature.suppressed && !contained.contains(&feature.id))
        {
            let Some(occurrence) = feature.occurrence() else {
                continue;
            };
            // An occurrence may name an assembly, so the bill resolves the chain down to the
            // parts that carry a body and multiplies the counts on the way: two sub-assemblies
            // of three parts each are six parts, on one line.
            let mut quantity = occurrence.count();
            let mut current = occurrence.definition.clone();
            let mut guard = 0;
            loop {
                guard += 1;
                if guard > 64 {
                    // Cycles are refused where they are made; this is the belt to that brace.
                    break;
                }
                let Some(definition) = self
                    .document
                    .features
                    .iter()
                    .find(|candidate| candidate.id == current)
                else {
                    break;
                };
                match definition.occurrence() {
                    Some(inner) => {
                        quantity *= inner.count();
                        current = inner.definition.clone();
                    }
                    None => {
                        if !definition.suppressed {
                            let volume = definition.volume().unwrap_or(0.0) * quantity as f64;
                            let area = definition.area().unwrap_or(0.0) * quantity as f64;
                            match rows.iter_mut().find(|row| row.definition == definition.id) {
                                Some(row) => {
                                    row.quantity += quantity;
                                    row.volume += volume;
                                    row.area += area;
                                }
                                None => rows.push(BomRow {
                                    definition: definition.id.clone(),
                                    name: definition.name.clone(),
                                    quantity,
                                    unit: self.unit().as_str().to_owned(),
                                    volume,
                                    area,
                                    source_path: links::link_of(definition)
                                        .map(|link| link.path.as_str().to_owned()),
                                    part_label: {
                                        let label = definition.name.trim();
                                        (!label.is_empty()
                                            && label
                                                .rsplit('/')
                                                .next()
                                                .is_none_or(|tail| tail != definition.id))
                                        .then(|| definition.name.clone())
                                    },
                                }),
                            }
                        }
                        break;
                    }
                }
            }
        }
        rows
    }

    /// The chain of definitions starting at `definition`, ending at the first part that has a
    /// body, at something that does not exist, or at an identity it has already seen.
    ///
    /// The walk is what makes a cycle detectable *before* it is created: rebinding `x` to
    /// `y` is a cycle exactly when `x` appears in the chain under `y`.
    fn chain_from(&self, definition: &str) -> Vec<String> {
        let mut visited: Vec<String> = Vec::new();
        let mut current = definition.to_owned();
        loop {
            visited.push(current.clone());
            let Some(feature) = self
                .document
                .features
                .iter()
                .find(|feature| feature.id == current)
            else {
                return visited;
            };
            match feature.occurrence() {
                Some(occurrence) => {
                    if visited.iter().any(|id| id == &occurrence.definition) {
                        visited.push(occurrence.definition.clone());
                        return visited;
                    }
                    current = occurrence.definition;
                }
                None => return visited,
            }
        }
    }

    /// The occurrences that name `id` as the definition they show.
    fn occurrences_of(&self, id: &str) -> Vec<String> {
        self.document
            .features
            .iter()
            .filter(|feature| {
                feature
                    .occurrence()
                    .is_some_and(|occurrence| occurrence.definition == id)
            })
            .map(|feature| feature.id.clone())
            .collect()
    }

    /// Point every mirrored feature and occurrence at its upstream source's current body.
    ///
    /// An occurrence shows the part rather than a copy of it, and a mirrored feature reflects
    /// its upstream source, so any parameter or shape edit updates both downstream in order.
    fn refresh_occurrences(&mut self) {
        for index in 0..self.document.features.len() {
            let Some(recipe) = self.document.features[index].recipe.clone() else {
                continue;
            };
            if recipe.command == cadio_model::commands::MIRROR
                && let Ok(params) =
                    serde_json::from_value::<cadio_model::commands::MirrorParams>(recipe.params)
                && let Ok(plane) = self.resolve_mirror_plane_with_datums(&params)
                && let Some(source) = self.document.features.iter().find(|f| f.id == params.id)
                && let Ok(mirrored) = Self::build_mirrored_body(source, plane)
            {
                let size = Self::body_extent(&mirrored) as f32;
                self.document.features[index].body = Some(std::sync::Arc::new(mirrored));
                self.document.features[index].size = size;
            }
        }
        let bodies: Vec<(String, std::sync::Arc<cadio_model::Body>)> = self
            .document
            .features
            .iter()
            .filter_map(|feature| Some((feature.id.clone(), feature.body.clone()?)))
            .collect();
        for feature in &mut self.document.features {
            let Some(occurrence) = feature.occurrence() else {
                continue;
            };
            if let Some((_, body)) = bodies.iter().find(|(id, _)| *id == occurrence.definition) {
                feature.body = Some(body.clone());
            }
        }
        if !self.document.mates.is_empty() {
            self.resolve_mates();
        }
    }

    /// Active parametric assembly mates declared in this document.
    pub fn mates(&self) -> &[cadio_model::mate::AssemblyMate] {
        &self.document.mates
    }

    /// Latest solved mate tree when at least one mate is active.
    pub fn solved_mates(&self) -> Option<&cadio_model::mate::SolvedMateTree> {
        self.document.solved_mates.as_ref()
    }

    /// Base (pre-mate) occurrence placements keyed by active non-suppressed computed feature ID.
    fn build_base_placements(
        &self,
    ) -> std::collections::BTreeMap<String, cadio_model::OccurrencePlacement> {
        self.computed_features()
            .iter()
            .filter(|feature| !feature.suppressed)
            .map(|feature| {
                let placement = self
                    .document
                    .base_placements
                    .get(&feature.id)
                    .copied()
                    .unwrap_or_else(|| feature.placement.to_occurrence_placement());
                (feature.id.clone(), placement)
            })
            .collect()
    }

    fn apply_solved_placements(&mut self, solved: &cadio_model::mate::SolvedMateTree) {
        for feature in &mut self.document.features {
            if let Some(placed) = solved.placements.get(&feature.id) {
                feature.placement = Placement::from_degrees(
                    placed.x,
                    placed.y,
                    placed.z,
                    placed.spin,
                    placed.tilt,
                    placed.roll,
                );
            }
        }
    }

    /// Re-solve active mates whose parent and child are currently active and apply solved
    /// transforms to child features.
    fn resolve_mates(&mut self) {
        if self.document.mates.is_empty() {
            self.document.solved_mates = None;
            self.invalidate_scene_cache();
            return;
        }
        let base = self.build_base_placements();
        for (id, placement) in &base {
            self.document
                .base_placements
                .entry(id.clone())
                .or_insert(*placement);
        }
        let active_mates: Vec<cadio_model::mate::AssemblyMate> = self
            .document
            .mates
            .iter()
            .filter(|mate| {
                base.contains_key(&mate.parent.entity) && base.contains_key(&mate.child.entity)
            })
            .cloned()
            .collect();
        if let Ok(outcome) = mate_solver::solve_assembly_mates(&base, &active_mates) {
            let solved = outcome.to_solved_mate_tree();
            self.apply_solved_placements(&solved);
            self.document.solved_mates = Some(solved);
        }
        self.invalidate_scene_cache();
    }

    /// Validate, add, and solve a parametric assembly mate atomically in one undo step.
    pub fn add_mate(
        &mut self,
        mate: cadio_model::mate::AssemblyMate,
    ) -> Result<cadio_model::mate::SolvedMateInfo, String> {
        mate.validate().map_err(|error| error.to_string())?;
        let base = self.build_base_placements();
        let mut candidate = self.document.mates.clone();
        candidate.push(mate.clone());
        let outcome = mate_solver::solve_assembly_mates(&base, &candidate)
            .map_err(|error| error.to_string())?;
        let solved = outcome.to_solved_mate_tree();
        let info = solved
            .mate(&mate.id)
            .cloned()
            .ok_or_else(|| format!("solved mate `{}` missing from mate tree", mate.id))?;
        self.checkpoint();
        for (id, placement) in base {
            self.document.base_placements.entry(id).or_insert(placement);
        }
        self.document.mates = candidate;
        self.apply_solved_placements(&solved);
        self.document.solved_mates = Some(solved);
        self.invalidate_scene_cache();
        Ok(info)
    }

    /// Remove an existing mate by ID and re-solve remaining mates atomically in one undo step.
    pub fn remove_mate(&mut self, id: &str) -> Result<(), String> {
        if id.trim().is_empty() {
            return Err("mate removal names no mate identity".to_owned());
        }
        if !self.document.mates.iter().any(|mate| mate.id == id) {
            return Err(
                cadio_model::mate::MateError::UnknownMate { id: id.to_owned() }.to_string(),
            );
        }
        let base = self.build_base_placements();
        let remaining: Vec<cadio_model::mate::AssemblyMate> = self
            .document
            .mates
            .iter()
            .filter(|mate| mate.id != id)
            .cloned()
            .collect();
        let outcome = mate_solver::solve_assembly_mates(&base, &remaining)
            .map_err(|error| error.to_string())?;
        let solved = outcome.to_solved_mate_tree();
        self.checkpoint();
        for (occ_id, placement) in base {
            self.document
                .base_placements
                .entry(occ_id)
                .or_insert(placement);
        }
        self.document.mates = remaining;
        self.apply_solved_placements(&solved);
        self.document.solved_mates = if self.document.mates.is_empty() {
            None
        } else {
            Some(solved)
        };
        self.invalidate_scene_cache();
        Ok(())
    }

    /// Update a scalar mate's value (`distance`, `angle`, `revolute`, or `slider`) and re-solve
    /// atomically in one undo step.
    pub fn set_mate_value(
        &mut self,
        id: &str,
        value: f64,
    ) -> Result<cadio_model::mate::SolvedMateInfo, String> {
        if id.trim().is_empty() {
            return Err("mate value update names no mate identity".to_owned());
        }
        let mut candidate = self.document.mates.clone();
        cadio_model::mate::apply_mate_value(&mut candidate, id, value)
            .map_err(|error| error.to_string())?;
        let base = self.build_base_placements();
        let outcome = mate_solver::solve_assembly_mates(&base, &candidate)
            .map_err(|error| error.to_string())?;
        let solved = outcome.to_solved_mate_tree();
        let info = solved
            .mate(id)
            .cloned()
            .ok_or_else(|| format!("solved mate `{id}` missing from mate tree"))?;
        self.checkpoint();
        for (occ_id, placement) in base {
            self.document
                .base_placements
                .entry(occ_id)
                .or_insert(placement);
        }
        self.document.mates = candidate;
        self.apply_solved_placements(&solved);
        self.document.solved_mates = Some(solved);
        self.invalidate_scene_cache();
        Ok(info)
    }

    /// Solve a candidate scalar mate value without mutating `Session`, revision, or undo history.
    pub fn preview_mate_value(
        &self,
        id: &str,
        value: f64,
    ) -> Result<cadio_model::mate::SolvedMateTree, String> {
        if id.trim().is_empty() {
            return Err("mate preview names no mate identity".to_owned());
        }
        let mut candidate = self.document.mates.clone();
        cadio_model::mate::apply_mate_value(&mut candidate, id, value)
            .map_err(|error| error.to_string())?;
        let base = self.build_base_placements();
        mate_solver::solve_assembly_mates(&base, &candidate)
            .map(|outcome| outcome.to_solved_mate_tree())
            .map_err(|error| error.to_string())
    }

    /// Observe current assembly Jacobian rank, remaining DOF, residual, and cycle status
    /// without mutating `Session`.
    pub fn observe_assembly_dof(&self) -> Result<mate_solver::AssemblySolveOutcome, String> {
        let base = self.build_base_placements();
        let active_mates: Vec<cadio_model::mate::AssemblyMate> = self
            .document
            .mates
            .iter()
            .filter(|mate| {
                base.contains_key(&mate.parent.entity) && base.contains_key(&mate.child.entity)
            })
            .cloned()
            .collect();
        mate_solver::solve_assembly_mates(&base, &active_mates).map_err(|error| error.to_string())
    }

    /// Articulate an assembly occurrence or mate along its remaining DOF (non-mutating when
    /// `commit == false`, or 1-step undoable when `commit == true`).
    pub fn drag_dof(
        &mut self,
        params: &cadio_model::commands::DragDofParams,
    ) -> Result<mate_solver::AssemblySolveOutcome, String> {
        params.validate()?;
        let base = self.build_base_placements();
        let mut current = std::collections::BTreeMap::new();
        for feature in self.computed_features() {
            if !feature.suppressed && base.contains_key(&feature.id) {
                current.insert(
                    feature.id.clone(),
                    feature.placement.to_occurrence_placement(),
                );
            }
        }
        let active_mates: Vec<cadio_model::mate::AssemblyMate> = self
            .document
            .mates
            .iter()
            .filter(|mate| {
                base.contains_key(&mate.parent.entity) && base.contains_key(&mate.child.entity)
            })
            .cloned()
            .collect();

        let target_is_mate = active_mates.iter().any(|m| m.id == params.target);
        let target_has_scalar_mate = !target_is_mate
            && active_mates
                .iter()
                .filter(|m| m.child.entity == params.target && m.kind.scalar_value().is_some())
                .count()
                == 1;

        let mut eff_delta = params.delta;
        let mut eff_value = params.value;
        if let Some(ax) = params.axis {
            let len = (ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2]).sqrt();
            let u = [ax[0] / len, ax[1] / len, ax[2] / len];
            if let Some(d) = eff_delta {
                let proj = d[0] * u[0] + d[1] * u[1] + d[2] * u[2];
                eff_delta = Some([u[0] * proj, u[1] * proj, u[2] * proj]);
            } else if let Some(v) = eff_value
                && !target_is_mate
                && !target_has_scalar_mate
            {
                eff_delta = Some([u[0] * v, u[1] * v, u[2] * v]);
                eff_value = None;
            }
        }

        let outcome = mate_solver::drag_assembly_dof(
            &base,
            &current,
            &active_mates,
            &params.target,
            eff_delta,
            eff_value,
        )
        .map_err(|error| error.to_string())?;

        if params.commit {
            self.checkpoint();
            for (occ_id, placement) in base {
                self.document
                    .base_placements
                    .entry(occ_id)
                    .or_insert(placement);
            }
            if let Some(scalar) = eff_value {
                if target_is_mate {
                    let _ = cadio_model::mate::apply_mate_value(
                        &mut self.document.mates,
                        &params.target,
                        scalar,
                    );
                } else if target_has_scalar_mate
                    && let Some(mate_id) = active_mates
                        .iter()
                        .find(|m| {
                            m.child.entity == params.target && m.kind.scalar_value().is_some()
                        })
                        .map(|m| m.id.clone())
                {
                    let _ = cadio_model::mate::apply_mate_value(
                        &mut self.document.mates,
                        &mate_id,
                        scalar,
                    );
                }
            }
            let solved = outcome.to_solved_mate_tree();
            self.apply_solved_placements(&solved);
            self.document.solved_mates = if self.document.mates.is_empty() {
                None
            } else {
                Some(solved)
            };
            self.invalidate_scene_cache();
        }
        Ok(outcome)
    }

    /// Link a relative `.cadio` or STEP file as a read-only definition of this document, and
    /// optionally place one occurrence of it.
    ///
    /// The file is read into this document's definitions; the definitions keep the identities the
    /// file states, namespaced by the link's own identity, so a reload finds them again. Nothing
    /// is written to the linked file: editing it is done in its own document.
    pub fn link_component(
        &mut self,
        registry: &Registry,
        params: &cadio_model::commands::LinkComponentParams,
    ) -> Result<LinkComponentOutput, String> {
        params.validate()?;
        let root = links::root_of(self);
        let project = links::project_root(self);
        let declared = cadio_model::SourcePath::parse(params.path.clone())
            .map_err(|error| error.to_string())?;
        let absolute =
            links::resolve(&root, &project, &declared).map_err(|error| error.to_string())?;
        let link_id = params
            .definition
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| links::stem_of(&declared));
        let source = cadio_model::ExternalLink::new(declared.clone())
            .with_configuration(params.configuration.as_deref());
        let digest = links::file_digest(&absolute);
        let loaded = links::read_file(
            registry,
            &declared,
            &absolute,
            source.configuration.as_deref(),
            self.unit(),
            &project,
        )?;
        self.checkpoint();
        let mut created = links::apply_loaded(
            self,
            &link_id,
            &declared,
            source.configuration.as_deref(),
            digest.as_deref(),
            &loaded,
        );
        let parts = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == link_id)
            .and_then(links::parts_of)
            .unwrap_or_default();
        let placed = links::place(self, &link_id, &parts, params.quantity);
        // The parts a linked file states are the link's own occurrences, so they are what it
        // reports and what a record names; a linked file that is one part is placed once below.
        created.extend(placed.iter().cloned());
        // A linked document that holds parts is a grouping: placing it places the parts, which is
        // what makes two sub-assemblies of three plates six plates on one row. A linked file that
        // is one part is placed as that part.
        let is_grouping = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == link_id)
            .is_some_and(|feature| feature.body.is_none());
        let occurrences = if params.place && !is_grouping {
            let occurrence = self
                .occurrence_inner(
                    &link_id,
                    Placement::from_degrees(
                        params.x,
                        params.y,
                        params.z,
                        params.spin,
                        params.tilt,
                        params.roll,
                    ),
                    params.quantity,
                    None,
                    false,
                )
                .map_err(|error| error.to_string())?
                .id
                .clone();
            created.push(occurrence.clone());
            vec![occurrence]
        } else if params.place {
            placed
        } else {
            Vec::new()
        };
        let definitions: Vec<String> = loaded
            .definitions
            .iter()
            .map(|definition| definition.id.clone())
            .collect();
        let mut declared_source = source.clone();
        declared_source.path = declared.clone();
        declared_source.digest = digest.clone();
        self.invalidate_caches();
        Ok(LinkComponentOutput {
            definition: link_id,
            definitions,
            occurrences,
            created,
            source: declared_source,
            parts: parts.len(),
        })
    }

    /// Reload every external link whose file's contents changed, and report what each one did.
    ///
    /// A link whose file reads cleanly takes the new geometry on the definitions it already has,
    /// so a mate recorded against a face of it re-attaches through [`brep_scope::BRepScope`]; a
    /// link whose file no longer reads is reported and left exactly as it was, because replacing a
    /// part with nothing would lose the assembly around it.
    pub fn reload_links(
        &mut self,
        registry: &Registry,
        only: Option<&str>,
    ) -> Result<LinkReloadReport, String> {
        let link_ids: Vec<String> = self
            .document
            .features
            .iter()
            .filter(|feature| {
                feature.recipe.as_ref().is_some_and(|recipe| {
                    recipe.command == cadio_model::commands::LINK_COMPONENT
                        && recipe.params.get("definition").is_some()
                })
            })
            .filter(|feature| only.is_none_or(|name| feature.id == name))
            .map(|feature| feature.id.clone())
            .collect();
        if let Some(name) = only
            && link_ids.is_empty()
        {
            return Err(format!("this document has no link `{name}` to reload"));
        }
        let root = links::root_of(self);
        let project = links::project_root(self);
        let mut reloaded = Vec::new();
        let mut unchanged = Vec::new();
        let mut failures = Vec::new();
        for link_id in &link_ids {
            let Some(feature) = self
                .document
                .features
                .iter()
                .find(|feature| feature.id == *link_id)
            else {
                continue;
            };
            let Some(link) = links::link_of(feature) else {
                continue;
            };
            let stored = feature
                .recipe
                .as_ref()
                .and_then(|recipe| recipe.params.get("digest"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            let absolute = match links::resolve(&root, &project, &link.path) {
                Ok(absolute) => absolute,
                Err(error) => {
                    failures.push(LinkReloadFailure {
                        definition: link_id.clone(),
                        path: link.path.as_str().to_owned(),
                        reason: error.to_string(),
                    });
                    continue;
                }
            };
            let digest = links::file_digest(&absolute);
            if let (Some(stored), Some(current)) = (stored.as_deref(), digest.as_deref())
                && stored == current
            {
                unchanged.push(link_id.clone());
                continue;
            }
            let loaded = match links::read_file(
                registry,
                &link.path,
                &absolute,
                link.configuration.as_deref(),
                self.unit(),
                &project,
            ) {
                Ok(loaded) => loaded,
                Err(reason) => {
                    failures.push(LinkReloadFailure {
                        definition: link_id.clone(),
                        path: link.path.as_str().to_owned(),
                        reason,
                    });
                    continue;
                }
            };
            // The faces this file's definitions are addressed by before it changes, in body order:
            // a mate names a face by index and the anchor records its geometry, so both are what
            // find the face again on the body the reload built. The first refresh opens the undo
            // step; the rest of the reload joins it, so refreshing five files is one step.
            if reloaded.is_empty() {
                self.checkpoint();
            }
            let definitions_before = links::definition_faces(self, link_id);
            links::apply_loaded(
                self,
                link_id,
                &link.path,
                link.configuration.as_deref(),
                digest.as_deref(),
                &loaded,
            );
            links::rebind_mates(self, &definitions_before);
            reloaded.push(LinkReloaded {
                definition: link_id.clone(),
                path: link.path.as_str().to_owned(),
                digest,
            });
        }
        if !reloaded.is_empty() {
            self.refresh_occurrences();
            self.resolve_mates();
            self.invalidate_caches();
        }
        Ok(LinkReloadReport {
            reloaded,
            unchanged,
            failures,
            rebinds: self
                .brep_scope
                .rebinds()
                .iter()
                .map(|record| LinkRebind {
                    consumer: record.consumer_feature.clone(),
                    target: record.target_feature.clone(),
                    origin_id: record.origin_id,
                    resolved_ids: record.resolved_ids.clone(),
                    method: record.method.as_str().to_owned(),
                })
                .collect(),
        })
    }

    /// Imported reusable sub-assembly provenance descriptors recorded in this document.
    pub fn subassemblies(&self) -> &[cadio_model::SubassemblyRef] {
        &self.document.subassemblies
    }

    /// Import an external `.cadio` or `.step`/`.stp` sub-assembly as reusable hidden
    /// definition(s) plus placed `Occurrence`(s), persisting [`cadio_model::SubassemblyRef`].
    pub fn import_subassembly(
        &mut self,
        registry: &Registry,
        params: &cadio_model::commands::ImportSubassemblyParams,
    ) -> Result<SubassemblyImportOutput, String> {
        params.validate()?;
        let path_obj = std::path::Path::new(&params.path);
        let ext = path_obj
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        let (parts, default_name): (
            Vec<(String, cadio_model::Body, cadio_model::OccurrencePlacement)>,
            String,
        ) = match ext.as_str() {
            "cadio" => {
                let text = std::fs::read_to_string(path_obj)
                    .map_err(|error| format!("{}: {error}", params.path))?;
                let doc = cadio_model::Document::parse(&text)
                    .map_err(|error| format!("{}: {error}", params.path))?;
                if doc.units != self.unit() {
                    return Err(format!(
                        "{} is in {} and the document is in {}: importing sub-assembly across \
                         units is refused",
                        params.path,
                        doc.units.as_str(),
                        self.unit().as_str()
                    ));
                }
                let sub_session = program::replay(registry, &doc)
                    .map_err(|error| format!("{}: {error}", params.path))?;
                let extracted: Vec<(String, cadio_model::Body, cadio_model::OccurrencePlacement)> =
                    sub_session
                        .computed_features()
                        .iter()
                        .filter(|f| f.geometry && !f.suppressed && !f.hidden)
                        .filter_map(|f| {
                            let body = f.body.as_ref()?.as_ref().clone();
                            Some((f.name.clone(), body, f.placement.to_occurrence_placement()))
                        })
                        .collect();
                if extracted.is_empty() {
                    return Err(format!(
                        "{} contains no visible solid bodies to import as a sub-assembly",
                        params.path
                    ));
                }
                let fallback_name = path_obj
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("subassembly")
                    .to_owned();
                let doc_name = if doc.name.trim().is_empty() || doc.name == "Untitled document" {
                    fallback_name
                } else {
                    doc.name
                };
                (extracted, doc_name)
            }
            "step" | "stp" => {
                let (assembly, report) = cadio_exchange::read_assembly_with_report(path_obj)
                    .map_err(|error| format!("{}: {error}", params.path))?;
                if !report.diagnostic.closed {
                    return Err(format!(
                        "{} rebuilds an assembly body that is not closed: {}",
                        params.path,
                        report.diagnostic.warnings.join("; ")
                    ));
                }
                if assembly.unit != self.unit() {
                    return Err(format!(
                        "{} is in {} and the document is in {}: importing across units needs a \
                         conversion this reader does not have",
                        params.path,
                        assembly.unit.as_str(),
                        self.unit().as_str()
                    ));
                }
                if assembly.instances.is_empty() {
                    return Err(format!(
                        "{} states no instance, so there is no sub-assembly part to place",
                        params.path
                    ));
                }
                let extracted = assembly
                    .instances
                    .iter()
                    .map(|inst| {
                        (
                            inst.name.clone(),
                            inst.body.clone(),
                            cadio_model::OccurrencePlacement {
                                x: inst.at[0],
                                y: inst.at[1],
                                z: inst.at[2],
                                spin: inst.spin,
                                tilt: 0.0,
                                roll: 0.0,
                            },
                        )
                    })
                    .collect();
                let default_name = report
                    .part_name
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| assembly.instances.first().map(|i| i.name.clone()))
                    .unwrap_or_else(|| "subassembly".to_owned());
                (extracted, default_name)
            }
            other => {
                return Err(format!(
                    "`{}` has unsupported sub-assembly extension `{other}`; expected .cadio, .step, or .stp",
                    params.path
                ));
            }
        };

        let sub_name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or(default_name);
        let parent_place = params.placement();

        // Reuse existing hidden definition(s) when this exact sub-assembly path was already
        // imported into the document and its definitions are still active.
        let existing_defs: Vec<(String, cadio_model::OccurrencePlacement)> = self
            .document
            .features
            .iter()
            .filter(|f| {
                f.hidden
                    && f.recipe.as_ref().is_some_and(|r| {
                        r.command == cadio_model::commands::IMPORT_SUBASSEMBLY
                            && r.params.get("path").and_then(serde_json::Value::as_str)
                                == Some(params.path.as_str())
                    })
            })
            .map(|f| {
                let local = f
                    .recipe
                    .as_ref()
                    .and_then(|r| r.params.get("local_placement"))
                    .and_then(|v| serde_json::from_value::<LocalPlacementPayload>(v.clone()).ok())
                    .map(|p| p.into_occ())
                    .unwrap_or_else(cadio_model::OccurrencePlacement::at_origin);
                (f.id.clone(), local)
            })
            .collect();

        let reuse = ext != "cadio" && existing_defs.len() == 1
            || (ext == "cadio" && existing_defs.len() == parts.len() && !existing_defs.is_empty());

        self.checkpoint();
        let mut created = Vec::new();
        let mut def_entries: Vec<(String, cadio_model::OccurrencePlacement)> = Vec::new();

        if reuse {
            if ext == "cadio" {
                def_entries = existing_defs;
            } else {
                let def_id = existing_defs[0].0.clone();
                for (_, _, local) in &parts {
                    def_entries.push((def_id.clone(), *local));
                }
            }
        } else if ext == "cadio" {
            for (idx, (part_name, body, local)) in parts.iter().enumerate() {
                let def_id = self.push_feature(
                    Recipe::new(
                        cadio_model::commands::IMPORT_SUBASSEMBLY,
                        serde_json::json!({
                            "path": params.path,
                            "part_index": idx,
                            "local_placement": LocalPlacementPayload::from_occ(*local),
                        }),
                    ),
                    body.clone(),
                    Some(part_name.clone()),
                );
                if let Some(f) = self.document.features.iter_mut().find(|f| f.id == def_id) {
                    f.placement = Placement::default();
                    f.hidden = true;
                }
                created.push(def_id.clone());
                def_entries.push((def_id, *local));
            }
        } else {
            // STEP assembly: one shared hidden definition from the first instance, placed per instance.
            let first = &parts[0];
            let def_id = self.push_feature(
                Recipe::new(
                    cadio_model::commands::IMPORT_SUBASSEMBLY,
                    serde_json::json!({
                        "path": params.path,
                        "part_index": 0,
                    }),
                ),
                first.1.clone(),
                Some(sub_name.clone()),
            );
            if let Some(f) = self.document.features.iter_mut().find(|f| f.id == def_id) {
                f.placement = Placement::default();
                f.hidden = true;
            }
            created.push(def_id.clone());
            for (_, _, local) in &parts {
                def_entries.push((def_id.clone(), *local));
            }
        }

        let primary_def_id = def_entries[0].0.clone();
        let mut occurrences = Vec::with_capacity(def_entries.len());
        let mut total_volume = 0.0_f64;
        for (def_id, local) in &def_entries {
            let composed = compose_occurrence_placements(parent_place, *local);
            let placed = self
                .occurrence_inner(def_id, composed, 1, None, false)?
                .clone();
            total_volume += placed.volume().unwrap_or(0.0);
            occurrences.push(placed.id.clone());
            created.push(placed.id);
        }

        let sub_ref = cadio_model::SubassemblyRef::new(
            primary_def_id.clone(),
            sub_name,
            &params.path,
            occurrences.len(),
            self.unit().as_str(),
        )?;
        self.document.subassemblies.push(sub_ref.clone());
        self.invalidate_caches();

        Ok(SubassemblyImportOutput {
            definition: primary_def_id,
            occurrences,
            created,
            subassembly: sub_ref,
            volume: total_volume,
        })
    }

    /// Round one convex top edge of a drawn prism.
    ///
    /// The edge is named by the profile segment it belongs to, and the whole change is one
    /// undo step; a refused radius leaves the body as it was and says why.
    pub fn fillet_top(&mut self, id: &str, segment: usize, radius: f64) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to round"))?;
        let inside_body = self.document.features[index].body.clone();
        let Some(inside_body) = inside_body else {
            return Err(format!("`{id}` has no body to round"));
        };
        let fillet = self.document.features[index].fillet.clone();
        let candidate = Self::with_top_fillet(
            Ok((*inside_body).clone()),
            fillet,
            Some(TopFillet { segment, radius }),
        )?;
        let _ = recipe;
        let old_body = self.document.features[index].body.clone();
        self.checkpoint();
        if let Some(old_body) = old_body.as_deref() {
            self.brep_scope
                .record_rebuild_transition(id, old_body, &candidate);
        } else {
            self.brep_scope.seed_body(id, &candidate);
        }
        let feature = &mut self.document.features[index];
        feature.top_fillet = Some(TopFillet { segment, radius });
        feature.body = Some(std::sync::Arc::new(candidate));
        let done = feature.clone();
        self.refresh_occurrences();
        self.revision += 1;
        Ok(done)
    }

    /// Round all four top edges of a drawn box.
    ///
    /// The corner of this fillet is where two equal-radius cylinders meet, so the body is the one
    /// `fillet_four_body` builds — eighteen faces with a quartic seam at each corner — and it is
    /// only defined for a box: a profile with an arc has no straight top edge to round.
    pub fn fillet_four(&mut self, id: &str, radius: f64) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to round"))?;
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "`{id}` was not drawn as a box: a four-edge fillet rounds the four straight top \
                 edges of one"
            ));
        }
        if self.document.features[index].top_fillet.is_some()
            || self.document.features[index].fillet.is_some()
        {
            return Err(format!(
                "`{id}` already carries a fillet: rounding these four edges too would leave a \
                 filleted edge meeting an unfilleted one at a vertex, which is outside this \
                 closure — undo the other blend first"
            ));
        }
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let (width, depth) = (value("width", 20.0), value("height", 10.0));
        let height = value("below", 5.0) + value("above", 5.0);
        // Three separate limits, each refused by the edge it constrains: a blend needs half its
        // diameter of the edge it rounds, and each of the box's directions is an edge length. The
        // refusal names which one is short, because "does not fit" alone leaves a person guessing.
        for (name, length, unit) in [
            ("the four top edges are", width, "long"),
            ("the box is", depth, "deep"),
            ("the box is", height, "tall"),
        ] {
            if radius * 2.0 > length {
                return Err(format!(
                    "a radius of {radius} does not fit: {name} {length} {unit}, and a blend that \
                     rounds an edge needs both of its sides inside half of it — an edge shorter \
                     than the blend needs cannot take it"
                ));
            }
        }
        let Some(body) = cadio_kernel::fillet_four_body::body(width, depth, height, radius) else {
            return Err(format!(
                "a radius of {radius} does not fit the box {width} x {depth} x {height}: the four \
                 top edges and the box's own depth all have to be longer than its diameter"
            ));
        };
        let old_body = self.document.features[index].body.clone();
        self.checkpoint();
        if let Some(old_body) = old_body.as_deref() {
            self.brep_scope
                .record_rebuild_transition(id, old_body, &body);
        } else {
            self.brep_scope.seed_body(id, &body);
        }
        let feature = &mut self.document.features[index];
        feature.four_edge = Some(radius);
        feature.body = Some(std::sync::Arc::new(body));
        let done = feature.clone();
        self.refresh_occurrences();
        self.revision += 1;
        Ok(done)
    }

    /// The body with all four top edges rounded, when the feature has that.
    fn with_four_edge(
        base: Result<cadio_model::Body, String>,
        recipe: &Recipe,
        radius: Option<f64>,
    ) -> Result<cadio_model::Body, String> {
        let body = base?;
        let Some(radius) = radius else {
            return Ok(body);
        };
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let (width, depth) = (value("width", 20.0), value("height", 10.0));
        let height = value("below", 5.0) + value("above", 5.0);
        cadio_kernel::fillet_four_body::body(width, depth, height, radius).ok_or_else(|| {
            format!(
                "a radius of {radius} does not fit: it must be under half of {width} and of \
                 {depth}, and under the {height} the box is deep"
            )
        })
    }

    /// The body with the feature's top-edge fillet applied, when it has one, after the
    /// vertical fillet. Two blends on one body are refused: their meeting needs vertex
    /// geometry this closure does not have.
    fn with_top_fillet(
        base: Result<cadio_model::Body, String>,
        fillet: Option<Fillet>,
        top: Option<TopFillet>,
    ) -> Result<cadio_model::Body, String> {
        let body = Self::with_fillet(base, fillet.clone())?;
        let Some(top) = top else {
            return Ok(body);
        };
        if fillet.is_some() {
            return Err(
                "a body carries one fillet in this closure: a vertical one and a \
                        top-edge one would meet at a corner, which needs vertex geometry"
                    .to_owned(),
            );
        }
        cadio_kernel::fillet_top::fillet_top_edge(
            &body,
            top.segment,
            top.radius,
            cadio_model::Tolerance::for_scale(body.tolerance.linear.max(1e-6)),
        )
        .map_err(|error| error.to_string())
    }

    fn with_fillet(
        base: Result<cadio_model::Body, String>,
        fillet: Option<Fillet>,
    ) -> Result<cadio_model::Body, String> {
        let body = base?;
        let Some(fillet) = fillet else {
            return Ok(body);
        };
        // No edges named means "round the body": that is its convex vertical edges. A
        // concave corner is a notch, and filling one in is a different operation, so it is
        // left sharp here. Naming an index addresses *every* vertical edge, so picking a
        // concave one is the refusal the kernel states rather than a silent skip.
        let all = cadio_kernel::fillet::vertical_edges(&body);
        let chosen: Vec<cadio_model::EntityId> = match &fillet.edges {
            None => cadio_kernel::fillet::convex_vertical_edges(&body),
            Some(indices) => {
                let mut picked = Vec::with_capacity(indices.len());
                for index in indices {
                    let edge = all.get(*index).ok_or_else(|| {
                        format!(
                            "this body has no edge {index} to fillet any more: the shape changed"
                        )
                    })?;
                    picked.push(*edge);
                }
                picked
            }
        };
        cadio_kernel::fillet::fillet_vertical_edges(&body, &chosen, fillet.radius)
            .map_err(|error| error.to_string())
    }

    /// Put a fillet on a feature, or take it off with `None`, and rebuild it.
    ///
    /// One undo step, and a refused radius leaves the body as it was with the reason in
    /// words — the same rule every parameter edit follows.
    pub fn fillet_feature(
        &mut self,
        id: &str,
        edges: Option<Vec<usize>>,
        radius: f64,
    ) -> Result<Feature, String> {
        // The model owns the range and the sentence; zero is inside it and still means "no
        // fillet" to this command.
        cadio_model::commands::validate_record(
            cadio_model::commands::FILLET,
            &serde_json::json!({ "id": id, "edges": edges, "radius": radius }),
        )?;
        let radius = if radius > 0.0 { Some(radius) } else { None };
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index].recipe.clone();
        let Some(recipe) = recipe else {
            return Err(format!(
                "`{id}` is fixture geometry and has nothing to fillet"
            ));
        };
        let fillet = radius.map(|radius| Fillet {
            radius,
            edges: edges.clone(),
        });
        let top = self.document.features[index].top_fillet;
        let four = self.document.features[index].four_edge;
        let body = Self::with_four_edge(
            Self::with_top_fillet(self.build_recipe(&recipe), fillet.clone(), top),
            &recipe,
            four,
        )?;
        let old_body = self.document.features[index].body.clone();
        self.checkpoint();
        if let Some(old_body) = old_body.as_deref() {
            self.brep_scope
                .record_rebuild_transition(id, old_body, &body);
        } else {
            self.brep_scope.seed_body(id, &body);
        }
        let feature = &mut self.document.features[index];
        feature.fillet = fillet;
        feature.body = Some(std::sync::Arc::new(body));
        self.refresh_occurrences();
        self.revision += 1;
        self.dirty = true;
        Ok(self.document.features[index].clone())
    }

    /// Build a body from a recipe.
    ///
    /// One function for every kernel construction, so creating and editing cannot
    /// drift apart: an edit merges parameters and calls this.
    /// A path written the way a profile's points are: `0,0 10,0 10,10`.
    fn sweep_path(text: &str) -> Result<Vec<cadio_model::Point2>, String> {
        let mut points = Vec::new();
        for pair in text.split_whitespace() {
            let (x, y) = pair
                .split_once(',')
                .ok_or_else(|| format!("`{pair}` is not a point: a path is written `x,y x,y`"))?;
            let number = |word: &str| -> Result<f64, String> {
                word.parse::<f64>()
                    .map_err(|_| format!("`{word}` is not a number"))
            };
            points.push(cadio_model::Point2::new(number(x)?, number(y)?));
        }
        if points.len() < 2 {
            return Err("a sweep needs a path: at least two points, written `x,y x,y`".to_owned());
        }
        Ok(points)
    }

    fn build_recipe(&self, recipe: &Recipe) -> Result<cadio_model::Body, String> {
        let datum_planes = self.datum_planes_map();
        let datum_axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        Self::build_with_datums(recipe, &datum_planes, &datum_axes, &unavailable)
    }

    pub fn build(recipe: &Recipe) -> Result<cadio_model::Body, String> {
        let empty_planes = std::collections::BTreeMap::new();
        let empty_axes = std::collections::BTreeMap::new();
        let empty_unavailable = std::collections::BTreeMap::new();
        Self::build_with_datums(recipe, &empty_planes, &empty_axes, &empty_unavailable)
    }

    fn build_with_datums(
        recipe: &Recipe,
        datum_planes: &std::collections::BTreeMap<String, cadio_model::Plane>,
        datum_axes: &std::collections::BTreeMap<String, ([f64; 3], [f64; 3])>,
        unavailable_datums: &std::collections::BTreeMap<String, bool>,
    ) -> Result<cadio_model::Body, String> {
        // One set of parameter rules, in the model, for what the model's vocabulary owns.
        // When `plane` names an active construction datum plane, validate the remaining fields
        // without rejecting the datum identifier against the canonical `xy|xz|yz` list.
        let mut validation_params = recipe.params.clone();
        if matches!(
            recipe.command.as_str(),
            cadio_model::commands::CREATE_BODY
                | cadio_model::commands::CREATE_PROFILE
                | cadio_model::commands::MIRROR
        ) && let Some(plane_name) = validation_params
            .get("plane")
            .and_then(serde_json::Value::as_str)
            && datum_planes.contains_key(plane_name)
            && let Some(obj) = validation_params.as_object_mut()
        {
            obj.remove("plane");
        }
        cadio_model::commands::validate_record(&recipe.command, &validation_params)?;
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let word = |key: &str, default: &str| -> String {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or(default)
                .to_owned()
        };
        // Where the profile is drawn. Absent means the document plane, which is what
        // every earlier document assumed; a name that is not a plane is refused rather
        // than treated as the default.
        let plane = if recipe.command == cadio_model::commands::SWEEP
            || recipe.command == cadio_model::commands::LOFT
        {
            cadio_model::Plane::xy()
        } else {
            m4::resolve_plane_in_maps(
                datum_planes,
                datum_axes,
                recipe.params.get("plane").and_then(|v| v.as_str()),
                unavailable_datums,
            )?
        };

        // An imported body is re-read from its file on every rebuild, so an edited or missing
        // file is reported rather than silently keeping the geometry it had.
        if recipe.command == "doc.import_step" {
            let path = recipe
                .params
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "an import needs the path it came from".to_owned())?;
            let (body, _) = cadio_exchange::read_step_with_report(std::path::Path::new(path))
                .map_err(|error| format!("{path}: {error}"))?;
            return Ok(body);
        }

        if recipe.command == "doc.import_dxf" || recipe.command == "doc.import_svg" {
            let path = recipe
                .params
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "a 2D import needs the path it came from".to_owned())?;
            let index = recipe
                .params
                .get("index")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0) as usize;
            let unit = recipe
                .params
                .get("unit")
                .and_then(serde_json::Value::as_str)
                .and_then(Unit::parse)
                .unwrap_or(Unit::Millimetre);
            let profiles = if recipe.command == "doc.import_dxf" {
                cadio_exchange::read_dxf_profiles(std::path::Path::new(path), unit)
                    .map_err(|error| format!("{path}: {error}"))?
            } else {
                cadio_exchange::read_svg_profiles(std::path::Path::new(path), unit)
                    .map_err(|error| format!("{path}: {error}"))?
            };
            let profile = profiles.get(index).ok_or_else(|| {
                format!(
                    "{path} states {} profiles, and this record names profile {index}",
                    profiles.len()
                )
            })?;
            return cadio_kernel::extrude_on(
                profile,
                plane,
                cadio_kernel::Limit::offset(value("below", cadio_model::commands::default_depth())),
                cadio_kernel::Limit::offset(value("above", cadio_model::commands::default_depth())),
                cadio_model::Tolerance::default(),
            )
            .map_err(|error| error.to_string());
        }

        // One instance of an imported assembly: the file is re-read and the instance taken, so an
        // edited or missing file is reported rather than keeping the geometry it had.
        if recipe.command == "doc.import_assembly" {
            let path = recipe
                .params
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "an assembly import needs the path it came from".to_owned())?;
            let index = recipe
                .params
                .get("instance")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            let assembly = cadio_exchange::read_assembly(std::path::Path::new(path))
                .map_err(|error| format!("{path}: {error}"))?;
            let instance = assembly.instances.get(index as usize).ok_or_else(|| {
                format!(
                    "{path} states {} instances, and this record names instance {index}",
                    assembly.instances.len()
                )
            })?;
            return Ok(instance.body.clone());
        }

        if recipe.command == cadio_model::commands::IMPORT_SUBASSEMBLY {
            let path = recipe
                .params
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "a sub-assembly import needs the path it came from".to_owned())?;
            let part_index = recipe
                .params
                .get("part_index")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0) as usize;
            let path_obj = std::path::Path::new(path);
            let ext = path_obj
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "cadio" {
                let text = std::fs::read_to_string(path_obj)
                    .map_err(|error| format!("{path}: {error}"))?;
                let doc = cadio_model::Document::parse(&text)
                    .map_err(|error| format!("{path}: {error}"))?;
                let sub_session = program::replay(&Registry::new(builtin()), &doc)
                    .map_err(|error| format!("{path}: {error}"))?;
                let body = sub_session
                    .computed_features()
                    .iter()
                    .filter(|f| f.geometry && !f.suppressed && !f.hidden)
                    .filter_map(|f| f.body.as_ref().map(|b| b.as_ref().clone()))
                    .nth(part_index)
                    .ok_or_else(|| format!("{path}: missing sub-assembly part {part_index}"))?;
                return Ok(body);
            }
            let (assembly, _) = cadio_exchange::read_assembly_with_report(path_obj)
                .map_err(|error| format!("{path}: {error}"))?;
            let instance = assembly.instances.get(part_index).ok_or_else(|| {
                format!(
                    "{path} states {} instances, and this record names part {part_index}",
                    assembly.instances.len()
                )
            })?;
            return Ok(instance.body.clone());
        }

        // A body boolean carries the two recipes it was made from, so it rebuilds without a
        // session, exactly like `doc.cut`.
        if recipe.command == "doc.combine" {
            let recipe_of = |key: &str| -> Result<Recipe, String> {
                let value = recipe.params.get(key).ok_or_else(|| {
                    format!("a combine needs `{key}`, and this record does not carry it")
                })?;
                let object = value
                    .as_object()
                    .ok_or_else(|| format!("`{key}` is not a recipe"))?;
                let command = object
                    .get("command")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| format!("`{key}` names no command"))?
                    .to_owned();
                let params = object
                    .get("params")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                Ok(Recipe { command, params })
            };
            let word = recipe
                .params
                .get("operation")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("union");
            let operation = match word {
                "union" => cadio_kernel::capability::BooleanOperation::Union,
                "removal" => cadio_kernel::capability::BooleanOperation::Removal,
                "intersection" => cadio_kernel::capability::BooleanOperation::Intersection,
                other => return Err(format!("`{other}` is not a boolean operation")),
            };
            let a = Self::build_with_datums(
                &recipe_of("a")?,
                datum_planes,
                datum_axes,
                unavailable_datums,
            )?;
            let b = Self::build_with_datums(
                &recipe_of("b")?,
                datum_planes,
                datum_axes,
                unavailable_datums,
            )?;
            let fuzzy_tolerance = recipe
                .params
                .get("fuzzy_tolerance")
                .and_then(serde_json::Value::as_f64);
            let mut tools = Vec::new();
            if let Some(list) = recipe
                .params
                .get("tools")
                .and_then(serde_json::Value::as_array)
            {
                for tool in list {
                    let command = tool
                        .get("command")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| "a combine tool names no command".to_owned())?
                        .to_owned();
                    let params = tool
                        .get("params")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    let body = Self::build_with_datums(
                        &Recipe { command, params },
                        datum_planes,
                        datum_axes,
                        unavailable_datums,
                    )?;
                    tools.push(std::sync::Arc::new(body));
                }
            }
            return Self::combine_solids_with_bodies(&a, &b, &tools, operation, fuzzy_tolerance)
                .map(|(body, _)| body);
        }

        // A cut carries the two recipes it was made from, so it rebuilds without a session:
        // `{"target": {"command": …, "params": …}, "tool": {…}}`.
        if recipe.command == "doc.cut" {
            let recipe_of = |key: &str| -> Result<Recipe, String> {
                let value = recipe.params.get(key).ok_or_else(|| {
                    format!("a cut needs `{key}`, and this record does not carry it")
                })?;
                let object = value
                    .as_object()
                    .ok_or_else(|| format!("`{key}` is not a recipe"))?;
                let command = object
                    .get("command")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| format!("`{key}` names no command"))?
                    .to_owned();
                let params = object
                    .get("params")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                Ok(Recipe { command, params })
            };
            let target = Self::build_with_datums(
                &recipe_of("target")?,
                datum_planes,
                datum_axes,
                unavailable_datums,
            )?;
            let tool = Self::build_with_datums(
                &recipe_of("tool")?,
                datum_planes,
                datum_axes,
                unavailable_datums,
            )?;
            return cadio_kernel::cut(&target, &tool).map_err(|error| error.to_string());
        }

        match recipe.command.as_str() {
            // A sweep carries its outline's recipe, so it rebuilds with no session and no id to
            // resolve: the record names the command and the parameters that made the outline.
            cadio_model::commands::SWEEP => {
                let params: cadio_model::commands::SweepParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return m4::build_sweep_standalone(
                    &params,
                    datum_planes,
                    datum_axes,
                    unavailable_datums,
                );
            }
            cadio_model::commands::LOFT => {
                let params: cadio_model::commands::LoftParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return m4::build_loft_standalone(
                    &params,
                    datum_planes,
                    datum_axes,
                    unavailable_datums,
                );
            }
            cadio_model::commands::EXTRUDE_TO_LIMIT => {
                let params: cadio_model::commands::ExtrudeToLimitParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return m4::build_extrude_to_limit_standalone(
                    &params,
                    datum_planes,
                    datum_axes,
                    unavailable_datums,
                );
            }
            cadio_model::commands::CREATE_PROFILE => {
                let at = value("at", 0.0);
                let plane = cadio_model::Plane {
                    origin: plane.origin + plane.normal * at,
                    ..plane
                };
                cadio_kernel::extrude_on(
                    &Self::profile_from_recipe(recipe)?,
                    plane,
                    cadio_kernel::Limit::offset(value("below", 1.0)),
                    cadio_kernel::Limit::offset(value("above", 1.0)),
                    cadio_model::Tolerance::default(),
                )
            }
            cadio_model::commands::CREATE_BODY => cadio_kernel::extrude_on(
                &cadio_model::Profile::rectangle(value("width", 2.0), value("height", 3.0)),
                plane,
                cadio_kernel::Limit::offset(value("below", 1.0)),
                cadio_kernel::Limit::offset(value("above", 1.0)),
                cadio_model::Tolerance::default(),
            ),
            "doc.revolve" => {
                // The angle lives on the recipe, so every path that rebuilds — creation,
                // a parameter edit, a reopen — refuses a partial turn in the same words.
                // Checking it only at creation let `doc.set_params {angle: 90}` keep a
                // 360-degree body under a recipe that said 90.
                let angle = value("angle", 360.0);
                if (angle - 360.0).abs() > 1e-9 {
                    return Err(
                        "only a full turn is revolved; a partial turn needs caps at both ends \
                         of the sweep, which is a different construction"
                            .to_owned(),
                    );
                }
                let axis = cadio_model::Axis::parse(&word("axis", "z")).ok_or_else(|| {
                    format!(
                        "`{}` is not an axis to revolve about; write x, y or z",
                        word("axis", "z")
                    )
                })?;
                let outer = value("outer", 3.0);
                cadio_kernel::revolve(
                    &cadio_kernel::revolve::ring_profile(
                        value("inner", 1.0),
                        outer,
                        value("top", outer),
                        value("height", 4.0),
                    ),
                    cadio_kernel::revolve::plane_for(axis),
                    axis,
                    cadio_model::Tolerance::default(),
                )
            }
            "doc.cut_hole" => {
                let base = cadio_kernel::extrude(
                    &cadio_model::Profile::rectangle(value("width", 20.0), value("height", 30.0)),
                    cadio_kernel::Limit::offset(value("below", 5.0)),
                    cadio_kernel::Limit::offset(value("above", 5.0)),
                    cadio_model::Tolerance::default(),
                )
                .map_err(|error| error.to_string())?;
                cadio_kernel::cut_through_hole(
                    &base,
                    cadio_kernel::Hole::at(
                        value("hole_x", 0.0),
                        value("hole_y", 0.0),
                        value("radius", 4.0),
                    ),
                )
            }
            "doc.union_rod" => {
                let (below, above) = (value("below", 5.0), value("above", 5.0));
                let reach = value("reach", 5.0);
                let base = cadio_kernel::extrude(
                    &cadio_model::Profile::rectangle(value("width", 20.0), value("height", 30.0)),
                    cadio_kernel::Limit::offset(below),
                    cadio_kernel::Limit::offset(above),
                    cadio_model::Tolerance::default(),
                )
                .map_err(|error| error.to_string())?;
                cadio_kernel::union_through_rod(
                    &base,
                    cadio_kernel::Rod::new(
                        cadio_kernel::Hole::at(
                            value("hole_x", 0.0),
                            value("hole_y", 0.0),
                            value("radius", 4.0),
                        ),
                        -(below + reach),
                        above + reach,
                    ),
                )
            }
            "doc.create_slot" => {
                let height = value("height", 3.0);
                cadio_kernel::extrude_on(
                    &cadio_model::Profile::slot(value("length", 4.0), value("width", 1.0)),
                    plane,
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_model::Tolerance::default(),
                )
            }
            "doc.create_cylinder" => {
                let height = value("height", 3.0);
                cadio_kernel::extrude(
                    &cadio_model::Profile::circle(value("radius", 1.0)),
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_model::Tolerance::default(),
                )
            }
            other => return Err(format!("`{other}` cannot be rebuilt")),
        }
        .map_err(|error| error.to_string())
    }

    /// Change a feature's parameters and rebuild it: one undo step, and the
    /// previous body stays if the kernel refuses.
    pub fn set_feature_params(
        &mut self,
        id: &str,
        params: serde_json::Value,
    ) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to rebuild"))?;
        // An occurrence is not the part: it has no shape to rebuild. Two of its numbers are
        // its own — which definition it shows, and how many — and those are editable here so
        // a rebinding is one command; everything else belongs to the part or to `doc.place`.
        if recipe.command == "doc.occurrence" {
            return self.set_occurrence_params(id, index, params);
        }

        // A parameter the body's own recipe does not take is refused rather than merged:
        // it would sit in the document doing nothing, and a typo would look like a change
        // that had happened.
        let Some(known) = Self::known_params(&recipe.command) else {
            return Err(format!("`{}` takes no parameters to edit", recipe.command));
        };
        let Some(update) = params.as_object() else {
            return Err("parameters must be an object".to_owned());
        };
        for key in update.keys() {
            if !known.contains(&key.as_str()) {
                return Err(format!(
                    "`{}` has no parameter `{key}`; it takes {}",
                    recipe.command,
                    known.join(", ")
                ));
            }
        }

        let mut merged = recipe.params.clone();
        if let Some(target) = merged.as_object_mut() {
            for (key, value) in update {
                target.insert(key.clone(), value.clone());
            }
        } else {
            return Err("parameters must be an object".to_owned());
        }

        let next_recipe = Recipe::new(recipe.command.clone(), merged);
        // A parameter edit keeps the fillet: it is part of the feature, not a one-off.
        let fillet = self.document.features[index].fillet.clone();
        let top = self.document.features[index].top_fillet;
        let four = self.document.features[index].four_edge;
        let body = Self::with_four_edge(
            Self::with_top_fillet(self.build_recipe(&next_recipe), fillet, top),
            &next_recipe,
            four,
        )?;

        let old_body = self.document.features[index].body.clone();
        self.checkpoint();
        if let Some(old_body) = old_body.as_deref() {
            self.brep_scope
                .record_rebuild_transition(id, old_body, &body);
        } else {
            self.brep_scope.seed_body(id, &body);
        }
        let feature = &mut self.document.features[index];
        feature.recipe = Some(next_recipe);
        feature.body = Some(std::sync::Arc::new(body));
        if let Some(size) = params.get("above").and_then(serde_json::Value::as_f64) {
            feature.size = size as f32;
        }
        self.refresh_occurrences();
        self.revision += 1;
        self.dirty = true;
        Ok(self.document.features[index].clone())
    }

    /// Return the persisted 2D sketch constraints on feature `id`, or `&[]` if absent.
    pub fn sketch_constraints(&self, id: &str) -> &[sketch_constraints::SketchConstraint] {
        self.document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .map(|feature| feature.sketch_constraints.as_slice())
            .unwrap_or(&[])
    }

    /// Attach, replace, or clear persistent 2D sketch constraints on a `doc.create_profile`
    /// feature, re-solving vertices/arcs and rebuilding its 3D solid atomically.
    pub fn set_constraints(
        &mut self,
        id: &str,
        constraints: Vec<sketch_constraints::SketchConstraint>,
    ) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has no sketch profile"))?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` was built by `{}` and is not a `doc.create_profile` feature",
                recipe.command
            ));
        }

        if constraints.is_empty() {
            if self.document.features[index].sketch_constraints.is_empty() {
                return Ok(self.document.features[index].clone());
            }
            self.checkpoint();
            self.document.features[index].sketch_constraints.clear();
            self.invalidate_caches();
            return Ok(self.document.features[index].clone());
        }

        let (points, arcs) = Self::recipe_profile_geometry(&recipe);
        for constraint in &constraints {
            sketch_constraints::validate_persisted_constraint(constraint.kind, &points, &arcs)?;
        }

        let mut solved_points = points;
        let mut solved_arcs = arcs;
        let report = sketch_constraints::solve_constraints(
            &mut solved_points,
            &mut solved_arcs,
            &constraints,
            &[],
            None,
        );
        if matches!(
            report.status,
            sketch_constraints::ConstraintStatus::OverConstrained
        ) {
            return Err(format!(
                "sketch constraints on `{id}` are over-constrained (residual {:.3})",
                report.residual
            ));
        }

        let mut next_params = recipe.params.clone();
        let Some(params_obj) = next_params.as_object_mut() else {
            return Err(format!("`{id}` profile parameters are not an object"));
        };
        params_obj.insert(
            "points".to_owned(),
            serde_json::json!(
                solved_points
                    .iter()
                    .map(|pt| [pt.x, pt.y])
                    .collect::<Vec<_>>()
            ),
        );
        if !solved_arcs.is_empty() || params_obj.contains_key("arcs") {
            params_obj.insert(
                "arcs".to_owned(),
                serde_json::json!(
                    solved_arcs
                        .iter()
                        .map(|(after, through)| {
                            serde_json::json!({
                                "after": after,
                                "through": [through.x, through.y],
                            })
                        })
                        .collect::<Vec<_>>()
                ),
            );
        }
        let (natural_width, natural_height) = Self::span_of(&solved_points);
        if params_obj.contains_key("width") {
            params_obj.insert("width".to_owned(), serde_json::Value::from(natural_width));
        }
        if params_obj.contains_key("height") {
            params_obj.insert("height".to_owned(), serde_json::Value::from(natural_height));
        }

        let next_recipe = Recipe::new(recipe.command, next_params);
        let fillet = self.document.features[index].fillet.clone();
        let top = self.document.features[index].top_fillet;
        let four = self.document.features[index].four_edge;
        let body = Self::with_four_edge(
            Self::with_top_fillet(self.build_recipe(&next_recipe), fillet, top),
            &next_recipe,
            four,
        )?;

        let old_body = self.document.features[index].body.clone();
        self.checkpoint();
        if let Some(old_body) = old_body.as_deref() {
            self.brep_scope
                .record_rebuild_transition(id, old_body, &body);
        } else {
            self.brep_scope.seed_body(id, &body);
        }
        let feature = &mut self.document.features[index];
        feature.recipe = Some(next_recipe);
        feature.body = Some(std::sync::Arc::new(body));
        feature.sketch_constraints = constraints;
        self.refresh_occurrences();
        self.invalidate_caches();
        Ok(self.document.features[index].clone())
    }

    /// Build a slot with the kernel: a rounded profile, two offset limits. The first
    /// shape whose boundary carries arcs, so it is also the first that exercises the
    /// cylindrical lateral faces.
    pub fn create_slot(
        &mut self,
        length: f64,
        width: f64,
        height: f64,
        plane: Option<String>,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let mut params = serde_json::json!({
            "length": length,
            "width": width,
            "height": height,
        });
        if let Some(plane) = plane {
            params["plane"] = serde_json::Value::from(plane);
        }
        let recipe = Recipe::new("doc.create_slot", params);
        let body = self.build_recipe(&recipe)?;
        let placement = self.next_placement(Self::body_extent(&body));

        self.checkpoint();
        let id = self.take_id();
        let name = name.unwrap_or_else(|| format!("Slot {id}"));
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id: id.clone(),
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: height as f32,
            body: Some(std::sync::Arc::new(body)),
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        Ok(self.document.features.last().expect("just pushed"))
    }

    pub fn create_cylinder(
        &mut self,
        radius: f64,
        height: f64,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let recipe = Recipe::new(
            "doc.create_cylinder",
            serde_json::json!({ "radius": radius, "height": height }),
        );
        let body = self.build_recipe(&recipe)?;
        let placement = self.next_placement(Self::body_extent(&body));

        self.checkpoint();
        let id = self.take_id();
        let name = name.unwrap_or_else(|| format!("Cylinder {id}"));
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id: id.clone(),
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: height as f32,
            body: Some(std::sync::Arc::new(body)),
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        Ok(self.document.features.last().expect("just pushed"))
    }

    pub fn add_fixture_body(&mut self, name: Option<String>) -> String {
        self.checkpoint();
        self.append_body(name, 1.0)
    }

    /// How big a committed body is. One undo step, no more: a drag that lands
    /// on the value a feature already has changes nothing.
    pub fn set_feature_size(&mut self, id: &str, size: f32) -> Result<Feature, String> {
        if self
            .document
            .features
            .iter()
            .any(|feature| feature.id == id && feature.recipe.is_some())
        {
            return Err(format!(
                "`{id}` was built by the kernel: change its parameters instead of a single size"
            ));
        }
        if !SIZE_RANGE.contains(&size) {
            return Err(format!(
                "size {size} is outside {}..={}",
                SIZE_RANGE.start(),
                SIZE_RANGE.end()
            ));
        }
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].size == size {
            return Ok(self.document.features[index].clone());
        }
        self.checkpoint();
        self.document.features[index].size = size;
        Ok(self.document.features[index].clone())
    }

    /// Suppress a feature, or bring it back. A suppressed body is not in the
    /// model: it is not painted, not picked and not framed by a fit. One undo
    /// step, and no step when the value does not change.
    pub fn set_feature_suppressed(
        &mut self,
        id: &str,
        suppressed: bool,
    ) -> Result<Feature, String> {
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].suppressed == suppressed {
            return Ok(self.document.features[index].clone());
        }
        self.checkpoint();
        self.document.features[index].suppressed = suppressed;
        if !self.document.mates.is_empty() {
            self.resolve_mates();
        }
        Ok(self.document.features[index].clone())
    }

    /// Hide a feature from the viewport while keeping it in the model, or
    /// bring it back. One undo step, and no step when the value does not
    /// change.
    pub fn set_feature_hidden(&mut self, id: &str, hidden: bool) -> Result<Feature, String> {
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].hidden == hidden {
            return Ok(self.document.features[index].clone());
        }
        self.checkpoint();
        self.document.features[index].hidden = hidden;
        if hidden {
            self.view
                .selection_mut()
                .forget(&cadio_viewer::EntityId::new(id));
        }
        Ok(self.document.features[index].clone())
    }

    /// Rename a feature. Leading and trailing whitespace is trimmed, an empty
    /// name is refused, and a rename to the same name changes nothing.
    pub fn rename_feature(&mut self, id: &str, name: &str) -> Result<Feature, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("feature name cannot be empty".to_owned());
        }
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].name == trimmed {
            return Ok(self.document.features[index].clone());
        }
        self.checkpoint();
        self.document.features[index].name = trimmed.to_owned();
        Ok(self.document.features[index].clone())
    }

    /// Remove a feature from the document. Undoable like any other edit, and
    /// the ids of the features that stay do not change.
    /// Delete several features as one edit: one checkpoint, one undo step.
    ///
    /// The panel acts on what is selected, and a selection of three bodies is one
    /// intent, not three.
    pub fn delete_features(&mut self, ids: &[String]) -> Result<Vec<String>, String> {
        let known: Vec<String> = self
            .document
            .features
            .iter()
            .map(|feature| feature.id.clone())
            .collect();
        if let Some(missing) = ids.iter().find(|id| !known.contains(id)) {
            return Err(format!("no feature `{missing}`"));
        }
        // Deleting a part and the occurrences that show it together is one intent, so
        // only an occurrence that survives the call blocks it.
        for id in ids {
            if let Some(mate) = self
                .document
                .mates
                .iter()
                .find(|mate| mate.parent.entity == *id || mate.child.entity == *id)
            {
                return Err(format!(
                    "`{id}` is referenced by mate `{}`; remove the mate first",
                    mate.id
                ));
            }
            let surviving: Vec<String> = self
                .occurrences_of(id)
                .into_iter()
                .filter(|occurrence| !ids.contains(occurrence))
                .collect();
            if !surviving.is_empty() {
                return Err(format!(
                    "`{id}` is used by occurrence {}; a definition cannot be deleted while an \
                     occurrence shows it",
                    surviving.join(", ")
                ));
            }
        }
        self.checkpoint();
        let mut removed = Vec::new();
        for id in ids {
            self.document.base_placements.remove(id);
            if let Some(index) = self
                .document
                .features
                .iter()
                .position(|feature| &feature.id == id)
            {
                let gone = self.document.features.remove(index);
                self.view
                    .selection_mut()
                    .forget(&cadio_viewer::EntityId::new(&gone.id));
                if self.view.isolated.as_deref() == Some(gone.id.as_str()) {
                    self.view.isolated = None;
                }
                removed.push(gone.id);
            }
        }
        self.rollback = self.rollback.min(self.document.features.len());
        Ok(removed)
    }

    /// Which of a body's vertical edges are selected, as indices into the list the fillet
    /// takes — the same list a pick resolves through.
    ///
    /// `None` when nothing of that body is selected as an edge, which is the case the panel
    /// reads as "fillet them all".
    pub fn selected_vertical_edges(&self, id: &str) -> Option<Vec<usize>> {
        let feature = self.document.features.iter().find(|f| f.id == id)?;
        let body = feature.body.as_ref()?;
        let vertical = cadio_kernel::fillet::vertical_edges(body);
        let mut picked: Vec<usize> = Vec::new();
        for pick in self.view.selection().picks() {
            if pick.entity.to_string() != id {
                continue;
            }
            if pick.kind != cadio_viewer::PickKind::Edge {
                continue;
            }
            let Some(edge) = body.edges.get(pick.index) else {
                continue;
            };
            if let Some(position) = vertical.iter().position(|candidate| *candidate == edge.id)
                && !picked.contains(&position)
            {
                picked.push(position);
            }
        }
        (!picked.is_empty()).then_some(picked)
    }

    /// The features the selection names, in document order.
    /// The outward normal of one face of a feature's body, when that face is a plane.
    ///
    /// A picked face belongs to a number of its statement only when the statement is a box: its
    /// six sides are its four parameters, and a curved or tilted face is not one of them.
    pub fn picked_face_normal(&self, entity: &str, index: usize) -> Option<cadio_model::Vector3> {
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == entity)?;
        let body = feature.body.as_ref()?;
        let face = body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .nth(index)?;
        match body.surface(face.surface)? {
            cadio_model::SurfaceDef::Plane { normal, .. } => Some(match face.sense {
                cadio_model::Sense::Forward => *normal,
                cadio_model::Sense::Reversed => *normal * -1.0,
            }),
            _ => None,
        }
    }

    /// The record whose statement states the number behind a face of a composed body.
    ///
    /// A body boolean builds one solid from the bodies of its operands, so a face of the result
    /// lies on one operand's surface; that operand may itself be a boolean. The walk descends to
    /// the record that states a single number — a `create_body` — because that is the statement a
    /// pick can edit. `None` means no operand's surface holds the face.
    pub fn face_owner(&self, entity: &str, index: usize) -> Option<String> {
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == entity)?;
        let body = feature.body.as_ref()?;
        let face = body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .nth(index)?;
        let tolerance = cadio_model::Tolerance::default();
        let triangles = cadio_kernel::tessellate::tessellate_faces(body, tolerance)
            .ok()?
            .into_iter()
            .find(|(id, _)| *id == face.id)?
            .1;
        let centre = inner_point(&triangles)?;
        let surface = body.surface(face.surface)?.clone();
        // A plane states the way it faces in the model; a curved face is a band of chords, and
        // two meshes of one cylinder need not sample it at the same angles, so the point alone
        // decides there.
        let normal = match body.surface(face.surface)? {
            cadio_model::SurfaceDef::Plane { normal, .. } => Some(match face.sense {
                cadio_model::Sense::Forward => *normal,
                cadio_model::Sense::Reversed => *normal * -1.0,
            }),
            _ => None,
        };
        self.owner_of(entity, centre, normal, &surface, 0)
    }

    /// Walk a composed body's operands down to the one whose surface holds the point.
    fn owner_of(
        &self,
        record_id: &str,
        point: cadio_model::Point3,
        normal: Option<cadio_model::Vector3>,
        surface: &cadio_model::SurfaceDef,
        depth: usize,
    ) -> Option<String> {
        // A design is a finite graph of statements; the bound is a guard, not a model of it.
        const DEPTH: usize = 8;
        if depth > DEPTH {
            return None;
        }
        let project = self.design.as_ref()?;
        let record = project
            .document
            .program
            .iter()
            .find(|record| record.id == record_id)?;
        let a = record.params.get("a").and_then(serde_json::Value::as_str)?;
        let b = record.params.get("b").and_then(serde_json::Value::as_str)?;
        for operand in [a, b] {
            if !self.face_lies_on(operand, point, normal, surface) {
                continue;
            }
            return Some(
                self.owner_of(operand, point, normal, surface, depth + 1)
                    .unwrap_or_else(|| operand.to_owned()),
            );
        }
        None
    }

    /// Whether an operand's own mesh holds a face at the point, facing the way it faces.
    fn face_lies_on(
        &self,
        record_id: &str,
        point: cadio_model::Point3,
        normal: Option<cadio_model::Vector3>,
        surface: &cadio_model::SurfaceDef,
    ) -> bool {
        let Some(feature) = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == record_id)
        else {
            return false;
        };
        let Some(body) = feature.body.as_ref() else {
            return false;
        };
        let Ok(faces) =
            cadio_kernel::tessellate::tessellate_faces(body, cadio_model::Tolerance::default())
        else {
            return false;
        };
        // A plane states its own point test; a band of chords does not, and two meshes of one
        // cylinder need not sample it at the same angles, so the surface itself decides there.
        match normal {
            Some(normal) => faces.iter().any(|(_, triangles)| {
                triangles
                    .iter()
                    .any(|triangle| triangle_holds(triangle, point, Some(normal)))
            }),
            None => body.surfaces.iter().any(|other| {
                same_surface(surface, other, cadio_model::Tolerance::default().linear)
            }),
        }
    }

    /// Remember a source file's text before an edit writes over it.
    pub fn push_design_undo(&mut self, path: std::path::PathBuf, text: String) {
        self.push_design_undo_files(vec![(path, text)]);
    }

    /// Remember the texts one action is about to write over. A rename moves the project file with
    /// the source, and an undo that restored one of them would leave the project refusing.
    pub fn push_design_undo_files(&mut self, files: Vec<(std::path::PathBuf, String)>) {
        // A gesture makes many edits; the stack is bounded so a long drag cannot grow it without
        // limit, and the oldest step is the one a person cannot reach by hand anyway.
        const DEPTH: usize = 64;
        if files.is_empty() {
            return;
        }
        if self.design_history.len() >= DEPTH {
            self.design_history.remove(0);
        }
        self.design_history.push(files);
    }

    /// Whether a source edit the window made is waiting to be taken back.
    pub fn has_design_undo(&self) -> bool {
        !self.design_history.is_empty()
    }

    /// Take back the last action, returning the first file it restored.
    pub fn undo_design(&mut self) -> Result<std::path::PathBuf, String> {
        let files = self
            .design_history
            .pop()
            .ok_or_else(|| "no source edit is waiting to be taken back".to_owned())?;
        let mut first = None;
        for (path, text) in files {
            std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
            first.get_or_insert(path);
        }
        Ok(first.expect("an action has at least one file"))
    }

    /// Join the cells of every body into the faces a person reads.
    ///
    /// A boolean returns its cell decomposition, which is what a later boolean is built on; a
    /// window shows faces, so the join happens once, when a document has finished replaying.
    pub fn merge_display_faces(&mut self) {
        let tolerance = cadio_model::Tolerance::default();
        for feature in &mut self.document.features {
            let Some(body) = feature.body.as_ref() else {
                continue;
            };
            let joined = cadio_kernel::solid_boolean::merge_faces(body, tolerance);
            if joined.face_count() != body.face_count() {
                feature.body = Some(std::sync::Arc::new(joined));
            }
        }
    }

    pub fn selected_feature_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .view
            .selection()
            .picks()
            .iter()
            .map(|pick| pick.entity.to_string())
            .filter(|id| {
                self.document
                    .features
                    .iter()
                    .any(|feature| &feature.id == id)
            })
            .collect();
        ids.sort_by_key(|id| {
            self.document
                .features
                .iter()
                .position(|feature| &feature.id == id)
                .unwrap_or(usize::MAX)
        });
        ids.dedup();
        ids
    }

    pub fn delete_feature(&mut self, id: &str) -> Result<String, String> {
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        let used = self.occurrences_of(id);
        if !used.is_empty() {
            return Err(format!(
                "`{id}` is used by occurrence {}; a definition cannot be deleted while an \
                 occurrence shows it",
                used.join(", ")
            ));
        }
        if let Some(mate) = self
            .document
            .mates
            .iter()
            .find(|mate| mate.parent.entity == id || mate.child.entity == id)
        {
            return Err(format!(
                "`{id}` is referenced by mate `{}`; remove the mate first",
                mate.id
            ));
        }
        self.checkpoint();
        let removed = self.document.features.remove(index);
        self.document.base_placements.remove(&removed.id);
        // The bar cannot sit past the end of a shorter document.
        self.rollback = self.rollback.min(self.document.features.len());
        self.view
            .selection_mut()
            .forget(&cadio_viewer::EntityId::new(&removed.id));
        if self.view.isolated.as_deref() == Some(removed.id.as_str()) {
            self.view.isolated = None;
        }
        Ok(removed.id)
    }

    /// The one feature the selection addresses, if it addresses exactly one and
    /// that feature is in the document. What a ribbon tile acts on.
    pub fn selected_feature_id(&self) -> Option<&str> {
        let picks = self.view.selection().picks();
        let first = picks.first()?.entity.to_string();
        if picks.iter().any(|pick| pick.entity.to_string() != first) {
            return None;
        }
        // The id has to name a feature the document still holds: a pick of a
        // body that was deleted is stale, not a target.
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == first)?;
        Some(self.document.features[index].id.as_str())
    }

    /// The feature being built, if any.
    pub fn pending(&self) -> Option<&Pending> {
        self.pending.as_ref()
    }

    /// Start building a feature with any construction command.
    ///
    /// One transaction at a time is the invariant the commit and cancel paths
    /// rely on, so a second begin is refused rather than replacing the first.
    /// The preview is a real build: a parameter set that the kernel refuses is
    /// reported now, not at commit time.
    pub fn begin_command(
        &mut self,
        command: &str,
        params: serde_json::Value,
    ) -> Result<(), String> {
        if self.pending.is_some() {
            return Err("a feature is already being built".to_owned());
        }
        let recipe = Recipe::new(command, params);
        let mut pending = Pending {
            command: command.to_owned(),
            params: recipe.params.clone(),
            body: None,
            error: None,
        };
        match Self::build(&recipe) {
            Ok(body) => pending.body = Some(std::sync::Arc::new(body)),
            Err(error) => {
                if error == format!("`{command}` cannot be rebuilt") {
                    return Err(error);
                }
                pending.error = Some(error);
            }
        }
        self.pending = Some(pending);
        Ok(())
    }

    /// Rebind an occurrence, or change how many of the part it stands for.
    ///
    /// A definition may be an assembly, so a rebinding is walked for a cycle before it is
    /// kept: a chain that returns to itself has no bottom for the bill to reach.
    fn set_occurrence_params(
        &mut self,
        id: &str,
        index: usize,
        params: serde_json::Value,
    ) -> Result<Feature, String> {
        let Some(object) = params.as_object() else {
            return Err(format!(
                "`{id}` takes named parameters, and this is not an object"
            ));
        };
        let mut recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` has no recipe"))?;
        for key in object.keys() {
            if key != "definition" && key != "quantity" {
                return Err(format!(
                    "`{id}` is an occurrence: it takes `definition` and `quantity`, not `{key}`; \
                     move it with `doc.place` and edit the part itself"
                ));
            }
        }

        let mut definition = recipe
            .params
            .get("definition")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if let Some(value) = object.get("definition") {
            let Some(name) = value.as_str() else {
                return Err(format!(
                    "`{id}` needs a definition name, and this is not one"
                ));
            };
            definition = name.to_owned();
        }
        if let Some(value) = object.get("quantity") {
            let Some(quantity) = value.as_i64() else {
                return Err(format!(
                    "`{id}` needs a whole quantity, and this is not one"
                ));
            };
            if quantity < 1 {
                return Err(cadio_model::OccurrenceError::BadQuantity { quantity }.to_string());
            }
        }

        let definition = self.resolve_feature_alias(&definition).to_owned();
        // The new definition has to exist, and the chain from it must not come back here.
        let target = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == definition)
            .ok_or_else(|| format!("no definition `{definition}` to occur"))?;
        let body = target.body.clone();
        if body.is_none() && target.occurrence().is_none() {
            return Err(format!(
                "`{definition}` has no body, so there is no part to place"
            ));
        }
        let chain = self.chain_from(&definition);
        if definition == id || chain.iter().any(|step| step == id) {
            return Err(format!(
                "`{id}` cannot show `{definition}`: the chain would come back to itself"
            ));
        }

        let Some(recipe_object) = recipe.params.as_object_mut() else {
            return Err("an occurrence's record is not an object".to_owned());
        };
        for (key, value) in object {
            recipe_object.insert(key.clone(), value.clone());
        }
        if !recipe_object.contains_key("quantity") {
            recipe_object.insert("quantity".to_owned(), serde_json::json!(1));
        }

        let name = {
            let quantity = recipe
                .params
                .get("quantity")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(1);
            let source = self
                .document
                .features
                .iter()
                .find(|feature| feature.id == definition)
                .map(|feature| feature.name.clone())
                .unwrap_or_else(|| definition.clone());
            if quantity > 1 {
                format!("{source} ×{quantity}")
            } else {
                source
            }
        };
        self.checkpoint();
        let size = body
            .as_ref()
            .map(|body| Self::body_extent(body) as f32)
            .unwrap_or_default();
        let feature = &mut self.document.features[index];
        feature.recipe = Some(recipe);
        feature.body = body;
        feature.size = size;
        feature.name = name;
        self.refresh_occurrences();
        Ok(self.document.features[index].clone())
    }

    /// Change one parameter of the feature being built and rebuild its preview.
    ///
    /// A refused value keeps the previous preview and records the reason, so the
    /// panel can show what is wrong without the model disappearing.
    pub fn set_pending_param(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        let Some(pending) = self.pending.as_ref() else {
            return Err("no feature is being built".to_owned());
        };
        let mut params = pending.params.clone();
        let Some(object) = params.as_object_mut() else {
            return Err("pending parameters are not an object".to_owned());
        };
        object.insert(key.to_owned(), value);
        let recipe = Recipe::new(pending.command.clone(), params);
        let (body, error) = match Self::build(&recipe) {
            Ok(body) => (Some(std::sync::Arc::new(body)), None),
            Err(error) => (
                self.pending
                    .as_ref()
                    .and_then(|pending| pending.body.clone()),
                Some(error),
            ),
        };
        if let Some(pending) = self.pending.as_mut() {
            pending.params = recipe.params;
            pending.body = body;
            pending.error = error;
        }
        Ok(())
    }

    /// Commit the pending feature. That is one undo step, exactly like adding
    /// the same body outright, and the feature keeps its parameters so it can be
    /// rebuilt later.
    pub fn commit_pending(&mut self) -> Result<String, String> {
        let Some(pending) = self.pending.as_ref() else {
            return Err("no feature is being built".to_owned());
        };
        if let Some(error) = pending.error.clone() {
            return Err(format!("cannot commit: {error}"));
        }
        let Some(body) = pending.body.clone() else {
            return Err("cannot commit: nothing was built".to_owned());
        };
        let recipe = Recipe::new(pending.command.clone(), pending.params.clone());
        let command = pending.command.clone();
        // The program keeps what the feature was built from, not the preview.
        let params = recipe.params.clone();
        self.checkpoint();
        let id = self.take_id();
        let name = match command.as_str() {
            cadio_model::commands::CREATE_BODY => format!("Box {id}"),
            "doc.create_cylinder" => format!("Cylinder {id}"),
            "doc.create_slot" => format!("Slot {id}"),
            other => format!("{other} {id}"),
        };
        let size = recipe
            .params
            .get("above")
            .or_else(|| recipe.params.get("height"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(1.0) as f32;
        let placement = self.next_placement(Self::body_extent(&body));
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id: id.clone(),
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body: Some(body),
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.pending = None;
        // A body committed from the preview is a step in the program like any
        // other: a document that cannot replay it cannot be reopened, and the
        // preview would be a place where the document quietly stops being a
        // program.
        self.record(&command, params, &serde_json::json!({}), vec![id.clone()]);
        Ok(id)
    }

    /// Drop the pending feature without touching the document, the history or,
    /// beyond the preview itself, the selection.
    pub fn cancel_pending(&mut self) -> bool {
        if self.pending.take().is_none() {
            return false;
        }
        // A pick of the preview addresses geometry that no longer exists.
        self.view
            .selection_mut()
            .forget(&cadio_viewer::EntityId::new(PENDING_ID));
        true
    }

    /// Append a finished body; the caller owns the checkpoint.
    fn append_body(&mut self, name: Option<String>, size: f32) -> String {
        let id = self.take_id();
        let name = name.unwrap_or_else(|| format!("Fixture body {id}"));
        self.document.features.push(Feature {
            id: id.clone(),
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body: None,
            recipe: None,
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        // A new feature is the last one, so the bar moves past it: adding a
        // body never leaves the model showing less than it did.
        self.rollback = self.document.features.len();
        id
    }

    fn invalidate_scene_cache(&mut self) {
        *self.scene_cache.borrow_mut() = None;
        *self.clash_cache.borrow_mut() = None;
    }

    fn invalidate_caches(&mut self) {
        *self.scene_cache.borrow_mut() = None;
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
    }

    /// Collapse the most recent intermediate undo snapshot so two consecutive recorded
    /// commands (such as `doc.create_profile` + `doc.set_constraints`) undo/redo as one step
    /// while preserving all document program records and monotonic `revision`.
    pub fn coalesce_last_undo_step(&mut self) -> bool {
        if self.undo.len() < 2 {
            return false;
        }
        self.undo.pop();
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some((previous, program, brep_scope)) = self.undo.pop() else {
            return false;
        };
        let at_end = self.rollback() == self.document.features.len();
        self.redo.push((
            self.document.clone(),
            self.program.clone(),
            self.brep_scope.clone(),
        ));
        self.document = previous;
        self.program = program;
        self.brep_scope = brep_scope;
        self.feature_aliases.clear();
        self.rollback = if at_end {
            self.document.features.len()
        } else {
            self.rollback.min(self.document.features.len())
        };
        self.prune_stale_view_refs();
        *self.scene_cache.borrow_mut() = None;
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
        self.dirty = true;
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((next, program, brep_scope)) = self.redo.pop() else {
            return false;
        };
        let at_end = self.rollback() == self.document.features.len();
        self.undo.push((
            self.document.clone(),
            self.program.clone(),
            self.brep_scope.clone(),
        ));
        self.document = next;
        self.program = program;
        self.brep_scope = brep_scope;
        self.feature_aliases.clear();
        self.rollback = if at_end {
            self.document.features.len()
        } else {
            self.rollback.min(self.document.features.len())
        };
        self.prune_stale_view_refs();
        *self.scene_cache.borrow_mut() = None;
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
        self.dirty = true;
        self.revision += 1;
        true
    }
}

fn union_bounds(a: cadio_viewer::Bounds, b: cadio_viewer::Bounds) -> cadio_viewer::Bounds {
    cadio_viewer::Bounds::new(
        cadio_viewer::Vec3::new(
            a.min.x.min(b.min.x),
            a.min.y.min(b.min.y),
            a.min.z.min(b.min.z),
        ),
        cadio_viewer::Vec3::new(
            a.max.x.max(b.max.x),
            a.max.y.max(b.max.y),
            a.max.z.max(b.max.z),
        ),
    )
}

fn golden_angle_dir(index: usize, count: usize) -> cadio_viewer::Vec3 {
    let n = count.max(2) as f32;
    let z = (1.0 - 2.0 * (index as f32 + 0.5) / n).clamp(-1.0, 1.0);
    let r_xy = (1.0 - z * z).max(0.0).sqrt();
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let theta = index as f32 * golden_angle;
    cadio_viewer::Vec3::new(r_xy * theta.cos(), r_xy * theta.sin(), z)
        .normalize()
        .unwrap_or(cadio_viewer::Vec3::new(1.0, 0.0, 0.0))
}

fn translate_scene_entity(entity: &mut cadio_viewer::SceneEntity, delta: cadio_viewer::Vec3) {
    for ring in &mut entity.faces {
        for point in ring {
            *point = *point + delta;
        }
    }
    for (origin, _) in entity.face_axes.iter_mut().flatten() {
        *origin = *origin + delta;
    }
    for curve in &mut entity.edges {
        match curve {
            cadio_viewer::SceneCurve::Line { from, to } => {
                *from = *from + delta;
                *to = *to + delta;
            }
            cadio_viewer::SceneCurve::Arc { centre, .. }
            | cadio_viewer::SceneCurve::Ellipse { centre, .. } => {
                *centre = *centre + delta;
            }
        }
    }
    for band in &mut entity.bands {
        band.low = band.low + delta;
        band.high = band.high + delta;
    }
}

fn apply_radial_explode(scene: &mut [cadio_viewer::SceneEntity], explode: f32) {
    let visible: Vec<(usize, cadio_viewer::Bounds, cadio_viewer::Vec3)> = scene
        .iter()
        .enumerate()
        .filter(|(_, entity)| entity.visible && entity.id.to_string() != PENDING_ID)
        .filter_map(|(index, entity)| {
            let bounds = entity.bounds()?;
            Some((index, bounds, bounds.center()))
        })
        .collect();
    if visible.len() <= 1 {
        return;
    }
    let count = visible.len();
    let centroid = visible
        .iter()
        .fold(cadio_viewer::Vec3::ZERO, |acc, (_, _, center)| {
            acc + *center
        })
        * (1.0 / count as f32);
    let assembly_bounds = visible
        .iter()
        .map(|(_, bounds, _)| *bounds)
        .reduce(union_bounds)
        .expect("visible has at least two entries");
    let radius = ((assembly_bounds.max - assembly_bounds.min).length() * 0.5).max(1e-3);
    let t = (explode / 100.0).clamp(0.0, 1.0);
    for (rank, (index, _, center)) in visible.into_iter().enumerate() {
        let diff = center - centroid;
        let dist = diff.length();
        let dir = if dist > 1e-4 {
            diff * (1.0 / dist)
        } else {
            golden_angle_dir(rank, count)
        };
        let delta = dir * (t * (0.5 * dist + 0.35 * radius));
        translate_scene_entity(&mut scene[index], delta);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct HandleInfo {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The command the control runs, or nothing when it is furniture.
    pub command: Option<String>,
    /// The parameters that control would send, so a caller presses it exactly
    /// as a click would.
    pub params: Option<serde_json::Value>,
    /// Whether the control can be pressed right now.
    pub enabled: bool,
}

/// One rendered frame, in the renderer's own bytes.
///
/// The command layer never renders: it asks the process for a picture through this type, so the
/// session keeps no dependency on a graphics API and `just ui-layering` keeps passing.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    /// PNG bytes.
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Whether this camera puts any part of `bounds` inside the viewport.
///
/// A capture that shows nothing is a picture of the background, and an agent that asks for a picture
/// wants the model: when the camera has never been framed (a headless session has no window to frame
/// it), the capture frames it first.
pub fn camera_shows(
    camera: &cadio_viewer::CameraState,
    bounds: cadio_viewer::Bounds,
    viewport: cadio_viewer::Viewport,
) -> bool {
    let (min, max) = (bounds.min, bounds.max);
    let mut corners = Vec::with_capacity(8);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                corners.push(cadio_viewer::Vec3::new(x, y, z));
            }
        }
    }
    let (width, height) = (viewport.width, viewport.height);
    corners.iter().any(|corner| {
        camera
            .project(*corner, viewport)
            .map(|projected| {
                projected.depth > 0.0
                    && projected.screen.x >= 0.0
                    && projected.screen.y >= 0.0
                    && projected.screen.x <= width
                    && projected.screen.y <= height
            })
            .unwrap_or(false)
    })
}

/// Base64 of bytes, for the one place a result must carry a picture as text.
///
/// Hand-rolled because the alternative is a dependency for twenty lines, and the alphabet is fixed by
/// RFC 4648.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let three = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let packed = (u32::from(three[0]) << 16) | (u32::from(three[1]) << 8) | u32::from(three[2]);
        out.push(ALPHABET[(packed >> 18) as usize & 63] as char);
        out.push(ALPHABET[(packed >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(packed >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[packed as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// How a process renders one frame of what the session describes.
pub type CaptureFn = fn(
    &[cadio_viewer::SceneEntity],
    &cadio_viewer::CameraState,
    u32,
    u32,
    [u8; 3],
) -> Option<Capture>;

/// Studio rendering options active during a `view.capture` call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureStyle {
    pub display: DisplayStyle,
    pub material: MaterialPreset,
    pub section_plane: [f32; 4],
    pub ground_shadow: bool,
    pub dark_theme: Option<bool>,
}

impl Default for CaptureStyle {
    fn default() -> Self {
        Self {
            display: DisplayStyle::default(),
            material: MaterialPreset::default(),
            section_plane: [0.0; 4],
            ground_shadow: true,
            dark_theme: None,
        }
    }
}

std::thread_local! {
    static CAPTURE_STYLE: std::cell::Cell<Option<CaptureStyle>> = const { std::cell::Cell::new(None) };
}

/// Run `f` with `style` scoped as the active headless `view.capture` configuration on this thread.
pub fn with_capture_style<R>(style: CaptureStyle, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<CaptureStyle>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CAPTURE_STYLE.with(|slot| slot.set(self.0));
        }
    }
    let previous = CAPTURE_STYLE.with(|slot| slot.replace(Some(style)));
    let _reset = Reset(previous);
    f()
}

/// Active [`CaptureStyle`] for the in-progress `view.capture` call on this thread, if any.
pub fn active_capture_style() -> Option<CaptureStyle> {
    CAPTURE_STYLE.with(|slot| slot.get())
}

/// Interface state at the moment of a call. Read-only for commands, and empty in
/// a headless session, which is what makes observation testable without a window.
///
/// Not `PartialEq`: it carries the process's capture hook, and two function pointers compare by
/// address, which is not a meaningful answer to "are these the same interface state".
#[derive(Clone, Debug, Default)]
pub struct UiSnapshot {
    pub theme: &'static str,
    pub handles: Vec<HandleInfo>,
    /// Where the viewport was painted, in device pixels, as `[x, y, width, height]`.
    pub viewport: Option<[f32; 4]>,
    /// The camera the view commands move, so an observer can read back the view.
    pub camera: Option<CameraView>,
    /// Whether the sheet draws its grid.
    pub grid: bool,
    /// How the sheet presents the model.
    pub display: DisplayStyle,
    /// Whether the document text is open beside the model.
    pub text_open: bool,
    /// What the text pane currently holds. A command that runs the pane's text
    /// reads it here, so the pane and the command cannot disagree about the
    /// source.
    pub text_source: String,
    /// Whether the bill of materials is open beside the model.
    pub bom_open: bool,
    /// Whether the version comparison is open beside the model.
    pub diff_open: bool,
    /// Whether the agent journal is open beside the model.
    pub agent_open: bool,
    /// Whether the floating B-Rep measure readout is open.
    pub measure_open: bool,
    /// What the agent channel is doing: whether it is listening, what it has carried. A window fills
    /// this from its own channel; a headless session has none, and says so.
    pub agent: crate::agent::AgentState,
    /// How this process renders a frame, when it can. A plain function pointer rather than a closure,
    /// so the snapshot stays `Clone`, `Debug` and `PartialEq` and a headless host can point at the
    /// same renderer a window does.
    pub capture: Option<CaptureFn>,
    /// Active or latest background document rebuild progress reported by `observe.ui`.
    pub rebuild: Option<RebuildProgress>,
}

/// The camera as an observer sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub target: [f32; 3],
    pub distance: f32,
    /// Orbit angles in radians.
    pub yaw: f32,
    pub pitch: f32,
}

struct PatternDefinition {
    index: usize,
    body: Option<std::sync::Arc<cadio_model::Body>>,
    name: String,
    placement: Placement,
}

fn pattern_placement_matrix(placement: Placement) -> [[f64; 3]; 3] {
    let (a, b, g) = (
        placement.spin.to_radians(),
        placement.tilt.to_radians(),
        placement.roll.to_radians(),
    );
    let (sa, ca, sb, cb, sg, cg) = (a.sin(), a.cos(), b.sin(), b.cos(), g.sin(), g.cos());
    [
        [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
        [cb * sa, cb * ca, -sb],
        [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
    ]
}

fn pattern_axis_angle_matrix(axis: cadio_model::Vector3, theta: f64) -> [[f64; 3]; 3] {
    let (s, c) = theta.sin_cos();
    let omc = 1.0 - c;
    let (x, y, z) = (axis.x, axis.y, axis.z);
    [
        [c + x * x * omc, x * y * omc - z * s, x * z * omc + y * s],
        [y * x * omc + z * s, c + y * y * omc, y * z * omc - x * s],
        [z * x * omc - y * s, z * y * omc + x * s, c + z * z * omc],
    ]
}

fn pattern_mat_vec(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn pattern_mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for col in 0..3 {
            out[row][col] = (0..3).map(|k| a[row][k] * b[k][col]).sum();
        }
    }
    out
}

fn pattern_matrix_to_euler(m: [[f64; 3]; 3]) -> (f64, f64, f64) {
    let clean_zero = |v: f64| if v.abs() <= 1e-12 { 0.0 } else { v };
    let sb = (-m[1][2]).clamp(-1.0, 1.0);
    let tilt = sb.asin();
    let cb = tilt.cos();
    let (spin, roll) = if cb.abs() > 1e-12 {
        (m[1][0].atan2(m[1][1]), m[0][2].atan2(m[2][2]))
    } else if sb > 0.0 {
        (0.0, m[0][1].atan2(m[0][0]))
    } else {
        (0.0, (-m[0][1]).atan2(m[0][0]))
    };
    (
        clean_zero(spin.to_degrees()),
        clean_zero(tilt.to_degrees()),
        clean_zero(roll.to_degrees()),
    )
}

/// Output returned by [`Session::import_subassembly`].
#[derive(Clone, Debug, PartialEq)]
pub struct SubassemblyImportOutput {
    pub definition: String,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub subassembly: cadio_model::SubassemblyRef,
    pub volume: f64,
}

/// What `doc.link_component` created: the link's own definition, the definitions it imported, and
/// the occurrences it placed.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkComponentOutput {
    pub definition: String,
    pub definitions: Vec<String>,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub source: cadio_model::ExternalLink,
    /// How many placements the linked file itself states.
    pub parts: usize,
}

/// One link a reload refreshed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkReloaded {
    pub definition: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

/// One link a reload refused, and why. The link keeps the definitions it had.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkReloadFailure {
    pub definition: String,
    pub path: String,
    pub reason: String,
}

/// One entity a reload re-attached after the upstream geometry changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkRebind {
    pub consumer: String,
    pub target: String,
    pub origin_id: u64,
    pub resolved_ids: Vec<u64>,
    pub method: String,
}

/// The result of `doc.reload_links`: what was refreshed, what was already current, what refused,
/// and every entity re-attachment the reload recorded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkReloadReport {
    pub reloaded: Vec<LinkReloaded>,
    pub unchanged: Vec<String>,
    pub failures: Vec<LinkReloadFailure>,
    pub rebinds: Vec<LinkRebind>,
}

impl LinkReloadReport {
    /// Whether every link asked of this reload was refreshed or already current.
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct LocalPlacementPayload {
    x: f64,
    y: f64,
    z: f64,
    spin: f64,
    tilt: f64,
    roll: f64,
}

impl LocalPlacementPayload {
    fn from_occ(occ: cadio_model::OccurrencePlacement) -> Self {
        Self {
            x: occ.x,
            y: occ.y,
            z: occ.z,
            spin: occ.spin,
            tilt: occ.tilt,
            roll: occ.roll,
        }
    }

    fn into_occ(self) -> cadio_model::OccurrencePlacement {
        cadio_model::OccurrencePlacement {
            x: self.x,
            y: self.y,
            z: self.z,
            spin: self.spin,
            tilt: self.tilt,
            roll: self.roll,
        }
    }
}

fn compose_occurrence_placements(
    parent: cadio_model::OccurrencePlacement,
    local: cadio_model::OccurrencePlacement,
) -> Placement {
    let rp = mate_solver::euler_to_rotation_matrix(parent.spin, parent.tilt, parent.roll);
    let rl = mate_solver::euler_to_rotation_matrix(local.spin, local.tilt, local.roll);
    let rc = pattern_mat_mul(rp, rl);
    let (spin, tilt, roll) = mate_solver::rotation_matrix_to_euler(rc);
    let offset = pattern_mat_vec(rp, [local.x, local.y, local.z]);
    Placement::from_degrees(
        parent.x + offset[0],
        parent.y + offset[1],
        parent.z + offset[2],
        spin,
        tilt,
        roll,
    )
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
