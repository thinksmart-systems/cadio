//! Lossless `lift_document` emitters for Wave 4B Mold & Castings (`doc.mold_shrinkage`,
//! `doc.mold_split`) and `Sketch3D`-based Piping / Wire Routing (`doc.create_pipe_route`,
//! `doc.create_wire_harness`, `doc.add_routing_fitting`).

use std::collections::BTreeSet;

use cadio_model::commands::{
    ADD_ROUTING_FITTING, AddRoutingFittingParams, CREATE_PIPE_ROUTE, CREATE_WIRE_HARNESS,
    CreatePipeRouteParams, CreateWireHarnessParams, MOLD_SHRINKAGE, MOLD_SPLIT,
    MoldShrinkageParams, MoldSplitParams,
};
use cadio_model::{FittingSpec, MoldBlockSpec, Record, ShrinkageSpec};

use super::expr::{fmt_f64, rust_str, strip_part_prefix};
use super::{SourceWriter, UsedImports};

/// Returns `true` when `command` belongs to the Wave 4B Mold or Routing vertical workbenches.
pub(super) fn is_vertical_command(command: &str) -> bool {
    matches!(
        command,
        MOLD_SHRINKAGE | MOLD_SPLIT | CREATE_PIPE_ROUTE | CREATE_WIRE_HARNESS | ADD_ROUTING_FITTING
    )
}

/// Emit idiomatic `cadio-design` Rust source for a single Mold or Routing document record.
///
/// Returns `(last_created_id, extra_emitted_local_ids)` so multi-output records (`doc.mold_split`)
/// register both generated halves in the part's emitted-symbol table.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_vertical_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
    emitted: &BTreeSet<String>,
) -> Result<(Option<String>, Vec<String>), String> {
    let start_line = w.current_line();
    let mut extra_emitted = Vec::new();
    let created = match record.command.as_str() {
        MOLD_SHRINKAGE => {
            let p: MoldShrinkageParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MOLD_SHRINKAGE} params: {e}"))?;
            imports.mold = true;
            let target = strip_part_prefix(part_name, &p.id);
            let shrink_expr = fmt_shrinkage(p.shrinkage);
            if let Some(o) = p.origin {
                w.push_line(&format!(
                    "        .mold_shrinkage_at({}, {}, {shrink_expr}, {})",
                    rust_str(feature_id),
                    rust_str(target),
                    fmt_vec3(o),
                ));
            } else {
                w.push_line(&format!(
                    "        .mold_shrinkage({}, {}, {shrink_expr})",
                    rust_str(feature_id),
                    rust_str(target),
                ));
            }
            Some(feature_id.to_owned())
        }
        MOLD_SPLIT => {
            let p: MoldSplitParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MOLD_SPLIT} params: {e}"))?;
            let created_pair = match record.resolved.get("created").map(Vec::as_slice) {
                Some([c, v]) => Some((c.as_str(), v.as_str())),
                _ => None,
            };
            if let (Some(explicit), Some((resolved_c, _))) = (p.core_id.as_deref(), created_pair)
                && explicit != resolved_c
            {
                return Err(format!(
                    "mold_split `{feature_id}` explicit core_id `{explicit}` differs from resolved `{resolved_c}`"
                ));
            }
            if let (Some(explicit), Some((_, resolved_v))) = (p.cavity_id.as_deref(), created_pair)
                && explicit != resolved_v
            {
                return Err(format!(
                    "mold_split `{feature_id}` explicit cavity_id `{explicit}` differs from resolved `{resolved_v}`"
                ));
            }
            let Some(core_raw) = p.core_id.as_deref().or(created_pair.map(|(c, _)| c)) else {
                return Err(format!(
                    "mold_split `{feature_id}` omits explicit core_id and has no resolved created pair"
                ));
            };
            let Some(cavity_raw) = p.cavity_id.as_deref().or(created_pair.map(|(_, v)| v)) else {
                return Err(format!(
                    "mold_split `{feature_id}` omits explicit cavity_id and has no resolved created pair"
                ));
            };
            let core_local = extract_local_output_id(part_name, core_raw)?;
            let cavity_local = extract_local_output_id(part_name, cavity_raw)?;
            if core_local == feature_id || cavity_local == feature_id {
                return Err(format!(
                    "mold_split `{feature_id}` output id collides with split statement id"
                ));
            }
            if core_local == cavity_local {
                return Err(format!(
                    "mold_split `{feature_id}` core_id and cavity_id are both `{core_local}`"
                ));
            }
            if emitted.contains(&core_local) {
                return Err(format!(
                    "mold_split `{feature_id}` core_id `{core_local}` collides with an existing feature in `{part_name}`"
                ));
            }
            if emitted.contains(&cavity_local) {
                return Err(format!(
                    "mold_split `{feature_id}` cavity_id `{cavity_local}` collides with an existing feature in `{part_name}`"
                ));
            }

            imports.mold = true;
            let target = strip_part_prefix(part_name, &p.id);
            let mut builder = format!(
                "Mold::split({}, {})",
                fmt_vec3(p.pull_direction),
                fmt_f64(p.min_draft_angle_deg)
            );
            match p.block {
                MoldBlockSpec::Padding {
                    pad_xy_mm,
                    pad_z_plus_mm,
                    pad_z_minus_mm,
                } => {
                    builder.push_str(&format!(
                        ".padding({}, {}, {})",
                        fmt_f64(pad_xy_mm),
                        fmt_f64(pad_z_plus_mm),
                        fmt_f64(pad_z_minus_mm)
                    ));
                }
                MoldBlockSpec::Bounds { min, max } => {
                    builder.push_str(&format!(".bounds({}, {})", fmt_vec3(min), fmt_vec3(max)));
                }
            }
            if let Some(s) = p.shrinkage {
                builder.push_str(&format!(".shrinkage({})", fmt_shrinkage(s)));
            }
            if let Some(o) = p.shrinkage_origin {
                builder.push_str(&format!(".shrinkage_origin({})", fmt_vec3(o)));
            }
            if let Some(z) = p.parting_plane_z {
                builder.push_str(&format!(".parting_plane_z({})", fmt_f64(z)));
            }
            if core_local != format!("{feature_id}_core") {
                builder.push_str(&format!(".core_id({})", rust_str(&core_local)));
            }
            if cavity_local != format!("{feature_id}_cavity") {
                builder.push_str(&format!(".cavity_id({})", rust_str(&cavity_local)));
            }
            if let Some(n) = &p.core_name {
                builder.push_str(&format!(".core_name({})", rust_str(n)));
            }
            if let Some(n) = &p.cavity_name {
                builder.push_str(&format!(".cavity_name({})", rust_str(n)));
            }
            w.push_line(&format!(
                "        .mold_split({}, {}, {builder})",
                rust_str(feature_id),
                rust_str(target),
            ));
            let created_cavity = cavity_local.clone();
            extra_emitted.push(core_local);
            extra_emitted.push(cavity_local);
            Some(created_cavity)
        }
        CREATE_PIPE_ROUTE => {
            let p: CreatePipeRouteParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CREATE_PIPE_ROUTE} params: {e}"))?;
            imports.routing = true;
            let sk = strip_part_prefix(part_name, &p.sketch_3d);
            let mut expr = format!(
                "PipeRoute::new({}, {}, {})",
                fmt_f64(p.spec.outer_diameter_mm),
                fmt_f64(p.spec.wall_thickness_mm),
                fmt_f64(p.spec.min_bend_radius_mm)
            );
            if let Some(r) = p.spec.bend_radius_mm {
                expr.push_str(&format!(".bend_radius({})", fmt_f64(r)));
            }
            if let Some(nom) = p.spec.nominal_size_mm {
                expr.push_str(&format!(".nominal_size({})", fmt_f64(nom)));
            }
            if let Some(rho) = p.spec.material_density_g_cm3 {
                expr.push_str(&format!(".density({})", fmt_f64(rho)));
            }
            if let Some(name) = &p.name {
                expr.push_str(&format!(".named({})", rust_str(name)));
            }
            w.push_line(&format!(
                "        .pipe_route({}, {}, {expr})",
                rust_str(feature_id),
                rust_str(sk),
            ));
            Some(feature_id.to_owned())
        }
        CREATE_WIRE_HARNESS => {
            let p: CreateWireHarnessParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CREATE_WIRE_HARNESS} params: {e}"))?;
            imports.routing = true;
            let sk = strip_part_prefix(part_name, &p.sketch_3d);
            let mut expr = format!("WireHarness::new({})", fmt_f64(p.spec.min_bend_radius_mm));
            for wire in &p.spec.wires {
                if wire.conductor_gauge.is_some() || wire.color.is_some() {
                    let mut wexpr = format!(
                        "WireSpec::new({}, {})",
                        rust_str(&wire.id),
                        fmt_f64(wire.outer_diameter_mm)
                    );
                    if wire.strip_allowance_mm.abs() > 1e-12 {
                        wexpr.push_str(&format!(
                            ".with_strip_allowance({})",
                            fmt_f64(wire.strip_allowance_mm)
                        ));
                    }
                    if let Some(g) = &wire.conductor_gauge {
                        wexpr.push_str(&format!(".with_gauge({})", rust_str(g)));
                    }
                    if let Some(c) = &wire.color {
                        wexpr.push_str(&format!(".with_color({})", rust_str(c)));
                    }
                    expr.push_str(&format!(".wire_spec({wexpr})"));
                } else if wire.strip_allowance_mm.abs() > 1e-12 {
                    expr.push_str(&format!(
                        ".wire_with_allowance({}, {}, {})",
                        rust_str(&wire.id),
                        fmt_f64(wire.outer_diameter_mm),
                        fmt_f64(wire.strip_allowance_mm)
                    ));
                } else {
                    expr.push_str(&format!(
                        ".wire({}, {})",
                        rust_str(&wire.id),
                        fmt_f64(wire.outer_diameter_mm)
                    ));
                }
            }
            if p.spec.jacket_thickness_mm.abs() > 1e-12 {
                expr.push_str(&format!(".jacket({})", fmt_f64(p.spec.jacket_thickness_mm)));
            }
            if let Some(r) = p.spec.bend_radius_mm {
                expr.push_str(&format!(".bend_radius({})", fmt_f64(r)));
            }
            if let Some(rho) = p.spec.material_density_g_cm3 {
                expr.push_str(&format!(".density({})", fmt_f64(rho)));
            }
            if let Some(name) = &p.name {
                expr.push_str(&format!(".named({})", rust_str(name)));
            }
            w.push_line(&format!(
                "        .wire_harness({}, {}, {expr})",
                rust_str(feature_id),
                rust_str(sk),
            ));
            Some(feature_id.to_owned())
        }
        ADD_ROUTING_FITTING => {
            let p: AddRoutingFittingParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {ADD_ROUTING_FITTING} params: {e}"))?;
            imports.routing = true;
            let mut expr = match p.fitting {
                FittingSpec::Elbow {
                    nominal_size_mm,
                    bend_radius_mm,
                    angle_deg,
                    wall_thickness_mm,
                } => match wall_thickness_mm {
                    Some(w_mm) => format!(
                        "RoutingFitting::elbow_wall({}, {}, {}, {})",
                        fmt_f64(nominal_size_mm),
                        fmt_f64(w_mm),
                        fmt_f64(bend_radius_mm),
                        fmt_f64(angle_deg)
                    ),
                    None => format!(
                        "RoutingFitting::elbow({}, {}, {})",
                        fmt_f64(nominal_size_mm),
                        fmt_f64(bend_radius_mm),
                        fmt_f64(angle_deg)
                    ),
                },
                FittingSpec::Tee {
                    main_size_mm,
                    branch_size_mm,
                    run_length_mm,
                    branch_length_mm,
                    wall_thickness_mm,
                } => match wall_thickness_mm {
                    Some(w_mm) => format!(
                        "RoutingFitting::tee_wall({}, {}, {}, {}, {})",
                        fmt_f64(main_size_mm),
                        fmt_f64(branch_size_mm),
                        fmt_f64(w_mm),
                        fmt_f64(run_length_mm),
                        fmt_f64(branch_length_mm)
                    ),
                    None => format!(
                        "RoutingFitting::tee({}, {}, {}, {})",
                        fmt_f64(main_size_mm),
                        fmt_f64(branch_size_mm),
                        fmt_f64(run_length_mm),
                        fmt_f64(branch_length_mm)
                    ),
                },
                FittingSpec::Flange {
                    nominal_size_mm,
                    outer_diameter_mm,
                    thickness_mm,
                    bolt_count,
                    bolt_circle_diameter_mm,
                    bolt_hole_diameter_mm,
                } => format!(
                    "RoutingFitting::flange({}, {}, {}, {}, {}, {})",
                    fmt_f64(nominal_size_mm),
                    fmt_f64(outer_diameter_mm),
                    fmt_f64(thickness_mm),
                    bolt_count,
                    fmt_f64(bolt_circle_diameter_mm),
                    fmt_f64(bolt_hole_diameter_mm)
                ),
            };
            if let Some(sk) = &p.sketch_3d {
                let local = strip_part_prefix(part_name, sk);
                let pid = match p.point_id {
                    Some(i) => format!("Some({i})"),
                    None => "None".to_owned(),
                };
                expr.push_str(&format!(".on_sketch_3d({}, {pid})", rust_str(local)));
                if let Some(o) = p.origin {
                    expr.push_str(&format!(".origin({})", fmt_vec3(o)));
                }
                if let Some(tin) = p.tangent_in {
                    expr.push_str(&format!(".tangent_in({})", fmt_vec3(tin)));
                }
                if let Some(tout) = p.tangent_out {
                    expr.push_str(&format!(".tangent_out({})", fmt_vec3(tout)));
                }
            } else if let (Some(o), Some(tin)) = (p.origin, p.tangent_in) {
                let tout = match p.tangent_out {
                    Some(t) => format!("Some({})", fmt_vec3(t)),
                    None => "None".to_owned(),
                };
                expr.push_str(&format!(".at({}, {}, {tout})", fmt_vec3(o), fmt_vec3(tin)));
            } else {
                if let Some(o) = p.origin {
                    expr.push_str(&format!(".origin({})", fmt_vec3(o)));
                }
                if let Some(tin) = p.tangent_in {
                    expr.push_str(&format!(".tangent_in({})", fmt_vec3(tin)));
                }
                if let Some(tout) = p.tangent_out {
                    expr.push_str(&format!(".tangent_out({})", fmt_vec3(tout)));
                }
            }
            if let Some(name) = &p.name {
                expr.push_str(&format!(".named({})", rust_str(name)));
            }
            w.push_line(&format!(
                "        .routing_fitting({}, {expr})",
                rust_str(feature_id),
            ));
            Some(feature_id.to_owned())
        }
        other => return Err(format!("unexpected vertical command `{other}`")),
    };
    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok((created, extra_emitted))
}

fn extract_local_output_id(part_name: &str, raw: &str) -> Result<String, String> {
    let local = strip_part_prefix(part_name, raw);
    if local.contains('/') {
        return Err(format!(
            "mold_split output id `{raw}` belongs to another part (expected `{part_name}`)"
        ));
    }
    crate::design::FeatureId::new(part_name, local).map_err(|reason| {
        format!("mold_split output id `{raw}` cannot be lifted into `{part_name}`: {reason}")
    })?;
    Ok(local.to_owned())
}

fn fmt_shrinkage(s: ShrinkageSpec) -> String {
    match s {
        ShrinkageSpec::Isotropic { percent } => {
            format!("ShrinkageSpec::isotropic({})", fmt_f64(percent))
        }
        ShrinkageSpec::Anisotropic {
            x_percent,
            y_percent,
            z_percent,
        } => format!(
            "ShrinkageSpec::anisotropic({}, {}, {})",
            fmt_f64(x_percent),
            fmt_f64(y_percent),
            fmt_f64(z_percent)
        ),
    }
}

fn fmt_vec3(v: [f64; 3]) -> String {
    format!("[{}, {}, {}]", fmt_f64(v[0]), fmt_f64(v[1]), fmt_f64(v[2]))
}
