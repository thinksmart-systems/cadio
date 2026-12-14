//! Lifting helpers for semantic topology selector command variants (`doc.fillet`,
//! `doc.chamfer`, `doc.shell`, `doc.draft`).

use cadio_model::Record;
use cadio_model::commands::{ChamferParams, DraftParams, FilletParams, ShellParams};
use cadio_model::commands::{DirectionRef, PlaneRef};

use super::{
    LiftContext, SourceWriter, UsedImports, opt_str_owned, push_direction_ref_expr,
    push_plane_ref_expr, push_vec3_fields, rust_str, strip_part_prefix,
};

pub(super) fn finish_edge_fallback(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    selector: Option<&cadio_model::EdgeSelector>,
) {
    if let Some(sel) = selector {
        imports.selectors = true;
        w.push_str(&format!(
            ", selector: Some({}.into_selector())",
            crate::selector::format_edge_selector(sel)
        ));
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
        "        .fillet_selected({}, {}, {}, ",
        rust_str(feature_id),
        rust_str(target),
        crate::selector::format_edge_selector(selector),
    ));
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
        w.push_line(&format!(
            ", {})",
            crate::selector::format_face_selector(selector)
        ));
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
        "        .chamfer_selected({}, {}, {}, ",
        rust_str(feature_id),
        rust_str(target),
        crate::selector::format_edge_selector(selector),
    ));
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
            "        .draft_selected({}, {}, {}, ",
            rust_str(feature_id),
            rust_str(target),
            crate::selector::format_face_selector(selector),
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
        let selector_expr = match &p.selector {
            Some(sel) => {
                imports.selectors = true;
                format!(
                    "Some({}.into_selector())",
                    crate::selector::format_face_selector(sel)
                )
            }
            None => "None".to_owned(),
        };
        w.push_line(&format!(
            ", unit: {}, selector: {selector_expr} }}))",
            opt_str_owned(p.unit.as_deref())
        ));
        w.push_line("        .expect(\"valid unique feature id\")");
    }
    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok(Some(feature_id.to_owned()))
}
