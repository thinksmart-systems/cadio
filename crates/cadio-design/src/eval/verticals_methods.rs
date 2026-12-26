//! `eval_rust_dsl` support for Wave 4B Mold & Castings (`Mold`, `ShrinkageSpec`, `MoldBlockSpec`,
//! `MoldSplitBuilder`) and `Sketch3D`-based Piping / Wire Routing (`PipeRoute`, `WireHarness`,
//! `WireSpec`, `RoutingFitting`).

use cadio_model::{MoldBlockSpec, ShrinkageSpec, WireSpec};

use super::*;
use crate::mold::{Mold, MoldSplitBuilder};
use crate::routing::{PipeRoute, RoutingFitting, WireHarness};

/// Tagged value container for all Track 4B Mold and Routing DSL builders, keeping `eval::Value`
/// compact and avoiding bloat in `eval.rs`.
#[derive(Clone, Debug)]
pub(super) enum VerticalValue {
    Shrinkage(ShrinkageSpec),
    MoldBlock(MoldBlockSpec),
    MoldSplit(Box<MoldSplitBuilder>),
    PipeRoute(Box<PipeRoute>),
    WireHarness(Box<WireHarness>),
    RoutingFitting(Box<RoutingFitting>),
    WireSpec(WireSpec),
}

impl VerticalValue {
    pub(super) fn kind_name(&self) -> &'static str {
        match self {
            Self::Shrinkage(_) => "ShrinkageSpec",
            Self::MoldBlock(_) => "MoldBlockSpec",
            Self::MoldSplit(_) => "MoldSplitBuilder",
            Self::PipeRoute(_) => "PipeRoute",
            Self::WireHarness(_) => "WireHarness",
            Self::RoutingFitting(_) => "RoutingFitting",
            Self::WireSpec(_) => "WireSpec",
        }
    }
}

impl EvalCtx<'_> {
    /// Handle static function calls for Mold and Routing builders.
    pub(super) fn try_eval_vertical_call(
        &self,
        fn_name: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let short = fn_name
            .strip_prefix("cadio_design::mold::")
            .or_else(|| fn_name.strip_prefix("cadio_design::routing::"))
            .or_else(|| fn_name.strip_prefix("cadio_design::"))
            .or_else(|| fn_name.strip_prefix("cadio_model::mold::"))
            .or_else(|| fn_name.strip_prefix("cadio_model::routing::"))
            .or_else(|| fn_name.strip_prefix("cadio_model::"))
            .unwrap_or(fn_name);

        let val = match short {
            "ShrinkageSpec::isotropic" | "Mold::isotropic_shrinkage" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let pct = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::Shrinkage(
                    ShrinkageSpec::isotropic(pct),
                )))
            }
            "ShrinkageSpec::anisotropic" | "Mold::anisotropic_shrinkage" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let x = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?.value;
                let y = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?.value;
                let z = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::Shrinkage(
                    ShrinkageSpec::anisotropic(x, y, z),
                )))
            }
            "MoldBlockSpec::padding" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let xy = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                let zp = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                let zm = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::MoldBlock(MoldBlockSpec::padding(
                    xy, zp, zm,
                ))))
            }
            "MoldBlockSpec::bounds" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let min = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let max = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                Value::Vertical(Box::new(VerticalValue::MoldBlock(MoldBlockSpec::bounds(
                    [min[0].value, min[1].value, min[2].value],
                    [max[0].value, max[1].value, max[2].value],
                ))))
            }
            "Mold::split" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let pull = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let min_deg = expect_into_deg(&args[1], arg_exprs[1].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::MoldSplit(Box::new(Mold::split(
                    [pull[0].value, pull[1].value, pull[2].value],
                    min_deg,
                )))))
            }
            "PipeRoute::new" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let od = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                let wall = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                let min_r = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::PipeRoute(Box::new(
                    PipeRoute::new(od, wall, min_r),
                ))))
            }
            "WireHarness::new" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let min_r = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::WireHarness(Box::new(
                    WireHarness::new(min_r),
                ))))
            }
            "WireSpec::new" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let od = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::WireSpec(WireSpec::new(id, od))))
            }
            "RoutingFitting::elbow" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let nom = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                let r = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                let deg = expect_into_deg(&args[2], arg_exprs[2].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::RoutingFitting(Box::new(
                    RoutingFitting::elbow(nom, r, deg),
                ))))
            }
            "RoutingFitting::elbow_wall" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let nom = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                let wall = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                let r = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                let deg = expect_into_deg(&args[3], arg_exprs[3].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::RoutingFitting(Box::new(
                    RoutingFitting::elbow_wall(nom, wall, r, deg),
                ))))
            }
            "RoutingFitting::tee" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let main_sz = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                let br_sz = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                let run_l = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                let br_l = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::RoutingFitting(Box::new(
                    RoutingFitting::tee(main_sz, br_sz, run_l, br_l),
                ))))
            }
            "RoutingFitting::tee_wall" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let main_sz = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                let br_sz = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                let wall = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                let run_l = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?.value;
                let br_l = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::RoutingFitting(Box::new(
                    RoutingFitting::tee_wall(main_sz, br_sz, wall, run_l, br_l),
                ))))
            }
            "RoutingFitting::flange" => {
                check_arity(fn_name, args, 6, span, self.source)?;
                let nom = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                let od = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                let thk = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                let bolts = expect_usize(&args[3], arg_exprs[3].span(), self.source)?;
                let bcd = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?.value;
                let hole = expect_into_mm(&args[5], arg_exprs[5].span(), self.source)?.value;
                Value::Vertical(Box::new(VerticalValue::RoutingFitting(Box::new(
                    RoutingFitting::flange(nom, od, thk, bolts, bcd, hole),
                ))))
            }
            _ => return Ok(None),
        };
        Ok(Some(val))
    }

    /// Handle fluent builder methods on [`VerticalValue`] values.
    pub(super) fn eval_vertical_method(
        &self,
        recv: VerticalValue,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        if method == "clone" {
            check_arity(method, args, 0, span, self.source)?;
            return Ok(Value::Vertical(Box::new(recv)));
        }
        match recv {
            VerticalValue::MoldSplit(mut b) => {
                match method {
                    "block" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let blk = if let Value::Vertical(v) = &args[0]
                            && let VerticalValue::MoldBlock(spec) = v.as_ref()
                        {
                            *spec
                        } else {
                            return Err(self.source.err(
                                arg_exprs[0].span(),
                                format!(
                                    "expected `MoldBlockSpec`, got `{}`",
                                    value_kind_name(&args[0])
                                ),
                            ));
                        };
                        *b = b.block(blk);
                    }
                    "padding" => {
                        check_arity(method, args, 3, span, self.source)?;
                        let xy = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                        let zp = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                        let zm = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                        *b = b.padding(xy, zp, zm);
                    }
                    "bounds" => {
                        check_arity(method, args, 2, span, self.source)?;
                        let min = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                        let max = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                        *b = b.bounds(
                            [min[0].value, min[1].value, min[2].value],
                            [max[0].value, max[1].value, max[2].value],
                        );
                    }
                    "shrinkage" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let spec = expect_shrinkage(&args[0], arg_exprs[0].span(), self.source)?;
                        *b = b.shrinkage(spec);
                    }
                    "shrinkage_origin" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let o = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                        *b = b.shrinkage_origin([o[0].value, o[1].value, o[2].value]);
                    }
                    "parting_plane_z" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let z = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                        *b = b.parting_plane_z(z);
                    }
                    "core_id" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        *b = b.core_id(id);
                    }
                    "cavity_id" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        *b = b.cavity_id(id);
                    }
                    "core_name" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let n = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        *b = b.core_name(n);
                    }
                    "cavity_name" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let n = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        *b = b.cavity_name(n);
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `MoldSplitBuilder`"),
                        ));
                    }
                }
                Ok(Value::Vertical(Box::new(VerticalValue::MoldSplit(b))))
            }
            VerticalValue::PipeRoute(mut r) => {
                match method {
                    "bend_radius" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let rad = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                        *r = r.bend_radius(rad);
                    }
                    "nominal_size" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let nom = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                        *r = r.nominal_size(nom);
                    }
                    "density" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let rho = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?.value;
                        *r = r.density(rho);
                    }
                    "named" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        *r = r.named(name);
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `PipeRoute`"),
                        ));
                    }
                }
                Ok(Value::Vertical(Box::new(VerticalValue::PipeRoute(r))))
            }
            VerticalValue::WireHarness(mut h) => {
                match method {
                    "wire" => {
                        check_arity(method, args, 2, span, self.source)?;
                        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        let od = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                        *h = h.wire(id, od);
                    }
                    "wire_with_allowance" => {
                        check_arity(method, args, 3, span, self.source)?;
                        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        let od = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?.value;
                        let strip =
                            expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?.value;
                        *h = h.wire_with_allowance(id, od, strip);
                    }
                    "wire_spec" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let Value::Vertical(v) = &args[0] else {
                            return Err(self.source.err(
                                arg_exprs[0].span(),
                                "`.wire_spec(...)` expects a `WireSpec`",
                            ));
                        };
                        let VerticalValue::WireSpec(ws) = v.as_ref() else {
                            return Err(self.source.err(
                                arg_exprs[0].span(),
                                "`.wire_spec(...)` expects a `WireSpec`",
                            ));
                        };
                        *h = h.wire_spec(ws.clone());
                    }
                    "jacket" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let thk = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                        *h = h.jacket(thk);
                    }
                    "bend_radius" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let rad = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                        *h = h.bend_radius(rad);
                    }
                    "density" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let rho = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?.value;
                        *h = h.density(rho);
                    }
                    "named" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        *h = h.named(name);
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `WireHarness`"),
                        ));
                    }
                }
                Ok(Value::Vertical(Box::new(VerticalValue::WireHarness(h))))
            }
            VerticalValue::RoutingFitting(mut f) => {
                match method {
                    "on_sketch_3d" => {
                        check_arity(method, args, 2, span, self.source)?;
                        let sk_id = expect_sketch3d_id(&args[0], arg_exprs[0].span(), self.source)?;
                        let pid = expect_opt_usize(&args[1], arg_exprs[1].span(), self.source)?;
                        *f = f.on_sketch_3d(sk_id, pid);
                    }
                    "at" => {
                        check_arity(method, args, 3, span, self.source)?;
                        let origin = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                        let tin = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                        let tout = expect_opt_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                        *f = f.at(
                            [origin[0].value, origin[1].value, origin[2].value],
                            [tin[0].value, tin[1].value, tin[2].value],
                            tout.map(|t| [t[0].value, t[1].value, t[2].value]),
                        );
                    }
                    "origin" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let o = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                        *f = f.origin([o[0].value, o[1].value, o[2].value]);
                    }
                    "tangent_in" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let ti = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                        *f = f.tangent_in([ti[0].value, ti[1].value, ti[2].value]);
                    }
                    "tangent_out" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let to = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                        *f = f.tangent_out([to[0].value, to[1].value, to[2].value]);
                    }
                    "named" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        *f = f.named(name);
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `RoutingFitting`"),
                        ));
                    }
                }
                Ok(Value::Vertical(Box::new(VerticalValue::RoutingFitting(f))))
            }
            VerticalValue::WireSpec(mut ws) => {
                match method {
                    "with_strip_allowance" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let mm = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?.value;
                        ws = ws.with_strip_allowance(mm);
                    }
                    "with_gauge" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let g = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        ws = ws.with_gauge(g);
                    }
                    "with_color" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let c = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                        ws = ws.with_color(c);
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `WireSpec`"),
                        ));
                    }
                }
                Ok(Value::Vertical(Box::new(VerticalValue::WireSpec(ws))))
            }
            other => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `{}`", other.kind_name()),
            )),
        }
    }

    /// Handle Mold and Routing methods chained onto `Part` (`mold_shrinkage`, `mold_shrinkage_at`,
    /// `mold_split`, `pipe_route`, `wire_harness`, `routing_fitting`).
    pub(super) fn try_eval_part_vertical_method(
        &self,
        tp: &mut TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<bool, DslEvalError> {
        match method {
            "mold_shrinkage" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let spec = expect_shrinkage(&args[2], arg_exprs[2].span(), self.source)?;
                let current = std::mem::replace(&mut tp.part, Part::new(""));
                tp.part = current
                    .try_mold_shrinkage(&id, &target, spec, None)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(true)
            }
            "mold_shrinkage_at" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let spec = expect_shrinkage(&args[2], arg_exprs[2].span(), self.source)?;
                let o = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                let current = std::mem::replace(&mut tp.part, Part::new(""));
                tp.part = current
                    .try_mold_shrinkage(
                        &id,
                        &target,
                        spec,
                        Some([o[0].value, o[1].value, o[2].value]),
                    )
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(true)
            }
            "mold_split" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let Value::Vertical(v) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.mold_split(...)` expects a `MoldSplitBuilder` from `Mold::split(...)`",
                    ));
                };
                let VerticalValue::MoldSplit(builder) = v.as_ref() else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.mold_split(...)` expects a `MoldSplitBuilder` from `Mold::split(...)`",
                    ));
                };
                let current = std::mem::replace(&mut tp.part, Part::new(""));
                tp.part = current
                    .try_mold_split(&id, &target, (**builder).clone())
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(true)
            }
            "pipe_route" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let sk_id = expect_sketch3d_id(&args[1], arg_exprs[1].span(), self.source)?;
                let Value::Vertical(v) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.pipe_route(...)` expects a `PipeRoute`",
                    ));
                };
                let VerticalValue::PipeRoute(route) = v.as_ref() else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.pipe_route(...)` expects a `PipeRoute`",
                    ));
                };
                let current = std::mem::replace(&mut tp.part, Part::new(""));
                tp.part = current
                    .try_pipe_route(&id, &sk_id, (**route).clone())
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(true)
            }
            "wire_harness" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let sk_id = expect_sketch3d_id(&args[1], arg_exprs[1].span(), self.source)?;
                let Value::Vertical(v) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.wire_harness(...)` expects a `WireHarness`",
                    ));
                };
                let VerticalValue::WireHarness(harness) = v.as_ref() else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.wire_harness(...)` expects a `WireHarness`",
                    ));
                };
                let current = std::mem::replace(&mut tp.part, Part::new(""));
                tp.part = current
                    .try_wire_harness(&id, &sk_id, (**harness).clone())
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(true)
            }
            "routing_fitting" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Vertical(v) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.routing_fitting(...)` expects a `RoutingFitting`",
                    ));
                };
                let VerticalValue::RoutingFitting(fitting) = v.as_ref() else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.routing_fitting(...)` expects a `RoutingFitting`",
                    ));
                };
                let current = std::mem::replace(&mut tp.part, Part::new(""));
                tp.part = current
                    .try_routing_fitting(&id, (**fitting).clone())
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

fn expect_shrinkage(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<ShrinkageSpec, DslEvalError> {
    if let Value::Vertical(v) = val
        && let VerticalValue::Shrinkage(spec) = v.as_ref()
    {
        return Ok(*spec);
    }
    Err(source.err(
        span,
        format!("expected `ShrinkageSpec`, found {}", value_kind_name(val)),
    ))
}

fn expect_sketch3d_id(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<String, DslEvalError> {
    match val {
        Value::Str(s) => Ok(s.clone()),
        Value::Sketch3DRef(r) => Ok(r.id().to_owned()),
        other => Err(source.err(
            span,
            format!(
                "expected Sketch3D id (`&str` or `Sketch3DRef`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_opt_usize(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Option<usize>, DslEvalError> {
    match val {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => Ok(Some(expect_usize(inner, span, source)?)),
        other => Err(source.err(
            span,
            format!("expected `Option<usize>`, found {}", value_kind_name(other)),
        )),
    }
}
