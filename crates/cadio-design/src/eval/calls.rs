use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_call(&mut self, c: &syn::ExprCall) -> Result<Value, DslEvalError> {
        let syn::Expr::Path(func_path) = c.func.as_ref() else {
            return Err(self
                .source
                .err(c.func.span(), "only named function calls are supported"));
        };
        let fn_name = path_string(&func_path.path);
        let span = c.span();
        let line = self.source.line_col(span).0;

        let mut args = Vec::with_capacity(c.args.len());
        for arg in &c.args {
            args.push(self.eval_expr(arg)?);
        }

        match fn_name.as_str() {
            "Part::new" | "cadio_design::Part::new" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                DocumentId::new(&name).map_err(|err| {
                    self.source.err(
                        c.args[0].span(),
                        format!("invalid part name `{name}`: {err}"),
                    )
                })?;
                Ok(Value::Part(TrackedPart {
                    part: Part::new(name),
                    feature_metas: Vec::new(),
                    explicit_binds: Vec::new(),
                }))
            }
            "faces" | "cadio_design::faces" | "cadio_design::selector::faces" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::FaceQuery(TrackedFaceQuery::new(faces())))
            }
            "edges" | "cadio_design::edges" | "cadio_design::selector::edges" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::EdgeQuery(TrackedEdgeQuery::new(edges())))
            }
            "Assembly::new" | "cadio_design::Assembly::new" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                if name.trim().is_empty() || name.contains('/') {
                    return Err(self
                        .source
                        .err(c.args[0].span(), format!("invalid assembly name `{name}`")));
                }
                Ok(Value::Assembly(TrackedAssembly {
                    assembly: Assembly::new(&name),
                    occurrence_metas: Vec::new(),
                    fit_metas: Vec::new(),
                    mate_metas: Vec::new(),
                }))
            }
            "TopologyAnchor::new"
            | "cadio_design::TopologyAnchor::new"
            | "cadio_model::TopologyAnchor::new"
            | "cadio_model::mate::TopologyAnchor::new" => {
                check_arity(&fn_name, &args, 5, span, self.source)?;
                let entity = expect_str(&args[0], c.args[0].span(), self.source)?;
                let origin = expect_vec3(&args[1], c.args[1].span(), self.source)?;
                let normal = expect_vec3(&args[2], c.args[2].span(), self.source)?;
                let ref_axis = expect_vec3(&args[3], c.args[3].span(), self.source)?;
                let label = expect_str(&args[4], c.args[4].span(), self.source)?;
                Ok(Value::TopologyAnchor(Box::new(
                    TrackedTopologyAnchor::from_tracked(entity, origin, normal, ref_axis, label),
                )))
            }
            "Point3::new" | "cadio_model::Point3::new" | "cadio_model::geometry::Point3::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let y = expect_scalar(&args[1], c.args[1].span(), self.source)?;
                let z = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Point3([x, y, z]))
            }
            "Vector3::new"
            | "cadio_model::Vector3::new"
            | "cadio_model::geometry::Vector3::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let y = expect_scalar(&args[1], c.args[1].span(), self.source)?;
                let z = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Vector3([x, y, z]))
            }
            "Plane::xy" | "cadio_model::Plane::xy" | "cadio_model::plane::Plane::xy" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::ModelPlane(TrackedModelPlane::xy(
                    line,
                    self.active_loop(),
                )))
            }
            "Plane::new" | "cadio_model::Plane::new" | "cadio_model::plane::Plane::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let origin = expect_point3(&args[0], c.args[0].span(), self.source)?;
                let normal = expect_vector3(&args[1], c.args[1].span(), self.source)?;
                let x_axis = expect_vector3(&args[2], c.args[2].span(), self.source)?;
                let plane = cadio_model::Plane::new(
                    cadio_model::Point3::new(origin[0].value, origin[1].value, origin[2].value),
                    cadio_model::Vector3::new(normal[0].value, normal[1].value, normal[2].value),
                    cadio_model::Vector3::new(x_axis[0].value, x_axis[1].value, x_axis[2].value),
                );
                Ok(Value::ModelPlane(TrackedModelPlane {
                    plane,
                    origin,
                    normal,
                }))
            }
            "Sketch::on" | "cadio_design::Sketch::on" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let plane = expect_plane(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Sketch(empty_sketch(plane, line)))
            }
            "Sketch::on_datum" | "cadio_design::Sketch::on_datum" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let datum = expect_str(&args[0], c.args[0].span(), self.source)?;
                let mut sk = empty_sketch(Plane::XY, line);
                sk.datum_plane = Some(datum);
                Ok(Value::Sketch(sk))
            }
            "Sketch::xy" | "cadio_design::Sketch::xy" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Sketch(empty_sketch(Plane::XY, line)))
            }
            "Sketch::xz" | "cadio_design::Sketch::xz" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Sketch(empty_sketch(Plane::XZ, line)))
            }
            "Sketch::yz" | "cadio_design::Sketch::yz" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Sketch(empty_sketch(Plane::YZ, line)))
            }
            "Placement::origin" | "cadio_design::Placement::origin" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Placement(TrackedPlacement::origin_at(
                    line,
                    self.active_loop(),
                )))
            }
            "Placement::at" | "cadio_design::Placement::at" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                let y = expect_mm_length(&args[1], c.args[1].span(), self.source)?;
                let z = expect_mm_length(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Placement(TrackedPlacement {
                    placement: Placement::at(mm(x.value), mm(y.value), mm(z.value)),
                    x,
                    y,
                    z,
                    spin: TrackedScalar::implicit(
                        0.0,
                        "implicit spin (0.0)",
                        line,
                        self.active_loop(),
                    ),
                    tilt: TrackedScalar::implicit(
                        0.0,
                        "implicit tilt (0.0)",
                        line,
                        self.active_loop(),
                    ),
                    roll: TrackedScalar::implicit(
                        0.0,
                        "implicit roll (0.0)",
                        line,
                        self.active_loop(),
                    ),
                }))
            }
            "ArcTarget::sketch_arc"
            | "ArcTarget::SketchArc"
            | "cadio_design::ArcTarget::sketch_arc"
            | "cadio_design::ArcTarget::SketchArc" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let seg = expect_usize(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::ArcTarget(TrackedArcTarget::SketchArc(seg)))
            }
            "ArcTarget::projected_circle" | "cadio_design::ArcTarget::projected_circle" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let index = expect_usize(&args[0], c.args[0].span(), self.source)?;
                let [x, y] = expect_point2(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::ArcTarget(TrackedArcTarget::ProjectedCircle {
                    index,
                    x,
                    y,
                }))
            }
            "Rule::MinWall" | "cadio_design::Rule::MinWall" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let len = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Rule(Rule::MinWall(mm(len.value))))
            }
            "Rule::min_wall" | "cadio_design::Rule::min_wall" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let bound = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                let allowance = expect_mm_length(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::Rule(Rule::min_wall(
                    mm(bound.value),
                    mm(allowance.value),
                )))
            }
            "Rule::envelope" | "cadio_design::Rule::envelope" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                let y = expect_mm_length(&args[1], c.args[1].span(), self.source)?;
                let z = expect_mm_length(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Rule(Rule::envelope(
                    mm(x.value),
                    mm(y.value),
                    mm(z.value),
                )))
            }
            "mm" | "cadio_design::mm" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(s))
            }
            "centimetres" | "cadio_design::centimetres" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(self.scale_scalar(s, 10.0, span)))
            }
            "metres" | "cadio_design::metres" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(self.scale_scalar(s, 1000.0, span)))
            }
            "inches" | "cadio_design::inches" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(self.scale_scalar(s, 25.4, span)))
            }
            "body_command" | "cadio_design::body_command" => {
                check_arity(&fn_name, &args, 4, span, self.source)?;
                let w = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let h = expect_scalar(&args[1], c.args[1].span(), self.source)?;
                let b = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                let a = expect_scalar(&args[3], c.args[3].span(), self.source)?;
                let cmd = Command::CreateBody(CreateBodyParams {
                    width: w.value,
                    height: h.value,
                    below: b.value,
                    above: a.value,
                    name: None,
                    plane: None,
                });
                let fields = [("width", w), ("height", h), ("below", b), ("above", a)]
                    .into_iter()
                    .map(|(k, s)| FieldRecordEntry {
                        json_key: k.to_owned(),
                        ownership: s.to_ownership(self.active_loop(), k),
                        binding_expr: s.as_binding_expr(),
                    })
                    .collect();
                Ok(Value::Command(TrackedCommand {
                    command: cmd,
                    fields,
                }))
            }
            "Command::CreateBody" | "cadio_model::commands::Command::CreateBody" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::CreateProfile" | "cadio_model::commands::Command::CreateProfile" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Boolean" | "cadio_model::commands::Command::Boolean" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Fillet" | "cadio_model::commands::Command::Fillet" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Dimension" | "cadio_model::commands::Command::Dimension" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Shell" | "cadio_model::commands::Command::Shell" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::DatumPlane" | "cadio_model::commands::Command::DatumPlane" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::DatumAxis" | "cadio_model::commands::Command::DatumAxis" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Chamfer" | "cadio_model::commands::Command::Chamfer" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::FilletVariable" | "cadio_model::commands::Command::FilletVariable" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Partition" | "cadio_model::commands::Command::Partition" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Draft" | "cadio_model::commands::Command::Draft" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Sweep" | "cadio_model::commands::Command::Sweep" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Loft" | "cadio_model::commands::Command::Loft" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::OffsetFaces" | "cadio_model::commands::Command::OffsetFaces" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::MoveFaces" | "cadio_model::commands::Command::MoveFaces" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::ReplaceFace" | "cadio_model::commands::Command::ReplaceFace" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::DeleteFaces" | "cadio_model::commands::Command::DeleteFaces" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Defeature" | "cadio_model::commands::Command::Defeature" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Heal" | "cadio_model::commands::Command::Heal" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "FilletParams::new" | "cadio_model::commands::FilletParams::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let id = expect_str(&args[0], c.args[0].span(), self.source)?;
                let edges = match &args[1] {
                    Value::Option(None) => None,
                    Value::Option(Some(inner)) => {
                        Some(expect_usize_list(inner, c.args[1].span(), self.source)?)
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(c.args[1].span(), "expected `Option<Vec<usize>>`"));
                    }
                };
                let radius = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                let fields = self.scalar_fields(&[("radius", radius.clone())], self.active_loop());
                Ok(Value::Command(TrackedCommand {
                    command: Command::Fillet(FilletParams::new(id, edges, radius.value)),
                    fields,
                }))
            }
            "LoftSection::feature" | "cadio_design::LoftSection::feature" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let feat = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LoftSection(Box::new(TrackedLoftSection {
                    feature: Some(feat),
                    points: None,
                    arcs: Vec::new(),
                    holes: Vec::new(),
                    plane: None,
                    at: None,
                    unit: None,
                })))
            }
            "LoftSection::points" | "cadio_design::LoftSection::points" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let pts = expect_point2_list(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LoftSection(Box::new(TrackedLoftSection {
                    feature: None,
                    points: Some(pts),
                    arcs: Vec::new(),
                    holes: Vec::new(),
                    plane: None,
                    at: None,
                    unit: None,
                })))
            }
            "PlaneRef::Named"
            | "cadio_model::commands::PlaneRef::Named"
            | "cadio_design::PlaneRef::Named" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::PlaneRef(TrackedPlaneRef::Named(name)))
            }
            "PlaneRef::Explicit"
            | "cadio_model::commands::PlaneRef::Explicit"
            | "cadio_design::PlaneRef::Explicit" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let pr = expect_plane_ref(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::PlaneRef(pr))
            }
            "DirectionRef::Named"
            | "cadio_model::commands::DirectionRef::Named"
            | "cadio_design::DirectionRef::Named" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::DirectionRef(TrackedDirectionRef::Named(name)))
            }
            "DirectionRef::Vector"
            | "cadio_model::commands::DirectionRef::Vector"
            | "cadio_design::DirectionRef::Vector" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let vec = expect_vec3(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::DirectionRef(TrackedDirectionRef::Vector(vec)))
            }
            "SweepPath::Text" | "cadio_model::commands::SweepPath::Text" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let text = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::SweepPath(TrackedSweepPath::Text(text)))
            }
            "SweepPath::Points" | "cadio_model::commands::SweepPath::Points" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let pts = expect_vec3_list(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::SweepPath(TrackedSweepPath::Points(pts)))
            }
            "SweepPath::Curve" | "cadio_model::commands::SweepPath::Curve" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let curve = expect_sweep_curve(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::SweepPath(TrackedSweepPath::Curve(Box::new(curve))))
            }
            "SweepOptions::new"
            | "cadio_design::SweepOptions::new"
            | "SweepOptions::default"
            | "cadio_design::SweepOptions::default" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::SweepOptions(TrackedSweepOptions::default_at(
                    line,
                    self.active_loop(),
                )))
            }
            "Some" | "Option::Some" | "std::option::Option::Some" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(Value::Option(Some(Box::new(
                    args.into_iter().next().expect("arity 1"),
                ))))
            }
            "Box::new" | "std::boxed::Box::new" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Ok" | "Result::Ok" | "std::result::Result::Ok" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Err" | "Result::Err" | "std::result::Result::Err" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let msg = match &args[0] {
                    Value::Str(s) => s.clone(),
                    _ => "design returned `Err(...)`".to_owned(),
                };
                Err(self.source.err(span, msg))
            }
            "Vec::new" | "std::vec::Vec::new" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Array(Vec::new()))
            }
            "Default::default"
            | "std::default::Default::default"
            | "CreateBodyParams::default"
            | "BooleanParams::default"
            | "FilletParams::default"
            | "DatumPlaneParams::default"
            | "DatumAxisParams::default"
            | "ChamferParams::default"
            | "FilletVariableParams::default"
            | "SweepParams::default"
            | "LoftSectionSpec::default"
            | "LoftParams::default" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::DefaultMarker)
            }
            "f64::from" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                match &args[0] {
                    Value::Int {
                        value, from_loop, ..
                    } => {
                        let expr_text = self.source.slice(span).trim().to_owned();
                        Ok(Value::Scalar(TrackedScalar {
                            value: clean_zero(*value as f64),
                            origin: match self.active_loop().or(*from_loop) {
                                Some(loop_line) => ScalarOrigin::Loop {
                                    loop_line,
                                    expr: expr_text,
                                },
                                None => ScalarOrigin::Formula {
                                    expr: expr_text,
                                    line,
                                },
                            },
                            model_expr: if from_loop.is_some() {
                                None
                            } else {
                                Some(fmt_rust_float(*value as f64))
                            },
                            refs_param: false,
                        }))
                    }
                    Value::Scalar(s) => Ok(Value::Scalar(s.clone())),
                    _ => Err(self
                        .source
                        .err(c.args[0].span(), "`f64::from` expects a numeric value")),
                }
            }
            other => {
                let short = other.strip_prefix("f64::").unwrap_or(other);
                if let Some(res) = self.try_eval_math_fn(short, &args, &c.args, span)? {
                    return Ok(res);
                }
                Err(self
                    .source
                    .err(span, format!("unsupported function call `{fn_name}`")))
            }
        }
    }

    fn try_eval_math_fn(
        &self,
        name: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();

        let (expected, model_fn) = match name {
            "abs" => (1, "abs"),
            "sqrt" => (1, "sqrt"),
            "sin" => (1, "sin"),
            "cos" => (1, "cos"),
            "tan" => (1, "tan"),
            "asin" => (1, "asin"),
            "acos" => (1, "acos"),
            "atan" => (1, "atan"),
            "floor" => (1, "floor"),
            "ceil" => (1, "ceil"),
            "round" => (1, "round"),
            "to_radians" | "to_rad" => (1, "to_rad"),
            "to_degrees" | "to_deg" => (1, "to_deg"),
            "min" => (2, "min"),
            "max" => (2, "max"),
            "atan2" => (2, "atan2"),
            "powf" | "pow" => (2, "pow"),
            "powi" => (2, "pow"),
            _ => return Ok(None),
        };

        check_arity(name, args, expected, span, self.source)?;

        if expected == 1 {
            let x = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
            let val = match name {
                "abs" => x.value.abs(),
                "sqrt" => x.value.sqrt(),
                "sin" => x.value.sin(),
                "cos" => x.value.cos(),
                "tan" => x.value.tan(),
                "asin" => x.value.asin(),
                "acos" => x.value.acos(),
                "atan" => x.value.atan(),
                "floor" => x.value.floor(),
                "ceil" => x.value.ceil(),
                "round" => x.value.round(),
                "to_radians" | "to_rad" => x.value.to_radians(),
                "to_degrees" | "to_deg" => x.value.to_degrees(),
                _ => unreachable!(),
            };
            if !val.is_finite() {
                return Err(self
                    .source
                    .err(span, format!("`{name}` evaluated to a non-finite value")));
            }
            let model_expr = x.model_expr.as_deref().map(|a| format!("{model_fn}({a})"));
            return Ok(Some(Value::Scalar(TrackedScalar {
                value: clean_zero(val),
                origin: self.formula_or_loop(expr_text, line),
                model_expr,
                refs_param: x.refs_param,
            })));
        }

        let a = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
        let (b_val, b_model, b_refs) = if name == "powi" {
            match &args[1] {
                Value::Int {
                    value, from_loop, ..
                } => (
                    *value as f64,
                    if from_loop.is_some() {
                        None
                    } else {
                        Some(value.to_string())
                    },
                    false,
                ),
                _ => {
                    return Err(self
                        .source
                        .err(arg_exprs[1].span(), "`powi` exponent must be an integer"));
                }
            }
        } else {
            let b = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
            (b.value, b.model_expr, b.refs_param)
        };

        let val = match name {
            "min" => a.value.min(b_val),
            "max" => a.value.max(b_val),
            "atan2" => a.value.atan2(b_val),
            "powf" | "pow" => a.value.powf(b_val),
            "powi" => a.value.powi(b_val as i32),
            _ => unreachable!(),
        };
        if !val.is_finite() {
            return Err(self
                .source
                .err(span, format!("`{name}` evaluated to a non-finite value")));
        }
        let model_expr = match (a.model_expr.as_deref(), b_model.as_deref()) {
            (Some(la), Some(rb)) => Some(format!("{model_fn}({la}, {rb})")),
            _ => None,
        };
        Ok(Some(Value::Scalar(TrackedScalar {
            value: clean_zero(val),
            origin: self.formula_or_loop(expr_text, line),
            model_expr,
            refs_param: a.refs_param || b_refs,
        })))
    }
}
