//! The command vocabulary the window and the design front end share.
//!
//! Shared types, defaults and recipe writes keep design and interactive records consistent.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::selector::{EdgeSelector, FaceSelector};

/// A solid ring torus primitive centred at the origin.
pub const TORUS: &str = "doc.torus";
/// An analytic helical coil spring solid centred along the world +Z axis.
pub const CREATE_COIL_SPRING: &str = "doc.create_coil_spring";
/// A body extruded from a rectangle.
pub const CREATE_BODY: &str = "doc.create_body";
/// A body extruded from a drawn outline.
pub const CREATE_PROFILE: &str = "doc.create_profile";
mod boolean;
pub mod recipe;
mod selectors;
pub use boolean::{BooleanParams, CutBodiesParams};
use selectors::{validate_edge_selectors, validate_shell};

/// A journalled removal with two explicit operands.
pub const CUT: &str = "doc.cut";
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
/// Import the placed leaves of an external `.cadio` or STEP sub-assembly.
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
/// A constant-radius rolling-ball fillet between two analytic or free-form faces.
pub const FILLET_FACE_TO_FACE: &str = "doc.fillet_face_to_face";
/// A mixed-valence `N >= 3` vertex setback corner blend with uniform or per-edge setbacks.
pub const FILLET_VERTEX_SETBACK: &str = "doc.fillet_vertex_setback";
/// Concatenate multiple NURBS surface patches along `u` with `G1` or `G2` continuity.
pub const CONCATENATE_SURFACES: &str = "doc.concatenate_surfaces";
/// Fill an N-sided boundary loop with `G1` NURBS Coons/Gregory patches.
pub const FILL_N_SIDED: &str = "doc.fill_n_sided";
/// Decompose mixed bodies into disjoint cellular regions and selectively retain cells.
pub const PARTITION: &str = "doc.partition";
/// A straight structural weldment member extruded along a 3D centerline.
pub const WELD_MEMBER: &str = "doc.weld_member";
/// Planar miter or butt trim of a structural weldment member.
pub const TRIM_MEMBER: &str = "doc.trim_member";
/// Exact B-Rep saddle coping of a secondary structural member against a curved primary member.
pub const COPE_MEMBER: &str = "doc.cope_member";
/// Standards-based weld symbol callout (AWS A2.4 / ISO 2553) attached to weldment bodies.
pub const WELD_CALLOUT: &str = "doc.weld_callout";
/// Constant-thickness planar sheet metal base flange.
pub const SHEET_BASE_FLANGE: &str = "doc.sheet_base_flange";
/// Cylindrical edge bend flange attached to an existing sheet metal feature.
pub const SHEET_EDGE_FLANGE: &str = "doc.sheet_edge_flange";
/// Corner bend relief cutout applied to a sheet metal feature.
pub const SHEET_CORNER_RELIEF: &str = "doc.sheet_corner_relief";
/// Read-only sheet metal bend table and flat-pattern summary observation.
pub const OBSERVE_SHEET_METAL: &str = "observe.sheet_metal";
/// Layered 7-bit ASCII DXF R12 flat-pattern export for a sheet metal feature.
pub const EXPORT_FLAT_PATTERN_DXF: &str = "doc.export_flat_pattern_dxf";

/// A named production drawing sheet stated on the document.
pub const CREATE_DRAWING_SHEET: &str = "doc.create_drawing_sheet";
/// A view stated on a production drawing sheet.
pub const ADD_DRAWING_VIEW: &str = "doc.add_drawing_view";
/// An associative dimension or annotation stated on a drawing view.
pub const ADD_DRAWING_ANNOTATION: &str = "doc.add_drawing_annotation";
/// An orthographic break interval attached to a drawing view.
pub const ADD_DRAWING_BREAK: &str = "doc.add_drawing_break";
/// Associative BOM callout balloons attached to a drawing view.
pub const ADD_DRAWING_BALLOONS: &str = "doc.add_drawing_balloons";
/// A resolved production drawing sheet written out as DXF, SVG or PDF.
pub const EXPORT_DRAWING_SHEET: &str = "doc.export_drawing_sheet";

/// An open end of a sketch segment extended along its own line to its nearest neighbour.
pub const SKETCH_EXTEND: &str = "sketch.extend";
/// Two sketch segments meeting at a corner rounded by a tangent arc.
pub const SKETCH_FILLET: &str = "sketch.fillet";
/// Two sketch segments meeting at a corner cut by a bevel.
pub const SKETCH_CHAMFER: &str = "sketch.chamfer";
/// Create a new constrained 3D sketch container.
pub const CREATE_SKETCH_3D: &str = "doc.create_sketch_3d";
/// Add a 3D straight line segment to a 3D sketch.
pub const SKETCH3D_ADD_LINE: &str = "sketch3d.add_line";
/// Add a 3-point 3D circular arc to a 3D sketch.
pub const SKETCH3D_ADD_ARC: &str = "sketch3d.add_arc";
/// Add a 3D B-spline curve to a 3D sketch.
pub const SKETCH3D_ADD_SPLINE: &str = "sketch3d.add_spline";
/// Add and solve geometric constraints on a 3D sketch.
pub const SKETCH3D_CONSTRAIN: &str = "sketch3d.constrain";
/// Read-only inspection of a 3D sketch's solved coordinates, entities, DOF, and constraint status.
pub const OBSERVE_SKETCH_3D: &str = "observe.sketch_3d";
/// Isotropic or anisotropic thermal shrinkage compensation applied to a solid body.
pub const MOLD_SHRINKAGE: &str = "doc.mold_shrinkage";
/// Watertight core/cavity mold-block splitting via cellular partition.
pub const MOLD_SPLIT: &str = "doc.mold_split";
/// Read-only pull-direction draft-angle and undercut analysis on a solid body.
pub const OBSERVE_DRAFT_ANALYSIS: &str = "observe.draft_analysis";
/// `Sketch3D`-driven hollow pipe spool routing with minimum bend-radius enforcement.
pub const CREATE_PIPE_ROUTE: &str = "doc.create_pipe_route";
/// `Sketch3D`-driven multi-conductor wire harness routing with bundle sizing.
pub const CREATE_WIRE_HARNESS: &str = "doc.create_wire_harness";
/// Closed validated standard piping fitting (`Elbow`, `Tee`, or `Flange`) aligned to a 3D frame.
pub const ADD_ROUTING_FITTING: &str = "doc.add_routing_fitting";
/// Read-only pipe-spool BOM, wire cut list, fitting rollup, and clash/bend verification.
pub const OBSERVE_ROUTING_BOM: &str = "observe.routing_bom";
/// Variational bending-energy fairing of a NURBS curve under boundary locks and `delta_max`.
pub const FAIR_CURVE: &str = "doc.fair_curve";
/// Variational thin-plate fairing of a NURBS surface under boundary locks and `delta_max`.
pub const FAIR_SURFACE: &str = "doc.fair_surface";
/// G1/G2/G3 continuity matching of a NURBS surface boundary against an analytic or NURBS reference.
pub const MATCH_SURFACE: &str = "doc.match_surface";
/// Convert a Catmull-Clark quad Sub-D control cage into a watertight validated NURBS B-Rep body.
pub const SUBD_TO_NURBS: &str = "doc.subd_to_nurbs";
/// Extract a conforming quad Sub-D control cage from a NURBS or quad-patch B-Rep body.
pub const NURBS_TO_SUBD: &str = "doc.nurbs_to_subd";
/// Read-only G0/G1/G2/G3 continuity inspection across adjacent or inline surface boundaries.
pub const OBSERVE_SURFACE_CONTINUITY: &str = "observe.surface_continuity";

mod assembly;
pub mod cam_modal;
mod direct;
mod drawing;
mod features;
mod pmi_import;
mod sheet_metal;
mod sketch3d;
mod surfacing;
pub mod sweep_law;
mod validation;
mod verticals;
mod weldment;

pub use assembly::{
    DragDofParams, FitParams, ImportSubassemblyParams, LinkComponentParams, MateParams,
    ReloadLinksParams, RemoveMateParams, SetMateValueParams,
};
pub use cam_modal::{
    EXPORT_GCODE, ExportGcodeParams, GENERATE_TOOLPATH, GenerateToolpathParams, ModalMaterialParam,
    OBSERVE_CAM_VERIFY, OBSERVE_MODAL_ESTIMATE, ObserveCamVerifyParams, ObserveModalEstimateParams,
};
pub use direct::{
    ConcatenateSurfacesParams, DefeatureMode, DefeatureParams, DeleteFacesParams,
    ExtrudeToLimitParams, FillNSidedParams, FilletFaceToFaceParams, FilletTritangentParams,
    FilletVertexSetbackParams, HealParams, LimitKind, MoveFacesParams, NurbsCurveSpec,
    NurbsSurfaceSpec, OffsetFacesParams, PartitionKeepMode, PartitionParams, ReplaceFaceParams,
    ReplaceSurface, VertexEdgeSetbackParam, default_min_edge_length, default_sew_tolerance,
};
pub use drawing::{
    AddDrawingAnnotationParams, AddDrawingBalloonsParams, AddDrawingBreakParams,
    AddDrawingViewParams, AnnotationKind, BreakOrientationSpec, BreakStyleSpec,
    CreateDrawingSheetParams, DrawingViewKind, ExportDrawingSheetParams, SheetSizeSpec,
    ToleranceKind,
};
pub use features::{
    ActivateConfigurationParams, ChamferParams, CoilSpringEndStyle, CoilSpringParams,
    DatumAxisParams, DatumPlaneParams, DirectionRef, DraftParams, ExplicitPlane, FilletRadiusLaw,
    FilletVariableParams, LoftParams, LoftSectionSpec, MirrorParams, PatternCircularParams,
    PatternLinearParams, PlaneRef, RemoveConfigurationParams, SetConfigurationParams, SweepCurve,
    SweepParams, SweepPath, SweepSourceRecipe, default_pattern_angle, default_spring_active_coils,
    default_spring_free_length, default_spring_mean_diameter, default_spring_wire_diameter,
};
pub use pmi_import::{
    ADD_DATUM_FEATURE, ADD_FCF, AddDatumFeatureParams, AddFcfParams, DatumRefParam, IMPORT_DRAWING,
    ImportDrawingParams, OBSERVE_PMI_VALIDATE, ObservePmiValidateParams,
};
pub use sheet_metal::{
    ExportFlatPatternDxfParams, ObserveSheetMetalParams, SheetBaseFlangeParams,
    SheetCornerReliefParams, SheetEdgeFlangeParams,
};
pub use sketch3d::{
    CreateSketch3DParams, ObserveSketch3DParams, Sketch3DAddArcParams, Sketch3DAddLineParams,
    Sketch3DAddSplineParams, Sketch3DConstrainParams, Sketch3DConstraintSpec,
};
pub use surfacing::{
    AnalyticMatchSurfaceSpec, FairCurveParams, FairSurfaceParams, MatchReferenceSpec,
    MatchSurfaceParams, NurbsToSubdParams, ObserveSurfaceContinuityParams, SubdCageSpec,
    SubdCreaseSpec, SubdToNurbsParams,
};
pub use sweep_law::{CubicSplinePieces, SweepLaw};
pub use validation::{
    PLANES, boolean_word, dimension_kind, plane, validate_assembly, validate_partition,
    validate_record,
};
use validation::{
    validate_angle_tolerance, validate_chamfer, validate_concatenate_surfaces, validate_datum_axis,
    validate_datum_plane, validate_defeature, validate_delete_faces, validate_draft,
    validate_extrude_to_limit, validate_fill_n_sided, validate_fillet_face_to_face,
    validate_fillet_tritangent, validate_fillet_variable, validate_fillet_vertex_setback,
    validate_heal, validate_loft, validate_move_faces, validate_offset_faces,
    validate_replace_face, validate_sweep,
};
pub use verticals::{
    AddRoutingFittingParams, CreatePipeRouteParams, CreateWireHarnessParams, MoldShrinkageParams,
    MoldSplitParams, ObserveDraftAnalysisParams, ObserveRoutingBomParams,
};
pub use weldment::{
    CopeMemberParams, TrimMemberKind, TrimMemberParams, WeldMemberParams, validate_weld_callout,
};

/// The names this vocabulary states, which the registry is checked against.
///
/// Every command a design source writes as a statement is here: the vocabulary is the set of
/// sentences a source can state, and a command reachable only from a caller is not one of them.
pub const NAMES: &[&str] = &[
    CREATE_BODY,
    CREATE_PROFILE,
    BOOLEAN,
    CUT,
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
    /// Dimensions that drive the segments.
    #[serde(default)]
    pub dimensions: Vec<ProfileDimension>,
    /// References to upstream B-Rep edges, and the outline vertices their endpoints drive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projections: Vec<crate::sketch::ProfileProjection>,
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
    /// Signed offset along the plane normal.
    #[serde(default)]
    #[schemars(title = "At", range(min = -500.0, max = 500.0))]
    pub at: f64,
    #[serde(default)]
    pub name: Option<String>,
}
pub(super) fn is_false(value: &bool) -> bool {
    !*value
}

pub(super) fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

pub(super) fn is_one_f64(value: &f64) -> bool {
    (*value - 1.0).abs() <= f64::EPSILON
}

pub(super) fn default_full_turn() -> f64 {
    std::f64::consts::TAU
}

pub(super) fn default_end_scale() -> f64 {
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
    /// Optional semantic edge selector, mutually exclusive with `edges`/`edge_ids`/`seed_edge`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<EdgeSelector>,
}

impl FilletParams {
    /// Whether the requested options require the general edge blend.
    /// Otherwise the caller can try vertical edges first. Indexed edges
    /// still need to be checked against the body.
    pub fn requires_general_blend(&self) -> bool {
        self.seed_edge.is_some()
            || self.tangent_chain
            || self.edge_ids.is_some()
            || self.selector.is_some()
            || self.chordal_width.is_some()
            || self.overflow_mode.is_some()
            || self.keep_edges.is_some()
            || self.keep_edge_ids.is_some()
            || self.continuity == Some(BlendContinuityMode::G2)
    }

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
    Cut(CutBodiesParams),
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
    /// A constant-radius rolling-ball fillet between two faces.
    FilletFaceToFace(FilletFaceToFaceParams),
    /// A mixed-valence `N >= 3` vertex setback corner blend.
    FilletVertexSetback(FilletVertexSetbackParams),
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
            Command::Cut(_) => CUT,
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
            Command::FilletFaceToFace(_) => FILLET_FACE_TO_FACE,
            Command::FilletVertexSetback(_) => FILLET_VERTEX_SETBACK,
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
            Command::FilletFaceToFace(params) => Some(params.id.clone()),
            Command::FilletVertexSetback(params) => Some(params.id.clone()),
            _ => None,
        }
    }

    /// The parameters, as the record carries them.
    pub fn params(&self) -> serde_json::Value {
        match self {
            Command::CreateBody(params) => serde_json::to_value(params),
            Command::CreateProfile(params) => serde_json::to_value(params),
            Command::Boolean(params) => serde_json::to_value(params),
            Command::Cut(params) => serde_json::to_value(params),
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
            Command::FilletFaceToFace(params) => serde_json::to_value(params),
            Command::FilletVertexSetback(params) => serde_json::to_value(params),
            Command::ConcatenateSurfaces(params) => serde_json::to_value(params),
            Command::FillNSided(params) => serde_json::to_value(params),
            Command::Partition(params) => serde_json::to_value(params),
        }
        .unwrap_or(serde_json::Value::Null)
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
        Command::Boolean(params) => params.validate(),
        Command::Cut(params) => {
            if params.target.is_empty() || params.tool.is_empty() {
                return Err("a cut needs a target and a tool".into());
            }
            if params.target == params.tool {
                return Err("a body cannot be cut with itself".into());
            }
            Ok(())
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
            if (params.seed_edge.is_some()
                || params.tangent_chain
                || params.edge_ids.is_some()
                || params.selector.is_some())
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
                params.selector.as_ref(),
                params.chordal_width.is_some() || params.overflow_mode.is_some(),
            )?;
            validate_angle_tolerance(params.angle_tolerance)
        }
        Command::Dimension(params) => {
            dimension_kind(&params.kind)?;
            length("value", params.value, 0.05, 500.0)
        }
        Command::Shell(params) => validate_shell(params),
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
        Command::FilletFaceToFace(params) => validate_fillet_face_to_face(params),
        Command::FilletVertexSetback(params) => validate_fillet_vertex_setback(params),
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
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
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
    /// Optional explicit topology face entity IDs (`EntityId::value()`) to leave open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_ids: Option<Vec<u64>>,
    /// Optional semantic face selector for faces to leave open, mutually exclusive with `open`/`face_ids`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<FaceSelector>,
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

mod occurrence;
pub use occurrence::OccurrenceParams;

#[cfg(test)]
mod tests {
    use super::{BlendContinuityMode, FilletParams};

    #[test]
    fn fillet_options_determine_when_vertical_rounds_cannot_be_used() {
        let mut round = FilletParams::new("f1", None, 0.);
        assert!(!round.requires_general_blend());
        round.radius = 1.;
        round.edges = Some(vec![0]);
        round.continuity = Some(BlendContinuityMode::G1);
        assert!(!round.requires_general_blend());
        round.continuity = Some(BlendContinuityMode::G2);
        assert!(round.requires_general_blend());

        let mut chord = FilletParams::new("f1", None, 0.);
        chord.chordal_width = Some(1.);
        assert!(chord.requires_general_blend());
    }
}
