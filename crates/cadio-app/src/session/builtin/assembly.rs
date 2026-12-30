use super::*;

/// What reading an assembly produced.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AssemblyInfo {
    /// How many instances the file stated.
    pub instances: usize,
    /// The features they became, in the file's order.
    pub created: Vec<String>,
    /// The whole set's volume, which is one part's volume times the instances when they are alike.
    pub volume: Option<f64>,
    pub mass_unavailable: std::collections::BTreeMap<String, String>,
    pub revision: u64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClashParams {
    /// Optional first feature or definition ID; omitted checks across active visible bodies.
    #[serde(default)]
    pub a: Option<String>,
    /// Optional second feature or definition ID.
    #[serde(default)]
    pub b: Option<String>,
    /// Enable/refresh 3D clash highlighting (`true` by default).
    #[serde(default)]
    pub highlight: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClashResult {
    pub clashes: Vec<ClashPair>,
    pub entities: Vec<String>,
    pub highlighted: bool,
}

/// Solved world placement reported for a mated child occurrence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatePlacementInfo {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub spin: f64,
    pub tilt: f64,
    pub roll: f64,
}

/// Active parametric mate entry reported by `doc.mate`, `doc.set_mate_value`, and `observe.mates`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateEntryInfo {
    pub id: String,
    pub parent_entity: String,
    pub child_entity: String,
    pub parent: cadio_model::mate::TopologyAnchor,
    pub child: cadio_model::mate::TopologyAnchor,
    pub kind: cadio_model::mate::MateKind,
    pub dof: cadio_model::mate::MateDofKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scalar_value: Option<f64>,
    pub solved_placement: MatePlacementInfo,
}

/// Result of `doc.remove_mate`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveMateInfo {
    pub id: String,
    pub removed: bool,
}

/// Result of `observe.mates`: root occurrences and solved parametric mates.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveMatesInfo {
    pub roots: Vec<String>,
    pub mates: Vec<MateEntryInfo>,
}

/// Result of `doc.drag_dof`: solved assembly placements and kinematic diagnostics.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DragDofInfo {
    pub target: String,
    pub committed: bool,
    pub placements: std::collections::BTreeMap<String, MatePlacementInfo>,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub status: String,
    pub has_cycles: bool,
}

/// Per-occurrence kinematic DOF decomposition for `observe.assembly_dof`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartDofInfo {
    pub occurrence: String,
    pub translational_dof: usize,
    pub rotational_dof: usize,
    pub total_dof: usize,
}

/// Result of `observe.assembly_dof`: read-only assembly kinematic DOF and rank summary.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssemblyDofInfo {
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub status: String,
    pub has_cycles: bool,
    pub mate_count: usize,
    #[serde(default)]
    pub part_dofs: Vec<PartDofInfo>,
    #[serde(default)]
    pub redundant_constraints: Vec<usize>,
    #[serde(default)]
    pub conflicting_constraints: Vec<usize>,
}

/// Parameters for `observe.brep_scope`: optional feature and entity ID query.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveBrepScopeParams {
    /// Optional feature ID to query lineage for.
    #[serde(default)]
    pub feature: Option<String>,
    /// Optional pre-edit topology entity ID (`EntityId::value()`) to resolve on `feature`.
    #[serde(default)]
    pub entity_id: Option<u64>,
}

/// Per-feature lineage summary inside `BrepScopeInfo`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrepFeatureLineageInfo {
    pub feature: String,
    pub steps: usize,
    pub tracked_cells: usize,
}

/// Lineage resolution result when `feature` and `entity_id` are supplied to `observe.brep_scope`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrepScopeResolutionInfo {
    pub feature: String,
    pub origin_id: u64,
    pub resolved_ids: Vec<u64>,
    pub method: String,
}

/// Auditable parametric entity re-attachment record inside `BrepScopeInfo`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BRepRebindInfo {
    pub consumer_feature: String,
    pub target_feature: String,
    pub origin_id: u64,
    pub resolved_ids: Vec<u64>,
    pub method: String,
    pub category: String,
}

/// Result of `observe.brep_scope`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrepScopeInfo {
    pub features: Vec<BrepFeatureLineageInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<BrepScopeResolutionInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rebinds: Vec<BRepRebindInfo>,
}

fn collect_brep_rebinds(
    scope: &crate::session::brep_scope::BRepScope,
    feature_filter: Option<&str>,
) -> Vec<BRepRebindInfo> {
    scope
        .rebinds()
        .iter()
        .filter(|r| feature_filter.is_none_or(|f| r.consumer_feature == f || r.target_feature == f))
        .map(|r| {
            let category = match r.category {
                crate::session::brep_scope::EntityCategory::Face => "face",
                crate::session::brep_scope::EntityCategory::Edge => "edge",
                crate::session::brep_scope::EntityCategory::Vertex => "vertex",
            };
            BRepRebindInfo {
                consumer_feature: r.consumer_feature.clone(),
                target_feature: r.target_feature.clone(),
                origin_id: r.origin_id,
                resolved_ids: r.resolved_ids.clone(),
                method: r.method.as_str().to_owned(),
                category: category.to_owned(),
            }
        })
        .collect()
}

/// Result of `doc.link_component`: the link's definition, the definitions it imported, and the
/// occurrences it placed.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkComponentInfo {
    pub definition: String,
    pub definitions: Vec<String>,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub source: cadio_model::ExternalLink,
    pub parts: usize,
    pub revision: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportSubassemblyInfo {
    /// Distinct leaf feature IDs placed by this import. Each can be placed separately with doc.occurrence.
    pub definitions: Vec<String>,
    pub occurrences: Vec<String>,
    pub created: Vec<String>,
    pub subassembly: cadio_model::SubassemblyRef,
    pub volume: Option<f64>,
    pub mass_unavailable: std::collections::BTreeMap<String, String>,
    pub revision: u64,
}

/// Parameters for `ui.mate_preview`: live non-mutating DOF preview, cancel, or 1-step commit.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatePreviewParams {
    /// Mate identifier (`Revolute`, `Slider`, `Distance`, or `Angle`).
    pub id: String,
    /// Candidate scalar value to preview or commit.
    #[serde(default)]
    pub value: Option<f64>,
    /// Clear active mate preview without mutating document state.
    #[serde(default)]
    pub cancel: bool,
    /// Commit `doc.set_mate_value` atomically in 1 undo step.
    #[serde(default)]
    pub commit: bool,
}

/// Result of `ui.mate_preview`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatePreviewInfo {
    pub id: String,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    pub committed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solved_placement: Option<MatePlacementInfo>,
}

/// Parameters for `doc.mate_from_picks`: derive local B-Rep face anchors and insert a mate atomically.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateFromPicksParams {
    /// Unique mate identifier.
    pub id: String,
    /// Parent occurrence entity ID.
    pub parent_entity: String,
    /// 0-based B-Rep face index on `parent_entity`.
    pub parent_face: usize,
    /// Child occurrence entity ID.
    pub child_entity: String,
    /// 0-based B-Rep face index on `child_entity`.
    pub child_face: usize,
    /// Mate kind and optional scalar parameters.
    pub kind: cadio_model::mate::MateKind,
}

/// Parameters for `ui.mate_wizard`: manage the 2-pick interactive mate workflow and `inspector:mate_wizard`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateWizardParams {
    /// Optional explicit mate identifier (defaults to next sequential `mate_<n>`).
    #[serde(default)]
    pub id: Option<String>,
    /// Parent occurrence entity ID (paired with `parent_face`).
    #[serde(default)]
    pub parent_entity: Option<String>,
    /// 0-based face index on `parent_entity`.
    #[serde(default)]
    pub parent_face: Option<usize>,
    /// Child occurrence entity ID (paired with `child_face`).
    #[serde(default)]
    pub child_entity: Option<String>,
    /// 0-based face index on `child_entity`.
    #[serde(default)]
    pub child_face: Option<usize>,
    /// Selected `MateKind` for the mate wizard.
    #[serde(default)]
    pub kind: Option<cadio_model::mate::MateKind>,
    /// Commit the wizard via `doc.mate_from_picks` atomically in 1 undo step.
    #[serde(default)]
    pub commit: bool,
    /// Cancel the active wizard and restore prior selection and mode.
    #[serde(default)]
    pub cancel: bool,
}

/// Result of `ui.mate_wizard`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateWizardInfo {
    pub active: bool,
    pub step: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_entity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_face: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_entity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_face: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<cadio_model::mate::MateKind>,
    pub committed: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceParams {
    /// The feature to move.
    pub id: String,
    #[serde(default)]
    #[schemars(title = "X", range(min = -1000.0, max = 1000.0))]
    pub x: f64,
    #[serde(default)]
    #[schemars(title = "Y", range(min = -1000.0, max = 1000.0))]
    pub y: f64,
    #[serde(default)]
    #[schemars(title = "Z", range(min = -1000.0, max = 1000.0))]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    #[schemars(title = "Spin", range(min = -180.0, max = 180.0))]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    #[schemars(title = "Tilt", range(min = -180.0, max = 180.0))]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    #[schemars(title = "Roll", range(min = -180.0, max = 180.0))]
    pub roll: f64,
}

fn mate_entry_info(
    session: &Session,
    mate: &cadio_model::mate::AssemblyMate,
) -> Option<MateEntryInfo> {
    let solved = session.solved_mates()?.mate(&mate.id)?;
    let placed = session
        .solved_mates()?
        .placement(&mate.child.entity)
        .copied()
        .or_else(|| {
            session
                .features()
                .iter()
                .find(|feature| feature.id == mate.child.entity)
                .map(|feature| feature.placement.to_occurrence_placement())
        })?;
    Some(MateEntryInfo {
        id: mate.id.clone(),
        parent_entity: solved.parent_entity.clone(),
        child_entity: solved.child_entity.clone(),
        parent: mate.parent.clone(),
        child: mate.child.clone(),
        kind: solved.kind.clone(),
        dof: solved.dof.clone(),
        scalar_value: solved.kind.scalar_value(),
        solved_placement: MatePlacementInfo {
            x: placed.x,
            y: placed.y,
            z: placed.z,
            spin: placed.spin,
            tilt: placed.tilt,
            roll: placed.roll,
        },
    })
}

pub(super) fn occurrences(commands: &mut Vec<Command>) {
    commands.extend([
        command::<OccurrenceParams, FeatureInfo>(
            "doc.occurrence",
            "Place a part in the document",
            "Instance",
            Group::Document,
            None,
            |ctx, params| {
                params.validate_path().map_err(CommandError::Refused)?;
                let at = params.world_placement();
                let feature = ctx
                    .session
                    .occurrence_inner_opts(
                        &params.definition,
                        Placement::from_degrees(at.x, at.y, at.z, at.spin, at.tilt, at.roll),
                        params.quantity,
                        params.unit.as_deref(),
                        true,
                        &params.assembly_path,
                        params.grounded,
                        params.flexible,
                    )
                    .map_err(CommandError::Refused)?
                    .clone();
                Ok(FeatureInfo::of_in(ctx.session, &feature))
            },
        )
        .recorded()
        .on_selection("definition"),
        command::<PatternLinearParams, PatternInfo>(
            cadio_model::commands::PATTERN_LINEAR,
            "Expand a linear pattern of placed occurrences along a direction",
            "Linear pattern",
            Group::Document,
            None,
            |ctx, params| {
                let created = ctx
                    .session
                    .pattern_linear(&params)
                    .map_err(CommandError::Refused)?;
                Ok(PatternInfo {
                    definition: params.definition,
                    count: created.len(),
                    created: created.into_iter().map(|feature| feature.id).collect(),
                })
            },
        )
        .recorded()
        .on_selection("definition")
        .off_tile()
        .requiring(Requirement::Document),
        command::<PatternCircularParams, PatternInfo>(
            cadio_model::commands::PATTERN_CIRCULAR,
            "Expand a circular pattern of placed occurrences around an axis",
            "Circular pattern",
            Group::Document,
            None,
            |ctx, params| {
                let created = ctx
                    .session
                    .pattern_circular(&params)
                    .map_err(CommandError::Refused)?;
                Ok(PatternInfo {
                    definition: params.definition,
                    count: created.len(),
                    created: created.into_iter().map(|feature| feature.id).collect(),
                })
            },
        )
        .recorded()
        .on_selection("definition")
        .off_tile()
        .requiring(Requirement::Document),
        command::<PlaceParams, FeatureInfo>(
            "doc.place",
            "Move a feature's body",
            "Place",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .place_feature(
                        &params.id,
                        crate::session::Placement::from_degrees(
                            params.x,
                            params.y,
                            params.z,
                            params.spin,
                            params.tilt,
                            params.roll,
                        ),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
    ]);
}

pub(super) fn links(commands: &mut Vec<Command>) {
    commands.extend([
        command::<ImportStepParams, AssemblyInfo>(
            "doc.import_assembly",
            "Read an assembly out of a STEP file: the part once, and one occurrence per instance",
            "Import assembly",
            Group::Document,
            None,
            |ctx, params| {
                let made = if let Some(text) = params.text.as_deref() {
                    ctx.session
                        .import_assembly_text(&params.path, text)
                        .map_err(CommandError::Refused)?
                } else {
                    ctx.session
                        .import_assembly(&params.path)
                        .map_err(CommandError::Refused)?
                };
                // The instances are what the file placed; the definition is the part they refer to,
                // counted once by the bill rather than per instance.
                let placed = made.iter().filter(|f| f.occurrence().is_some());
                let mut total = VolumeTotal::default();
                for instance in placed.clone() {
                    total.add(ctx.session, instance, 1);
                }
                Ok(AssemblyInfo {
                    instances: placed.count(),
                    created: made.iter().map(|feature| feature.id.clone()).collect(),
                    volume: total.value(),
                    mass_unavailable: total.unavailable,
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<ImportSubassemblyParams, ImportSubassemblyInfo>(
            cadio_model::commands::IMPORT_SUBASSEMBLY,
            "Place every part from a .cadio or STEP assembly. Import the same path again to place the whole set, or use doc.occurrence with one returned leaf definition.",
            "Import subassembly",
            Group::Document,
            None,
            |ctx, params| {
                let out = ctx
                    .session
                    .import_subassembly(ctx.registry, &params)
                    .map_err(CommandError::Refused)?;
                Ok(ImportSubassemblyInfo {
                    definitions: out.definitions,
                    occurrences: out.occurrences,
                    created: out.created,
                    subassembly: out.subassembly,
                    volume: out.volume,
                    mass_unavailable: out.mass_unavailable,
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::LinkComponentParams, LinkComponentInfo>(
            cadio_model::commands::LINK_COMPONENT,
            "Link a relative .cadio or STEP file as a read-only external definition, optionally placing one occurrence",
            "Link component",
            Group::Document,
            None,
            |ctx, params| {
                let out = ctx
                    .session
                    .link_component(ctx.registry, &params)
                    .map_err(CommandError::Refused)?;
                Ok(LinkComponentInfo {
                    definition: out.definition,
                    definitions: out.definitions,
                    occurrences: out.occurrences,
                    created: out.created,
                    source: out.source,
                    parts: out.parts,
                    revision: ctx.session.revision(),
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::ReloadLinksParams, crate::session::LinkReloadReport>(
            cadio_model::commands::RELOAD_LINKS,
            "Reload every external link whose file changed, rebinding mated topology through BRepScope",
            "Reload links",
            Group::Document,
            None,
            |ctx, params| {
                let report = ctx
                    .session
                    .reload_links(ctx.registry, params.definition.as_deref())
                    .map_err(CommandError::Refused)?;
                if !report.failures.is_empty() {
                    let named: Vec<String> = report
                        .failures
                        .iter()
                        .map(|failure| format!("{}: {}", failure.path, failure.reason))
                        .collect();
                    return Err(CommandError::Refused(format!(
                        "{} links could not be reloaded. No changes applied. {}",
                        named.len(),
                        named.join("; ")
                    )));
                }
                ctx.unchanged = report.reloaded.is_empty();
                Ok(report)
            },
        )
        .recorded()
        .off_tile(),
    ]);
}

pub(super) fn mates(commands: &mut Vec<Command>) {
    commands.extend([
        command::<cadio_model::commands::FitParams, FeatureInfo>(
            cadio_model::commands::FIT,
            "Declare the gap two parts must land in",
            "Fit",
            Group::Modify,
            None,
            |ctx, params| {
                let value = serde_json::to_value(&params).map_err(|error| {
                    CommandError::Refused(format!("the fit cannot be written down: {error}"))
                })?;
                let feature = ctx.session.fit(&value).map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(feature))
            },
        )
        .recorded()
        .requiring(Requirement::Document),
        command::<cadio_model::commands::MateParams, MateEntryInfo>(
            cadio_model::commands::MATE,
            "Constrain a child occurrence relative to a parent occurrence via topology anchors",
            "Mate",
            Group::Document,
            None,
            |ctx, params| {
                let mate = params.to_mate();
                let solved = ctx
                    .session
                    .add_mate(mate.clone())
                    .map_err(CommandError::Refused)?;
                let stored = ctx
                    .session
                    .mates()
                    .iter()
                    .find(|m| m.id == mate.id)
                    .unwrap_or(&mate);
                if let Some(info) = mate_entry_info(ctx.session, stored) {
                    Ok(info)
                } else {
                    let placed = ctx
                        .session
                        .features()
                        .iter()
                        .find(|feature| feature.id == stored.child.entity)
                        .map(|feature| feature.placement.to_occurrence_placement())
                        .unwrap_or_default();
                    Ok(MateEntryInfo {
                        id: stored.id.clone(),
                        parent_entity: solved.parent_entity,
                        child_entity: solved.child_entity,
                        parent: stored.parent.clone(),
                        child: stored.child.clone(),
                        kind: solved.kind.clone(),
                        dof: solved.dof,
                        scalar_value: solved.kind.scalar_value(),
                        solved_placement: MatePlacementInfo {
                            x: placed.x,
                            y: placed.y,
                            z: placed.z,
                            spin: placed.spin,
                            tilt: placed.tilt,
                            roll: placed.roll,
                        },
                    })
                }
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::RemoveMateParams, RemoveMateInfo>(
            cadio_model::commands::REMOVE_MATE,
            "Remove a parametric assembly mate by identity",
            "Remove mate",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .remove_mate(&params.id)
                    .map_err(CommandError::Refused)?;
                Ok(RemoveMateInfo {
                    id: params.id,
                    removed: true,
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<cadio_model::commands::SetMateValueParams, MateEntryInfo>(
            cadio_model::commands::SET_MATE_VALUE,
            "Update a scalar assembly mate value (`distance`, `angle`, `revolute`, or `slider`)",
            "Set mate value",
            Group::Modify,
            None,
            |ctx, params| {
                let _solved = ctx
                    .session
                    .set_mate_value(&params.id, params.value)
                    .map_err(CommandError::Refused)?;
                let stored = ctx
                    .session
                    .mates()
                    .iter()
                    .find(|m| m.id == params.id)
                    .ok_or_else(|| {
                        CommandError::Refused(format!("unknown mate `{}`", params.id))
                    })?;
                mate_entry_info(ctx.session, stored).ok_or_else(|| {
                    CommandError::Refused(format!("failed to observe solved mate `{}`", params.id))
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<NoParams, ObserveMatesInfo>(
            "observe.mates",
            "Read active parametric assembly mates, anchors, solved DOF state, and child placements",
            "Observe mates",
            Group::Observe,
            None,
            |ctx, _| {
                let roots = ctx
                    .session
                    .solved_mates()
                    .map(|tree| tree.roots.clone())
                    .unwrap_or_default();
                let mates = ctx
                    .session
                    .mates()
                    .iter()
                    .filter_map(|mate| mate_entry_info(ctx.session, mate))
                    .collect();
                Ok(ObserveMatesInfo { roots, mates })
            },
        )
        .off_tile(),
        command::<NoParams, AssemblyDofInfo>(
            "observe.assembly_dof",
            "Observe assembly kinematic DOF count, Jacobian rank, residual, and closed-loop status without mutating state",
            "Assembly DOF",
            Group::Observe,
            None,
            |ctx, _| {
                let outcome = ctx
                    .session
                    .observe_assembly_dof()
                    .map_err(CommandError::Refused)?;
                let part_dofs = outcome
                    .part_dofs
                    .iter()
                    .map(|p| PartDofInfo {
                        occurrence: p.occurrence.clone(),
                        translational_dof: p.translational_dof,
                        rotational_dof: p.rotational_dof,
                        total_dof: p.total_dof,
                    })
                    .collect();
                Ok(AssemblyDofInfo {
                    dof: outcome.dof,
                    rank: outcome.rank,
                    residual: outcome.residual,
                    status: outcome.status_label().to_owned(),
                    has_cycles: outcome.has_cycles,
                    mate_count: outcome.mate_count,
                    part_dofs,
                    redundant_constraints: outcome.redundant_constraints,
                    conflicting_constraints: outcome.conflicting_constraints,
                })
            },
        )
        .off_tile(),
        command::<ObserveBrepScopeParams, BrepScopeInfo>(
            "observe.brep_scope",
            "Observe persistent BRepScope topological lineage across features and optionally resolve a prior entity ID",
            "BRep Scope",
            Group::Observe,
            None,
            |ctx, params| {
                if let Some(eid) = params.entity_id {
                    let feature = params.feature.as_deref().ok_or_else(|| {
                        CommandError::Refused(
                            "`observe.brep_scope` requires `feature` when `entity_id` is given"
                                .to_owned(),
                        )
                    })?;
                    let (resolved_ids, method) = ctx
                        .session
                        .resolve_brep_entity(feature, eid)
                        .map_err(CommandError::Refused)?;
                    let features = ctx
                        .session
                        .brep_scope()
                        .summarize()
                        .into_iter()
                        .map(|s| BrepFeatureLineageInfo {
                            feature: s.feature,
                            steps: s.steps,
                            tracked_cells: s.tracked_cells,
                        })
                        .collect();
                    let rebinds = collect_brep_rebinds(ctx.session.brep_scope(), Some(feature));
                    return Ok(BrepScopeInfo {
                        features,
                        resolution: Some(BrepScopeResolutionInfo {
                            feature: feature.to_owned(),
                            origin_id: eid,
                            resolved_ids,
                            method: method.to_owned(),
                        }),
                        rebinds,
                    });
                }
                let features = ctx
                    .session
                    .brep_scope()
                    .summarize()
                    .into_iter()
                    .filter(|s| {
                        params
                            .feature
                            .as_deref()
                            .is_none_or(|f| s.feature == f)
                    })
                    .map(|s| BrepFeatureLineageInfo {
                        feature: s.feature,
                        steps: s.steps,
                        tracked_cells: s.tracked_cells,
                    })
                    .collect();
                let rebinds =
                    collect_brep_rebinds(ctx.session.brep_scope(), params.feature.as_deref());
                Ok(BrepScopeInfo {
                    features,
                    resolution: None,
                    rebinds,
                })
            },
        )
        .off_tile(),
        command::<ObserveKinematicSweepParams, KinematicSweepOutcome>(
            "observe.kinematic_sweep",
            "Sweep an assembly occurrence or mate through waypoints and evaluate DOF residuals, clearance, and interference",
            "Kinematic Sweep",
            Group::Observe,
            None,
            |ctx, params| {
                crate::session::mate_solver::sweep_assembly_kinematics(ctx.session, &params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<DragDofParams, DragDofInfo>(
            cadio_model::commands::DRAG_DOF,
            "Drag an assembly occurrence or mate along its free DOF (interactive or 1-step undoable commit)",
            "Drag DOF",
            Group::Modify,
            None,
            |ctx, params| {
                let outcome = ctx
                    .session
                    .drag_dof(&params)
                    .map_err(CommandError::Refused)?;
                let placements = outcome
                    .placements
                    .iter()
                    .map(|(id, p)| {
                        (
                            id.clone(),
                            MatePlacementInfo {
                                x: p.x,
                                y: p.y,
                                z: p.z,
                                spin: p.spin,
                                tilt: p.tilt,
                                roll: p.roll,
                            },
                        )
                    })
                    .collect();
                Ok(DragDofInfo {
                    target: params.target,
                    committed: params.commit,
                    placements,
                    dof: outcome.dof,
                    rank: outcome.rank,
                    residual: outcome.residual,
                    status: outcome.status_label().to_owned(),
                    has_cycles: outcome.has_cycles,
                })
            },
        )
        .recorded()
        .off_tile(),
        command::<MatePreviewParams, MatePreviewInfo>(
            "ui.mate_preview",
            "Preview a single-joint scalar mate DOF transform non-mutatingly, cancel, or commit",
            "Preview mate DOF",
            Group::System,
            None,
            |ctx, params| {
                if params.cancel {
                    return Ok(MatePreviewInfo {
                        id: params.id,
                        active: false,
                        value: None,
                        committed: false,
                        solved_placement: None,
                    });
                }
                let value = params.value.ok_or_else(|| {
                    CommandError::Refused(
                        "specify `value` to preview or commit a mate DOF".to_owned(),
                    )
                })?;
                if params.commit {
                    ctx.registry.call(
                        cadio_model::commands::SET_MATE_VALUE,
                        json!({ "id": params.id, "value": value }),
                        ctx.session,
                        ctx.ui,
                    )?;
                    let solved_placement = ctx
                        .session
                        .solved_mates()
                        .and_then(|tree| {
                            let child = tree.mate(&params.id)?.child_entity.as_str();
                            tree.placement(child)
                        })
                        .map(|p| MatePlacementInfo {
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            spin: p.spin,
                            tilt: p.tilt,
                            roll: p.roll,
                        });
                    return Ok(MatePreviewInfo {
                        id: params.id,
                        active: false,
                        value: Some(value),
                        committed: true,
                        solved_placement,
                    });
                }
                let solved = ctx
                    .session
                    .preview_mate_value(&params.id, value)
                    .map_err(CommandError::Refused)?;
                let child_entity = solved
                    .mate(&params.id)
                    .map(|info| info.child_entity.as_str())
                    .unwrap_or("");
                let solved_placement = solved
                    .placement(child_entity)
                    .map(|p| MatePlacementInfo {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                        spin: p.spin,
                        tilt: p.tilt,
                        roll: p.roll,
                    });
                Ok(MatePreviewInfo {
                    id: params.id,
                    active: true,
                    value: Some(value),
                    committed: false,
                    solved_placement,
                })
            },
        )
        .off_tile(),
        command::<MateFromPicksParams, MateEntryInfo>(
            "doc.mate_from_picks",
            "Derive B-Rep face topology anchors for two picked occurrences and insert a parametric mate atomically",
            "Mate from picks",
            Group::Document,
            None,
            |ctx, params| {
                if params.id.trim().is_empty() {
                    return Err(CommandError::Refused(
                        "mate id cannot be empty".to_owned(),
                    ));
                }
                if params.parent_entity == params.child_entity {
                    return Err(CommandError::Refused(format!(
                        "cannot mate `{}` to itself: pick two distinct occurrences",
                        params.parent_entity
                    )));
                }
                let parent_anchor = crate::session::measure::derive_topology_anchor(
                    ctx.session,
                    &params.parent_entity,
                    params.parent_face,
                )
                .map_err(CommandError::Refused)?;
                let child_anchor = crate::session::measure::derive_topology_anchor(
                    ctx.session,
                    &params.child_entity,
                    params.child_face,
                )
                .map_err(CommandError::Refused)?;
                let outcome = ctx.registry.call(
                    cadio_model::commands::MATE,
                    json!({
                        "id": params.id,
                        "parent": parent_anchor,
                        "child": child_anchor,
                        "kind": params.kind,
                    }),
                    ctx.session,
                    ctx.ui,
                )?;
                serde_json::from_value(outcome.result).map_err(|err| {
                    CommandError::Refused(format!("failed to decode created mate: {err}"))
                })
            },
        )
        .off_tile(),
        command::<MateWizardParams, MateWizardInfo>(
            "ui.mate_wizard",
            "Start, update, commit, or cancel the interactive 2-pick assembly mate wizard",
            "Mate wizard",
            Group::System,
            None,
            |ctx, params| {
                if params.cancel && params.commit {
                    return Err(CommandError::Refused(
                        "specify either `commit` or `cancel`, not both".to_owned(),
                    ));
                }
                if params.cancel {
                    return Ok(MateWizardInfo {
                        active: false,
                        step: 0,
                        id: None,
                        parent_entity: None,
                        parent_face: None,
                        child_entity: None,
                        child_face: None,
                        kind: None,
                        committed: false,
                    });
                }
                if params.parent_entity.is_some() != params.parent_face.is_some() {
                    return Err(CommandError::Refused(
                        "specify both `parent_entity` and `parent_face`".to_owned(),
                    ));
                }
                if params.child_entity.is_some() != params.child_face.is_some() {
                    return Err(CommandError::Refused(
                        "specify both `child_entity` and `child_face`".to_owned(),
                    ));
                }
                if let (Some(pe), Some(pf)) = (&params.parent_entity, params.parent_face) {
                    crate::session::measure::derive_topology_anchor(ctx.session, pe, pf)
                        .map_err(CommandError::Refused)?;
                }
                if let (Some(ce), Some(cf)) = (&params.child_entity, params.child_face) {
                    crate::session::measure::derive_topology_anchor(ctx.session, ce, cf)
                        .map_err(CommandError::Refused)?;
                }
                if let (Some(pe), Some(ce)) = (&params.parent_entity, &params.child_entity)
                    && pe == ce
                {
                    return Err(CommandError::Refused(format!(
                        "cannot mate `{pe}` to itself: pick two distinct occurrences"
                    )));
                }
                let step = if params.parent_entity.is_none() {
                    1
                } else if params.child_entity.is_none() {
                    2
                } else {
                    3
                };
                Ok(MateWizardInfo {
                    active: true,
                    step,
                    id: params.id,
                    parent_entity: params.parent_entity,
                    parent_face: params.parent_face,
                    child_entity: params.child_entity,
                    child_face: params.child_face,
                    kind: params.kind,
                    committed: false,
                })
            },
        )
        .off_tile(),
    ]);
}
