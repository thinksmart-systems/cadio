use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_struct(&mut self, s: &syn::ExprStruct) -> Result<Value, DslEvalError> {
        let name = path_string(&s.path);
        let span = s.span();
        let active_loop = self.active_loop();

        let has_default_rest = match &s.rest {
            None => false,
            Some(rest_expr) => match self.eval_expr(rest_expr)? {
                Value::DefaultMarker => true,
                _ => {
                    return Err(self.source.err(
                        rest_expr.span(),
                        "only `..Default::default()` struct update syntax is supported",
                    ));
                }
            },
        };

        let mut field_vals: BTreeMap<String, (Value, Span)> = BTreeMap::new();
        for field in &s.fields {
            let fname = match &field.member {
                syn::Member::Named(ident) => ident.to_string(),
                syn::Member::Unnamed(idx) => {
                    return Err(self
                        .source
                        .err(idx.span, "unnamed struct field is not supported"));
                }
            };
            let val = self.eval_expr(&field.expr)?;
            field_vals.insert(fname, (val, field.expr.span()));
        }

        match name.as_str() {
            "Point3" | "cadio_model::Point3" | "cadio_model::geometry::Point3" => {
                let x = expect_struct_scalar(&field_vals, "x", span, self.source)?;
                let y = expect_struct_scalar(&field_vals, "y", span, self.source)?;
                let z = expect_struct_scalar(&field_vals, "z", span, self.source)?;
                Ok(Value::Point3([x, y, z]))
            }
            "Vector3" | "cadio_model::Vector3" | "cadio_model::geometry::Vector3" => {
                let x = expect_struct_scalar(&field_vals, "x", span, self.source)?;
                let y = expect_struct_scalar(&field_vals, "y", span, self.source)?;
                let z = expect_struct_scalar(&field_vals, "z", span, self.source)?;
                Ok(Value::Vector3([x, y, z]))
            }
            "cadio_model::Plane" | "cadio_model::plane::Plane" | "Plane" => {
                let (orig_v, orig_span) = field_vals
                    .get("origin")
                    .ok_or_else(|| self.source.err(span, "Plane missing `origin`"))?;
                let origin = expect_point3(orig_v, *orig_span, self.source)?;
                let (norm_v, norm_span) = field_vals
                    .get("normal")
                    .ok_or_else(|| self.source.err(span, "Plane missing `normal`"))?;
                let normal = expect_vector3(norm_v, *norm_span, self.source)?;
                let (x_v, x_span) = field_vals
                    .get("x_axis")
                    .ok_or_else(|| self.source.err(span, "Plane missing `x_axis`"))?;
                let x_axis = expect_vector3(x_v, *x_span, self.source)?;
                Ok(Value::ModelPlane(TrackedModelPlane {
                    plane: cadio_model::Plane {
                        origin: cadio_model::Point3::new(
                            origin[0].value,
                            origin[1].value,
                            origin[2].value,
                        ),
                        normal: cadio_model::Vector3::new(
                            normal[0].value,
                            normal[1].value,
                            normal[2].value,
                        ),
                        x_axis: cadio_model::Vector3::new(
                            x_axis[0].value,
                            x_axis[1].value,
                            x_axis[2].value,
                        ),
                    },
                    origin,
                    normal,
                }))
            }
            "CreateBodyParams" | "cadio_model::commands::CreateBodyParams" => {
                let mut params = CreateBodyParams::default();
                let mut tracked = Vec::new();
                for (key, default_val) in [
                    ("width", params.width),
                    ("height", params.height),
                    ("below", params.below),
                    ("above", params.above),
                ] {
                    let scalar = if let Some((val, fspan)) = field_vals.get(key) {
                        expect_scalar(val, *fspan, self.source)?
                    } else if has_default_rest {
                        TrackedScalar::implicit(
                            default_val,
                            "CreateBodyParams::default()",
                            self.source.line_col(span).0,
                            active_loop,
                        )
                    } else {
                        return Err(self.source.err(span, format!("missing field `{key}`")));
                    };
                    match key {
                        "width" => params.width = scalar.value,
                        "height" => params.height = scalar.value,
                        "below" => params.below = scalar.value,
                        "above" => params.above = scalar.value,
                        _ => unreachable!(),
                    }
                    tracked.push((key, scalar));
                }
                if let Some((val, fspan)) = field_vals.get("name") {
                    params.name = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("plane") {
                    params.plane = expect_opt_str(val, *fspan, self.source)?;
                }
                let fields = tracked
                    .into_iter()
                    .map(|(k, sc)| FieldRecordEntry {
                        json_key: k.to_owned(),
                        ownership: sc.to_ownership(active_loop, k),
                        binding_expr: sc.as_binding_expr(),
                    })
                    .collect();
                Ok(Value::Command(TrackedCommand {
                    command: Command::CreateBody(params),
                    fields,
                }))
            }
            "CreateProfileParams" | "cadio_model::commands::CreateProfileParams" => {
                let mut sk = empty_sketch(Plane::XY, self.source.line_col(span).0);
                if let Some((val, fspan)) = field_vals.get("plane")
                    && let Some(p_str) = expect_opt_str(val, *fspan, self.source)?
                {
                    sk.plane =
                        Plane::parse(Some(&p_str)).map_err(|err| self.source.err(*fspan, err))?;
                }
                if let Some((val, fspan)) = field_vals.get("points") {
                    sk.points = expect_point2_list(val, *fspan, self.source)?;
                } else {
                    return Err(self
                        .source
                        .err(span, "CreateProfileParams missing `points`"));
                }
                if let Some((val, fspan)) = field_vals.get("at") {
                    sk.at = Some(expect_scalar(val, *fspan, self.source)?);
                }
                if let Some((val, fspan)) = field_vals.get("name") {
                    sk.name = expect_opt_str(val, *fspan, self.source)?;
                }
                let width = field_vals
                    .get("width")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?;
                let height = field_vals
                    .get("height")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?;
                if let (Some(w), Some(h)) = (width, height) {
                    sk.size = Some((w, h));
                }
                let below = field_vals
                    .get("below")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?
                    .unwrap_or_else(|| {
                        TrackedScalar::implicit(
                            5.0,
                            "default below (5.0)",
                            sk.init_line,
                            active_loop,
                        )
                    });
                let above = field_vals
                    .get("above")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?
                    .unwrap_or_else(|| {
                        TrackedScalar::implicit(
                            5.0,
                            "default above (5.0)",
                            sk.init_line,
                            active_loop,
                        )
                    });
                let ext = self.finish_sketch(sk, below, above);
                Ok(Value::Command(TrackedCommand {
                    command: Command::CreateProfile(ext.extruded.profile_params().clone()),
                    fields: ext.profile_fields,
                }))
            }
            "BooleanParams" | "cadio_model::commands::BooleanParams" => {
                let mut params = BooleanParams::default();
                if let Some((val, fspan)) = field_vals.get("a") {
                    params.a = expect_str(val, *fspan, self.source)?;
                } else if !has_default_rest {
                    return Err(self.source.err(span, "BooleanParams missing `a`"));
                }
                if let Some((val, fspan)) = field_vals.get("b") {
                    params.b = expect_str(val, *fspan, self.source)?;
                } else if !has_default_rest {
                    return Err(self.source.err(span, "BooleanParams missing `b`"));
                }
                if let Some((val, fspan)) = field_vals.get("operation") {
                    params.operation = expect_str(val, *fspan, self.source)?;
                } else if !has_default_rest {
                    return Err(self.source.err(span, "BooleanParams missing `operation`"));
                }
                if let Some((val, fspan)) = field_vals.get("fuzzy_tolerance") {
                    match val {
                        Value::Option(None) => params.fuzzy_tolerance = None,
                        Value::Option(Some(inner)) => {
                            params.fuzzy_tolerance =
                                Some(expect_scalar(inner, *fspan, self.source)?.value);
                        }
                        _ => {
                            return Err(self
                                .source
                                .err(*fspan, "`fuzzy_tolerance` must be `Option<f64>`"));
                        }
                    }
                }
                if let Some((val, fspan)) = field_vals.get("tools") {
                    match val {
                        Value::Array(items) => {
                            let mut tools = Vec::with_capacity(items.len());
                            for item in items {
                                tools.push(expect_str(item, *fspan, self.source)?);
                            }
                            params.tools = tools;
                        }
                        _ => {
                            return Err(self.source.err(*fspan, "`tools` must be a `Vec<String>`"));
                        }
                    }
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::Boolean(params),
                    fields: Vec::new(),
                }))
            }
            "FilletParams" | "cadio_model::commands::FilletParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "FilletParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (rad_val, rad_span) = field_vals
                    .get("radius")
                    .ok_or_else(|| self.source.err(span, "FilletParams missing `radius`"))?;
                let radius = expect_scalar(rad_val, *rad_span, self.source)?;
                let edges = match field_vals.get("edges") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edges` must be `Option<Vec<usize>>`"));
                    }
                };
                let edge_ids = match field_vals.get("edge_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edge_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let seed_edge = match field_vals.get("seed_edge") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`seed_edge` must be `Option<usize>`"));
                    }
                };
                let tangent_chain = match field_vals.get("tangent_chain") {
                    None => false,
                    Some((Value::Bool(b), _)) => *b,
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`tangent_chain` must be `bool`"));
                    }
                };
                let mut fields = self.scalar_fields(&[("radius", radius.clone())], active_loop);
                let angle_tolerance = match field_vals.get("angle_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("angle_tolerance", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`angle_tolerance` must be `Option<f64>`"));
                    }
                };
                let chordal_width = match field_vals.get("chordal_width") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("chordal_width", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`chordal_width` must be `Option<f64>`"));
                    }
                };
                let continuity = match field_vals.get("continuity") {
                    Some((val, fspan)) => expect_opt_blend_continuity(val, *fspan, self.source)?,
                    None => None,
                };
                let selector = match field_vals.get("selector") {
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let tq = expect_tracked_edge_query(inner, *fspan, self.source)?;
                        tq.push_fields("selector", active_loop, &mut fields);
                        Some(tq.query.into_selector())
                    }
                    Some((Value::Option(None), _)) | None => None,
                    Some((other, fspan)) => {
                        return Err(self.source.err(
                            *fspan,
                            format!(
                                "expected Option<EdgeSelector>, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::Fillet(FilletParams {
                        id,
                        edges,
                        edge_ids,
                        seed_edge,
                        tangent_chain,
                        angle_tolerance,
                        radius: radius.value,
                        chordal_width,
                        continuity,
                        selector,
                        ..Default::default()
                    }),
                    fields,
                }))
            }
            "DatumPlaneParams" | "cadio_model::commands::DatumPlaneParams" => {
                let mut params = DatumPlaneParams::default();
                let mut fields = Vec::new();
                if let Some((val, fspan)) = field_vals.get("name") {
                    params.name = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("plane") {
                    params.plane = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("offset") {
                    let off = expect_scalar(val, *fspan, self.source)?;
                    params.offset = off.value;
                    push_scalar_field("offset", &off, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("origin")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.origin = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("origin", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("normal")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.normal = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("normal", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("x_axis")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.x_axis = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("x_axis", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("unit") {
                    params.unit = expect_opt_str(val, *fspan, self.source)?;
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::DatumPlane(params),
                    fields,
                }))
            }
            "DatumAxisParams" | "cadio_model::commands::DatumAxisParams" => {
                let mut params = DatumAxisParams::default();
                let mut fields = Vec::new();
                if let Some((val, fspan)) = field_vals.get("name") {
                    params.name = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("axis") {
                    params.axis = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("origin")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.origin = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("origin", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("direction")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.direction = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("direction", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("unit") {
                    params.unit = expect_opt_str(val, *fspan, self.source)?;
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::DatumAxis(params),
                    fields,
                }))
            }
            "ChamferParams" | "cadio_model::commands::ChamferParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "ChamferParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (dist_val, dist_span) = field_vals
                    .get("distance")
                    .ok_or_else(|| self.source.err(span, "ChamferParams missing `distance`"))?;
                let distance = expect_scalar(dist_val, *dist_span, self.source)?;
                let edges = match field_vals.get("edges") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edges` must be `Option<Vec<usize>>`"));
                    }
                };
                let edge_ids = match field_vals.get("edge_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edge_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let seed_edge = match field_vals.get("seed_edge") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`seed_edge` must be `Option<usize>`"));
                    }
                };
                let tangent_chain = match field_vals.get("tangent_chain") {
                    None => false,
                    Some((Value::Bool(b), _)) => *b,
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`tangent_chain` must be `bool`"));
                    }
                };
                let mut fields = self.scalar_fields(&[("distance", distance.clone())], active_loop);
                let angle_tolerance = match field_vals.get("angle_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("angle_tolerance", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`angle_tolerance` must be `Option<f64>`"));
                    }
                };
                let selector = match field_vals.get("selector") {
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let tq = expect_tracked_edge_query(inner, *fspan, self.source)?;
                        tq.push_fields("selector", active_loop, &mut fields);
                        Some(tq.query.into_selector())
                    }
                    Some((Value::Option(None), _)) | None => None,
                    Some((other, fspan)) => {
                        return Err(self.source.err(
                            *fspan,
                            format!(
                                "expected Option<EdgeSelector>, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::Chamfer(ChamferParams {
                        id,
                        edges,
                        edge_ids,
                        seed_edge,
                        tangent_chain,
                        angle_tolerance,
                        distance: distance.value,
                        selector,
                        ..Default::default()
                    }),
                    fields,
                }))
            }
            "FilletVariableParams" | "cadio_model::commands::FilletVariableParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "FilletVariableParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let edge = match field_vals.get("edge") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`edge` must be `Option<usize>`"));
                    }
                };
                let edge_id = match field_vals.get("edge_id") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`edge_id` must be `Option<u64>`"));
                    }
                };
                let edges = match field_vals.get("edges") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edges` must be `Option<Vec<usize>>`"));
                    }
                };
                let edge_ids = match field_vals.get("edge_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edge_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let law = match field_vals.get("law") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_fillet_radius_law(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`law` must be `Option<FilletRadiusLaw>`"));
                    }
                };
                let (r0_val, r0_span) = field_vals
                    .get("r0")
                    .ok_or_else(|| self.source.err(span, "FilletVariableParams missing `r0`"))?;
                let r0 = expect_scalar(r0_val, *r0_span, self.source)?;
                let (r1_val, r1_span) = field_vals
                    .get("r1")
                    .ok_or_else(|| self.source.err(span, "FilletVariableParams missing `r1`"))?;
                let r1 = expect_scalar(r1_val, *r1_span, self.source)?;
                let mut fields =
                    self.scalar_fields(&[("r0", r0.clone()), ("r1", r1.clone())], active_loop);
                let chordal_width = match field_vals.get("chordal_width") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("chordal_width", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`chordal_width` must be `Option<f64>`"));
                    }
                };
                let continuity = match field_vals.get("continuity") {
                    Some((val, fspan)) => expect_opt_blend_continuity(val, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::FilletVariable(FilletVariableParams {
                        id,
                        edge,
                        edge_id,
                        edges,
                        edge_ids,
                        r0: r0.value,
                        r1: r1.value,
                        law,
                        chordal_width,
                        continuity,
                    }),
                    fields,
                }))
            }
            "FilletRadiusLaw::Linear"
            | "cadio_model::commands::FilletRadiusLaw::Linear"
            | "cadio_design::FilletRadiusLaw::Linear" => {
                let (r0_val, r0_span) = field_vals.get("r0").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Linear missing `r0`")
                })?;
                let r0 = expect_scalar(r0_val, *r0_span, self.source)?;
                let (r1_val, r1_span) = field_vals.get("r1").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Linear missing `r1`")
                })?;
                let r1 = expect_scalar(r1_val, *r1_span, self.source)?;
                Ok(Value::FilletRadiusLaw(FilletRadiusLaw::Linear {
                    r0: r0.value,
                    r1: r1.value,
                }))
            }
            "FilletRadiusLaw::Smooth"
            | "cadio_model::commands::FilletRadiusLaw::Smooth"
            | "cadio_design::FilletRadiusLaw::Smooth" => {
                let (r0_val, r0_span) = field_vals.get("r0").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Smooth missing `r0`")
                })?;
                let r0 = expect_scalar(r0_val, *r0_span, self.source)?;
                let (r1_val, r1_span) = field_vals.get("r1").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Smooth missing `r1`")
                })?;
                let r1 = expect_scalar(r1_val, *r1_span, self.source)?;
                Ok(Value::FilletRadiusLaw(FilletRadiusLaw::Smooth {
                    r0: r0.value,
                    r1: r1.value,
                }))
            }
            "FilletRadiusLaw::Table"
            | "cadio_model::commands::FilletRadiusLaw::Table"
            | "cadio_design::FilletRadiusLaw::Table" => {
                let (s_val, s_span) = field_vals.get("samples").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Table missing `samples`")
                })?;
                let samples = expect_f64_pair_list(s_val, *s_span, self.source)?;
                Ok(Value::FilletRadiusLaw(FilletRadiusLaw::Table { samples }))
            }
            "PartitionKeepMode::KeepOrigins"
            | "cadio_model::commands::PartitionKeepMode::KeepOrigins"
            | "cadio_design::PartitionKeepMode::KeepOrigins" => {
                let (i_val, i_span) = field_vals.get("indices").ok_or_else(|| {
                    self.source
                        .err(span, "PartitionKeepMode::KeepOrigins missing `indices`")
                })?;
                let indices = expect_usize_list(i_val, *i_span, self.source)?;
                Ok(Value::PartitionKeepMode(PartitionKeepMode::KeepOrigins {
                    indices,
                }))
            }
            "PartitionKeepMode::ExcludeOrigins"
            | "cadio_model::commands::PartitionKeepMode::ExcludeOrigins"
            | "cadio_design::PartitionKeepMode::ExcludeOrigins" => {
                let (i_val, i_span) = field_vals.get("indices").ok_or_else(|| {
                    self.source
                        .err(span, "PartitionKeepMode::ExcludeOrigins missing `indices`")
                })?;
                let indices = expect_usize_list(i_val, *i_span, self.source)?;
                Ok(Value::PartitionKeepMode(
                    PartitionKeepMode::ExcludeOrigins { indices },
                ))
            }
            "PartitionParams" | "cadio_model::commands::PartitionParams" => {
                let (b_val, b_span) = field_vals
                    .get("bodies")
                    .ok_or_else(|| self.source.err(span, "PartitionParams missing `bodies`"))?;
                let bodies = expect_str_list(b_val, *b_span, self.source)?;
                let keep = match field_vals.get("keep") {
                    None => PartitionKeepMode::default(),
                    Some((val, fspan)) => expect_partition_keep_mode(val, *fspan, self.source)?,
                };
                let fuzzy_tolerance = match field_vals.get("fuzzy_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_scalar(inner, *fspan, self.source)?.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`fuzzy_tolerance` must be `Option<f64>`"));
                    }
                };
                let split_cells = match field_vals.get("split_cells") {
                    None => false,
                    Some((val, fspan)) => expect_bool(val, *fspan, self.source)?,
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::Partition(PartitionParams {
                        bodies,
                        keep,
                        fuzzy_tolerance,
                        split_cells,
                    }),
                    fields: Vec::new(),
                }))
            }
            "ExplicitPlane"
            | "cadio_model::commands::ExplicitPlane"
            | "cadio_design::ExplicitPlane" => {
                let (orig_v, orig_span) = field_vals
                    .get("origin")
                    .ok_or_else(|| self.source.err(span, "ExplicitPlane missing `origin`"))?;
                let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                let (norm_v, norm_span) = field_vals
                    .get("normal")
                    .ok_or_else(|| self.source.err(span, "ExplicitPlane missing `normal`"))?;
                let normal = expect_vec3(norm_v, *norm_span, self.source)?;
                let x_axis = match field_vals.get("x_axis") {
                    Some((val, fspan)) => expect_opt_vec3(val, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::PlaneRef(TrackedPlaneRef::Explicit {
                    origin,
                    normal,
                    x_axis,
                }))
            }
            "SweepOptions" | "cadio_design::SweepOptions" => {
                let mut opts =
                    TrackedSweepOptions::default_at(self.source.line_col(span).0, active_loop);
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
                Ok(Value::SweepOptions(opts))
            }
            "SweepCurve::Line"
            | "cadio_model::commands::SweepCurve::Line"
            | "cadio_design::SweepCurve::Line" => {
                let (s_val, s_span) = field_vals
                    .get("start")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Line missing `start`"))?;
                let start = expect_vec3(s_val, *s_span, self.source)?;
                let (e_val, e_span) = field_vals
                    .get("end")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Line missing `end`"))?;
                let end = expect_vec3(e_val, *e_span, self.source)?;
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Line {
                    start,
                    end,
                })))
            }
            "SweepCurve::Circle"
            | "cadio_model::commands::SweepCurve::Circle"
            | "cadio_design::SweepCurve::Circle" => {
                let line = self.source.line_col(span).0;
                let (c_val, c_span) = field_vals
                    .get("centre")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Circle missing `centre`"))?;
                let centre = expect_vec3(c_val, *c_span, self.source)?;
                let (n_val, n_span) = field_vals
                    .get("normal")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Circle missing `normal`"))?;
                let normal = expect_vec3(n_val, *n_span, self.source)?;
                let x_axis = match field_vals.get("x_axis") {
                    Some((v, fspan)) => expect_opt_vec3(v, *fspan, self.source)?,
                    None => None,
                };
                let (r_val, r_span) = field_vals
                    .get("radius")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Circle missing `radius`"))?;
                let radius = expect_scalar(r_val, *r_span, self.source)?;
                let start = match field_vals.get("start") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        0.0,
                        "SweepCurve::Circle default start",
                        line,
                        active_loop,
                    ),
                };
                let span_val = match field_vals.get("span") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        std::f64::consts::TAU,
                        "SweepCurve::Circle default span",
                        line,
                        active_loop,
                    ),
                };
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Circle {
                    centre,
                    normal,
                    x_axis,
                    radius,
                    start,
                    span: span_val,
                })))
            }
            "SweepCurve::Ellipse"
            | "cadio_model::commands::SweepCurve::Ellipse"
            | "cadio_design::SweepCurve::Ellipse" => {
                let line = self.source.line_col(span).0;
                let (c_val, c_span) = field_vals.get("centre").ok_or_else(|| {
                    self.source
                        .err(span, "SweepCurve::Ellipse missing `centre`")
                })?;
                let centre = expect_vec3(c_val, *c_span, self.source)?;
                let (n_val, n_span) = field_vals.get("normal").ok_or_else(|| {
                    self.source
                        .err(span, "SweepCurve::Ellipse missing `normal`")
                })?;
                let normal = expect_vec3(n_val, *n_span, self.source)?;
                let (x_val, x_span) = field_vals.get("x_axis").ok_or_else(|| {
                    self.source
                        .err(span, "SweepCurve::Ellipse missing `x_axis`")
                })?;
                let x_axis = expect_vec3(x_val, *x_span, self.source)?;
                let (maj_val, maj_span) = field_vals
                    .get("major")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Ellipse missing `major`"))?;
                let major = expect_scalar(maj_val, *maj_span, self.source)?;
                let (min_val, min_span) = field_vals
                    .get("minor")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Ellipse missing `minor`"))?;
                let minor = expect_scalar(min_val, *min_span, self.source)?;
                let start = match field_vals.get("start") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        0.0,
                        "SweepCurve::Ellipse default start",
                        line,
                        active_loop,
                    ),
                };
                let span_val = match field_vals.get("span") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        std::f64::consts::TAU,
                        "SweepCurve::Ellipse default span",
                        line,
                        active_loop,
                    ),
                };
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Ellipse {
                    centre,
                    normal,
                    x_axis,
                    major,
                    minor,
                    start,
                    span: span_val,
                })))
            }
            "SweepCurve::Nurbs"
            | "cadio_model::commands::SweepCurve::Nurbs"
            | "cadio_design::SweepCurve::Nurbs" => {
                let (d_val, d_span) = field_vals
                    .get("degree")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `degree`"))?;
                let degree = expect_usize(d_val, *d_span, self.source)?;
                let (c_val, c_span) = field_vals
                    .get("control")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `control`"))?;
                let control = expect_vec3_list(c_val, *c_span, self.source)?;
                let (w_val, w_span) = field_vals
                    .get("weights")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `weights`"))?;
                let weights = expect_f64_list(w_val, *w_span, self.source)?;
                let (k_val, k_span) = field_vals
                    .get("knots")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `knots`"))?;
                let knots = expect_f64_list(k_val, *k_span, self.source)?;
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Nurbs {
                    degree,
                    control,
                    weights,
                    knots,
                })))
            }
            "DraftParams" | "cadio_model::commands::DraftParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "DraftParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let faces = match field_vals.get("faces") {
                    Some((v, fspan)) => expect_usize_list(v, *fspan, self.source)?,
                    None => Vec::new(),
                };
                let face_ids = match field_vals.get("face_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`face_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let (np_val, np_span) = field_vals
                    .get("neutral_plane")
                    .ok_or_else(|| self.source.err(span, "DraftParams missing `neutral_plane`"))?;
                let neutral_plane = expect_plane_ref(np_val, *np_span, self.source)?;
                let (pd_val, pd_span) = field_vals.get("pull_direction").ok_or_else(|| {
                    self.source
                        .err(span, "DraftParams missing `pull_direction`")
                })?;
                let pull_direction = expect_direction_ref(pd_val, *pd_span, self.source)?;
                let (ang_val, ang_span) = field_vals
                    .get("angle_degrees")
                    .ok_or_else(|| self.source.err(span, "DraftParams missing `angle_degrees`"))?;
                let angle_degrees = expect_scalar(ang_val, *ang_span, self.source)?;
                let unit = match field_vals.get("unit") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let tracked_selector = match field_vals.get("selector") {
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_tracked_face_query(inner, *fspan, self.source)?)
                    }
                    Some((Value::Option(None), _)) | None => None,
                    Some((other, fspan)) => {
                        return Err(self.source.err(
                            *fspan,
                            format!(
                                "expected Option<FaceSelector>, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let mut fields = Vec::new();
                neutral_plane.push_fields("neutral_plane", active_loop, &mut fields);
                pull_direction.push_fields("pull_direction", active_loop, &mut fields);
                push_scalar_field("angle_degrees", &angle_degrees, active_loop, &mut fields);
                let selector = tracked_selector.map(|tq| {
                    tq.push_fields("selector", active_loop, &mut fields);
                    tq.query.into_selector()
                });
                Ok(Value::Command(TrackedCommand {
                    command: Command::Draft(DraftParams {
                        id,
                        faces,
                        face_ids,
                        neutral_plane: neutral_plane.to_plane_ref(),
                        pull_direction: pull_direction.to_direction_ref(),
                        angle_degrees: angle_degrees.value,
                        unit,
                        selector,
                    }),
                    fields,
                }))
            }
            "SweepParams" | "cadio_model::commands::SweepParams" => {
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
            "LoftSectionSpec" | "cadio_model::commands::LoftSectionSpec" => {
                let feature = match field_vals.get("feature") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let points = match field_vals.get("points") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_point2_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`points` must be `Option<Vec<[f64; 2]>>`"));
                    }
                };
                let plane = match field_vals.get("plane") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_plane_ref(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`plane` must be `Option<PlaneRef>`"));
                    }
                };
                let at = match field_vals.get("at") {
                    Some((v, fspan)) => Some(expect_scalar(v, *fspan, self.source)?),
                    None => None,
                };
                let unit = match field_vals.get("unit") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::LoftSection(Box::new(TrackedLoftSection {
                    feature,
                    points,
                    arcs: Vec::new(),
                    holes: Vec::new(),
                    plane,
                    at,
                    unit,
                })))
            }
            "LoftParams" | "cadio_model::commands::LoftParams" => {
                let (sec_v, sec_span) = field_vals
                    .get("sections")
                    .ok_or_else(|| self.source.err(span, "LoftParams missing `sections`"))?;
                let tracked_sections = expect_loft_section_list(sec_v, *sec_span, self.source)?;
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let mut fields = Vec::new();
                let mut specs = Vec::with_capacity(tracked_sections.len());
                for (idx, sec) in tracked_sections.iter().enumerate() {
                    sec.push_fields(idx, active_loop, &mut fields);
                    specs.push(sec.to_spec(|f| f.to_owned()));
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::Loft(LoftParams {
                        sections: specs,
                        name,
                        ..Default::default()
                    }),
                    fields,
                }))
            }
            "DimensionParams" | "cadio_model::commands::DimensionParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "DimensionParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (seg_val, seg_span) = field_vals
                    .get("segment")
                    .ok_or_else(|| self.source.err(span, "DimensionParams missing `segment`"))?;
                let segment = expect_usize(seg_val, *seg_span, self.source)?;
                let kind = match field_vals.get("kind") {
                    Some((v, fspan)) => expect_str(v, *fspan, self.source)?,
                    None => String::new(),
                };
                let (val_v, val_span) = field_vals
                    .get("value")
                    .ok_or_else(|| self.source.err(span, "DimensionParams missing `value`"))?;
                let value = expect_scalar(val_v, *val_span, self.source)?;
                let fields = self.scalar_fields(&[("value", value.clone())], active_loop);
                Ok(Value::Command(TrackedCommand {
                    command: Command::Dimension(DimensionParams {
                        id,
                        segment,
                        kind,
                        value: value.value,
                    }),
                    fields,
                }))
            }
            "ShellParams" | "cadio_model::commands::ShellParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "ShellParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (wall_val, wall_span) = field_vals
                    .get("wall")
                    .ok_or_else(|| self.source.err(span, "ShellParams missing `wall`"))?;
                let wall = expect_scalar(wall_val, *wall_span, self.source)?;
                let open = match field_vals.get("open") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let face_ids = match field_vals.get("face_ids") {
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((Value::Option(None), _)) | None => None,
                    Some((other, fspan)) => {
                        return Err(self.source.err(
                            *fspan,
                            format!(
                                "expected Option<Vec<u64>>, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let tracked_selector = match field_vals.get("selector") {
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_tracked_face_query(inner, *fspan, self.source)?)
                    }
                    Some((Value::Option(None), _)) | None => None,
                    Some((other, fspan)) => {
                        return Err(self.source.err(
                            *fspan,
                            format!(
                                "expected Option<FaceSelector>, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let mut fields = self.scalar_fields(&[("wall", wall.clone())], active_loop);
                let selector = tracked_selector.map(|tq| {
                    tq.push_fields("selector", active_loop, &mut fields);
                    tq.query.into_selector()
                });
                Ok(Value::Command(TrackedCommand {
                    command: Command::Shell(ShellParams {
                        id,
                        wall: wall.value,
                        open,
                        face_ids,
                        selector,
                    }),
                    fields,
                }))
            }
            "OffsetFacesParams" | "cadio_model::commands::OffsetFacesParams" => {
                self.eval_offset_faces_params(&field_vals, span, has_default_rest, active_loop)
            }
            "MoveFacesParams" | "cadio_model::commands::MoveFacesParams" => {
                self.eval_move_faces_params(&field_vals, span, has_default_rest, active_loop)
            }
            "ReplaceSurface::Plane"
            | "cadio_model::commands::ReplaceSurface::Plane"
            | "cadio_design::ReplaceSurface::Plane" => {
                let (orig_v, orig_span) = field_vals.get("origin").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Plane missing `origin`")
                })?;
                let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                let (norm_v, norm_span) = field_vals.get("normal").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Plane missing `normal`")
                })?;
                let normal = expect_vec3(norm_v, *norm_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Plane { origin, normal },
                )))
            }
            "ReplaceSurface::Cylinder"
            | "cadio_model::commands::ReplaceSurface::Cylinder"
            | "cadio_design::ReplaceSurface::Cylinder" => {
                let (orig_v, orig_span) = field_vals.get("origin").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cylinder missing `origin`")
                })?;
                let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                let (ax_v, ax_span) = field_vals.get("axis").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cylinder missing `axis`")
                })?;
                let axis = expect_vec3(ax_v, *ax_span, self.source)?;
                let (r_v, r_span) = field_vals.get("radius").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cylinder missing `radius`")
                })?;
                let radius = expect_scalar(r_v, *r_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Cylinder {
                        origin,
                        axis,
                        radius,
                    },
                )))
            }
            "ReplaceSurface::Cone"
            | "cadio_model::commands::ReplaceSurface::Cone"
            | "cadio_design::ReplaceSurface::Cone" => {
                let (ap_v, ap_span) = field_vals
                    .get("apex")
                    .ok_or_else(|| self.source.err(span, "ReplaceSurface::Cone missing `apex`"))?;
                let apex = expect_vec3(ap_v, *ap_span, self.source)?;
                let (ax_v, ax_span) = field_vals
                    .get("axis")
                    .ok_or_else(|| self.source.err(span, "ReplaceSurface::Cone missing `axis`"))?;
                let axis = expect_vec3(ax_v, *ax_span, self.source)?;
                let (sl_v, sl_span) = field_vals.get("slope").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cone missing `slope`")
                })?;
                let slope = expect_scalar(sl_v, *sl_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Cone { apex, axis, slope },
                )))
            }
            "ReplaceSurface::Sphere"
            | "cadio_model::commands::ReplaceSurface::Sphere"
            | "cadio_design::ReplaceSurface::Sphere" => {
                let (c_v, c_span) = field_vals.get("centre").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Sphere missing `centre`")
                })?;
                let centre = expect_vec3(c_v, *c_span, self.source)?;
                let (r_v, r_span) = field_vals.get("radius").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Sphere missing `radius`")
                })?;
                let radius = expect_scalar(r_v, *r_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Sphere { centre, radius },
                )))
            }
            "ReplaceFaceParams" | "cadio_model::commands::ReplaceFaceParams" => {
                self.eval_replace_face_params(&field_vals, span, has_default_rest, active_loop)
            }
            "DeleteFacesParams" | "cadio_model::commands::DeleteFacesParams" => {
                self.eval_delete_faces_params(&field_vals, span, has_default_rest)
            }
            "DefeatureParams" | "cadio_model::commands::DefeatureParams" => {
                self.eval_defeature_params(&field_vals, span, has_default_rest, active_loop)
            }
            "HealParams" | "cadio_model::commands::HealParams" => {
                self.eval_heal_params(&field_vals, span, has_default_rest, active_loop)
            }
            "ArcTarget::ProjectedCircle" | "cadio_design::ArcTarget::ProjectedCircle" => {
                let (idx_val, idx_span) = field_vals
                    .get("index")
                    .ok_or_else(|| self.source.err(span, "ProjectedCircle missing `index`"))?;
                let index = expect_usize(idx_val, *idx_span, self.source)?;
                let (ctr_val, ctr_span) = field_vals
                    .get("center")
                    .ok_or_else(|| self.source.err(span, "ProjectedCircle missing `center`"))?;
                let [x, y] = expect_point2(ctr_val, *ctr_span, self.source)?;
                Ok(Value::ArcTarget(TrackedArcTarget::ProjectedCircle {
                    index,
                    x,
                    y,
                }))
            }
            "Rule::MinWallWithin" | "cadio_design::Rule::MinWallWithin" => {
                let (b_val, b_span) = field_vals
                    .get("bound")
                    .ok_or_else(|| self.source.err(span, "MinWallWithin missing `bound`"))?;
                let bound = expect_mm_length(b_val, *b_span, self.source)?;
                let (a_val, a_span) = field_vals
                    .get("allowance")
                    .ok_or_else(|| self.source.err(span, "MinWallWithin missing `allowance`"))?;
                let allowance = expect_mm_length(a_val, *a_span, self.source)?;
                Ok(Value::Rule(Rule::MinWallWithin {
                    bound: mm(bound.value),
                    allowance: mm(allowance.value),
                }))
            }
            "Rule::Mass" | "cadio_design::Rule::Mass" => {
                let (m_val, m_span) = field_vals
                    .get("max_grams")
                    .ok_or_else(|| self.source.err(span, "Rule::Mass missing `max_grams`"))?;
                let max_grams = expect_scalar(m_val, *m_span, self.source)?;
                let density = match field_vals.get("density") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_scalar(inner, *fspan, self.source)?.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`density` must be `Option<f64>`"));
                    }
                };
                Ok(Value::Rule(Rule::Mass {
                    max_grams: max_grams.value,
                    density,
                }))
            }
            "Rule::Envelope" | "cadio_design::Rule::Envelope" => {
                let (w_val, w_span) = field_vals
                    .get("within")
                    .ok_or_else(|| self.source.err(span, "Rule::Envelope missing `within`"))?;
                let Value::Array(items) = w_val else {
                    return Err(self
                        .source
                        .err(*w_span, "`within` must be `[Length<Millimetre>; 3]`"));
                };
                if items.len() != 3 {
                    return Err(self.source.err(*w_span, "`within` must have 3 elements"));
                }
                let x = expect_mm_length(&items[0], *w_span, self.source)?;
                let y = expect_mm_length(&items[1], *w_span, self.source)?;
                let z = expect_mm_length(&items[2], *w_span, self.source)?;
                Ok(Value::Rule(Rule::Envelope {
                    within: [mm(x.value), mm(y.value), mm(z.value)],
                }))
            }
            _ => match strip_mate_prefix(&name) {
                "TopologyAnchor" => {
                    let (ent_v, ent_span) = field_vals
                        .get("entity")
                        .ok_or_else(|| self.source.err(span, "TopologyAnchor missing `entity`"))?;
                    let entity = expect_str(ent_v, *ent_span, self.source)?;
                    let (orig_v, orig_span) = field_vals
                        .get("origin")
                        .ok_or_else(|| self.source.err(span, "TopologyAnchor missing `origin`"))?;
                    let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                    let (norm_v, norm_span) = field_vals
                        .get("normal")
                        .ok_or_else(|| self.source.err(span, "TopologyAnchor missing `normal`"))?;
                    let normal = expect_vec3(norm_v, *norm_span, self.source)?;
                    let (ref_v, ref_span) = field_vals.get("ref_axis").ok_or_else(|| {
                        self.source.err(span, "TopologyAnchor missing `ref_axis`")
                    })?;
                    let ref_axis = expect_vec3(ref_v, *ref_span, self.source)?;
                    let label = match field_vals.get("label") {
                        Some((v, fspan)) => expect_str(v, *fspan, self.source)?,
                        None => String::new(),
                    };
                    Ok(Value::TopologyAnchor(Box::new(
                        TrackedTopologyAnchor::from_tracked(
                            entity, origin, normal, ref_axis, label,
                        ),
                    )))
                }
                "MateKind::Distance" => {
                    let (v, fspan) = field_vals.get("value").ok_or_else(|| {
                        self.source.err(span, "MateKind::Distance missing `value`")
                    })?;
                    let value = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Distance { value }))
                }
                "MateKind::Angle" => {
                    let (v, fspan) = field_vals.get("degrees").ok_or_else(|| {
                        self.source.err(span, "MateKind::Angle missing `degrees`")
                    })?;
                    let degrees = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Angle { degrees }))
                }
                "MateKind::Revolute" => {
                    let (v, fspan) = field_vals.get("angle").ok_or_else(|| {
                        self.source.err(span, "MateKind::Revolute missing `angle`")
                    })?;
                    let angle = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Revolute { angle }))
                }
                "MateKind::Slider" => {
                    let (v, fspan) = field_vals.get("offset").ok_or_else(|| {
                        self.source.err(span, "MateKind::Slider missing `offset`")
                    })?;
                    let offset = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Slider { offset }))
                }
                "MateKind::Fastened" => {
                    let (off_v, off_span) = field_vals.get("offset").ok_or_else(|| {
                        self.source.err(span, "MateKind::Fastened missing `offset`")
                    })?;
                    let offset = expect_vec3(off_v, *off_span, self.source)?;
                    let (ang_v, ang_span) = field_vals.get("angles").ok_or_else(|| {
                        self.source.err(span, "MateKind::Fastened missing `angles`")
                    })?;
                    let angles = expect_vec3(ang_v, *ang_span, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Fastened {
                        offset: Box::new(offset),
                        angles: Box::new(angles),
                    }))
                }
                "WeldCallout"
                | "cadio_model::WeldCallout"
                | "cadio_design::WeldCallout"
                | "cadio_model::weldment::WeldCallout" => {
                    self.eval_weld_callout_struct(field_vals, span)
                }
                _ => {
                    if let Some(val) = self.eval_user_struct_literal(&name, field_vals, span)? {
                        Ok(val)
                    } else {
                        Err(self
                            .source
                            .err(span, format!("unsupported struct literal `{name}`")))
                    }
                }
            },
        }
    }
}
