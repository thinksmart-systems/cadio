use super::*;
use cadio_model::commands::recipe::{self, default_hole_radius, default_reach};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CylinderParams {
    #[serde(default = "default_radius")]
    #[schemars(title = "Radius", range(min = 0.05, max = 100.0))]
    pub radius: f64,
    #[serde(default = "default_height_along")]
    #[schemars(title = "Height", range(min = 0.05, max = 200.0))]
    pub height: f64,
    #[serde(default)]
    pub name: Option<String>,
}

/// A solid ring torus centred at the origin about Z.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TorusParams {
    #[serde(default = "default_major_radius")]
    #[schemars(title = "Major radius", range(min = 0.05, max = 200.0))]
    pub major_radius: f64,
    #[serde(default = "default_minor_radius")]
    #[schemars(title = "Minor radius", range(min = 0.05, max = 100.0))]
    pub minor_radius: f64,
    #[serde(default)]
    #[schemars(title = "Inner radius", range(min = 0.01, max = 99.9))]
    pub inner_radius: Option<f64>,
    #[serde(default)]
    pub name: Option<String>,
}

fn default_major_radius() -> f64 {
    10.0
}

fn default_minor_radius() -> f64 {
    2.0
}

/// A slot: a rounded profile, the first shape with arcs in its boundary.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlotParams {
    #[serde(default = "default_slot_length")]
    #[schemars(title = "Length", range(min = 0.1, max = 500.0))]
    pub length: f64,
    #[serde(default = "default_slot_width")]
    #[schemars(title = "Width", range(min = 0.1, max = 200.0))]
    pub width: f64,
    #[serde(default = "default_height_along")]
    #[schemars(title = "Height", range(min = 0.05, max = 200.0))]
    pub height: f64,
    #[serde(default)]
    pub name: Option<String>,
    /// The plane the profile is drawn on: `xy` (the default), `xz` or `yz`.
    #[serde(default)]
    pub plane: Option<String>,
}

fn default_slot_length() -> f64 {
    40.0
}

fn default_slot_width() -> f64 {
    8.0
}

fn default_radius() -> f64 {
    10.0
}

fn default_height_along() -> f64 {
    20.0
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PendingInfo {
    /// The command that will build the feature.
    pub command: String,
    /// Its current parameters.
    pub params: AnyJson,
    /// Edge length being previewed, in world units.
    pub size: f32,
    /// Why the last preview failed, if it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginBodyParams {
    /// Optional name for the body, used when it is committed.
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeginCommandParams {
    /// The construction command to start.
    pub command: String,
    /// Its starting parameters.
    pub params: AnyJson,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutParams {
    /// The box to cut through. Absent means the selected feature, or the last one.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_hole_radius")]
    #[schemars(title = "Hole radius", range(min = 0.1, max = 100.0))]
    pub radius: f64,
    #[serde(default)]
    pub hole_x: Option<f64>,
    #[serde(default)]
    pub hole_y: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RodParams {
    /// The box to merge the rod with. Absent means the selected feature, or the last.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_hole_radius")]
    #[schemars(title = "Rod radius", range(min = 0.1, max = 100.0))]
    pub radius: f64,
    /// How far the rod reaches past each cap.
    #[serde(default = "default_reach")]
    #[schemars(title = "Reach", range(min = 0.1, max = 200.0))]
    pub reach: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPendingParamParams {
    /// Which parameter to change.
    pub key: String,
    /// Its new value.
    pub value: AnyJson,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewSizeParams {
    /// Edge length in world units, inside the range the document accepts.
    #[schemars(title = "Size", range(min = 0.05, max = 20.0))]
    pub size: f32,
}

impl PreviewSizeParams {
    pub(crate) const FIELDS: [&str; 2] = ["above", "below"];
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PendingResult {
    pub pending: Option<PendingInfo>,
    /// The document revision, which a preview leaves alone.
    pub revision: u64,
    pub undo_depth: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CommitResult {
    pub created: String,
    pub pending: Option<PendingInfo>,
    pub revision: u64,
    pub undo_depth: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddBodyParams {
    /// Optional name for the fixture body.
    pub name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AddBodyResult {
    pub created: Vec<String>,
    pub revision: u64,
}

fn pending_result(session: &Session) -> PendingResult {
    PendingResult {
        pending: pending_info(session),
        revision: session.revision(),
        undo_depth: session.undo_depth(),
    }
}

pub(super) fn pending_info(session: &Session) -> Option<PendingInfo> {
    session.pending().map(|pending| PendingInfo {
        command: pending.label().to_owned(),
        params: AnyJson(pending.values()),
        size: pending.size(),
        error: pending.error.clone(),
    })
}

pub(super) fn pending(commands: &mut Vec<Command>) {
    commands.extend([
        command::<BeginBodyParams, PendingResult>(
            "doc.begin_body",
            "Start building a body",
            "Begin",
            Group::Document,
            Some("n"),
            |ctx, params| {
                let mut begin = serde_json::json!({
                    "width": default_width(),
                    "height": default_height(),
                    "below": default_depth(),
                    "above": default_depth(),
                });
                if let (Some(target), Some(name)) = (begin.as_object_mut(), params.name) {
                    target.insert("name".to_owned(), serde_json::json!(name));
                }
                ctx.session
                    .begin_command(cadio_model::commands::CREATE_BODY, begin)
                    .map_err(CommandError::Refused)?;
                Ok(pending_result(ctx.session))
            },
        ),
        command::<NoParams, PendingResult>(
            "doc.begin_cylinder",
            "Start building a cylinder",
            "Live cyl",
            Group::Document,
            Some("c"),
            |ctx, _| {
                ctx.session
                    .begin_command(
                        "doc.create_cylinder",
                        serde_json::json!({
                            "radius": default_radius(),
                            "height": default_height_along(),
                        }),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(pending_result(ctx.session))
            },
        ),
        command::<BeginCommandParams, PendingResult>(
            "doc.begin",
            "Start building with any construction command",
            "Start",
            Group::Document,
            None,
            |ctx, params| {
                ctx.session
                    .begin_command(&params.command, params.params.0)
                    .map_err(CommandError::Refused)?;
                Ok(pending_result(ctx.session))
            },
        )
        .off_tile(),
        command::<SetPendingParamParams, PendingResult>(
            "doc.set_pending_param",
            "Change a parameter of the body being built",
            "Param",
            Group::Document,
            None,
            |ctx, params| {
                // The panel offers the range the command declares, so a caller
                // outside it is told rather than given a body that cannot build.
                if let Some(pending) = ctx.session.pending()
                    && let Some(command) = ctx.registry.get(pending.label())
                {
                    let schema = command.params_schema();
                    let property = schema
                        .get("properties")
                        .and_then(|properties| properties.get(&params.key));
                    if let (Some(value), Some(min), Some(max)) = (
                        params.value.0.as_f64(),
                        property
                            .and_then(|property| property.get("minimum"))
                            .and_then(serde_json::Value::as_f64),
                        property
                            .and_then(|property| property.get("maximum"))
                            .and_then(serde_json::Value::as_f64),
                    ) && !(min..=max).contains(&value)
                    {
                        return Err(CommandError::Refused(format!(
                            "{} must be between {min} and {max}, not {value}",
                            params.key
                        )));
                    }
                }
                ctx.session
                    .set_pending_param(&params.key, params.value.0)
                    .map_err(CommandError::Refused)?;
                Ok(pending_result(ctx.session))
            },
        )
        .off_tile(),
        command::<PreviewSizeParams, PendingResult>(
            "doc.preview_body_size",
            "Preview a body size",
            "Preview",
            Group::Document,
            None,
            |ctx, params| {
                for key in PreviewSizeParams::FIELDS {
                    ctx.registry
                        .call(
                            "doc.set_pending_param",
                            serde_json::json!({ "key": key, "value": params.size }),
                            &mut *ctx.session,
                            ctx.ui,
                        )
                        .map_err(|error| CommandError::Refused(error.to_string()))?;
                }
                Ok(pending_result(ctx.session))
            },
        )
        .off_tile(),
        command::<NoParams, CommitResult>(
            "doc.commit_body",
            "Commit the body being built",
            "Commit",
            Group::Document,
            Some("enter"),
            |ctx, _| {
                let created = ctx
                    .session
                    .commit_pending()
                    .map_err(CommandError::Refused)?;
                Ok(CommitResult {
                    created,
                    pending: pending_info(ctx.session),
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                })
            },
        )
        .requiring(Requirement::Pending),
        command::<NoParams, PendingResult>(
            "doc.cancel_body",
            "Drop the body being built",
            "Cancel",
            Group::Document,
            None,
            |ctx, _| {
                ctx.session.cancel_pending();
                Ok(pending_result(ctx.session))
            },
        )
        .requiring(Requirement::Pending),
    ]);
}

pub(super) fn create(commands: &mut Vec<Command>) {
    commands.extend([
        command_with_reply::<CylinderParams, FeatureInfo>(
            "doc.create_cylinder",
            "Create a cylinder",
            "Cylinder",
            Group::Document,
            None,
            |ctx, params, reply| {
                let feature = ctx
                    .session
                    .create_cylinder(params.radius, params.height, params.name)
                    .map_err(CommandError::Refused)?;
                Ok(reply.then(|| FeatureInfo::of(feature)))
            },
        )
        .recorded(),
        command_with_reply::<TorusParams, FeatureInfo>(
            "doc.torus",
            "Create a torus",
            "Torus",
            Group::Document,
            None,
            |ctx, params, reply| {
                let feature = ctx
                    .session
                    .create_torus_with_inner(
                        params.major_radius,
                        params.minor_radius,
                        params.inner_radius,
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(reply.then(|| FeatureInfo::of(feature)))
            },
        )
        .recorded(),
        command_with_reply::<SlotParams, FeatureInfo>(
            "doc.create_slot",
            "Create a slot",
            "Slot",
            Group::Document,
            None,
            |ctx, params, reply| {
                let feature = ctx
                    .session
                    .create_slot(
                        params.length,
                        params.width,
                        params.height,
                        params.plane.clone(),
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(reply.then(|| FeatureInfo::of(feature)))
            },
        )
        .recorded(),
        command_with_reply::<CreateProfileParams, FeatureInfo>(
            cadio_model::commands::CREATE_PROFILE,
            "Create a body from a drawn outline",
            "Profile",
            Group::Document,
            None,
            |ctx, params, reply| {
                let feature = ctx
                    .session
                    .create_profile(
                        crate::session::DrawnProfile {
                            points: params.points,
                            arcs: params
                                .arcs
                                .iter()
                                .map(|arc| (arc.after, arc.through))
                                .collect(),
                            dimensions: params
                                .dimensions
                                .iter()
                                .map(|dimension| {
                                    (dimension.segment, dimension.kind.clone(), dimension.value)
                                })
                                .collect(),
                            projections: params.projections,
                            holes: params.holes,
                            width: params.width,
                            height: params.height,
                            plane: params.plane,
                            below: params.below,
                            above: params.above,
                            at: params.at,
                        },
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(reply.then(|| FeatureInfo::of(feature)))
            },
        )
        .recorded()
        .off_tile(),
        command_with_reply::<RevolveParams, FeatureInfo>(
            "doc.revolve",
            "Create a body of revolution",
            "Revolve",
            Group::Document,
            None,
            |ctx, params, reply| {
                let feature = ctx
                    .session
                    .create_revolve(
                        crate::session::Revolve {
                            angle: params.angle,
                            inner: params.inner,
                            outer: params.outer,
                            top: params.top,
                            height: params.height,
                            axis: Some(params.axis),
                        },
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(reply.then(|| FeatureInfo::of(feature)))
            },
        )
        .recorded(),
        command_with_reply::<cadio_model::commands::CoilSpringParams, FeatureInfo>(
            cadio_model::commands::CREATE_COIL_SPRING,
            "Create an analytic helical coil spring",
            "Coil Spring",
            Group::Document,
            None,
            |ctx, params, reply| {
                let feature = ctx
                    .session
                    .create_coil_spring(params)
                    .map_err(CommandError::Refused)?;
                Ok(reply.then(|| FeatureInfo::of(feature)))
            },
        )
        .recorded(),
        command_with_reply::<CreateBodyParams, FeatureInfo>(
            cadio_model::commands::CREATE_BODY,
            "Create a body by extrusion",
            "Box",
            Group::Document,
            Some("b"),
            |ctx, params, reply| {
                let feature = ctx
                    .session
                    .create_body(
                        params.width,
                        params.height,
                        params.below,
                        params.above,
                        params.plane.clone(),
                        params.name,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(reply.then(|| FeatureInfo::of(feature)))
            },
        )
        .recorded(),
        // The record a document saved before the kernel built bodies still holds: it replays,
        // and a caller may still run it. It is **not** a tile and has no key, because a ribbon
        // that offers geometry the document's parameters do not describe is a ribbon that lies.
        command::<AddBodyParams, AddBodyResult>(
            "doc.fixture_add_body",
            "Add fixture geometry: a record older documents hold, not a control",
            "Add fixture",
            Group::Document,
            None,
            |ctx, params| {
                let created = ctx.session.add_fixture_body(params.name);
                Ok(AddBodyResult {
                    created: vec![created],
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
    ]);
}

/// Selection belongs to this invocation. The returned feature identifies the
/// plate in the saved record, even when the caller did not supply an id.
fn plate_target(session: &Session, named: Option<String>) -> Result<String, CommandError> {
    if let Some(id) = named {
        return Ok(session.resolve_feature_alias(&id).to_owned());
    }
    match session.selected_feature_ids().as_slice() {
        [id] => Ok(id.clone()),
        [] => session
            .features()
            .last()
            .map(|f| f.id.clone())
            .ok_or_else(|| CommandError::Refused("there is no body to edit".to_owned())),
        _ => Err(CommandError::Refused(
            "several bodies are selected: name the one to act on".to_owned(),
        )),
    }
}

pub(super) fn tools(commands: &mut Vec<Command>) {
    commands.extend([
        command::<CutParams, FeatureInfo>(
            recipe::CUT_HOLE,
            "Cut a hole through a box",
            "Hole",
            Group::Modify,
            Some("h"),
            |ctx, params| {
                let id = plate_target(ctx.session, params.id)?;
                let feature = ctx
                    .session
                    .cut_hole_at(
                        &id,
                        params.radius,
                        params.hole_x.unwrap_or(0.0),
                        params.hole_y.unwrap_or(0.0),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id"),
        command::<RodParams, FeatureInfo>(
            recipe::UNION_ROD,
            "Merge a rod through a box",
            "Rod",
            Group::Modify,
            Some("r"),
            |ctx, params| {
                let id = plate_target(ctx.session, params.id)?;
                let feature = ctx
                    .session
                    .union_rod(&id, params.radius, params.reach)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id"),
    ]);
}
