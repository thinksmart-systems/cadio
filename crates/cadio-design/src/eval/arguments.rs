use super::*;

pub(super) fn clean_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

pub(super) fn join_model_binop(op: char, left: &str, right: &str) -> String {
    let lhs = if (op == '*' || op == '/') && has_top_level_add_sub(left) {
        format!("({left})")
    } else {
        left.to_owned()
    };
    let rhs = if ((op == '*' || op == '/') && has_top_level_add_sub(right))
        || (op == '-' && has_top_level_add_sub(right))
        || (op == '/' && has_top_level_mul_div(right))
    {
        format!("({right})")
    } else {
        right.to_owned()
    };
    format!("{lhs} {op} {rhs}")
}

fn has_top_level_add_sub(expr: &str) -> bool {
    let mut depth = 0usize;
    for (idx, ch) in expr.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '+' | '-' if depth == 0 && idx > 0 => return true,
            _ => {}
        }
    }
    false
}

fn has_top_level_mul_div(expr: &str) -> bool {
    let mut depth = 0usize;
    for ch in expr.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '*' | '/' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

pub(super) fn mark_value_from_loop(val: Value, loop_line: usize) -> Value {
    match val {
        Value::Scalar(s) => Value::Scalar(TrackedScalar {
            value: s.value,
            origin: ScalarOrigin::Loop {
                loop_line,
                expr: fmt_rust_float(s.value),
            },
            model_expr: s.model_expr.or_else(|| Some(fmt_rust_float(s.value))),
            refs_param: s.refs_param,
        }),
        Value::LengthMm(s) => Value::LengthMm(TrackedScalar {
            value: s.value,
            origin: ScalarOrigin::Loop {
                loop_line,
                expr: fmt_rust_float(s.value),
            },
            model_expr: s.model_expr.or_else(|| Some(fmt_rust_float(s.value))),
            refs_param: s.refs_param,
        }),
        Value::AngleDeg(s) => Value::AngleDeg(TrackedScalar {
            value: s.value,
            origin: ScalarOrigin::Loop {
                loop_line,
                expr: fmt_rust_float(s.value),
            },
            model_expr: s.model_expr.or_else(|| Some(fmt_rust_float(s.value))),
            refs_param: s.refs_param,
        }),
        Value::Int {
            value,
            span_line,
            byte_start,
            byte_end,
            is_literal,
            expr_text,
            ..
        } => Value::Int {
            value,
            span_line,
            byte_start,
            byte_end,
            is_literal,
            from_loop: Some(loop_line),
            expr_text,
        },
        Value::Tuple(items) => Value::Tuple(
            items
                .into_iter()
                .map(|item| mark_value_from_loop(item, loop_line))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| mark_value_from_loop(item, loop_line))
                .collect(),
        ),
        other => other,
    }
}

pub(super) fn path_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

pub(super) fn path_or_type_name(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(p) => path_string(&p.path),
        _ => String::new(),
    }
}

pub(super) fn check_arity(
    name: &str,
    args: &[Value],
    expected: usize,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<(), DslEvalError> {
    if args.len() != expected {
        return Err(source.err(
            span,
            format!(
                "`{name}` expects {expected} argument(s), found {}",
                args.len()
            ),
        ));
    }
    Ok(())
}

pub(super) fn expect_scalar(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    match val {
        Value::Scalar(s) => Ok(s.clone()),
        Value::Int {
            value,
            span_line,
            byte_start,
            byte_end,
            is_literal,
            from_loop,
            expr_text,
        } => Ok(TrackedScalar {
            value: clean_zero(*value as f64),
            origin: if let Some(loop_line) = from_loop {
                ScalarOrigin::Loop {
                    loop_line: *loop_line,
                    expr: expr_text.clone(),
                }
            } else if *is_literal {
                ScalarOrigin::DirectLiteral {
                    line: *span_line,
                    byte_start: *byte_start,
                    byte_end: *byte_end,
                }
            } else {
                ScalarOrigin::Formula {
                    expr: expr_text.clone(),
                    line: *span_line,
                }
            },
            model_expr: Some(fmt_rust_float(clean_zero(*value as f64))),
            refs_param: false,
        }),
        other => Err(source.err(
            span,
            format!("expected `f64`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_mm_length(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    match val {
        Value::LengthMm(s) => Ok(s.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `Length<Millimetre>` (e.g. `mm(...)`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_into_mm(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    match val {
        Value::LengthMm(s) => Ok(s.clone()),
        _ => expect_scalar(val, span, source),
    }
}

pub(super) fn expect_i64(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<i64, DslEvalError> {
    match val {
        Value::Int { value, .. } => Ok(*value),
        other => Err(source.err(
            span,
            format!("expected integer, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_usize(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<usize, DslEvalError> {
    match val {
        Value::Int { value, .. } if *value >= 0 => Ok(*value as usize),
        Value::Int { value, .. } => {
            Err(source.err(span, format!("expected non-negative index, found {value}")))
        }
        other => Err(source.err(
            span,
            format!("expected `usize`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_u32(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<u32, DslEvalError> {
    match val {
        Value::Int { value, .. } if *value >= 0 && *value <= i64::from(u32::MAX) => {
            Ok(*value as u32)
        }
        Value::Int { value, .. } => {
            Err(source.err(span, format!("integer `{value}` out of `u32` range")))
        }
        other => Err(source.err(
            span,
            format!("expected `u32`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_str(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<String, DslEvalError> {
    match val {
        Value::Str(s) | Value::BodyRef(s) | Value::MemberRef(s) => Ok(s.clone()),
        Value::InstanceRef(inst) => Ok(inst.entity_id.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `&str` / `String`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_opt_str(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Option<String>, DslEvalError> {
    match val {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => Ok(Some(expect_str(inner, span, source)?)),
        other => Err(source.err(
            span,
            format!("expected `Option<&str>`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_struct_scalar(
    field_vals: &BTreeMap<String, (Value, Span)>,
    key: &str,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    let (val, fspan) = field_vals
        .get(key)
        .ok_or_else(|| source.err(span, format!("missing field `{key}`")))?;
    expect_scalar(val, *fspan, source)
}

pub(super) fn expect_point3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    match val {
        Value::Point3(coords) | Value::Vector3(coords) => Ok(coords.clone()),
        Value::Array(_) => expect_vec3(val, span, source),
        other => Err(source.err(
            span,
            format!("expected `Point3`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_vector3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    match val {
        Value::Vector3(coords) | Value::Point3(coords) => Ok(coords.clone()),
        Value::Array(_) => expect_vec3(val, span, source),
        other => Err(source.err(
            span,
            format!("expected `Vector3`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_model_plane(
    val: &Value,
    span: Span,
    line: usize,
    active_loop: Option<usize>,
    source: &SourceIndex<'_>,
) -> Result<TrackedModelPlane, DslEvalError> {
    match val {
        Value::ModelPlane(mp) => Ok(mp.clone()),
        Value::Plane(sp) => Ok(TrackedModelPlane::from_sketch_plane(*sp, line, active_loop)),
        other => Err(source.err(
            span,
            format!(
                "expected `cadio_model::Plane`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_plane(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Plane, DslEvalError> {
    match val {
        Value::Plane(p) => Ok(*p),
        other => Err(source.err(
            span,
            format!("expected `Plane`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_arc_target(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedArcTarget, DslEvalError> {
    match val {
        Value::ArcTarget(t) => Ok(t.clone()),
        other => Err(source.err(
            span,
            format!("expected `ArcTarget`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn strip_mate_prefix(path: &str) -> &str {
    path.strip_prefix("cadio_design::")
        .or_else(|| path.strip_prefix("cadio_model::mate::"))
        .or_else(|| path.strip_prefix("cadio_model::"))
        .unwrap_or(path)
}

pub(super) fn expect_vec3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[f64; 3]`, found {}", value_kind_name(val)),
        ));
    };
    if items.len() != 3 {
        return Err(source.err(
            span,
            format!(
                "expected 3D vector `[x, y, z]`, found {} elements",
                items.len()
            ),
        ));
    }
    Ok([
        expect_scalar(&items[0], span, source)?,
        expect_scalar(&items[1], span, source)?,
        expect_scalar(&items[2], span, source)?,
    ])
}

pub(super) fn expect_point2(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 2], DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[f64; 2]`, found {}", value_kind_name(val)),
        ));
    };
    if items.len() != 2 {
        return Err(source.err(
            span,
            format!("expected 2D point `[x, y]`, found {} elements", items.len()),
        ));
    }
    Ok([
        expect_scalar(&items[0], span, source)?,
        expect_scalar(&items[1], span, source)?,
    ])
}

pub(super) fn expect_point2_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<[TrackedScalar; 2]>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected list of `[f64; 2]`, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| expect_point2(item, span, source))
        .collect()
}

pub(super) fn expect_usize_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<usize>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[usize]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_usize(item, span, source))
        .collect()
}

pub(super) fn expect_str_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<String>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[&str]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_str(item, span, source))
        .collect()
}

pub(super) fn expect_f64_pair_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<(f64, f64)>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected `[(f64, f64)]` list, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| {
            let Value::Tuple(pair) = item else {
                return Err(source.err(
                    span,
                    format!(
                        "expected `(f64, f64)` tuple, found {}",
                        value_kind_name(item)
                    ),
                ));
            };
            if pair.len() != 2 {
                return Err(source.err(span, "expected `(f64, f64)` tuple of length 2"));
            }
            let s = expect_scalar(&pair[0], span, source)?.value;
            let r = expect_scalar(&pair[1], span, source)?.value;
            Ok((s, r))
        })
        .collect()
}

pub(super) fn expect_partition_keep_mode(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<PartitionKeepMode, DslEvalError> {
    match val {
        Value::PartitionKeepMode(mode) => Ok(mode.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `PartitionKeepMode`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_opt_blend_continuity(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Option<BlendContinuityMode>, DslEvalError> {
    match val {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => match inner.as_ref() {
            Value::BlendContinuityMode(mode) => Ok(Some(*mode)),
            other => Err(source.err(
                span,
                format!(
                    "expected `Option<BlendContinuityMode>`, found `Some({})`",
                    value_kind_name(other)
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `Option<BlendContinuityMode>`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_fillet_radius_law(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<FilletRadiusLaw, DslEvalError> {
    match val {
        Value::FilletRadiusLaw(law) => Ok(law.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `FilletRadiusLaw`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_sweep_law(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<SweepLaw, DslEvalError> {
    match val {
        Value::SweepLaw(law) => Ok(law.clone()),
        other => Err(source.err(
            span,
            format!("expected `SweepLaw`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_vertex_edge_setback_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<VertexEdgeSetbackParam>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected array of `VertexEdgeSetbackParam`, found {}",
                value_kind_name(val)
            ),
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::VertexEdgeSetbackParam(p) => out.push(p.clone()),
            other => {
                return Err(source.err(
                    span,
                    format!(
                        "expected `VertexEdgeSetbackParam`, found {}",
                        value_kind_name(other)
                    ),
                ));
            }
        }
    }
    Ok(out)
}

pub(super) fn law_endpoint_radii(law: &FilletRadiusLaw) -> (f64, f64) {
    match law {
        FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => (*r0, *r1),
        FilletRadiusLaw::Table { samples } => (
            samples.first().map_or(1.0, |p| p.1),
            samples.last().map_or(1.0, |p| p.1),
        ),
    }
}

pub(super) fn expect_u64(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<u64, DslEvalError> {
    match val {
        Value::Int { value, .. } if *value >= 0 => Ok(*value as u64),
        Value::Int { value, .. } => {
            Err(source.err(span, format!("expected non-negative `u64`, found {value}")))
        }
        other => Err(source.err(
            span,
            format!("expected `u64`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_bool(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<bool, DslEvalError> {
    match val {
        Value::Bool(b) => Ok(*b),
        other => Err(source.err(
            span,
            format!("expected `bool`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_defeature_mode(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<DefeatureMode, DslEvalError> {
    match val {
        Value::DefeatureMode(mode) => Ok(*mode),
        Value::Str(word) => match word.as_str() {
            "holes" => Ok(DefeatureMode::Holes),
            "chamfers" => Ok(DefeatureMode::Chamfers),
            "pockets" => Ok(DefeatureMode::Pockets),
            "faces" => Ok(DefeatureMode::Faces),
            other => Err(source.err(
                span,
                format!(
                    "`{other}` is not a defeature mode; write holes, chamfers, pockets or faces"
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `DefeatureMode` or mode string, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_sense(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Sense, DslEvalError> {
    match val {
        Value::Sense(sense) => Ok(*sense),
        other => Err(source.err(
            span,
            format!("expected `Sense`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_replace_surface(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedReplaceSurface, DslEvalError> {
    match val {
        Value::ReplaceSurface(surface) => Ok((**surface).clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `ReplaceSurface`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_u64_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<u64>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[u64]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_u64(item, span, source))
        .collect()
}

pub(super) fn expect_f64_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<TrackedScalar>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[f64]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_scalar(item, span, source))
        .collect()
}

pub(super) fn expect_vec3_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<[TrackedScalar; 3]>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected list of `[f64; 3]`, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| expect_vec3(item, span, source))
        .collect()
}

pub(super) fn expect_opt_vec3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Option<[TrackedScalar; 3]>, DslEvalError> {
    match val {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => Ok(Some(expect_vec3(inner, span, source)?)),
        _ => Err(source.err(
            span,
            format!(
                "expected `Option<[f64; 3]>`, found {}",
                value_kind_name(val)
            ),
        )),
    }
}

pub(super) fn expect_plane_ref(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedPlaneRef, DslEvalError> {
    match val {
        Value::PlaneRef(pr) => Ok(pr.clone()),
        Value::Str(s) => Ok(TrackedPlaneRef::Named(s.clone())),
        Value::Plane(p) => Ok(TrackedPlaneRef::Named(p.as_str().to_owned())),
        Value::ModelPlane(mp) => Ok(TrackedPlaneRef::Explicit {
            origin: mp.origin.clone(),
            normal: mp.normal.clone(),
            x_axis: None,
        }),
        other => Err(source.err(
            span,
            format!(
                "expected plane reference (`&str`, `Plane`, or `PlaneRef`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_direction_ref(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedDirectionRef, DslEvalError> {
    match val {
        Value::DirectionRef(dr) => Ok(dr.clone()),
        Value::Str(s) => Ok(TrackedDirectionRef::Named(s.clone())),
        Value::Vector3(v) | Value::Point3(v) => Ok(TrackedDirectionRef::Vector(v.clone())),
        Value::Array(_) => Ok(TrackedDirectionRef::Vector(expect_vec3(val, span, source)?)),
        other => Err(source.err(
            span,
            format!(
                "expected direction reference (`&str`, `[f64; 3]`, or `DirectionRef`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_sweep_curve(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedSweepCurve, DslEvalError> {
    match val {
        Value::SweepCurve(c) => Ok((**c).clone()),
        other => Err(source.err(
            span,
            format!("expected `SweepCurve`, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_sweep_path(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedSweepPath, DslEvalError> {
    match val {
        Value::SweepPath(p) => Ok(p.clone()),
        Value::Str(s) => Ok(TrackedSweepPath::Text(s.clone())),
        Value::Array(_) => Ok(TrackedSweepPath::Points(expect_vec3_list(
            val, span, source,
        )?)),
        Value::SweepCurve(c) => Ok(TrackedSweepPath::Curve(c.clone())),
        other => Err(source.err(
            span,
            format!("expected `SweepPath`, found {}", value_kind_name(other)),
        )),
    }
}

#[allow(clippy::large_enum_variant)]
pub(super) enum TrackedSweepSpine {
    Curve(TrackedSweepCurve),
    Path(TrackedSweepPath),
    Sketch3D(String),
}

pub(super) fn expect_sweep_spine_input(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedSweepSpine, DslEvalError> {
    match val {
        Value::SweepCurve(c) => Ok(TrackedSweepSpine::Curve((**c).clone())),
        Value::SweepPath(p) => Ok(TrackedSweepSpine::Path(p.clone())),
        Value::Sketch3DRef(r) => Ok(TrackedSweepSpine::Sketch3D(r.id().to_owned())),
        Value::Str(s) => Ok(TrackedSweepSpine::Path(TrackedSweepPath::Text(s.clone()))),
        Value::Array(_) => Ok(TrackedSweepSpine::Path(TrackedSweepPath::Points(
            expect_vec3_list(val, span, source)?,
        ))),
        other => Err(source.err(
            span,
            format!(
                "expected `SweepCurve` or sweep path, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_loft_section_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<TrackedLoftSection>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected `[LoftSection]` list, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| match item {
            Value::LoftSection(sec) => Ok((**sec).clone()),
            other => Err(source.err(
                span,
                format!("expected `LoftSection`, found {}", value_kind_name(other)),
            )),
        })
        .collect()
}

pub(super) fn format_value(
    val: &Value,
    spec: Option<&str>,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<String, DslEvalError> {
    match val {
        Value::Int { value, .. } => Ok(format!("{value}")),
        Value::Scalar(s) | Value::LengthMm(s) => {
            if let Some(prec_str) = spec.and_then(|sp| sp.strip_prefix('.'))
                && let Ok(prec) = prec_str.parse::<usize>()
            {
                return Ok(format!("{:.1$}", s.value, prec));
            }
            Ok(format!("{}", s.value))
        }
        Value::Str(s) => Ok(s.clone()),
        Value::Char(c) => Ok(c.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        other => Err(source.err(
            span,
            format!(
                "unsupported value `{}` in `format!`",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn value_kind_name(val: &Value) -> &'static str {
    match val {
        Value::Unit => "()",
        Value::Bool(_) => "bool",
        Value::Char(_) => "char",
        Value::Int { .. } => "integer",
        Value::Scalar(_) => "f64",
        Value::LengthMm(_) => "Length<Millimetre>",
        Value::AngleDeg(_) => "Angle",
        Value::Material(_) => "Material",
        Value::CircleProfile(_)
        | Value::AnnulusProfile { .. }
        | Value::ImportedProfile(_)
        | Value::OutlineProfile(_) => "Profile",
        Value::BodyRef(_) => "BodyRef",
        Value::PartBuilderRef(_) => "PartBuilder",
        Value::UserStruct { .. } => "struct",
        Value::Str(_) => "String",
        Value::Tuple(_) => "tuple",
        Value::Array(_) => "array",
        Value::Option(_) => "Option",
        Value::Plane(_) => "Plane",
        Value::ModelPlane(_) => "cadio_model::Plane",
        Value::PlaneRef(_) => "PlaneRef",
        Value::DirectionRef(_) => "DirectionRef",
        Value::SweepCurve(_) => "SweepCurve",
        Value::SweepPath(_) => "SweepPath",
        Value::SweepOptions(_) => "SweepOptions",
        Value::SweepLaw(_) => "SweepLaw",
        Value::VertexEdgeSetbackParam(_) => "VertexEdgeSetbackParam",
        Value::LoftSection(_) => "LoftSection",
        Value::DefeatureMode(_) => "DefeatureMode",
        Value::PartitionKeepMode(_) => "PartitionKeepMode",
        Value::BlendContinuityMode(_) => "BlendContinuityMode",
        Value::FilletRadiusLaw(_) => "FilletRadiusLaw",
        Value::Axis(_) => "Axis",
        Value::SurfaceKindFilter(_) => "SurfaceKindFilter",
        Value::FaceQuery(_) => "FaceQuery",
        Value::EdgeQuery(_) => "EdgeQuery",
        Value::Sense(_) => "Sense",
        Value::ReplaceSurface(_) => "ReplaceSurface",
        Value::Point3(_) => "Point3",
        Value::Vector3(_) => "Vector3",
        Value::Placement(_) => "Placement",
        Value::TopologyAnchor(_) => "TopologyAnchor",
        Value::MateKind(_) => "MateKind",
        Value::CamProfile(_) => "CamProfile",
        Value::CamSegment(_) => "CamSegment",
        Value::ArcTarget(_) => "ArcTarget",
        Value::Sketch(_) => "Sketch",
        Value::ExtrudedSketch(_) => "ExtrudedSketch",
        Value::Sketch3D(_) => "Sketch3D",
        Value::Sketch3DRef(_) => "Sketch3DRef",
        Value::ToolSpec(_) => "ToolSpec",
        Value::CamWorkPlane(_) => "CamWorkPlane",
        Value::RotaryConvention(_) => "RotaryConvention",
        Value::CamSetup(_) => "CamSetup",
        Value::Axis3D(_) => "Axis3D",
        Value::PmiStandard(_) => "PmiStandard",
        Value::DatumGeometryKind(_) => "DatumGeometryKind",
        Value::MaterialCondition(_) => "MaterialCondition",
        Value::PmiDatum(_) => "Datum",
        Value::PmiFcf(_) => "Fcf",
        Value::Command(_) => "Command",
        Value::Rule(_) => "Rule",
        Value::Process(_) => "Process",
        Value::Part(_) => "Part",
        Value::Assembly(_) => "Assembly",
        Value::AssemblyBuilderRef(_) => "AssemblyBuilder",
        Value::Weldment(_) => "Weldment",
        Value::WeldmentBuilderRef(_) => "WeldmentBuilder",
        Value::MemberRef(_) => "MemberRef",
        Value::JointKind(_) => "JointKind",
        Value::WeldStandard(_) => "WeldStandard",
        Value::WeldKind(_) => "WeldKind",
        Value::WeldCallout(_) => "WeldCallout",
        Value::SheetMetal(_) => "SheetMetal",
        Value::ReliefKind(_) => "ReliefKind",
        Value::BendDirection(_) => "BendDirection",
        Value::StandardEnum(e) => e.kind_name(),
        Value::StandardBuilder(b) => b.kind_name(),
        Value::Vertical(v) => v.kind_name(),
        Value::Surfacing(s) => s.kind_name(),
        Value::InstanceRef(_) => "InstanceRef",
        Value::SubAssemblyRef(_) => "SubAssemblyRef",
        Value::PendingJoint(_) => "JointBuilder",
        Value::PartRef(_) => "PartFn",
        Value::ConstraintBuilderRef => "ConstraintBuilder",
        Value::DefaultMarker => "Default",
    }
}

pub(super) fn expect_signed_axis(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<crate::anchor::Axis, DslEvalError> {
    match val {
        Value::Axis(axis) => Ok(*axis),
        other => Err(source.err(
            span,
            format!("expected Axis, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_signed_axes(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<Vec<crate::anchor::Axis>, DslEvalError> {
    match val {
        Value::Array(items) => items
            .iter()
            .map(|item| expect_signed_axis(item, span, source))
            .collect(),
        Value::Axis(axis) => Ok(vec![*axis]),
        other => Err(source.err(
            span,
            format!(
                "expected `[Axis; N]` or `Axis`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_process(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<Process, DslEvalError> {
    match val {
        Value::Process(process) => Ok(*process),
        other => Err(source.err(
            span,
            format!("expected Process, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_axis(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<cadio_model::Axis, DslEvalError> {
    match val {
        Value::Axis(axis) => Ok(axis.into_model_axis()),
        Value::Str(s) => cadio_model::Axis::parse(s)
            .ok_or_else(|| source.err(span, format!("expected Axis (`x`, `y`, `z`), found `{s}`"))),
        other => Err(source.err(
            span,
            format!("expected Axis, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_surface_kind(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<cadio_model::SurfaceKindFilter, DslEvalError> {
    match val {
        Value::SurfaceKindFilter(kind) => Ok(*kind),
        other => Err(source.err(
            span,
            format!(
                "expected SurfaceKindFilter, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_tracked_face_query(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<TrackedFaceQuery, DslEvalError> {
    match val {
        Value::FaceQuery(q) => Ok(q.clone()),
        other => Err(source.err(
            span,
            format!("expected FaceQuery, found {}", value_kind_name(other)),
        )),
    }
}

pub(super) fn expect_tracked_edge_query(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<TrackedEdgeQuery, DslEvalError> {
    match val {
        Value::EdgeQuery(q) => Ok(q.clone()),
        other => Err(source.err(
            span,
            format!("expected EdgeQuery, found {}", value_kind_name(other)),
        )),
    }
}
