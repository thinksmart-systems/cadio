//! Builtin commands for Constrained 3D Sketch (`doc.create_sketch_3d`,
//! `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`,
//! and read-only `observe.sketch_3d`).

use cadio_model::commands::{
    CREATE_SKETCH_3D, CreateSketch3DParams, OBSERVE_SKETCH_3D, ObserveSketch3DParams,
    SKETCH3D_ADD_ARC, SKETCH3D_ADD_LINE, SKETCH3D_ADD_SPLINE, SKETCH3D_CONSTRAIN,
    Sketch3DAddArcParams, Sketch3DAddLineParams, Sketch3DAddSplineParams, Sketch3DConstrainParams,
};

use super::super::sketch3d::{Sketch3DAddResult, Sketch3DConstrainResult, Sketch3DObservation};
use super::*;

pub(super) fn commands(out: &mut Vec<Command>) {
    out.extend([
        command::<CreateSketch3DParams, FeatureInfo>(
            CREATE_SKETCH_3D,
            "Create a constrained 3D sketch container for spatial sweeps, tubes, and weldments",
            "3D Sketch",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_sketch_3d(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<Sketch3DAddLineParams, Sketch3DAddResult>(
            SKETCH3D_ADD_LINE,
            "Add a straight 3D line segment to a 3D sketch",
            "3D Line",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .sketch3d_add_line(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<Sketch3DAddArcParams, Sketch3DAddResult>(
            SKETCH3D_ADD_ARC,
            "Add a 3-point 3D circular arc to a 3D sketch",
            "3D Arc",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .sketch3d_add_arc(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<Sketch3DAddSplineParams, Sketch3DAddResult>(
            SKETCH3D_ADD_SPLINE,
            "Add a 3D B-spline curve to a 3D sketch",
            "3D Spline",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .sketch3d_add_spline(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<Sketch3DConstrainParams, Sketch3DConstrainResult>(
            SKETCH3D_CONSTRAIN,
            "Apply and solve 3D geometric constraints on a 3D sketch atomically",
            "3D Constrain",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .sketch3d_constrain(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<ObserveSketch3DParams, Sketch3DObservation>(
            OBSERVE_SKETCH_3D,
            "Inspect a 3D sketch's solved coordinates, entities, DOF, rank, and constraint status",
            "Inspect 3D Sketch",
            Group::Observe,
            None,
            |ctx, params| {
                params.validate().map_err(CommandError::Refused)?;
                ctx.session
                    .observe_sketch_3d(params.id.as_deref())
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
    ]);
}
