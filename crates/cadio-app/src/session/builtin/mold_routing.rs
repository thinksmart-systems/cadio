//! Builtin commands for Wave 4B Vertical Manufacturing Workbenches:
//! - Mold & Castings (`doc.mold_shrinkage`, `doc.mold_split`, read-only `observe.draft_analysis`)
//! - `Sketch3D`-based Piping & Wire Routing (`doc.create_pipe_route`, `doc.create_wire_harness`,
//!   `doc.add_routing_fitting`, read-only `observe.routing_bom`).

use cadio_model::RoutingBomReport;
use cadio_model::commands::{
    ADD_ROUTING_FITTING, AddRoutingFittingParams, CREATE_PIPE_ROUTE, CREATE_WIRE_HARNESS,
    CreatePipeRouteParams, CreateWireHarnessParams, MOLD_SHRINKAGE, MOLD_SPLIT,
    MoldShrinkageParams, MoldSplitParams, OBSERVE_DRAFT_ANALYSIS, OBSERVE_ROUTING_BOM,
    ObserveDraftAnalysisParams, ObserveRoutingBomParams,
};

use super::mold_routing_session::{
    DraftAnalysisObservation, MoldShrinkageResult, MoldSplitResult, PipeRouteCreatedResult,
    RoutingFittingCreatedResult, WireHarnessCreatedResult,
};
use super::*;

pub(super) fn commands(out: &mut Vec<Command>) {
    out.extend([
        command::<MoldShrinkageParams, MoldShrinkageResult>(
            MOLD_SHRINKAGE,
            "Apply isotropic or anisotropic thermal shrinkage compensation to a solid body",
            "Mold Shrinkage",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .mold_shrinkage(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<MoldSplitParams, MoldSplitResult>(
            MOLD_SPLIT,
            "Split an enclosing mold block around a part into watertight core and cavity solids",
            "Mold Split",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .mold_split(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<ObserveDraftAnalysisParams, DraftAnalysisObservation>(
            OBSERVE_DRAFT_ANALYSIS,
            "Inspect exact pull-direction draft angles and geometric ray-undercuts on a solid body",
            "Draft Analysis",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .observe_draft_analysis(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<CreatePipeRouteParams, PipeRouteCreatedResult>(
            CREATE_PIPE_ROUTE,
            "Route a validated hollow circular pipe spool along a solved 3D sketch centerline",
            "Pipe Route",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .create_pipe_route(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<CreateWireHarnessParams, WireHarnessCreatedResult>(
            CREATE_WIRE_HARNESS,
            "Route a multi-conductor wire harness with circle-packed bundle sizing along a 3D sketch",
            "Wire Harness",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .create_wire_harness(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<AddRoutingFittingParams, RoutingFittingCreatedResult>(
            ADD_ROUTING_FITTING,
            "Place a closed validated Elbow, Tee, or Flange piping fitting on a 3D junction frame",
            "Routing Fitting",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .add_routing_fitting(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<ObserveRoutingBomParams, RoutingBomReport>(
            OBSERVE_ROUTING_BOM,
            "Inspect pipe-spool lengths, fitting counts, wire cut lists, bundle diameters, and clash/bend status",
            "Routing BOM",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .observe_routing_bom(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
    ]);
}
