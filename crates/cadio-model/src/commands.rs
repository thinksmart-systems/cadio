//! The command vocabulary the window and the design front end share.
//!
//! Five commands are named here with their parameter types, their defaults and the words a
//! refusal quotes, so a design source and a clicked command produce records of the same
//! shape. A new capability lands here first and its registry entry references it.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::drawing::{SheetSize, ToleranceSpec};
use crate::mate::{AssemblyMate, MateKind, TopologyAnchor};
use crate::nurbs::{NurbsCurve, NurbsSurface};
use crate::{CurveDef, Plane, Point3, Sense, SurfaceDef, Vector3};

/// A body extruded from a rectangle.
pub const CREATE_BODY: &str = "doc.create_body";
/// A body extruded from a drawn outline.
pub const CREATE_PROFILE: &str = "doc.create_profile";
/// Two outlines combined on one plane.
pub const BOOLEAN: &str = "doc.boolean";
/// A rounded edge on a swept prism.
pub const FILLET: &str = "doc.fillet";
/// One segment pulled to a dimension.
pub const DIMENSION: &str = "doc.dimension";
/// A definition placed in the document: where it sits, and how many of it.
pub const OCCURRENCE: &str = "doc.occurrence";
/// A fit declared between two parts.
pub const FIT: &str = "doc.fit";
/// A parametric assembly mate declared between two topology anchors.
pub const MATE: &str = "doc.mate";
/// Removal of a declared assembly mate by identity.
pub const REMOVE_MATE: &str = "doc.remove_mate";
/// Scalar parameter update on an existing assembly mate.
pub const SET_MATE_VALUE: &str = "doc.set_mate_value";
/// Interactive or committed drag of a degree of freedom within solved assembly constraints.
pub const DRAG_DOF: &str = "doc.drag_dof";
/// Import of an external `.cadio` or STEP sub-assembly as a reusable definition and placed occurrence.
pub const IMPORT_SUBASSEMBLY: &str = "doc.import_subassembly";
/// A read-only link from a definition to an external `.cadio` or STEP file, with an optional
/// initial occurrence.
pub const LINK_COMPONENT: &str = "doc.link_component";
/// Reload of every external link whose file changed, rebinding downstream topology.
pub const RELOAD_LINKS: &str = "doc.reload_links";
/// A body hollowed to a wall thickness, with one face left open.
pub const SHELL: &str = "doc.shell";
/// A body reflected across a plane.
pub const MIRROR: &str = "doc.mirror";
/// A linear pattern of occurrences along a direction.
pub const PATTERN_LINEAR: &str = "doc.pattern_linear";
/// A circular pattern of occurrences around an axis.
pub const PATTERN_CIRCULAR: &str = "doc.pattern_circular";
/// Creation or update of a named parameter configuration.
pub const SET_CONFIGURATION: &str = "doc.set_configuration";
/// Removal of a named parameter configuration.
pub const REMOVE_CONFIGURATION: &str = "doc.remove_configuration";
/// Activation of a named parameter configuration.
pub const ACTIVATE_CONFIGURATION: &str = "doc.activate_configuration";
/// A named construction datum plane.
pub const DATUM_PLANE: &str = "doc.create_datum_plane";
/// A named construction datum axis.
pub const DATUM_AXIS: &str = "doc.create_datum_axis";
/// A bevelled transition replacing a sharp edge between two faces.
pub const CHAMFER: &str = "doc.chamfer";
/// A rounded transition along an edge whose radius varies from start to end.
pub const FILLET_VARIABLE: &str = "doc.fillet_variable";
/// Selected faces tilted about a neutral plane along a pull direction.
pub const DRAFT: &str = "doc.draft";
/// A profile carried along a path or 3D spine curve.
pub const SWEEP: &str = "doc.sweep";
/// A solid interpolated across two or more positioned section profiles.
pub const LOFT: &str = "doc.loft";
/// Selected faces pushed or pulled along their outward surface normals.
pub const OFFSET_FACES: &str = "doc.offset_faces";
/// Selected faces rigidly translated in 3D.
pub const MOVE_FACES: &str = "doc.move_faces";
/// A single face's carrier surface and orientation replaced.
pub const REPLACE_FACE: &str = "doc.replace_face";
/// Selected faces deleted with boundary gap closure.
pub const DELETE_FACES: &str = "doc.delete_faces";
/// Recognized manufacturing features or explicit faces removed.
pub const DEFEATURE: &str = "doc.defeature";
/// Explicit tolerance-bounded B-Rep topology repair.
pub const HEAL: &str = "doc.heal";
/// A profile extruded to a distance, thin wall, or target body limit.
pub const EXTRUDE_TO_LIMIT: &str = "doc.extrude_to_limit";
/// A constant-radius fillet tangent to two side faces while removing an intermediate face.
pub const FILLET_TRITANGENT: &str = "doc.fillet_tritangent";
/// Concatenate multiple NURBS surface patches along `u` with `G1` or `G2` continuity.
pub const CONCATENATE_SURFACES: &str = "doc.concatenate_surfaces";
/// Fill an N-sided boundary loop with `G1` NURBS Coons/Gregory patches.
pub const FILL_N_SIDED: &str = "doc.fill_n_sided";
/// Decompose mixed bodies into disjoint cellular regions and selectively retain cells.
pub const PARTITION: &str = "doc.partition";

/// A named production drawing sheet stated on the document.
pub const CREATE_DRAWING_SHEET: &str = "doc.create_drawing_sheet";
/// A view stated on a production drawing sheet.
pub const ADD_DRAWING_VIEW: &str = "doc.add_drawing_view";
/// An associative dimension or annotation stated on a drawing view.
pub const ADD_DRAWING_ANNOTATION: &str = "doc.add_drawing_annotation";
/// A resolved production drawing sheet written out as DXF, SVG or PDF.
pub const EXPORT_DRAWING_SHEET: &str = "doc.export_drawing_sheet";

/// An open end of a sketch segment extended along its own line to its nearest neighbour.
pub const SKETCH_EXTEND: &str = "sketch.extend";
/// Two sketch segments meeting at a corner rounded by a tangent arc.
pub const SKETCH_FILLET: &str = "sketch.fillet";
/// Two sketch segments meeting at a corner cut by a bevel.
pub const SKETCH_CHAMFER: &str = "sketch.chamfer";

/// The sheet sizes a production drawing states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SheetSizeSpec {
    /// 297 x 210 mm.
    A4,
    /// 420 x 297 mm.
    #[default]
    A3,
    /// 594 x 420 mm.
    A2,
    /// A trim size the document states.
    Custom,
}

/// Creating a named production drawing sheet (`doc.create_drawing_sheet`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateDrawingSheetParams {
    /// The name the sheet is held under, and what a later command names.
    pub name: String,
    /// The standard trim size; absent means `a3`.
    #[serde(default)]
    pub size: Option<SheetSizeSpec>,
    /// A custom sheet width in millimetres, required with `size: "custom"`.
    #[serde(default)]
    #[schemars(range(min = 0.05, max = 5000.0))]
    pub width_mm: Option<f64>,
    /// A custom sheet height in millimetres, required with `size: "custom"`.
    #[serde(default)]
    #[schemars(range(min = 0.05, max = 5000.0))]
    pub height_mm: Option<f64>,
    /// Where the sheet sits in the document, along x in millimetres.
    #[serde(default)]
    pub origin_x_mm: Option<f64>,
    /// Where the sheet sits in the document, along y in millimetres.
    #[serde(default)]
    pub origin_y_mm: Option<f64>,
    /// The drawing scale the sheet states in its title block.
    #[serde(default)]
    #[schemars(range(min = 0.01, max = 100.0))]
    pub scale: Option<f64>,
}

impl CreateDrawingSheetParams {
    /// The trim size this sheet states.
    pub fn sheet_size(&self) -> Result<SheetSize, String> {
        match self.size.unwrap_or_default() {
            SheetSizeSpec::A4 => Ok(SheetSize::A4),
            SheetSizeSpec::A3 => Ok(SheetSize::A3),
            SheetSizeSpec::A2 => Ok(SheetSize::A2),
            SheetSizeSpec::Custom => match (self.width_mm, self.height_mm) {
                (Some(width_mm), Some(height_mm)) => Ok(SheetSize::Custom {
                    width_mm,
                    height_mm,
                }),
                _ => Err(
                    "a `custom` sheet states `width_mm` and `height_mm`, both in millimetres"
                        .to_owned(),
                ),
            },
        }
    }

    /// Validate the name, the size and the placement before anything is created.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a drawing sheet needs a non-empty `name`".to_owned());
        }
        self.sheet_size()?
            .validate()
            .map_err(|error| error.to_string())?;
        for (label, value) in [
            ("origin_x_mm", self.origin_x_mm),
            ("origin_y_mm", self.origin_y_mm),
        ] {
            if let Some(value) = value
                && !value.is_finite()
            {
                return Err(format!("`{label}` must be finite"));
            }
        }
        if let Some(scale) = self.scale
            && (!scale.is_finite() || scale <= 0.0)
        {
            return Err("a sheet `scale` must be finite and greater than zero".to_owned());
        }
        Ok(())
    }
}

/// The kind of view a drawing states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DrawingViewKind {
    /// One of the six principal directions.
    #[default]
    Orthographic,
    /// A pictorial view along the isometric direction.
    Isometric,
    /// A cut through the model with a stated plane.
    Section,
    /// A region of a parent view, cropped and scaled on its own.
    Detail,
    /// A projection along an arbitrary normal.
    Auxiliary,
}

/// Adding a view to a production drawing sheet (`doc.add_drawing_view`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddDrawingViewParams {
    /// The sheet the view is stated on.
    pub sheet: String,
    /// The name the view is held under, and what a detail or annotation names.
    pub view: String,
    /// Which kind of view it is; absent means `orthographic`.
    #[serde(default)]
    pub kind: DrawingViewKind,
    /// For an orthographic view: `front`, `back`, `top`, `bottom`, `left` or `right`.
    #[serde(default)]
    pub direction: Option<String>,
    /// For a section view: a point on the cutting plane, in model millimetres.
    #[serde(default)]
    pub plane_origin_mm: Option<[f64; 3]>,
    /// For a section view: the cutting plane's normal.
    #[serde(default)]
    pub plane_normal_mm: Option<[f64; 3]>,
    /// For a section or auxiliary view: the direction the viewer looks along.
    #[serde(default)]
    pub view_direction_mm: Option<[f64; 3]>,
    /// For a section or auxiliary view: the view's up axis.
    #[serde(default)]
    pub up_mm: Option<[f64; 3]>,
    /// For a detail view: the view it crops.
    #[serde(default)]
    pub parent: Option<String>,
    /// For a detail view: the crop's centre along x, in the parent's millimetres.
    #[serde(default)]
    pub crop_center_mm: Option<[f64; 2]>,
    /// For a detail view: a circular crop's radius, in the parent's millimetres.
    #[serde(default)]
    pub crop_radius_mm: Option<f64>,
    /// For a detail view: a rectangular crop's lower-left corner.
    #[serde(default)]
    pub crop_min_mm: Option<[f64; 2]>,
    /// For a detail view: a rectangular crop's upper-right corner.
    #[serde(default)]
    pub crop_max_mm: Option<[f64; 2]>,
    /// Where the view's lower-left corner sits on the sheet, in millimetres.
    #[serde(default)]
    pub origin_mm: Option<[f64; 2]>,
    /// The view's own drawing scale; absent means 1:1.
    #[serde(default)]
    #[schemars(range(min = 0.01, max = 100.0))]
    pub scale: Option<f64>,
    /// The view's caption on the sheet; absent means the kind's own word.
    #[serde(default)]
    pub label: Option<String>,
}

/// The tolerance a drawing annotation states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToleranceKind {
    /// A basic dimension: the value stands alone.
    #[default]
    None,
    /// A symmetric band, `±0.05`.
    Symmetric,
    /// Explicit limits, `9.98 MIN / 10.05 MAX`.
    Limits,
}

/// The shape a drawing annotation states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    /// A measured distance between two points.
    #[default]
    Linear,
    /// A diameter with a leader.
    Diameter,
    /// A radius with a leader.
    Radius,
    /// A center mark at a hole's centre.
    CenterMark,
    /// A note with a leader and a knee.
    LeaderNote,
}

/// Adding an associative dimension or annotation to a drawing view (`doc.add_drawing_annotation`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddDrawingAnnotationParams {
    /// The sheet the view is stated on.
    pub sheet: String,
    /// The view the annotation is drawn on.
    pub view: String,
    /// Which shape the annotation states; absent means `linear`.
    #[serde(default)]
    pub kind: AnnotationKind,
    /// The body it measures, by the name the document gives it. This is what makes it associative.
    pub body: String,
    /// The topological edge it measures, by id; absent measures the body's whole extent.
    #[serde(default)]
    pub entity_id: Option<u64>,
    /// For a linear dimension: the axis start, in view millimetres.
    #[serde(default)]
    pub start_mm: Option<[f64; 2]>,
    /// For a linear dimension: the axis end, in view millimetres.
    #[serde(default)]
    pub end_mm: Option<[f64; 2]>,
    /// For a linear dimension: where the dimension line stands off, in view millimetres.
    #[serde(default)]
    pub offset_mm: Option<[f64; 2]>,
    /// For a diameter, radius or center mark: what it is measured from, in view millimetres.
    #[serde(default)]
    pub center_mm: Option<[f64; 2]>,
    /// For a diameter or radius: the leader's angle in radians; absent means 45 degrees.
    #[serde(default)]
    pub leader_angle: Option<f64>,
    /// For a center mark: its radius in view millimetres; absent means 3.
    #[serde(default)]
    pub radius_mm: Option<f64>,
    /// For a leader note: where the leader touches, and where it knees.
    #[serde(default)]
    pub anchor_mm: Option<[f64; 2]>,
    /// For a leader note: where the leader knees.
    #[serde(default)]
    pub knee_mm: Option<[f64; 2]>,
    /// For a leader note: what it says.
    #[serde(default)]
    pub text: Option<String>,
    /// The tolerance the value is stated with; absent means `none`.
    #[serde(default)]
    pub tolerance: ToleranceKind,
    /// A symmetric tolerance's half band, required with `tolerance: "symmetric"`.
    #[serde(default)]
    pub plus_minus: Option<f64>,
    /// Explicit limits' upper value, required with `tolerance: "limits"`.
    #[serde(default)]
    pub upper: Option<f64>,
    /// Explicit limits' lower value, required with `tolerance: "limits"`.
    #[serde(default)]
    pub lower: Option<f64>,
    /// The datum letters this annotation references, `A`..`Z`.
    #[serde(default)]
    pub datums: Vec<String>,
}

impl AddDrawingAnnotationParams {
    /// The tolerance this annotation states.
    pub fn tolerance_spec(&self) -> Result<ToleranceSpec, String> {
        match self.tolerance {
            ToleranceKind::None => Ok(ToleranceSpec::None),
            ToleranceKind::Symmetric => {
                let plus_minus = self
                    .plus_minus
                    .ok_or_else(|| "a `symmetric` tolerance states `plus_minus`".to_owned())?;
                Ok(ToleranceSpec::Symmetric { plus_minus })
            }
            ToleranceKind::Limits => match (self.upper, self.lower) {
                (Some(upper), Some(lower)) => Ok(ToleranceSpec::Limits { upper, lower }),
                _ => Err("a `limits` tolerance states `upper` and `lower`".to_owned()),
            },
        }
    }
}

/// Writing a resolved production drawing sheet out as a vector file (`doc.export_drawing_sheet`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExportDrawingSheetParams {
    /// The sheet to resolve and write.
    pub sheet: String,
    /// The file to write. Its extension decides the format: `.dxf`, `.svg` or `.pdf`.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Whether to lay the views out in a deterministic grid instead of honouring their placements.
    #[serde(default)]
    pub laid_out: Option<bool>,
}

/// The names this vocabulary states, which the registry is checked against.
///
/// Every command a design source writes as a statement is here: the vocabulary is the set of
/// sentences a source can state, and a command reachable only from a caller is not one of them.
pub const NAMES: &[&str] = &[
    CREATE_BODY,
    CREATE_PROFILE,
    BOOLEAN,
    FILLET,
    DIMENSION,
    SHELL,
    CONCATENATE_SURFACES,
    FILL_N_SIDED,
    PARTITION,
];

/// The records an assembly writes beside the five that build bodies.
///
/// They state where a definition sits, how two parts fit, and how occurrences mate, and no
/// geometry. A design source writes them from its assembly, and a click writes them from the
/// occurrence, fit, and mate rows; the verb table does not grow, because a verb is a sentence a
/// person types and an assembly is stated in the typed source.
pub const ASSEMBLY: &[&str] = &[OCCURRENCE, FIT, MATE, REMOVE_MATE, SET_MATE_VALUE, DRAG_DOF];

/// A width the panel offers when nothing is written.
pub fn default_width() -> f64 {
    20.0
}

/// A height the panel offers when nothing is written.
pub fn default_height() -> f64 {
    30.0
}

/// A depth the panel offers when nothing is written.
pub fn default_depth() -> f64 {
    5.0
}

/// A combination keeps the first body unless the record says otherwise.
pub fn default_operation() -> String {
    "difference".to_owned()
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateBodyParams {
    /// Width of the rectangle profile, along x.
    #[serde(default = "default_width")]
    #[schemars(title = "Width", range(min = 0.05, max = 200.0))]
    pub width: f64,
    /// Height of the rectangle profile, along y.
    #[serde(default = "default_height")]
    #[schemars(title = "Height", range(min = 0.05, max = 200.0))]
    pub height: f64,
    /// How far the body runs against the profile normal.
    #[serde(default = "default_depth")]
    #[schemars(title = "Below", range(min = 0.05, max = 200.0))]
    pub below: f64,
    /// How far it runs along the normal.
    #[serde(default = "default_depth")]
    #[schemars(title = "Above", range(min = 0.05, max = 200.0))]
    pub above: f64,
    #[serde(default)]
    pub name: Option<String>,
    /// The plane the profile is drawn on: `xy` (the default), `xz` or `yz`.
    #[serde(default)]
    pub plane: Option<String>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
pub struct ProfileArc {
    /// The point the arc starts at, counted from zero in the outline's own order.
    pub after: usize,
    /// A point the arc passes through, which is how a person draws an arc.
    pub through: [f64; 2],
}
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
pub struct ProfileDimension {
    /// Which segment it drives, counted from zero in the outline's own order.
    pub segment: usize,
    /// `length` for a straight segment, `radius` for a half-turn arc.
    pub kind: String,
    /// The number the segment was pulled to.
    pub value: f64,
}
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateProfileParams {
    /// The outline's points, in order, in the document's unit; the loop closes itself.
    pub points: Vec<[f64; 2]>,
    /// The segments that bulge: an arc through a third point for each one named.
    #[serde(default)]
    pub arcs: Vec<ProfileArc>,
    /// The dimensions this outline has been pulled to. They are kept so that a second
    /// dimension can see which points the first one already moves, and so `observe` can
    /// report what the outline is driven by.
    #[serde(default)]
    pub dimensions: Vec<ProfileDimension>,
    /// Holes inside it, each a loop of points written the other way round.
    #[serde(default)]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// How wide the outline is across x; zero means the width its points span.
    #[serde(default)]
    #[schemars(title = "Width", range(min = 0.0, max = 200.0))]
    pub width: f64,
    /// How tall it is across y; zero means the height its points span.
    #[serde(default)]
    #[schemars(title = "Height", range(min = 0.0, max = 200.0))]
    pub height: f64,
    /// How far the body runs against the profile normal.
    #[serde(default = "default_depth")]
    #[schemars(title = "Below", range(min = 0.05, max = 200.0))]
    pub below: f64,
    /// How far it runs along the normal.
    #[serde(default = "default_depth")]
    #[schemars(title = "Above", range(min = 0.05, max = 200.0))]
    pub above: f64,
    /// The plane the outline is drawn on: `xy` (the default), `xz` or `yz`.
    #[serde(default)]
    pub plane: Option<String>,
    /// How far the plane sits along its own normal. Zero is the plane through the origin; a
    /// recess cut into the top of a boss is a tool written `at` that face's height.
    #[serde(default)]
    #[schemars(title = "At", range(min = -500.0, max = 500.0))]
    pub at: f64,
    #[serde(default)]
    pub name: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BooleanParams {
    /// The body that is kept.
    pub a: String,
    /// The body it is combined with.
    pub b: String,
    /// `union`, `difference` or `intersection`.
    #[serde(default = "default_operation")]
    #[schemars(title = "Operation")]
    pub operation: String,
    /// Optional pre-boolean fuzzy alignment tolerance (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuzzy_tolerance: Option<f64>,
    /// Additional tool bodies for multi-body boolean (`general_fuse_many`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}
fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

fn is_one_f64(value: &f64) -> bool {
    (*value - 1.0).abs() <= f64::EPSILON
}

fn default_full_turn() -> f64 {
    std::f64::consts::TAU
}

fn default_end_scale() -> f64 {
    1.0
}

/// Behavior when a fillet radius encounters a nearby keep edge (`doc.fillet`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OverflowMode {
    /// Trim the fillet face cleanly where it meets a keep edge (`trim_at_keep_edge`).
    #[default]
    TrimAtKeepEdge,
    /// Roll the fillet smoothly over a keep edge (`roll_over_keep_edge`).
    RollOverKeepEdge,
}

/// Cross-section continuity mode for rolling-ball edge fillets (`doc.fillet`, `doc.fillet_variable`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BlendContinuityMode {
    /// Standard circular-arc cross-section (`G1` tangent-continuous to both support faces).
    #[default]
    G1,
    /// Degree-5 curvature-continuous cross-section (`G2` tangent- and curvature-continuous).
    G2,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FilletParams {
    /// The feature to fillet.
    pub id: String,
    /// Which edges, by index; absent means all vertical edges (or `seed_edge`/`edge_ids`).
    #[serde(default)]
    pub edges: Option<Vec<usize>>,
    /// Explicit topology entity IDs (`EntityId::value()`) for arbitrary edge addressing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_ids: Option<Vec<u64>>,
    /// Optional seed edge index for tangent-chain propagation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_edge: Option<usize>,
    /// Whether to expand `seed_edge` (or `edges`) along smooth tangent chains.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tangent_chain: bool,
    /// Optional tangent-chain angle tolerance in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_tolerance: Option<f64>,
    /// The fillet radius; zero removes a legacy vertical fillet or enables `chordal_width`.
    #[serde(default)]
    #[schemars(title = "Radius", range(min = 0.0, max = 100.0))]
    pub radius: f64,
    /// Optional constant chordal fillet width (`> 0.0`), mutually exclusive with positive `radius`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chordal_width: Option<f64>,
    /// Optional overflow handling mode when meeting `keep_edges` / `keep_edge_ids`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow_mode: Option<OverflowMode>,
    /// Keep edge indices on the body (`body.edges()`) used with `overflow_mode`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_edges: Option<Vec<usize>>,
    /// Keep edge topology entity IDs (`EntityId::value()`) used with `overflow_mode`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_edge_ids: Option<Vec<u64>>,
    /// Optional cross-section continuity mode (`g1` default or `g2` curvature-continuous).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuity: Option<BlendContinuityMode>,
}

impl FilletParams {
    /// Construct a legacy vertical-edge fillet parameter block with M4 fields defaulted.
    pub fn new(id: impl Into<String>, edges: Option<Vec<usize>>, radius: f64) -> Self {
        Self {
            id: id.into(),
            edges,
            radius,
            ..Default::default()
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DimensionParams {
    /// The drawn outline whose segment is dimensioned.
    pub id: String,
    /// Which segment, counted from zero in the outline's own order.
    pub segment: usize,
    /// `length` for a straight segment, `radius` for a half-turn arc; empty infers it.
    #[serde(default)]
    pub kind: String,
    /// How long the segment should be, or how far the arc should reach.
    #[schemars(title = "Dimension", range(min = 0.05, max = 500.0))]
    pub value: f64,
}

impl Default for CreateBodyParams {
    fn default() -> Self {
        Self {
            width: default_width(),
            height: default_height(),
            below: default_depth(),
            above: default_depth(),
            name: None,
            plane: None,
        }
    }
}

impl Default for BooleanParams {
    fn default() -> Self {
        Self {
            a: String::new(),
            b: String::new(),
            operation: default_operation(),
            fuzzy_tolerance: None,
            tools: Vec::new(),
        }
    }
}

/// One command a design source writes.
///
/// The variants carry the model's own parameter types, so a design source and a record cannot
/// disagree about a parameter's name, its default or the words a refusal uses.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    CreateBody(CreateBodyParams),
    CreateProfile(CreateProfileParams),
    Boolean(BooleanParams),
    Fillet(FilletParams),
    Dimension(DimensionParams),
    /// A body hollowed to a wall, with one face left open.
    Shell(ShellParams),
    /// A named construction datum plane.
    DatumPlane(DatumPlaneParams),
    /// A named construction datum axis.
    DatumAxis(DatumAxisParams),
    /// A bevelled transition replacing sharp edges between two faces.
    Chamfer(ChamferParams),
    /// A variable-radius fillet along an edge.
    FilletVariable(FilletVariableParams),
    /// Selected faces tilted about a neutral plane along a pull direction.
    Draft(DraftParams),
    /// A profile carried along a path or 3D spine curve.
    Sweep(SweepParams),
    /// A solid interpolated across two or more positioned section profiles.
    Loft(LoftParams),
    /// Selected faces offset along their outward surface normals.
    OffsetFaces(OffsetFacesParams),
    /// Selected faces rigidly translated in 3D.
    MoveFaces(MoveFacesParams),
    /// A single face's carrier surface and orientation replaced.
    ReplaceFace(ReplaceFaceParams),
    /// Selected faces deleted with boundary gap closure.
    DeleteFaces(DeleteFacesParams),
    /// Recognized manufacturing features or explicit faces removed.
    Defeature(DefeatureParams),
    /// Explicit tolerance-bounded B-Rep topology repair.
    Heal(HealParams),
    /// A profile extruded to a distance, thin wall, or target body limit.
    ExtrudeToLimit(ExtrudeToLimitParams),
    /// A constant-radius fillet tangent to two side faces while removing an intermediate face.
    FilletTritangent(FilletTritangentParams),
    /// Concatenate multiple NURBS surface patches along `u` with `G1` or `G2` continuity.
    ConcatenateSurfaces(ConcatenateSurfacesParams),
    /// Fill an N-sided boundary loop with `G1` NURBS Coons/Gregory patches.
    FillNSided(FillNSidedParams),
    /// Decompose mixed bodies into disjoint cellular regions and selectively retain cells.
    Partition(PartitionParams),
}

impl Command {
    /// The record name this command writes.
    pub fn name(&self) -> &'static str {
        match self {
            Command::CreateBody(_) => CREATE_BODY,
            Command::CreateProfile(_) => CREATE_PROFILE,
            Command::Boolean(_) => BOOLEAN,
            Command::Fillet(_) => FILLET,
            Command::Dimension(_) => DIMENSION,
            Command::Shell(_) => SHELL,
            Command::DatumPlane(_) => DATUM_PLANE,
            Command::DatumAxis(_) => DATUM_AXIS,
            Command::Chamfer(_) => CHAMFER,
            Command::FilletVariable(_) => FILLET_VARIABLE,
            Command::Draft(_) => DRAFT,
            Command::Sweep(_) => SWEEP,
            Command::Loft(_) => LOFT,
            Command::OffsetFaces(_) => OFFSET_FACES,
            Command::MoveFaces(_) => MOVE_FACES,
            Command::ReplaceFace(_) => REPLACE_FACE,
            Command::DeleteFaces(_) => DELETE_FACES,
            Command::Defeature(_) => DEFEATURE,
            Command::Heal(_) => HEAL,
            Command::ExtrudeToLimit(_) => EXTRUDE_TO_LIMIT,
            Command::FilletTritangent(_) => FILLET_TRITANGENT,
            Command::ConcatenateSurfaces(_) => CONCATENATE_SURFACES,
            Command::FillNSided(_) => FILL_N_SIDED,
            Command::Partition(_) => PARTITION,
        }
    }

    /// The entity this command edits, when it edits one instead of creating one.
    pub fn target(&self) -> Option<String> {
        match self {
            Command::Fillet(params) => Some(params.id.clone()),
            Command::Dimension(params) => Some(params.id.clone()),
            Command::Chamfer(params) => Some(params.id.clone()),
            Command::FilletVariable(params) => Some(params.id.clone()),
            Command::Draft(params) => Some(params.id.clone()),
            Command::OffsetFaces(params) => Some(params.id.clone()),
            Command::MoveFaces(params) => Some(params.id.clone()),
            Command::ReplaceFace(params) => Some(params.id.clone()),
            Command::DeleteFaces(params) => Some(params.id.clone()),
            Command::Defeature(params) => Some(params.id.clone()),
            Command::Heal(params) => Some(params.id.clone()),
            Command::FilletTritangent(params) => Some(params.id.clone()),
            _ => None,
        }
    }

    /// The parameters, as the record carries them.
    pub fn params(&self) -> serde_json::Value {
        match self {
            Command::CreateBody(params) => serde_json::to_value(params),
            Command::CreateProfile(params) => serde_json::to_value(params),
            Command::Boolean(params) => serde_json::to_value(params),
            Command::Fillet(params) => serde_json::to_value(params),
            Command::Dimension(params) => serde_json::to_value(params),
            Command::Shell(params) => serde_json::to_value(params),
            Command::DatumPlane(params) => serde_json::to_value(params),
            Command::DatumAxis(params) => serde_json::to_value(params),
            Command::Chamfer(params) => serde_json::to_value(params),
            Command::FilletVariable(params) => serde_json::to_value(params),
            Command::Draft(params) => serde_json::to_value(params),
            Command::Sweep(params) => serde_json::to_value(params),
            Command::Loft(params) => serde_json::to_value(params),
            Command::OffsetFaces(params) => serde_json::to_value(params),
            Command::MoveFaces(params) => serde_json::to_value(params),
            Command::ReplaceFace(params) => serde_json::to_value(params),
            Command::DeleteFaces(params) => serde_json::to_value(params),
            Command::Defeature(params) => serde_json::to_value(params),
            Command::Heal(params) => serde_json::to_value(params),
            Command::ExtrudeToLimit(params) => serde_json::to_value(params),
            Command::FilletTritangent(params) => serde_json::to_value(params),
            Command::ConcatenateSurfaces(params) => serde_json::to_value(params),
            Command::FillNSided(params) => serde_json::to_value(params),
            Command::Partition(params) => serde_json::to_value(params),
        }
        .expect("a parameter set serialises")
    }
}

/// Check a command's parameters, in the words the window and a design source both quote.
///
/// The ranges are the ones the panel offers; a source that writes a value outside them is
/// refused here rather than by whichever producer happens to validate first.
pub fn validate(command: &Command) -> Result<(), String> {
    fn length(what: &str, value: f64, low: f64, high: f64) -> Result<(), String> {
        if value.is_finite() && (low..=high).contains(&value) {
            Ok(())
        } else {
            Err(format!(
                "`{what}` is {value}; a length is between {low} and {high}"
            ))
        }
    }
    match command {
        Command::CreateBody(params) => {
            plane(params.plane.as_deref())?;
            length("width", params.width, 0.05, 200.0)?;
            length("height", params.height, 0.05, 200.0)?;
            length("below", params.below, 0.05, 200.0)?;
            length("above", params.above, 0.05, 200.0)
        }
        Command::CreateProfile(params) => {
            plane(params.plane.as_deref())?;
            length("width", params.width, 0.0, 200.0)?;
            length("height", params.height, 0.0, 200.0)?;
            length("below", params.below, 0.05, 200.0)?;
            length("above", params.above, 0.05, 200.0)?;
            // Where the plane sits is a signed height: a tool for a recess is above the origin.
            length("at", params.at, -500.0, 500.0)
        }
        Command::Boolean(params) => {
            if params.a == params.b {
                return Err("a body cannot be combined with itself".to_owned());
            }
            if let Some(ft) = params.fuzzy_tolerance
                && (!ft.is_finite() || ft <= 0.0)
            {
                return Err(format!(
                    "`fuzzy_tolerance` is {ft}; fuzzy tolerance must be finite and positive"
                ));
            }
            for tool in &params.tools {
                if tool.trim().is_empty() {
                    return Err("boolean `tools` cannot contain an empty body name".to_owned());
                }
                if tool == &params.a {
                    return Err("a body cannot be combined with itself".to_owned());
                }
            }
            boolean_word(&params.operation).map(|_| ())
        }
        Command::Fillet(params) => {
            length("radius", params.radius, 0.0, 100.0)?;
            if params.id.trim().is_empty() {
                return Err("a fillet names the body it rounds, and this one names none".to_owned());
            }
            if let Some(chordal_width) = params.chordal_width {
                if !chordal_width.is_finite() || chordal_width <= 0.0 || chordal_width > 200.0 {
                    return Err(format!(
                        "`chordal_width` is {chordal_width}; chordal width must be finite and in (0, 200]"
                    ));
                }
                if params.radius > 0.0 {
                    return Err(
                        "fillet cannot combine positive `radius` with `chordal_width`".to_owned(),
                    );
                }
                if params.overflow_mode.is_some()
                    || params.keep_edges.is_some()
                    || params.keep_edge_ids.is_some()
                {
                    return Err(
                        "fillet cannot combine `chordal_width` with `overflow_mode`".to_owned()
                    );
                }
            }
            if params.overflow_mode.is_some() {
                if params.radius <= 0.0 {
                    return Err("overflow fillet requires a positive `radius`".to_owned());
                }
                let has_keep = params.keep_edges.as_ref().is_some_and(|v| !v.is_empty())
                    || params.keep_edge_ids.as_ref().is_some_and(|v| !v.is_empty());
                if !has_keep {
                    return Err(
                        "overflow fillet requires at least one edge in `keep_edges` or `keep_edge_ids`"
                            .to_owned(),
                    );
                }
            } else if params.keep_edges.is_some() || params.keep_edge_ids.is_some() {
                return Err(
                    "`keep_edges` / `keep_edge_ids` requires `overflow_mode` (`trim_at_keep_edge` or `roll_over_keep_edge`)"
                        .to_owned(),
                );
            }
            if params.continuity == Some(BlendContinuityMode::G2) {
                if params.chordal_width.is_some() {
                    return Err(
                        "fillet cannot combine `continuity: \"g2\"` with `chordal_width`"
                            .to_owned(),
                    );
                }
                if params.overflow_mode.is_some() {
                    return Err(
                        "fillet cannot combine `continuity: \"g2\"` with `overflow_mode`"
                            .to_owned(),
                    );
                }
                if params.radius <= 0.0 {
                    return Err("G2 fillet requires a positive `radius`".to_owned());
                }
            }
            if (params.seed_edge.is_some() || params.tangent_chain || params.edge_ids.is_some())
                && params.chordal_width.is_none()
                && params.radius <= 0.0
            {
                return Err("general edge fillet requires a positive `radius`".to_owned());
            }
            validate_edge_selectors(
                "fillet",
                params.edges.as_deref(),
                params.edge_ids.as_deref(),
                params.seed_edge,
                params.chordal_width.is_some() || params.overflow_mode.is_some(),
            )?;
            validate_angle_tolerance(params.angle_tolerance)
        }
        Command::Dimension(params) => {
            dimension_kind(&params.kind)?;
            length("value", params.value, 0.05, 500.0)
        }
        Command::Shell(params) => {
            if params.id.trim().is_empty() {
                return Err("a shell names the body it hollows, and this one names none".to_owned());
            }
            length("wall", params.wall, 0.05, 50.0)?;
            open_face(params.open.as_deref()).map(|_| ())
        }
        Command::DatumPlane(params) => validate_datum_plane(params),
        Command::DatumAxis(params) => validate_datum_axis(params),
        Command::Chamfer(params) => validate_chamfer(params),
        Command::FilletVariable(params) => validate_fillet_variable(params),
        Command::Draft(params) => validate_draft(params),
        Command::Sweep(params) => validate_sweep(params),
        Command::Loft(params) => validate_loft(params),
        Command::OffsetFaces(params) => validate_offset_faces(params),
        Command::MoveFaces(params) => validate_move_faces(params),
        Command::ReplaceFace(params) => validate_replace_face(params),
        Command::DeleteFaces(params) => validate_delete_faces(params),
        Command::Defeature(params) => validate_defeature(params),
        Command::Heal(params) => validate_heal(params),
        Command::ExtrudeToLimit(params) => validate_extrude_to_limit(params),
        Command::FilletTritangent(params) => validate_fillet_tritangent(params),
        Command::ConcatenateSurfaces(params) => validate_concatenate_surfaces(params),
        Command::FillNSided(params) => validate_fill_n_sided(params),
        Command::Partition(params) => validate_partition(params),
    }
}

/// How many of a definition are placed, when the record says nothing.
pub fn one() -> i64 {
    1
}

/// The tolerance a fit compares with when it states none.
pub fn default_fit_tolerance() -> f64 {
    0.05
}

/// A body hollowed to a wall, with one of its faces left open.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ShellParams {
    /// The body to hollow.
    pub id: String,
    /// How thick the wall is.
    #[serde(default = "default_wall")]
    #[schemars(title = "Wall", range(min = 0.05, max = 50.0))]
    pub wall: f64,
    /// Which face is left open: `top`, `bottom`, or `none` for a closed hollow.
    #[serde(default)]
    pub open: Option<String>,
}

/// A wall the panel offers when nothing is written.
pub fn default_wall() -> f64 {
    2.0
}

/// The faces a shell may leave open.
pub const OPEN_FACES: &[&str] = &["top", "bottom", "none"];

/// The face a shell leaves open, or the sentence that refuses a word it does not know.
pub fn open_face(word: Option<&str>) -> Result<&'static str, String> {
    match word.unwrap_or("top") {
        "top" => Ok("top"),
        "bottom" => Ok("bottom"),
        "none" => Ok("none"),
        other => Err(format!(
            "`{other}` is not a face to leave open; write top, bottom or none"
        )),
    }
}

/// A definition placed in the document.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OccurrenceParams {
    /// The definition this instance shows.
    pub definition: String,
    /// Where the instance sits, along x.
    #[serde(default)]
    pub x: f64,
    /// Where the instance sits, along y.
    #[serde(default)]
    pub y: f64,
    /// Where the instance sits, along z.
    #[serde(default)]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    pub roll: f64,
    /// How many of the definition are here: one or more.
    #[serde(default = "one")]
    pub quantity: i64,
    /// The unit the placement numbers are in, when it is not the document's.
    #[serde(default)]
    pub unit: Option<String>,
}

/// A fit declared between two parts.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FitParams {
    /// One of the two parts.
    pub a: String,
    /// The other part.
    pub b: String,
    /// The gap the fit must land in, in the document's unit.
    #[schemars(title = "Declared gap", range(min = 0.0, max = 200.0))]
    pub declared: f64,
    /// The tolerance the comparison uses.
    #[serde(default = "default_fit_tolerance")]
    #[schemars(title = "Tolerance", range(min = 0.001, max = 10.0))]
    pub tolerance: f64,
}

/// A parametric mate connecting two occurrence topology anchors.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MateParams {
    /// Unique mate identifier.
    pub id: String,
    /// Anchor on the parent occurrence.
    pub parent: TopologyAnchor,
    /// Anchor on the child occurrence.
    pub child: TopologyAnchor,
    /// Constraint kind and parameters.
    pub kind: MateKind,
}

impl MateParams {
    /// Convert these parameters into an [`AssemblyMate`] contract.
    pub fn to_mate(&self) -> AssemblyMate {
        AssemblyMate {
            id: self.id.clone(),
            parent: self.parent.clone(),
            child: self.child.clone(),
            kind: self.kind.clone(),
        }
    }
}

/// Removal of a declared assembly mate by identity.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RemoveMateParams {
    /// Identity of the mate to remove.
    pub id: String,
}

/// Scalar update on an existing assembly mate (`distance`, `angle`, `revolute`, or `slider`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetMateValueParams {
    /// Identity of the mate to update.
    pub id: String,
    /// Updated scalar value (distance, angle in degrees, or slider offset).
    pub value: f64,
}

/// Interactive or committed drag of an assembly degree of freedom (`doc.drag_dof`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DragDofParams {
    /// Target occurrence or mate identity.
    pub target: String,
    /// Optional world-space displacement delta `[dx, dy, dz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<[f64; 3]>,
    /// Optional scalar DOF value (angle in degrees or translation offset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// Optional joint or drag axis direction `[ax, ay, az]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f64; 3]>,
    /// Whether to commit the solved pose to the document program as an undoable step.
    #[serde(default, skip_serializing_if = "is_false")]
    pub commit: bool,
}

impl DragDofParams {
    /// Validate that the drag request names a target, carries a finite movement spec, and has finite vectors.
    pub fn validate(&self) -> Result<(), String> {
        if self.target.trim().is_empty() {
            return Err("drag_dof names no target occurrence or mate identity".to_owned());
        }
        if self.delta.is_none() && self.value.is_none() {
            return Err("drag_dof requires at least one of `delta` or `value`".to_owned());
        }
        if let Some(delta) = self.delta {
            validate_finite_vec3("drag_dof delta", delta)?;
        }
        if let Some(value) = self.value
            && !value.is_finite()
        {
            return Err("drag_dof `value` must be finite".to_owned());
        }
        if let Some(axis) = self.axis {
            validate_nonzero_vec3("drag_dof axis", axis)?;
        }
        Ok(())
    }
}

/// Import an external `.cadio` or STEP sub-assembly as a reusable definition and placed occurrence (`doc.import_subassembly`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ImportSubassemblyParams {
    /// Path to the external `.cadio` or `.step`/`.stp` sub-assembly file.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Optional definition / sub-assembly name override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where the placed sub-assembly sits, along x.
    #[serde(default)]
    pub x: f64,
    /// Where the placed sub-assembly sits, along y.
    #[serde(default)]
    pub y: f64,
    /// Where the placed sub-assembly sits, along z.
    #[serde(default)]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    pub roll: f64,
}

impl ImportSubassemblyParams {
    /// Convert placement fields into an [`crate::OccurrencePlacement`].
    pub fn placement(&self) -> crate::OccurrencePlacement {
        crate::OccurrencePlacement {
            x: self.x,
            y: self.y,
            z: self.z,
            spin: self.spin,
            tilt: self.tilt,
            roll: self.roll,
        }
    }

    /// Validate that the path is non-empty, optional name is non-empty, and placement floats are finite.
    pub fn validate(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("import_subassembly requires a non-empty `path`".to_owned());
        }
        validate_optional_name("import_subassembly", self.name.as_deref())?;
        for (what, value) in [
            ("x", self.x),
            ("y", self.y),
            ("z", self.z),
            ("spin", self.spin),
            ("tilt", self.tilt),
            ("roll", self.roll),
        ] {
            if !value.is_finite() {
                return Err(format!(
                    "`{what}` is not a finite number: a placement is a finite position and turn"
                ));
            }
        }
        Ok(())
    }
}

/// A read-only link to an external `.cadio` or STEP component, plus an optional first occurrence.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LinkComponentParams {
    /// The file, written relative to the document that declares the link: `parts/pin.step`.
    ///
    /// Deliberately not a filesystem-path schema field. A link is a document-relative reference
    /// rather than a file the caller picks: it is refused when absolute and enforced to land inside
    /// the project, and the channel's folder allow-list governs files a caller names, not files a
    /// document points at.
    pub path: String,
    /// The definition identity this link creates. Absent means the file's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The named configuration of the linked document to read, when it reads one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<String>,
    /// Whether to place one occurrence of the linked definition as well.
    #[serde(default)]
    pub place: bool,
    /// Where that occurrence sits, along x.
    #[serde(default)]
    pub x: f64,
    /// Where that occurrence sits, along y.
    #[serde(default)]
    pub y: f64,
    /// Where that occurrence sits, along z.
    #[serde(default)]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    pub roll: f64,
    /// How many of the linked definition are placed: one or more.
    #[serde(default = "one")]
    pub quantity: i64,
}

impl LinkComponentParams {
    /// The occurrence placement this link states, when it places one.
    pub fn placement(&self) -> crate::OccurrencePlacement {
        crate::OccurrencePlacement {
            x: self.x,
            y: self.y,
            z: self.z,
            spin: self.spin,
            tilt: self.tilt,
            roll: self.roll,
        }
    }

    /// Validate the path, the optional identities, the placement and the quantity.
    pub fn validate(&self) -> Result<(), String> {
        let path = &self.path;
        if path.trim().is_empty() {
            return Err("link_component requires a non-empty `path`".to_owned());
        }
        // A link is a document-relative reference: an absolute path describes one machine's disk,
        // and a document has to survive being moved, so it is refused rather than shortened.
        let declared = crate::SourcePath::parse(path.clone()).map_err(|error| error.to_string())?;
        let link =
            crate::ExternalLink::new(declared).with_configuration(self.configuration.as_deref());
        link.file_kind().map_err(|error| error.to_string())?;
        link.validate().map_err(|error| error.to_string())?;
        if let Some(definition) = &self.definition {
            if definition.trim().is_empty() {
                return Err("link_component `definition` is present and names nothing".to_owned());
            }
            if !is_valid_definition_identity(definition) {
                return Err(format!(
                    "`{definition}` is not a definition identity: a definition is letters, digits, \
                     `-`, `_` and `.`"
                ));
            }
        }
        if !(1..=9999).contains(&self.quantity) {
            return Err(crate::OccurrenceError::BadQuantity {
                quantity: self.quantity,
            }
            .to_string());
        }
        for (what, value) in [
            ("x", self.x),
            ("y", self.y),
            ("z", self.z),
            ("spin", self.spin),
            ("tilt", self.tilt),
            ("roll", self.roll),
        ] {
            if !value.is_finite() {
                return Err(format!(
                    "`{what}` is not a finite number: a placement is a finite position and turn"
                ));
            }
        }
        Ok(())
    }
}

fn is_valid_definition_identity(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// Reload every external link whose file changed (`doc.reload_links`), and report what happened.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReloadLinksParams {
    /// Optional single link definition to reload; absent reloads every link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

impl ReloadLinksParams {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(definition) = &self.definition
            && definition.trim().is_empty()
        {
            return Err("reload_links `definition` is present and names nothing".to_owned());
        }
        Ok(())
    }
}

/// Full-circle sweep in degrees when `angle_degrees` is omitted in a circular pattern.
pub fn default_pattern_angle() -> f64 {
    360.0
}

/// A body mirrored across a named or explicit plane.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MirrorParams {
    /// Identity of the body feature to mirror.
    pub id: String,
    /// Optional name for the mirrored feature.
    #[serde(default)]
    pub name: Option<String>,
    /// Named plane (`xy`, `xz`, or `yz`), used when `origin`/`normal` are omitted.
    #[serde(default)]
    pub plane: Option<String>,
    /// Optional point on the mirror plane, in the document's unit (or `unit` when given).
    #[serde(default)]
    pub origin: Option<[f64; 3]>,
    /// Optional normal vector of the mirror plane.
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// The unit `origin` is in, when it is not the document's.
    #[serde(default)]
    pub unit: Option<String>,
}

/// A linear pattern of occurrences of a definition along a direction.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatternLinearParams {
    /// The definition this pattern places.
    pub definition: String,
    /// Direction vector along which instances step.
    pub direction: [f64; 3],
    /// Number of instances to place along the direction.
    pub count: i64,
    /// Distance between consecutive instances.
    pub spacing: f64,
    /// Optional starting offset `[x, y, z]`.
    #[serde(default)]
    pub offset: Option<[f64; 3]>,
    /// The unit `spacing` and `offset` are in, when it is not the document's.
    #[serde(default)]
    pub unit: Option<String>,
}

/// A circular pattern of occurrences of a definition around an axis.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatternCircularParams {
    /// The definition this pattern places.
    pub definition: String,
    /// Point on the rotation axis.
    pub origin: [f64; 3],
    /// Direction vector of the rotation axis.
    pub axis: [f64; 3],
    /// Number of instances to place around the axis.
    pub count: i64,
    /// Total angular sweep in degrees (defaults to `360.0`).
    #[serde(default = "default_pattern_angle")]
    pub angle_degrees: f64,
    /// The unit `origin` is in, when it is not the document's.
    #[serde(default)]
    pub unit: Option<String>,
}

/// Creation or update of a named parameter configuration.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetConfigurationParams {
    /// Name of the configuration.
    pub name: String,
    /// Parameter overrides associated with this configuration.
    #[serde(default)]
    pub parameters: BTreeMap<String, f64>,
    /// Optional human-readable description.
    #[serde(default)]
    pub description: Option<String>,
}

/// Removal of a named parameter configuration.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RemoveConfigurationParams {
    /// Name of the configuration to remove.
    pub name: String,
}

/// Activation of a named parameter configuration.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActivateConfigurationParams {
    /// Name of the configuration to activate.
    pub name: String,
}

/// Explicit plane geometry for command parameters.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExplicitPlane {
    /// Point on the plane `[x, y, z]`.
    pub origin: [f64; 3],
    /// Non-zero normal vector `[nx, ny, nz]`.
    pub normal: [f64; 3],
    /// Optional in-plane x-axis `[xx, xy, xz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
}

/// Reference to a plane: either a named plane (`xy`, `xz`, `yz`, or a datum plane name)
/// or an explicit plane frame.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum PlaneRef {
    /// Named plane (`xy`, `xz`, `yz`, or a construction datum plane name).
    Named(String),
    /// Explicit plane geometry.
    Explicit(ExplicitPlane),
}

/// Reference to a 3D direction: either a named axis (`x`, `y`, `z`, or a datum name)
/// or an explicit `[dx, dy, dz]` vector.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum DirectionRef {
    /// Named axis (`x`, `y`, `z`, or a construction datum axis/plane name).
    Named(String),
    /// Explicit 3D direction vector `[dx, dy, dz]`.
    Vector([f64; 3]),
}

/// A named construction datum plane (`doc.create_datum_plane`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DatumPlaneParams {
    /// Optional name for referencing this datum plane in downstream commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Reference plane (`xy`, `xz`, `yz`, or an existing datum plane name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<String>,
    /// Signed offset along the reference plane's normal.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Offset", range(min = -500.0, max = 500.0))]
    pub offset: f64,
    /// Optional explicit origin `[x, y, z]`, in the document's unit (or `unit` when given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 3]>,
    /// Optional explicit normal vector `[nx, ny, nz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Optional explicit in-plane x-axis `[xx, xy, xz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
    /// The unit `offset` and `origin` are in, when it is not the document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A named construction datum axis (`doc.create_datum_axis`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DatumAxisParams {
    /// Optional name for referencing this datum axis in downstream commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional named axis (`x`, `y`, `z`, or a datum plane name using its normal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    /// Optional point on the axis `[x, y, z]`, in the document's unit (or `unit` when given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 3]>,
    /// Optional direction vector `[dx, dy, dz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<[f64; 3]>,
    /// The unit `origin` is in, when it is not the document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A bevelled transition replacing sharp edges between two faces (`doc.chamfer`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChamferParams {
    /// The feature to chamfer.
    pub id: String,
    /// Target edge indices on the body (`body.edges()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<Vec<usize>>,
    /// Explicit topology entity IDs (`EntityId::value()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_ids: Option<Vec<u64>>,
    /// Optional seed edge index for tangent-chain propagation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_edge: Option<usize>,
    /// Whether to expand `seed_edge` (or `edges`) along smooth tangent chains.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tangent_chain: bool,
    /// Optional tangent-chain angle tolerance in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_tolerance: Option<f64>,
    /// Setback distance along adjacent faces (symmetric) or along `face_a` (with `angle`).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Distance", range(min = 0.0, max = 100.0))]
    pub distance: f64,
    /// First asymmetric setback distance along `face_a` (`> 0.0`, paired with `distance_b`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_a: Option<f64>,
    /// Second asymmetric setback distance along the adjacent face (`> 0.0`, paired with `distance_a`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_b: Option<f64>,
    /// Bevel angle in degrees (`0 < angle < 180`), paired with `distance` along `face_a`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    /// Reference adjacent face entity ID or 0-based face index for asymmetric or distance-angle chamfer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_a: Option<u64>,
}

/// Radius variation law along an edge (`doc.fillet_variable`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FilletRadiusLaw {
    /// Linearly varying radius from `r0` at start (`s = 0`) to `r1` at end (`s = 1`).
    Linear { r0: f64, r1: f64 },
    /// Smooth cubic Hermite (`3s^2 - 2s^3`) transition from `r0` at start (`s = 0`) to `r1` at end (`s = 1`).
    Smooth { r0: f64, r1: f64 },
    /// Piecewise-linear table of `(s, r)` samples along normalized edge parameter `s in [0, 1]`.
    Table { samples: Vec<(f64, f64)> },
}

/// A rounded transition along an edge whose radius varies from start to end (`doc.fillet_variable`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FilletVariableParams {
    /// The feature to fillet.
    pub id: String,
    /// Target edge index on the body (`body.edges()`), when addressed by index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<usize>,
    /// Target topology entity ID (`EntityId::value()`), when addressed by persistent ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_id: Option<u64>,
    /// Target edge indices on the body (`body.edges()`), for multi-edge / chain / corner variable fillets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<Vec<usize>>,
    /// Target topology entity IDs (`EntityId::value()`), for multi-edge variable fillets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_ids: Option<Vec<u64>>,
    /// Fillet radius at the start of the edge (`> 0.0`).
    #[serde(default)]
    #[schemars(title = "Start radius", range(min = 0.05, max = 100.0))]
    pub r0: f64,
    /// Fillet radius at the end of the edge (`> 0.0`).
    #[serde(default)]
    #[schemars(title = "End radius", range(min = 0.05, max = 100.0))]
    pub r1: f64,
    /// Optional explicit radius law (`linear`, `smooth`, or `table`); overrides `r0`/`r1` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub law: Option<FilletRadiusLaw>,
    /// Optional constant chordal width (`> 0.0`), driving chordal rolling-ball blending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chordal_width: Option<f64>,
    /// Optional cross-section continuity mode (`g1` default or `g2` curvature-continuous).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuity: Option<BlendContinuityMode>,
}

/// Selected faces tilted about a neutral plane along a pull direction (`doc.draft`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DraftParams {
    /// The feature whose faces are drafted.
    pub id: String,
    /// Face indices on the body (`body.faces()`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<usize>,
    /// Optional explicit topology entity IDs (`EntityId::value()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_ids: Option<Vec<u64>>,
    /// Neutral plane where drafted faces stay stationary.
    pub neutral_plane: PlaneRef,
    /// Pull direction along which faces taper.
    pub pull_direction: DirectionRef,
    /// Draft angle in degrees (`0.0 < |angle_degrees| < 90.0`).
    #[schemars(title = "Angle (deg)", range(min = -89.0, max = 89.0))]
    pub angle_degrees: f64,
    /// Optional unit for explicit `neutral_plane.origin` coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A 3D curve definition carried in `doc.sweep` parameters.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SweepCurve {
    /// Straight line segment from `start` to `end`.
    Line { start: [f64; 3], end: [f64; 3] },
    /// Circular arc (or full circle when `span` = ±2π).
    Circle {
        centre: [f64; 3],
        normal: [f64; 3],
        radius: f64,
        #[serde(default)]
        start: f64,
        #[serde(default = "default_full_turn")]
        span: f64,
    },
    /// Elliptical arc (or full ellipse when `span` = ±2π).
    Ellipse {
        centre: [f64; 3],
        normal: [f64; 3],
        x_axis: [f64; 3],
        major: f64,
        minor: f64,
        #[serde(default)]
        start: f64,
        #[serde(default = "default_full_turn")]
        span: f64,
    },
    /// Rational B-spline 3D curve.
    Nurbs {
        degree: usize,
        control: Vec<[f64; 3]>,
        weights: Vec<f64>,
        knots: Vec<f64>,
    },
}

impl SweepCurve {
    /// Validate and convert this command curve specification into a [`CurveDef`].
    pub fn to_curve_def(&self) -> Result<CurveDef, String> {
        match self {
            SweepCurve::Line { start, end } => {
                validate_finite_vec3("sweep line start", *start)?;
                validate_finite_vec3("sweep line end", *end)?;
                let p0 = Point3::new(start[0], start[1], start[2]);
                let p1 = Point3::new(end[0], end[1], end[2]);
                if p0.distance(p1) <= 0.0 {
                    return Err("sweep line start and end points must not coincide".to_owned());
                }
                Ok(CurveDef::line(p0, p1))
            }
            SweepCurve::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                validate_finite_vec3("sweep circle centre", *centre)?;
                let normal_vec = validate_nonzero_vec3("sweep circle normal", *normal)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "`radius` is {radius}; sweep circle radius must be finite and positive"
                    ));
                }
                if !start.is_finite() || !span.is_finite() || *span == 0.0 {
                    return Err(
                        "sweep circle `start` and `span` must be finite and `span` must be non-zero"
                            .to_owned(),
                    );
                }
                Ok(CurveDef::arc(
                    Point3::new(centre[0], centre[1], centre[2]),
                    normal_vec,
                    *radius,
                    *start,
                    *span,
                ))
            }
            SweepCurve::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => {
                validate_finite_vec3("sweep ellipse centre", *centre)?;
                let normal_vec = validate_nonzero_vec3("sweep ellipse normal", *normal)?;
                let x_vec = validate_nonzero_vec3("sweep ellipse x_axis", *x_axis)?;
                let projected = (x_vec - normal_vec * x_vec.dot(normal_vec))
                    .normalized()
                    .ok_or_else(|| {
                        "sweep ellipse `x_axis` must not be parallel to `normal`".to_owned()
                    })?;
                if !major.is_finite() || *major <= 0.0 || !minor.is_finite() || *minor <= 0.0 {
                    return Err(
                        "sweep ellipse `major` and `minor` radii must be finite and positive"
                            .to_owned(),
                    );
                }
                if !start.is_finite() || !span.is_finite() || *span == 0.0 {
                    return Err(
                        "sweep ellipse `start` and `span` must be finite and `span` must be non-zero"
                            .to_owned(),
                    );
                }
                Ok(CurveDef::Ellipse {
                    centre: Point3::new(centre[0], centre[1], centre[2]),
                    normal: normal_vec,
                    x_axis: projected,
                    major: *major,
                    minor: *minor,
                    start: *start,
                    span: *span,
                })
            }
            SweepCurve::Nurbs {
                degree,
                control,
                weights,
                knots,
            } => {
                let curve = NurbsCurve {
                    degree: *degree,
                    control: control
                        .iter()
                        .map(|[x, y, z]| Point3::new(*x, *y, *z))
                        .collect(),
                    weights: weights.clone(),
                    knots: knots.clone(),
                };
                curve.validate().map_err(|error| error.to_string())?;
                Ok(CurveDef::Nurbs(curve))
            }
        }
    }

    /// Convert a [`CurveDef`] into its command-schema representation.
    pub fn from_curve_def(curve: &CurveDef) -> Result<Self, String> {
        match curve {
            CurveDef::Line {
                origin,
                direction,
                length,
            } => {
                let end = Point3::new(
                    origin.x + direction.x * length,
                    origin.y + direction.y * length,
                    origin.z + direction.z * length,
                );
                Ok(SweepCurve::Line {
                    start: [origin.x, origin.y, origin.z],
                    end: [end.x, end.y, end.z],
                })
            }
            CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => Ok(SweepCurve::Circle {
                centre: [centre.x, centre.y, centre.z],
                normal: [normal.x, normal.y, normal.z],
                radius: *radius,
                start: *start,
                span: *span,
            }),
            CurveDef::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => Ok(SweepCurve::Ellipse {
                centre: [centre.x, centre.y, centre.z],
                normal: [normal.x, normal.y, normal.z],
                x_axis: [x_axis.x, x_axis.y, x_axis.z],
                major: *major,
                minor: *minor,
                start: *start,
                span: *span,
            }),
            CurveDef::Nurbs(nurbs) => Ok(SweepCurve::Nurbs {
                degree: nurbs.degree,
                control: nurbs.control.iter().map(|p| [p.x, p.y, p.z]).collect(),
                weights: nurbs.weights.clone(),
                knots: nurbs.knots.clone(),
            }),
            CurveDef::CylinderSeam { .. } => {
                Err("cylinder seam curves cannot be used directly as a sweep spine".to_owned())
            }
        }
    }
}

/// Legacy or 3D polyline / curve path for `doc.sweep`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum SweepPath {
    /// Legacy 2D space-separated `"x,y x,y ..."` polyline string.
    Text(String),
    /// 3D polyline waypoints `[[x, y, z], ...]`.
    Points(Vec<[f64; 3]>),
    /// Analytic or NURBS 3D spine curve.
    Curve(Box<SweepCurve>),
}

/// Embedded profile recipe carried in legacy persisted `doc.sweep` records.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SweepSourceRecipe {
    /// Command name that generated the profile (`doc.create_profile`, etc.).
    pub command: String,
    /// Parameters for the profile command.
    pub params: serde_json::Value,
}

/// A profile carried along a path or 3D spine curve (`doc.sweep`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SweepParams {
    /// Feature ID whose profile is swept (legacy / CLI form).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Feature ID of the profile to sweep (general M4 curve sweep).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Embedded profile recipe carried in legacy persisted sweep records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SweepSourceRecipe>,
    /// Legacy 2D polyline string (`"0,0 10,0"`), 3D waypoint list, or spine curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<SweepPath>,
    /// Explicit 3D spine curve (`SweepCurve`), when `path` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spine: Option<Box<SweepCurve>>,
    /// Optional plane or datum plane name for interpreting 2D paths or profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<PlaneRef>,
    /// Total twist along the spine, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist_degrees: Option<f64>,
    /// Total twist along the spine, in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist_radians: Option<f64>,
    /// Scale factor at the end of the spine (`1.0` keeps constant size; must be `> 0.0`).
    #[serde(default = "default_end_scale", skip_serializing_if = "is_one_f64")]
    #[schemars(title = "End scale", range(min = 0.01, max = 100.0))]
    pub end_scale: f64,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional unit for explicit 3D coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

impl Default for SweepParams {
    fn default() -> Self {
        Self {
            on: None,
            profile: None,
            source: None,
            path: None,
            spine: None,
            plane: None,
            twist_degrees: None,
            twist_radians: None,
            end_scale: default_end_scale(),
            name: None,
            unit: None,
        }
    }
}

/// One positioned section of a loft (`doc.loft`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LoftSectionSpec {
    /// Existing profile/sketch feature ID to use as this section's profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Inline 2D closed loop points `[x, y]` in the section plane's coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 2]>>,
    /// Inline circular arcs along the profile loop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<ProfileArc>,
    /// Inline interior hole loops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Plane reference (`xy`, `xz`, `yz`, a datum plane name, or explicit `{ origin, normal }`).
    /// Defaults to `"xy"` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<PlaneRef>,
    /// Signed offset along the section plane's normal (`0.0` by default).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "At", range(min = -500.0, max = 500.0))]
    pub at: f64,
    /// Optional unit for explicit `plane.origin` and `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A solid interpolated across two or more positioned section profiles (`doc.loft`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LoftParams {
    /// Ordered list of at least two sections to interpolate across.
    pub sections: Vec<LoftSectionSpec>,
    /// Optional tangent direction at the start section (`LoftOptions::start_tangent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_tangent: Option<DirectionRef>,
    /// Optional tangent direction at the end section (`LoftOptions::end_tangent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_tangent: Option<DirectionRef>,
    /// Tangent scale factor at the start section (`1.0` by default; must be `> 0.0`).
    #[serde(default = "default_end_scale", skip_serializing_if = "is_one_f64")]
    pub start_magnitude: f64,
    /// Tangent scale factor at the end section (`1.0` by default; must be `> 0.0`).
    #[serde(default = "default_end_scale", skip_serializing_if = "is_one_f64")]
    pub end_magnitude: f64,
    /// Optional 3D guide curves constraining lateral shape (`sweep_with_guides`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<SweepCurve>,
    /// Optional name for the resulting lofted body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for LoftParams {
    fn default() -> Self {
        Self {
            sections: Vec::new(),
            start_tangent: None,
            end_tangent: None,
            start_magnitude: default_end_scale(),
            end_magnitude: default_end_scale(),
            guides: Vec::new(),
            name: None,
        }
    }
}

/// Termination rule for a limit-based extrusion (`doc.extrude_to_limit`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    /// Extrude to a fixed distance from the profile plane (`offset`).
    #[default]
    Offset,
    /// Extrude until intersecting the target body's next surface along the axis (`next`).
    Next,
    /// Extrude through the entire target body along the axis (`through_all`).
    ThroughAll,
    /// Extrude to the farthest surface intersection on the target body (`last`).
    Last,
    /// Extrude until a named target body (`until_geometry`).
    UntilGeometry,
}

/// Extrude a 2D profile or inline contour with solid or thin-wall cross-section to a geometric limit (`doc.extrude_to_limit`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExtrudeToLimitParams {
    /// Existing profile/sketch feature ID to extrude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Inline 2D closed loop points `[x, y]` in the section plane's coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 2]>>,
    /// Inline circular arcs along the profile loop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<ProfileArc>,
    /// Inline interior hole loops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Plane reference (`xy`, `xz`, `yz`, a datum plane name, or explicit `{ origin, normal }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<PlaneRef>,
    /// Signed offset along the profile plane's normal (`0.0` by default).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "At", range(min = -500.0, max = 500.0))]
    pub at: f64,
    /// Termination rule (`offset`, `next`, `through_all`, `last`, or `until_geometry`).
    #[serde(default)]
    pub limit: LimitKind,
    /// Distance along the primary extrusion axis (`> 0.0` when `limit == offset`).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Offset", range(min = 0.0, max = 500.0))]
    pub offset: f64,
    /// Distance extruded in the opposite normal direction (`>= 0.0`).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Below", range(min = 0.0, max = 500.0))]
    pub below: f64,
    /// Extrude in the opposite normal direction (`-plane.normal`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub reversed: bool,
    /// Thin-wall thickness (`> 0.0` produces a hollow thin-wall profile; `0.0` extrudes a solid).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Thickness", range(min = 0.0, max = 100.0))]
    pub thickness: f64,
    /// Target body feature ID required for `next`, `through_all`, `last`, and `until_geometry`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional unit for explicit dimensions (`plane.origin`, `at`, `offset`, `below`, `thickness`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A constant-radius fillet tangent to two side faces while removing an intermediate face (`doc.fillet_tritangent`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FilletTritangentParams {
    /// Target body or feature identity.
    pub id: String,
    /// First bounding face entity ID or 0-based face index.
    pub face_a: u64,
    /// Second bounding face entity ID or 0-based face index.
    pub face_b: u64,
    /// Intermediate face entity ID or 0-based face index to remove and replace with the fillet.
    pub face_c_remove: u64,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Selected faces pushed or pulled along their outward surface normals (`doc.offset_faces`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OffsetFacesParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity IDs or 0-based face indices on the body.
    pub faces: Vec<u64>,
    /// Signed offset distance along each face's outward normal.
    pub distance: f64,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Selected faces rigidly translated in 3D (`doc.move_faces`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MoveFacesParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity IDs or 0-based face indices on the body.
    pub faces: Vec<u64>,
    /// Rigid translation vector `[dx, dy, dz]` in the document's unit.
    pub translation: [f64; 3],
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Analytic carrier surface supported by `doc.replace_face`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReplaceSurface {
    /// A plane through `origin` with non-zero `normal`.
    Plane { origin: [f64; 3], normal: [f64; 3] },
    /// A cylinder about `axis` through `origin` with positive `radius`.
    Cylinder {
        origin: [f64; 3],
        axis: [f64; 3],
        radius: f64,
    },
    /// A cone with apex at `apex`, about `axis`, with non-zero `slope`.
    Cone {
        apex: [f64; 3],
        axis: [f64; 3],
        slope: f64,
    },
    /// A sphere of positive `radius` about `centre`.
    Sphere { centre: [f64; 3], radius: f64 },
}

impl Default for ReplaceSurface {
    fn default() -> Self {
        Self::Plane {
            origin: [0.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        }
    }
}

impl ReplaceSurface {
    /// Validate and convert this replacement surface specification into a [`SurfaceDef`].
    pub fn to_surface_def(&self) -> Result<SurfaceDef, String> {
        match self {
            ReplaceSurface::Plane { origin, normal } => {
                validate_finite_vec3("replace_face plane origin", *origin)?;
                let normal_vec = validate_nonzero_vec3("replace_face plane normal", *normal)?;
                Ok(SurfaceDef::plane(
                    Point3::new(origin[0], origin[1], origin[2]),
                    normal_vec,
                ))
            }
            ReplaceSurface::Cylinder {
                origin,
                axis,
                radius,
            } => {
                validate_finite_vec3("replace_face cylinder origin", *origin)?;
                let axis_vec = validate_nonzero_vec3("replace_face cylinder axis", *axis)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "`radius` is {radius}; replace_face cylinder radius must be finite and positive"
                    ));
                }
                Ok(SurfaceDef::cylinder(
                    Point3::new(origin[0], origin[1], origin[2]),
                    axis_vec,
                    *radius,
                ))
            }
            ReplaceSurface::Cone { apex, axis, slope } => {
                validate_finite_vec3("replace_face cone apex", *apex)?;
                let axis_vec = validate_nonzero_vec3("replace_face cone axis", *axis)?;
                if !slope.is_finite() || slope.abs() <= 1e-12 {
                    return Err(format!(
                        "`slope` is {slope}; replace_face cone slope must be finite and non-zero"
                    ));
                }
                Ok(SurfaceDef::cone(
                    Point3::new(apex[0], apex[1], apex[2]),
                    axis_vec,
                    *slope,
                ))
            }
            ReplaceSurface::Sphere { centre, radius } => {
                validate_finite_vec3("replace_face sphere centre", *centre)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "`radius` is {radius}; replace_face sphere radius must be finite and positive"
                    ));
                }
                Ok(SurfaceDef::sphere(
                    Point3::new(centre[0], centre[1], centre[2]),
                    *radius,
                ))
            }
        }
    }

    /// Convert an analytic [`SurfaceDef`] into a [`ReplaceSurface`].
    pub fn from_surface_def(surface: &SurfaceDef) -> Result<Self, String> {
        match surface {
            SurfaceDef::Plane { origin, normal } => Ok(ReplaceSurface::Plane {
                origin: [origin.x, origin.y, origin.z],
                normal: [normal.x, normal.y, normal.z],
            }),
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => Ok(ReplaceSurface::Cylinder {
                origin: [origin.x, origin.y, origin.z],
                axis: [axis.x, axis.y, axis.z],
                radius: *radius,
            }),
            SurfaceDef::Cone { apex, axis, slope } => Ok(ReplaceSurface::Cone {
                apex: [apex.x, apex.y, apex.z],
                axis: [axis.x, axis.y, axis.z],
                slope: *slope,
            }),
            SurfaceDef::Sphere { centre, radius } => Ok(ReplaceSurface::Sphere {
                centre: [centre.x, centre.y, centre.z],
                radius: *radius,
            }),
            _ => Err(
                "replace_face supports only analytic Plane, Cylinder, Cone, or Sphere surfaces"
                    .to_owned(),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ReplaceSense {
    Forward,
    Reversed,
}

mod sense_serde {
    use super::ReplaceSense;
    use crate::Sense;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(sense: &Sense, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let word = match sense {
            Sense::Forward => "forward",
            Sense::Reversed => "reversed",
        };
        serializer.serialize_str(word)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Sense, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Input {
            Lower(ReplaceSense),
            Compat(Sense),
        }
        match Input::deserialize(deserializer) {
            Ok(Input::Lower(ReplaceSense::Forward)) | Ok(Input::Compat(Sense::Forward)) => {
                Ok(Sense::Forward)
            }
            Ok(Input::Lower(ReplaceSense::Reversed)) | Ok(Input::Compat(Sense::Reversed)) => {
                Ok(Sense::Reversed)
            }
            Err(_) => Err(serde::de::Error::custom(
                "invalid sense; expected `forward` or `reversed`",
            )),
        }
    }
}

/// Replace a single face's carrier surface and orientation (`doc.replace_face`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReplaceFaceParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity ID or 0-based face index on the body.
    pub face: u64,
    /// Replacement analytic carrier surface (`plane`, `cylinder`, `cone`, or `sphere`).
    pub surface: ReplaceSurface,
    /// Material side orientation relative to the replacement surface normal (`forward` or `reversed`).
    #[serde(default, with = "sense_serde")]
    #[schemars(with = "ReplaceSense")]
    pub sense: Sense,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Delete selected faces and close the resulting boundary gap (`doc.delete_faces`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DeleteFacesParams {
    /// Target body or feature identity.
    pub id: String,
    /// Target face entity IDs or 0-based face indices on the body.
    pub faces: Vec<u64>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Feature class or explicit face selection targeted by `doc.defeature`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DefeatureMode {
    #[default]
    Holes,
    Chamfers,
    Pockets,
    Faces,
}

/// Remove recognized manufacturing features or explicit faces from a solid (`doc.defeature`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DefeatureParams {
    /// Target body or feature identity.
    pub id: String,
    /// Defeaturing mode (`holes`, `chamfers`, `pockets`, or `faces`).
    pub mode: DefeatureMode,
    /// Target face entity IDs or 0-based face indices (required non-empty when `mode == faces`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<u64>,
    /// Optional linear tolerance override (must be finite and non-negative when present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_tolerance: Option<f64>,
    /// Optional angular tolerance override in radians (must be finite and non-negative when present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angular_tolerance: Option<f64>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Default sewing tolerance for `doc.heal`.
pub fn default_sew_tolerance() -> f64 {
    1e-3
}

/// Default minimum edge length below which micro edges collapse in `doc.heal`.
pub fn default_min_edge_length() -> f64 {
    1e-6
}

fn default_true() -> bool {
    true
}

/// Explicit tolerance-bounded B-Rep topology repair (`doc.heal`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HealParams {
    /// Target body or feature identity.
    pub id: String,
    /// Maximum gap between free rims that may be sewn into a shared edge.
    #[serde(default = "default_sew_tolerance")]
    pub sew_tolerance: f64,
    /// Edges shorter than this threshold are collapsed and dropped.
    #[serde(default = "default_min_edge_length")]
    pub min_edge_length: f64,
    /// Whether missing or out-of-sync coedge pcurves are restated from 3D curves.
    #[serde(default = "default_true")]
    pub resync_pcurves: bool,
    /// Whether face orientations are reconciled against neighbors and enclosed volume.
    #[serde(default = "default_true")]
    pub fix_orientation: bool,
    /// Optional repair preset (`"default"` or `"industrial"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for HealParams {
    fn default() -> Self {
        Self {
            id: String::new(),
            sew_tolerance: default_sew_tolerance(),
            min_edge_length: default_min_edge_length(),
            resync_pcurves: true,
            fix_orientation: true,
            preset: None,
            name: None,
        }
    }
}

fn default_g1_continuity() -> String {
    "G1".to_owned()
}

/// Command-schema representation of a rational B-spline surface (`NurbsSurface`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NurbsSurfaceSpec {
    pub degree_u: usize,
    pub degree_v: usize,
    /// Control points `control[i][j]` as `[x, y, z]`.
    pub control: Vec<Vec<[f64; 3]>>,
    /// Strictly positive weights matching `control` dimensions.
    pub weights: Vec<Vec<f64>>,
    /// Knot vector along `u`.
    pub knots_u: Vec<f64>,
    /// Knot vector along `v`.
    pub knots_v: Vec<f64>,
}

impl NurbsSurfaceSpec {
    /// Convert into a validated [`NurbsSurface`].
    pub fn to_nurbs_surface(&self) -> Result<NurbsSurface, String> {
        let control = self
            .control
            .iter()
            .map(|row| {
                row.iter()
                    .map(|[x, y, z]| Point3::new(*x, *y, *z))
                    .collect()
            })
            .collect();
        NurbsSurface::new(
            self.degree_u,
            self.degree_v,
            control,
            self.weights.clone(),
            self.knots_u.clone(),
            self.knots_v.clone(),
        )
        .map_err(|error| error.to_string())
    }

    /// Construct from an existing [`NurbsSurface`].
    pub fn from_nurbs_surface(surface: &NurbsSurface) -> Self {
        Self {
            degree_u: surface.degree_u,
            degree_v: surface.degree_v,
            control: surface
                .control
                .iter()
                .map(|row| row.iter().map(|p| [p.x, p.y, p.z]).collect())
                .collect(),
            weights: surface.weights.clone(),
            knots_u: surface.knots_u.clone(),
            knots_v: surface.knots_v.clone(),
        }
    }
}

/// Command-schema representation of a rational B-spline curve (`NurbsCurve`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NurbsCurveSpec {
    pub degree: usize,
    /// Control points as `[x, y, z]`.
    pub control: Vec<[f64; 3]>,
    /// Strictly positive weights matching `control.len()`.
    pub weights: Vec<f64>,
    /// Knot vector.
    pub knots: Vec<f64>,
}

impl NurbsCurveSpec {
    /// Convert into a validated [`NurbsCurve`].
    pub fn to_nurbs_curve(&self) -> Result<NurbsCurve, String> {
        let control = self
            .control
            .iter()
            .map(|[x, y, z]| Point3::new(*x, *y, *z))
            .collect();
        NurbsCurve::new(
            self.degree,
            control,
            self.weights.clone(),
            self.knots.clone(),
        )
        .map_err(|error| error.to_string())
    }

    /// Construct from an existing [`NurbsCurve`].
    pub fn from_nurbs_curve(curve: &NurbsCurve) -> Self {
        Self {
            degree: curve.degree,
            control: curve.control.iter().map(|p| [p.x, p.y, p.z]).collect(),
            weights: curve.weights.clone(),
            knots: curve.knots.clone(),
        }
    }
}

/// Concatenate multiple NURBS surface patches along `u` with `G1` or `G2` continuity (`doc.concatenate_surfaces`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ConcatenateSurfacesParams {
    /// Ordered NURBS surface patches to concatenate along `u`.
    pub patches: Vec<NurbsSurfaceSpec>,
    /// Continuity at every join: `"G1"` or `"G2"`.
    #[serde(default = "default_g1_continuity")]
    pub continuity: String,
    /// Optional positional tolerance (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Optional name for the resulting sheet body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Fill an N-sided boundary loop (`N >= 3`) with `G1` NURBS Coons/Gregory patches (`doc.fill_n_sided`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FillNSidedParams {
    /// Ordered boundary curves forming a closed loop (`len >= 3`).
    pub curves: Vec<NurbsCurveSpec>,
    /// Inward cross-boundary tangent vectors, one per boundary curve.
    pub tangents: Vec<[f64; 3]>,
    /// Optional positional tolerance (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Optional name for the resulting sheet body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Which cells to retain from a cellular partition (`doc.partition`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PartitionKeepMode {
    /// Keep all solid volume cells (default).
    #[default]
    AllVolumes,
    /// Keep only solid volume cells (excluding sheets and wires).
    OnlyVolumes,
    /// Keep sheet cells.
    Sheets,
    /// Keep wire cells.
    Wires,
    /// Keep cells originating from the given input body indices.
    KeepOrigins { indices: Vec<usize> },
    /// Exclude cells originating from the given input body indices.
    ExcludeOrigins { indices: Vec<usize> },
}

/// Parameters for `doc.partition`: cellular decomposition and selective cell retention.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PartitionParams {
    /// Feature IDs of the bodies to partition (at least one, non-empty, unique).
    pub bodies: Vec<String>,
    /// Cell retention rule.
    #[serde(default)]
    pub keep: PartitionKeepMode,
    /// Optional fuzzy tolerance passed to the cellular partitioner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuzzy_tolerance: Option<f64>,
    /// When true, emit each surviving cell as a separate feature instead of merging.
    #[serde(default)]
    pub split_cells: bool,
}

/// The sentences an assembly record is refused with.
pub fn validate_assembly(name: &str, params: &serde_json::Value) -> Result<(), String> {
    match name {
        OCCURRENCE => {
            let occurrence: OccurrenceParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if occurrence.definition.trim().is_empty() {
                return Err(
                    "an occurrence names the definition it places, and this one names none"
                        .to_owned(),
                );
            }
            if !(1..=9999).contains(&occurrence.quantity) {
                return Err(crate::OccurrenceError::BadQuantity {
                    quantity: occurrence.quantity,
                }
                .to_string());
            }
            for (what, value) in [
                ("x", occurrence.x),
                ("y", occurrence.y),
                ("z", occurrence.z),
                ("spin", occurrence.spin),
                ("tilt", occurrence.tilt),
                ("roll", occurrence.roll),
            ] {
                if !value.is_finite() {
                    return Err(format!(
                        "`{what}` is not a finite number: a placement is a finite position and turn"
                    ));
                }
            }
            if let Some(unit) = &occurrence.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            Ok(())
        }
        FIT => {
            let fit: FitParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if fit.a.trim().is_empty() || fit.b.trim().is_empty() {
                return Err(
                    "a fit is between two parts, and this one names a part as nothing".to_owned(),
                );
            }
            if fit.a == fit.b {
                return Err(format!("`{}` cannot be asked to fit to itself", fit.a));
            }
            if !fit.declared.is_finite() || !(0.0..=200.0).contains(&fit.declared) {
                return Err(format!(
                    "`declared` is {}; a gap is between 0 and 200",
                    fit.declared
                ));
            }
            if !fit.tolerance.is_finite() || fit.tolerance <= 0.0 {
                return Err(format!(
                    "`tolerance` is {}; a tolerance is greater than zero",
                    fit.tolerance
                ));
            }
            Ok(())
        }
        MATE => {
            let mate: MateParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            mate.to_mate().validate().map_err(|error| error.to_string())
        }
        REMOVE_MATE => {
            let remove: RemoveMateParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if remove.id.trim().is_empty() {
                return Err("mate removal names no mate identity".to_owned());
            }
            Ok(())
        }
        SET_MATE_VALUE => {
            let set: SetMateValueParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if set.id.trim().is_empty() {
                return Err("mate value update names no mate identity".to_owned());
            }
            if !set.value.is_finite() {
                return Err("mate scalar value must be finite".to_owned());
            }
            Ok(())
        }
        DRAG_DOF => {
            let drag: DragDofParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            drag.validate()
        }
        IMPORT_SUBASSEMBLY => {
            let import: ImportSubassemblyParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            import.validate()
        }
        LINK_COMPONENT => {
            let link: LinkComponentParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            link.validate()
        }
        RELOAD_LINKS => {
            let reload: ReloadLinksParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            reload.validate()
        }
        other => Err(format!("`{other}` is not an assembly record")),
    }
}

/// Validate a record's parameters by command name, in the vocabulary's own words.
///
/// A name this module does not state answers `Ok`: it validates what it owns, and the registry
/// validates the rest. An assembly record is one of its own: `validate_assembly`.
pub fn validate_record(name: &str, params: &serde_json::Value) -> Result<(), String> {
    let command = match name {
        CREATE_BODY => Command::CreateBody(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        CREATE_PROFILE => Command::CreateProfile(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        BOOLEAN => Command::Boolean(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET => Command::Fillet(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DIMENSION => Command::Dimension(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DATUM_PLANE => Command::DatumPlane(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DATUM_AXIS => Command::DatumAxis(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        CHAMFER => Command::Chamfer(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET_VARIABLE => Command::FilletVariable(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DRAFT => Command::Draft(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        SWEEP => Command::Sweep(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        LOFT => Command::Loft(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        OFFSET_FACES => Command::OffsetFaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        MOVE_FACES => Command::MoveFaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        REPLACE_FACE => Command::ReplaceFace(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DELETE_FACES => Command::DeleteFaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DEFEATURE => Command::Defeature(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        HEAL => Command::Heal(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        EXTRUDE_TO_LIMIT => Command::ExtrudeToLimit(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET_TRITANGENT => Command::FilletTritangent(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        CONCATENATE_SURFACES => Command::ConcatenateSurfaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILL_N_SIDED => Command::FillNSided(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        PARTITION => Command::Partition(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        OCCURRENCE | FIT | MATE | REMOVE_MATE | SET_MATE_VALUE | DRAG_DOF | IMPORT_SUBASSEMBLY
        | LINK_COMPONENT | RELOAD_LINKS => {
            return validate_assembly(name, params);
        }
        SHELL => {
            let shell: ShellParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if shell.id.trim().is_empty() {
                return Err("a shell names the body it hollows, and this one names none".to_owned());
            }
            if !(shell.wall.is_finite() && (0.05..=50.0).contains(&shell.wall)) {
                return Err(format!(
                    "`wall` is {}; a wall is between 0.05 and 50",
                    shell.wall
                ));
            }
            open_face(shell.open.as_deref())?;
            return Ok(());
        }
        MIRROR => {
            let mirror: MirrorParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if mirror.id.trim().is_empty() {
                return Err(
                    "a mirror names the body it reflects, and this one names none".to_owned(),
                );
            }
            if let Some(word) = mirror.plane.as_deref() {
                plane(Some(word))?;
            }
            if let Some(origin) = mirror.origin
                && origin.iter().any(|coord| !coord.is_finite())
            {
                return Err("mirror plane origin must have finite coordinates".to_owned());
            }
            if let Some(normal) = mirror.normal
                && (normal.iter().any(|coord| !coord.is_finite())
                    || Vector3::new(normal[0], normal[1], normal[2])
                        .normalized()
                        .is_none())
            {
                return Err("mirror plane normal must be finite and non-zero".to_owned());
            }
            if let Some(unit) = &mirror.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            return Ok(());
        }
        PATTERN_LINEAR => {
            let pattern: PatternLinearParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if pattern.definition.trim().is_empty() {
                return Err(
                    "a linear pattern names the definition it places, and this one names none"
                        .to_owned(),
                );
            }
            if !(1..=9999).contains(&pattern.count) {
                return Err(crate::OccurrenceError::BadQuantity {
                    quantity: pattern.count,
                }
                .to_string());
            }
            if pattern.direction.iter().any(|coord| !coord.is_finite())
                || Vector3::new(
                    pattern.direction[0],
                    pattern.direction[1],
                    pattern.direction[2],
                )
                .normalized()
                .is_none()
            {
                return Err("pattern direction must be finite and non-zero".to_owned());
            }
            if !pattern.spacing.is_finite() || pattern.spacing < 0.0 {
                return Err(format!(
                    "`spacing` is {}; spacing must be finite and non-negative",
                    pattern.spacing
                ));
            }
            if let Some(offset) = pattern.offset
                && offset.iter().any(|coord| !coord.is_finite())
            {
                return Err("pattern offset must have finite coordinates".to_owned());
            }
            if let Some(unit) = &pattern.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            return Ok(());
        }
        PATTERN_CIRCULAR => {
            let pattern: PatternCircularParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if pattern.definition.trim().is_empty() {
                return Err(
                    "a circular pattern names the definition it places, and this one names none"
                        .to_owned(),
                );
            }
            if !(1..=9999).contains(&pattern.count) {
                return Err(crate::OccurrenceError::BadQuantity {
                    quantity: pattern.count,
                }
                .to_string());
            }
            if pattern.origin.iter().any(|coord| !coord.is_finite()) {
                return Err("circular pattern origin must have finite coordinates".to_owned());
            }
            if pattern.axis.iter().any(|coord| !coord.is_finite())
                || Vector3::new(pattern.axis[0], pattern.axis[1], pattern.axis[2])
                    .normalized()
                    .is_none()
            {
                return Err("circular pattern axis must be finite and non-zero".to_owned());
            }
            if !pattern.angle_degrees.is_finite() || pattern.angle_degrees == 0.0 {
                return Err(
                    "circular pattern `angle_degrees` must be finite and non-zero".to_owned(),
                );
            }
            if let Some(unit) = &pattern.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            return Ok(());
        }
        SET_CONFIGURATION => {
            let config: SetConfigurationParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if config.name.trim().is_empty() {
                return Err("configuration names no configuration identity".to_owned());
            }
            for (key, value) in &config.parameters {
                if key.trim().is_empty() {
                    return Err("configuration parameter name must not be empty".to_owned());
                }
                if !value.is_finite() {
                    return Err(format!(
                        "configuration parameter `{key}` must have a finite value"
                    ));
                }
            }
            return Ok(());
        }
        REMOVE_CONFIGURATION | ACTIVATE_CONFIGURATION => {
            if name == REMOVE_CONFIGURATION {
                let config: RemoveConfigurationParams =
                    serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
                if config.name.trim().is_empty() {
                    return Err("configuration removal names no configuration identity".to_owned());
                }
            } else {
                let config: ActivateConfigurationParams =
                    serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
                if config.name.trim().is_empty() {
                    return Err(
                        "configuration activation names no configuration identity".to_owned()
                    );
                }
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    validate(&command)
}

/// The planes a profile may be drawn on, as they are written.
pub const PLANES: &[&str] = &["xy", "xz", "yz"];

/// The plane a written name means, or the sentence that refuses it.
pub fn plane(word: Option<&str>) -> Result<Plane, String> {
    match word.unwrap_or("xy") {
        "xy" => Ok(Plane::xy()),
        "xz" => Ok(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        )),
        "yz" => Ok(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
        )),
        other => Err(format!(
            "`{other}` is not a plane to draw on; write xy, xz or yz"
        )),
    }
}

/// The kind of dimension a written word means: empty infers it, or `length` and `radius`.
pub fn dimension_kind(kind: &str) -> Result<(), String> {
    match kind {
        "" | "length" | "radius" => Ok(()),
        other => Err(format!(
            "`{other}` is not a dimension; write `length` or `radius`"
        )),
    }
}

/// The operation a written word means, canonicalised, or the sentence that refuses it.
///
/// One vocabulary: `difference` is the canonical name and `subtract` (and `removal`, which a
/// body combination calls it) means the same thing, so a design source and the window accept
/// one set of words.
pub fn boolean_word(word: &str) -> Result<&'static str, String> {
    match word.to_ascii_lowercase().as_str() {
        "union" => Ok("union"),
        "difference" | "subtract" | "removal" => Ok("difference"),
        "intersection" | "intersect" => Ok("intersection"),
        other => Err(format!(
            "`{other}` is not a way to combine two bodies; write union, difference or intersection"
        )),
    }
}

fn validate_optional_name(what: &str, name: Option<&str>) -> Result<(), String> {
    if let Some(name) = name
        && name.trim().is_empty()
    {
        return Err(format!("{what} name must not be empty"));
    }
    Ok(())
}

fn validate_unit(unit: Option<&str>) -> Result<(), String> {
    if let Some(unit) = unit
        && crate::Unit::parse(unit).is_none()
    {
        return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
    }
    Ok(())
}

fn validate_finite_vec3(what: &str, coords: [f64; 3]) -> Result<(), String> {
    if coords.iter().any(|coord| !coord.is_finite()) {
        return Err(format!("{what} must have finite coordinates"));
    }
    Ok(())
}

fn validate_nonzero_vec3(what: &str, coords: [f64; 3]) -> Result<Vector3, String> {
    validate_finite_vec3(what, coords)?;
    Vector3::new(coords[0], coords[1], coords[2])
        .normalized()
        .ok_or_else(|| format!("{what} must be finite and non-zero"))
}

fn validate_angle_tolerance(angle_tolerance: Option<f64>) -> Result<(), String> {
    if let Some(tol) = angle_tolerance
        && (!tol.is_finite() || tol < 0.0)
    {
        return Err(format!(
            "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
        ));
    }
    Ok(())
}

fn validate_edge_selectors(
    what: &str,
    edges: Option<&[usize]>,
    edge_ids: Option<&[u64]>,
    seed_edge: Option<usize>,
    require_any: bool,
) -> Result<(), String> {
    if let Some(edges) = edges
        && edges.is_empty()
        && edge_ids.is_none_or(<[u64]>::is_empty)
        && seed_edge.is_none()
    {
        return Err(format!("{what} `edges` must not be empty when provided"));
    }
    if let Some(ids) = edge_ids
        && ids.is_empty()
        && edges.is_none_or(<[usize]>::is_empty)
        && seed_edge.is_none()
    {
        return Err(format!("{what} `edge_ids` must not be empty when provided"));
    }
    if require_any && edges.is_none() && edge_ids.is_none() && seed_edge.is_none() {
        return Err(format!(
            "a {what} selects one or more edges, and this one selects none"
        ));
    }
    Ok(())
}

fn validate_plane_ref(what: &str, plane_ref: &PlaneRef) -> Result<(), String> {
    match plane_ref {
        PlaneRef::Named(name) => {
            if name.trim().is_empty() {
                return Err(format!("{what} name must not be empty"));
            }
            Ok(())
        }
        PlaneRef::Explicit(explicit) => {
            validate_finite_vec3(&format!("{what} origin"), explicit.origin)?;
            let normal = validate_nonzero_vec3(&format!("{what} normal"), explicit.normal)?;
            if let Some(x_axis) = explicit.x_axis {
                let x_vec = validate_nonzero_vec3(&format!("{what} x_axis"), x_axis)?;
                if (x_vec - normal * x_vec.dot(normal)).normalized().is_none() {
                    return Err(format!("{what} `x_axis` must not be parallel to `normal`"));
                }
            }
            Ok(())
        }
    }
}

fn validate_direction_ref(what: &str, dir_ref: &DirectionRef) -> Result<(), String> {
    match dir_ref {
        DirectionRef::Named(name) => {
            if name.trim().is_empty() {
                return Err(format!("{what} name must not be empty"));
            }
            Ok(())
        }
        DirectionRef::Vector(vec) => validate_nonzero_vec3(what, *vec).map(|_| ()),
    }
}

fn validate_datum_plane(params: &DatumPlaneParams) -> Result<(), String> {
    validate_optional_name("datum plane", params.name.as_deref())?;
    if let Some(plane_name) = params.plane.as_deref()
        && plane_name.trim().is_empty()
    {
        return Err("datum plane reference must not be empty".to_owned());
    }
    if !params.offset.is_finite() {
        return Err(format!(
            "`offset` is {}; datum plane offset must be finite",
            params.offset
        ));
    }
    if let Some(origin) = params.origin {
        validate_finite_vec3("datum plane origin", origin)?;
    }
    let normal = match params.normal {
        Some(normal) => Some(validate_nonzero_vec3("datum plane normal", normal)?),
        None => None,
    };
    if let Some(x_axis) = params.x_axis {
        let x_vec = validate_nonzero_vec3("datum plane x_axis", x_axis)?;
        if let Some(n_vec) = normal
            && (x_vec - n_vec * x_vec.dot(n_vec)).normalized().is_none()
        {
            return Err("datum plane `x_axis` must not be parallel to `normal`".to_owned());
        }
    }
    validate_unit(params.unit.as_deref())
}

fn validate_datum_axis(params: &DatumAxisParams) -> Result<(), String> {
    validate_optional_name("datum axis", params.name.as_deref())?;
    if let Some(axis_name) = params.axis.as_deref()
        && axis_name.trim().is_empty()
    {
        return Err("datum axis reference must not be empty".to_owned());
    }
    if params.axis.is_none() && params.direction.is_none() {
        return Err("datum axis must specify either `axis` or `direction`".to_owned());
    }
    if let Some(origin) = params.origin {
        validate_finite_vec3("datum axis origin", origin)?;
    }
    if let Some(direction) = params.direction {
        validate_nonzero_vec3("datum axis direction", direction)?;
    }
    validate_unit(params.unit.as_deref())
}

fn validate_chamfer(params: &ChamferParams) -> Result<(), String> {
    if params.id.trim().is_empty() {
        return Err("a chamfer names the body it edits, and this one names none".to_owned());
    }
    match (params.distance_a, params.distance_b, params.angle) {
        (Some(_), Some(_), Some(_)) | (Some(_), None, Some(_)) | (None, Some(_), Some(_)) => {
            return Err("chamfer cannot combine `distance_a`/`distance_b` with `angle`".to_owned());
        }
        (Some(_), None, None) | (None, Some(_), None) => {
            return Err(
                "asymmetric chamfer requires both `distance_a` and `distance_b`".to_owned(),
            );
        }
        (Some(d_a), Some(d_b), None) => {
            if !d_a.is_finite() || d_a <= 0.0 {
                return Err(format!(
                    "`distance_a` is {d_a}; asymmetric chamfer distance must be finite and positive"
                ));
            }
            if !d_b.is_finite() || d_b <= 0.0 {
                return Err(format!(
                    "`distance_b` is {d_b}; asymmetric chamfer distance must be finite and positive"
                ));
            }
        }
        (None, None, Some(angle)) => {
            if !params.distance.is_finite() || params.distance <= 0.0 {
                return Err(format!(
                    "`distance` is {}; chamfer distance must be finite and positive",
                    params.distance
                ));
            }
            if !angle.is_finite() || angle <= 0.0 || angle >= 180.0 {
                return Err(format!(
                    "`angle` is {angle}; chamfer angle must be finite and strictly between 0 and 180 degrees"
                ));
            }
        }
        (None, None, None) => {
            if !params.distance.is_finite() || params.distance <= 0.0 {
                return Err(format!(
                    "`distance` is {}; chamfer distance must be finite and positive",
                    params.distance
                ));
            }
        }
    }
    validate_edge_selectors(
        "chamfer",
        params.edges.as_deref(),
        params.edge_ids.as_deref(),
        params.seed_edge,
        true,
    )?;
    validate_angle_tolerance(params.angle_tolerance)
}

fn validate_fillet_radius_law(law: &FilletRadiusLaw) -> Result<(), String> {
    let check_r = |what: &str, r: f64| -> Result<(), String> {
        if !r.is_finite() || r <= 0.0 {
            return Err(format!(
                "`{what}` is {r}; variable fillet radius must be finite and positive"
            ));
        }
        Ok(())
    };
    match law {
        FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => {
            check_r("r0", *r0)?;
            check_r("r1", *r1)
        }
        FilletRadiusLaw::Table { samples } => {
            if samples.is_empty() {
                return Err("variable fillet `table` law requires at least one sample".to_owned());
            }
            for (s, r) in samples {
                if !s.is_finite() || !(0.0..=1.0).contains(s) {
                    return Err(format!(
                        "variable fillet `table` sample parameter {s} must be finite and in [0, 1]"
                    ));
                }
                check_r("table radius", *r)?;
            }
            Ok(())
        }
    }
}

fn validate_fillet_variable(params: &FilletVariableParams) -> Result<(), String> {
    if params.id.trim().is_empty() {
        return Err(
            "a variable fillet names the body it rounds, and this one names none".to_owned(),
        );
    }
    let has_single = params.edge.is_some() || params.edge_id.is_some();
    let has_multi_idx = params.edges.as_ref().is_some_and(|v| !v.is_empty());
    let has_multi_id = params.edge_ids.as_ref().is_some_and(|v| !v.is_empty());
    if !has_single && !has_multi_idx && !has_multi_id {
        return Err(
            "a variable fillet names the edge it rounds, and this one names none".to_owned(),
        );
    }
    if let Some(cw) = params.chordal_width {
        if params.continuity == Some(BlendContinuityMode::G2) {
            return Err(
                "variable fillet cannot combine `continuity: \"g2\"` with `chordal_width`"
                    .to_owned(),
            );
        }
        if !cw.is_finite() || cw <= 0.0 {
            return Err(format!(
                "`chordal_width` is {cw}; variable fillet chordal width must be finite and positive"
            ));
        }
    } else if let Some(law) = &params.law {
        validate_fillet_radius_law(law)?;
    } else {
        if !params.r0.is_finite() || params.r0 <= 0.0 {
            return Err(format!(
                "`r0` is {}; variable fillet radius must be finite and positive",
                params.r0
            ));
        }
        if !params.r1.is_finite() || params.r1 <= 0.0 {
            return Err(format!(
                "`r1` is {}; variable fillet radius must be finite and positive",
                params.r1
            ));
        }
    }
    Ok(())
}

fn validate_draft(params: &DraftParams) -> Result<(), String> {
    if params.id.trim().is_empty() {
        return Err("a draft names the body it tilts, and this one names none".to_owned());
    }
    if params.faces.is_empty() && params.face_ids.as_ref().is_none_or(Vec::is_empty) {
        return Err("a draft selects one or more faces, and this one selects none".to_owned());
    }
    validate_plane_ref("neutral_plane", &params.neutral_plane)?;
    validate_direction_ref("pull_direction", &params.pull_direction)?;
    if !params.angle_degrees.is_finite()
        || params.angle_degrees == 0.0
        || params.angle_degrees.abs() >= 90.0
    {
        return Err(format!(
            "`angle_degrees` is {}; draft angle must be finite, non-zero, and strictly under 90 degrees",
            params.angle_degrees
        ));
    }
    validate_unit(params.unit.as_deref())
}

fn validate_sweep(params: &SweepParams) -> Result<(), String> {
    validate_optional_name("sweep", params.name.as_deref())?;
    if let Some(on) = params.on.as_deref()
        && on.trim().is_empty()
    {
        return Err("sweep `on` feature reference must not be empty".to_owned());
    }
    if let Some(profile) = params.profile.as_deref()
        && profile.trim().is_empty()
    {
        return Err("sweep `profile` reference must not be empty".to_owned());
    }
    if params.on.is_none() && params.profile.is_none() && params.source.is_none() {
        return Err(
            "a sweep names the profile or outline it carries, and this one names none".to_owned(),
        );
    }
    if params.path.is_none() && params.spine.is_none() {
        return Err("a sweep needs a `path` or `spine` curve".to_owned());
    }
    if let Some(path) = &params.path {
        match path {
            SweepPath::Text(text) => {
                if text.trim().is_empty() {
                    return Err("a sweep needs a non-empty `path`".to_owned());
                }
            }
            SweepPath::Points(points) => {
                if points.len() < 2 {
                    return Err("sweep `path` needs at least two 3D points".to_owned());
                }
                for point in points {
                    validate_finite_vec3("sweep path point", *point)?;
                }
                if points.windows(2).any(|pair| {
                    Point3::new(pair[0][0], pair[0][1], pair[0][2])
                        .distance(Point3::new(pair[1][0], pair[1][1], pair[1][2]))
                        <= 0.0
                }) {
                    return Err("sweep `path` consecutive points must not coincide".to_owned());
                }
            }
            SweepPath::Curve(curve) => {
                curve.to_curve_def()?;
            }
        }
    }
    if let Some(spine) = &params.spine {
        spine.to_curve_def()?;
    }
    if let Some(plane_ref) = &params.plane {
        validate_plane_ref("sweep plane", plane_ref)?;
    }
    if let Some(twist) = params.twist_degrees
        && !twist.is_finite()
    {
        return Err(format!("`twist_degrees` is {twist}; twist must be finite"));
    }
    if let Some(twist) = params.twist_radians
        && !twist.is_finite()
    {
        return Err(format!("`twist_radians` is {twist}; twist must be finite"));
    }
    if !params.end_scale.is_finite() || params.end_scale <= 0.0 {
        return Err(format!(
            "`end_scale` is {}; end scale must be finite and positive",
            params.end_scale
        ));
    }
    validate_unit(params.unit.as_deref())
}

fn validate_inline_profile_loop(
    context: &str,
    points: &[[f64; 2]],
    arcs: &[ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> Result<(), String> {
    if points.len() < 3 {
        return Err(format!(
            "{context} inline `points` needs at least 3 vertices"
        ));
    }
    if points
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        return Err(format!(
            "{context} inline `points` must have finite coordinates"
        ));
    }
    for arc in arcs {
        if arc.after >= points.len() || !arc.through[0].is_finite() || !arc.through[1].is_finite() {
            return Err(format!("{context} has an invalid arc"));
        }
    }
    for hole in holes {
        if hole.len() < 3 || hole.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
            return Err(format!("{context} has an invalid hole loop"));
        }
    }
    Ok(())
}

fn validate_loft(params: &LoftParams) -> Result<(), String> {
    validate_optional_name("loft", params.name.as_deref())?;
    if params.sections.len() < 2 {
        return Err("a loft needs at least two sections".to_owned());
    }
    for (idx, section) in params.sections.iter().enumerate() {
        let context = format!("loft section {idx}");
        match (&section.feature, &section.points) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{context} cannot specify both `feature` and inline `points`"
                ));
            }
            (None, None) => {
                return Err(format!(
                    "{context} must specify either `feature` or inline `points`"
                ));
            }
            (Some(feature), None) => {
                if feature.trim().is_empty() {
                    return Err(format!("{context} `feature` must not be empty"));
                }
            }
            (None, Some(points)) => {
                validate_inline_profile_loop(&context, points, &section.arcs, &section.holes)?;
            }
        }
        if let Some(plane_ref) = &section.plane {
            validate_plane_ref("loft section plane", plane_ref)?;
        }
        if !section.at.is_finite() {
            return Err(format!("{context} `at` offset must be finite"));
        }
        validate_unit(section.unit.as_deref())?;
    }
    if let Some(dir) = &params.start_tangent {
        validate_direction_ref("loft start_tangent", dir)?;
    }
    if let Some(dir) = &params.end_tangent {
        validate_direction_ref("loft end_tangent", dir)?;
    }
    if !params.start_magnitude.is_finite() || params.start_magnitude <= 0.0 {
        return Err(format!(
            "`start_magnitude` is {}; loft tangent magnitude must be finite and positive",
            params.start_magnitude
        ));
    }
    if !params.end_magnitude.is_finite() || params.end_magnitude <= 0.0 {
        return Err(format!(
            "`end_magnitude` is {}; loft tangent magnitude must be finite and positive",
            params.end_magnitude
        ));
    }
    for guide in &params.guides {
        guide.to_curve_def()?;
    }
    if !params.guides.is_empty() && (params.start_tangent.is_some() || params.end_tangent.is_some())
    {
        return Err("loft cannot combine `guides` with `start_tangent`/`end_tangent`".to_owned());
    }
    Ok(())
}

fn validate_target_id(what: &str, id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err(format!(
            "a {what} command names the body it edits, and this one names none"
        ));
    }
    Ok(())
}

fn validate_non_empty_faces(what: &str, faces: &[u64]) -> Result<(), String> {
    if faces.is_empty() {
        return Err(format!(
            "{what} selects one or more faces, and this one selects none"
        ));
    }
    Ok(())
}

fn validate_offset_faces(params: &OffsetFacesParams) -> Result<(), String> {
    validate_target_id("offset_faces", &params.id)?;
    validate_non_empty_faces("offset_faces", &params.faces)?;
    if !params.distance.is_finite() {
        return Err(format!(
            "`distance` is {}; offset distance must be finite",
            params.distance
        ));
    }
    validate_optional_name("offset_faces", params.name.as_deref())
}

fn validate_move_faces(params: &MoveFacesParams) -> Result<(), String> {
    validate_target_id("move_faces", &params.id)?;
    validate_non_empty_faces("move_faces", &params.faces)?;
    validate_finite_vec3("move_faces translation", params.translation)?;
    validate_optional_name("move_faces", params.name.as_deref())
}

fn validate_replace_face(params: &ReplaceFaceParams) -> Result<(), String> {
    validate_target_id("replace_face", &params.id)?;
    params.surface.to_surface_def()?;
    validate_optional_name("replace_face", params.name.as_deref())
}

fn validate_delete_faces(params: &DeleteFacesParams) -> Result<(), String> {
    validate_target_id("delete_faces", &params.id)?;
    validate_non_empty_faces("delete_faces", &params.faces)?;
    validate_optional_name("delete_faces", params.name.as_deref())
}

fn validate_defeature(params: &DefeatureParams) -> Result<(), String> {
    validate_target_id("defeature", &params.id)?;
    if params.mode == DefeatureMode::Faces {
        validate_non_empty_faces("defeature", &params.faces)?;
    }
    if let Some(tol) = params.linear_tolerance
        && (!tol.is_finite() || tol < 0.0)
    {
        return Err(format!(
            "`linear_tolerance` is {tol}; linear tolerance must be finite and non-negative"
        ));
    }
    validate_angle_tolerance(params.angular_tolerance)?;
    validate_optional_name("defeature", params.name.as_deref())
}

fn validate_heal(params: &HealParams) -> Result<(), String> {
    validate_target_id("heal", &params.id)?;
    if !params.sew_tolerance.is_finite() || params.sew_tolerance < 0.0 {
        return Err(format!(
            "`sew_tolerance` is {}; sew tolerance must be finite and non-negative",
            params.sew_tolerance
        ));
    }
    if !params.min_edge_length.is_finite() || params.min_edge_length < 0.0 {
        return Err(format!(
            "`min_edge_length` is {}; minimum edge length must be finite and non-negative",
            params.min_edge_length
        ));
    }
    if let Some(preset) = params.preset.as_deref()
        && !matches!(preset, "default" | "industrial")
    {
        return Err(format!(
            "`preset` is `{preset}`; heal preset must be `default` or `industrial`"
        ));
    }
    validate_optional_name("heal", params.name.as_deref())
}

fn validate_extrude_to_limit(params: &ExtrudeToLimitParams) -> Result<(), String> {
    validate_optional_name("extrude_to_limit", params.name.as_deref())?;
    validate_unit(params.unit.as_deref())?;
    match (&params.profile, &params.points) {
        (Some(_), Some(_)) => {
            return Err(
                "extrude_to_limit cannot specify both `profile` and inline `points`".to_owned(),
            );
        }
        (None, None) => {
            return Err(
                "extrude_to_limit must specify either `profile` or inline `points`".to_owned(),
            );
        }
        (Some(profile), None) => {
            if profile.trim().is_empty() {
                return Err("extrude_to_limit `profile` must not be empty".to_owned());
            }
        }
        (None, Some(points)) => {
            validate_inline_profile_loop("extrude_to_limit", points, &params.arcs, &params.holes)?;
        }
    }
    if let Some(plane_ref) = &params.plane {
        validate_plane_ref("extrude_to_limit plane", plane_ref)?;
    }
    if !params.at.is_finite() {
        return Err(format!(
            "`at` is {}; extrude_to_limit plane offset must be finite",
            params.at
        ));
    }
    if !params.offset.is_finite() || params.offset < 0.0 {
        return Err(format!(
            "`offset` is {}; extrude_to_limit offset must be finite and non-negative",
            params.offset
        ));
    }
    if !params.below.is_finite() || params.below < 0.0 {
        return Err(format!(
            "`below` is {}; extrude_to_limit below distance must be finite and non-negative",
            params.below
        ));
    }
    if !params.thickness.is_finite() || params.thickness < 0.0 {
        return Err(format!(
            "`thickness` is {}; thin-wall thickness must be finite and non-negative",
            params.thickness
        ));
    }
    if params.limit == LimitKind::Offset {
        if params.offset <= 0.0 && params.below <= 0.0 {
            return Err(
                "extrude_to_limit with `offset` limit requires positive `offset` or `below`"
                    .to_owned(),
            );
        }
    } else if params.target.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return Err(
            "extrude_to_limit with a body limit requires a non-empty `target` body".to_owned(),
        );
    }
    Ok(())
}

fn validate_fillet_tritangent(params: &FilletTritangentParams) -> Result<(), String> {
    validate_target_id("fillet_tritangent", &params.id)?;
    if params.face_a == params.face_b
        || params.face_a == params.face_c_remove
        || params.face_b == params.face_c_remove
    {
        return Err(
            "fillet_tritangent requires three distinct faces (`face_a`, `face_b`, `face_c_remove`)"
                .to_owned(),
        );
    }
    validate_optional_name("fillet_tritangent", params.name.as_deref())
}

fn validate_concatenate_surfaces(params: &ConcatenateSurfacesParams) -> Result<(), String> {
    if params.patches.is_empty() {
        return Err("concatenate_surfaces requires at least one NURBS surface patch".to_owned());
    }
    for patch in &params.patches {
        patch.to_nurbs_surface()?;
    }
    if !matches!(params.continuity.as_str(), "G1" | "G2") {
        return Err(format!(
            "`continuity` is `{}`; expected `G1` or `G2`",
            params.continuity
        ));
    }
    if let Some(tol) = params.tolerance
        && (!tol.is_finite() || tol <= 0.0)
    {
        return Err(format!(
            "`tolerance` is {tol}; concatenate_surfaces tolerance must be finite and positive"
        ));
    }
    validate_optional_name("concatenate_surfaces", params.name.as_deref())
}

fn validate_fill_n_sided(params: &FillNSidedParams) -> Result<(), String> {
    if params.curves.len() < 3 {
        return Err("fill_n_sided requires at least 3 boundary curves".to_owned());
    }
    if params.tangents.len() != params.curves.len() {
        return Err(format!(
            "fill_n_sided requires one tangent per curve ({} curves, {} tangents)",
            params.curves.len(),
            params.tangents.len()
        ));
    }
    for curve in &params.curves {
        curve.to_nurbs_curve()?;
    }
    for tangent in &params.tangents {
        validate_finite_vec3("fill_n_sided tangent", *tangent)?;
    }
    if let Some(tol) = params.tolerance
        && (!tol.is_finite() || tol <= 0.0)
    {
        return Err(format!(
            "`tolerance` is {tol}; fill_n_sided tolerance must be finite and positive"
        ));
    }
    validate_optional_name("fill_n_sided", params.name.as_deref())
}

/// Validate [`PartitionParams`] for `doc.partition`.
pub fn validate_partition(params: &PartitionParams) -> Result<(), String> {
    if params.bodies.is_empty() {
        return Err("partition requires at least one body".to_owned());
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in &params.bodies {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("partition body IDs must not be blank".to_owned());
        }
        if !seen.insert(trimmed) {
            return Err(format!("duplicate partition body `{trimmed}`"));
        }
    }
    if let Some(tol) = params.fuzzy_tolerance
        && (!tol.is_finite() || tol <= 0.0)
    {
        return Err(format!(
            "`fuzzy_tolerance` is {tol}; partition fuzzy_tolerance must be finite and positive"
        ));
    }
    match &params.keep {
        PartitionKeepMode::KeepOrigins { indices }
        | PartitionKeepMode::ExcludeOrigins { indices } => {
            if indices.is_empty() {
                return Err("partition origin filter requires at least one body index".to_owned());
            }
            for &idx in indices {
                if idx >= params.bodies.len() {
                    return Err(format!(
                        "partition origin index {idx} is out of range for {} bodies",
                        params.bodies.len()
                    ));
                }
            }
        }
        PartitionKeepMode::AllVolumes
        | PartitionKeepMode::OnlyVolumes
        | PartitionKeepMode::Sheets
        | PartitionKeepMode::Wires => {}
    }
    Ok(())
}
