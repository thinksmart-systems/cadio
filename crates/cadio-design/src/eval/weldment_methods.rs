//! `eval_rust_dsl` support for [`crate::Weldment::build`], [`crate::JointKind`], and
//! [`cadio_model::WeldCallout`].

use cadio_model::{SourceLocation, WeldCallout, WeldKind, WeldStandard};

use super::*;
use crate::outline::{Closed, Profile};
use crate::weldment::{Weldment, WeldmentBuilder};

pub(super) struct ActiveWeldmentBuilder {
    pub(super) name: String,
    pub(super) builder: WeldmentBuilder,
    pub(super) member_metas: BTreeMap<String, FeatureMeta>,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedWeldment {
    pub(super) weldment: Weldment,
    pub(super) member_metas: BTreeMap<String, FeatureMeta>,
}

impl EvalCtx<'_> {
    pub(super) fn eval_weldment_build(&mut self, c: &syn::ExprCall) -> Result<Value, DslEvalError> {
        let span = c.span();
        if c.args.len() != 2 {
            return Err(self
                .source
                .err(span, "`Weldment::build(name, |w| ...)` expects 2 arguments"));
        }
        let name_val = self.eval_expr(&c.args[0])?;
        let name = expect_str(&name_val, c.args[0].span(), self.source)?;
        DocumentId::new(&name).map_err(|err| {
            self.source.err(
                c.args[0].span(),
                format!("invalid weldment name `{name}`: {err}"),
            )
        })?;
        let syn::Expr::Closure(closure) = &c.args[1] else {
            return Err(self.source.err(
                c.args[1].span(),
                "`Weldment::build` second argument must be a closure `|w| { ... }`",
            ));
        };
        if closure.inputs.len() != 1 {
            return Err(self.source.err(
                closure.inputs.span(),
                "`Weldment::build` closure must take 1 builder parameter",
            ));
        }
        let param_name = match &closure.inputs[0] {
            syn::Pat::Ident(pi) => pi.ident.to_string(),
            syn::Pat::Type(pt) => match pt.pat.as_ref() {
                syn::Pat::Ident(pi) => pi.ident.to_string(),
                other => {
                    return Err(self.source.err(
                        other.span(),
                        "weldment builder parameter must be a simple identifier",
                    ));
                }
            },
            other => {
                return Err(self.source.err(
                    other.span(),
                    "weldment builder parameter must be a simple identifier",
                ));
            }
        };

        let builder_idx = self.active_weldment_builders.len();
        self.active_weldment_builders
            .push(Some(ActiveWeldmentBuilder {
                name: name.clone(),
                builder: WeldmentBuilder::new(name),
                member_metas: BTreeMap::new(),
            }));
        self.push_scope();
        self.insert_var(
            param_name,
            VarBinding {
                value: Value::WeldmentBuilderRef(builder_idx),
                mutable: true,
            },
        );
        let saved_return = self.pending_return.take();
        let body_res = self.eval_expr(&closure.body);
        let _closure_return = self.pending_return.take();
        self.pending_return = saved_return;
        self.pop_scope();
        let active = self.active_weldment_builders.pop().flatten();
        body_res?;
        let active = active.ok_or_else(|| {
            self.source
                .err(span, "internal error: missing active `WeldmentBuilder`")
        })?;
        Ok(Value::Weldment(TrackedWeldment {
            weldment: active.builder.finish(),
            member_metas: active.member_metas,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn eval_weldment_builder_method(
        &mut self,
        builder_idx: usize,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let at = Some(SourceLocation::new("src/lib.rs", line as u32));
        match method {
            "member" | "member_rolled" => {
                let expected = if method == "member" { 4 } else { 5 };
                check_arity(method, args, expected, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let active_loop = self.active_loop();
                let mut fields = Vec::new();
                let profile = expect_closed_profile(
                    &args[1],
                    arg_exprs[1].span(),
                    self.source,
                    active_loop,
                    &mut fields,
                )?;
                let start_tracked = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let end_tracked = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                push_vec3_fields("start", &start_tracked, active_loop, &mut fields);
                push_vec3_fields("end", &end_tracked, active_loop, &mut fields);
                let roll_deg = if method == "member_rolled" {
                    let roll = expect_into_deg(&args[4], arg_exprs[4].span(), self.source)?;
                    push_scalar_field("roll_deg", &roll, active_loop, &mut fields);
                    roll.value
                } else {
                    0.0
                };
                let start = [
                    start_tracked[0].value,
                    start_tracked[1].value,
                    start_tracked[2].value,
                ];
                let end = [
                    end_tracked[0].value,
                    end_tracked[1].value,
                    end_tracked[2].value,
                ];
                let active = self.take_weldment_builder(builder_idx, span)?;
                let member_ref = active
                    .builder
                    .member_internal(id, &profile, start, end, roll_deg, at);
                let qualified_id = format!("{}/{}", active.name, member_ref.id());
                active
                    .member_metas
                    .insert(qualified_id, FeatureMeta { line, fields });
                Ok(Value::MemberRef(member_ref.id().to_owned()))
            }
            "trim" => {
                check_arity(method, args, 3, span, self.source)?;
                let member = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let kind = match &args[2] {
                    Value::JointKind(k) => *k,
                    other => {
                        return Err(self.source.err(
                            arg_exprs[2].span(),
                            format!(
                                "expected `JointKind` (`Miter`, `Butt`, or `Cope`), found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let active = self.take_weldment_builder(builder_idx, span)?;
                active.builder.trim_internal(member, target, kind, at);
                Ok(Value::WeldmentBuilderRef(builder_idx))
            }
            "gusset" => {
                check_arity(method, args, 7, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let corner = expect_point3_array(&args[1], arg_exprs[1].span(), self.source)?;
                let dir_a = expect_point3_array(&args[2], arg_exprs[2].span(), self.source)?;
                let dir_b = expect_point3_array(&args[3], arg_exprs[3].span(), self.source)?;
                let leg_a = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?.value;
                let leg_b = expect_into_mm(&args[5], arg_exprs[5].span(), self.source)?.value;
                let thickness = expect_into_mm(&args[6], arg_exprs[6].span(), self.source)?.value;
                let active = self.take_weldment_builder(builder_idx, span)?;
                let mref = active
                    .builder
                    .gusset_internal(id, corner, dir_a, dir_b, leg_a, leg_b, thickness, at);
                Ok(Value::MemberRef(mref.id().to_owned()))
            }
            "end_cap" | "base_plate" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let center = expect_point3_array(&args[1], arg_exprs[1].span(), self.source)?;
                let normal = expect_point3_array(&args[2], arg_exprs[2].span(), self.source)?;
                let width = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?.value;
                let height = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?.value;
                let thickness = expect_into_mm(&args[5], arg_exprs[5].span(), self.source)?.value;
                let prefix = if method == "end_cap" {
                    "END_CAP"
                } else {
                    "PLATE"
                };
                let active = self.take_weldment_builder(builder_idx, span)?;
                let mref = active
                    .builder
                    .rect_plate_internal(id, prefix, center, normal, width, height, thickness, at);
                Ok(Value::MemberRef(mref.id().to_owned()))
            }
            "weld_callout" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::WeldCallout(callout) = &args[0] else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        format!(
                            "expected `WeldCallout`, found {}",
                            value_kind_name(&args[0])
                        ),
                    ));
                };
                callout
                    .validate()
                    .map_err(|err| self.source.err(arg_exprs[0].span(), err))?;
                let active = self.take_weldment_builder(builder_idx, span)?;
                active.builder.weld_callout_internal(callout.clone(), at);
                Ok(Value::WeldmentBuilderRef(builder_idx))
            }
            "material" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Material(mat_name) = &args[0] else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        format!("expected `Material`, found {}", value_kind_name(&args[0])),
                    ));
                };
                let mat_name = mat_name.clone();
                let active = self.take_weldment_builder(builder_idx, span)?;
                active.builder.set_default_material_name(mat_name);
                Ok(Value::WeldmentBuilderRef(builder_idx))
            }
            "set_material" => {
                check_arity(method, args, 2, span, self.source)?;
                let member = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Material(mat_name) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        format!("expected `Material`, found {}", value_kind_name(&args[1])),
                    ));
                };
                let mat_name = mat_name.clone();
                let active = self.take_weldment_builder(builder_idx, span)?;
                active.builder.set_entity_material_name(&member, mat_name);
                Ok(Value::WeldmentBuilderRef(builder_idx))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `WeldmentBuilder`"),
            )),
        }
    }

    fn take_weldment_builder(
        &mut self,
        builder_idx: usize,
        span: Span,
    ) -> Result<&mut ActiveWeldmentBuilder, DslEvalError> {
        self.active_weldment_builders
            .get_mut(builder_idx)
            .and_then(Option::as_mut)
            .ok_or_else(|| {
                self.source.err(
                    span,
                    "`WeldmentBuilder` used outside `Weldment::build(...)`",
                )
            })
    }

    pub(super) fn eval_weld_callout_struct(
        &self,
        field_vals: BTreeMap<String, (Value, Span)>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let standard = match field_vals.get("standard") {
            Some((Value::WeldStandard(s), _)) => *s,
            Some((other, fspan)) => {
                return Err(self.source.err(
                    *fspan,
                    format!(
                        "`WeldCallout.standard` expected `WeldStandard`, found {}",
                        value_kind_name(other)
                    ),
                ));
            }
            None => WeldStandard::AwsA24,
        };
        let kind = match field_vals.get("kind") {
            Some((Value::WeldKind(k), _)) => *k,
            Some((other, fspan)) => {
                return Err(self.source.err(
                    *fspan,
                    format!(
                        "`WeldCallout.kind` expected `WeldKind`, found {}",
                        value_kind_name(other)
                    ),
                ));
            }
            None => WeldKind::Fillet,
        };
        let (size_v, size_span) = field_vals
            .get("size_mm")
            .ok_or_else(|| self.source.err(span, "`WeldCallout` missing `size_mm`"))?;
        let size_mm = expect_into_mm(size_v, *size_span, self.source)?.value;
        let pitch_mm = match field_vals.get("pitch_mm") {
            Some((Value::Option(None), _)) | None => None,
            Some((Value::Option(Some(inner)), fspan)) => {
                Some(expect_into_mm(inner, *fspan, self.source)?.value)
            }
            Some((v, fspan)) => Some(expect_into_mm(v, *fspan, self.source)?.value),
        };
        let length_mm = match field_vals.get("length_mm") {
            Some((Value::Option(None), _)) | None => None,
            Some((Value::Option(Some(inner)), fspan)) => {
                Some(expect_into_mm(inner, *fspan, self.source)?.value)
            }
            Some((v, fspan)) => Some(expect_into_mm(v, *fspan, self.source)?.value),
        };
        let all_around = match field_vals.get("all_around") {
            Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
            None => false,
        };
        let field_weld = match field_vals.get("field_weld") {
            Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
            None => false,
        };
        let target_bodies = match field_vals.get("target_bodies") {
            Some((v, fspan)) => expect_str_list(v, *fspan, self.source)?,
            None => Vec::new(),
        };
        let anchor_edge = match field_vals.get("anchor_edge") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        let callout = WeldCallout {
            standard,
            kind,
            size_mm,
            pitch_mm,
            length_mm,
            all_around,
            field_weld,
            target_bodies,
            anchor_edge,
        };
        Ok(Value::WeldCallout(callout))
    }
}

fn expect_closed_profile(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
    active_loop: Option<usize>,
    fields: &mut Vec<FieldRecordEntry>,
) -> Result<Profile<Closed>, DslEvalError> {
    match val {
        Value::OutlineProfile(op) => {
            for (raw_key, scalar) in &op.fields {
                let json_key = raw_key
                    .strip_prefix("source.params.")
                    .unwrap_or(raw_key.as_str());
                push_scalar_field(json_key, scalar, active_loop, fields);
            }
            Ok(op.profile.clone())
        }
        Value::CircleProfile(r) => {
            push_scalar_field("circle_radius", r, active_loop, fields);
            Ok(Profile::circle(r.value))
        }
        Value::AnnulusProfile { outer, inner } => {
            push_scalar_field("circle_radius", outer, active_loop, fields);
            push_scalar_field("inner_radius", inner, active_loop, fields);
            Ok(Profile::annulus(outer.value, inner.value))
        }
        Value::ImportedProfile(p) => Ok((**p).clone()),
        other => Err(source.err(
            span,
            format!(
                "expected structural `Profile`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_point3_array(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[f64; 3], DslEvalError> {
    let v = expect_vec3(val, span, source)?;
    Ok([v[0].value, v[1].value, v[2].value])
}
