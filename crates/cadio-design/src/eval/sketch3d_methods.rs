//! `eval_rust_dsl` support for [`crate::Sketch3D`], [`crate::Sketch3DRef`], `Axis3D`,
//! `Part::sketch_3d`, `Part::sweep_hollow_tube`, and `WeldmentBuilder::frame_from_sketch_3d`.

use cadio_model::Axis3D;

use super::weldment_methods::expect_closed_profile;
use super::*;
use crate::sketch3d::Sketch3D;

impl EvalCtx<'_> {
    pub(super) fn eval_sketch3d_method(
        &self,
        mut sk: Sketch3D,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "named" => {
                check_arity(method, args, 1, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                sk = sk.named(name);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "point" => {
                check_arity(method, args, 1, span, self.source)?;
                let pt = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                sk = sk.point([pt[0].value, pt[1].value, pt[2].value]);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "points" => {
                check_arity(method, args, 1, span, self.source)?;
                let pts = expect_vec3_list(&args[0], arg_exprs[0].span(), self.source)?;
                sk = sk.points(
                    pts.into_iter()
                        .map(|p| [p[0].value, p[1].value, p[2].value]),
                );
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "line_3d" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.line_3d(a, b);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "line_3d_pts" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.line_3d_pts(
                    [a[0].value, a[1].value, a[2].value],
                    [b[0].value, b[1].value, b[2].value],
                );
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "line_3d_from" => {
                check_arity(method, args, 2, span, self.source)?;
                let sid = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.line_3d_from(sid, [b[0].value, b[1].value, b[2].value]);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "arc_3d" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let m = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let b = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                sk = sk.arc_3d(a, m, b);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "arc_3d_pts" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let m = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let b = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                sk = sk.arc_3d_pts(
                    [a[0].value, a[1].value, a[2].value],
                    [m[0].value, m[1].value, m[2].value],
                    [b[0].value, b[1].value, b[2].value],
                );
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "arc_3d_from" => {
                check_arity(method, args, 3, span, self.source)?;
                let sid = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let m = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let b = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                sk = sk.arc_3d_from(
                    sid,
                    [m[0].value, m[1].value, m[2].value],
                    [b[0].value, b[1].value, b[2].value],
                );
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "spline_3d" | "spline_3d_closed" => {
                check_arity(method, args, 2, span, self.source)?;
                let ids = expect_usize_list(&args[0], arg_exprs[0].span(), self.source)?;
                let deg = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                sk = if method == "spline_3d_closed" {
                    sk.spline_3d_closed(ids, deg)
                } else {
                    sk.spline_3d(ids, deg)
                };
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "spline_3d_pts" => {
                check_arity(method, args, 2, span, self.source)?;
                let pts = expect_vec3_list(&args[0], arg_exprs[0].span(), self.source)?;
                let deg = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.spline_3d_pts(
                    pts.into_iter()
                        .map(|p| [p[0].value, p[1].value, p[2].value]),
                    deg,
                );
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "fixed" => {
                check_arity(method, args, 2, span, self.source)?;
                let pt = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.fixed(pt, [target[0].value, target[1].value, target[2].value]);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "coincident" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.coincident(a, b);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "along_axis" => {
                check_arity(method, args, 2, span, self.source)?;
                let line = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let axis = expect_axis3d(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.along_axis(line, axis);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "distance" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let dist = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                sk = sk.distance(a, b, dist.value);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "parallel" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.parallel(a, b);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "perpendicular" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.perpendicular(a, b);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "tangent" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let at = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                sk = sk.tangent(a, b, at);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "equal_length" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.equal_length(a, b);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "on_plane" => {
                check_arity(method, args, 2, span, self.source)?;
                let pt = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_plane_ref(&args[1], arg_exprs[1].span(), self.source)?;
                sk = sk.on_plane(pt, plane.to_plane_ref());
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "angle" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let deg = expect_into_deg(&args[2], arg_exprs[2].span(), self.source)?;
                sk = sk.angle(a, b, deg.value);
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            "clone" => {
                check_arity(method, args, 0, span, self.source)?;
                Ok(Value::Sketch3D(Box::new(sk)))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `Sketch3D`"),
            )),
        }
    }

    pub(super) fn eval_part_sketch3d(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("sketch_3d", args, 2, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let Value::Sketch3D(sk) = &args[1] else {
            return Err(self.source.err(
                arg_exprs[1].span(),
                "`.sketch_3d(...)` expects a `Sketch3D`",
            ));
        };
        let before = tp.part.features().len();
        tp.part = tp
            .part
            .try_sketch_3d(&id, (**sk).clone())
            .map_err(|err| self.source.err(span, err.to_string()))?;
        let added = tp.part.features().len() - before;
        for _ in 0..added {
            tp.feature_metas.push(FeatureMeta {
                line,
                fields: Vec::new(),
            });
        }
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_part_sweep_hollow_tube(
        &self,
        tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("sweep_hollow_tube", args, 4, span, self.source)?;
        let outer = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
        let inner = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
        let synth_args = vec![
            args[0].clone(),
            Value::AnnulusProfile { outer, inner },
            args[3].clone(),
        ];
        let mut synth_exprs = syn::punctuated::Punctuated::new();
        synth_exprs.push(arg_exprs[0].clone());
        synth_exprs.push(arg_exprs[1].clone());
        synth_exprs.push(arg_exprs[3].clone());
        self.eval_sweep(tp, "sweep", &synth_args, &synth_exprs, line, span)
    }

    pub(super) fn eval_weldment_frame_from_sketch3d(
        &mut self,
        builder_idx: usize,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("frame_from_sketch_3d", args, 3, span, self.source)?;
        let prefix = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let active_loop = self.active_loop();
        let mut fields = Vec::new();
        let profile = expect_closed_profile(
            &args[1],
            arg_exprs[1].span(),
            self.source,
            active_loop,
            &mut fields,
        )?;
        let Value::Sketch3D(sk) = &args[2] else {
            return Err(self.source.err(
                arg_exprs[2].span(),
                "`.frame_from_sketch_3d(...)` expects a `Sketch3D`",
            ));
        };
        let at = Some(SourceLocation::new("src/lib.rs", line as u32));
        let active = self.active_weldment_builders[builder_idx]
            .as_mut()
            .ok_or_else(|| self.source.err(span, "missing active `WeldmentBuilder`"))?;
        let refs = active
            .builder
            .frame_from_sketch_3d_internal(&prefix, &profile, sk, at)
            .map_err(|err| self.source.err(span, err.to_string()))?;
        let mut out = Vec::with_capacity(refs.len());
        for mref in refs {
            let qualified = format!("{}/{}", active.name, mref.id());
            active.member_metas.insert(
                qualified,
                FeatureMeta {
                    line,
                    fields: Vec::new(),
                },
            );
            out.push(Value::MemberRef(mref.id().to_owned()));
        }
        Ok(Value::Array(out))
    }
}

pub(super) fn expect_axis3d(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Axis3D, DslEvalError> {
    match val {
        Value::Axis3D(axis) => Ok(*axis),
        Value::Axis(crate::anchor::Axis::X) => Ok(Axis3D::X),
        Value::Axis(crate::anchor::Axis::Y) => Ok(Axis3D::Y),
        Value::Axis(crate::anchor::Axis::Z) => Ok(Axis3D::Z),
        Value::Vector3(v) => Ok(Axis3D::direction([v[0].value, v[1].value, v[2].value])),
        Value::Array(_) => {
            let v = expect_vec3(val, span, source)?;
            Ok(Axis3D::direction([v[0].value, v[1].value, v[2].value]))
        }
        other => Err(source.err(
            span,
            format!("expected `Axis3D`, found {}", value_kind_name(other)),
        )),
    }
}
