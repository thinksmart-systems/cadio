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

pub mod assembly;
pub mod body;
pub mod cache;
pub mod config;
pub mod design;
pub mod dsl_tokens;
pub mod eval;
pub mod export;
pub mod interval;
pub mod lift;
pub mod manifest;
pub mod outline;
pub mod part;
pub mod placement;
pub mod rules;
pub mod sketch;
pub mod source;
pub mod stdlib;
pub mod unit;

pub use assembly::{Assembly, BomRow, Fit, Mate, Occurrence};
pub use body::{Circle, Cylinder, Plate};
pub use cache::{Build, Cache};
pub use cadio_model::commands::{
    DefeatureMode, DirectionRef, ExplicitPlane, PlaneRef, ReplaceSurface, SweepCurve,
};
pub use cadio_model::{
    AssemblyMate, MateDofKind, MateError, MateKind, SolvedMateTree, TopologyAnchor,
};
pub use config::{
    Configuration, ConfigurationBomRow, ConfigurationError, ConfigurationExport,
    ConfigurationOutcome, PartMetrics, evaluate_configurations, export_configurations,
};
pub use design::{Duplicate, FeatureError, FeatureId, Finding, Outcome};
pub use dsl_tokens::{DslToken, DslTokenKind, tokenize_rust_dsl};
pub use eval::{
    AstBindingMap, AstOwnership, DslEvalError, EvaluatedDesign, eval_rust_dsl,
    eval_rust_dsl_with_overrides, rewrite_ast_binding,
};
pub use export::{Checked, ExportError};
pub use interval::Interval;
pub use lift::{LiftedDesign, LiftedLineLink, LiftedLiteralLink, UnliftedRecord, lift_document};
pub use manifest::{
    DESIGN_BIN, DESIGN_SOURCE, ExportFormat, Exports, FailOn, Manifest, ManifestError, design_bin,
    manifest_template, rename_entry,
};
pub use outline::{Closed, Open, OpenProfile, Profile};
pub use part::{
    CREATE_CYLINDER, CREATE_SLOT, CUT_HOLE, Confirmation, Feature, IntoDefeatureMode,
    IntoDirectionRef, IntoPlaneRef, IntoSweepPath, LoftSection, PLACE, Part, REVOLVE,
    SET_CONSTRAINTS, SET_HIDDEN, SweepOptions, SweepSpineInput, body_command,
};
pub use placement::Placement;
pub use rules::{Context, Exit, Refusal, Rule, Status};
pub use sketch::{
    ArcTarget, ConstraintBuilder, ConstraintKind, ExtrudedSketch, IntoMm, Plane, Sketch,
    SketchConstraint,
};
pub use source::{
    EditError, SourcePlacement, SourceStatement, append_feature, features, literal_ranges, locate,
    locate_statements, remove_feature, rename_identity, replace_literal, replace_literal_at,
};
pub use stdlib::{
    StdlibError, ball_bearing, hex_bolt, snap_cantilever, socket_head_cap_screw, t_slot_extrusion,
    washer,
};
pub use unit::{
    Centimetre, Inch, Length, Metre, Millimetre, Unit, centimetres, inches, metres, mm,
};

use cadio_model::{Document, DocumentId, Record};

/// Emit one document program from a project's parts.
///
/// Records from every part share one program, and each carries the identity its part
/// qualifies, so an occurrence and a check result quote one string for one feature.
pub fn emit(parts: &[Part], manifest: &Manifest) -> Document {
    emit_with_assemblies(parts, &[], manifest)
}

/// The document a project's parts and assemblies lower to.
///
/// The parts' records come first, because an occurrence names a definition the program has
/// already stated; the assemblies then write where each instance sits and how two parts fit.
pub fn emit_with_assemblies(
    parts: &[Part],
    assemblies: &[Assembly],
    manifest: &Manifest,
) -> Document {
    let mut document = Document::new(
        DocumentId::new(&manifest.name).expect("a project name is a document id"),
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
        for record in part.lower() {
            document.push(record);
        }
    }
    emit_assemblies_into(&mut document, assemblies, &|name| {
        definition_of(parts, name)
    });
    if !document.parameters.is_empty() || !document.bindings.is_empty() {
        let _ = document.resolve_bindings();
    }
    document
}

/// An in-place edit changes its target. Its own statement ID never creates a body.
fn definition_of(parts: &[Part], name: &str) -> Option<String> {
    parts
        .iter()
        .filter(|part| part.name() == name)
        .flat_map(|part| part.features().iter())
        .rfind(|feature| {
            !matches!(
                feature.command.as_str(),
                cadio_model::commands::DIMENSION
                    | cadio_model::commands::DATUM_PLANE
                    | cadio_model::commands::DATUM_AXIS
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

pub(crate) fn emit_assemblies_into(
    document: &mut Document,
    assemblies: &[Assembly],
    definition_of: &dyn Fn(&str) -> Option<String>,
) {
    // A nested assembly is expanded here: the program states where each leaf instance sits, with
    // every parent's placement and declared mate composed, so a replay and a check read one level
    // of instances.
    for leaf in Assembly::leaves(assemblies) {
        let occurrence = cadio_model::commands::OccurrenceParams {
            definition: leaf.definition.clone(),
            x: leaf.placement.offset()[0],
            y: leaf.placement.offset()[1],
            z: leaf.placement.offset()[2],
            spin: leaf.placement.turn(),
            tilt: leaf.placement.tilt(),
            roll: leaf.placement.roll(),
            quantity: i64::from(leaf.quantity),
            unit: None,
        };
        let mut params = serde_json::to_value(occurrence).unwrap_or(serde_json::Value::Null);
        if let Some(resolved) = definition_of(&leaf.definition)
            && let Some(slot) = params.get_mut("definition")
        {
            *slot = serde_json::Value::from(resolved);
        }
        document.push(
            Record::new(leaf.id.clone(), cadio_model::commands::OCCURRENCE, params)
                .at(leaf.at.clone()),
        );
    }
    for assembly in assemblies {
        for (index, fit) in assembly.fits().iter().enumerate() {
            let params = cadio_model::commands::FitParams {
                a: fit.a.clone(),
                b: fit.b.clone(),
                declared: fit.declared,
                tolerance: fit.tolerance,
            };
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
    for assembly in assemblies {
        for (index, mate) in assembly.mates().iter().enumerate() {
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
}
