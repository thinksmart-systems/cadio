//! `eval_rust_dsl` support for Wave 4A Class-A surfacing and Sub-D builders (`SubdCageBuilder`,
//! `NurbsCurveBuilder`, `NurbsSurfaceBuilder`, `MatchReferenceBuilder`, `FairingBoundaryConstraint`,
//! `SurfaceContinuityOrder`, `SurfaceBoundarySide`, and `Part` surfacing methods).

use cadio_model::{FairingBoundaryConstraint, SurfaceBoundarySide, SurfaceContinuityOrder};

use super::*;
use crate::surfacing::{
    MatchReferenceBuilder, NurbsCurveBuilder, NurbsSurfaceBuilder, SubdCageBuilder,
};

/// Single tagged value wrapper kept inside `eval::Value` so `eval.rs` stays lean.
#[derive(Clone, Debug)]
pub(super) enum SurfacingEvalValue {
    SubdCage(SubdCageBuilder),
    NurbsCurve(NurbsCurveBuilder),
    NurbsSurface(NurbsSurfaceBuilder),
    MatchReference(MatchReferenceBuilder),
    BoundaryConstraint(FairingBoundaryConstraint),
    ContinuityOrder(SurfaceContinuityOrder),
    BoundarySide(SurfaceBoundarySide),
}

impl SurfacingEvalValue {
    pub(super) fn kind_name(&self) -> &'static str {
        match self {
            Self::SubdCage(_) => "SubdCageBuilder",
            Self::NurbsCurve(_) => "NurbsCurveBuilder",
            Self::NurbsSurface(_) => "NurbsSurfaceBuilder",
            Self::MatchReference(_) => "MatchReferenceBuilder",
            Self::BoundaryConstraint(_) => "FairingBoundaryConstraint",
            Self::ContinuityOrder(_) => "SurfaceContinuityOrder",
            Self::BoundarySide(_) => "SurfaceBoundarySide",
        }
    }
}

impl EvalCtx<'_> {
    /// Evaluate enum unit paths for Wave 4A surfacing enums.
    pub(super) fn try_eval_surfacing_path(&self, name: &str) -> Option<Value> {
        let wrapped = match name {
            "FairingBoundaryConstraint::Free"
            | "cadio_design::FairingBoundaryConstraint::Free"
            | "cadio_model::FairingBoundaryConstraint::Free" => {
                SurfacingEvalValue::BoundaryConstraint(FairingBoundaryConstraint::Free)
            }
            "FairingBoundaryConstraint::C0"
            | "cadio_design::FairingBoundaryConstraint::C0"
            | "cadio_model::FairingBoundaryConstraint::C0" => {
                SurfacingEvalValue::BoundaryConstraint(FairingBoundaryConstraint::C0)
            }
            "FairingBoundaryConstraint::G1"
            | "cadio_design::FairingBoundaryConstraint::G1"
            | "cadio_model::FairingBoundaryConstraint::G1" => {
                SurfacingEvalValue::BoundaryConstraint(FairingBoundaryConstraint::G1)
            }
            "FairingBoundaryConstraint::G2"
            | "cadio_design::FairingBoundaryConstraint::G2"
            | "cadio_model::FairingBoundaryConstraint::G2" => {
                SurfacingEvalValue::BoundaryConstraint(FairingBoundaryConstraint::G2)
            }
            "SurfaceContinuityOrder::G1"
            | "cadio_design::SurfaceContinuityOrder::G1"
            | "cadio_model::SurfaceContinuityOrder::G1" => {
                SurfacingEvalValue::ContinuityOrder(SurfaceContinuityOrder::G1)
            }
            "SurfaceContinuityOrder::G2"
            | "cadio_design::SurfaceContinuityOrder::G2"
            | "cadio_model::SurfaceContinuityOrder::G2" => {
                SurfacingEvalValue::ContinuityOrder(SurfaceContinuityOrder::G2)
            }
            "SurfaceContinuityOrder::G3"
            | "cadio_design::SurfaceContinuityOrder::G3"
            | "cadio_model::SurfaceContinuityOrder::G3" => {
                SurfacingEvalValue::ContinuityOrder(SurfaceContinuityOrder::G3)
            }
            "SurfaceBoundarySide::LowU"
            | "cadio_design::SurfaceBoundarySide::LowU"
            | "cadio_model::SurfaceBoundarySide::LowU" => {
                SurfacingEvalValue::BoundarySide(SurfaceBoundarySide::LowU)
            }
            "SurfaceBoundarySide::HighU"
            | "cadio_design::SurfaceBoundarySide::HighU"
            | "cadio_model::SurfaceBoundarySide::HighU" => {
                SurfacingEvalValue::BoundarySide(SurfaceBoundarySide::HighU)
            }
            "SurfaceBoundarySide::LowV"
            | "cadio_design::SurfaceBoundarySide::LowV"
            | "cadio_model::SurfaceBoundarySide::LowV" => {
                SurfacingEvalValue::BoundarySide(SurfaceBoundarySide::LowV)
            }
            "SurfaceBoundarySide::HighV"
            | "cadio_design::SurfaceBoundarySide::HighV"
            | "cadio_model::SurfaceBoundarySide::HighV" => {
                SurfacingEvalValue::BoundarySide(SurfaceBoundarySide::HighV)
            }
            _ => return None,
        };
        Some(Value::Surfacing(Box::new(wrapped)))
    }

    /// Evaluate constructor calls for `SubdCageBuilder`, `NurbsCurveBuilder`,
    /// `NurbsSurfaceBuilder`, and `MatchReferenceBuilder`.
    pub(super) fn try_eval_surfacing_call(
        &self,
        fn_name: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let val = match fn_name {
            "SubdCageBuilder::new"
            | "cadio_design::SubdCageBuilder::new"
            | "cadio_design::surfacing::SubdCageBuilder::new" => {
                check_arity(fn_name, args, 0, span, self.source)?;
                SurfacingEvalValue::SubdCage(SubdCageBuilder::new())
            }
            "SubdCageBuilder::cube"
            | "cadio_design::SubdCageBuilder::cube"
            | "cadio_design::surfacing::SubdCageBuilder::cube" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let half = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                SurfacingEvalValue::SubdCage(SubdCageBuilder::cube(half.value))
            }
            "SubdCageBuilder::torus"
            | "cadio_design::SubdCageBuilder::torus"
            | "cadio_design::surfacing::SubdCageBuilder::torus" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let m = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let n = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let major_r = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let minor_r = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                SurfacingEvalValue::SubdCage(SubdCageBuilder::torus(
                    m,
                    n,
                    major_r.value,
                    minor_r.value,
                ))
            }
            "NurbsCurveBuilder::new"
            | "cadio_design::NurbsCurveBuilder::new"
            | "cadio_design::surfacing::NurbsCurveBuilder::new" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let deg = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                SurfacingEvalValue::NurbsCurve(NurbsCurveBuilder::new(deg))
            }
            "NurbsSurfaceBuilder::new"
            | "cadio_design::NurbsSurfaceBuilder::new"
            | "cadio_design::surfacing::NurbsSurfaceBuilder::new" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let du = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let dv = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                SurfacingEvalValue::NurbsSurface(NurbsSurfaceBuilder::new(du, dv))
            }
            "MatchReferenceBuilder::plane"
            | "cadio_design::MatchReferenceBuilder::plane"
            | "cadio_design::surfacing::MatchReferenceBuilder::plane" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let o = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let n = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                SurfacingEvalValue::MatchReference(MatchReferenceBuilder::plane(
                    [o[0].value, o[1].value, o[2].value],
                    [n[0].value, n[1].value, n[2].value],
                ))
            }
            "MatchReferenceBuilder::cylinder"
            | "cadio_design::MatchReferenceBuilder::cylinder"
            | "cadio_design::surfacing::MatchReferenceBuilder::cylinder" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let o = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let ax = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let r = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                SurfacingEvalValue::MatchReference(MatchReferenceBuilder::cylinder(
                    [o[0].value, o[1].value, o[2].value],
                    [ax[0].value, ax[1].value, ax[2].value],
                    r.value,
                ))
            }
            "MatchReferenceBuilder::cone"
            | "cadio_design::MatchReferenceBuilder::cone"
            | "cadio_design::surfacing::MatchReferenceBuilder::cone" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let ap = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let ax = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let slope = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                SurfacingEvalValue::MatchReference(MatchReferenceBuilder::cone(
                    [ap[0].value, ap[1].value, ap[2].value],
                    [ax[0].value, ax[1].value, ax[2].value],
                    slope.value,
                ))
            }
            "MatchReferenceBuilder::sphere"
            | "cadio_design::MatchReferenceBuilder::sphere"
            | "cadio_design::surfacing::MatchReferenceBuilder::sphere" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let c = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let r = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                SurfacingEvalValue::MatchReference(MatchReferenceBuilder::sphere(
                    [c[0].value, c[1].value, c[2].value],
                    r.value,
                ))
            }
            "MatchReferenceBuilder::torus"
            | "cadio_design::MatchReferenceBuilder::torus"
            | "cadio_design::surfacing::MatchReferenceBuilder::torus" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let c = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let ax = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let mr = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let nr = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                SurfacingEvalValue::MatchReference(MatchReferenceBuilder::torus(
                    [c[0].value, c[1].value, c[2].value],
                    [ax[0].value, ax[1].value, ax[2].value],
                    mr.value,
                    nr.value,
                ))
            }
            "MatchReferenceBuilder::nurbs"
            | "cadio_design::MatchReferenceBuilder::nurbs"
            | "cadio_design::surfacing::MatchReferenceBuilder::nurbs" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let surf =
                    expect_nurbs_surface_builder(&args[0], arg_exprs[0].span(), self.source)?;
                let side = expect_boundary_side(&args[1], arg_exprs[1].span(), self.source)?;
                let built = MatchReferenceBuilder::try_nurbs(&surf, side, "match_reference")
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                SurfacingEvalValue::MatchReference(built)
            }
            _ => return Ok(None),
        };
        Ok(Some(Value::Surfacing(Box::new(val))))
    }

    /// Evaluate fluent methods on Wave 4A surfacing builder values.
    pub(super) fn eval_surfacing_value_method(
        &self,
        recv: SurfacingEvalValue,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        if method == "clone" {
            check_arity(method, args, 0, span, self.source)?;
            return Ok(Value::Surfacing(Box::new(recv)));
        }
        match recv {
            SurfacingEvalValue::SubdCage(mut cage) => {
                match method {
                    "vertex" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let p = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                        cage = cage.vertex([p[0].value, p[1].value, p[2].value]);
                    }
                    "vertices" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let pts = expect_vec3_list(&args[0], arg_exprs[0].span(), self.source)?;
                        cage = cage.vertices(
                            pts.into_iter()
                                .map(|p| [p[0].value, p[1].value, p[2].value]),
                        );
                    }
                    "quad" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let q = expect_quad4(&args[0], arg_exprs[0].span(), self.source)?;
                        cage = cage.quad(q);
                    }
                    "quads" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let qs = expect_quad4_list(&args[0], arg_exprs[0].span(), self.source)?;
                        cage = cage.quads(qs);
                    }
                    "crease" => {
                        check_arity(method, args, 3, span, self.source)?;
                        let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                        let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                        let w = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                        cage = cage.crease(a, b, w.value);
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `SubdCageBuilder`"),
                        ));
                    }
                }
                Ok(Value::Surfacing(Box::new(SurfacingEvalValue::SubdCage(
                    cage,
                ))))
            }
            SurfacingEvalValue::NurbsCurve(mut curve) => {
                match method {
                    "control" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let pts = expect_vec3_list(&args[0], arg_exprs[0].span(), self.source)?;
                        curve = curve.control(
                            pts.into_iter()
                                .map(|p| [p[0].value, p[1].value, p[2].value]),
                        );
                    }
                    "weights" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let ws = expect_f64_list(&args[0], arg_exprs[0].span(), self.source)?;
                        curve = curve.weights(ws.into_iter().map(|s| s.value));
                    }
                    "knots" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let ks = expect_f64_list(&args[0], arg_exprs[0].span(), self.source)?;
                        curve = curve.knots(ks.into_iter().map(|s| s.value));
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `NurbsCurveBuilder`"),
                        ));
                    }
                }
                Ok(Value::Surfacing(Box::new(SurfacingEvalValue::NurbsCurve(
                    curve,
                ))))
            }
            SurfacingEvalValue::NurbsSurface(mut surf) => {
                match method {
                    "row" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let pts = expect_vec3_list(&args[0], arg_exprs[0].span(), self.source)?;
                        surf = surf.row(
                            pts.into_iter()
                                .map(|p| [p[0].value, p[1].value, p[2].value]),
                        );
                    }
                    "control" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let rows = expect_vec3_grid(&args[0], arg_exprs[0].span(), self.source)?;
                        surf = surf.control(rows);
                    }
                    "weights" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let rows = expect_f64_grid(&args[0], arg_exprs[0].span(), self.source)?;
                        surf = surf.weights(rows);
                    }
                    "knots_u" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let ks = expect_f64_list(&args[0], arg_exprs[0].span(), self.source)?;
                        surf = surf.knots_u(ks.into_iter().map(|s| s.value));
                    }
                    "knots_v" => {
                        check_arity(method, args, 1, span, self.source)?;
                        let ks = expect_f64_list(&args[0], arg_exprs[0].span(), self.source)?;
                        surf = surf.knots_v(ks.into_iter().map(|s| s.value));
                    }
                    _ => {
                        return Err(self.source.err(
                            span,
                            format!("unsupported method `.{method}` on `NurbsSurfaceBuilder`"),
                        ));
                    }
                }
                Ok(Value::Surfacing(Box::new(
                    SurfacingEvalValue::NurbsSurface(surf),
                )))
            }
            other => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `{}`", other.kind_name()),
            )),
        }
    }

    /// Evaluate Wave 4A surfacing methods on `Part`.
    pub(super) fn try_eval_part_surfacing_method(
        &self,
        tp: &mut TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let active_loop = self.active_loop();
        match method {
            "subd_to_nurbs" | "subd_to_nurbs_levels" => {
                let expected = if method == "subd_to_nurbs" { 2 } else { 3 };
                check_arity(method, args, expected, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let cage = expect_subd_cage_builder(&args[1], arg_exprs[1].span(), self.source)?;
                let levels = if expected == 3 {
                    Some(expect_usize(&args[2], arg_exprs[2].span(), self.source)?)
                } else {
                    None
                };
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_subd_to_nurbs(&id, &cage, levels)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            "nurbs_to_subd" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_nurbs_to_subd(&id, &target)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            "fair_curve" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let curve = expect_nurbs_curve_builder(&args[1], arg_exprs[1].span(), self.source)?;
                let bnd = expect_boundary_constraint(&args[2], arg_exprs[2].span(), self.source)?;
                let dmax = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_fair_curve(&id, &curve, bnd, dmax.value)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("delta_max", dmax)], active_loop),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            "fair_surface" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let surf =
                    expect_nurbs_surface_builder(&args[1], arg_exprs[1].span(), self.source)?;
                let bnd = expect_boundary_constraint(&args[2], arg_exprs[2].span(), self.source)?;
                let dmax = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_fair_surface(&id, &surf, bnd, dmax.value)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("delta_max", dmax)], active_loop),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            "fair_face" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let face = expect_u64(&args[2], arg_exprs[2].span(), self.source)?;
                let bnd = expect_boundary_constraint(&args[3], arg_exprs[3].span(), self.source)?;
                let dmax = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_fair_face(&id, &target, face, bnd, dmax.value)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("delta_max", dmax)], active_loop),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            "match_surface" | "match_surface_with" => {
                if args.len() != 5 && args.len() != 7 {
                    return Err(self
                        .source
                        .err(span, "`.match_surface(...)` expects 5 or 7 arguments"));
                }
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let surf =
                    expect_nurbs_surface_builder(&args[1], arg_exprs[1].span(), self.source)?;
                let side = expect_boundary_side(&args[2], arg_exprs[2].span(), self.source)?;
                let reference =
                    expect_match_ref_builder(&args[3], arg_exprs[3].span(), self.source)?;
                let order = expect_continuity_order(&args[4], arg_exprs[4].span(), self.source)?;
                let (opp, tol) = if args.len() == 7 {
                    let opp =
                        expect_boundary_constraint(&args[5], arg_exprs[5].span(), self.source)?;
                    let tol = expect_scalar(&args[6], arg_exprs[6].span(), self.source)?.value;
                    (opp, tol)
                } else {
                    (FairingBoundaryConstraint::C0, 1e-3)
                };
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_match_surface(&id, &surf, side, &reference, order, opp, tol)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            "match_face_side" => {
                check_arity(method, args, 8, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let tface = expect_u64(&args[2], arg_exprs[2].span(), self.source)?;
                let side = expect_boundary_side(&args[3], arg_exprs[3].span(), self.source)?;
                let rface = expect_u64(&args[4], arg_exprs[4].span(), self.source)?;
                let order = expect_continuity_order(&args[5], arg_exprs[5].span(), self.source)?;
                let opp = expect_boundary_constraint(&args[6], arg_exprs[6].span(), self.source)?;
                let tol = expect_scalar(&args[7], arg_exprs[7].span(), self.source)?.value;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_match_face_side(&id, &target, tface, side, rface, order, opp, tol)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            "match_face" | "match_face_with" => {
                if args.len() != 5 && args.len() != 7 {
                    return Err(self
                        .source
                        .err(span, "`.match_face(...)` expects 5 or 7 arguments"));
                }
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let tface = expect_u64(&args[2], arg_exprs[2].span(), self.source)?;
                let rface = expect_u64(&args[3], arg_exprs[3].span(), self.source)?;
                let order = expect_continuity_order(&args[4], arg_exprs[4].span(), self.source)?;
                let (opp, tol) = if args.len() == 7 {
                    let opp =
                        expect_boundary_constraint(&args[5], arg_exprs[5].span(), self.source)?;
                    let tol = expect_scalar(&args[6], arg_exprs[6].span(), self.source)?.value;
                    (opp, tol)
                } else {
                    (FairingBoundaryConstraint::C0, 1e-3)
                };
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .clone()
                    .try_match_face(&id, &target, tface, rface, order, opp, tol)
                    .map_err(|e| self.source.err(span, e.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Some(Value::Part(tp.clone())))
            }
            _ => Ok(None),
        }
    }
}

fn expect_subd_cage_builder(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<SubdCageBuilder, DslEvalError> {
    match val {
        Value::Surfacing(sv) => match sv.as_ref() {
            SurfacingEvalValue::SubdCage(c) => Ok(c.clone()),
            other => Err(source.err(
                span,
                format!("expected `SubdCageBuilder`, found {}", other.kind_name()),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `SubdCageBuilder`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_nurbs_curve_builder(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<NurbsCurveBuilder, DslEvalError> {
    match val {
        Value::Surfacing(sv) => match sv.as_ref() {
            SurfacingEvalValue::NurbsCurve(c) => Ok(c.clone()),
            other => Err(source.err(
                span,
                format!("expected `NurbsCurveBuilder`, found {}", other.kind_name()),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `NurbsCurveBuilder`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_nurbs_surface_builder(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<NurbsSurfaceBuilder, DslEvalError> {
    match val {
        Value::Surfacing(sv) => match sv.as_ref() {
            SurfacingEvalValue::NurbsSurface(s) => Ok(s.clone()),
            other => Err(source.err(
                span,
                format!(
                    "expected `NurbsSurfaceBuilder`, found {}",
                    other.kind_name()
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `NurbsSurfaceBuilder`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_match_ref_builder(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<MatchReferenceBuilder, DslEvalError> {
    match val {
        Value::Surfacing(sv) => match sv.as_ref() {
            SurfacingEvalValue::MatchReference(r) => Ok(r.clone()),
            other => Err(source.err(
                span,
                format!(
                    "expected `MatchReferenceBuilder`, found {}",
                    other.kind_name()
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `MatchReferenceBuilder`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_boundary_constraint(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<FairingBoundaryConstraint, DslEvalError> {
    match val {
        Value::Surfacing(sv) => match sv.as_ref() {
            SurfacingEvalValue::BoundaryConstraint(c) => Ok(*c),
            other => Err(source.err(
                span,
                format!(
                    "expected `FairingBoundaryConstraint`, found {}",
                    other.kind_name()
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `FairingBoundaryConstraint`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_continuity_order(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<SurfaceContinuityOrder, DslEvalError> {
    match val {
        Value::Surfacing(sv) => match sv.as_ref() {
            SurfacingEvalValue::ContinuityOrder(o) => Ok(*o),
            other => Err(source.err(
                span,
                format!(
                    "expected `SurfaceContinuityOrder`, found {}",
                    other.kind_name()
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `SurfaceContinuityOrder`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_boundary_side(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<SurfaceBoundarySide, DslEvalError> {
    match val {
        Value::Surfacing(sv) => match sv.as_ref() {
            SurfacingEvalValue::BoundarySide(s) => Ok(*s),
            other => Err(source.err(
                span,
                format!(
                    "expected `SurfaceBoundarySide`, found {}",
                    other.kind_name()
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `SurfaceBoundarySide`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_quad4(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[usize; 4], DslEvalError> {
    let items = expect_usize_list(val, span, source)?;
    if items.len() != 4 {
        return Err(source.err(
            span,
            format!(
                "expected `[usize; 4]` quad indices, found {} items",
                items.len()
            ),
        ));
    }
    Ok([items[0], items[1], items[2], items[3]])
}

fn expect_quad4_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<[usize; 4]>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[[usize; 4]]`, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_quad4(item, span, source))
        .collect()
}

fn expect_vec3_grid(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<Vec<[f64; 3]>>, DslEvalError> {
    let Value::Array(rows) = val else {
        return Err(source.err(
            span,
            format!(
                "expected `Vec<Vec<[f64; 3]>>`, found {}",
                value_kind_name(val)
            ),
        ));
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let pts = expect_vec3_list(row, span, source)?;
        out.push(
            pts.into_iter()
                .map(|p| [p[0].value, p[1].value, p[2].value])
                .collect(),
        );
    }
    Ok(out)
}

fn expect_f64_grid(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<Vec<f64>>, DslEvalError> {
    let Value::Array(rows) = val else {
        return Err(source.err(
            span,
            format!("expected `Vec<Vec<f64>>`, found {}", value_kind_name(val)),
        ));
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let nums = expect_f64_list(row, span, source)?;
        out.push(nums.into_iter().map(|s| s.value).collect());
    }
    Ok(out)
}
