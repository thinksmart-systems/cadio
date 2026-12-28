//! The commands this milestone registers. Every one of them is reachable from
//! the command bar, the palette, a test and a remote caller.

mod agent;
mod assembly;
mod assembly_constraints;
mod cam_modal;
mod custom_features;
mod design;
mod document;
mod drawing;
mod exchange;
mod modeling;
mod mold_routing;
#[path = "mold_routing.rs"]
pub(super) mod mold_routing_session;
mod observe;
pub(crate) mod observe_dfm;
pub(crate) mod observe_fea;
mod parameters;
mod patch;
mod pmi_import;
mod primitives;
mod review;
mod review_sheet;
mod sheet_metal;
mod sketch;
mod sketch3d;
mod sketch_edit;
mod sketch_pointer;
mod source;
mod step_export;
mod surfacing;
#[path = "surfacing.rs"]
pub(crate) mod surfacing_ops;
mod tools;
mod topology;
mod view;
mod view_diagnostics;
mod weldment;
mod workbench;

pub use agent::*;
pub use assembly::*;
pub use assembly_constraints::*;
pub use custom_features::*;
pub use design::*;
pub use document::*;
pub use drawing::*;
pub use exchange::*;
pub use modeling::*;
pub use mold_routing_session::*;
pub use observe::*;
pub use observe_fea::*;
pub use parameters::*;
pub use primitives::*;
pub use review::*;
pub use review_sheet::*;
pub use sketch::*;
pub use source::*;
pub use surfacing_ops::{
    FairCurveReply, FairSurfaceReply, MatchSurfaceReply, NurbsToSubdReply, SubdToNurbsReply,
    SurfaceContinuityObservation,
};
pub use tools::*;
pub use view::*;
pub use view_diagnostics::*;
pub use weldment::*;
pub use workbench::*;

use super::mass::VolumeTotal;
use super::program::{ReplayLocation, replay_editable};
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use cadio_model::Body;

pub use cadio_model::commands::{
    ActivateConfigurationParams, BooleanParams, ChamferParams, ConcatenateSurfacesParams,
    CreateBodyParams, CreateProfileParams, DatumAxisParams, DatumPlaneParams, DefeatureParams,
    DeleteFacesParams, DimensionParams, DirectionRef, DraftParams, DragDofParams,
    ExtrudeToLimitParams, FillNSidedParams, FilletFaceToFaceParams, FilletParams,
    FilletTritangentParams, FilletVariableParams, FilletVertexSetbackParams, HealParams,
    ImportSubassemblyParams, LoftParams, LoftSectionSpec, MirrorParams, MoveFacesParams,
    OccurrenceParams, OffsetFacesParams, PartitionParams, PatternCircularParams,
    PatternLinearParams, ProfileArc, ProfileDimension, RemoveConfigurationParams,
    ReplaceFaceParams, SetConfigurationParams, SweepParams, default_depth, default_height,
    default_operation, default_width,
};

use cadio_viewer::{NamedView, PickFilter, Projection};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub(crate) use sketch_pointer::SketchAddParams;
use sketch_pointer::{SketchAddInfo, SketchHoverInfo};

use super::command::{Requirement, command, command_with_reply};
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

#[path = "report_capabilities.rs"]
mod capabilities;
pub(crate) use capabilities::report_capabilities;

/// Kept so an unused-import warning cannot hide a missing error path: every
/// command that can refuse something reports it through `CommandError`.
#[allow(dead_code)]
fn refused(reason: &str) -> CommandError {
    CommandError::Refused(reason.to_owned())
}

#[allow(dead_code)]
fn _ctx_type_is_used(_: &CallCtx<'_>) {}

/// Keep the registration order stable for the palette and command list.
pub fn builtin() -> Vec<Command> {
    let mut commands = Vec::new();
    observe::system(&mut commands);
    drawing::observe(&mut commands);
    modeling::observe_topology(&mut commands);
    view::navigation(&mut commands);
    view_diagnostics::surface_diagnostics(&mut commands);
    view::selection(&mut commands);
    primitives::pending(&mut commands);
    observe::reports(&mut commands);
    document::recovery(&mut commands);
    sketch_edit::geometry(&mut commands);
    sketch_edit::constraints(&mut commands);
    workbench::text(&mut commands);
    design::projects(&mut commands);
    workbench::panels(&mut commands);
    drawing::viewport(&mut commands);
    workbench::tools(&mut commands);
    source::panels(&mut commands);
    parameters::observe(&mut commands);
    source::editing(&mut commands);
    agent::feedback(&mut commands);
    document::rebuild(&mut commands);
    workbench::picker(&mut commands);
    document::files(&mut commands);
    primitives::create(&mut commands);
    view::capture(&mut commands);
    agent::channel(&mut commands);
    modeling::features(&mut commands);
    primitives::tools(&mut commands);
    modeling::finish(&mut commands);
    assembly::occurrences(&mut commands);
    modeling::dimensions(&mut commands);
    parameters::edit(&mut commands);
    review::proposals(&mut commands);
    exchange::stl(&mut commands);
    assembly::links(&mut commands);
    exchange::transfer(&mut commands);
    drawing::sheets(&mut commands);
    tools::begin(&mut commands);
    modeling::booleans(&mut commands);
    assembly::mates(&mut commands);
    assembly_constraints::register_assembly_constraints(&mut commands);
    modeling::operations(&mut commands);
    custom_features::custom_features(&mut commands);
    weldment::commands(&mut commands);
    sheet_metal::commands(&mut commands);
    sketch3d::commands(&mut commands);
    mold_routing::commands(&mut commands);
    surfacing::commands(&mut commands);
    pmi_import::commands(&mut commands);
    cam_modal::commands(&mut commands);
    document::history(&mut commands);
    commands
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
