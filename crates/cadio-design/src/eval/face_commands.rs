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
}
