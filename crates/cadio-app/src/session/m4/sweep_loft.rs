//! 3D curve sweep, multi-section loft, and extrude-to-limit operations.

use std::collections::BTreeMap;

use cadio_model::commands::{
    EXTRUDE_TO_LIMIT, ExtrudeToLimitParams, LOFT, LimitKind, LoftParams, SWEEP, SweepParams,
    SweepPath, SweepSourceRecipe, validate_record,
};
use cadio_model::{Body, Plane, Point3, Profile, Tolerance, Vector3};
use serde_json::Value;

use super::super::{Feature, Placement, Recipe, Session};
use super::{resolve_direction_ref_in_maps, resolve_plane_in_maps, resolve_plane_ref_in_maps};

pub(in crate::session) fn scale_curve_def(
    curve: &cadio_model::CurveDef,
    scale: f64,
) -> Result<cadio_model::CurveDef, String> {
    if (scale - 1.0).abs() <= f64::EPSILON {
        return Ok(curve.clone());
    }
    let scale_pt = |p: Point3| Point3::new(p.x * scale, p.y * scale, p.z * scale);
    match curve {
        cadio_model::CurveDef::Line {
            origin,
            direction,
            length,
        } => Ok(cadio_model::CurveDef::Line {
            origin: scale_pt(*origin),
            direction: *direction,
            length: length * scale,
        }),
        cadio_model::CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Ok(cadio_model::CurveDef::Circle {
            centre: scale_pt(*centre),
            normal: *normal,
            radius: radius * scale,
            start: *start,
            span: *span,
        }),
        cadio_model::CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Ok(cadio_model::CurveDef::Ellipse {
            centre: scale_pt(*centre),
            normal: *normal,
            x_axis: *x_axis,
            major: major * scale,
            minor: minor * scale,
            start: *start,
            span: *span,
        }),
        cadio_model::CurveDef::Nurbs(nurbs) => {
            let mut scaled = nurbs.clone();
            scaled.control = scaled.control.into_iter().map(scale_pt).collect();
            scaled.validate().map_err(|e| e.to_string())?;
            Ok(cadio_model::CurveDef::Nurbs(scaled))
        }
        cadio_model::CurveDef::CylinderSeam { .. } => {
            Err("cylinder seam curves cannot be used as a sweep spine".to_owned())
        }
    }
}

pub(in crate::session) fn build_profile_from_outline(
    points: &[[f64; 2]],
    arcs: &[cadio_model::commands::ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> Result<Profile, String> {
    let corners: Vec<cadio_model::Point2> = points
        .iter()
        .map(|[x, y]| cadio_model::Point2::new(*x, *y))
        .collect();
    let arc_points: Vec<(usize, cadio_model::Point2)> = arcs
        .iter()
        .map(|arc| {
            (
                arc.after,
                cadio_model::Point2::new(arc.through[0], arc.through[1]),
            )
        })
        .collect();
    let mut profile = Profile::from_segments(Session::segments_of(&corners, &arc_points)?);
    profile
        .check()
        .map_err(|problem| problem.words().to_owned())?;
    if !holes.is_empty() {
        let hole_loops: Vec<Vec<cadio_model::Segment>> = holes
            .iter()
            .filter(|hole| hole.len() >= 3)
            .map(|hole| {
                (0..hole.len())
                    .map(|idx| {
                        let a = hole[idx];
                        let b = hole[(idx + 1) % hole.len()];
                        cadio_model::Segment::Line {
                            from: cadio_model::Point2::new(a[0], a[1]),
                            to: cadio_model::Point2::new(b[0], b[1]),
                        }
                    })
                    .collect()
            })
            .collect();
        if !hole_loops.is_empty() {
            profile = profile.with_holes(hole_loops);
            profile
                .check()
                .map_err(|problem| problem.words().to_owned())?;
        }
    }
    Ok(profile)
}

fn build_loft_spine(origins: &[Point3]) -> Result<cadio_model::CurveDef, String> {
    if origins.len() < 2 {
        return Err("guide-curve loft requires at least two sections".to_owned());
    }
    let first = origins[0];
    let last = origins[origins.len() - 1];
    let chord = Vector3::from(last) - Vector3::from(first);
    let dir = chord
        .normalized()
        .ok_or_else(|| "guide-curve loft section origins must be distinct".to_owned())?;
    let collinear = origins[1..origins.len() - 1].iter().all(|pt| {
        let delta = Vector3::from(*pt) - Vector3::from(first);
        let perp = delta - dir * delta.dot(dir);
        perp.length() <= 1e-5
    });
    if !collinear {
        return Err(
            "guide-curve loft with non-collinear intermediate sections is unsupported; use two sections or `doc.sweep`"
                .to_owned(),
        );
    }
    Ok(cadio_model::CurveDef::line(first, last))
}

fn execute_loft(
    params: &LoftParams,
    sections: &[cadio_kernel::loft::LoftSection],
    datum_planes: &super::DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    if !params.guides.is_empty() {
        let mut guide_curves = Vec::with_capacity(params.guides.len());
        for guide in &params.guides {
            guide_curves.push(guide.to_curve_def()?);
        }
        let origins: Vec<Point3> = sections.iter().map(|s| s.plane.origin).collect();
        let spine = build_loft_spine(&origins)?;
        return cadio_kernel::sweep::sweep_with_guides(
            &sections[0].profile,
            &spine,
            &guide_curves,
            Tolerance::default(),
        )
        .map_err(|error| error.to_string());
    }
    let start_tangent = params
        .start_tangent
        .as_ref()
        .map(|d| resolve_direction_ref_in_maps(datum_planes, datum_axes, unavailable_datums, d))
        .transpose()?;
    let end_tangent = params
        .end_tangent
        .as_ref()
        .map(|d| resolve_direction_ref_in_maps(datum_planes, datum_axes, unavailable_datums, d))
        .transpose()?;
    let options = cadio_kernel::loft::LoftOptions {
        start_tangent,
        end_tangent,
        start_magnitude: params.start_magnitude,
        end_magnitude: params.end_magnitude,
        guides: Vec::new(),
    };
    cadio_kernel::loft::loft_sections_with_options(sections, options, Tolerance::default())
        .map_err(|error| error.to_string())
}

fn execute_extrude_to_limit(
    profile: &Profile,
    plane: Plane,
    params: &ExtrudeToLimitParams,
    target: Option<&Body>,
    scale: f64,
) -> Result<Body, String> {
    let kernel_kind = match params.limit {
        LimitKind::Offset => cadio_kernel::LimitKind::OffsetFromProfile,
        LimitKind::Next => cadio_kernel::LimitKind::NextAlongAxis,
        LimitKind::ThroughAll => cadio_kernel::LimitKind::ThroughNextAlongAxis,
        LimitKind::Last => cadio_kernel::LimitKind::LastAlongAxis,
        LimitKind::UntilGeometry => cadio_kernel::LimitKind::UntilGeometry,
    };
    let thickness = params.thickness * scale;
    let primary = cadio_kernel::Limit {
        kind: kernel_kind,
        offset: params.offset * scale,
        reversed: false,
        thickness,
    };
    let secondary = cadio_kernel::Limit {
        kind: cadio_kernel::LimitKind::OffsetFromProfile,
        offset: params.below * scale,
        reversed: false,
        thickness,
    };
    let (limit_a, limit_b) = if params.reversed {
        (primary, secondary)
    } else {
        (secondary, primary)
    };
    cadio_kernel::extrude::extrude_to_limit(
        profile,
        plane,
        limit_a,
        limit_b,
        target,
        Tolerance::default(),
    )
    .map_err(|error| error.to_string())
}

pub(in crate::session) fn build_extrude_to_limit_standalone(
    params: &ExtrudeToLimitParams,
    datum_planes: &super::DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    if params.limit != LimitKind::Offset {
        return Err("standalone extrude_to_limit rebuild supports `offset` limit only".to_owned());
    }
    let Some(points) = &params.points else {
        return Err("standalone extrude_to_limit rebuild requires inline `points`".to_owned());
    };
    let profile = build_profile_from_outline(points, &params.arcs, &params.holes)?;
    let scale = cadio_model::Unit::Millimetre.length_scale_from(params.unit.as_deref())?;
    let base = match &params.plane {
        Some(plane_ref) => resolve_plane_ref_in_maps(
            datum_planes,
            datum_axes,
            unavailable_datums,
            plane_ref,
            scale,
        )?,
        None => Plane::xy(),
    };
    let plane = Plane {
        origin: base.origin + base.normal * (params.at * scale),
        ..base
    };
    execute_extrude_to_limit(&profile, plane, params, None, scale)
}

pub(in crate::session) fn build_loft_standalone(
    params: &LoftParams,
    datum_planes: &super::DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    let mut sections = Vec::with_capacity(params.sections.len());
    for spec in &params.sections {
        let Some(points) = &spec.points else {
            return Err("standalone loft rebuild requires inline section points".to_owned());
        };
        let profile = build_profile_from_outline(points, &spec.arcs, &spec.holes)?;
        let scale = cadio_model::Unit::Millimetre.length_scale_from(spec.unit.as_deref())?;
        let base = match &spec.plane {
            Some(plane_ref) => resolve_plane_ref_in_maps(
                datum_planes,
                datum_axes,
                unavailable_datums,
                plane_ref,
                scale,
            )?,
            None => Plane::xy(),
        };
        let plane = Plane {
            origin: base.origin + base.normal * (spec.at * scale),
            ..base
        };
        sections.push(cadio_kernel::loft::LoftSection::new(profile, plane));
    }
    execute_loft(
        params,
        &sections,
        datum_planes,
        datum_axes,
        unavailable_datums,
    )
}

pub(in crate::session) fn build_sweep_standalone(
    params: &SweepParams,
    datum_planes: &super::DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    build_sweep_standalone_with_spine(params, None, datum_planes, datum_axes, unavailable_datums)
}

pub(in crate::session) fn build_sweep_standalone_with_spine(
    params: &SweepParams,
    resolved_spine: Option<&cadio_model::CurveDef>,
    datum_planes: &super::DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    let source = params
        .source
        .as_ref()
        .ok_or_else(|| "a sweep needs `source`, and this record does not carry it".to_owned())?;
    let source_recipe = Recipe::new(source.command.clone(), source.params.clone());
    let profile = Session::profile_from_recipe(&source_recipe)?;
    let source_plane = resolve_plane_in_maps(
        datum_planes,
        datum_axes,
        source.params.get("plane").and_then(Value::as_str),
        unavailable_datums,
    )?;
    let at = source
        .params
        .get("at")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let default_plane = Plane {
        origin: source_plane.origin + source_plane.normal * at,
        ..source_plane
    };
    let scale = cadio_model::Unit::Millimetre.length_scale_from(params.unit.as_deref())?;
    let plane = match &params.plane {
        Some(plane_ref) => resolve_plane_ref_in_maps(
            datum_planes,
            datum_axes,
            unavailable_datums,
            plane_ref,
            scale,
        )?,
        None => default_plane,
    };
    execute_sweep(&profile, &plane, params, resolved_spine, scale)
}

fn execute_sweep(
    profile: &Profile,
    plane: &Plane,
    params: &SweepParams,
    resolved_spine: Option<&cadio_model::CurveDef>,
    scale: f64,
) -> Result<Body, String> {
    let twist_radians = params
        .twist_radians
        .or_else(|| params.twist_degrees.map(f64::to_radians))
        .unwrap_or(0.0);
    let options = cadio_kernel::loft::SweepOptions {
        twist_radians,
        end_scale: params.end_scale,
        twist_law: params.twist_law.clone(),
        scale_law: params.scale_law.clone(),
    };
    let sweep_curve = |curve: &cadio_model::CurveDef| -> Result<Body, String> {
        if let Some(inner_radius) = params.inner_radius {
            let outer_radius =
                cadio_kernel::loft::circular_profile_radius(profile).ok_or_else(|| {
                    "a hollow sweep (`inner_radius`) requires an origin-centered circular outer profile".to_owned()
                })?;
            cadio_kernel::loft::sweep_hollow_tube(
                outer_radius,
                inner_radius * scale,
                curve,
                options.clone(),
                Tolerance::default(),
            )
            .map_err(|error| error.to_string())
        } else {
            cadio_kernel::loft::sweep_along_curve(
                profile,
                curve,
                options.clone(),
                Tolerance::default(),
            )
            .map_err(|error| error.to_string())
        }
    };

    if let Some(curve) = resolved_spine {
        let scaled = scale_curve_def(curve, scale)?;
        return sweep_curve(&scaled);
    }

    if let Some(spine) = &params.spine {
        let curve = spine
            .to_curve_def()
            .and_then(|c| scale_curve_def(&c, scale))?;
        return sweep_curve(&curve);
    }

    if params.spine_sketch_3d.is_some() {
        return Err(
            "sweep referencing `spine_sketch_3d` requires an active session to resolve the 3D sketch"
                .to_owned(),
        );
    }

    let path = params
        .path
        .as_ref()
        .ok_or_else(|| "a sweep needs a `path` or `spine` curve".to_owned())?;
    match path {
        SweepPath::Curve(curve) => {
            let curve = curve
                .to_curve_def()
                .and_then(|c| scale_curve_def(&c, scale))?;
            sweep_curve(&curve)
        }
        SweepPath::Points(points) => {
            if points.len() == 2 {
                let p0 = Point3::new(
                    points[0][0] * scale,
                    points[0][1] * scale,
                    points[0][2] * scale,
                );
                let p1 = Point3::new(
                    points[1][0] * scale,
                    points[1][1] * scale,
                    points[1][2] * scale,
                );
                let curve = cadio_model::CurveDef::line(p0, p1);
                sweep_curve(&curve)
            } else {
                if params.inner_radius.is_some() {
                    return Err(
                        "a hollow sweep (`inner_radius`) requires a 2-point line or analytic/NURBS spine curve"
                            .to_owned(),
                    );
                }
                if !options.is_trivial() {
                    return Err(
                        "twist, scale, and sweep laws require a 2-point line or analytic/NURBS spine curve"
                            .to_owned(),
                    );
                }
                let pts: Vec<Point3> = points
                    .iter()
                    .map(|[x, y, z]| Point3::new(x * scale, y * scale, z * scale))
                    .collect();
                cadio_kernel::sweep::sweep_along(profile, &pts, plane.normal, Tolerance::default())
                    .map_err(|error| error.to_string())
            }
        }
        SweepPath::Text(text) => {
            if params.inner_radius.is_some() {
                return Err(
                    "a hollow sweep (`inner_radius`) requires a 2-point line or analytic/NURBS spine curve"
                        .to_owned(),
                );
            }
            if !options.is_trivial() {
                return Err("twist, scale, and sweep laws require a 3D spine curve".to_owned());
            }
            let pts: Vec<Point3> = Session::sweep_path(text)?
                .into_iter()
                .map(|point| plane.point_at(point.x * scale, point.y * scale, 0.0))
                .collect();
            cadio_kernel::sweep::sweep_along(profile, &pts, plane.normal, Tolerance::default())
                .map_err(|error| error.to_string())
        }
    }
}

impl Session {
    /// Extract a 2D [`Profile`] and its host [`Plane`] from a feature for lofting.
    fn loft_profile_from_feature(&self, feature_id: &str) -> Result<(Profile, Plane), String> {
        let feature = self
            .document
            .features
            .iter()
            .find(|f| f.id == feature_id)
            .ok_or_else(|| format!("no feature `{feature_id}`"))?;
        if feature.suppressed {
            return Err(format!("feature `{feature_id}` is suppressed"));
        }
        let recipe = feature
            .recipe
            .as_ref()
            .ok_or_else(|| format!("`{feature_id}` has no profile recipe a loft can reference"))?;
        match recipe.command.as_str() {
            cadio_model::commands::CREATE_PROFILE => {
                let profile = Self::profile_from_recipe(recipe)?;
                let base =
                    self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
                let at = recipe
                    .params
                    .get("at")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                Ok((
                    profile,
                    Plane {
                        origin: base.origin + base.normal * at,
                        ..base
                    },
                ))
            }
            cadio_model::commands::CREATE_BODY => {
                let width = recipe
                    .params
                    .get("width")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(cadio_model::commands::default_width);
                let height = recipe
                    .params
                    .get("height")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(cadio_model::commands::default_height);
                let plane =
                    self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
                Ok((Profile::rectangle(width, height), plane))
            }
            "doc.create_cylinder" => {
                let radius = recipe
                    .params
                    .get("radius")
                    .and_then(Value::as_f64)
                    .unwrap_or(10.0);
                Ok((Profile::circle(radius), Plane::xy()))
            }
            "doc.create_slot" => {
                let length = recipe
                    .params
                    .get("length")
                    .and_then(Value::as_f64)
                    .unwrap_or(40.0);
                let width = recipe
                    .params
                    .get("width")
                    .and_then(Value::as_f64)
                    .unwrap_or(12.0);
                let plane =
                    self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
                Ok((Profile::slot(length, width), plane))
            }
            other => Err(format!(
                "`{other}` does not define a 2D loft section profile"
            )),
        }
    }

    /// Sweep a drawn outline along a 2D polyline or 3D curve spine in one undoable step.
    pub fn sweep_with_params(&mut self, params: &SweepParams) -> Result<&Feature, String> {
        let mut normalized = params.clone();
        if normalized.on.is_none()
            && normalized.profile.is_none()
            && normalized.source.is_none()
            && let Some(selected) = self.selected_feature_id()
        {
            normalized.on = Some(selected.to_owned());
        }
        let params_value = serde_json::to_value(&normalized).map_err(|e| e.to_string())?;
        validate_record(SWEEP, &params_value)?;

        let (profile, default_plane, source_id, embedded_source) = if let Some(source) =
            &normalized.source
        {
            let source_recipe = Recipe::new(source.command.clone(), source.params.clone());
            let profile = Self::profile_from_recipe(&source_recipe)
                .map_err(|error| format!("sweep `source` is not a valid outline: {error}"))?;
            let base_plane =
                self.resolve_plane_word(source.params.get("plane").and_then(Value::as_str))?;
            let at = source
                .params
                .get("at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let plane = Plane {
                origin: base_plane.origin + base_plane.normal * at,
                ..base_plane
            };
            (profile, plane, None, Some(source.clone()))
        } else {
            let source_id = normalized
                .profile
                .clone()
                .or_else(|| normalized.on.clone())
                .ok_or_else(|| {
                    "a sweep needs an outline: choose one, or draw one with the Profile command"
                        .to_owned()
                })?;
            let recipe = self
                    .document
                    .features
                    .iter()
                    .find(|feature| feature.id == source_id)
                    .and_then(|feature| feature.recipe.clone())
                    .ok_or_else(|| {
                        format!(
                            "`{source_id}` is not an outline a sweep can carry: draw one with the Profile \
                             command first"
                        )
                    })?;
            let profile = Self::profile_from_recipe(&recipe).map_err(|error| {
                format!("`{source_id}` is not an outline a sweep can carry: {error}")
            })?;
            let base_plane =
                self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
            let at = recipe
                .params
                .get("at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let plane = Plane {
                origin: base_plane.origin + base_plane.normal * at,
                ..base_plane
            };
            let embedded = SweepSourceRecipe {
                command: recipe.command,
                params: recipe.params,
            };
            (profile, plane, Some(source_id), Some(embedded))
        };

        let scale = self.unit().length_scale_from(normalized.unit.as_deref())?;
        let plane = match &normalized.plane {
            Some(plane_ref) => self.resolve_plane_ref(plane_ref, normalized.unit.as_deref())?,
            None => default_plane,
        };
        let resolved_spine = normalized
            .spine_sketch_3d
            .as_deref()
            .map(|sketch_id| self.lower_sketch3d_spine_curve(sketch_id))
            .transpose()?;
        let body = execute_sweep(
            &profile,
            &plane,
            &normalized,
            resolved_spine.as_ref(),
            scale,
        )?;

        let mut persisted = normalized.clone();
        if persisted.source.is_none() {
            persisted.source = embedded_source;
        }
        let recipe = Recipe::new(
            SWEEP,
            serde_json::to_value(&persisted).map_err(|e| e.to_string())?,
        );
        let is_3d_curve = persisted.spine.is_some()
            || persisted.spine_sketch_3d.is_some()
            || matches!(
                persisted.path,
                Some(SweepPath::Curve(_)) | Some(SweepPath::Points(_))
            );

        self.checkpoint();
        let made = if is_3d_curve || self.statement_record {
            let id = self.take_id();
            let feature_name = persisted
                .name
                .clone()
                .unwrap_or_else(|| format!("Body {id}"));
            self.document.features.push(Feature {
                id: id.clone(),
                name: feature_name,
                geometry: true,
                suppressed: false,
                hidden: false,
                top_fillet: None,
                four_edge: None,
                fillet: None,
                size: Self::body_extent(&body) as f32,
                body: Some(std::sync::Arc::new(body)),
                recipe: Some(recipe),
                placement: Placement::default(),
                sketch_constraints: Vec::new(),
                datum: None,
            });
            self.rollback = self.document.features.len();
            id
        } else {
            self.push_feature(recipe, body, persisted.name.clone())
        };
        if let Some(src_id) = source_id
            && let Some(feature) = self
                .document
                .features
                .iter_mut()
                .find(|feature| feature.id == src_id)
        {
            feature.suppressed = true;
        }
        self.invalidate_caches();
        self.document
            .features
            .iter()
            .position(|feature| feature.id == made)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the swept body vanished".to_owned())
    }

    /// Interpolate a lofted solid across two or more positioned section profiles in one undo step.
    pub fn loft_feature(&mut self, params: &LoftParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(LOFT, &params_value)?;

        let mut sections = Vec::with_capacity(params.sections.len());
        for spec in &params.sections {
            let scale = self.unit().length_scale_from(spec.unit.as_deref())?;
            let (profile, default_plane) = if let Some(feat) = &spec.feature {
                self.loft_profile_from_feature(feat)?
            } else if let Some(points) = &spec.points {
                let profile = build_profile_from_outline(points, &spec.arcs, &spec.holes)?;
                (profile, Plane::xy())
            } else {
                return Err(
                    "loft section must specify either `feature` or inline `points`".to_owned(),
                );
            };
            let base = match &spec.plane {
                Some(plane_ref) => self.resolve_plane_ref(plane_ref, spec.unit.as_deref())?,
                None => default_plane,
            };
            let plane = Plane {
                origin: base.origin + base.normal * (spec.at * scale),
                ..base
            };
            sections.push(cadio_kernel::loft::LoftSection::new(profile, plane));
        }

        let datum_planes = self.datum_planes_map();
        let datum_axes = self.datum_axes_map();
        let unavailable_datums = self.unavailable_datums_map();
        let body = execute_loft(
            params,
            &sections,
            &datum_planes,
            &datum_axes,
            &unavailable_datums,
        )?;
        self.push_body_feature(
            body,
            Recipe::new(LOFT, params_value),
            "Loft",
            params.name.as_deref(),
        )
    }

    pub(super) fn push_body_feature(
        &mut self,
        body: Body,
        recipe: Recipe,
        default_prefix: &str,
        custom_name: Option<&str>,
    ) -> Result<Feature, String> {
        self.checkpoint();
        let id = self.take_id();
        let name = custom_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{default_prefix} {id}"));
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id,
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: Self::body_extent(&body) as f32,
            body: Some(std::sync::Arc::new(body)),
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| format!("the {default_prefix} body vanished"))
    }

    /// Extrude a 2D profile or inline contour with optional thin-wall thickness and geometric limit.
    pub fn extrude_to_limit_feature(
        &mut self,
        params: &ExtrudeToLimitParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(EXTRUDE_TO_LIMIT, &params_value)?;

        let scale = self.unit().length_scale_from(params.unit.as_deref())?;
        let (profile, default_plane) = if let Some(feat) = &params.profile {
            self.loft_profile_from_feature(feat)?
        } else if let Some(points) = &params.points {
            let profile = build_profile_from_outline(points, &params.arcs, &params.holes)?;
            (profile, Plane::xy())
        } else {
            return Err(
                "extrude_to_limit must specify either `profile` or inline `points`".to_owned(),
            );
        };
        let base = match &params.plane {
            Some(plane_ref) => self.resolve_plane_ref(plane_ref, params.unit.as_deref())?,
            None => default_plane,
        };
        let plane = Plane {
            origin: base.origin + base.normal * (params.at * scale),
            ..base
        };
        let target_body = match &params.target {
            Some(target_id) => Some(self.feature_body_index(target_id, "extrude_to_limit")?.1),
            None => None,
        };
        let body = execute_extrude_to_limit(&profile, plane, params, target_body.as_ref(), scale)?;
        self.push_body_feature(
            body,
            Recipe::new(EXTRUDE_TO_LIMIT, params_value),
            "Extrude",
            params.name.as_deref(),
        )
    }
}
