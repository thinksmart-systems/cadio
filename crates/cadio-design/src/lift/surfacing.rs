//! Lossless lifting for Wave 4A Class-A surfacing and Sub-D commands (`doc.fair_curve`,
//! `doc.fair_surface`, `doc.match_surface`, `doc.subd_to_nurbs`, `doc.nurbs_to_subd`).

use cadio_model::commands::{
    AnalyticMatchSurfaceSpec, FAIR_CURVE, FAIR_SURFACE, FairCurveParams, FairSurfaceParams,
    MATCH_SURFACE, MatchReferenceSpec, MatchSurfaceParams, NURBS_TO_SUBD, NurbsCurveSpec,
    NurbsSurfaceSpec, NurbsToSubdParams, SUBD_TO_NURBS, SubdCageSpec, SubdToNurbsParams,
};
use cadio_model::{FairingBoundaryConstraint, Record, SurfaceBoundarySide, SurfaceContinuityOrder};

use super::*;

/// Returns `true` when `command` is one of the five Wave 4A surfacing document commands.
pub(super) fn is_surfacing_command(command: &str) -> bool {
    matches!(
        command,
        FAIR_CURVE | FAIR_SURFACE | MATCH_SURFACE | SUBD_TO_NURBS | NURBS_TO_SUBD
    )
}

/// Lift one Wave 4A surfacing record into idiomatic `cadio-design` Rust DSL.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_surfacing_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
) -> Result<Option<String>, String> {
    let start_line = w.current_line();
    let created = match record.command.as_str() {
        SUBD_TO_NURBS => {
            let p: SubdToNurbsParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {SUBD_TO_NURBS} params: {e}"))?;
            imports.surfacing_subd = true;
            let cage_expr = format_subd_cage(&p.cage);
            if let Some(levels) = p.subdivision_levels {
                w.push_line(&format!(
                    "        .subd_to_nurbs_levels({}, {cage_expr}, {levels})",
                    rust_str(feature_id)
                ));
            } else {
                w.push_line(&format!(
                    "        .subd_to_nurbs({}, {cage_expr})",
                    rust_str(feature_id)
                ));
            }
            Some(feature_id.to_owned())
        }
        NURBS_TO_SUBD => {
            let p: NurbsToSubdParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {NURBS_TO_SUBD} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            w.push_line(&format!(
                "        .nurbs_to_subd({}, {})",
                rust_str(feature_id),
                rust_str(target)
            ));
            Some(feature_id.to_owned())
        }
        FAIR_CURVE => {
            let p: FairCurveParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FAIR_CURVE} params: {e}"))?;
            if p.smoothing_weight.is_some() {
                return Err(
                    "fair_curve custom smoothing_weight cannot be lifted losslessly yet".to_owned(),
                );
            }
            let curve = p
                .curve
                .as_ref()
                .ok_or_else(|| "fair_curve without inline curve cannot be lifted yet".to_owned())?;
            imports.surfacing_curve = true;
            imports.surfacing_enums = true;
            w.push_str(&format!(
                "        .fair_curve({}, {}, {}, ",
                rust_str(feature_id),
                format_nurbs_curve(curve),
                format_boundary_constraint(p.boundary)
            ));
            w.push_field(
                p.delta_max,
                record,
                record_index,
                "delta_max",
                "delta_max",
                bindings,
            );
            w.push_line(")");
            Some(feature_id.to_owned())
        }
        FAIR_SURFACE => {
            let p: FairSurfaceParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FAIR_SURFACE} params: {e}"))?;
            if p.smoothing_weight.is_some() {
                return Err(
                    "fair_surface custom smoothing_weight cannot be lifted losslessly yet"
                        .to_owned(),
                );
            }
            imports.surfacing_enums = true;
            if let Some(surf) = &p.surface {
                imports.surfacing_surface = true;
                w.push_str(&format!(
                    "        .fair_surface({}, {}, {}, ",
                    rust_str(feature_id),
                    format_nurbs_surface(surf),
                    format_boundary_constraint(p.boundary)
                ));
                w.push_field(
                    p.delta_max,
                    record,
                    record_index,
                    "delta_max",
                    "delta_max",
                    bindings,
                );
                w.push_line(")");
                Some(feature_id.to_owned())
            } else if let Some(target_raw) = &p.id {
                let target = strip_part_prefix(part_name, target_raw);
                let face = p.face.unwrap_or(0);
                w.push_str(&format!(
                    "        .fair_face({}, {}, {face}, {}, ",
                    rust_str(feature_id),
                    rust_str(target),
                    format_boundary_constraint(p.boundary)
                ));
                w.push_field(
                    p.delta_max,
                    record,
                    record_index,
                    "delta_max",
                    "delta_max",
                    bindings,
                );
                w.push_line(")");
                None
            } else {
                return Err("fair_surface missing both surface and id".to_owned());
            }
        }
        MATCH_SURFACE => {
            let p: MatchSurfaceParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MATCH_SURFACE} params: {e}"))?;
            imports.surfacing_enums = true;
            let tol = p.c0_tolerance.unwrap_or(1e-3);
            if let Some(target_surf) = &p.target_surface {
                let side = p
                    .target_side
                    .ok_or_else(|| "match_surface inline mode missing target_side".to_owned())?;
                let reference = p
                    .reference
                    .as_ref()
                    .ok_or_else(|| "match_surface inline mode missing reference".to_owned())?;
                imports.surfacing_surface = true;
                imports.surfacing_match_ref = true;
                if p.preserve_opposite == FairingBoundaryConstraint::C0
                    && (tol - 1e-3).abs() <= 1e-12
                {
                    w.push_line(&format!(
                        "        .match_surface({}, {}, {}, {}, {})",
                        rust_str(feature_id),
                        format_nurbs_surface(target_surf),
                        format_boundary_side(side),
                        format_match_reference(reference, imports),
                        format_continuity_order(p.order),
                    ));
                } else {
                    w.push_line(&format!(
                        "        .match_surface_with({}, {}, {}, {}, {}, {}, {})",
                        rust_str(feature_id),
                        format_nurbs_surface(target_surf),
                        format_boundary_side(side),
                        format_match_reference(reference, imports),
                        format_continuity_order(p.order),
                        format_boundary_constraint(p.preserve_opposite),
                        fmt_f64(tol),
                    ));
                }
                Some(feature_id.to_owned())
            } else if let Some(target_raw) = &p.id
                && let Some(tface) = p.target_face
                && let Some(rface) = p.reference_face
                && p.reference_id.is_none()
                && p.reference.is_none()
            {
                let target = strip_part_prefix(part_name, target_raw);
                if let Some(side) = p.target_side {
                    w.push_line(&format!(
                        "        .match_face_side({}, {}, {tface}, {}, {rface}, {}, {}, {})",
                        rust_str(feature_id),
                        rust_str(target),
                        format_boundary_side(side),
                        format_continuity_order(p.order),
                        format_boundary_constraint(p.preserve_opposite),
                        fmt_f64(tol),
                    ));
                } else if p.preserve_opposite == FairingBoundaryConstraint::C0
                    && (tol - 1e-3).abs() <= 1e-12
                {
                    w.push_line(&format!(
                        "        .match_face({}, {}, {tface}, {rface}, {})",
                        rust_str(feature_id),
                        rust_str(target),
                        format_continuity_order(p.order),
                    ));
                } else {
                    w.push_line(&format!(
                        "        .match_face_with({}, {}, {tface}, {rface}, {}, {}, {})",
                        rust_str(feature_id),
                        rust_str(target),
                        format_continuity_order(p.order),
                        format_boundary_constraint(p.preserve_opposite),
                        fmt_f64(tol),
                    ));
                }
                None
            } else {
                return Err("match_surface cross-body reference cannot be lifted yet".to_owned());
            }
        }
        other => return Err(format!("unexpected surfacing command `{other}`")),
    };
    let end_line = w.current_line().saturating_sub(1);
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok(created)
}

fn format_vec3(v: [f64; 3]) -> String {
    format!("[{}, {}, {}]", fmt_f64(v[0]), fmt_f64(v[1]), fmt_f64(v[2]))
}

fn format_f64_vec(vals: &[f64]) -> String {
    let items: Vec<String> = vals.iter().map(|&v| fmt_f64(v)).collect();
    format!("[{}]", items.join(", "))
}

fn format_subd_cage(cage: &SubdCageSpec) -> String {
    let verts: Vec<String> = cage.vertices.iter().copied().map(format_vec3).collect();
    let quads: Vec<String> = cage
        .quads
        .iter()
        .map(|q| format!("[{}, {}, {}, {}]", q[0], q[1], q[2], q[3]))
        .collect();
    let mut out = format!(
        "SubdCageBuilder::new().vertices([{}]).quads([{}])",
        verts.join(", "),
        quads.join(", ")
    );
    for c in &cage.creases {
        out.push_str(&format!(
            ".crease({}, {}, {})",
            c.edge[0],
            c.edge[1],
            fmt_f64(c.weight)
        ));
    }
    out
}

fn format_nurbs_curve(curve: &NurbsCurveSpec) -> String {
    let pts: Vec<String> = curve.control.iter().copied().map(format_vec3).collect();
    format!(
        "NurbsCurveBuilder::new({}).control([{}]).weights({}).knots({})",
        curve.degree,
        pts.join(", "),
        format_f64_vec(&curve.weights),
        format_f64_vec(&curve.knots)
    )
}

fn format_nurbs_surface(surf: &NurbsSurfaceSpec) -> String {
    let mut out = format!(
        "NurbsSurfaceBuilder::new({}, {})",
        surf.degree_u, surf.degree_v
    );
    for row in &surf.control {
        let pts: Vec<String> = row.iter().copied().map(format_vec3).collect();
        out.push_str(&format!(".row([{}])", pts.join(", ")));
    }
    let w_rows: Vec<String> = surf.weights.iter().map(|r| format_f64_vec(r)).collect();
    out.push_str(&format!(
        ".weights([{}]).knots_u({}).knots_v({})",
        w_rows.join(", "),
        format_f64_vec(&surf.knots_u),
        format_f64_vec(&surf.knots_v)
    ));
    out
}

fn format_match_reference(spec: &MatchReferenceSpec, imports: &mut UsedImports) -> String {
    match spec {
        MatchReferenceSpec::Nurbs { surface, side } => {
            imports.surfacing_surface = true;
            format!(
                "MatchReferenceBuilder::nurbs({}, {})",
                format_nurbs_surface(surface),
                format_boundary_side(*side)
            )
        }
        MatchReferenceSpec::Analytic { surface } => match surface {
            AnalyticMatchSurfaceSpec::Plane { origin, normal } => format!(
                "MatchReferenceBuilder::plane({}, {})",
                format_vec3(*origin),
                format_vec3(*normal)
            ),
            AnalyticMatchSurfaceSpec::Cylinder {
                origin,
                axis,
                radius,
            } => format!(
                "MatchReferenceBuilder::cylinder({}, {}, {})",
                format_vec3(*origin),
                format_vec3(*axis),
                fmt_f64(*radius)
            ),
            AnalyticMatchSurfaceSpec::Cone { apex, axis, slope } => format!(
                "MatchReferenceBuilder::cone({}, {}, {})",
                format_vec3(*apex),
                format_vec3(*axis),
                fmt_f64(*slope)
            ),
            AnalyticMatchSurfaceSpec::Sphere { centre, radius } => format!(
                "MatchReferenceBuilder::sphere({}, {})",
                format_vec3(*centre),
                fmt_f64(*radius)
            ),
            AnalyticMatchSurfaceSpec::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            } => format!(
                "MatchReferenceBuilder::torus({}, {}, {}, {})",
                format_vec3(*centre),
                format_vec3(*axis),
                fmt_f64(*major_radius),
                fmt_f64(*minor_radius)
            ),
        },
    }
}

fn format_boundary_constraint(c: FairingBoundaryConstraint) -> &'static str {
    match c {
        FairingBoundaryConstraint::Free => "FairingBoundaryConstraint::Free",
        FairingBoundaryConstraint::C0 => "FairingBoundaryConstraint::C0",
        FairingBoundaryConstraint::G1 => "FairingBoundaryConstraint::G1",
        FairingBoundaryConstraint::G2 => "FairingBoundaryConstraint::G2",
    }
}

fn format_continuity_order(o: SurfaceContinuityOrder) -> &'static str {
    match o {
        SurfaceContinuityOrder::G1 => "SurfaceContinuityOrder::G1",
        SurfaceContinuityOrder::G2 => "SurfaceContinuityOrder::G2",
        SurfaceContinuityOrder::G3 => "SurfaceContinuityOrder::G3",
    }
}

fn format_boundary_side(s: SurfaceBoundarySide) -> &'static str {
    match s {
        SurfaceBoundarySide::LowU => "SurfaceBoundarySide::LowU",
        SurfaceBoundarySide::HighU => "SurfaceBoundarySide::HighU",
        SurfaceBoundarySide::LowV => "SurfaceBoundarySide::LowV",
        SurfaceBoundarySide::HighV => "SurfaceBoundarySide::HighV",
    }
}
