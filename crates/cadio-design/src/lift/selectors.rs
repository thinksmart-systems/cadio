//! Lifting helpers for semantic topology selector command variants (`doc.fillet`,
//! `doc.chamfer`, `doc.shell`, `doc.draft`).

use cadio_model::Record;
use cadio_model::commands::{ChamferParams, DraftParams, FilletParams, ShellParams};
use cadio_model::commands::{DirectionRef, PlaneRef};
use cadio_model::selector::{Axis, EdgeSelector, FaceSelector, SurfaceKindFilter};

use super::{
    LiftContext, SourceWriter, UsedImports, opt_str_owned, push_direction_ref_expr,
    push_plane_ref_expr, push_vec3_fields, rust_str, strip_part_prefix,
};

fn axis_ident(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "Axis::X",
        Axis::Y => "Axis::Y",
        Axis::Z => "Axis::Z",
    }
}

fn surface_kind_ident(kind: SurfaceKindFilter) -> &'static str {
    match kind {
        SurfaceKindFilter::Plane => "SurfaceKindFilter::Plane",
        SurfaceKindFilter::Cylinder => "SurfaceKindFilter::Cylinder",
        SurfaceKindFilter::Cone => "SurfaceKindFilter::Cone",
        SurfaceKindFilter::Sphere => "SurfaceKindFilter::Sphere",
        SurfaceKindFilter::Torus => "SurfaceKindFilter::Torus",
        SurfaceKindFilter::Nurbs => "SurfaceKindFilter::Nurbs",
    }
}

fn push_face_leaf_suffix(
    w: &mut SourceWriter,
    selector: &FaceSelector,
    path: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) -> bool {
    match selector {
        FaceSelector::Top => w.push_str(".top()"),
        FaceSelector::Bottom => w.push_str(".bottom()"),
        FaceSelector::Front => w.push_str(".front()"),
        FaceSelector::Back => w.push_str(".back()"),
        FaceSelector::Left => w.push_str(".left()"),
        FaceSelector::Right => w.push_str(".right()"),
        FaceSelector::Sides => w.push_str(".sides()"),
        FaceSelector::MaxAxis { axis } => w.push_str(&format!(".max_axis({})", axis_ident(*axis))),
        FaceSelector::MinAxis { axis } => w.push_str(&format!(".min_axis({})", axis_ident(*axis))),
        FaceSelector::CoordGt { axis, value } => {
            w.push_str(&format!(".coord_gt({}, ", axis_ident(*axis)));
            w.push_field(
                *value,
                record,
                record_index,
                &format!("{path}.value"),
                "value",
                bindings,
            );
            w.push_str(")");
        }
        FaceSelector::CoordLt { axis, value } => {
            w.push_str(&format!(".coord_lt({}, ", axis_ident(*axis)));
            w.push_field(
                *value,
                record,
                record_index,
                &format!("{path}.value"),
                "value",
                bindings,
            );
            w.push_str(")");
        }
        FaceSelector::SurfaceKind { surface } => {
            w.push_str(&format!(".surface_kind({})", surface_kind_ident(*surface)))
        }
        FaceSelector::Bore => w.push_str(".bore()"),
        FaceSelector::Boss => w.push_str(".boss()"),
        FaceSelector::CreatedBy { feature } => w.push_str(&format!(".created_by({feature:?})")),
        _ => return false,
    }
    true
}

fn push_face_selector_expr(
    w: &mut SourceWriter,
    selector: &FaceSelector,
    path: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    if matches!(selector, FaceSelector::All) {
        w.push_str("faces()");
        return;
    }
    match selector {
        FaceSelector::And { selectors } => {
            w.push_str("faces()");
            for (idx, child) in selectors.iter().enumerate() {
                let child_path = format!("{path}.selectors[{idx}]");
                if !push_face_leaf_suffix(w, child, &child_path, record, record_index, bindings) {
                    w.push_str(".and(");
                    push_face_selector_expr(w, child, &child_path, record, record_index, bindings);
                    w.push_str(")");
                }
            }
        }
        FaceSelector::Or { selectors } => {
            for (idx, child) in selectors.iter().enumerate() {
                if idx > 0 {
                    w.push_str(".or(");
                }
                let child_path = format!("{path}.selectors[{idx}]");
                push_face_selector_expr(w, child, &child_path, record, record_index, bindings);
                if idx > 0 {
                    w.push_str(")");
                }
            }
        }
        FaceSelector::Not { selector: inner } => {
            push_face_selector_expr(
                w,
                inner,
                &format!("{path}.selector"),
                record,
                record_index,
                bindings,
            );
            w.push_str(".not()");
        }
        leaf => {
            w.push_str("faces()");
            let _ = push_face_leaf_suffix(w, leaf, path, record, record_index, bindings);
        }
    }
}

fn push_edge_leaf_suffix(
    w: &mut SourceWriter,
    selector: &EdgeSelector,
    path: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) -> bool {
    match selector {
        EdgeSelector::Vertical => w.push_str(".vertical()"),
        EdgeSelector::Horizontal => w.push_str(".horizontal()"),
        EdgeSelector::TopRim => w.push_str(".top_rim()"),
        EdgeSelector::BottomRim => w.push_str(".bottom_rim()"),
        EdgeSelector::OuterRim => w.push_str(".outer_rim()"),
        EdgeSelector::Convex => w.push_str(".convex()"),
        EdgeSelector::Concave => w.push_str(".concave()"),
        EdgeSelector::Sharp { min_deg } => {
            w.push_str(".sharp(");
            w.push_field(
                *min_deg,
                record,
                record_index,
                &format!("{path}.min_deg"),
                "min_deg",
                bindings,
            );
            w.push_str(")");
        }
        EdgeSelector::SeamOf { feature } => w.push_str(&format!(".seam_of({feature:?})")),
        EdgeSelector::OnFaces { faces } => {
            w.push_str(".on_faces(");
            push_face_selector_expr(
                w,
                faces,
                &format!("{path}.faces"),
                record,
                record_index,
                bindings,
            );
            w.push_str(")");
        }
        EdgeSelector::Between { a, b } => {
            w.push_str(".between(");
            push_face_selector_expr(w, a, &format!("{path}.a"), record, record_index, bindings);
            w.push_str(", ");
            push_face_selector_expr(w, b, &format!("{path}.b"), record, record_index, bindings);
            w.push_str(")");
        }
        _ => return false,
    }
    true
}

fn push_edge_selector_expr(
    w: &mut SourceWriter,
    selector: &EdgeSelector,
    path: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    if matches!(selector, EdgeSelector::All) {
        w.push_str("edges()");
        return;
    }
    match selector {
        EdgeSelector::And { selectors } => {
            w.push_str("edges()");
            for (idx, child) in selectors.iter().enumerate() {
                let child_path = format!("{path}.selectors[{idx}]");
                if !push_edge_leaf_suffix(w, child, &child_path, record, record_index, bindings) {
                    w.push_str(".and(");
                    push_edge_selector_expr(w, child, &child_path, record, record_index, bindings);
                    w.push_str(")");
                }
            }
        }
        EdgeSelector::Or { selectors } => {
            for (idx, child) in selectors.iter().enumerate() {
                if idx > 0 {
                    w.push_str(".or(");
                }
                let child_path = format!("{path}.selectors[{idx}]");
                push_edge_selector_expr(w, child, &child_path, record, record_index, bindings);
                if idx > 0 {
                    w.push_str(")");
                }
            }
        }
        EdgeSelector::Not { selector: inner } => {
            push_edge_selector_expr(
                w,
                inner,
                &format!("{path}.selector"),
                record,
                record_index,
                bindings,
            );
            w.push_str(".not()");
        }
        leaf => {
            w.push_str("edges()");
            let _ = push_edge_leaf_suffix(w, leaf, path, record, record_index, bindings);
        }
    }
}

pub(super) fn finish_fillet_fallback(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    p: &FilletParams,
) {
    if let Some(chordal_width) = p.chordal_width {
        w.push_str(", chordal_width: Some(");
        w.push_field(
            chordal_width,
            record,
            record_index,
            "chordal_width",
            "chordal_width",
            bindings,
        );
        w.push_str(")");
    }
    if let Some(continuity) = p.continuity {
        imports.cmd_imports.insert("BlendContinuityMode");
        let variant = match continuity {
            cadio_model::commands::BlendContinuityMode::G1 => "G1",
            cadio_model::commands::BlendContinuityMode::G2 => "G2",
        };
        w.push_str(&format!(
            ", continuity: Some(BlendContinuityMode::{variant})"
        ));
    }
    finish_edge_fallback(
        w,
        imports,
        bindings,
        record,
        record_index,
        p.selector.as_ref(),
    );
}

pub(super) fn finish_edge_fallback(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    selector: Option<&cadio_model::EdgeSelector>,
) {
    if let Some(sel) = selector {
        imports.selectors = true;
        w.push_str(", selector: Some(");
        push_edge_selector_expr(w, sel, "selector", record, record_index, bindings);
        w.push_str(".into_selector())");
    }
    w.push_line(", ..Default::default() }))");
    w.push_line("        .expect(\"valid unique feature id\")");
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_lift_fillet_selector(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    feature_id: &str,
    target: &str,
    p: &FilletParams,
) -> bool {
    let Some(selector) = &p.selector else {
        return false;
    };
    if p.edges.is_some()
        || p.edge_ids.is_some()
        || p.seed_edge.is_some()
        || p.tangent_chain
        || p.angle_tolerance.is_some()
        || p.chordal_width.is_some()
        || p.overflow_mode.is_some()
        || p.keep_edges.is_some()
        || p.keep_edge_ids.is_some()
        || p.continuity.is_some()
    {
        return false;
    }
    imports.selectors = true;
    w.push_str(&format!(
        "        .fillet_selected({}, {}, ",
        rust_str(feature_id),
        rust_str(target),
    ));
    push_edge_selector_expr(w, selector, "selector", record, record_index, bindings);
    w.push_str(", ");
    w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
    w.push_line(")");
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lift_shell_record(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    part_name: &str,
    feature_id: &str,
    entity_ids: &[String],
) -> Result<Option<String>, String> {
    let p: ShellParams = serde_json::from_value(record.params.clone())
        .map_err(|e| format!("invalid {} params: {e}", cadio_model::commands::SHELL))?;
    let target = super::strip_part_prefix(part_name, &p.id);
    let start_line = w.current_line();
    if let Some(selector) = &p.selector {
        imports.selectors = true;
        w.push_str(&format!(
            "        .shell_selected({}, {}, ",
            rust_str(feature_id),
            rust_str(target)
        ));
        w.push_field(p.wall, record, record_index, "wall", "wall", bindings);
        w.push_str(", ");
        push_face_selector_expr(w, selector, "selector", record, record_index, bindings);
        w.push_line(")");
    } else if let Some(face_ids) = &p.face_ids {
        imports.cmd_imports.insert("Command");
        imports.cmd_imports.insert("ShellParams");
        let items = face_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        w.push_str(&format!(
            "        .feature({}, Command::Shell(ShellParams {{ id: {}.to_owned(), wall: ",
            rust_str(feature_id),
            rust_str(&p.id),
        ));
        w.push_field(p.wall, record, record_index, "wall", "wall", bindings);
        w.push_line(&format!(
            ", open: None, face_ids: Some(vec![{items}]), selector: None }}))"
        ));
        w.push_line("        .expect(\"valid unique feature id\")");
    } else {
        let open = p.open.as_deref().unwrap_or("top");
        w.push_str(&format!(
            "        .shell({}, {}, ",
            rust_str(feature_id),
            rust_str(target)
        ));
        w.push_field(p.wall, record, record_index, "wall", "wall", bindings);
        w.push_line(&format!(", {})", rust_str(open)));
    }
    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok(Some(feature_id.to_owned()))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_lift_chamfer_selector(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    feature_id: &str,
    target: &str,
    p: &ChamferParams,
) -> bool {
    let Some(selector) = &p.selector else {
        return false;
    };
    if p.edges.is_some()
        || p.edge_ids.is_some()
        || p.seed_edge.is_some()
        || p.tangent_chain
        || p.angle_tolerance.is_some()
        || p.distance_a.is_some()
        || p.distance_b.is_some()
        || p.angle.is_some()
    {
        return false;
    }
    imports.selectors = true;
    w.push_str(&format!(
        "        .chamfer_selected({}, {}, ",
        rust_str(feature_id),
        rust_str(target),
    ));
    push_edge_selector_expr(w, selector, "selector", record, record_index, bindings);
    w.push_str(", ");
    w.push_field(
        p.distance,
        record,
        record_index,
        "distance",
        "distance",
        bindings,
    );
    w.push_line(")");
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lift_draft_record(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    part_name: &str,
    feature_id: &str,
    entity_ids: &[String],
) -> Result<Option<String>, String> {
    let p: DraftParams = serde_json::from_value(record.params.clone())
        .map_err(|e| format!("invalid {} params: {e}", cadio_model::commands::DRAFT))?;
    let target = strip_part_prefix(part_name, &p.id);
    let start_line = w.current_line();
    let faces = p
        .faces
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(selector) = &p.selector
        && p.unit.is_none()
        && p.face_ids.is_none()
    {
        imports.selectors = true;
        w.push_str(&format!(
            "        .draft_selected({}, {}, ",
            rust_str(feature_id),
            rust_str(target),
        ));
        push_face_selector_expr(w, selector, "selector", record, record_index, bindings);
        w.push_str(", ");
        match &p.neutral_plane {
            PlaneRef::Named(name) => w.push_str(&rust_str(name)),
            PlaneRef::Explicit(_) => push_plane_ref_expr(
                w,
                imports,
                &p.neutral_plane,
                "neutral_plane",
                record,
                record_index,
                bindings,
            ),
        }
        w.push_str(", ");
        match &p.pull_direction {
            DirectionRef::Named(name) => w.push_str(&rust_str(name)),
            DirectionRef::Vector(vec) => {
                w.push_str("[");
                push_vec3_fields(w, vec, "pull_direction", record, record_index, bindings);
                w.push_str("]");
            }
        }
        w.push_str(", ");
        w.push_field(
            p.angle_degrees,
            record,
            record_index,
            "angle_degrees",
            "angle_degrees",
            bindings,
        );
        w.push_line(")");
    } else if p.unit.is_none() && p.face_ids.is_none() {
        w.push_str(&format!(
            "        .draft({}, {}, [{faces}], ",
            rust_str(feature_id),
            rust_str(target),
        ));
        match &p.neutral_plane {
            PlaneRef::Named(name) => w.push_str(&rust_str(name)),
            PlaneRef::Explicit(_) => push_plane_ref_expr(
                w,
                imports,
                &p.neutral_plane,
                "neutral_plane",
                record,
                record_index,
                bindings,
            ),
        }
        w.push_str(", ");
        match &p.pull_direction {
            DirectionRef::Named(name) => w.push_str(&rust_str(name)),
            DirectionRef::Vector(vec) => {
                w.push_str("[");
                push_vec3_fields(w, vec, "pull_direction", record, record_index, bindings);
                w.push_str("]");
            }
        }
        w.push_str(", ");
        w.push_field(
            p.angle_degrees,
            record,
            record_index,
            "angle_degrees",
            "angle_degrees",
            bindings,
        );
        w.push_line(")");
    } else {
        imports.cmd_imports.insert("Command");
        imports.cmd_imports.insert("DraftParams");
        w.push_str(&format!(
            "        .feature({}, Command::Draft(DraftParams {{ id: {}.to_owned(), faces: vec![{faces}], face_ids: ",
            rust_str(feature_id),
            rust_str(&p.id),
        ));
        match &p.face_ids {
            None => w.push_str("None"),
            Some(face_ids) => {
                let items = face_ids
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_str(&format!("Some(vec![{items}])"));
            }
        }
        w.push_str(", neutral_plane: ");
        push_plane_ref_expr(
            w,
            imports,
            &p.neutral_plane,
            "neutral_plane",
            record,
            record_index,
            bindings,
        );
        w.push_str(", pull_direction: ");
        push_direction_ref_expr(
            w,
            imports,
            &p.pull_direction,
            "pull_direction",
            record,
            record_index,
            bindings,
        );
        w.push_str(", angle_degrees: ");
        w.push_field(
            p.angle_degrees,
            record,
            record_index,
            "angle_degrees",
            "angle_degrees",
            bindings,
        );
        w.push_str(&format!(
            ", unit: {}, selector: ",
            opt_str_owned(p.unit.as_deref())
        ));
        match &p.selector {
            Some(sel) => {
                imports.selectors = true;
                w.push_str("Some(");
                push_face_selector_expr(w, sel, "selector", record, record_index, bindings);
                w.push_str(".into_selector())");
            }
            None => w.push_str("None"),
        }
        w.push_line(" }))");
        w.push_line("        .expect(\"valid unique feature id\")");
    }
    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok(Some(feature_id.to_owned()))
}
