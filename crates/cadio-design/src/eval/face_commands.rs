use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_offset_faces_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        has_default_rest: bool,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let (id_val, id_span) = field_vals
            .get("id")
            .ok_or_else(|| self.source.err(span, "OffsetFacesParams missing `id`"))?;
        let id = expect_str(id_val, *id_span, self.source)?;
        let faces = match field_vals.get("faces") {
            Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
            None if has_default_rest => Vec::new(),
            None => {
                return Err(self.source.err(span, "OffsetFacesParams missing `faces`"));
            }
        };
        let distance = match field_vals.get("distance") {
            Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
            None if has_default_rest => TrackedScalar::implicit(
                0.0,
                "OffsetFacesParams::default()",
                self.source.line_col(span).0,
                active_loop,
            ),
            None => {
                return Err(self
                    .source
                    .err(span, "OffsetFacesParams missing `distance`"));
            }
        };
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        let fields = self.scalar_fields(&[("distance", distance.clone())], active_loop);
        Ok(Value::Command(TrackedCommand {
            command: Command::OffsetFaces(OffsetFacesParams {
                id,
                faces,
                distance: distance.value,
                name,
            }),
            fields,
        }))
    }

    pub(super) fn eval_move_faces_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        has_default_rest: bool,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let (id_val, id_span) = field_vals
            .get("id")
            .ok_or_else(|| self.source.err(span, "MoveFacesParams missing `id`"))?;
        let id = expect_str(id_val, *id_span, self.source)?;
        let faces = match field_vals.get("faces") {
            Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
            None if has_default_rest => Vec::new(),
            None => {
                return Err(self.source.err(span, "MoveFacesParams missing `faces`"));
            }
        };
        let translation = match field_vals.get("translation") {
            Some((v, fspan)) => expect_vec3(v, *fspan, self.source)?,
            None if has_default_rest => {
                let line = self.source.line_col(span).0;
                [
                    TrackedScalar::implicit(0.0, "MoveFacesParams::default()", line, active_loop),
                    TrackedScalar::implicit(0.0, "MoveFacesParams::default()", line, active_loop),
                    TrackedScalar::implicit(0.0, "MoveFacesParams::default()", line, active_loop),
                ]
            }
            None => {
                return Err(self
                    .source
                    .err(span, "MoveFacesParams missing `translation`"));
            }
        };
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        let mut fields = Vec::new();
        push_vec3_fields("translation", &translation, active_loop, &mut fields);
        Ok(Value::Command(TrackedCommand {
            command: Command::MoveFaces(MoveFacesParams {
                id,
                faces,
                translation: [
                    translation[0].value,
                    translation[1].value,
                    translation[2].value,
                ],
                name,
            }),
            fields,
        }))
    }

    pub(super) fn eval_replace_face_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        has_default_rest: bool,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let (id_val, id_span) = field_vals
            .get("id")
            .ok_or_else(|| self.source.err(span, "ReplaceFaceParams missing `id`"))?;
        let id = expect_str(id_val, *id_span, self.source)?;
        let face = match field_vals.get("face") {
            Some((v, fspan)) => expect_u64(v, *fspan, self.source)?,
            None if has_default_rest => 0,
            None => {
                return Err(self.source.err(span, "ReplaceFaceParams missing `face`"));
            }
        };
        let (surf_v, surf_span) = field_vals
            .get("surface")
            .ok_or_else(|| self.source.err(span, "ReplaceFaceParams missing `surface`"))?;
        let surface = expect_replace_surface(surf_v, *surf_span, self.source)?;
        let sense = match field_vals.get("sense") {
            Some((v, fspan)) => expect_sense(v, *fspan, self.source)?,
            None => Sense::Forward,
        };
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        let mut fields = Vec::new();
        surface.push_fields("surface", active_loop, &mut fields);
        Ok(Value::Command(TrackedCommand {
            command: Command::ReplaceFace(ReplaceFaceParams {
                id,
                face,
                surface: surface.to_replace_surface(),
                sense,
                name,
            }),
            fields,
        }))
    }

    pub(super) fn eval_delete_faces_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        has_default_rest: bool,
    ) -> Result<Value, DslEvalError> {
        let (id_val, id_span) = field_vals
            .get("id")
            .ok_or_else(|| self.source.err(span, "DeleteFacesParams missing `id`"))?;
        let id = expect_str(id_val, *id_span, self.source)?;
        let faces = match field_vals.get("faces") {
            Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
            None if has_default_rest => Vec::new(),
            None => {
                return Err(self.source.err(span, "DeleteFacesParams missing `faces`"));
            }
        };
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        Ok(Value::Command(TrackedCommand {
            command: Command::DeleteFaces(DeleteFacesParams { id, faces, name }),
            fields: Vec::new(),
        }))
    }

    pub(super) fn eval_defeature_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        has_default_rest: bool,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let (id_val, id_span) = field_vals
            .get("id")
            .ok_or_else(|| self.source.err(span, "DefeatureParams missing `id`"))?;
        let id = expect_str(id_val, *id_span, self.source)?;
        let mode = match field_vals.get("mode") {
            Some((v, fspan)) => expect_defeature_mode(v, *fspan, self.source)?,
            None if has_default_rest => DefeatureMode::default(),
            None => {
                return Err(self.source.err(span, "DefeatureParams missing `mode`"));
            }
        };
        let faces = match field_vals.get("faces") {
            Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
            None => Vec::new(),
        };
        let mut fields = Vec::new();
        let linear_tolerance = match field_vals.get("linear_tolerance") {
            Some((Value::Option(None), _)) | None => None,
            Some((Value::Option(Some(inner)), fspan)) => {
                let sc = expect_scalar(inner, *fspan, self.source)?;
                push_scalar_field("linear_tolerance", &sc, active_loop, &mut fields);
                Some(sc.value)
            }
            Some((_, fspan)) => {
                return Err(self
                    .source
                    .err(*fspan, "`linear_tolerance` must be `Option<f64>`"));
            }
        };
        let angular_tolerance = match field_vals.get("angular_tolerance") {
            Some((Value::Option(None), _)) | None => None,
            Some((Value::Option(Some(inner)), fspan)) => {
                let sc = expect_scalar(inner, *fspan, self.source)?;
                push_scalar_field("angular_tolerance", &sc, active_loop, &mut fields);
                Some(sc.value)
            }
            Some((_, fspan)) => {
                return Err(self
                    .source
                    .err(*fspan, "`angular_tolerance` must be `Option<f64>`"));
            }
        };
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        Ok(Value::Command(TrackedCommand {
            command: Command::Defeature(DefeatureParams {
                id,
                mode,
                faces,
                linear_tolerance,
                angular_tolerance,
                name,
            }),
            fields,
        }))
    }

    pub(super) fn eval_heal_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        has_default_rest: bool,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let (id_val, id_span) = field_vals
            .get("id")
            .ok_or_else(|| self.source.err(span, "HealParams missing `id`"))?;
        let id = expect_str(id_val, *id_span, self.source)?;
        let line = self.source.line_col(span).0;
        let sew_tolerance = match field_vals.get("sew_tolerance") {
            Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
            None if has_default_rest => TrackedScalar::implicit(
                default_sew_tolerance(),
                "HealParams::default().sew_tolerance",
                line,
                active_loop,
            ),
            None => {
                return Err(self.source.err(span, "HealParams missing `sew_tolerance`"));
            }
        };
        let min_edge_length = match field_vals.get("min_edge_length") {
            Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
            None if has_default_rest => TrackedScalar::implicit(
                default_min_edge_length(),
                "HealParams::default().min_edge_length",
                line,
                active_loop,
            ),
            None => {
                return Err(self
                    .source
                    .err(span, "HealParams missing `min_edge_length`"));
            }
        };
        let resync_pcurves = match field_vals.get("resync_pcurves") {
            Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
            None if has_default_rest => true,
            None => {
                return Err(self.source.err(span, "HealParams missing `resync_pcurves`"));
            }
        };
        let fix_orientation = match field_vals.get("fix_orientation") {
            Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
            None if has_default_rest => true,
            None => {
                return Err(self
                    .source
                    .err(span, "HealParams missing `fix_orientation`"));
            }
        };
        let preset = match field_vals.get("preset") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        let fields = self.scalar_fields(
            &[
                ("sew_tolerance", sew_tolerance.clone()),
                ("min_edge_length", min_edge_length.clone()),
            ],
            active_loop,
        );
        Ok(Value::Command(TrackedCommand {
            command: Command::Heal(HealParams {
                id,
                sew_tolerance: sew_tolerance.value,
                min_edge_length: min_edge_length.value,
                resync_pcurves,
                fix_orientation,
                preset,
                name,
            }),
            fields,
        }))
    }

    pub(super) fn eval_sweep_options_struct(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        has_default_rest: bool,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let mut opts = TrackedSweepOptions::default_at(self.source.line_col(span).0, active_loop);
        if let Some((val, fspan)) = field_vals.get("twist_radians") {
            opts.twist_radians = expect_scalar(val, *fspan, self.source)?;
            opts.has_twist = true;
        } else if !has_default_rest {
            return Err(self
                .source
                .err(span, "SweepOptions missing `twist_radians`"));
        }
        if let Some((val, fspan)) = field_vals.get("end_scale") {
            opts.end_scale = expect_scalar(val, *fspan, self.source)?;
            opts.has_end_scale = true;
        } else if !has_default_rest {
            return Err(self.source.err(span, "SweepOptions missing `end_scale`"));
        }
        if let Some((val, fspan)) = field_vals.get("twist_law") {
            opts.twist_law = match val {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => Some(expect_sweep_law(inner, *fspan, self.source)?),
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`twist_law` must be `Option<SweepLaw>`"));
                }
            };
        }
        if let Some((val, fspan)) = field_vals.get("scale_law") {
            opts.scale_law = match val {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => Some(expect_sweep_law(inner, *fspan, self.source)?),
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`scale_law` must be `Option<SweepLaw>`"));
                }
            };
        }
        Ok(Value::SweepOptions(opts))
    }

    pub(super) fn eval_sweep_params_struct(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let mut params = SweepParams::default();
        let mut fields = Vec::new();
        if let Some((v, fspan)) = field_vals.get("on") {
            params.on = expect_opt_str(v, *fspan, self.source)?;
        }
        if let Some((v, fspan)) = field_vals.get("profile") {
            params.profile = expect_opt_str(v, *fspan, self.source)?;
        }
        if let Some((v, fspan)) = field_vals.get("path") {
            params.path = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => {
                    let tp = expect_sweep_path(inner, *fspan, self.source)?;
                    tp.push_fields("path", active_loop, &mut fields);
                    Some(tp.to_sweep_path())
                }
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`path` must be `Option<SweepPath>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("spine") {
            params.spine = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => {
                    let tc = expect_sweep_curve(inner, *fspan, self.source)?;
                    tc.push_fields("spine", active_loop, &mut fields);
                    Some(Box::new(tc.to_sweep_curve()))
                }
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`spine` must be `Option<Box<SweepCurve>>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("plane") {
            params.plane = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => {
                    let pr = expect_plane_ref(inner, *fspan, self.source)?;
                    pr.push_fields("plane", active_loop, &mut fields);
                    Some(pr.to_plane_ref())
                }
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`plane` must be `Option<PlaneRef>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("twist_degrees") {
            params.twist_degrees = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => {
                    let sc = expect_scalar(inner, *fspan, self.source)?;
                    push_scalar_field("twist_degrees", &sc, active_loop, &mut fields);
                    Some(sc.value)
                }
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`twist_degrees` must be `Option<f64>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("twist_radians") {
            params.twist_radians = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => {
                    let sc = expect_scalar(inner, *fspan, self.source)?;
                    push_scalar_field("twist_radians", &sc, active_loop, &mut fields);
                    Some(sc.value)
                }
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`twist_radians` must be `Option<f64>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("end_scale") {
            let sc = expect_scalar(v, *fspan, self.source)?;
            params.end_scale = sc.value;
            push_scalar_field("end_scale", &sc, active_loop, &mut fields);
        }
        if let Some((v, fspan)) = field_vals.get("twist_law") {
            params.twist_law = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => Some(expect_sweep_law(inner, *fspan, self.source)?),
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`twist_law` must be `Option<SweepLaw>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("scale_law") {
            params.scale_law = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => Some(expect_sweep_law(inner, *fspan, self.source)?),
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`scale_law` must be `Option<SweepLaw>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("inner_radius") {
            params.inner_radius = match v {
                Value::Option(None) => None,
                Value::Option(Some(inner)) => {
                    let sc = expect_scalar(inner, *fspan, self.source)?;
                    push_scalar_field("inner_radius", &sc, active_loop, &mut fields);
                    Some(sc.value)
                }
                _ => {
                    return Err(self
                        .source
                        .err(*fspan, "`inner_radius` must be `Option<f64>`"));
                }
            };
        }
        if let Some((v, fspan)) = field_vals.get("name") {
            params.name = expect_opt_str(v, *fspan, self.source)?;
        }
        if let Some((v, fspan)) = field_vals.get("unit") {
            params.unit = expect_opt_str(v, *fspan, self.source)?;
        }
        Ok(Value::Command(TrackedCommand {
            command: Command::Sweep(params),
            fields,
        }))
    }

    pub(super) fn eval_sweep_law_struct(
        &self,
        variant: &str,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match variant {
            "Constant" => {
                let (v, fspan) = field_vals
                    .get("value")
                    .ok_or_else(|| self.source.err(span, "SweepLaw::Constant missing `value`"))?;
                let value = expect_scalar(v, *fspan, self.source)?.value;
                Ok(Value::SweepLaw(SweepLaw::Constant { value }))
            }
            "Linear" | "SmoothStep" => {
                let (s_v, s_span) = field_vals.get("start").ok_or_else(|| {
                    self.source
                        .err(span, format!("SweepLaw::{variant} missing `start`"))
                })?;
                let start = expect_scalar(s_v, *s_span, self.source)?.value;
                let (e_v, e_span) = field_vals.get("end").ok_or_else(|| {
                    self.source
                        .err(span, format!("SweepLaw::{variant} missing `end`"))
                })?;
                let end = expect_scalar(e_v, *e_span, self.source)?.value;
                let law = if variant == "Linear" {
                    SweepLaw::Linear { start, end }
                } else {
                    SweepLaw::SmoothStep { start, end }
                };
                Ok(Value::SweepLaw(law))
            }
            "PiecewiseLinear" | "CubicSpline" => {
                let (k_v, k_span) = field_vals.get("knots").ok_or_else(|| {
                    self.source
                        .err(span, format!("SweepLaw::{variant} missing `knots`"))
                })?;
                let knots = expect_f64_pair_list(k_v, *k_span, self.source)?;
                let law = if variant == "PiecewiseLinear" {
                    SweepLaw::PiecewiseLinear { knots }
                } else {
                    SweepLaw::CubicSpline { knots }
                };
                Ok(Value::SweepLaw(law))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported SweepLaw variant `{variant}`"))),
        }
    }

    pub(super) fn eval_sweep_law_call(
        &self,
        fn_name: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let method = fn_name.rsplit("::").next().unwrap_or(fn_name);
        match method {
            "constant" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let value = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?.value;
                Ok(Value::SweepLaw(SweepLaw::constant(value)))
            }
            "linear" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let start = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?.value;
                let end = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?.value;
                Ok(Value::SweepLaw(SweepLaw::linear(start, end)))
            }
            "smooth_step" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let start = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?.value;
                let end = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?.value;
                Ok(Value::SweepLaw(SweepLaw::smooth_step(start, end)))
            }
            "piecewise_linear" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let knots = expect_f64_pair_list(&args[0], arg_exprs[0].span(), self.source)?;
                Ok(Value::SweepLaw(SweepLaw::piecewise_linear(knots)))
            }
            "cubic_spline" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let knots = expect_f64_pair_list(&args[0], arg_exprs[0].span(), self.source)?;
                Ok(Value::SweepLaw(SweepLaw::cubic_spline(knots)))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported constructor `{fn_name}`"))),
        }
    }

    pub(super) fn eval_vertex_edge_setback_param_struct(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let (e_v, e_span) = field_vals.get("edge").ok_or_else(|| {
            self.source
                .err(span, "VertexEdgeSetbackParam missing `edge`")
        })?;
        let edge = expect_u64(e_v, *e_span, self.source)?;
        let (r_v, r_span) = field_vals.get("radius").ok_or_else(|| {
            self.source
                .err(span, "VertexEdgeSetbackParam missing `radius`")
        })?;
        let radius = expect_scalar(r_v, *r_span, self.source)?.value;
        let (s_v, s_span) = field_vals.get("setback").ok_or_else(|| {
            self.source
                .err(span, "VertexEdgeSetbackParam missing `setback`")
        })?;
        let setback = expect_scalar(s_v, *s_span, self.source)?.value;
        Ok(Value::VertexEdgeSetbackParam(VertexEdgeSetbackParam {
            edge,
            radius,
            setback,
        }))
    }

    pub(super) fn eval_fillet_face_to_face_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let (id_v, id_span) = field_vals
            .get("id")
            .ok_or_else(|| self.source.err(span, "FilletFaceToFaceParams missing `id`"))?;
        let id = expect_str(id_v, *id_span, self.source)?;
        let (fa_v, fa_span) = field_vals.get("face_a").ok_or_else(|| {
            self.source
                .err(span, "FilletFaceToFaceParams missing `face_a`")
        })?;
        let face_a = expect_u64(fa_v, *fa_span, self.source)?;
        let (fb_v, fb_span) = field_vals.get("face_b").ok_or_else(|| {
            self.source
                .err(span, "FilletFaceToFaceParams missing `face_b`")
        })?;
        let face_b = expect_u64(fb_v, *fb_span, self.source)?;
        let (r_v, r_span) = field_vals.get("radius").ok_or_else(|| {
            self.source
                .err(span, "FilletFaceToFaceParams missing `radius`")
        })?;
        let radius = expect_scalar(r_v, *r_span, self.source)?;
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        let fields = self.scalar_fields(&[("radius", radius.clone())], active_loop);
        Ok(Value::Command(TrackedCommand {
            command: Command::FilletFaceToFace(FilletFaceToFaceParams {
                id,
                face_a,
                face_b,
                radius: radius.value,
                name,
            }),
            fields,
        }))
    }

    pub(super) fn eval_fillet_vertex_setback_params(
        &self,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
        active_loop: Option<usize>,
    ) -> Result<Value, DslEvalError> {
        let (id_v, id_span) = field_vals.get("id").ok_or_else(|| {
            self.source
                .err(span, "FilletVertexSetbackParams missing `id`")
        })?;
        let id = expect_str(id_v, *id_span, self.source)?;
        let (v_v, v_span) = field_vals.get("vertex").ok_or_else(|| {
            self.source
                .err(span, "FilletVertexSetbackParams missing `vertex`")
        })?;
        let vertex = expect_u64(v_v, *v_span, self.source)?;
        let mut fields = Vec::new();
        let radius = match field_vals.get("radius") {
            Some((v, fspan)) => {
                let sc = expect_scalar(v, *fspan, self.source)?;
                push_scalar_field("radius", &sc, active_loop, &mut fields);
                sc.value
            }
            None => 0.0,
        };
        let setback = match field_vals.get("setback") {
            Some((v, fspan)) => {
                let sc = expect_scalar(v, *fspan, self.source)?;
                push_scalar_field("setback", &sc, active_loop, &mut fields);
                sc.value
            }
            None => 0.0,
        };
        let edge_setbacks = match field_vals.get("edge_setbacks") {
            Some((v, fspan)) => expect_vertex_edge_setback_list(v, *fspan, self.source)?,
            None => Vec::new(),
        };
        let name = match field_vals.get("name") {
            Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
            None => None,
        };
        Ok(Value::Command(TrackedCommand {
            command: Command::FilletVertexSetback(FilletVertexSetbackParams {
                id,
                vertex,
                radius,
                setback,
                edge_setbacks,
                name,
            }),
            fields,
        }))
    }

    pub(super) fn eval_fillet_face_to_face_method(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        check_arity("fillet_face_to_face", args, 5, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let face_a = expect_u64(&args[2], arg_exprs[2].span(), self.source)?;
        let face_b = expect_u64(&args[3], arg_exprs[3].span(), self.source)?;
        let radius = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
        let cmd = Command::FilletFaceToFace(FilletFaceToFaceParams {
            id: target.clone(),
            face_a,
            face_b,
            radius: radius.value,
            name: None,
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp
            .part
            .fillet_face_to_face(&id, &target, face_a, face_b, radius.value);
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(&[("radius", radius)], active_loop),
        });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_fillet_vertex_setback_method(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        check_arity("fillet_vertex_setback", args, 5, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let vertex = expect_u64(&args[2], arg_exprs[2].span(), self.source)?;
        let radius = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
        let setback = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
        let cmd = Command::FilletVertexSetback(FilletVertexSetbackParams {
            id: target.clone(),
            vertex,
            radius: radius.value,
            setback: setback.value,
            edge_setbacks: Vec::new(),
            name: None,
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp
            .part
            .fillet_vertex_setback(&id, &target, vertex, radius.value, setback.value);
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(&[("radius", radius), ("setback", setback)], active_loop),
        });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_fillet_vertex_setback_per_edge_method(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("fillet_vertex_setback_per_edge", args, 4, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let vertex = expect_u64(&args[2], arg_exprs[2].span(), self.source)?;
        let edge_setbacks =
            expect_vertex_edge_setback_list(&args[3], arg_exprs[3].span(), self.source)?;
        let cmd = Command::FilletVertexSetback(FilletVertexSetbackParams {
            id: target.clone(),
            vertex,
            radius: 0.0,
            setback: 0.0,
            edge_setbacks: edge_setbacks.clone(),
            name: None,
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp
            .part
            .fillet_vertex_setback_per_edge(&id, &target, vertex, edge_setbacks);
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: Vec::new(),
        });
        Ok(Value::Part(tp))
    }
}
