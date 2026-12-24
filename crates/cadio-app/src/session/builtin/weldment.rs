//! Builtin commands for structural weldment members, trimming, coping, weld callouts,
//! and deterministic cut-list reporting.

use cadio_model::WeldCallout;
use cadio_model::commands::{
    COPE_MEMBER, CopeMemberParams, TRIM_MEMBER, TrimMemberParams, WELD_CALLOUT, WELD_MEMBER,
    WeldMemberParams,
};

use super::super::weldment::CutListResult;
use super::*;

pub fn commands(out: &mut Vec<Command>) {
    out.extend([
        command::<WeldMemberParams, FeatureInfo>(
            WELD_MEMBER,
            "Create a structural weldment member along a 3D centerline",
            "Weld Member",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_weld_member(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<TrimMemberParams, FeatureInfo>(
            TRIM_MEMBER,
            "Trim a structural member with a miter or butt plane",
            "Trim Member",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .trim_member(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<CopeMemberParams, FeatureInfo>(
            COPE_MEMBER,
            "Saddle-cope a secondary structural member against a curved primary member",
            "Cope Member",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .cope_member(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<WeldCallout, WeldCallout>(
            WELD_CALLOUT,
            "Attach a standards-based weld symbol callout (AWS A2.4 / ISO 2553)",
            "Weld Callout",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .add_weld_callout(params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<NoParams, CutListResult>(
            "observe.cut_list",
            "Observe the deterministic structural weldment cut list and stock totals",
            "Cut List",
            Group::Observe,
            None,
            |ctx, _| Ok(ctx.session.cut_list()),
        )
        .off_tile(),
    ]);
}
