//! Builtin commands for Wave 4A Class-A variational fairing, G1/G2/G3 surface continuity
//! matching, Catmull-Clark Sub-D <-> NURBS conversion, and read-only continuity inspection.

use cadio_model::commands::{
    FAIR_CURVE, FAIR_SURFACE, FairCurveParams, FairSurfaceParams, MATCH_SURFACE,
    MatchSurfaceParams, NURBS_TO_SUBD, NurbsToSubdParams, OBSERVE_SURFACE_CONTINUITY,
    ObserveSurfaceContinuityParams, SUBD_TO_NURBS, SubdToNurbsParams,
};

use super::surfacing_ops::{
    FairCurveReply, FairSurfaceReply, MatchSurfaceReply, NurbsToSubdReply, SubdToNurbsReply,
    SurfaceContinuityObservation,
};
use super::*;

pub(super) fn commands(out: &mut Vec<Command>) {
    out.extend([
        command::<FairCurveParams, FairCurveReply>(
            FAIR_CURVE,
            "Variationally fair a NURBS curve minimizing bending energy under boundary locks and delta_max",
            "Fair Curve",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .fair_curve_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<FairSurfaceParams, FairSurfaceReply>(
            FAIR_SURFACE,
            "Variationally fair a NURBS surface or B-Rep face minimizing thin-plate energy under delta_max",
            "Fair Surface",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .fair_surface_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<MatchSurfaceParams, MatchSurfaceReply>(
            MATCH_SURFACE,
            "Match a NURBS surface or B-Rep face boundary to G1, G2, or G3 continuity against a reference",
            "Match Surface",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .match_surface_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<SubdToNurbsParams, SubdToNurbsReply>(
            SUBD_TO_NURBS,
            "Convert a Catmull-Clark quad Sub-D control cage into a watertight validated NURBS B-Rep body",
            "Sub-D to NURBS",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .subd_to_nurbs_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<NurbsToSubdParams, NurbsToSubdReply>(
            NURBS_TO_SUBD,
            "Extract a conforming quad Sub-D control cage from a NURBS B-Rep body",
            "NURBS to Sub-D",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .nurbs_to_subd_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<ObserveSurfaceContinuityParams, SurfaceContinuityObservation>(
            OBSERVE_SURFACE_CONTINUITY,
            "Measure read-only G0, G1, G2, and G3 continuity metrics across a surface or face boundary",
            "Surface Continuity",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .observe_surface_continuity(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
    ]);
}
