//! Phase 2 DSL evaluator support: `#[param]` attribute, `Part::anchor`, `Assembly::build`,
//! `InstanceRef`, `SubAssemblyRef`, and declarative kinematic joints.

use super::*;
use crate::anchor::Anchor;
use crate::assembly::LeafNames;

#[derive(Clone, Debug)]
pub(super) struct PendingRigidSubAssembly {
    pub(super) name: String,
    pub(super) leaves: Vec<(String, Placement)>,
    pub(super) line: usize,
}

#[derive(Clone, Debug)]
pub(super) struct ActiveAssemblyBuilder {
    pub(super) ta: TrackedAssembly,
    pub(super) leaf_names: LeafNames,
    pub(super) rigid_sub_assemblies: Vec<PendingRigidSubAssembly>,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedAnchor {
    pub(super) anchor: Anchor,
    pub(super) origin: [TrackedScalar; 3],
    pub(super) normal: [TrackedScalar; 3],
    pub(super) ref_axis: [TrackedScalar; 3],
}

impl TrackedAnchor {
    fn from_anchor(anchor: Anchor, line: usize, active_loop: Option<usize>) -> Self {
        let mk = |arr: [f64; 3], label: &str| {
            [
                TrackedScalar::implicit(arr[0], label, line, active_loop),
                TrackedScalar::implicit(arr[1], label, line, active_loop),
                TrackedScalar::implicit(arr[2], label, line, active_loop),
            ]
        };
        let origin = mk(anchor.origin, "anchor.origin");
        let normal = mk(anchor.normal, "anchor.normal");
        let ref_axis = mk(anchor.ref_axis, "anchor.ref_axis");
        Self {
            anchor,
            origin,
            normal,
            ref_axis,
        }
    }

    fn from_origin_axis(
        anchor: Anchor,
        origin: [TrackedScalar; 3],
        axis: [TrackedScalar; 3],
        line: usize,
        active_loop: Option<usize>,
    ) -> Self {
        let axis_refs_param = axis.iter().any(|s| s.refs_param);
        let normal = if axis_refs_param
            && let (Some(e0), Some(e1), Some(e2)) = (
                axis[0].model_expr.as_deref(),
                axis[1].model_expr.as_deref(),
                axis[2].model_expr.as_deref(),
            ) {
            let norm_denom = format!("sqrt(({e0}) * ({e0}) + ({e1}) * ({e1}) + ({e2}) * ({e2}))");
            std::array::from_fn(|i| {
                let ei = [e0, e1, e2][i];
                TrackedScalar {
                    value: anchor.normal[i],
                    origin: axis[i].origin.clone(),
                    model_expr: Some(format!("(({ei}) / ({norm_denom}))")),
                    refs_param: true,
                }
            })
        } else {
            std::array::from_fn(|i| {
                TrackedScalar::implicit(anchor.normal[i], "anchor.normal", line, active_loop)
            })
        };

        let ref_axis = if axis_refs_param
            && let (Some(nx), Some(ny), Some(nz)) = (
                normal[0].model_expr.as_deref(),
                normal[1].model_expr.as_deref(),
                normal[2].model_expr.as_deref(),
            ) {
            // Match `orthonormal_ref_axis(normal)` dynamically for every unit normal on S^2:
            // `w = 0` when `|nx| < 0.9` (candidate [1, 0, 0]), `w = 1` when `|nx| >= 0.9`
            // (candidate [0, 1, 0]), guaranteeing `||proj|| >= sqrt(1 - 0.81) > 0.43` everywhere.
            let w = format!("min(1, floor(abs({nx}) / 0.9))");
            let cx = format!("(1 - ({w}))");
            let cy = format!("({w})");
            let dot = format!("({cx} * ({nx}) + {cy} * ({ny}))");
            let proj = [
                format!("({cx} - {dot} * ({nx}))"),
                format!("({cy} - {dot} * ({ny}))"),
                format!("(-({dot} * ({nz})))"),
            ];
            let proj_denom = format!(
                "sqrt({0} * {0} + {1} * {1} + {2} * {2})",
                proj[0], proj[1], proj[2]
            );
            std::array::from_fn(|i| TrackedScalar {
                value: anchor.ref_axis[i],
                origin: normal[i].origin.clone(),
                model_expr: Some(format!("({} / {proj_denom})", proj[i])),
                refs_param: true,
            })
        } else {
            std::array::from_fn(|i| {
                TrackedScalar::implicit(anchor.ref_axis[i], "anchor.ref_axis", line, active_loop)
            })
        };

        Self {
            anchor,
            origin,
            normal,
            ref_axis,
        }
    }

    fn to_topology_anchor(&self, entity: String) -> TrackedTopologyAnchor {
        TrackedTopologyAnchor::from_tracked(
            entity,
            self.origin.clone(),
            self.normal.clone(),
            self.ref_axis.clone(),
            self.anchor.id.clone(),
        )
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedInstanceRef {
    pub(super) builder_idx: usize,
    pub(super) entity_id: String,
    pub(super) definition: String,
    pub(super) anchors: BTreeMap<String, TrackedAnchor>,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedSubAssemblyRef {
    pub(super) builder_idx: usize,
    pub(super) name: String,
    pub(super) anchor_entity: Option<(String, Placement)>,
    pub(super) leaf_ids: Vec<String>,
    pub(super) anchors: BTreeMap<String, TrackedAnchor>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum PendingJointKind {
    Revolute,
    Slider,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedPendingJoint {
    pub(super) builder_idx: usize,
    pub(super) kind: PendingJointKind,
    pub(super) id: String,
    pub(super) parent: Box<TrackedTopologyAnchor>,
    pub(super) child: Box<TrackedTopologyAnchor>,
    pub(super) line: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ParamAttr {
    pub(super) range: Option<(f64, f64)>,
}

/// Inspect `item.attrs` for `#[param]` or `#[param(range = lo..hi)]` / `#[param(range = lo..=hi)]`.
pub(super) fn parse_param_attr(
    item: &syn::ItemConst,
    source: &SourceIndex<'_>,
) -> Result<Option<ParamAttr>, DslEvalError> {
    let mut found = None;
    for attr in &item.attrs {
        if !attr.path().is_ident("param") {
            continue;
        }
        match &attr.meta {
            syn::Meta::Path(_) => {
                found = Some(ParamAttr { range: None });
            }
            syn::Meta::List(list) => {
                let expr: syn::Expr = syn::parse2(list.tokens.clone()).map_err(|err| {
                    source.err(
                        list.span(),
                        format!("invalid `#[param(...)]` attribute: {err}"),
                    )
                })?;
                let syn::Expr::Assign(assign) = expr else {
                    return Err(source.err(
                        list.span(),
                        "expected `#[param(range = lo..hi)]` in `#[param(...)]`",
                    ));
                };
                let syn::Expr::Path(lhs) = assign.left.as_ref() else {
                    return Err(source.err(assign.left.span(), "expected `range = ...`"));
                };
                if !lhs.path.is_ident("range") {
                    return Err(source.err(
                        lhs.span(),
                        format!(
                            "unsupported `#[param(...)]` key `{}`; expected `range`",
                            path_string(&lhs.path)
                        ),
                    ));
                }
                let syn::Expr::Range(range) = assign.right.as_ref() else {
                    return Err(source.err(
                        assign.right.span(),
                        "expected a range expression like `0.0..360.0`",
                    ));
                };
                let lo = parse_const_bound(range.start.as_deref(), range.span(), source)?;
                let hi = parse_const_bound(range.end.as_deref(), range.span(), source)?;
                if !lo.is_finite() || !hi.is_finite() || lo > hi {
                    return Err(source.err(
                        range.span(),
                        format!("invalid `#[param(range = ...)]` bounds: {lo}..{hi}"),
                    ));
                }
                found = Some(ParamAttr {
                    range: Some((lo, hi)),
                });
            }
            syn::Meta::NameValue(nv) => {
                return Err(source.err(
                    nv.span(),
                    "unsupported `#[param = ...]` form; use `#[param]` or `#[param(range = lo..hi)]`",
                ));
            }
        }
    }
    Ok(found)
}

fn parse_const_bound(
    expr: Option<&syn::Expr>,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<f64, DslEvalError> {
    let Some(expr) = expr else {
        return Err(source.err(
            span,
            "`#[param(range = ...)]` requires both lower and upper bounds",
        ));
    };
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(f),
            ..
        }) => f
            .base10_parse::<f64>()
            .map_err(|err| source.err(expr.span(), format!("invalid range bound: {err}"))),
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => i
            .base10_parse::<i64>()
            .map(|v| v as f64)
            .map_err(|err| source.err(expr.span(), format!("invalid range bound: {err}"))),
        syn::Expr::Unary(syn::ExprUnary {
            op: syn::UnOp::Neg(_),
            expr: inner,
            ..
        }) => Ok(-parse_const_bound(
            Some(inner.as_ref()),
            inner.span(),
            source,
        )?),
        _ => Err(source.err(
            expr.span(),
            "`#[param(range = ...)]` bounds must be numeric literals",
        )),
    }
}

pub(super) fn expect_origin_mm(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected `[Length; 3]` or `[f64; 3]` origin, found {}",
                value_kind_name(val)
            ),
        ));
    };
    if items.len() != 3 {
        return Err(source.err(
            span,
            format!("expected 3-element origin array, found {}", items.len()),
        ));
    }
    Ok([
        expect_into_mm(&items[0], span, source)?,
        expect_into_mm(&items[1], span, source)?,
        expect_into_mm(&items[2], span, source)?,
    ])
}

pub(super) fn expect_axis_dir(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
    line: usize,
    active_loop: Option<usize>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    match val {
        Value::Axis(axis) => {
            let v = axis.unit_vector();
            Ok([
                TrackedScalar::implicit(v[0], "axis.x", line, active_loop),
                TrackedScalar::implicit(v[1], "axis.y", line, active_loop),
                TrackedScalar::implicit(v[2], "axis.z", line, active_loop),
            ])
        }
        Value::Array(_) => expect_vec3(val, span, source),
        other => Err(source.err(
            span,
            format!(
                "expected `Axis` or `[f64; 3]`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn tracked_parts_equivalent(a: &TrackedPart, b: &TrackedPart) -> bool {
    if a.part.features() != b.part.features()
        || a.part.anchors() != b.part.anchors()
        || a.part.rules() != b.part.rules()
        || a.feature_metas.len() != b.feature_metas.len()
        || a.explicit_binds.len() != b.explicit_binds.len()
        || a.tracked_anchors.len() != b.tracked_anchors.len()
    {
        return false;
    }
    let metas_match = a
        .feature_metas
        .iter()
        .zip(&b.feature_metas)
        .all(|(ma, mb)| {
            ma.fields.len() == mb.fields.len()
                && ma.fields.iter().zip(&mb.fields).all(|(fa, fb)| {
                    fa.json_key == fb.json_key && fa.binding_expr == fb.binding_expr
                })
        });
    let binds_match = a
        .explicit_binds
        .iter()
        .zip(&b.explicit_binds)
        .all(|(ba, bb)| ba.target == bb.target && ba.expr == bb.expr);
    let anchors_match = a.tracked_anchors.iter().all(|(k, aa)| {
        b.tracked_anchors.get(k).is_some_and(|ab| {
            aa.anchor == ab.anchor
                && aa
                    .origin
                    .iter()
                    .chain(&aa.normal)
                    .chain(&aa.ref_axis)
                    .zip(ab.origin.iter().chain(&ab.normal).chain(&ab.ref_axis))
                    .all(|(sa, sb)| sa.as_binding_expr() == sb.as_binding_expr())
        })
    });
    metas_match && binds_match && anchors_match
}

fn anchor_to_tracked(
    entity: String,
    anchor: &Anchor,
    line: usize,
    active_loop: Option<usize>,
) -> TrackedTopologyAnchor {
    let mk = |arr: [f64; 3], label: &str| {
        [
            TrackedScalar::implicit(arr[0], label, line, active_loop),
            TrackedScalar::implicit(arr[1], label, line, active_loop),
            TrackedScalar::implicit(arr[2], label, line, active_loop),
        ]
    };
    TrackedTopologyAnchor::from_tracked(
        entity,
        mk(anchor.origin, "anchor.origin"),
        mk(anchor.normal, "anchor.normal"),
        mk(anchor.ref_axis, "anchor.ref_axis"),
        anchor.id.clone(),
    )
}

impl EvalCtx<'_> {
    pub(super) fn eval_part_anchor(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("anchor", args, 3, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let origin = expect_origin_mm(&args[1], arg_exprs[1].span(), self.source)?;
        let active_loop = self.active_loop();
        let axis = expect_axis_dir(
            &args[2],
            arg_exprs[2].span(),
            self.source,
            line,
            active_loop,
        )?;
        tp.part = tp
            .part
            .try_anchor(
                id.clone(),
                [origin[0].value, origin[1].value, origin[2].value],
                [axis[0].value, axis[1].value, axis[2].value],
            )
            .map_err(|err| self.source.err(span, err))?;
        if let Some(anchor) = tp.part.anchors().get(&id).cloned() {
            tp.tracked_anchors.insert(
                id,
                TrackedAnchor::from_origin_axis(anchor, origin, axis, line, active_loop),
            );
        }
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_assembly_build(&mut self, c: &syn::ExprCall) -> Result<Value, DslEvalError> {
        let span = c.span();
        if c.args.len() != 2 {
            return Err(self.source.err(
                span,
                "`Assembly::build(name, |asm| ...)` expects 2 arguments",
            ));
        }
        let name_val = self.eval_expr(&c.args[0])?;
        let name = expect_str(&name_val, c.args[0].span(), self.source)?;
        if name.trim().is_empty() || name.contains('/') {
            return Err(self
                .source
                .err(c.args[0].span(), format!("invalid assembly name `{name}`")));
        }
        let syn::Expr::Closure(closure) = &c.args[1] else {
            return Err(self.source.err(
                c.args[1].span(),
                "`Assembly::build` second argument must be a closure `|asm| { ... }`",
            ));
        };
        if closure.inputs.len() != 1 {
            return Err(self.source.err(
                closure.inputs.span(),
                "`Assembly::build` closure must take 1 builder parameter",
            ));
        }
        let param_name = match &closure.inputs[0] {
            syn::Pat::Ident(pi) => pi.ident.to_string(),
            syn::Pat::Type(pt) => match pt.pat.as_ref() {
                syn::Pat::Ident(pi) => pi.ident.to_string(),
                other => {
                    return Err(self.source.err(
                        other.span(),
                        "builder parameter must be a simple identifier",
                    ));
                }
            },
            other => {
                return Err(self.source.err(
                    other.span(),
                    "builder parameter must be a simple identifier",
                ));
            }
        };

        let builder_idx = self.active_assembly_builders.len();
        self.active_assembly_builders.push(ActiveAssemblyBuilder {
            ta: TrackedAssembly {
                assembly: Assembly::new(&name),
                occurrence_metas: Vec::new(),
                fit_metas: Vec::new(),
                mate_metas: Vec::new(),
                tracked_anchors: BTreeMap::new(),
            },
            leaf_names: LeafNames::default(),
            rigid_sub_assemblies: Vec::new(),
        });
        self.push_scope();
        self.insert_var(
            param_name,
            VarBinding {
                value: Value::AssemblyBuilderRef(builder_idx),
                mutable: true,
            },
        );
        let saved_return = self.pending_return.take();
        let body_res = self.eval_expr(&closure.body);
        let _closure_return = self.pending_return.take();
        self.pending_return = saved_return;
        self.pop_scope();
        let finalize_res = if body_res.is_ok() {
            self.finalize_active_rigid_sub_assemblies(builder_idx, span)
        } else {
            Ok(())
        };
        let ab = self.active_assembly_builders.pop();
        body_res?;
        finalize_res?;
        let ab = ab.ok_or_else(|| {
            self.source
                .err(span, "internal error: missing active `AssemblyBuilder`")
        })?;
        Ok(Value::Assembly(ab.ta))
    }

    fn resolve_part_def(
        &mut self,
        val: &Value,
        span: Span,
    ) -> Result<(String, BTreeMap<String, TrackedAnchor>), DslEvalError> {
        let line = self.source.line_col(span).0;
        let collect = |tp: &TrackedPart| -> BTreeMap<String, TrackedAnchor> {
            let mut out = tp.tracked_anchors.clone();
            for (k, anchor) in tp.part.anchors() {
                out.entry(k.clone())
                    .or_insert_with(|| TrackedAnchor::from_anchor(anchor.clone(), line, None));
            }
            out
        };
        match val {
            Value::PartRef(name) | Value::Str(name) => {
                let anchors = self
                    .parts
                    .iter()
                    .find(|tp| tp.part.name() == name)
                    .map(collect)
                    .unwrap_or_default();
                Ok((name.clone(), anchors))
            }
            Value::Part(tp) => {
                let name = tp.part.name().to_owned();
                let anchors = collect(tp);
                if let Some(existing) = self.parts.iter().find(|p| p.part.name() == name) {
                    if !tracked_parts_equivalent(existing, tp) {
                        return Err(self.source.err(
                            span,
                            format!(
                                "conflicting inline part definition `{name}` with different geometry or parameter bindings"
                            ),
                        ));
                    }
                } else {
                    self.parts.push(tp.clone());
                }
                Ok((name, anchors))
            }
            other => Err(self.source.err(
                span,
                format!(
                    "expected a part function, `Part`, or part name `&str`, found {}",
                    value_kind_name(other)
                ),
            )),
        }
    }

    pub(super) fn eval_assembly_builder_method(
        &mut self,
        builder_idx: usize,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        match method {
            "add" => {
                check_arity(method, args, 1, span, self.source)?;
                let (def, anchors) = self.resolve_part_def(&args[0], arg_exprs[0].span())?;
                let p = TrackedPlacement::origin_at(line, active_loop);
                let ab = self
                    .active_assembly_builders
                    .get_mut(builder_idx)
                    .ok_or_else(|| {
                        self.source.err(
                            span,
                            "`AssemblyBuilder` used outside `Assembly::build(...)`",
                        )
                    })?;
                let entity_id = ab.leaf_names.next_id(ab.ta.assembly.name(), &def);
                let current = std::mem::replace(&mut ab.ta.assembly, Assembly::new(""));
                ab.ta.assembly = current
                    .place(&def, p.placement, 1)
                    .map_err(|err| self.source.err(span, err))?;
                ab.ta.occurrence_metas.push(FeatureMeta {
                    line,
                    fields: p.fields(active_loop),
                });
                Ok(Value::InstanceRef(TrackedInstanceRef {
                    builder_idx,
                    entity_id,
                    definition: def,
                    anchors,
                }))
            }
            "place" => {
                if args.len() != 2 && args.len() != 3 {
                    return Err(self
                        .source
                        .err(span, "`.place(...)` expects 2 or 3 arguments"));
                }
                let (def, anchors) = self.resolve_part_def(&args[0], arg_exprs[0].span())?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self
                        .source
                        .err(arg_exprs[1].span(), "`.place(...)` expects a `Placement`"));
                };
                let quantity = if args.len() == 3 {
                    expect_u32(&args[2], arg_exprs[2].span(), self.source)?
                } else {
                    1
                };
                let ab = self
                    .active_assembly_builders
                    .get_mut(builder_idx)
                    .ok_or_else(|| {
                        self.source.err(
                            span,
                            "`AssemblyBuilder` used outside `Assembly::build(...)`",
                        )
                    })?;
                let entity_id = ab.leaf_names.next_id(ab.ta.assembly.name(), &def);
                let current = std::mem::replace(&mut ab.ta.assembly, Assembly::new(""));
                ab.ta.assembly = current
                    .place(&def, p.placement, quantity)
                    .map_err(|err| self.source.err(span, err))?;
                ab.ta.occurrence_metas.push(FeatureMeta {
                    line,
                    fields: p.fields(active_loop),
                });
                Ok(Value::InstanceRef(TrackedInstanceRef {
                    builder_idx,
                    entity_id,
                    definition: def,
                    anchors,
                }))
            }
            "place_assembly" => {
                let (mount_name, sub_val, sub_span, place_val, place_span) = if args.len() == 3 {
                    let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                    (
                        name,
                        &args[1],
                        arg_exprs[1].span(),
                        &args[2],
                        arg_exprs[2].span(),
                    )
                } else if args.len() == 2 {
                    let name = match &args[0] {
                        Value::Assembly(sub) => sub.assembly.name().to_owned(),
                        _ => String::new(),
                    };
                    (
                        name,
                        &args[0],
                        arg_exprs[0].span(),
                        &args[1],
                        arg_exprs[1].span(),
                    )
                } else {
                    return Err(self.source.err(
                        span,
                        "`.place_assembly(...)` expects `(name, sub_assembly, placement)`",
                    ));
                };
                let Value::Assembly(sub) = sub_val else {
                    return Err(self.source.err(
                        sub_span,
                        format!(
                            "`.place_assembly(...)` expects an `Assembly`, found {}",
                            value_kind_name(sub_val)
                        ),
                    ));
                };
                let Value::Placement(p) = place_val else {
                    return Err(self
                        .source
                        .err(place_span, "`.place_assembly(...)` expects a `Placement`"));
                };
                let ab = self
                    .active_assembly_builders
                    .get_mut(builder_idx)
                    .ok_or_else(|| {
                        self.source.err(
                            span,
                            "`AssemblyBuilder` used outside `Assembly::build(...)`",
                        )
                    })?;
                let mut leaf_ids = Vec::with_capacity(sub.assembly.occurrences().len());
                let mut leaves = Vec::with_capacity(sub.assembly.occurrences().len());
                let mut anchor_entity = None;
                for (idx, occ) in sub.assembly.occurrences().iter().enumerate() {
                    let id = ab
                        .leaf_names
                        .next_id(ab.ta.assembly.name(), &occ.definition);
                    if idx == 0 {
                        anchor_entity = Some((id.clone(), occ.placement));
                    }
                    leaves.push((id.clone(), occ.placement));
                    leaf_ids.push(id);
                }
                let before = ab.ta.assembly.occurrences().len();
                let current = std::mem::replace(&mut ab.ta.assembly, Assembly::new(""));
                let (product, sources) = current
                    .mount(&sub.assembly, p.placement)
                    .map_err(|err| self.source.err(span, err))?;
                ab.ta.assembly = product;
                ab.ta.fit_metas.extend(
                    sources
                        .into_iter()
                        .map(|index| sub.fit_metas[index].clone()),
                );
                ab.ta.mate_metas.extend_from_slice(&sub.mate_metas);
                for occ in &ab.ta.assembly.occurrences()[before..] {
                    ab.ta.occurrence_metas.push(locked_placement_meta(
                        occ.placement,
                        line,
                        "composed by place_assembly",
                    ));
                }
                if leaves.len() > 1 {
                    ab.rigid_sub_assemblies.push(PendingRigidSubAssembly {
                        name: mount_name.clone(),
                        leaves,
                        line,
                    });
                }
                let mut sub_anchors = sub.tracked_anchors.clone();
                for (k, anchor) in sub.assembly.anchors() {
                    sub_anchors
                        .entry(k.clone())
                        .or_insert_with(|| TrackedAnchor::from_anchor(anchor.clone(), line, None));
                }
                Ok(Value::SubAssemblyRef(TrackedSubAssemblyRef {
                    builder_idx,
                    name: mount_name,
                    anchor_entity,
                    leaf_ids,
                    anchors: sub_anchors,
                }))
            }
            "anchor" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let origin = expect_origin_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let axis = expect_axis_dir(
                    &args[2],
                    arg_exprs[2].span(),
                    self.source,
                    line,
                    active_loop,
                )?;
                let anchor = Anchor::new(
                    id.clone(),
                    [origin[0].value, origin[1].value, origin[2].value],
                    [axis[0].value, axis[1].value, axis[2].value],
                )
                .map_err(|err| self.source.err(span, err))?;
                let tracked = TrackedAnchor::from_origin_axis(
                    anchor.clone(),
                    origin,
                    axis,
                    line,
                    active_loop,
                );
                let ab = self
                    .active_assembly_builders
                    .get_mut(builder_idx)
                    .ok_or_else(|| {
                        self.source.err(
                            span,
                            "`AssemblyBuilder` used outside `Assembly::build(...)`",
                        )
                    })?;
                ab.ta.assembly.insert_anchor(anchor);
                ab.ta.tracked_anchors.insert(id, tracked);
                Ok(Value::AssemblyBuilderRef(builder_idx))
            }
            "pattern_circular" | "pattern_circular_full" => {
                let (def, anchors, p, axis_origin, axis_dir, count, angle_degrees, quantity_each) =
                    if args.len() == 4 {
                        let (def, anchors) =
                            self.resolve_part_def(&args[0], arg_exprs[0].span())?;
                        let Value::Placement(p) = &args[1] else {
                            return Err(self.source.err(
                                arg_exprs[1].span(),
                                "`.pattern_circular(...)` expects a `Placement`",
                            ));
                        };
                        let axis_dir = expect_axis_dir(
                            &args[2],
                            arg_exprs[2].span(),
                            self.source,
                            line,
                            active_loop,
                        )?;
                        let count = expect_u32(&args[3], arg_exprs[3].span(), self.source)?;
                        let axis_origin = [
                            TrackedScalar::implicit(0.0, "axis_origin.x", line, active_loop),
                            TrackedScalar::implicit(0.0, "axis_origin.y", line, active_loop),
                            TrackedScalar::implicit(0.0, "axis_origin.z", line, active_loop),
                        ];
                        let angle_degrees =
                            TrackedScalar::implicit(360.0, "full_circle", line, active_loop);
                        (
                            def,
                            anchors,
                            p,
                            axis_origin,
                            axis_dir,
                            count,
                            angle_degrees,
                            1u32,
                        )
                    } else if args.len() == 7 {
                        let (def, anchors) =
                            self.resolve_part_def(&args[0], arg_exprs[0].span())?;
                        let Value::Placement(p) = &args[1] else {
                            return Err(self.source.err(
                                arg_exprs[1].span(),
                                "`.pattern_circular(...)` expects a `Placement`",
                            ));
                        };
                        let axis_origin =
                            expect_origin_mm(&args[2], arg_exprs[2].span(), self.source)?;
                        let axis_dir = expect_axis_dir(
                            &args[3],
                            arg_exprs[3].span(),
                            self.source,
                            line,
                            active_loop,
                        )?;
                        let count = expect_u32(&args[4], arg_exprs[4].span(), self.source)?;
                        let angle_degrees =
                            expect_into_deg(&args[5], arg_exprs[5].span(), self.source)?;
                        let quantity_each = expect_u32(&args[6], arg_exprs[6].span(), self.source)?;
                        (
                            def,
                            anchors,
                            p,
                            axis_origin,
                            axis_dir,
                            count,
                            angle_degrees,
                            quantity_each,
                        )
                    } else {
                        return Err(self.source.err(
                            span,
                            "`.pattern_circular(...)` expects 4 arguments `(part, placement, axis, count)` or 7 arguments",
                        ));
                    };
                let ab = self
                    .active_assembly_builders
                    .get_mut(builder_idx)
                    .ok_or_else(|| {
                        self.source.err(
                            span,
                            "`AssemblyBuilder` used outside `Assembly::build(...)`",
                        )
                    })?;
                let ids: Vec<String> = ab
                    .leaf_names
                    .reserve(ab.ta.assembly.name(), &def, count as usize)
                    .collect();
                let before = ab.ta.assembly.occurrences().len();
                let current = std::mem::replace(&mut ab.ta.assembly, Assembly::new(""));
                ab.ta.assembly = current
                    .pattern_circular(
                        &def,
                        p.placement,
                        [
                            axis_origin[0].value,
                            axis_origin[1].value,
                            axis_origin[2].value,
                        ],
                        [axis_dir[0].value, axis_dir[1].value, axis_dir[2].value],
                        count,
                        angle_degrees.value,
                        quantity_each,
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let added = &ab.ta.assembly.occurrences()[before..];
                if added.len() == 1 {
                    ab.ta.occurrence_metas.push(FeatureMeta {
                        line,
                        fields: p.fields(active_loop),
                    });
                } else {
                    let rotations = crate::assembly::circular_rotations(
                        axis_dir.each_ref().map(|v| v.value),
                        count,
                        angle_degrees.value,
                    )
                    .map_err(|e| self.source.err(span, e))?;
                    for (occ, rot) in added.iter().zip(rotations) {
                        let mut meta = locked_placement_meta(
                            occ.placement,
                            line,
                            "expanded from pattern_circular",
                        );
                        placement::bind_circular(&mut meta, p, &axis_origin, rot);
                        ab.ta.occurrence_metas.push(meta);
                    }
                }
                let instances = ids
                    .into_iter()
                    .map(|entity_id| {
                        Value::InstanceRef(TrackedInstanceRef {
                            builder_idx,
                            entity_id,
                            definition: def.clone(),
                            anchors: anchors.clone(),
                        })
                    })
                    .collect();
                Ok(Value::Array(instances))
            }
            "pattern_linear" => {
                check_arity(method, args, 6, span, self.source)?;
                let (def, anchors) = self.resolve_part_def(&args[0], arg_exprs[0].span())?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.pattern_linear(...)` expects a `Placement`",
                    ));
                };
                let dir = expect_axis_dir(
                    &args[2],
                    arg_exprs[2].span(),
                    self.source,
                    line,
                    active_loop,
                )?;
                let count = expect_u32(&args[3], arg_exprs[3].span(), self.source)?;
                let spacing = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let quantity_each = expect_u32(&args[5], arg_exprs[5].span(), self.source)?;
                let ab = self
                    .active_assembly_builders
                    .get_mut(builder_idx)
                    .ok_or_else(|| {
                        self.source.err(
                            span,
                            "`AssemblyBuilder` used outside `Assembly::build(...)`",
                        )
                    })?;
                let ids: Vec<String> = ab
                    .leaf_names
                    .reserve(ab.ta.assembly.name(), &def, count as usize)
                    .collect();
                let before = ab.ta.assembly.occurrences().len();
                let current = std::mem::replace(&mut ab.ta.assembly, Assembly::new(""));
                ab.ta.assembly = current
                    .pattern_linear(
                        &def,
                        p.placement,
                        [dir[0].value, dir[1].value, dir[2].value],
                        count,
                        spacing.value,
                        quantity_each,
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let added = &ab.ta.assembly.occurrences()[before..];
                if added.len() == 1 {
                    ab.ta.occurrence_metas.push(FeatureMeta {
                        line,
                        fields: p.fields(active_loop),
                    });
                } else {
                    let unit = cadio_model::Vector3::new(dir[0].value, dir[1].value, dir[2].value)
                        .normalized()
                        .ok_or_else(|| self.source.err(span, "invalid pattern direction"))?;
                    for (i, occ) in added.iter().enumerate() {
                        let mut meta = locked_placement_meta(
                            occ.placement,
                            line,
                            "expanded from pattern_linear",
                        );
                        placement::bind_linear(
                            &mut meta,
                            p,
                            &spacing,
                            [unit.x, unit.y, unit.z].map(|v| v * i as f64),
                        );
                        ab.ta.occurrence_metas.push(meta);
                    }
                }
                let instances = ids
                    .into_iter()
                    .map(|entity_id| {
                        Value::InstanceRef(TrackedInstanceRef {
                            builder_idx,
                            entity_id,
                            definition: def.clone(),
                            anchors: anchors.clone(),
                        })
                    })
                    .collect();
                Ok(Value::Array(instances))
            }
            "revolute" | "slider" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::TopologyAnchor(parent) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        format!("`.{method}(...)` expects an anchor for `parent`"),
                    ));
                };
                let Value::TopologyAnchor(child) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        format!("`.{method}(...)` expects an anchor for `child`"),
                    ));
                };
                let kind = if method == "revolute" {
                    PendingJointKind::Revolute
                } else {
                    PendingJointKind::Slider
                };
                Ok(Value::PendingJoint(TrackedPendingJoint {
                    builder_idx,
                    kind,
                    id,
                    parent: parent.clone(),
                    child: child.clone(),
                    line,
                }))
            }
            "fastened" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::TopologyAnchor(parent) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.fastened(...)` expects an anchor for `parent`",
                    ));
                };
                let Value::TopologyAnchor(child) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.fastened(...)` expects an anchor for `child`",
                    ));
                };
                let zero = || TrackedScalar::implicit(0.0, "fastened_zero", line, active_loop);
                let kind = TrackedMateKind::Fastened {
                    offset: Box::new([zero(), zero(), zero()]),
                    angles: Box::new([zero(), zero(), zero()]),
                };
                self.push_builder_mate(builder_idx, id, parent, child, kind, line, span)?;
                Ok(Value::AssemblyBuilderRef(builder_idx))
            }
            "mate" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::TopologyAnchor(parent) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.mate(...)` expects an anchor for `parent`",
                    ));
                };
                let Value::TopologyAnchor(child) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.mate(...)` expects an anchor for `child`",
                    ));
                };
                let Value::MateKind(kind) = &args[3] else {
                    return Err(self
                        .source
                        .err(arg_exprs[3].span(), "`.mate(...)` expects a `MateKind`"));
                };
                self.push_builder_mate(builder_idx, id, parent, child, kind.clone(), line, span)?;
                Ok(Value::AssemblyBuilderRef(builder_idx))
            }
            "fit" => {
                check_arity(method, args, 4, span, self.source)?;
                let a = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let declared = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let tolerance = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let declared_val = declared.value;
                let tolerance_val = tolerance.value;
                let fields = self.scalar_fields(
                    &[("declared", declared), ("tolerance", tolerance)],
                    active_loop,
                );
                let ab = self
                    .active_assembly_builders
                    .get_mut(builder_idx)
                    .ok_or_else(|| {
                        self.source.err(
                            span,
                            "`AssemblyBuilder` used outside `Assembly::build(...)`",
                        )
                    })?;
                let current = std::mem::replace(&mut ab.ta.assembly, Assembly::new(""));
                ab.ta.assembly = current
                    .fit(&a, &b, mm(declared_val), mm(tolerance_val))
                    .map_err(|err| self.source.err(span, err))?;
                ab.ta.fit_metas.push(FeatureMeta { line, fields });
                Ok(Value::AssemblyBuilderRef(builder_idx))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `AssemblyBuilder`"),
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_builder_mate(
        &mut self,
        builder_idx: usize,
        id: String,
        parent: &TrackedTopologyAnchor,
        child: &TrackedTopologyAnchor,
        kind: TrackedMateKind,
        line: usize,
        span: Span,
    ) -> Result<(), DslEvalError> {
        let active_loop = self.active_loop();
        let ab = self
            .active_assembly_builders
            .get_mut(builder_idx)
            .ok_or_else(|| {
                self.source.err(
                    span,
                    "`AssemblyBuilder` used outside `Assembly::build(...)`",
                )
            })?;
        ab.ta
            .assembly
            .push_kinematic_mate(
                id,
                parent.anchor.clone(),
                child.anchor.clone(),
                kind.to_mate_kind(),
                SourceLocation::new("src/lib.rs", line as u32),
            )
            .map_err(|err| self.source.err(span, err))?;
        let mut fields = parent.fields("parent", active_loop);
        fields.extend(child.fields("child", active_loop));
        fields.extend(kind.fields(active_loop));
        ab.ta.mate_metas.push(FeatureMeta { line, fields });
        Ok(())
    }

    fn finalize_active_rigid_sub_assemblies(
        &mut self,
        builder_idx: usize,
        span: Span,
    ) -> Result<(), DslEvalError> {
        let (subs, grounded_ids, mut mated_entities, mut mate_ids) = {
            let Some(ab) = self.active_assembly_builders.get_mut(builder_idx) else {
                return Ok(());
            };
            let subs = std::mem::take(&mut ab.rigid_sub_assemblies);
            if subs.is_empty() {
                return Ok(());
            }
            let grounded_ids: BTreeSet<String> =
                ab.ta.assembly.grounded().iter().cloned().collect();
            let mated_entities: BTreeSet<String> = ab
                .ta
                .assembly
                .mates()
                .iter()
                .flat_map(|m| [m.parent.entity.clone(), m.child.entity.clone()])
                .collect();
            let mate_ids: BTreeSet<String> = ab
                .ta
                .assembly
                .mates()
                .iter()
                .map(|m| m.id.clone())
                .collect();
            (subs, grounded_ids, mated_entities, mate_ids)
        };

        let origin_anchor =
            Anchor::with_ref_axis("origin", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        for sub in subs {
            let Some((root_id, root_local)) = sub.leaves.first() else {
                continue;
            };
            if grounded_ids.contains(root_id) || !mated_entities.contains(root_id) {
                continue;
            }
            let root_inv = root_local.inverse();
            let line = sub.line;
            for (idx, (leaf_id, leaf_local)) in sub.leaves.iter().enumerate().skip(1) {
                if grounded_ids.contains(leaf_id) || mated_entities.contains(leaf_id) {
                    continue;
                }
                let rel = Placement::compose(root_inv, *leaf_local);
                let parent_anchor = anchor_to_tracked(
                    root_id.clone(),
                    &origin_anchor.transformed_by(rel),
                    line,
                    None,
                );
                let child_anchor = anchor_to_tracked(leaf_id.clone(), &origin_anchor, line, None);
                let base_id = format!("{}__rigid_{idx}", sub.name);
                let mut mate_id = base_id.clone();
                let mut suffix = 2usize;
                while mate_ids.contains(&mate_id) {
                    mate_id = format!("{base_id}_{suffix}");
                    suffix += 1;
                }
                mate_ids.insert(mate_id.clone());
                let zero = || TrackedScalar::implicit(0.0, "fastened_zero", line, None);
                let kind = TrackedMateKind::Fastened {
                    offset: Box::new([zero(), zero(), zero()]),
                    angles: Box::new([zero(), zero(), zero()]),
                };
                self.push_builder_mate(
                    builder_idx,
                    mate_id,
                    &parent_anchor,
                    &child_anchor,
                    kind,
                    line,
                    span,
                )?;
                mated_entities.insert(leaf_id.clone());
            }
        }
        Ok(())
    }

    pub(super) fn eval_instance_ref_method(
        &mut self,
        inst: TrackedInstanceRef,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "grounded" => {
                check_arity(method, args, 0, span, self.source)?;
                if let Some(ab) = self.active_assembly_builders.get_mut(inst.builder_idx) {
                    ab.ta.assembly.mark_grounded(inst.entity_id.clone());
                }
                Ok(Value::InstanceRef(inst))
            }
            "anchor" => {
                check_arity(method, args, 1, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Some(anchor) = inst.anchors.get(&name) else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        format!(
                            "part `{}` (instance `{}`) has no anchor `{name}`",
                            inst.definition, inst.entity_id
                        ),
                    ));
                };
                Ok(Value::TopologyAnchor(Box::new(
                    anchor.to_topology_anchor(inst.entity_id),
                )))
            }
            "origin" => {
                check_arity(method, args, 0, span, self.source)?;
                let anchor = Anchor::with_ref_axis(
                    "origin",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                );
                Ok(Value::TopologyAnchor(Box::new(anchor_to_tracked(
                    inst.entity_id,
                    &anchor,
                    line,
                    self.active_loop(),
                ))))
            }
            "origin_axis" => {
                check_arity(method, args, 1, span, self.source)?;
                let active_loop = self.active_loop();
                let axis = expect_axis_dir(
                    &args[0],
                    arg_exprs[0].span(),
                    self.source,
                    line,
                    active_loop,
                )?;
                let anchor = Anchor::new(
                    "origin",
                    [0.0, 0.0, 0.0],
                    [axis[0].value, axis[1].value, axis[2].value],
                )
                .map_err(|err| self.source.err(span, err))?;
                let zero = || TrackedScalar::implicit(0.0, "anchor.origin", line, active_loop);
                let tracked = TrackedAnchor::from_origin_axis(
                    anchor,
                    [zero(), zero(), zero()],
                    axis,
                    line,
                    active_loop,
                );
                Ok(Value::TopologyAnchor(Box::new(
                    tracked.to_topology_anchor(inst.entity_id),
                )))
            }
            "id" => {
                check_arity(method, args, 0, span, self.source)?;
                Ok(Value::Str(inst.entity_id))
            }
            "definition" => {
                check_arity(method, args, 0, span, self.source)?;
                Ok(Value::Str(inst.definition))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `InstanceRef`"),
            )),
        }
    }

    pub(super) fn eval_sub_assembly_ref_method(
        &mut self,
        sub: TrackedSubAssemblyRef,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "grounded" => {
                check_arity(method, args, 0, span, self.source)?;
                if let Some(ab) = self.active_assembly_builders.get_mut(sub.builder_idx) {
                    ab.ta.assembly.extend_grounded(sub.leaf_ids.clone());
                }
                Ok(Value::SubAssemblyRef(sub))
            }
            "anchor" => {
                check_arity(method, args, 1, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Some(tracked_anchor) = sub.anchors.get(&name) else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        format!("sub-assembly `{}` has no anchor `{name}`", sub.name),
                    ));
                };
                let Some((entity_id, local_placement)) = &sub.anchor_entity else {
                    return Err(self.source.err(
                        span,
                        format!(
                            "sub-assembly `{}` has no placed occurrences to host anchor `{name}`",
                            sub.name
                        ),
                    ));
                };
                if *local_placement == Placement::origin() {
                    return Ok(Value::TopologyAnchor(Box::new(
                        tracked_anchor.to_topology_anchor(entity_id.clone()),
                    )));
                }
                let local_anchor = tracked_anchor
                    .anchor
                    .inverse_transformed_by(*local_placement);
                Ok(Value::TopologyAnchor(Box::new(anchor_to_tracked(
                    entity_id.clone(),
                    &local_anchor,
                    line,
                    self.active_loop(),
                ))))
            }
            "origin" => {
                check_arity(method, args, 0, span, self.source)?;
                let Some((entity_id, local_placement)) = &sub.anchor_entity else {
                    return Err(self.source.err(
                        span,
                        format!(
                            "sub-assembly `{}` has no placed occurrences to host origin anchor",
                            sub.name
                        ),
                    ));
                };
                let anchor = Anchor::with_ref_axis(
                    "origin",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                );
                let local_anchor = anchor.inverse_transformed_by(*local_placement);
                Ok(Value::TopologyAnchor(Box::new(anchor_to_tracked(
                    entity_id.clone(),
                    &local_anchor,
                    line,
                    self.active_loop(),
                ))))
            }
            "origin_axis" => {
                check_arity(method, args, 1, span, self.source)?;
                let axis = expect_axis_dir(
                    &args[0],
                    arg_exprs[0].span(),
                    self.source,
                    line,
                    self.active_loop(),
                )?;
                let Some((entity_id, local_placement)) = &sub.anchor_entity else {
                    return Err(self.source.err(
                        span,
                        format!(
                            "sub-assembly `{}` has no placed occurrences to host origin anchor",
                            sub.name
                        ),
                    ));
                };
                let anchor = Anchor::new(
                    "origin",
                    [0.0, 0.0, 0.0],
                    [axis[0].value, axis[1].value, axis[2].value],
                )
                .map_err(|err| self.source.err(span, err))?;
                let local_anchor = anchor.inverse_transformed_by(*local_placement);
                Ok(Value::TopologyAnchor(Box::new(anchor_to_tracked(
                    entity_id.clone(),
                    &local_anchor,
                    line,
                    self.active_loop(),
                ))))
            }
            "name" => {
                check_arity(method, args, 0, span, self.source)?;
                Ok(Value::Str(sub.name))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `SubAssemblyRef`"),
            )),
        }
    }

    pub(super) fn eval_pending_joint_method(
        &mut self,
        joint: TrackedPendingJoint,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let kind = match (joint.kind, method) {
            (PendingJointKind::Revolute, "driven") => {
                check_arity(method, args, 1, span, self.source)?;
                let angle = expect_into_deg(&args[0], arg_exprs[0].span(), self.source)?;
                TrackedMateKind::Revolute { angle }
            }
            (PendingJointKind::Revolute, "free") => {
                check_arity(method, args, 0, span, self.source)?;
                TrackedMateKind::FreeRevolute
            }
            (PendingJointKind::Slider, "driven") => {
                check_arity(method, args, 1, span, self.source)?;
                let offset = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                TrackedMateKind::Slider { offset }
            }
            (PendingJointKind::Slider, "free") => {
                check_arity(method, args, 0, span, self.source)?;
                TrackedMateKind::FreeSlider
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on kinematic joint builder"),
                ));
            }
        };
        self.push_builder_mate(
            joint.builder_idx,
            joint.id,
            &joint.parent,
            &joint.child,
            kind,
            joint.line,
            span,
        )?;
        Ok(Value::AssemblyBuilderRef(joint.builder_idx))
    }
}
