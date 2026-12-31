//! The typed design front end: a Rust source that lowers to the document program.
//!
//! A design is written as one function per part and one statement per feature, and every
//! feature carries the identity it declares. The types here make the illegal combinations
//! unexpressible — a length keeps its unit, an open outline does not extrude, and only a
//! checked design is exported — while lowering to the records the rest of the stack already
//! consumes.
//!
//! See `docs/adr/0022-a-design-is-a-rust-source.md` for the authored form and
//! `docs/adr/0023-a-rule-is-declared-and-evaluated.md` for rules and their answers.

pub mod anchor;
pub mod assembly;
pub mod assembly_advanced;
pub mod assembly_build;
pub mod body;
pub mod cache;
pub mod cam;
pub mod config;
pub mod custom_feature;
pub mod design;
pub mod dsl_tokens;
pub mod eval;
pub mod export;
pub mod interval;
pub mod lift;
pub mod manifest;
pub mod material;
pub mod mold;
pub mod outline;
pub mod part;
pub mod placement;
pub mod pmi;
pub mod preview;
pub mod routing;
pub mod rules;
pub mod selector;
pub mod sheet_metal;
pub mod sketch;
pub mod sketch3d;
pub mod source;
pub mod standard;
pub mod stdlib;
pub mod surfacing;
pub mod unit;
pub mod weldment;

pub use anchor::{Anchor, Axis, IntoAxisDir, IntoModelAxis, IntoOriginMm};
pub use assembly::{Assembly, BomRow, Fit, Mate, Occurrence};
pub use assembly_build::{
    AnchorRef, AssemblyBuilder, InstanceRef, IntoPartDef, PartDef, RevoluteJointBuilder,
    SliderJointBuilder, SubAssemblyRef,
};
pub use body::{Circle, Cylinder, Plate};
pub use cache::Build;
#[cfg(feature = "std-fs")]
pub use cache::Cache;
pub use cadio_exchange::ProfileImportReport;
pub use cadio_model::commands::{
    DefeatureMode, DirectionRef, ExplicitPlane, PlaneRef, ReplaceSurface, SweepCurve,
};
pub use cadio_model::commands::{SweepLaw, VertexEdgeSetbackParam};
pub use cadio_model::{
    AssemblyMate, Axis3D, CamProfile, CamSegment, DatumFeature, DatumGeometryKind, DatumRefEntry,
    EdgeSelector, FaceSelector, FairingBoundaryConstraint, MateDofKind, MateError, MateKind,
    MaterialCondition, PmiAnchor, PmiModel, PmiStandard, SemanticFeatureControlFrame,
    SemanticGdtKind, SolvedMateTree, SubdCage, SubdError, SurfaceBoundarySide,
    SurfaceContinuityOrder, SurfaceKindFilter, TopologyAnchor, WeldCallout, WeldKind, WeldStandard,
};
pub use cadio_model::{
    CamOperation, CamWorkPlane, FittingSpec, HarnessSpec, MoldBlockSpec, MoldSplitSpec, PipeSpec,
    RotaryConvention, ShrinkageSpec, ToolKind, ToolSpec, WireSpec,
};
pub use cam::{CamDesignError, CamSetup};
pub use config::{
    Configuration, ConfigurationBomRow, ConfigurationError, ConfigurationOutcome, PartMetrics,
    evaluate_configurations,
};
#[cfg(feature = "std-fs")]
pub use config::{ConfigurationExport, export_configurations};
pub use custom_feature::{CustomFeature, CustomFeatureError, CustomFeatureRegistry};
pub use design::{Duplicate, FeatureError, FeatureId, Finding, Outcome};
pub use dsl_tokens::{DslToken, DslTokenKind, tokenize_rust_dsl};
pub use eval::{
    AstBindingMap, AstOwnership, DeclaredParam, DslEvalError, EvaluatedDesign, eval_rust_dsl,
    eval_rust_dsl_with_overrides, rewrite_ast_binding, rewrite_param_literal,
};
pub use export::{Checked, ExportError};
pub use interval::Interval;
pub use lift::{LiftedDesign, LiftedLineLink, LiftedLiteralLink, UnliftedRecord, lift_document};
pub use manifest::{
    DESIGN_BIN, DESIGN_SOURCE, ExportFormat, Exports, FailOn, Manifest, ManifestError, design_bin,
    manifest_template, rename_entry,
};
pub use material::Material;
pub use mold::{Mold, MoldDesignError, MoldSplitBuilder};
pub use outline::{Closed, Open, OpenProfile, Profile, ProfileImportError};
pub use part::{
    BodyRef, CREATE_COIL_SPRING, CREATE_CYLINDER, CREATE_SLOT, CUT_HOLE, Confirmation, Feature,
    IntoDefeatureMode, IntoDirectionRef, IntoPlaneRef, IntoSweepPath, IntoSweepProfile,
    LoftSection, PLACE, Part, PartBuilder, REVOLVE, SET_CONSTRAINTS, SET_HIDDEN, SweepCurveExt,
    SweepOptions, SweepProfileInput, SweepSpineInput, TORUS, body_command,
};
pub use placement::Placement;
pub use pmi::{Datum, Fcf, PmiDesignError, PmiTargetSpec};
pub use preview::{
    PreviewBundle, PreviewError, PreviewFrame, PreviewInstance, PreviewMesh, PreviewParameter,
    PreviewPose, PreviewScene, placement_to_mat4,
};
pub use routing::{PipeRoute, RoutingDesignError, RoutingFitting, WireHarness};
pub use rules::{Context, Exit, Process, Refusal, Rule, Status};
pub use selector::{
    EdgeQuery, FaceQuery, edges, faces, format_edge_selector, format_face_selector,
};
pub use sheet_metal::{
    BaseFlangeSpec, BendDirection, BendLine, BendSpec, BendTableRow, CornerReliefKind,
    CornerReliefSpec, FlatPattern, FlatSegment, ReliefContour, ReliefEnd, ReliefKind, SheetMetal,
    SheetMetalError, SheetMetalModel,
};
pub use sketch::{
    ArcTarget, ConstraintBuilder, ConstraintKind, ExtrudedSketch, IntoMm, Plane, Sketch,
    SketchConstraint,
};
pub use sketch3d::{Sketch3D, Sketch3DDesignError, Sketch3DEntityOp, Sketch3DRef};
pub use source::{
    EditError, SourcePlacement, SourceStatement, append_feature, features, literal_ranges, locate,
    locate_statements, remove_feature, rename_identity, replace_literal, replace_literal_at,
};
pub use stdlib::{
    StdlibError, ball_bearing, hex_bolt, snap_cantilever, socket_head_cap_screw, t_slot_extrusion,
    washer,
};
pub use surfacing::{
    MatchReferenceBuilder, NurbsCurveBuilder, NurbsSurfaceBuilder, SubdCageBuilder,
    SurfacingDesignError,
};
pub use unit::{
    Angle, AngleExt, Centimetre, Inch, IntoDeg, Length, LengthExt, Metre, Millimetre, Unit,
    centimetres, deg, inches, metres, mm, rad,
};
pub use weldment::{JointKind, MemberRef, Weldment, WeldmentBuilder};

/// Ergonomic imports for authoring `cadio-design` parts and assemblies.
pub mod prelude {
    pub use crate::anchor::{Anchor, Axis, IntoAxisDir, IntoModelAxis, IntoOriginMm};
    pub use crate::assembly::{Assembly, BomRow, Fit, Mate, Occurrence};
    pub use crate::assembly_build::{
        AnchorRef, AssemblyBuilder, InstanceRef, IntoPartDef, PartDef, RevoluteJointBuilder,
        SliderJointBuilder, SubAssemblyRef,
    };
    pub use crate::cam::{CamDesignError, CamSetup};
    pub use crate::material::Material;
    pub use crate::mold::{Mold, MoldDesignError, MoldSplitBuilder};
    pub use crate::outline::{Profile, ProfileImportError};
    pub use crate::part::{BodyRef, Part, PartBuilder, SweepCurveExt};
    pub use crate::placement::Placement;
    pub use crate::pmi::{Datum, Fcf, PmiDesignError, PmiTargetSpec};
    pub use crate::routing::{PipeRoute, RoutingDesignError, RoutingFitting, WireHarness};
    pub use crate::rules::{Process, Rule};
    pub use crate::selector::{EdgeQuery, FaceQuery, edges, faces};
    pub use crate::sheet_metal::{
        BendDirection, CornerReliefKind, CornerReliefSpec, ReliefEnd, ReliefKind, SheetMetal,
        SheetMetalError,
    };
    pub use crate::sketch::{IntoMm, Plane, Sketch};
    pub use crate::sketch3d::{Sketch3D, Sketch3DDesignError, Sketch3DRef};
    pub use crate::standard::{CoilSpringBuilder, SpringEndStyle, compression_spring};
    pub use crate::surfacing::{
        MatchReferenceBuilder, NurbsCurveBuilder, NurbsSurfaceBuilder, SubdCageBuilder,
        SurfacingDesignError,
    };
    pub use crate::unit::{
        Angle, AngleExt, IntoDeg, Length, LengthExt, centimetres, deg, inches, metres, mm, rad,
    };
    pub use crate::weldment::{JointKind, MemberRef, Weldment, WeldmentBuilder};
    pub use cadio_exchange::ProfileImportReport;
    pub use cadio_model::commands::SweepCurve;
    pub use cadio_model::{
        Axis3D, CamOperation, CamProfile, CamSegment, CamWorkPlane, DatumFeature,
        DatumGeometryKind, DatumRefEntry, FairingBoundaryConstraint, MateKind, MaterialCondition,
        PmiAnchor, PmiModel, PmiStandard, RotaryConvention, SemanticFeatureControlFrame,
        SemanticGdtKind, SubdCage, SubdError, SurfaceBoundarySide, SurfaceContinuityOrder,
        ToolKind, ToolSpec, TopologyAnchor, WeldCallout, WeldKind, WeldStandard,
    };
    pub use cadio_model::{
        FittingSpec, HarnessSpec, MoldBlockSpec, MoldSplitSpec, PipeSpec, ShrinkageSpec, WireSpec,
    };
}

use cadio_model::{Document, DocumentId, Record};

/// Emit one document program from a project's parts.
///
/// Records from every part share one program, and each carries the identity its part
/// qualifies, so an occurrence and a check result quote one string for one feature.
pub fn emit(parts: &[Part], manifest: &Manifest) -> Document {
    let mut document = Document::new(
        DocumentId::new(&manifest.name)
            .unwrap_or_else(|e| panic!("invalid project document id `{}`: {e}", manifest.name)),
        manifest.name.clone(),
        manifest.units,
    );
    for part in parts {
        for (name, expr) in part.parameters() {
            document.parameters.insert(name.clone(), expr.clone());
        }
        for (target, expr) in part.bindings() {
            document.bindings.insert(target.clone(), expr.clone());
        }
        document
            .custom_features
            .extend(part.custom_features().iter().cloned());
        for (entity, material) in part.entity_materials() {
            document
                .entity_materials
                .insert(entity.clone(), material.clone());
        }
        for record in part.lower() {
            document.push(record);
        }
    }
    if !document.parameters.is_empty() || !document.bindings.is_empty() {
        let _ = document.resolve_bindings();
    }
    document
}

/// The document a project's parts and assemblies lower to.
///
/// The parts' records come first, because an occurrence names a definition the program has
/// already stated; the assemblies then write where each instance sits and how two parts fit.
pub fn emit_with_assemblies(
    parts: &[Part],
    assemblies: &[Assembly],
    manifest: &Manifest,
) -> Result<Document, String> {
    manifest.validate_entries(parts, assemblies)?;
    let mut document = emit(parts, manifest);
    let placements = part_placements(parts);
    emit_assemblies_into(
        &mut document,
        assemblies,
        &|name| definition_of(parts, name),
        &placements,
    )?;
    Ok(document)
}

/// The non-origin local placement each part defines, keyed by part name.
pub(crate) fn part_placements(parts: &[Part]) -> std::collections::BTreeMap<String, Placement> {
    parts
        .iter()
        .filter_map(|part| {
            let placement = part.placement();
            (placement != Placement::origin()).then(|| (part.name().to_owned(), placement))
        })
        .collect()
}

/// An in-place edit changes its target. Its own statement ID never creates a body.
pub(crate) fn definition_of_part(part: &Part) -> Option<String> {
    part.features()
        .iter()
        .rfind(|feature| {
            !matches!(
                feature.command.as_str(),
                cadio_model::commands::DIMENSION
                    | cadio_model::commands::DATUM_PLANE
                    | cadio_model::commands::DATUM_AXIS
                    | cadio_model::commands::CREATE_SKETCH_3D
                    | cadio_model::commands::SKETCH3D_ADD_LINE
                    | cadio_model::commands::SKETCH3D_ADD_ARC
                    | cadio_model::commands::SKETCH3D_ADD_SPLINE
                    | cadio_model::commands::SKETCH3D_CONSTRAIN
                    | cadio_model::commands::ADD_DATUM_FEATURE
                    | cadio_model::commands::ADD_FCF
                    | cadio_model::commands::GENERATE_TOOLPATH
                    | SET_CONSTRAINTS
                    | SET_HIDDEN
            )
        })
        .map(|feature| {
            feature
                .target
                .clone()
                .unwrap_or_else(|| feature.id.qualified())
        })
}

fn definition_of(parts: &[Part], name: &str) -> Option<String> {
    parts
        .iter()
        .filter(|part| part.name() == name)
        .find_map(definition_of_part)
}

pub(crate) fn emit_assemblies_into(
    document: &mut Document,
    assemblies: &[Assembly],
    definition_of: &dyn Fn(&str) -> Option<String>,
    part_placements: &std::collections::BTreeMap<String, Placement>,
) -> Result<(), String> {
    // A nested assembly is expanded here: the program states where each leaf instance sits, with
    // every parent's placement and declared mate composed, so a replay and a check read one level
    // of instances.
    let solved = Assembly::try_solve_leaves_with_part_placements(assemblies, part_placements)?;
    for leaf in solved.leaves {
        document.push(leaf.record(assemblies, definition_of(&leaf.definition))?);
    }
    for (assembly, rules) in assemblies.iter().zip(&solved.rules) {
        for (index, (_, fit)) in rules.fits.iter().enumerate() {
            let params = fit.params(definition_of);
            document.push(
                Record::new(
                    format!("{}/fit#{index}", assembly.name()),
                    cadio_model::commands::FIT,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(fit.at().clone()),
            );
        }
    }
    for (assembly, rules) in assemblies.iter().zip(&solved.rules) {
        for (index, (_, mate)) in rules.mates.iter().enumerate() {
            let params = cadio_model::commands::MateParams {
                id: mate.id.clone(),
                parent: mate.parent.clone(),
                child: mate.child.clone(),
                kind: mate.kind.clone(),
            };
            document.push(
                Record::new(
                    format!("{}/mate#{index}", assembly.name()),
                    cadio_model::commands::MATE,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(mate.at().clone()),
            );
        }
    }
    Ok(())
}
