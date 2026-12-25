use super::*;

/// A combination whose two subjects come from the selection.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BooleanSelectionParams {
    /// The body that is kept; absent means the first selected body.
    #[serde(default)]
    pub a: Option<String>,
    /// The body it is combined with; absent means the second selected body.
    #[serde(default)]
    pub b: Option<String>,
}

/// One convex top edge of a drawn prism, rounded.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FourEdgeParams {
    /// The box to round.
    pub id: String,
    /// The radius every one of its four top edges takes.
    #[schemars(title = "Radius", range(min = 0.05, max = 50.0))]
    pub radius: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopFilletParams {
    /// The drawn prism whose top edge is rounded.
    pub id: String,
    /// Which profile segment's top edge, counted from zero in the outline's order.
    pub segment: usize,
    /// How far the blend reaches into both faces.
    #[schemars(title = "Radius", range(min = 0.05, max = 100.0))]
    pub radius: f64,
}

/// One segment of a drawn outline, named by its own endpoints.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetArcParams {
    /// The outline whose segment bulges.
    pub id: String,
    /// The segment's start point, as `[x, y]` in the document's unit.
    pub from: [f64; 2],
    /// A point the arc passes through.
    pub through: [f64; 2],
    /// The segment's end point.
    pub to: [f64; 2],
}

/// Parameters for `observe.tangent_chain`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TangentChainParams {
    /// Target feature identifier carrying the B-rep body.
    pub id: String,
    /// Zero-based seed edge index on the target body.
    #[serde(default)]
    pub seed_edge: Option<usize>,
    /// Stable kernel edge entity id used as seed when `seed_edge` is omitted.
    #[serde(default)]
    pub edge_id: Option<u64>,
    /// Optional tangent continuity tolerance in degrees (defaults to `5.0`).
    #[serde(default)]
    pub angle_tolerance: Option<f64>,
}

/// Result returned by read-only `observe.tangent_chain`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TangentChainInfo {
    /// Zero-based indices of all tangent-continuous edges in the chain.
    pub edges: Vec<usize>,
    /// Stable kernel edge entity identifiers matching `edges`.
    pub edge_ids: Vec<u64>,
}

/// Parameters for read-only `observe.recognize_features`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecognizeFeaturesParams {
    /// Target feature identifier carrying the B-rep solid (defaults to selected or latest solid).
    #[serde(default)]
    pub id: Option<String>,
    /// Optional positive linear recognition tolerance override.
    #[serde(default)]
    pub linear_tolerance: Option<f64>,
    /// Optional positive angular recognition tolerance override in radians.
    #[serde(default)]
    pub angular_tolerance: Option<f64>,
}

/// A body of revolution: an annular profile swept about an axis.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevolveParams {
    /// The radius of the bore: how far the inner wall stands from the axis.
    #[serde(default = "default_inner")]
    #[schemars(title = "Inner", range(min = 0.05, max = 200.0))]
    pub inner: f64,
    /// The outer radius at the foot of the part.
    #[serde(default = "default_outer")]
    #[schemars(title = "Outer", range(min = 0.05, max = 200.0))]
    pub outer: f64,
    /// The outer radius at the top; smaller than `outer` gives a conical wall, and zero
    /// means "the same as `outer`", which a person can drag to without guessing a value.
    #[serde(default)]
    #[schemars(title = "Top", range(min = 0.0, max = 200.0))]
    pub top: f64,
    /// How tall the part is.
    #[serde(default = "default_height")]
    #[schemars(title = "Height", range(min = 0.05, max = 200.0))]
    pub height: f64,
    /// The axis to turn about: `x`, `y` or `z` (the default).
    #[serde(default = "default_axis")]
    #[schemars(title = "Axis")]
    pub axis: String,
    /// Signed sweep angle in degrees.
    #[serde(default = "default_angle")]
    #[schemars(title = "Angle", range(min = -360.0, max = 360.0))]
    pub angle: f64,
    #[serde(default)]
    pub name: Option<String>,
}

fn default_angle() -> f64 {
    360.0
}

fn default_axis() -> String {
    "z".to_owned()
}

fn default_inner() -> f64 {
    1.0
}

fn default_outer() -> f64 {
    3.0
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CombineBodiesParams {
    /// The first body; absent means the first selected one.
    #[serde(default)]
    pub a: Option<String>,
    /// The second body; absent means the second selected one.
    #[serde(default)]
    pub b: Option<String>,
    /// `union`, `removal` or `intersection`.
    pub operation: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutBodiesParams {
    /// The body to remove material from; absent means the first selected body.
    #[serde(default)]
    pub target: Option<String>,
    /// The body that is removed; absent means the second selected body.
    #[serde(default)]
    pub tool: Option<String>,
}

/// Combine two bodies, naming them or taking them from the selection.
/// Union, subtract or intersect two bodies of planar faces, from the selection.
///
/// One command per operation for the same reason the outline boolean has three: a tile presses
/// a command with the selection in its parameters, and an operation it has to type would make
/// the tile unusable.
fn combine_bodies_selected(
    ctx: &mut CallCtx<'_>,
    params: BooleanSelectionParams,
    operation: &str,
) -> Result<FeatureInfo, CommandError> {
    let selected = ctx.session.selected_feature_ids();
    let a = params
        .a
        .or_else(|| selected.first().cloned())
        .ok_or_else(|| {
            CommandError::Refused("select two bodies to combine, or name them".to_owned())
        })?;
    let b = params
        .b
        .or_else(|| selected.get(1).cloned())
        .ok_or_else(|| {
            CommandError::Refused(
                "a combination needs two bodies: select a second one, or name it".to_owned(),
            )
        })?;
    let feature = ctx
        .session
        .combine_bodies(&a, &b, operation)
        .map_err(CommandError::Refused)?;
    Ok(FeatureInfo::of(&feature))
}

fn combine_selected(
    ctx: &mut CallCtx<'_>,
    params: BooleanSelectionParams,
    operation: &str,
) -> Result<FeatureInfo, CommandError> {
    let selected = ctx.session.selected_feature_ids();
    let a = params
        .a
        .or_else(|| selected.first().cloned())
        .ok_or_else(|| {
            CommandError::Refused("select two bodies to combine, or name them".to_owned())
        })?;
    let b = params
        .b
        .or_else(|| selected.get(1).cloned())
        .ok_or_else(|| {
            CommandError::Refused(
                "a combination needs two bodies: select a second one, or name it".to_owned(),
            )
        })?;
    let feature = ctx
        .session
        .boolean(&a, &b, operation)
        .map_err(CommandError::Refused)?;
    Ok(FeatureInfo::of(feature))
}

/// Result of `doc.pattern_linear` and `doc.pattern_circular`: created occurrence IDs.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatternInfo {
    pub definition: String,
    pub count: usize,
    pub created: Vec<String>,
}

/// Result of `doc.partition`: created feature(s) and suppressed source feature IDs.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PartitionInfo {
    /// First created feature ID.
    pub id: String,
    /// Created feature summaries (one merged feature when `split_cells` is `false`, or one per surviving cell).
    pub features: Vec<FeatureInfo>,
    /// Input feature IDs suppressed by the partition.
    pub suppressed_ids: Vec<String>,
    /// Number of solid volume cells produced before selective filtering.
    pub volume_cells: usize,
    /// Number of sheet cells produced before selective filtering.
    pub sheet_cells: usize,
    /// Number of wire cells produced before selective filtering.
    pub wire_cells: usize,
}

pub(super) fn observe_topology(commands: &mut Vec<Command>) {
    commands.extend([
        command::<TangentChainParams, TangentChainInfo>(
            "observe.tangent_chain",
            "Observe tangent-continuous edges reachable from a seed edge",
            "Tangent chain",
            Group::Observe,
            None,
            |ctx, params| {
                let obs = ctx
                    .session
                    .observe_tangent_chain(
                        &params.id,
                        params.seed_edge,
                        params.edge_id,
                        params.angle_tolerance,
                    )
                    .map_err(CommandError::Refused)?;
                Ok(TangentChainInfo {
                    edges: obs.edges,
                    edge_ids: obs.edge_ids,
                })
            },
        )
        .off_tile(),
        command::<RecognizeFeaturesParams, RecognizedFeaturesInfo>(
            "observe.recognize_features",
            "Recognize holes, bosses, fillets, chamfers, and pockets on a solid B-Rep boundary",
            "Recognize features",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .recognize_features_report(
                        params.id.as_deref(),
                        params.linear_tolerance,
                        params.angular_tolerance,
                    )
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn features(commands: &mut Vec<Command>) {
    commands.extend([
        command::<SweepParams, FeatureInfo>(
            cadio_model::commands::SWEEP,
            "Carry a drawn outline along a path or curve",
            "Sweep",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .sweep_with_params(&params)
                    .map_err(CommandError::Refused)?
                    .clone();
                Ok(FeatureInfo::of_in(ctx.session, &feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<LoftParams, FeatureInfo>(
            cadio_model::commands::LOFT,
            "Loft a solid or shell through ordered sections",
            "Loft",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .loft_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<ExtrudeToLimitParams, FeatureInfo>(
            cadio_model::commands::EXTRUDE_TO_LIMIT,
            "Extrude a profile with optional thin wall or target-body limit",
            "Extrude limit",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .extrude_to_limit_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<DatumPlaneParams, FeatureInfo>(
            cadio_model::commands::DATUM_PLANE,
            "Create a construction datum plane",
            "Datum",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_datum_plane(params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<DatumAxisParams, FeatureInfo>(
            cadio_model::commands::DATUM_AXIS,
            "Create a construction datum axis",
            "Axis",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_datum_axis(params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<SetFeatureParams, FeatureInfo>(
            "doc.set_feature",
            "Change a committed body",
            "Edit",
            Group::Document,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_feature_size(&params.id, params.size)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
    ]);
}

pub(super) fn finish(commands: &mut Vec<Command>) {
    commands.extend([
        command::<FilletParams, FeatureInfo>(
            cadio_model::commands::FILLET,
            "Fillet edges on a body",
            "Fillet",
            Group::Modify,
            None,
            |ctx, params| {
                if params.selector.is_some()
                    && (params.edges.is_some()
                        || params.edge_ids.is_some()
                        || params.seed_edge.is_some())
                {
                    return Err(CommandError::InvalidParams(
                        "fillet cannot combine `selector` with explicit `edges`, `edge_ids`, or `seed_edge`"
                            .to_owned(),
                    ));
                }
                let feature = ctx
                    .session
                    .fillet_with_params(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
        command::<ChamferParams, FeatureInfo>(
            cadio_model::commands::CHAMFER,
            "Chamfer edges on a body",
            "Chamfer",
            Group::Modify,
            None,
            |ctx, params| {
                if params.selector.is_some()
                    && (params.edges.is_some()
                        || params.edge_ids.is_some()
                        || params.seed_edge.is_some())
                {
                    return Err(CommandError::InvalidParams(
                        "chamfer cannot combine `selector` with explicit `edges`, `edge_ids`, or `seed_edge`"
                            .to_owned(),
                    ));
                }
                let feature = ctx
                    .session
                    .chamfer_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<FilletVariableParams, FeatureInfo>(
            cadio_model::commands::FILLET_VARIABLE,
            "Variable-radius fillet along an edge",
            "Var Fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_variable_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<ConcatenateSurfacesParams, FeatureInfo>(
            cadio_model::commands::CONCATENATE_SURFACES,
            "Concatenate NURBS surface patches along u with G1 or G2 continuity",
            "Concatenate",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .concatenate_surfaces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<FillNSidedParams, FeatureInfo>(
            cadio_model::commands::FILL_N_SIDED,
            "Fill an N-sided boundary loop with G1 NURBS patches",
            "N-Sided Fill",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fill_n_sided_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<FilletTritangentParams, FeatureInfo>(
            cadio_model::commands::FILLET_TRITANGENT,
            "Create a tritangent fillet tangent to two side faces while removing an intermediate face",
            "Tritangent",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_tritangent_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<FilletFaceToFaceParams, FeatureInfo>(
            cadio_model::commands::FILLET_FACE_TO_FACE,
            "Create a rolling-ball face-to-face fillet between two support faces",
            "Face Fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_face_to_face_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<FilletVertexSetbackParams, FeatureInfo>(
            cadio_model::commands::FILLET_VERTEX_SETBACK,
            "Apply a mixed-valence N >= 3 vertex setback corner blend",
            "Vertex Setback",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_vertex_setback_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<DraftParams, FeatureInfo>(
            cadio_model::commands::DRAFT,
            "Draft faces relative to a neutral plane and pull direction",
            "Draft",
            Group::Modify,
            None,
            |ctx, params| {
                if params.selector.is_some()
                    && (!params.faces.is_empty() || params.face_ids.is_some())
                {
                    return Err(CommandError::InvalidParams(
                        "draft cannot combine `selector` with explicit `faces` or `face_ids`"
                            .to_owned(),
                    ));
                }
                let feature = ctx
                    .session
                    .draft_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<OffsetFacesParams, FeatureInfo>(
            cadio_model::commands::OFFSET_FACES,
            "Offset selected faces along their outward surface normals",
            "Offset faces",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .offset_faces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<MoveFacesParams, FeatureInfo>(
            cadio_model::commands::MOVE_FACES,
            "Rigidly translate selected faces in 3D",
            "Move faces",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .move_faces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<ReplaceFaceParams, FeatureInfo>(
            cadio_model::commands::REPLACE_FACE,
            "Replace a single face's carrier surface and orientation",
            "Replace face",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .replace_face_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<DeleteFacesParams, FeatureInfo>(
            cadio_model::commands::DELETE_FACES,
            "Delete selected faces and close the resulting boundary gap",
            "Delete faces",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .delete_faces_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<DefeatureParams, FeatureInfo>(
            cadio_model::commands::DEFEATURE,
            "Remove recognized manufacturing features or explicit faces from a solid",
            "Defeature",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .defeature_feature(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<HealParams, HealResult>(
            cadio_model::commands::HEAL,
            "Repair B-Rep topology under explicit tolerance bounds",
            "Heal",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .heal_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
    ]);
}

pub(super) fn dimensions(commands: &mut Vec<Command>) {
    commands.extend([
        command::<SetParams, FeatureInfo>(
            "doc.set_params",
            "Change a feature's parameters and rebuild it",
            "Params",
            Group::Modify,
            None,
            |ctx, params| {
                let id = ctx.session.resolve_feature_alias(&params.id).to_owned();
                let feature = ctx
                    .session
                    .set_feature_params_with_constraints(&id, params.params.0, params.constraints)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<FourEdgeParams, FeatureInfo>(
            "doc.fillet_four",
            "Round all four top edges of a drawn box",
            "Four-edge fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_four(&params.id, params.radius)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<TopFilletParams, FeatureInfo>(
            "doc.fillet_top",
            "Round one convex top edge of a drawn prism",
            "Top fillet",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .fillet_top(&params.id, params.segment, params.radius)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<DimensionParams, FeatureInfo>(
            cadio_model::commands::DIMENSION,
            "Pull one segment of a drawn outline to a dimension",
            "Dimension",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_dimension(&params.id, params.segment, &params.kind, params.value)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<SetArcParams, FeatureInfo>(
            "doc.set_arc",
            "Make one segment of a drawn outline an arc",
            "Arc",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_arc(&params.id, params.from, params.through, params.to)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<SetConstraintsParams, FeatureInfo>(
            "doc.set_constraints",
            "Attach, replace, or clear persistent 2D sketch constraints on a profile feature",
            "Constraints",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_constraints(&params.id, params.constraints)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
    ]);
}

pub(super) fn booleans(commands: &mut Vec<Command>) {
    commands.extend([
        // Three named operations, so the window offers a choice rather than one verb:
        // pressing one combines the two selected bodies that way.
        command::<CombineBodiesParams, FeatureInfo>(
            "doc.combine",
            "Union, subtract or intersect two placed solid bodies",
            "Combine bodies",
            Group::Modify,
            None,
            |ctx, params| {
                // This command names its operation, which a tile cannot supply: it is the
                // caller's form, and `doc.combine_union` and its siblings are the window's.
                let selected = ctx.session.selected_feature_ids();
                let a = params
                    .a
                    .clone()
                    .or_else(|| selected.first().cloned())
                    .ok_or_else(|| {
                        CommandError::Refused(
                            "choose two bodies: the first of them is missing".to_owned(),
                        )
                    })?;
                let b = params
                    .b
                    .clone()
                    .or_else(|| selected.get(1).cloned())
                    .ok_or_else(|| {
                        CommandError::Refused(
                            "choose two bodies: the second of them is missing".to_owned(),
                        )
                    })?;
                let feature = ctx
                    .session
                    .combine_bodies(&a, &b, &params.operation)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of_in(ctx.session, &feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<PartitionParams, PartitionInfo>(
            cadio_model::commands::PARTITION,
            "Decompose mixed solid, sheet, and wire bodies into cellular regions and selectively keep cells",
            "Partition bodies",
            Group::Modify,
            None,
            |ctx, params| {
                let outcome = ctx
                    .session
                    .partition_bodies(&params)
                    .map_err(CommandError::Refused)?;
                let id = outcome
                    .features
                    .first()
                    .map(|f| f.id.clone())
                    .ok_or_else(|| {
                        CommandError::Refused("partition produced zero features".to_owned())
                    })?;
                let features = outcome.features.iter().map(FeatureInfo::of).collect();
                Ok(PartitionInfo {
                    id,
                    features,
                    suppressed_ids: outcome.suppressed_ids,
                    volume_cells: outcome.volume_cells,
                    sheet_cells: outcome.sheet_cells,
                    wire_cells: outcome.wire_cells,
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<CutBodiesParams, FeatureInfo>(
            cadio_model::commands::CUT,
            "Remove one body from another",
            "Cut",
            Group::Modify,
            None,
            |ctx, params| {
                // The two bodies come from the parameters when a caller names them, and from the
                // selection when a tile presses the command: a control cannot type two names.
                let selected = ctx.session.selected_feature_ids();
                let target = params
                    .target
                    .clone()
                    .or_else(|| selected.first().cloned())
                    .ok_or_else(|| {
                        CommandError::Refused("select a plate to cut, or name it".to_owned())
                    })?;
                let tool = params
                    .tool
                    .clone()
                    .or_else(|| selected.get(1).cloned())
                    .ok_or_else(|| {
                        CommandError::Refused(
                            "a cut needs a tool: select a second body, or name one".to_owned(),
                        )
                    })?;
                // The kernel's words travel unchanged, so the refusal a person reads here is
                // the one the capability closure and the docs quote.
                let feature = ctx
                    .session
                    .cut_with(&target, &tool)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("target")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.combine_union",
            "Union two selected bodies of planar faces",
            "Union",
            Group::Modify,
            None,
            |ctx, params| combine_bodies_selected(ctx, params, "union"),
        )
        .recorded()
        .on_selection("a")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.combine_removal",
            "Subtract the second selected body from the first",
            "Subtract",
            Group::Modify,
            None,
            |ctx, params| combine_bodies_selected(ctx, params, "removal"),
        )
        .recorded()
        .on_selection("a")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.combine_intersection",
            "Intersect two selected bodies of planar faces",
            "Intersect",
            Group::Modify,
            None,
            |ctx, params| combine_bodies_selected(ctx, params, "intersection"),
        )
        .recorded()
        .on_selection("a")
        .accepts_many(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.union",
            "Combine two selected bodies into one",
            "Union",
            Group::Modify,
            None,
            |ctx, params| combine_selected(ctx, params, "union"),
        )
        .recorded()
        .off_tile(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.subtract",
            "Take the second selected body out of the first",
            "Subtract",
            Group::Modify,
            None,
            |ctx, params| combine_selected(ctx, params, "difference"),
        )
        .recorded()
        .off_tile(),
        command::<BooleanSelectionParams, FeatureInfo>(
            "doc.intersect",
            "Keep only what both selected bodies cover",
            "Intersect",
            Group::Modify,
            None,
            |ctx, params| combine_selected(ctx, params, "intersection"),
        )
        .recorded()
        .off_tile(),
    ]);
}

pub(super) fn operations(commands: &mut Vec<Command>) {
    commands.extend([
        command::<cadio_model::commands::ShellParams, FeatureInfo>(
            cadio_model::commands::SHELL,
            "Hollow a body to a wall, leaving one face open",
            "Shell",
            Group::Modify,
            None,
            |ctx, params| {
                if params.selector.is_some() && (params.open.is_some() || params.face_ids.is_some())
                {
                    return Err(CommandError::InvalidParams(
                        "shell cannot combine `selector` with explicit `open` or `face_ids`"
                            .to_owned(),
                    ));
                }
                let feature = ctx
                    .session
                    .shell_with_params(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
        command::<MirrorParams, FeatureInfo>(
            cadio_model::commands::MIRROR,
            "Reflect a body across a reference or explicit plane",
            "Mirror",
            Group::Modify,
            None,
            |ctx, params| {
                let plane = ctx
                    .session
                    .resolve_mirror_plane_with_datums(&params)
                    .map_err(CommandError::Refused)?;
                let feature = ctx
                    .session
                    .mirror_feature(&params.id, params.name.as_deref(), plane)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile()
        .requiring(Requirement::Document),
        command::<BooleanParams, FeatureInfo>(
            cadio_model::commands::BOOLEAN,
            "Combine two placed solid bodies",
            "Combine",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .boolean_with(
                        &params.a,
                        &params.b,
                        &params.operation,
                        params.fuzzy_tolerance,
                        &params.tools,
                    )
                    .map_err(CommandError::Refused)?
                    .clone();
                Ok(FeatureInfo::of_in(ctx.session, &feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
    ]);
}
