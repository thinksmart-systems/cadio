use super::*;

impl EvalCtx<'_> {
    #[inline(never)]
    pub(super) fn eval_call(&mut self, c: &syn::ExprCall) -> Result<Value, DslEvalError> {
        let syn::Expr::Path(func_path) = c.func.as_ref() else {
            return Err(self
                .source
                .err(c.func.span(), "only named function calls are supported"));
        };
        let fn_name = path_string(&func_path.path);
        let span = c.span();
        let line = self.source.line_col(span).0;

        if matches!(
            fn_name.as_str(),
            "Part::build" | "cadio_design::Part::build"
        ) {
            return self.eval_part_build(c);
        }
        if matches!(
            fn_name.as_str(),
            "Weldment::build" | "cadio_design::Weldment::build"
        ) {
            return self.eval_weldment_build(c);
        }
        if matches!(
            fn_name.as_str(),
            "Assembly::build"
                | "cadio_design::Assembly::build"
                | "Assembly::try_build"
                | "cadio_design::Assembly::try_build"
        ) {
            return self.eval_assembly_build(c);
        }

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
                    tracked_anchors: BTreeMap::new(),
                }))
            }
            "SheetMetal::base_flange"
            | "cadio_design::SheetMetal::base_flange"
            | "cadio_design::sheet_metal::SheetMetal::base_flange" => {
                self.eval_sheet_metal_base_flange(&args, &c.args, line, span)
            }
            "SheetMetal::base_polygon"
            | "cadio_design::SheetMetal::base_polygon"
            | "cadio_design::sheet_metal::SheetMetal::base_polygon" => {
                self.eval_sheet_metal_base_polygon(&args, &c.args, line, span)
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
                    tracked_anchors: BTreeMap::new(),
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
            "Sketch3D::new"
            | "cadio_design::Sketch3D::new"
            | "cadio_design::sketch3d::Sketch3D::new" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Sketch3D(Box::new(crate::Sketch3D::new())))
            }
            "Sketch3DRef::new"
            | "cadio_design::Sketch3DRef::new"
            | "cadio_design::sketch3d::Sketch3DRef::new" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let id = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Sketch3DRef(crate::Sketch3DRef::new(id)))
            }
            "Axis3D::direction"
            | "cadio_design::Axis3D::direction"
            | "cadio_model::Axis3D::direction" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let dir = expect_vec3(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Axis3D(cadio_model::Axis3D::direction([
                    dir[0].value,
                    dir[1].value,
                    dir[2].value,
                ])))
            }
            "Placement::origin" | "cadio_design::Placement::origin" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Placement(Box::new(TrackedPlacement::origin_at(
                    line,
                    self.active_loop(),
                ))))
            }
            "Placement::at" | "cadio_design::Placement::at" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let y = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                let z = expect_into_mm(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Placement(Box::new(TrackedPlacement {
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
                })))
            }
            "Placement::at_x" | "cadio_design::Placement::at_x" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let x = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let active_loop = self.active_loop();
                Ok(Value::Placement(Box::new(TrackedPlacement {
                    placement: Placement::at_x(mm(x.value)),
                    x,
                    y: TrackedScalar::implicit(0.0, "implicit y (0.0)", line, active_loop),
                    z: TrackedScalar::implicit(0.0, "implicit z (0.0)", line, active_loop),
                    spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
                    tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
                    roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
                })))
            }
            "Placement::at_y" | "cadio_design::Placement::at_y" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let y = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let active_loop = self.active_loop();
                Ok(Value::Placement(Box::new(TrackedPlacement {
                    placement: Placement::at_y(mm(y.value)),
                    x: TrackedScalar::implicit(0.0, "implicit x (0.0)", line, active_loop),
                    y,
                    z: TrackedScalar::implicit(0.0, "implicit z (0.0)", line, active_loop),
                    spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
                    tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
                    roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
                })))
            }
            "Placement::at_z" | "cadio_design::Placement::at_z" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let z = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let active_loop = self.active_loop();
                Ok(Value::Placement(Box::new(TrackedPlacement {
                    placement: Placement::at_z(mm(z.value)),
                    x: TrackedScalar::implicit(0.0, "implicit x (0.0)", line, active_loop),
                    y: TrackedScalar::implicit(0.0, "implicit y (0.0)", line, active_loop),
                    z,
                    spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
                    tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
                    roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
                })))
            }
            "Placement::at_xy" | "cadio_design::Placement::at_xy" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let x = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let y = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                let active_loop = self.active_loop();
                Ok(Value::Placement(Box::new(TrackedPlacement {
                    placement: Placement::at_xy(mm(x.value), mm(y.value)),
                    x,
                    y,
                    z: TrackedScalar::implicit(0.0, "implicit z (0.0)", line, active_loop),
                    spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
                    tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
                    roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
                })))
            }
            "Placement::polar" | "cadio_design::Placement::polar" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let r = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let a = expect_into_deg(&args[1], c.args[1].span(), self.source)?;
                let z = expect_into_mm(&args[2], c.args[2].span(), self.source)?;
                let active_loop = self.active_loop();
                let (sa, ca) = a.value.to_radians().sin_cos();
                let x_val = clean_zero(r.value * ca);
                let y_val = clean_zero(r.value * sa);
                let expr_text = self.source.slice(span).trim().to_owned();
                let x_model = match (&r.model_expr, &a.model_expr) {
                    (Some(rm), Some(am)) => Some(format!("({rm}) * cos(to_rad({am}))")),
                    _ => None,
                };
                let y_model = match (&r.model_expr, &a.model_expr) {
                    (Some(rm), Some(am)) => Some(format!("({rm}) * sin(to_rad({am}))")),
                    _ => None,
                };
                let refs_xy = r.refs_param || a.refs_param;
                let x = TrackedScalar {
                    value: x_val,
                    origin: self.formula_or_loop(format!("{expr_text}.x"), line),
                    model_expr: x_model,
                    refs_param: refs_xy,
                };
                let y = TrackedScalar {
                    value: y_val,
                    origin: self.formula_or_loop(format!("{expr_text}.y"), line),
                    model_expr: y_model,
                    refs_param: refs_xy,
                };
                Ok(Value::Placement(Box::new(TrackedPlacement {
                    placement: Placement::at(mm(x_val), mm(y_val), mm(z.value)),
                    x,
                    y,
                    z,
                    spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
                    tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
                    roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
                })))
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
            "Rule::max_overhang" | "cadio_design::Rule::max_overhang" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let limit_deg = expect_into_deg(&args[0], c.args[0].span(), self.source)?;
                let build_axis =
                    arguments::expect_signed_axis(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::Rule(Rule::max_overhang(limit_deg.value, build_axis)))
            }
            "Rule::print_clearance" | "cadio_design::Rule::print_clearance" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let process = arguments::expect_process(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Rule(Rule::print_clearance(process)))
            }
            "Rule::min_internal_fillet" | "cadio_design::Rule::min_internal_fillet" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let min_radius = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                let tool_axis =
                    arguments::expect_signed_axis(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::Rule(Rule::min_internal_fillet(
                    mm(min_radius.value),
                    tool_axis,
                )))
            }
            "Rule::no_undercuts" | "cadio_design::Rule::no_undercuts" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let tool_axes =
                    arguments::expect_signed_axes(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Rule(Rule::no_undercuts(tool_axes)))
            }
            "Rule::max_pocket_aspect_ratio" | "cadio_design::Rule::max_pocket_aspect_ratio" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let max_ratio = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let tool_axis =
                    arguments::expect_signed_axis(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::Rule(Rule::max_pocket_aspect_ratio(
                    max_ratio.value,
                    tool_axis,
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
            "deg" | "cadio_design::deg" | "Angle::degrees" | "cadio_design::Angle::degrees" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::AngleDeg(s))
            }
            "rad" | "cadio_design::rad" | "Angle::radians" | "cadio_design::Angle::radians" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let factor = 180.0 / std::f64::consts::PI;
                let deg_val = clean_zero(s.value.to_degrees());
                let expr_text = self.source.slice(span).trim().to_owned();
                let model_expr = s.model_expr.as_deref().map(|a| format!("to_deg({a})"));
                Ok(Value::AngleDeg(TrackedScalar {
                    value: if deg_val.is_finite() {
                        deg_val
                    } else {
                        clean_zero(s.value * factor)
                    },
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: s.refs_param,
                }))
            }
            "Material::Custom"
            | "cadio_design::Material::Custom"
            | "cadio_design::material::Material::Custom" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Material(name))
            }
            "Profile::circle" | "cadio_design::Profile::circle" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let r = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::CircleProfile(r))
            }
            "Profile::annulus" | "cadio_design::Profile::annulus" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let outer = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let inner = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::AnnulusProfile { outer, inner })
            }
            "Profile::from_svg" | "cadio_design::Profile::from_svg" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let _path = expect_str(&args[0], c.args[0].span(), self.source)?;
                #[cfg(feature = "std-fs")]
                {
                    let profile = crate::outline::Profile::from_svg(&_path)
                        .map_err(|err| self.source.err(span, err.to_string()))?;
                    Ok(Value::ImportedProfile(Box::new(profile)))
                }
                #[cfg(not(feature = "std-fs"))]
                Err(self.source.err(
                    span,
                    "Profile::from_svg requires the `std-fs` feature; use Profile::from_svg_str in pure/WASM builds",
                ))
            }
            "Profile::from_svg_str" | "cadio_design::Profile::from_svg_str" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let svg = expect_str(&args[0], c.args[0].span(), self.source)?;
                let profile = crate::outline::Profile::from_svg_str(&svg)
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                Ok(Value::ImportedProfile(Box::new(profile)))
            }
            "Profile::from_dxf" | "cadio_design::Profile::from_dxf" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let _path = expect_str(&args[0], c.args[0].span(), self.source)?;
                #[cfg(feature = "std-fs")]
                {
                    let profile = crate::outline::Profile::from_dxf(&_path)
                        .map_err(|err| self.source.err(span, err.to_string()))?;
                    Ok(Value::ImportedProfile(Box::new(profile)))
                }
                #[cfg(not(feature = "std-fs"))]
                Err(self.source.err(
                    span,
                    "Profile::from_dxf requires the `std-fs` feature; use Profile::from_dxf_str in pure/WASM builds",
                ))
            }
            "Profile::from_dxf_str" | "cadio_design::Profile::from_dxf_str" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let dxf = expect_str(&args[0], c.args[0].span(), self.source)?;
                let profile = crate::outline::Profile::from_dxf_str(&dxf)
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                Ok(Value::ImportedProfile(Box::new(profile)))
            }
            "Profile::round_tube" | "cadio_design::Profile::round_tube" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let od = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let wall = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                if !(od.value.is_finite()
                    && od.value > 0.0
                    && wall.value.is_finite()
                    && wall.value > 0.0
                    && 2.0 * wall.value < od.value)
                {
                    return Err(self.source.err(
                        span,
                        format!(
                            "Profile::round_tube requires 0 < 2*wall < od, got od={}, wall={}",
                            od.value, wall.value
                        ),
                    ));
                }
                let outer = TrackedScalar {
                    value: od.value * 0.5,
                    origin: self.formula_or_loop("od * 0.5".to_owned(), line),
                    model_expr: od.model_expr.as_deref().map(|e| format!("(({e}) * 0.5)")),
                    refs_param: od.refs_param,
                };
                let inner = TrackedScalar {
                    value: od.value * 0.5 - wall.value,
                    origin: self.formula_or_loop("od * 0.5 - wall".to_owned(), line),
                    model_expr: match (od.model_expr.as_deref(), wall.model_expr.as_deref()) {
                        (Some(o), Some(w)) => Some(format!("((({o}) * 0.5) - ({w}))")),
                        _ => None,
                    },
                    refs_param: od.refs_param || wall.refs_param,
                };
                Ok(Value::AnnulusProfile { outer, inner })
            }
            "Profile::square_tube" | "cadio_design::Profile::square_tube" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let size = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let wall = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                let r = expect_into_mm(&args[2], c.args[2].span(), self.source)?;
                if !(size.value > 0.0
                    && wall.value > 0.0
                    && 2.0 * wall.value < size.value
                    && r.value >= 0.0
                    && 2.0 * r.value < size.value)
                {
                    return Err(self
                        .source
                        .err(span, "invalid Profile::square_tube dimensions"));
                }
                if r.refs_param && (r.value <= 1e-9 || r.value <= wall.value + 1e-9) {
                    return Err(self.source.err(
                        span,
                        "tracked #[param] corner_radius on Profile::square_tube requires corner_radius > wall so outer and inner fillet topology stays fixed across parameter updates (use a literal corner_radius or corner_radius > wall)",
                    ));
                }
                let profile = crate::outline::Profile::square_tube(size.value, wall.value, r.value);
                let fields = self.rect_tube_bindings(&size, &size, &wall, &r, line);
                Ok(Value::OutlineProfile(TrackedOutlineProfile {
                    profile,
                    fields,
                }))
            }
            "Profile::rect_tube" | "cadio_design::Profile::rect_tube" => {
                check_arity(&fn_name, &args, 4, span, self.source)?;
                let w = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let h = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                let wall = expect_into_mm(&args[2], c.args[2].span(), self.source)?;
                let r = expect_into_mm(&args[3], c.args[3].span(), self.source)?;
                if !(w.value > 0.0
                    && h.value > 0.0
                    && wall.value > 0.0
                    && 2.0 * wall.value < w.value
                    && 2.0 * wall.value < h.value
                    && r.value >= 0.0
                    && 2.0 * r.value < w.value
                    && 2.0 * r.value < h.value)
                {
                    return Err(self
                        .source
                        .err(span, "invalid Profile::rect_tube dimensions"));
                }
                if r.refs_param && (r.value <= 1e-9 || r.value <= wall.value + 1e-9) {
                    return Err(self.source.err(
                        span,
                        "tracked #[param] corner_radius on Profile::rect_tube requires corner_radius > wall so outer and inner fillet topology stays fixed across parameter updates (use a literal corner_radius or corner_radius > wall)",
                    ));
                }
                let profile =
                    crate::outline::Profile::rect_tube(w.value, h.value, wall.value, r.value);
                let fields = self.rect_tube_bindings(&w, &h, &wall, &r, line);
                Ok(Value::OutlineProfile(TrackedOutlineProfile {
                    profile,
                    fields,
                }))
            }
            "Profile::angle_iron" | "cadio_design::Profile::angle_iron" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let a = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let b = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                let t = expect_into_mm(&args[2], c.args[2].span(), self.source)?;
                if !(a.value > 0.0
                    && b.value > 0.0
                    && t.value > 0.0
                    && t.value < a.value
                    && t.value < b.value)
                {
                    return Err(self
                        .source
                        .err(span, "invalid Profile::angle_iron dimensions"));
                }
                let profile = crate::outline::Profile::angle_iron(a.value, b.value, t.value);
                let fields = self.angle_iron_bindings(&a, &b, &t, line);
                Ok(Value::OutlineProfile(TrackedOutlineProfile {
                    profile,
                    fields,
                }))
            }
            "Profile::c_channel" | "cadio_design::Profile::c_channel" => {
                check_arity(&fn_name, &args, 4, span, self.source)?;
                let h = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let w = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                let tw = expect_into_mm(&args[2], c.args[2].span(), self.source)?;
                let tf = expect_into_mm(&args[3], c.args[3].span(), self.source)?;
                if !(h.value > 0.0
                    && w.value > 0.0
                    && tw.value > 0.0
                    && tw.value < w.value
                    && tf.value > 0.0
                    && 2.0 * tf.value < h.value)
                {
                    return Err(self
                        .source
                        .err(span, "invalid Profile::c_channel dimensions"));
                }
                let profile =
                    crate::outline::Profile::c_channel(h.value, w.value, tw.value, tf.value);
                let fields = self.c_channel_bindings(&h, &w, &tw, &tf, line);
                Ok(Value::OutlineProfile(TrackedOutlineProfile {
                    profile,
                    fields,
                }))
            }
            "Profile::i_beam" | "cadio_design::Profile::i_beam" => {
                check_arity(&fn_name, &args, 4, span, self.source)?;
                let h = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let w = expect_into_mm(&args[1], c.args[1].span(), self.source)?;
                let tw = expect_into_mm(&args[2], c.args[2].span(), self.source)?;
                let tf = expect_into_mm(&args[3], c.args[3].span(), self.source)?;
                if !(h.value > 0.0
                    && w.value > 0.0
                    && tw.value > 0.0
                    && tw.value < w.value
                    && tf.value > 0.0
                    && 2.0 * tf.value < h.value)
                {
                    return Err(self.source.err(span, "invalid Profile::i_beam dimensions"));
                }
                let profile = crate::outline::Profile::i_beam(h.value, w.value, tw.value, tf.value);
                let fields = self.i_beam_bindings(&h, &w, &tw, &tf, line);
                Ok(Value::OutlineProfile(TrackedOutlineProfile {
                    profile,
                    fields,
                }))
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
            "Command::CreateBody"
            | "cadio_model::commands::Command::CreateBody"
            | "Command::CreateProfile"
            | "cadio_model::commands::Command::CreateProfile"
            | "Command::Boolean"
            | "cadio_model::commands::Command::Boolean"
            | "Command::Fillet"
            | "cadio_model::commands::Command::Fillet"
            | "Command::Dimension"
            | "cadio_model::commands::Command::Dimension"
            | "Command::Shell"
            | "cadio_model::commands::Command::Shell"
            | "Command::DatumPlane"
            | "cadio_model::commands::Command::DatumPlane"
            | "Command::DatumAxis"
            | "cadio_model::commands::Command::DatumAxis"
            | "Command::Chamfer"
            | "cadio_model::commands::Command::Chamfer"
            | "Command::FilletVariable"
            | "cadio_model::commands::Command::FilletVariable"
            | "Command::FilletFaceToFace"
            | "cadio_model::commands::Command::FilletFaceToFace"
            | "Command::FilletVertexSetback"
            | "cadio_model::commands::Command::FilletVertexSetback"
            | "Command::Partition"
            | "cadio_model::commands::Command::Partition"
            | "Command::Draft"
            | "cadio_model::commands::Command::Draft"
            | "Command::Sweep"
            | "cadio_model::commands::Command::Sweep"
            | "Command::Loft"
            | "cadio_model::commands::Command::Loft"
            | "Command::OffsetFaces"
            | "cadio_model::commands::Command::OffsetFaces"
            | "Command::MoveFaces"
            | "cadio_model::commands::Command::MoveFaces"
            | "Command::ReplaceFace"
            | "cadio_model::commands::Command::ReplaceFace"
            | "Command::DeleteFaces"
            | "cadio_model::commands::Command::DeleteFaces"
            | "Command::Defeature"
            | "cadio_model::commands::Command::Defeature"
            | "Command::Heal"
            | "cadio_model::commands::Command::Heal" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                args.into_iter()
                    .next()
                    .ok_or_else(|| self.source.err(span, "missing argument"))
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
            "SweepCurve::nurbs"
            | "cadio_design::SweepCurve::nurbs"
            | "cadio_model::commands::SweepCurve::nurbs" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let degree = expect_usize(&args[0], c.args[0].span(), self.source)?;
                let control = expect_vec3_list(&args[1], c.args[1].span(), self.source)?;
                if degree == 0 || control.len() < degree + 1 {
                    return Err(self.source.err(
                        span,
                        format!(
                            "`SweepCurve::nurbs` requires degree >= 1 and at least {} control points, found {}",
                            degree + 1,
                            control.len()
                        ),
                    ));
                }
                let active_loop = self.active_loop();
                let weights = (0..control.len())
                    .map(|_| TrackedScalar::implicit(1.0, "nurbs_weight", line, active_loop))
                    .collect();
                let knots = crate::part::clamped_uniform_knots(degree, control.len())
                    .into_iter()
                    .map(|k| TrackedScalar::implicit(k, "nurbs_knot", line, active_loop))
                    .collect();
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Nurbs {
                    degree,
                    control,
                    weights,
                    knots,
                })))
            }
            "SweepCurve::arc_xy"
            | "cadio_design::SweepCurve::arc_xy"
            | "cadio_model::commands::SweepCurve::arc_xy" => {
                check_arity(&fn_name, &args, 4, span, self.source)?;
                let centre = expect_vec3(&args[0], c.args[0].span(), self.source)?;
                let radius = expect_scalar(&args[1], c.args[1].span(), self.source)?;
                let start = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                let span_val = expect_scalar(&args[3], c.args[3].span(), self.source)?;
                let active_loop = self.active_loop();
                let normal = [
                    TrackedScalar::implicit(0.0, "arc_xy normal x", line, active_loop),
                    TrackedScalar::implicit(0.0, "arc_xy normal y", line, active_loop),
                    TrackedScalar::implicit(1.0, "arc_xy normal z", line, active_loop),
                ];
                let x_axis = [
                    TrackedScalar::implicit(1.0, "arc_xy x_axis x", line, active_loop),
                    TrackedScalar::implicit(0.0, "arc_xy x_axis y", line, active_loop),
                    TrackedScalar::implicit(0.0, "arc_xy x_axis z", line, active_loop),
                ];
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Circle {
                    centre,
                    normal,
                    x_axis: Some(x_axis),
                    radius,
                    start,
                    span: span_val,
                })))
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
            "SweepLaw::constant"
            | "cadio_model::commands::SweepLaw::constant"
            | "cadio_design::SweepLaw::constant"
            | "SweepLaw::linear"
            | "cadio_model::commands::SweepLaw::linear"
            | "cadio_design::SweepLaw::linear"
            | "SweepLaw::smooth_step"
            | "cadio_model::commands::SweepLaw::smooth_step"
            | "cadio_design::SweepLaw::smooth_step"
            | "SweepLaw::piecewise_linear"
            | "cadio_model::commands::SweepLaw::piecewise_linear"
            | "cadio_design::SweepLaw::piecewise_linear"
            | "SweepLaw::cubic_spline"
            | "cadio_model::commands::SweepLaw::cubic_spline"
            | "cadio_design::SweepLaw::cubic_spline" => {
                self.eval_sweep_law_call(&fn_name, &args, &c.args, span)
            }
            "Some" | "Option::Some" | "std::option::Option::Some" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let arg = args
                    .into_iter()
                    .next()
                    .ok_or_else(|| self.source.err(span, "missing argument"))?;
                Ok(Value::Option(Some(Box::new(arg))))
            }
            "Box::new"
            | "std::boxed::Box::new"
            | "Ok"
            | "Result::Ok"
            | "std::result::Result::Ok" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                args.into_iter()
                    .next()
                    .ok_or_else(|| self.source.err(span, "missing argument"))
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
                            model_expr: Some(fmt_rust_float(clean_zero(*value as f64))),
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
                if let Some(res) = self.try_eval_vertical_call(other, &args, &c.args, span)? {
                    return Ok(res);
                }
                if let Some(res) = self.eval_cam_call(other, &args, &c.args, span)? {
                    return Ok(res);
                }
                if let Some(res) = self.try_eval_standard_call(other, &args, &c.args, span)? {
                    return Ok(res);
                }
                let short = other.strip_prefix("f64::").unwrap_or(other);
                if let Some(res) = self.try_eval_surfacing_call(&fn_name, &args, &c.args, span)? {
                    return Ok(res);
                }
                if let Some(res) = self.try_eval_math_fn(short, &args, &c.args, span)? {
                    return Ok(res);
                }
                if let Some(res) = self.try_eval_user_call(other, args, span)? {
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
                Value::Int { value, .. } => (*value as f64, Some(value.to_string()), false),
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

    pub(super) fn ts_mul_const(
        &self,
        a: &TrackedScalar,
        factor: f64,
        line: usize,
    ) -> TrackedScalar {
        let model_expr = a
            .model_expr
            .as_deref()
            .map(|e| format!("(({e}) * {factor})"));
        TrackedScalar {
            value: clean_zero(a.value * factor),
            origin: self.formula_or_loop(format!("scalar * {factor}"), line),
            model_expr,
            refs_param: a.refs_param,
        }
    }

    pub(super) fn ts_neg(&self, a: &TrackedScalar, line: usize) -> TrackedScalar {
        let model_expr = a.model_expr.as_deref().map(|e| format!("-({e})"));
        TrackedScalar {
            value: clean_zero(-a.value),
            origin: self.formula_or_loop("-scalar".to_owned(), line),
            model_expr,
            refs_param: a.refs_param,
        }
    }

    pub(super) fn ts_add(
        &self,
        a: &TrackedScalar,
        b: &TrackedScalar,
        line: usize,
    ) -> TrackedScalar {
        let model_expr = match (a.model_expr.as_deref(), b.model_expr.as_deref()) {
            (Some(la), Some(rb)) => Some(format!("(({la}) + ({rb}))")),
            _ => None,
        };
        TrackedScalar {
            value: clean_zero(a.value + b.value),
            origin: self.formula_or_loop("a + b".to_owned(), line),
            model_expr,
            refs_param: a.refs_param || b.refs_param,
        }
    }

    pub(super) fn ts_sub(
        &self,
        a: &TrackedScalar,
        b: &TrackedScalar,
        line: usize,
    ) -> TrackedScalar {
        let model_expr = match (a.model_expr.as_deref(), b.model_expr.as_deref()) {
            (Some(la), Some(rb)) => Some(format!("(({la}) - ({rb}))")),
            _ => None,
        };
        TrackedScalar {
            value: clean_zero(a.value - b.value),
            origin: self.formula_or_loop("a - b".to_owned(), line),
            model_expr,
            refs_param: a.refs_param || b.refs_param,
        }
    }

    fn push_point_bindings(
        out: &mut Vec<(String, TrackedScalar)>,
        prefix: &str,
        pts: &[(TrackedScalar, TrackedScalar)],
    ) {
        for (i, (x, y)) in pts.iter().enumerate() {
            if x.refs_param {
                out.push((format!("{prefix}[{i}][0]"), x.clone()));
            }
            if y.refs_param {
                out.push((format!("{prefix}[{i}][1]"), y.clone()));
            }
        }
    }

    fn rect_tube_bindings(
        &self,
        w: &TrackedScalar,
        h: &TrackedScalar,
        wall: &TrackedScalar,
        r: &TrackedScalar,
        line: usize,
    ) -> Vec<(String, TrackedScalar)> {
        if !(w.refs_param || h.refs_param || wall.refs_param || r.refs_param) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let hx = self.ts_mul_const(w, 0.5, line);
        let hy = self.ts_mul_const(h, 0.5, line);
        let neg_hx = self.ts_neg(&hx, line);
        let neg_hy = self.ts_neg(&hy, line);

        if r.value <= 1e-9 {
            let outer = vec![
                (neg_hx.clone(), neg_hy.clone()),
                (hx.clone(), neg_hy.clone()),
                (hx.clone(), hy.clone()),
                (neg_hx.clone(), hy.clone()),
            ];
            Self::push_point_bindings(&mut out, "source.params.points", &outer);
        } else {
            let cx = self.ts_sub(&hx, r, line);
            let cy = self.ts_sub(&hy, r, line);
            let neg_cx = self.ts_neg(&cx, line);
            let neg_cy = self.ts_neg(&cy, line);
            let outer = vec![
                (neg_cx.clone(), neg_hy.clone()),
                (cx.clone(), neg_hy.clone()),
                (hx.clone(), neg_cy.clone()),
                (hx.clone(), cy.clone()),
                (cx.clone(), hy.clone()),
                (neg_cx.clone(), hy.clone()),
                (neg_hx.clone(), cy.clone()),
                (neg_hx.clone(), neg_cy.clone()),
            ];
            Self::push_point_bindings(&mut out, "source.params.points", &outer);
            let k = self.ts_mul_const(r, std::f64::consts::FRAC_1_SQRT_2, line);
            let cx_p_k = self.ts_add(&cx, &k, line);
            let cy_p_k = self.ts_add(&cy, &k, line);
            let neg_cx_m_k = self.ts_neg(&cx_p_k, line);
            let neg_cy_m_k = self.ts_neg(&cy_p_k, line);
            let arcs = [
                (cx_p_k.clone(), neg_cy_m_k.clone()),
                (cx_p_k, cy_p_k.clone()),
                (neg_cx_m_k.clone(), cy_p_k),
                (neg_cx_m_k, neg_cy_m_k),
            ];
            for (i, (ax, ay)) in arcs.iter().enumerate() {
                if ax.refs_param {
                    out.push((format!("source.params.arcs[{i}].through[0]"), ax.clone()));
                }
                if ay.refs_param {
                    out.push((format!("source.params.arcs[{i}].through[1]"), ay.clone()));
                }
            }
        }

        let ihx = self.ts_sub(&hx, wall, line);
        let ihy = self.ts_sub(&hy, wall, line);
        let neg_ihx = self.ts_neg(&ihx, line);
        let neg_ihy = self.ts_neg(&ihy, line);
        let ri_val = (r.value - wall.value).max(0.0);
        if ri_val <= 1e-9 {
            let hole = vec![
                (neg_ihx.clone(), neg_ihy.clone()),
                (neg_ihx, ihy.clone()),
                (ihx.clone(), ihy),
                (ihx, neg_ihy),
            ];
            Self::push_point_bindings(&mut out, "source.params.holes[0]", &hole);
        } else {
            let ri = self.ts_sub(r, wall, line);
            let icx = self.ts_sub(&ihx, &ri, line);
            let icy = self.ts_sub(&ihy, &ri, line);
            let neg_icx = self.ts_neg(&icx, line);
            let neg_icy = self.ts_neg(&icy, line);
            let segs_per_corner = 8usize;
            let pi = std::f64::consts::PI;
            let corners = [
                ((neg_icx.clone(), neg_icy.clone()), -0.5 * pi, -pi),
                ((neg_icx, icy.clone()), pi, 0.5 * pi),
                ((icx.clone(), icy), 0.5 * pi, 0.0),
                ((icx, neg_icy), 0.0, -0.5 * pi),
            ];
            let mut hole = Vec::with_capacity(4 * (segs_per_corner + 1));
            for ((ox, oy), a0, a1) in corners {
                for i in 0..=segs_per_corner {
                    let t = i as f64 / segs_per_corner as f64;
                    let a = a0 + (a1 - a0) * t;
                    let rx = self.ts_mul_const(&ri, a.cos(), line);
                    let ry = self.ts_mul_const(&ri, a.sin(), line);
                    hole.push((self.ts_add(&ox, &rx, line), self.ts_add(&oy, &ry, line)));
                }
            }
            Self::push_point_bindings(&mut out, "source.params.holes[0]", &hole);
        }
        out
    }

    fn angle_iron_bindings(
        &self,
        a: &TrackedScalar,
        b: &TrackedScalar,
        t: &TrackedScalar,
        line: usize,
    ) -> Vec<(String, TrackedScalar)> {
        if !(a.refs_param || b.refs_param || t.refs_param) {
            return Vec::new();
        }
        let x1 = self.ts_mul_const(a, 0.5, line);
        let x0 = self.ts_neg(&x1, line);
        let y1 = self.ts_mul_const(b, 0.5, line);
        let y0 = self.ts_neg(&y1, line);
        let x0_t = self.ts_add(&x0, t, line);
        let y0_t = self.ts_add(&y0, t, line);
        let pts = vec![
            (x0.clone(), y0.clone()),
            (x1.clone(), y0),
            (x1, y0_t.clone()),
            (x0_t.clone(), y0_t),
            (x0_t, y1.clone()),
            (x0, y1),
        ];
        let mut out = Vec::new();
        Self::push_point_bindings(&mut out, "source.params.points", &pts);
        out
    }

    fn c_channel_bindings(
        &self,
        h: &TrackedScalar,
        w: &TrackedScalar,
        tw: &TrackedScalar,
        tf: &TrackedScalar,
        line: usize,
    ) -> Vec<(String, TrackedScalar)> {
        if !(h.refs_param || w.refs_param || tw.refs_param || tf.refs_param) {
            return Vec::new();
        }
        let x1 = self.ts_mul_const(w, 0.5, line);
        let x0 = self.ts_neg(&x1, line);
        let y1 = self.ts_mul_const(h, 0.5, line);
        let y0 = self.ts_neg(&y1, line);
        let x0_tw = self.ts_add(&x0, tw, line);
        let y0_tf = self.ts_add(&y0, tf, line);
        let y1_tf = self.ts_sub(&y1, tf, line);
        let pts = vec![
            (x0.clone(), y0.clone()),
            (x1.clone(), y0),
            (x1.clone(), y0_tf.clone()),
            (x0_tw.clone(), y0_tf),
            (x0_tw, y1_tf.clone()),
            (x1.clone(), y1_tf),
            (x1, y1.clone()),
            (x0, y1),
        ];
        let mut out = Vec::new();
        Self::push_point_bindings(&mut out, "source.params.points", &pts);
        out
    }

    fn i_beam_bindings(
        &self,
        h: &TrackedScalar,
        w: &TrackedScalar,
        tw: &TrackedScalar,
        tf: &TrackedScalar,
        line: usize,
    ) -> Vec<(String, TrackedScalar)> {
        if !(h.refs_param || w.refs_param || tw.refs_param || tf.refs_param) {
            return Vec::new();
        }
        let x1 = self.ts_mul_const(w, 0.5, line);
        let x0 = self.ts_neg(&x1, line);
        let xw1 = self.ts_mul_const(tw, 0.5, line);
        let xw0 = self.ts_neg(&xw1, line);
        let y1 = self.ts_mul_const(h, 0.5, line);
        let y0 = self.ts_neg(&y1, line);
        let y0_tf = self.ts_add(&y0, tf, line);
        let y1_tf = self.ts_sub(&y1, tf, line);
        let pts = vec![
            (x0.clone(), y0.clone()),
            (x1.clone(), y0),
            (x1.clone(), y0_tf.clone()),
            (xw1.clone(), y0_tf.clone()),
            (xw1, y1_tf.clone()),
            (x1.clone(), y1_tf.clone()),
            (x1, y1.clone()),
            (x0.clone(), y1),
            (x0.clone(), y1_tf.clone()),
            (xw0.clone(), y1_tf),
            (xw0, y0_tf.clone()),
            (x0, y0_tf),
        ];
        let mut out = Vec::new();
        Self::push_point_bindings(&mut out, "source.params.points", &pts);
        out
    }
}
