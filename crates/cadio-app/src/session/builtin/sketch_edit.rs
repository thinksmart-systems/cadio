use super::*;

pub(super) fn geometry(commands: &mut Vec<Command>) {
    commands.extend([
        command::<SketchBeginParams, SketchInfo>(
            "sketch.rounded",
            "Draw a rounded outline (arc first)",
            "Rounded sketch",
            Group::Document,
            None,
            |ctx, params| {
                // The same sketch `sketch.begin` starts, with the Arc control armed, so the
                // second click of the outline is a bulge. It is in the palette so a person
                // who wants a rounded shape has one entry that gets there.
                ctx.session.resolve_plane_word(params.plane.as_deref())
                    .map_err(CommandError::InvalidParams)?;
                Ok(SketchInfo {
                    open: true,
                    plane: params.plane.unwrap_or_else(|| "xy".to_owned()),
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<SketchBeginParams, SketchInfo>(
            "sketch.begin",
            "Start drawing an outline",
            "Sketch",
            Group::Document,
            Some("s"),
            |ctx, params| {
                // The shell owns what is being drawn, so the command validates host
                // selection/plane/tool and the shell opens and frames the sketch.
                let tool = canonical_sketch_tool(params.tool.as_deref())
                    .map_err(CommandError::InvalidParams)?;
                let (plane, at, face) = if params.on_face == Some(true) {
                    let target = ctx
                        .session
                        .selected_planar_face_target()
                        .map_err(CommandError::Refused)?
                        .ok_or_else(|| {
                            CommandError::Refused(
                                "select a planar face first to sketch on it".to_owned(),
                            )
                        })?;
                    (
                        target.plane_name.to_owned(),
                        target.face_offset,
                        Some(format!("{}/face/{}", target.entity, target.face_index)),
                    )
                } else if let Some(plane_word) = params.plane.as_deref() {
                    ctx.session.resolve_plane_word(Some(plane_word))
                        .map_err(CommandError::InvalidParams)?;
                    (plane_word.to_owned(), 0.0, None)
                } else if params.on_face != Some(false)
                    && let Some(target) = ctx
                        .session
                        .selected_planar_face_target()
                        .map_err(CommandError::Refused)?
                {
                    (
                        target.plane_name.to_owned(),
                        target.face_offset,
                        Some(format!("{}/face/{}", target.entity, target.face_index)),
                    )
                } else {
                    ("xy".to_owned(), 0.0, None)
                };
                Ok(SketchInfo {
                    open: true,
                    plane,
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: tool.to_owned(),
                    at,
                    face,
                })
            },
        ),
        command::<NoParams, SketchInfo>(
            "sketch.cancel",
            "Stop drawing without making a body",
            "Cancel sketch",
            Group::Document,
            None,
            |_, _| {
                Ok(SketchInfo {
                    open: false,
                    plane: "xy".to_owned(),
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, SketchArcInfo>(
            "sketch.arc",
            "Make the next click an arc's through point",
            "Arc",
            Group::Document,
            None,
            |_, _| Ok(SketchArcInfo { arm: true }),
        )
        .off_tile(),
        command::<SketchAddParams, SketchAddInfo>(
            "sketch.add",
            "Add a point to the outline being drawn",
            "Add point",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchAddInfo {
                    open: true,
                    add: [params.x, params.y],
                })
            },
        )
        .off_tile(),
        command::<SketchAddParams, SketchHoverInfo>(
            "sketch.hover",
            "Move the active sketch cursor to viewport coordinates",
            "Hover sketch",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchHoverInfo {
                    open: true,
                    hover: [params.x, params.y],
                })
            },
        )
        .off_tile(),
        command::<NoParams, SketchInfo>(
            "sketch.close",
            "Close the outline and make a body of it",
            "Close outline",
            Group::Document,
            None,
            |_, _| {
                Ok(SketchInfo {
                    open: true,
                    plane: "xy".to_owned(),
                    depth: default_sketch_depth(),
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<SketchDepthParams, SketchInfo>(
            "sketch.set_depth",
            "Set how deep the outline will be extruded",
            "Sketch depth",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchInfo {
                    open: true,
                    plane: "xy".to_owned(),
                    depth: params.depth,
                    points: 0,
                    tool: "line".to_owned(),
                    at: 0.0,
                    face: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, SketchSnapInfo>(
            "sketch.toggle_snap",
            "Toggle grid snapping while drawing an outline",
            "Toggle snap",
            Group::Document,
            None,
            |_, _| Ok(SketchSnapInfo { toggle: true }),
        )
        .off_tile(),
        command::<SketchToolParams, SketchToolInfo>(
            "sketch.tool",
            "Switch the active sketch drawing tool (`line`, `rect`, `circle`, `center_rect`, or `slot`)",
            "Sketch tool",
            Group::Document,
            None,
            |_, params| {
                let tool = canonical_sketch_tool(Some(params.tool.as_str()))
                    .map_err(CommandError::InvalidParams)?;
                Ok(SketchToolInfo {
                    tool: tool.to_owned(),
                })
            },
        )
        .off_tile(),
        command::<SketchEditParams, SketchEditInfo>(
            "sketch.edit",
            "Re-enter an existing `doc.create_profile` feature in sketch mode on its host plane",
            "Edit sketch",
            Group::Document,
            None,
            |ctx, params| {
                let data = ctx
                    .session
                    .sketch_edit_data(&params.id)
                    .map_err(CommandError::Refused)?;
                Ok(SketchEditInfo {
                    open: true,
                    id: data.id,
                    plane: data.plane,
                    at: data.at,
                    depth: data.depth,
                    points: data.points,
                    arcs: data.arcs,
                })
            },
        )
        .off_tile(),
        command::<SketchMoveVertexParams, SketchMoveVertexInfo>(
            "sketch.move_vertex",
            "Move a vertex in the active sketch and re-solve active constraints",
            "Move vertex",
            Group::Document,
            None,
            |_, params| {
                if !params.x.is_finite() || !params.y.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "vertex coordinates must be finite".to_owned(),
                    ));
                }
                Ok(SketchMoveVertexInfo {
                    index: params.index,
                    x: params.x,
                    y: params.y,
                })
            },
        )
        .off_tile(),
        command::<SketchConstructionParams, SketchConstructionInfo>(
            "sketch.construction",
            "Toggle or set construction-line mode in the active sketch",
            "Construction",
            Group::Document,
            None,
            |_, params| {
                Ok(SketchConstructionInfo {
                    enabled: params.enabled.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<SketchOffsetParams, SketchOffsetInfo>(
            "sketch.offset",
            "Offset the closed loop in the active sketch outward (+) or inward (-)",
            "Offset",
            Group::Document,
            None,
            |_, params| {
                if !params.distance.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "offset distance must be finite".to_owned(),
                    ));
                }
                if params.distance.abs() < 1e-6 {
                    return Err(CommandError::Refused(
                        "offset distance must be non-zero".to_owned(),
                    ));
                }
                Ok(SketchOffsetInfo {
                    distance: params.distance,
                    applied: false,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectParams, SketchProjectInfo>(
            "sketch.project_edges",
            "Project visible scene body edges as reference geometry onto the active sketch plane",
            "Project edges",
            Group::Document,
            None,
            |ctx, params| {
                if let Some(id) = params.entity.as_deref() {
                    let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                        return Err(CommandError::Refused(format!("no feature `{id}`")));
                    };
                    if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                        return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                    }
                    if !feature.geometry {
                        return Err(CommandError::Refused(format!(
                            "`{id}` has no geometry edges to project"
                        )));
                    }
                    if feature.suppressed || feature.hidden {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is hidden or suppressed and cannot be projected"
                        )));
                    }
                    let visible = ctx
                        .session
                        .scene()
                        .into_iter()
                        .any(|entity| entity.visible && entity.id.to_string() == id);
                    if !visible {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not visible in the viewport"
                        )));
                    }
                }
                Ok(SketchProjectInfo {
                    entity: params.entity,
                    projected: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectReferenceParams, SketchProjectReferenceInfo>(
            "sketch.project_reference",
            "Project a 3D feature or edge onto the active sketch plane as reference geometry",
            "Project 3D reference",
            Group::Document,
            None,
            |ctx, params| {
                if params.edge.is_some() && params.entity.is_none() {
                    return Err(CommandError::Refused(
                        "specify `entity` when projecting a specific `edge`".to_owned(),
                    ));
                }
                if let Some(id) = params.entity.as_deref() {
                    let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                        return Err(CommandError::Refused(format!("no feature `{id}`")));
                    };
                    if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                        return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                    }
                    if !feature.geometry {
                        return Err(CommandError::Refused(format!(
                            "`{id}` has no geometry edges to project"
                        )));
                    }
                    if feature.suppressed || feature.hidden {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is hidden or suppressed and cannot be projected"
                        )));
                    }
                    let scene = ctx.session.scene();
                    let Some(scene_entity) = scene
                        .iter()
                        .find(|entity| entity.visible && entity.id.to_string() == id)
                    else {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not visible in the viewport"
                        )));
                    };
                    if let Some(edge_idx) = params.edge
                        && edge_idx >= scene_entity.edges.len()
                    {
                        return Err(CommandError::Refused(format!(
                            "edge index {edge_idx} is out of bounds for `{id}` ({} edges)",
                            scene_entity.edges.len()
                        )));
                    }
                }
                Ok(SketchProjectReferenceInfo {
                    entity: params.entity,
                    edge: params.edge,
                    projected: 0,
                    circles: 0,
                    references: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<SketchTrimParams, SketchTrimInfo>(
            "sketch.trim",
            "Trim a sketch segment at its intersections with other sketch or projected edges",
            "Trim",
            Group::Document,
            None,
            |_, params| {
                if let Some(pick) = params.pick
                    && (!pick[0].is_finite() || !pick[1].is_finite())
                {
                    return Err(CommandError::InvalidParams(
                        "trim `pick` coordinates must be finite".to_owned(),
                    ));
                }
                Ok(SketchTrimInfo {
                    segment: params.segment.unwrap_or(0),
                    construction: params.construction,
                    surviving: 0,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchMirrorParams, SketchMirrorInfo>(
            "sketch.mirror",
            "Mirror selected sketch geometry or points across a reference segment",
            "Mirror",
            Group::Document,
            None,
            |_, params| {
                let axis_count = usize::from(params.axis_segment.is_some())
                    + usize::from(params.axis_construction.is_some())
                    + usize::from(params.axis_projected.is_some());
                if axis_count > 1 {
                    return Err(CommandError::Refused(
                        "specify at most one of `axis_segment`, `axis_construction`, or `axis_projected`"
                            .to_owned(),
                    ));
                }
                Ok(SketchMirrorInfo {
                    mirrored: 0,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchExtendParams, SketchExtendInfo>(
            cadio_model::commands::SKETCH_EXTEND,
            "Extend a sketch segment's end along its own line to the nearest segment it meets",
            "Extend",
            Group::Document,
            None,
            |_, _| {
                Ok(SketchExtendInfo {
                    segment: 0,
                    construction: false,
                    from: [0.0, 0.0],
                    to: [0.0, 0.0],
                })
            },
        )
        .off_tile(),
        command::<SketchFilletParams, SketchFilletInfo>(
            cadio_model::commands::SKETCH_FILLET,
            "Round the corner where two sketch segments meet with a tangent arc",
            "Fillet",
            Group::Document,
            None,
            |_, params| {
                if !params.radius.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "fillet radius must be finite".to_owned(),
                    ));
                }
                if params.radius <= 0.0 {
                    return Err(CommandError::Refused(
                        "fillet radius must be greater than zero".to_owned(),
                    ));
                }
                if params.segment == params.other_segment {
                    return Err(CommandError::Refused(
                        "a fillet joins two distinct segments".to_owned(),
                    ));
                }
                Ok(SketchFilletInfo {
                    segment: params.segment,
                    other_segment: params.other_segment,
                    radius: params.radius,
                    tangent_length: 0.0,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchChamferParams, SketchChamferInfo>(
            cadio_model::commands::SKETCH_CHAMFER,
            "Bevel the corner where two sketch segments meet",
            "Chamfer",
            Group::Document,
            None,
            |_, params| {
                let distance2 = params.distance2.unwrap_or(params.distance1);
                if !params.distance1.is_finite() || !distance2.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "chamfer distances must be finite".to_owned(),
                    ));
                }
                if params.distance1 <= 0.0 || distance2 <= 0.0 {
                    return Err(CommandError::Refused(
                        "chamfer distances must be greater than zero".to_owned(),
                    ));
                }
                if params.segment == params.other_segment {
                    return Err(CommandError::Refused(
                        "a chamfer joins two distinct segments".to_owned(),
                    ));
                }
                Ok(SketchChamferInfo {
                    segment: params.segment,
                    other_segment: params.other_segment,
                    distance1: params.distance1,
                    distance2,
                    points: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectPickedParams, SketchProjectPickedInfo>(
            "sketch.project_picked",
            "Project a picked 3D body face or edge onto the active sketch plane as dashed reference geometry",
            "Project picked",
            Group::Document,
            None,
            |ctx, params| {
                if params.face.is_some() && params.edge.is_some() {
                    return Err(CommandError::Refused(
                        "specify either `face` or `edge`, not both".to_owned(),
                    ));
                }
                if (params.face.is_some() || params.edge.is_some()) && params.entity.is_none() {
                    return Err(CommandError::Refused(
                        "specify `entity` when projecting a specific `face` or `edge`".to_owned(),
                    ));
                }
                if let Some(id) = params.entity.as_deref() {
                    let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                        return Err(CommandError::Refused(format!("no feature `{id}`")));
                    };
                    if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                        return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                    }
                    if !feature.geometry {
                        return Err(CommandError::Refused(format!(
                            "`{id}` has no geometry edges to project"
                        )));
                    }
                    if feature.suppressed || feature.hidden {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is hidden or suppressed and cannot be projected"
                        )));
                    }
                    let scene = ctx.session.scene();
                    let Some(scene_entity) = scene
                        .iter()
                        .find(|entity| entity.visible && entity.id.to_string() == id)
                    else {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not visible in the viewport"
                        )));
                    };
                    if let Some(face_idx) = params.face {
                        crate::session::measure::face_boundary_curves_world(ctx.session, id, face_idx)
                            .map_err(CommandError::Refused)?;
                    }
                    if let Some(edge_idx) = params.edge
                        && edge_idx >= scene_entity.edges.len()
                    {
                        return Err(CommandError::Refused(format!(
                            "edge index {edge_idx} is out of bounds for `{id}` ({} edges)",
                            scene_entity.edges.len()
                        )));
                    }
                }
                Ok(SketchProjectPickedInfo {
                    entity: params.entity,
                    face: params.face,
                    edge: params.edge,
                    projected: 0,
                    circles: 0,
                    references: Vec::new(),
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn constraints(commands: &mut Vec<Command>) {
    commands.extend([
        command::<SketchSelectSegmentParams, SketchSelectSegmentInfo>(
            "sketch.select_segment",
            "Select or clear active sketch segments for constraint assignment",
            "Select segment",
            Group::Document,
            None,
            |_, params| {
                if params.clear == Some(true) && params.segment.is_some() {
                    return Err(CommandError::InvalidParams(
                        "specify either `segment` or `clear: true`, not both".to_owned(),
                    ));
                }
                Ok(SketchSelectSegmentInfo {
                    segment: params.segment,
                    clear: params.clear.unwrap_or(params.segment.is_none()),
                })
            },
        )
        .off_tile(),
        command::<SketchConstrainParams, SketchConstrainInfo>(
            "sketch.constrain",
            "Assign a 2D geometric constraint (`horizontal`, `vertical`, `equal`, `concentric`, `distance`, `parallel`, `perpendicular`, `fixed`, `tangent`, `radius`, `coincident`, or `angle`)",
            "Constrain",
            Group::Document,
            None,
            |_, params| {
                let has_fixed =
                    params.vertex.is_some() || params.x.is_some() || params.y.is_some();
                let has_tangent = params.line.is_some() || params.arc.is_some();
                match params.kind {
                    SketchConstraintKind::Horizontal | SketchConstraintKind::Vertical => {
                        if params.value.is_some() {
                            return Err(CommandError::Refused(
                                "`horizontal`/`vertical` constraint does not take `value`"
                                    .to_owned(),
                            ));
                        }
                        if params.other_segment.is_some()
                            || params.projected_index.is_some()
                            || params.points.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`horizontal`/`vertical` constraint acts on a single `segment`"
                                    .to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Equal => {
                        if params.value.is_some()
                            || params.projected_index.is_some()
                            || params.points.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`equal` constraint acts on `segment` and `other_segment`"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`equal` constraint requires two distinct segments".to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Concentric => {
                        if params.value.is_some()
                            || params.points.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`concentric` constraint does not take `value`, `points`, `vertex`/`x`/`y`, or `line`/`arc`"
                                    .to_owned(),
                            ));
                        }
                        if params.other_segment.is_some() && params.projected_index.is_some() {
                            return Err(CommandError::Refused(
                                "specify either `other_segment` or `projected_index`, not both"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`concentric` constraint requires two distinct arcs".to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Distance => {
                        if params.other_segment.is_some()
                            || params.projected_index.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`distance` constraint acts on `segment` or `points` with `value`"
                                    .to_owned(),
                            ));
                        }
                        if params.segment.is_some() && params.points.is_some() {
                            return Err(CommandError::Refused(
                                "specify either `segment` or `points`, not both".to_owned(),
                            ));
                        }
                        if let Some([a, b]) = params.points
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`distance` constraint requires two distinct vertices".to_owned(),
                            ));
                        }
                        let Some(value) = params.value else {
                            return Err(CommandError::Refused(
                                "`distance` constraint requires a positive `value`".to_owned(),
                            ));
                        };
                        if !value.is_finite() || value <= 0.0 {
                            return Err(CommandError::Refused(format!(
                                "`distance` constraint requires a finite positive `value`, got {value}"
                            )));
                        }
                    }
                    SketchConstraintKind::Parallel | SketchConstraintKind::Perpendicular => {
                        let name = if matches!(params.kind, SketchConstraintKind::Parallel) {
                            "parallel"
                        } else {
                            "perpendicular"
                        };
                        if params.value.is_some()
                            || params.points.is_some()
                            || params.projected_index.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(format!(
                                "`{name}` constraint acts on `segment` and `other_segment`"
                            )));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(format!(
                                "`{name}` constraint requires two distinct segments"
                            )));
                        }
                    }
                    SketchConstraintKind::Fixed => {
                        if params.segment.is_some()
                            || params.other_segment.is_some()
                            || params.points.is_some()
                            || params.projected_index.is_some()
                            || params.value.is_some()
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`fixed` constraint acts on `vertex` and optional `(x, y)`"
                                    .to_owned(),
                            ));
                        }
                        if params.x.is_some() != params.y.is_some() {
                            return Err(CommandError::Refused(
                                "`fixed` constraint requires both `x` and `y` when specifying coordinates"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(x), Some(y)) = (params.x, params.y)
                            && (!x.is_finite() || !y.is_finite())
                        {
                            return Err(CommandError::Refused(
                                "`fixed` constraint coordinates `x` and `y` must be finite"
                                    .to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Tangent => {
                        if params.points.is_some()
                            || params.value.is_some()
                            || params.projected_index.is_some()
                            || has_fixed
                        {
                            return Err(CommandError::Refused(
                                "`tangent` constraint acts on `line`/`arc` or `segment`/`other_segment`"
                                    .to_owned(),
                            ));
                        }
                        if has_tangent
                            && (params.segment.is_some() || params.other_segment.is_some())
                        {
                            return Err(CommandError::Refused(
                                "specify either `line`/`arc` or `segment`/`other_segment` for `tangent`, not both"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(l), Some(a)) = (params.line, params.arc)
                            && l == a
                        {
                            return Err(CommandError::Refused(
                                "`tangent` constraint requires a distinct `line` and `arc`"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`tangent` constraint requires two distinct segments".to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Radius => {
                        if params.other_segment.is_some()
                            || params.projected_index.is_some()
                            || params.points.is_some()
                            || params.line.is_some()
                            || has_fixed
                        {
                            return Err(CommandError::Refused(
                                "`radius` constraint acts on `arc` (or `segment`) with a positive `value`"
                                    .to_owned(),
                            ));
                        }
                        if params.arc.is_some() && params.segment.is_some() {
                            return Err(CommandError::Refused(
                                "specify either `arc` or `segment` for `radius`, not both"
                                    .to_owned(),
                            ));
                        }
                        let Some(value) = params.value else {
                            return Err(CommandError::Refused(
                                "`radius` constraint requires a positive `value`".to_owned(),
                            ));
                        };
                        if !value.is_finite() || value <= 0.0 {
                            return Err(CommandError::Refused(format!(
                                "`radius` constraint requires a finite positive `value`, got {value}"
                            )));
                        }
                    }
                    SketchConstraintKind::Coincident => {
                        if params.segment.is_some()
                            || params.other_segment.is_some()
                            || params.projected_index.is_some()
                            || params.value.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`coincident` constraint acts on `points: [a, b]`".to_owned(),
                            ));
                        }
                        let Some([a, b]) = params.points else {
                            return Err(CommandError::Refused(
                                "`coincident` constraint requires `points: [a, b]`".to_owned(),
                            ));
                        };
                        if a == b {
                            return Err(CommandError::Refused(
                                "`coincident` constraint requires two distinct vertices".to_owned(),
                            ));
                        }
                    }
                    SketchConstraintKind::Angle => {
                        if params.points.is_some()
                            || params.projected_index.is_some()
                            || has_fixed
                            || has_tangent
                        {
                            return Err(CommandError::Refused(
                                "`angle` constraint acts on `segment` and `other_segment` with `value` in degrees"
                                    .to_owned(),
                            ));
                        }
                        if let (Some(a), Some(b)) = (params.segment, params.other_segment)
                            && a == b
                        {
                            return Err(CommandError::Refused(
                                "`angle` constraint requires two distinct segments".to_owned(),
                            ));
                        }
                        let Some(value) = params.value else {
                            return Err(CommandError::Refused(
                                "`angle` constraint requires a `value` in [0, 180] degrees"
                                    .to_owned(),
                            ));
                        };
                        if !value.is_finite() || !(0.0..=180.0).contains(&value) {
                            return Err(CommandError::Refused(format!(
                                "`angle` constraint requires a finite `value` in [0, 180] degrees, got {value}"
                            )));
                        }
                    }
                }
                Ok(SketchConstrainInfo {
                    count: 0,
                    status: "Under-constrained (0 DOF)".to_owned(),
                    dof: 0,
                    residual: 0.0,
                })
            },
        )
        .off_tile(),
        command::<SketchPlaneParams, SketchPlaneInfo>(
            "sketch.plane",
            "Switch an empty sketch to a coordinate or datum plane",
            "Sketch plane",
            Group::Document,
            None,
            |ctx, params| {
                let name = params.plane.trim();
                let normalized = name.to_ascii_lowercase();
                let name = if matches!(normalized.as_str(), "xy" | "xz" | "yz") { normalized.as_str() } else { name };
                ctx.session.resolve_plane_word(Some(name)).map_err(CommandError::InvalidParams)?;
                Ok(SketchPlaneInfo { plane: name.to_owned() })
            },
        )
        .off_tile(),
        command::<NoParams, SketchUndoInfo>(
            "sketch.undo_point",
            "Undo the last sketch character, arc bulge, or vertex",
            "Undo point",
            Group::Document,
            None,
            |_, _| Ok(SketchUndoInfo { undone: true }),
        )
        .off_tile(),
        command::<SketchInputParams, SketchInputInfo>(
            "sketch.input",
            "Apply or preview numeric coordinates, dimensions, or `=<expr>` parameter formulas in the active sketch",
            "Sketch input",
            Group::Document,
            None,
            |ctx, params| {
                let trimmed = params.value.trim();
                if let Some(raw_expr) = trimmed.strip_prefix('=') {
                    let expr = raw_expr.trim();
                    if params.commit {
                        if expr.is_empty() {
                            return Err(CommandError::Refused(
                                "sketch formula after `=` cannot be empty".to_owned(),
                            ));
                        }
                        let val = cadio_model::evaluate_expression(
                            expr,
                            ctx.session.evaluated_parameters(),
                        )
                        .map_err(|err| CommandError::Refused(err.to_string()))?;
                        if !val.is_finite() || val <= 0.0 {
                            return Err(CommandError::Refused(format!(
                                "sketch formula `={expr}` must evaluate to a finite positive number, got {val}"
                            )));
                        }
                    }
                } else {
                    validate_sketch_input_syntax(&params.value)
                        .map_err(CommandError::InvalidParams)?;
                }
                Ok(SketchInputInfo {
                    accepted: true,
                    value: trimmed.to_owned(),
                    commit: params.commit,
                })
            },
        )
        .off_tile(),
        command::<SketchSolveParams, SketchSolveInfo>(
            "sketch.solve",
            "Solve active or explicit 2D sketch geometry via kernel SketchSystem2",
            "Solve sketch",
            Group::Document,
            None,
            |_, params| {
                if let Some(iters) = params.max_iterations
                    && iters == 0
                {
                    return Err(CommandError::InvalidParams(
                        "`max_iterations` must be at least 1".to_owned(),
                    ));
                }
                if let Some(tol) = params.tolerance
                    && (!tol.is_finite() || tol <= 0.0)
                {
                    return Err(CommandError::InvalidParams(
                        "`tolerance` must be finite and > 0".to_owned(),
                    ));
                }
                let mut opts = cadio_kernel::constraint::SolveOptions::default();
                if let Some(iters) = params.max_iterations {
                    opts.max_iterations = iters;
                }
                if let Some(tol) = params.tolerance {
                    opts.tolerance = tol;
                }

                if let Some(raw_pts) = params.points {
                    let mut points: Vec<cadio_model::Point2> = raw_pts
                        .iter()
                        .map(|p| {
                            if !p[0].is_finite() || !p[1].is_finite() {
                                Err(CommandError::InvalidParams(
                                    "sketch.solve points must be finite".to_owned(),
                                ))
                            } else {
                                Ok(cadio_model::Point2::new(p[0], p[1]))
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let mut arcs: Vec<(usize, cadio_model::Point2)> = params
                        .arcs
                        .unwrap_or_default()
                        .into_iter()
                        .map(|a| {
                            if !a.through[0].is_finite() || !a.through[1].is_finite() {
                                Err(CommandError::InvalidParams(
                                    "sketch.solve arc through point must be finite".to_owned(),
                                ))
                            } else {
                                Ok((a.after, cadio_model::Point2::new(a.through[0], a.through[1])))
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let constraints = params.constraints.unwrap_or_default();
                    let circles: Vec<(cadio_model::Point2, f64)> = params
                        .circles
                        .unwrap_or_default()
                        .into_iter()
                        .map(|c| {
                            if !c.center[0].is_finite()
                                || !c.center[1].is_finite()
                                || !c.radius.is_finite()
                                || c.radius <= 0.0
                            {
                                Err(CommandError::InvalidParams(
                                    "sketch.solve circles require finite centers and positive radius"
                                        .to_owned(),
                                ))
                            } else {
                                Ok((cadio_model::Point2::new(c.center[0], c.center[1]), c.radius))
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let lines = params.lines.unwrap_or_default();
                    for &[a, b] in &lines {
                        if a >= points.len() || b >= points.len() {
                            return Err(CommandError::Refused(format!(
                                "line endpoints [{a}, {b}] out of bounds ({} points)",
                                points.len()
                            )));
                        }
                    }
                    let explicit_lines = (!lines.is_empty()).then_some(lines.as_slice());
                    let report = crate::session::sketch_constraints::solve_mixed_system2(
                        &mut points,
                        &mut arcs,
                        explicit_lines,
                        &circles,
                        &constraints,
                        &[],
                        None,
                        &opts,
                    );
                    return Ok(SketchSolveInfo {
                        status: crate::session::sketch_constraints::constraint_status_label(report.status)
                            .to_owned(),
                        dof: report.dof,
                        rank: report.rank,
                        residual: report.residual,
                        iterations: report.iterations,
                    });
                }

                Ok(SketchSolveInfo {
                    status: "well_constrained".to_owned(),
                    dof: 0,
                    rank: 0,
                    residual: 0.0,
                    iterations: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchAddSplineParams, SketchAddSplineInfo>(
            "sketch.add_spline",
            "Add a 2D polynomial or rational B-spline curve to the active sketch",
            "Add spline",
            Group::Document,
            None,
            |_, params| {
                let spline = build_validated_sketch_spline(&params)
                    .map_err(CommandError::InvalidParams)?;
                Ok(SketchAddSplineInfo {
                    index: 0,
                    degree: spline.degree,
                    control_points: spline.control_points.len(),
                    sampled_points: 33,
                })
            },
        )
        .off_tile(),
        command::<SketchPatternLinearParams, SketchPatternLinearInfo>(
            "sketch.pattern_linear",
            "Duplicate targeted or active sketch entities linearly within the active sketch",
            "Sketch linear pattern",
            Group::Document,
            None,
            |_, params| {
                crate::session::sketch_constraints::pattern_points_linear(
                    &[cadio_model::Point2::new(0.0, 0.0)],
                    params.direction,
                    params.count,
                    params.spacing,
                )
                .map_err(CommandError::InvalidParams)?;
                Ok(SketchPatternLinearInfo {
                    copies: params.count - 1,
                    total_contours: 0,
                    total_splines: 0,
                    total_construction: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchPatternCircularParams, SketchPatternCircularInfo>(
            "sketch.pattern_circular",
            "Duplicate targeted or active sketch entities circularly around a 2D center",
            "Sketch circular pattern",
            Group::Document,
            None,
            |_, params| {
                crate::session::sketch_constraints::pattern_points_circular(
                    &[cadio_model::Point2::new(0.0, 0.0)],
                    params.center,
                    params.count,
                    params.angle_degrees,
                )
                .map_err(CommandError::InvalidParams)?;
                Ok(SketchPatternCircularInfo {
                    copies: params.count - 1,
                    total_contours: 0,
                    total_splines: 0,
                    total_construction: 0,
                })
            },
        )
        .off_tile(),
        command::<SketchProjectEdgeParams, SketchProjectEdgeInfo>(
            "sketch.project_edge",
            "Project a specific 3D edge onto the active sketch plane as associative dashed reference geometry",
            "Project 3D edge",
            Group::Document,
            None,
            |ctx, params| {
                let plane = ctx.session.resolve_plane_word(params.plane.as_deref())
                    .map_err(CommandError::InvalidParams)?;
                let link = ctx.session.project_edge(&params.entity, params.edge, plane)
                    .map_err(CommandError::Refused)?;
                Ok(SketchProjectEdgeInfo {
                    entity: params.entity,
                    edge: params.edge,
                    projected: usize::from(!link.segments.is_empty()),
                    circles: 0,
                    link,
                })
            },
        )
        .off_tile(),
    ]);
}
