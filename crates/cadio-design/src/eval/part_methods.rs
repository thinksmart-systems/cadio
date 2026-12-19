use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_part_method(
        &mut self,
        mut tp: TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        match method {
            "expect" | "unwrap" => {
                // `Part::feature(...)` already returned `Value::Part` on `Ok`; `.expect`/`.unwrap`
                // pass through cleanly.
                let expected = if method == "expect" { 1 } else { 0 };
                check_arity(method, args, expected, span, self.source)?;
                Ok(Value::Part(tp))
            }
            "param" => {
                check_arity(method, args, 2, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let expr = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                tp.part = tp.part.param(name, expr);
                Ok(Value::Part(tp))
            }
            "params" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Array(items) = &args[0] else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        "`.params(...)` expects an array of `(key, expr)` tuples",
                    ));
                };
                for item in items {
                    let Value::Tuple(pair) = item else {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            "`.params(...)` elements must be `(key, expr)` tuples",
                        ));
                    };
                    if pair.len() != 2 {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            "`.params(...)` tuples must have 2 elements",
                        ));
                    }
                    let k = expect_str(&pair[0], arg_exprs[0].span(), self.source)?;
                    let v = expect_str(&pair[1], arg_exprs[0].span(), self.source)?;
                    tp.part = tp.part.param(k, v);
                }
                Ok(Value::Part(tp))
            }
            "bind" => {
                check_arity(method, args, 2, span, self.source)?;
                let target = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let expr = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                tp.part = tp.part.bind(target.clone(), expr.clone());
                let qualified_target = match cadio_model::parse_binding_target(&target) {
                    Some((rec_id, field_path)) => {
                        let rec = if rec_id.contains('/') {
                            rec_id.to_owned()
                        } else {
                            format!("{}/{rec_id}", tp.part.name())
                        };
                        format!("{rec}.{field_path}")
                    }
                    None => target,
                };
                tp.explicit_binds.push(ExplicitBind {
                    target: qualified_target,
                    expr,
                    line,
                });
                Ok(Value::Part(tp))
            }
            "rule" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Rule(rule) = args[0] else {
                    return Err(self
                        .source
                        .err(arg_exprs[0].span(), "`.rule(...)` expects a `Rule`"));
                };
                tp.part = tp.part.rule(rule);
                Ok(Value::Part(tp))
            }
            "placed" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Placement(p) = &args[0] else {
                    return Err(self
                        .source
                        .err(arg_exprs[0].span(), "`.placed(...)` expects a `Placement`"));
                };
                tp.part = tp.part.placed(p.placement);
                Ok(Value::Part(tp))
            }
            "allow_refused" => {
                check_arity(method, args, 2, span, self.source)?;
                let cap = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let reason = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                tp.part = tp.part.allow_refused(cap, &reason);
                Ok(Value::Part(tp))
            }
            "feature" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Command(cmd) = &args[1] else {
                    return Err(self
                        .source
                        .err(arg_exprs[1].span(), "`.feature(...)` expects a `Command`"));
                };
                tp.part = tp
                    .part
                    .feature(&id, cmd.command.clone())
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: cmd.fields.clone(),
                });
                Ok(Value::Part(tp))
            }
            "box_" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let w = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let h = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let b = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let a = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.validate_box(
                    &tp.part, &id, None, w.value, h.value, b.value, a.value, span,
                )?;
                tp.part = tp.part.box_(&id, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "box_on" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let w = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let h = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let b = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let a = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.validate_box(
                    &tp.part,
                    &id,
                    Some(plane.as_str()),
                    w.value,
                    h.value,
                    b.value,
                    a.value,
                    span,
                )?;
                tp.part = tp
                    .part
                    .box_on(&id, &plane, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "box_named" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let w = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let h = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let b = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let a = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.validate_box(
                    &tp.part, &id, None, w.value, h.value, b.value, a.value, span,
                )?;
                tp.part = tp
                    .part
                    .box_named(&id, &name, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "box_on_named" => {
                check_arity(method, args, 7, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let name = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let w = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let h = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let b = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let a = expect_scalar(&args[6], arg_exprs[6].span(), self.source)?;
                self.validate_box(
                    &tp.part,
                    &id,
                    Some(plane.as_str()),
                    w.value,
                    h.value,
                    b.value,
                    a.value,
                    span,
                )?;
                tp.part = tp
                    .part
                    .box_on_named(&id, &plane, &name, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "cylinder" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let radius = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let height = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.cylinder(&id, radius.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self
                        .scalar_fields(&[("radius", radius), ("height", height)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "cylinder_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let radius = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let height = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .cylinder_named(&id, &name, radius.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self
                        .scalar_fields(&[("radius", radius), ("height", height)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "torus" | "torus_named" => self.eval_torus(tp, method, args, arg_exprs, line, span),
            "slot" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let length = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let width = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let height = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.slot(&id, length.value, width.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "slot_on" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let length = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let width = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let height = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .slot_on(&id, &plane, length.value, width.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "slot_named" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let length = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let width = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let height = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .slot_named(&id, &name, length.value, width.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "slot_on_named" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let name = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let length = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let width = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let height = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.slot_on_named(
                    &id,
                    &plane,
                    &name,
                    length.value,
                    width.value,
                    height.value,
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "revolve" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let inner = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let outer = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let top = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let height = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let angle = TrackedScalar::implicit(
                    360.0,
                    "implicit revolve angle (360.0)",
                    line,
                    active_loop,
                );
                tp.part = tp
                    .part
                    .revolve(&id, inner.value, outer.value, top.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("inner", inner),
                            ("outer", outer),
                            ("top", top),
                            ("height", height),
                            ("angle", angle),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "revolve_named" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let inner = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let outer = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let top = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let height = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let angle = TrackedScalar::implicit(
                    360.0,
                    "implicit revolve angle (360.0)",
                    line,
                    active_loop,
                );
                tp.part = tp.part.revolve_named(
                    &id,
                    &name,
                    inner.value,
                    outer.value,
                    top.value,
                    height.value,
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("inner", inner),
                            ("outer", outer),
                            ("top", top),
                            ("height", height),
                            ("angle", angle),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "revolve_about" => {
                check_arity(method, args, 8, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let axis = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let angle = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let inner = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let outer = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let top = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let height = expect_scalar(&args[6], arg_exprs[6].span(), self.source)?;
                let name = expect_opt_str(&args[7], arg_exprs[7].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.revolve_about(
                    &id,
                    &axis,
                    angle.value,
                    inner.value,
                    outer.value,
                    top.value,
                    height.value,
                    name.as_deref(),
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("inner", inner),
                            ("outer", outer),
                            ("top", top),
                            ("height", height),
                            ("angle", angle),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "cut_hole" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let radius = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.cut_hole(&id, &target, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "cut_hole_at" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let hx = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let hy = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let radius = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .cut_hole_at(&id, &target, hx.value, hy.value, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("hole_x", hx), ("hole_y", hy), ("radius", radius)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "fillet" => {
                if args.len() == 4 && matches!(&args[2], Value::EdgeQuery(_)) {
                    return self.eval_fillet_selected(tp, args, arg_exprs, line, span);
                }
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let radius = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams::new(target.clone(), None, radius.value));
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet(&id, &target, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "material" => {
                check_arity(method, args, 2, span, self.source)?;
                let entity = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let material = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                if !cadio_model::document::is_valid_anchor_feature_id(&entity) {
                    return Err(self
                        .source
                        .err(span, format!("invalid material entity id `{entity}`")));
                }
                if !cadio_model::document::is_valid_material_name(&material) {
                    return Err(self
                        .source
                        .err(span, format!("invalid material name `{material}`")));
                }
                tp.part = tp.part.material(&entity, &material);
                Ok(Value::Part(tp))
            }
            "fillet_selected" => {
                check_arity(method, args, 4, span, self.source)?;
                self.eval_fillet_selected(tp, args, arg_exprs, line, span)
            }
            "fillet_edges" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let radius = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams::new(
                    target.clone(),
                    Some(edges.clone()),
                    radius.value,
                ));
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_edges(&id, &target, edges, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_chain" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let seed_edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let radius = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams {
                    id: target.clone(),
                    seed_edge: Some(seed_edge),
                    tangent_chain: true,
                    radius: radius.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_chain(&id, &target, seed_edge, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_chordal" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let chordal_width = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams {
                    id: target.clone(),
                    edges: Some(edges.clone()),
                    chordal_width: Some(chordal_width.value),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .fillet_chordal(&id, &target, edges, chordal_width.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("chordal_width", chordal_width)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_plane" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane_name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let offset = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::DatumPlane(DatumPlaneParams {
                    plane: Some(plane_name.clone()),
                    offset: offset.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_plane(&id, &plane_name, offset.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("offset", offset)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_plane_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let plane_name = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let offset = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::DatumPlane(DatumPlaneParams {
                    name: Some(name.clone()),
                    plane: Some(plane_name.clone()),
                    offset: offset.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .datum_plane_named(&id, &name, &plane_name, offset.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("offset", offset)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_plane_frame" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let mp = expect_model_plane(
                    &args[1],
                    arg_exprs[1].span(),
                    line,
                    active_loop,
                    self.source,
                )?;
                let cmd = Command::DatumPlane(DatumPlaneParams {
                    origin: Some([mp.plane.origin.x, mp.plane.origin.y, mp.plane.origin.z]),
                    normal: Some([mp.plane.normal.x, mp.plane.normal.y, mp.plane.normal.z]),
                    x_axis: Some([mp.plane.x_axis.x, mp.plane.x_axis.y, mp.plane.x_axis.z]),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_plane_frame(&id, mp.plane);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: mp.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_axis" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let origin = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let direction = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let orig = [origin[0].value, origin[1].value, origin[2].value];
                let dir = [direction[0].value, direction[1].value, direction[2].value];
                let cmd = Command::DatumAxis(DatumAxisParams {
                    origin: Some(orig),
                    direction: Some(dir),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_axis(&id, orig, dir);
                let mut fields = Vec::new();
                push_vec3_fields("origin", &origin, active_loop, &mut fields);
                push_vec3_fields("direction", &direction, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "datum_axis_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let origin = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let direction = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                let orig = [origin[0].value, origin[1].value, origin[2].value];
                let dir = [direction[0].value, direction[1].value, direction[2].value];
                let cmd = Command::DatumAxis(DatumAxisParams {
                    name: Some(name.clone()),
                    origin: Some(orig),
                    direction: Some(dir),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_axis_named(&id, &name, orig, dir);
                let mut fields = Vec::new();
                push_vec3_fields("origin", &origin, active_loop, &mut fields);
                push_vec3_fields("direction", &direction, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "datum_axis_on" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let axis = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let cmd = Command::DatumAxis(DatumAxisParams {
                    axis: Some(axis.clone()),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_axis_on(&id, &axis);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "chamfer" => {
                check_arity(method, args, 4, span, self.source)?;
                if matches!(&args[2], Value::EdgeQuery(_)) {
                    return self.eval_chamfer_selected(tp, args, arg_exprs, line, span);
                }
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let distance = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Chamfer(ChamferParams {
                    id: target.clone(),
                    edges: Some(edges.clone()),
                    distance: distance.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.chamfer(&id, &target, edges, distance.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("distance", distance)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "chamfer_selected" => {
                check_arity(method, args, 4, span, self.source)?;
                self.eval_chamfer_selected(tp, args, arg_exprs, line, span)
            }
            "chamfer_chain" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let seed_edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let distance = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Chamfer(ChamferParams {
                    id: target.clone(),
                    seed_edge: Some(seed_edge),
                    tangent_chain: true,
                    distance: distance.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .chamfer_chain(&id, &target, seed_edge, distance.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("distance", distance)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_variable" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let r0 = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let r1 = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let cmd = Command::FilletVariable(FilletVariableParams {
                    id: target.clone(),
                    edge: Some(edge),
                    edge_id: None,
                    edges: None,
                    edge_ids: None,
                    r0: r0.value,
                    r1: r1.value,
                    law: None,
                    chordal_width: None,
                    continuity: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .fillet_variable(&id, &target, edge, r0.value, r1.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("r0", r0), ("r1", r1)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_variable_law" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let law = expect_fillet_radius_law(&args[3], arg_exprs[3].span(), self.source)?;
                let (r0_val, r1_val) = law_endpoint_radii(&law);
                let cmd = Command::FilletVariable(FilletVariableParams {
                    id: target.clone(),
                    edge: Some(edge),
                    edge_id: None,
                    edges: None,
                    edge_ids: None,
                    r0: r0_val,
                    r1: r1_val,
                    law: Some(law.clone()),
                    chordal_width: None,
                    continuity: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_variable_law(&id, &target, edge, law);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "fillet_variable_edges" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let law = expect_fillet_radius_law(&args[3], arg_exprs[3].span(), self.source)?;
                let (r0_val, r1_val) = law_endpoint_radii(&law);
                let cmd = Command::FilletVariable(FilletVariableParams {
                    id: target.clone(),
                    edge: None,
                    edge_id: None,
                    edges: Some(edges.clone()),
                    edge_ids: None,
                    r0: r0_val,
                    r1: r1_val,
                    law: Some(law.clone()),
                    chordal_width: None,
                    continuity: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_variable_edges(&id, &target, edges, law);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "partition" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let bodies = expect_str_list(&args[1], arg_exprs[1].span(), self.source)?;
                let keep = expect_partition_keep_mode(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::Partition(PartitionParams {
                    bodies: bodies.clone(),
                    keep: keep.clone(),
                    fuzzy_tolerance: None,
                    split_cells: false,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let body_refs: Vec<&str> = bodies.iter().map(String::as_str).collect();
                tp.part = tp.part.partition(&id, body_refs, keep);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "partition_with" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let bodies = expect_str_list(&args[1], arg_exprs[1].span(), self.source)?;
                let keep = expect_partition_keep_mode(&args[2], arg_exprs[2].span(), self.source)?;
                let fuzzy_tolerance = match &args[3] {
                    Value::Option(None) => None,
                    Value::Option(Some(inner)) => {
                        Some(expect_scalar(inner, arg_exprs[3].span(), self.source)?.value)
                    }
                    other => {
                        return Err(self.source.err(
                            arg_exprs[3].span(),
                            format!(
                                "expected `Option<f64>` for `fuzzy_tolerance`, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let split_cells = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                let cmd = Command::Partition(PartitionParams {
                    bodies: bodies.clone(),
                    keep: keep.clone(),
                    fuzzy_tolerance,
                    split_cells,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let body_refs: Vec<&str> = bodies.iter().map(String::as_str).collect();
                tp.part =
                    tp.part
                        .partition_with(&id, body_refs, keep, fuzzy_tolerance, split_cells);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "draft" => {
                check_arity(method, args, 6, span, self.source)?;
                if matches!(&args[2], Value::FaceQuery(_)) {
                    return self.eval_draft_selected(tp, args, arg_exprs, line, span);
                }
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let neutral_plane = expect_plane_ref(&args[3], arg_exprs[3].span(), self.source)?;
                let pull_direction =
                    expect_direction_ref(&args[4], arg_exprs[4].span(), self.source)?;
                let angle_degrees = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let cmd = Command::Draft(DraftParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    face_ids: None,
                    neutral_plane: neutral_plane.to_plane_ref(),
                    pull_direction: pull_direction.to_direction_ref(),
                    angle_degrees: angle_degrees.value,
                    unit: None,
                    selector: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.draft(
                    &id,
                    &target,
                    faces,
                    neutral_plane.to_plane_ref(),
                    pull_direction.to_direction_ref(),
                    angle_degrees.value,
                );
                let mut fields = Vec::new();
                neutral_plane.push_fields("neutral_plane", active_loop, &mut fields);
                pull_direction.push_fields("pull_direction", active_loop, &mut fields);
                push_scalar_field("angle_degrees", &angle_degrees, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "draft_selected" => {
                check_arity(method, args, 6, span, self.source)?;
                self.eval_draft_selected(tp, args, arg_exprs, line, span)
            }
            "sweep" | "sweep_with" => {
                let expected = if method == "sweep" { 3 } else { 4 };
                check_arity(method, args, expected, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let profile = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let spine_in =
                    expect_sweep_spine_input(&args[2], arg_exprs[2].span(), self.source)?;
                let opts = if method == "sweep_with" {
                    let Value::SweepOptions(o) = &args[3] else {
                        return Err(self.source.err(
                            arg_exprs[3].span(),
                            "`.sweep_with(...)` expects `SweepOptions`",
                        ));
                    };
                    o.clone()
                } else {
                    TrackedSweepOptions::default_at(line, active_loop)
                };
                let (path_val, spine_val, mut fields) = match &spine_in {
                    TrackedSweepSpine::Curve(c) => {
                        let mut f = Vec::new();
                        c.push_fields("spine", active_loop, &mut f);
                        (None, Some(Box::new(c.to_sweep_curve())), f)
                    }
                    TrackedSweepSpine::Path(p) => {
                        let mut f = Vec::new();
                        p.push_fields("path", active_loop, &mut f);
                        (Some(p.to_sweep_path()), None, f)
                    }
                };
                let twist_radians = if opts.twist_radians.value == 0.0 && !opts.has_twist {
                    None
                } else {
                    push_scalar_field(
                        "twist_radians",
                        &opts.twist_radians,
                        active_loop,
                        &mut fields,
                    );
                    Some(opts.twist_radians.value)
                };
                if opts.has_end_scale || (opts.end_scale.value - 1.0).abs() > f64::EPSILON {
                    push_scalar_field("end_scale", &opts.end_scale, active_loop, &mut fields);
                }
                let cmd = Command::Sweep(SweepParams {
                    profile: Some(profile.clone()),
                    path: path_val,
                    spine: spine_val,
                    twist_radians,
                    end_scale: opts.end_scale.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = match spine_in {
                    TrackedSweepSpine::Curve(c) => {
                        tp.part
                            .sweep_with(&id, &profile, c.to_sweep_curve(), opts.to_options())
                    }
                    TrackedSweepSpine::Path(p) => {
                        tp.part
                            .sweep_with(&id, &profile, p.to_sweep_path(), opts.to_options())
                    }
                };
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "loft" | "loft_named" => {
                let (id, name_opt, sections_idx) = if method == "loft" {
                    check_arity(method, args, 2, span, self.source)?;
                    (
                        expect_str(&args[0], arg_exprs[0].span(), self.source)?,
                        None,
                        1usize,
                    )
                } else {
                    check_arity(method, args, 3, span, self.source)?;
                    (
                        expect_str(&args[0], arg_exprs[0].span(), self.source)?,
                        Some(expect_str(&args[1], arg_exprs[1].span(), self.source)?),
                        2usize,
                    )
                };
                let tracked_sections = expect_loft_section_list(
                    &args[sections_idx],
                    arg_exprs[sections_idx].span(),
                    self.source,
                )?;
                let specs: Vec<LoftSectionSpec> = tracked_sections
                    .iter()
                    .map(|s| s.to_spec(|f| f.to_owned()))
                    .collect();
                let cmd = Command::Loft(LoftParams {
                    sections: specs,
                    name: name_opt.clone(),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let sections: Vec<LoftSection> = tracked_sections
                    .iter()
                    .map(TrackedLoftSection::to_loft_section)
                    .collect();
                let mut fields = Vec::new();
                for (idx, sec) in tracked_sections.iter().enumerate() {
                    sec.push_fields(idx, active_loop, &mut fields);
                }
                tp.part = match name_opt {
                    Some(name) => tp.part.loft_named(&id, &name, sections),
                    None => tp.part.loft(&id, sections),
                };
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "shell" => {
                check_arity(method, args, 4, span, self.source)?;
                if matches!(&args[3], Value::FaceQuery(_)) {
                    return self.eval_shell_selected(tp, args, arg_exprs, line, span);
                }
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let wall = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let open = expect_str(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Shell(ShellParams::new(
                    target.clone(),
                    wall.value,
                    Some(open.clone()),
                ));
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.shell(&id, &target, wall.value, &open);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("wall", wall)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "shell_selected" => {
                check_arity(method, args, 4, span, self.source)?;
                self.eval_shell_selected(tp, args, arg_exprs, line, span)
            }
            "offset_faces" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let distance = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::OffsetFaces(OffsetFacesParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    distance: distance.value,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.offset_faces(&id, &target, faces, distance.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("distance", distance)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "move_faces" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let translation = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                let t_arr = [
                    translation[0].value,
                    translation[1].value,
                    translation[2].value,
                ];
                let cmd = Command::MoveFaces(MoveFacesParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    translation: t_arr,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.move_faces(&id, &target, faces, t_arr);
                let mut fields = Vec::new();
                push_vec3_fields("translation", &translation, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "delete_faces" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::DeleteFaces(DeleteFacesParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.delete_faces(&id, &target, faces);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "defeature" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let mode = expect_defeature_mode(&args[2], arg_exprs[2].span(), self.source)?;
                let faces = expect_u64_list(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Defeature(DefeatureParams {
                    id: target.clone(),
                    mode,
                    faces: faces.clone(),
                    linear_tolerance: None,
                    angular_tolerance: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.defeature(&id, &target, mode, faces);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "defeature_holes" | "defeature_chamfers" | "defeature_pockets" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let mode = match method {
                    "defeature_holes" => DefeatureMode::Holes,
                    "defeature_chamfers" => DefeatureMode::Chamfers,
                    _ => DefeatureMode::Pockets,
                };
                let cmd = Command::Defeature(DefeatureParams {
                    id: target.clone(),
                    mode,
                    faces: Vec::new(),
                    linear_tolerance: None,
                    angular_tolerance: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.defeature(&id, &target, mode, []);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "defeature_faces" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::Defeature(DefeatureParams {
                    id: target.clone(),
                    mode: DefeatureMode::Faces,
                    faces: faces.clone(),
                    linear_tolerance: None,
                    angular_tolerance: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.defeature_faces(&id, &target, faces);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "heal" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let sew_tolerance = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let min_edge_length = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let resync_pcurves = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                let fix_orientation = expect_bool(&args[5], arg_exprs[5].span(), self.source)?;
                let cmd = Command::Heal(HealParams {
                    id: target.clone(),
                    sew_tolerance: sew_tolerance.value,
                    min_edge_length: min_edge_length.value,
                    resync_pcurves,
                    fix_orientation,
                    preset: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.heal(
                    &id,
                    &target,
                    sew_tolerance.value,
                    min_edge_length.value,
                    resync_pcurves,
                    fix_orientation,
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("sew_tolerance", sew_tolerance),
                            ("min_edge_length", min_edge_length),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "mirror" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let mp = expect_model_plane(
                    &args[2],
                    arg_exprs[2].span(),
                    line,
                    active_loop,
                    self.source,
                )?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let params = MirrorParams {
                    id: target.clone(),
                    name: None,
                    plane: None,
                    origin: Some([mp.plane.origin.x, mp.plane.origin.y, mp.plane.origin.z]),
                    normal: Some([mp.plane.normal.x, mp.plane.normal.y, mp.plane.normal.z]),
                    unit: None,
                };
                let value = serde_json::to_value(params)
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                cadio_model::commands::validate_record(MIRROR, &value)
                    .map_err(|err| self.source.err(span, err))?;
                tp.part = tp.part.mirror(&id, &target, mp.plane);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: mp.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "mirror_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let target = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let mp = expect_model_plane(
                    &args[3],
                    arg_exprs[3].span(),
                    line,
                    active_loop,
                    self.source,
                )?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let params = MirrorParams {
                    id: target.clone(),
                    name: Some(name.clone()),
                    plane: None,
                    origin: Some([mp.plane.origin.x, mp.plane.origin.y, mp.plane.origin.z]),
                    normal: Some([mp.plane.normal.x, mp.plane.normal.y, mp.plane.normal.z]),
                    unit: None,
                };
                let value = serde_json::to_value(params)
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                cadio_model::commands::validate_record(MIRROR, &value)
                    .map_err(|err| self.source.err(span, err))?;
                tp.part = tp.part.mirror_named(&id, &name, &target, mp.plane);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: mp.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "mirror_on" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let plane_word = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let params = MirrorParams {
                    id: target.clone(),
                    name: None,
                    plane: if tp.part.has_datum_plane(&plane_word) {
                        None
                    } else {
                        Some(plane_word.clone())
                    },
                    origin: None,
                    normal: None,
                    unit: None,
                };
                let value = serde_json::to_value(params)
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                cadio_model::commands::validate_record(MIRROR, &value)
                    .map_err(|err| self.source.err(span, err))?;
                tp.part = tp.part.mirror_on(&id, &target, &plane_word);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "heal_industrial" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let cmd = Command::Heal(HealParams {
                    id: target.clone(),
                    preset: Some("industrial".to_owned()),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.heal_industrial(&id, &target);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "cut" | "union" | "subtract" | "intersect" | "union_fuzzy" | "subtract_fuzzy"
            | "intersect_fuzzy" => {
                let fuzzy = method.ends_with("_fuzzy");
                check_arity(method, args, if fuzzy { 4 } else { 3 }, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let a = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let b = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let mut fields = Vec::new();
                let command = if method == "cut" {
                    tp.part.cut_command(&a, &b)
                } else {
                    let operation =
                        cadio_model::commands::boolean_word(method.trim_end_matches("_fuzzy"))
                            .map_err(|e| self.source.err(span, e))?;
                    let fuzzy_tolerance = if fuzzy {
                        let t = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                        let value = t.value;
                        fields = self.scalar_fields(&[("fuzzy_tolerance", t)], active_loop);
                        Some(value)
                    } else {
                        None
                    };
                    tp.part
                        .boolean_command(operation, &a, &b, [], fuzzy_tolerance)
                };
                tp.part = tp
                    .part
                    .feature(&id, command)
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "beside" => {
                check_arity(method, args, 1, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                tp.part = tp
                    .part
                    .beside(&id)
                    .map_err(|err| self.source.err(span, err))?;
                Ok(Value::Part(tp))
            }
            "place_feature" | "occurrence" => {
                let instance = method == "occurrence";
                let arity = if instance { 4 } else { 3 };
                check_arity(method, args, arity, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let Value::Placement(p) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        format!("`.{method}(...)` expects a `Placement`"),
                    ));
                };
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = if instance {
                    let quantity = expect_u32(&args[3], arg_exprs[3].span(), self.source)?;
                    tp.part
                        .occurrence(&id, &target, p.placement, quantity)
                        .map_err(|error| self.source.err(span, error))?
                } else {
                    tp.part.place_feature(&id, &target, p.placement)
                };
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: p.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "hide" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let Value::Bool(hidden) = args[2] else {
                    return Err(self
                        .source
                        .err(arg_exprs[2].span(), "`.hide(...)` expects a `bool`"));
                };
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.hide(&id, &target, hidden);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "dimension" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let segment = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let kind = expect_str(&args[3], arg_exprs[3].span(), self.source)?;
                let value = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let cmd = Command::Dimension(DimensionParams {
                    id: target.clone(),
                    segment,
                    kind: kind.clone(),
                    value: value.value,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.dimension(&id, &target, segment, &kind, value.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("value", value)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "sketch" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::ExtrudedSketch(ext) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.sketch(...)` expects an `ExtrudedSketch`",
                    ));
                };
                let mut check_profile = ext.extruded.profile_params().clone();
                if check_profile
                    .plane
                    .as_deref()
                    .is_some_and(|p| tp.part.has_datum_plane(p))
                {
                    check_profile.plane = None;
                }
                let cmd = Command::CreateProfile(check_profile);
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let has_constraints = !ext.extruded.constraints().is_empty();
                if has_constraints {
                    self.ensure_feature_id_free(&tp.part, &format!("{id}#constraints"), span)?;
                }
                tp.part = tp.part.sketch(&id, ext.extruded.clone());
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: ext.profile_fields.clone(),
                });
                if has_constraints {
                    tp.feature_metas.push(FeatureMeta {
                        line,
                        fields: ext.constraint_fields.clone(),
                    });
                }
                Ok(Value::Part(tp))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Part`"))),
        }
    }
}
