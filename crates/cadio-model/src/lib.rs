//! Shared engineering model contracts for Cadio.
//!
//! This crate owns neutral document, geometry, topology, Drawing, units, identity,
//! provenance, and capability descriptions. It depends on no other Cadio crate.
//! Model types are added with their first behavioural test. The persisted
//! document is the first: it records a program of typed commands and the
//! identities they resolved to, without storing any display geometry.

pub mod cam;
pub mod commands;
pub mod curve;
pub mod custom_feature;
pub mod diff;
pub mod document;
pub mod drawing;
pub mod drawing_import;
pub mod drawing_polish;
pub mod expression;
pub mod geometry;
pub mod mate;
pub mod mate_advanced;
pub mod merge;
pub mod mold;
pub mod nurbs;
pub mod occurrence;
pub mod orientation;
pub mod pcurve;
pub mod plane;
pub mod pmi;
pub mod routing;
pub mod selector;
pub mod sheet_metal;
pub mod sketch;
pub mod sketch3d;
pub mod subd;
pub mod surface;
pub mod tolerance;
pub mod topology;
pub mod transform;
pub mod weldment;

pub mod index;

#[cfg(kani)]
mod kani_proofs;

pub use cam::{
    CamOperation, CamUnit, CamVerificationSummary, CamWorkPlane, DEFAULT_GOUGE_TOLERANCE_MM,
    DEFAULT_SAFE_Z_MM, RotaryAngles, RotaryConvention, ToolKind, ToolSpec, Toolpath, ToolpathMove,
};
pub use commands::SweepLaw;
pub use curve::CurveDef;
pub use custom_feature::{
    CustomFeatureInstance, CustomFeatureParam, CustomFeatureParamError, CustomFeatureParamKind,
    CustomFeatureSchema, is_valid_custom_feature_id, is_valid_custom_feature_type_id,
};
pub use diff::{DiffError, DocumentDiff, ParameterChange, diff};
pub use document::{
    AnchorCurveKind, AnchorKind, AnchorSurfaceKind, Configuration, Digest, Document, DocumentError,
    DocumentId, Record, SCHEMA, SignatureAnchor, SourceLocation, Unit,
};
pub use drawing::{
    AnnotationGeometry, AssociativeTarget, BreakInterval, BreakOrientation, BreakStyle,
    BreakViewSpec, DatumSymbol, DetailCrop, DrawingAnnotation, DrawingError, DrawingSheet,
    DrawingViewSpec, FeatureId, LinetypeSemantic, Placement, SheetSize, StandardView,
    ToleranceSpec,
};
pub use drawing_import::{
    DrawingImportError, DrawingImportReport, ImportedCallout, ImportedCurve2D, ImportedDimension,
    ImportedDrawingContent, ImportedDrawingEntity, ImportedDrawingFormat, ImportedLayer,
    ImportedTextNote, ImportedTitleBlock, UnmappedDrawingEntity,
};
pub use expression::{
    ExpressionError, apply_binding, evaluate_expression, evaluate_parameters, is_valid_identifier,
    parse_binding_target, referenced_identifiers,
};
pub use geometry::{Axis, Point2, Point3, Vector2, Vector3};
pub use index::BodyIndex;
pub use mate::{
    AssemblyMate, MateDofKind, MateError, MateKind, SolvedMateInfo, SolvedMateTree, TopologyAnchor,
    WorldFrame, anchor_world_frame, apply_mate_value, solve_mate_tree,
};
pub use mate_advanced::{CamProfile, CamSegment, validate_advanced_mate_kind};
pub use mold::{
    DraftAnalysisReport, DraftClassification, FaceDraftEntry, MoldBlockSpec, MoldSide,
    MoldSplitSpec, ShrinkageSpec, default_min_draft_angle_deg, default_pull_direction,
    validate_min_draft_angle, validate_pull_direction,
};
pub use nurbs::{NurbsCurve, NurbsError, NurbsSurface};
pub use occurrence::{
    AssemblyFrame, DocumentLink, ExternalLink, Occurrence, OccurrenceError, OccurrencePlacement,
    SourceError, SourceFileKind, SourcePath, SubassemblyRef, content_digest, external_cycle,
    is_content_digest,
};
pub use pcurve::{NurbsCurve2, PCurve};
pub use plane::Plane;
pub use pmi::{
    DatumFeature, DatumGeometryKind, DatumRefEntry, MaterialCondition, PmiAnchor, PmiError,
    PmiModel, PmiStandard, SemanticFeatureControlFrame, SemanticGdtKind, format_pmi_number,
};
pub use routing::{
    BendViolationEntry, FittingBomRow, FittingSpec, HarnessBomRow, HarnessSpec, PipeSpec,
    PipeSpoolBomRow, RoutingBomReport, RoutingClashEntry, WireCutListRow, WireSpec,
};
pub use selector::{EdgeSelector, FaceSelector, SurfaceKindFilter};
pub use sheet_metal::{
    BaseFlangeSpec, BendDirection, BendSpec, BendTableRow, CornerReliefKind, CornerReliefSpec,
    DEFAULT_INSIDE_RADIUS_MM, DEFAULT_K_FACTOR, ReliefEnd, SheetMetalModel,
};
pub use sketch::{Profile, ProfileError, ProjectedEdgeLink, Segment, SketchSpline, Turn};
pub use sketch3d::{
    Arc3DGeometry, Axis3D, Sketch3D, Sketch3DConstraint, Sketch3DEntity, Sketch3DEntityId,
    Sketch3DError, Sketch3DPointId, Sketch3DSolveStatus, Sketch3DSolveSummary,
    compute_arc3d_geometry,
};
pub use subd::{
    FairingBoundaryConstraint, SubdCage, SubdError, SurfaceBoundarySide, SurfaceContinuityOrder,
};
pub use surface::SurfaceDef;
pub use tolerance::Tolerance;
pub use topology::{
    Body, BodyId, BodyKind, Builder, Coedge, CurveRef, Domain, Edge, EdgeId, EntityId, Face,
    FaceId, Loop, Sense, Shell, SolidBoundary, SurfaceRef, Sweep, TopologyChange, TopologyJournal,
    Vertex, VertexId,
};
pub use weldment::{WeldCallout, WeldKind, WeldStandard};
