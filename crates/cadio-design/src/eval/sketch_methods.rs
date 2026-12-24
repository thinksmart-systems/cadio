use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_imported_profile_method(
        &self,
        profile: crate::outline::Profile<crate::outline::Closed>,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let to_tracked_sketch = |plane: Plane| -> TrackedSketch {
            let active_loop = self.active_loop();
            let make_pt = |pt: [f64; 2], label: &str| -> [TrackedScalar; 2] {
                [
                    TrackedScalar::implicit(pt[0], label, line, active_loop),
                    TrackedScalar::implicit(pt[1], label, line, active_loop),
                ]
            };
            let points = profile
                .points()
                .iter()
                .map(|&pt| make_pt(pt, "imported_profile"))
                .collect();
            let arcs = profile
                .arcs()
                .iter()
                .map(|arc| (arc.after, make_pt(arc.through, "imported_profile_arc")))
                .collect();
            let holes = profile
                .holes()
                .iter()
                .map(|hole| {
                    hole.iter()
                        .map(|&pt| make_pt(pt, "imported_profile_hole"))
                        .collect()
                })
                .collect();
            TrackedSketch {
                projections: Vec::new(),
                plane,
                datum_plane: None,
                at: None,
                name: None,
                points,
                arcs,
                dimensions: Vec::new(),
                holes,
                size: None,
                constraints: Vec::new(),
                init_line: line,
            }
        };
        match method {
            "unwrap" => {
                check_arity(method, args, 0, span, self.source)?;
                Ok(Value::ImportedProfile(Box::new(profile)))
            }
            "expect" => {
                check_arity(method, args, 1, span, self.source)?;
                let _ = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                Ok(Value::ImportedProfile(Box::new(profile)))
            }
            "to_sketch" => {
                check_arity(method, args, 1, span, self.source)?;
                let plane = expect_plane(&args[0], arg_exprs[0].span(), self.source)?;
                Ok(Value::Sketch(to_tracked_sketch(plane)))
            }
            "extrude" => {
                let sk = to_tracked_sketch(Plane::XY);
                self.eval_sketch_method(sk, "extrude", args, arg_exprs, line, span)
            }
            "extrude_on" => {
                let sk = to_tracked_sketch(Plane::XY);
                self.eval_sketch_method(sk, "extrude_on", args, arg_exprs, line, span)
            }
            "extrude_symmetric" => {
                let sk = to_tracked_sketch(Plane::XY);
                self.eval_sketch_method(sk, "extrude_symmetric", args, arg_exprs, line, span)
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on imported `Profile`"),
            )),
        }
    }

    pub(super) fn eval_sketch_method(
        &self,
        mut sk: TrackedSketch,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        _line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "named" => {
                check_arity(method, args, 1, span, self.source)?;
                sk.name = Some(expect_str(&args[0], arg_exprs[0].span(), self.source)?);
                Ok(Value::Sketch(sk))
            }
            "at" => {
                check_arity(method, args, 1, span, self.source)?;
                sk.at = Some(expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?);
                Ok(Value::Sketch(sk))
            }
            "points" | "closed_loop" => {
                check_arity(method, args, 1, span, self.source)?;
                sk.points = expect_point2_list(&args[0], arg_exprs[0].span(), self.source)?;
                Ok(Value::Sketch(sk))
            }
            "project_edge" => {
                check_arity(method, args, 4, span, self.source)?;
                sk.projections
                    .push(projection::parse(args, span, self.source)?);
                Ok(Value::Sketch(sk))
            }
            "arc" => {
                check_arity(method, args, 2, span, self.source)?;
                let after = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let through = expect_point2(&args[1], arg_exprs[1].span(), self.source)?;
                sk.arcs.push((after, through));
                Ok(Value::Sketch(sk))
            }
            "hole" => {
                check_arity(method, args, 1, span, self.source)?;
                let hole = expect_point2_list(&args[0], arg_exprs[0].span(), self.source)?;
                sk.holes.push(hole);
                Ok(Value::Sketch(sk))
            }
            "size" => {
                check_arity(method, args, 2, span, self.source)?;
                let w = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                let h = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                sk.size = Some((w, h));
                Ok(Value::Sketch(sk))
            }
            "dimension" => {
                check_arity(method, args, 3, span, self.source)?;
                let segment = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let kind = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let value = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                sk.dimensions.push((segment, kind, value));
                Ok(Value::Sketch(sk))
            }
            "extrude" => {
                check_arity(method, args, 2, span, self.source)?;
                let below = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                let above = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                Ok(Value::ExtrudedSketch(self.finish_sketch(sk, below, above)))
            }
            "extrude_on" => {
                check_arity(method, args, 3, span, self.source)?;
                sk.plane = expect_plane(&args[0], arg_exprs[0].span(), self.source)?;
                let below = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let above = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Ok(Value::ExtrudedSketch(self.finish_sketch(sk, below, above)))
            }
            "extrude_symmetric" => {
                check_arity(method, args, 1, span, self.source)?;
                let thickness = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                let half_val = clean_zero(thickness.value * 0.5);
                let sym_line = self.source.line_col(span).0;
                let expr_text =
                    format!("({}) * 0.5", self.source.slice(arg_exprs[0].span()).trim());
                let model_expr = thickness
                    .model_expr
                    .as_deref()
                    .map(|m| format!("({m}) * 0.5"));
                let half = TrackedScalar {
                    value: half_val,
                    origin: self.formula_or_loop(expr_text, sym_line),
                    model_expr,
                    refs_param: thickness.refs_param,
                };
                Ok(Value::ExtrudedSketch(self.finish_sketch(
                    sk,
                    half.clone(),
                    half,
                )))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Sketch`"))),
        }
    }

    pub(super) fn finish_sketch(
        &self,
        sk: TrackedSketch,
        below: TrackedScalar,
        above: TrackedScalar,
    ) -> TrackedExtrudedSketch {
        let active_loop = self.active_loop();
        let mut built = if let Some(datum) = &sk.datum_plane {
            Sketch::on_datum(datum.clone())
        } else {
            Sketch::on(sk.plane)
        };
        if let Some(name) = &sk.name {
            built = built.named(name.clone());
        }
        let at_scalar = sk.at.unwrap_or_else(|| {
            TrackedScalar::implicit(0.0, "implicit sketch at (0.0)", sk.init_line, active_loop)
        });
        built = built.at(at_scalar.value);
        let pts_vals: Vec<[f64; 2]> = sk.points.iter().map(|[x, y]| [x.value, y.value]).collect();
        built = built.points(pts_vals);
        for link in &sk.projections {
            built = built.project_edge(&link.entity, link.edge, link.vertices[0], link.vertices[1]);
        }
        for (after, [tx, ty]) in &sk.arcs {
            built = built.arc(*after, [tx.value, ty.value]);
        }
        for hole in &sk.holes {
            let hole_vals: Vec<[f64; 2]> = hole.iter().map(|[x, y]| [x.value, y.value]).collect();
            built = built.hole(hole_vals);
        }
        let (w_scalar, h_scalar) = sk.size.unwrap_or_else(|| {
            (
                TrackedScalar::implicit(
                    0.0,
                    "implicit sketch width (0.0)",
                    sk.init_line,
                    active_loop,
                ),
                TrackedScalar::implicit(
                    0.0,
                    "implicit sketch height (0.0)",
                    sk.init_line,
                    active_loop,
                ),
            )
        });
        built = built.size(w_scalar.value, h_scalar.value);
        for (seg, kind, val) in &sk.dimensions {
            built = built.dimension(*seg, kind.clone(), val.value);
        }
        let tracked_constraints = sk.constraints;
        if !tracked_constraints.is_empty() {
            let snapshot = tracked_constraints.clone();
            built = built.constrain(|c| {
                for item in &snapshot {
                    item.apply_to_builder(c);
                }
            });
        }

        let mut profile_fields = Vec::new();
        for (idx, [px, py]) in sk.points.iter().enumerate() {
            profile_fields.push(FieldRecordEntry {
                json_key: format!("points[{idx}][0]"),
                ownership: px.to_ownership(active_loop, "x"),
                binding_expr: px.as_binding_expr(),
            });
            profile_fields.push(FieldRecordEntry {
                json_key: format!("points[{idx}][1]"),
                ownership: py.to_ownership(active_loop, "y"),
                binding_expr: py.as_binding_expr(),
            });
        }
        for (idx, (_, [tx, ty])) in sk.arcs.iter().enumerate() {
            profile_fields.push(FieldRecordEntry {
                json_key: format!("arcs[{idx}].through[0]"),
                ownership: tx.to_ownership(active_loop, "through[0]"),
                binding_expr: tx.as_binding_expr(),
            });
            profile_fields.push(FieldRecordEntry {
                json_key: format!("arcs[{idx}].through[1]"),
                ownership: ty.to_ownership(active_loop, "through[1]"),
                binding_expr: ty.as_binding_expr(),
            });
        }
        for (h_idx, hole) in sk.holes.iter().enumerate() {
            for (p_idx, [hx, hy]) in hole.iter().enumerate() {
                profile_fields.push(FieldRecordEntry {
                    json_key: format!("holes[{h_idx}][{p_idx}][0]"),
                    ownership: hx.to_ownership(active_loop, "x"),
                    binding_expr: hx.as_binding_expr(),
                });
                profile_fields.push(FieldRecordEntry {
                    json_key: format!("holes[{h_idx}][{p_idx}][1]"),
                    ownership: hy.to_ownership(active_loop, "y"),
                    binding_expr: hy.as_binding_expr(),
                });
            }
        }
        for (d_idx, (_, _, val)) in sk.dimensions.iter().enumerate() {
            profile_fields.push(FieldRecordEntry {
                json_key: format!("dimensions[{d_idx}].value"),
                ownership: val.to_ownership(active_loop, "value"),
                binding_expr: val.as_binding_expr(),
            });
        }
        for (key, scalar) in [
            ("width", &w_scalar),
            ("height", &h_scalar),
            ("below", &below),
            ("above", &above),
            ("at", &at_scalar),
        ] {
            profile_fields.push(FieldRecordEntry {
                json_key: key.to_owned(),
                ownership: scalar.to_ownership(active_loop, key),
                binding_expr: scalar.as_binding_expr(),
            });
        }

        let mut constraint_fields = Vec::new();
        for (c_idx, item) in tracked_constraints.iter().enumerate() {
            item.push_fields(c_idx, active_loop, &mut constraint_fields);
        }

        TrackedExtrudedSketch {
            extruded: built.extrude(below.value, above.value),
            profile_fields,
            constraint_fields,
        }
    }

    pub(super) fn eval_constraint_closure(
        &mut self,
        expr: &syn::Expr,
    ) -> Result<Vec<TrackedConstraint>, DslEvalError> {
        let syn::Expr::Closure(closure) = expr else {
            return Err(self.source.err(
                expr.span(),
                "expected constraint builder closure `|c| { ... }`",
            ));
        };
        if closure.inputs.len() != 1 {
            return Err(self.source.err(
                closure.inputs.span(),
                "constraint closure must accept exactly 1 parameter",
            ));
        }
        let param_name = match &closure.inputs[0] {
            syn::Pat::Ident(pi) => pi.ident.to_string(),
            syn::Pat::Type(pt) => match pt.pat.as_ref() {
                syn::Pat::Ident(pi) => pi.ident.to_string(),
                other => {
                    return Err(self
                        .source
                        .err(other.span(), "unsupported closure parameter pattern"));
                }
            },
            other => {
                return Err(self
                    .source
                    .err(other.span(), "unsupported closure parameter pattern"));
            }
        };

        let previous = self.active_constraints.replace(Vec::new());
        self.push_scope();
        self.insert_var(
            param_name,
            VarBinding {
                value: Value::ConstraintBuilderRef,
                mutable: false,
            },
        );
        let eval_res = self.eval_expr(&closure.body);
        self.pop_scope();
        let collected = self.active_constraints.take().unwrap_or_default();
        self.active_constraints = previous;
        eval_res?;
        Ok(collected)
    }

    pub(super) fn eval_constraint_builder_method(
        &mut self,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let constraint = match method {
            "fixed" => {
                check_arity(method, args, 3, span, self.source)?;
                let vertex = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let x = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let y = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                TrackedConstraint::Fixed { vertex, x, y }
            }
            "horizontal" => {
                check_arity(method, args, 1, span, self.source)?;
                let segment = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                TrackedConstraint::Horizontal { segment }
            }
            "vertical" => {
                check_arity(method, args, 1, span, self.source)?;
                let segment = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                TrackedConstraint::Vertical { segment }
            }
            "distance" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let value = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                TrackedConstraint::Distance { a, b, value }
            }
            "parallel" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Parallel { a, b }
            }
            "perpendicular" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Perpendicular { a, b }
            }
            "equal" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Equal { a, b }
            }
            "concentric" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_arc_target(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Concentric { a, b }
            }
            "concentric_arc" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b_arc = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Concentric {
                    a,
                    b: TrackedArcTarget::SketchArc(b_arc),
                }
            }
            "concentric_circle" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let index = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let [x, y] = expect_point2(&args[2], arg_exprs[2].span(), self.source)?;
                TrackedConstraint::Concentric {
                    a,
                    b: TrackedArcTarget::ProjectedCircle { index, x, y },
                }
            }
            "tangent" => {
                check_arity(method, args, 2, span, self.source)?;
                let line = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let arc = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Tangent { line, arc }
            }
            "radius" => {
                check_arity(method, args, 2, span, self.source)?;
                let arc = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let value = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Radius { arc, value }
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `ConstraintBuilder`"),
                ));
            }
        };
        if let Some(list) = &mut self.active_constraints {
            list.push(constraint);
        }
        Ok(Value::ConstraintBuilderRef)
    }

    pub(super) fn apply_set_constraints(
        &self,
        mut tp: TrackedPart,
        id: &str,
        target: &str,
        constraints: Vec<TrackedConstraint>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        self.ensure_feature_id_free(&tp.part, id, span)?;
        let active_loop = self.active_loop();
        let mut fields = Vec::new();
        for (idx, c) in constraints.iter().enumerate() {
            c.push_fields(idx, active_loop, &mut fields);
        }
        let snapshot = constraints;
        tp.part = tp.part.set_constraints(id, target, |builder| {
            for c in &snapshot {
                c.apply_to_builder(builder);
            }
        });
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }
}
