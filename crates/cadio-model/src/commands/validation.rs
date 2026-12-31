//! Command record and parameter validation rules.

use super::*;
use crate::{Plane, Point3, Vector3};

/// The sentences an assembly record is refused with.
pub fn validate_assembly(name: &str, params: &serde_json::Value) -> Result<(), String> {
    match name {
        OCCURRENCE => {
            let occurrence: OccurrenceParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            occurrence.validate_path()?;
            if occurrence.definition.trim().is_empty() {
                return Err(
                    "an occurrence names the definition it places, and this one names none"
                        .to_owned(),
                );
            }
            if !(1..=9999).contains(&occurrence.quantity) {
                return Err(crate::OccurrenceError::BadQuantity {
                    quantity: occurrence.quantity,
                }
                .to_string());
            }
            for (what, value) in [
                ("x", occurrence.x),
                ("y", occurrence.y),
                ("z", occurrence.z),
                ("spin", occurrence.spin),
                ("tilt", occurrence.tilt),
                ("roll", occurrence.roll),
            ] {
                if !value.is_finite() {
                    return Err(format!(
                        "`{what}` is not a finite number: a placement is a finite position and turn"
                    ));
                }
            }
            if let Some(unit) = &occurrence.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            Ok(())
        }
        FIT => {
            let fit: FitParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if fit.a.trim().is_empty() || fit.b.trim().is_empty() {
                return Err(
                    "a fit is between two parts, and this one names a part as nothing".to_owned(),
                );
            }
            if fit.a == fit.b {
                return Err(format!("`{}` cannot be asked to fit to itself", fit.a));
            }
            if !fit.declared.is_finite() || !(0.0..=200.0).contains(&fit.declared) {
                return Err(format!(
                    "`declared` is {}; a gap is between 0 and 200",
                    fit.declared
                ));
            }
            if !fit.tolerance.is_finite() || fit.tolerance <= 0.0 {
                return Err(format!(
                    "`tolerance` is {}; a tolerance is greater than zero",
                    fit.tolerance
                ));
            }
            Ok(())
        }
        MATE => {
            let mate: MateParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            mate.to_mate().validate().map_err(|error| error.to_string())
        }
        REMOVE_MATE => {
            let remove: RemoveMateParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if remove.id.trim().is_empty() {
                return Err("mate removal names no mate identity".to_owned());
            }
            Ok(())
        }
        SET_MATE_VALUE => {
            let set: SetMateValueParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if set.id.trim().is_empty() {
                return Err("mate value update names no mate identity".to_owned());
            }
            if !set.value.is_finite() {
                return Err("mate scalar value must be finite".to_owned());
            }
            Ok(())
        }
        DRAG_DOF => {
            let drag: DragDofParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            drag.validate()
        }
        IMPORT_SUBASSEMBLY => {
            let import: ImportSubassemblyParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            import.validate()
        }
        LINK_COMPONENT => {
            let link: LinkComponentParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            link.validate()
        }
        RELOAD_LINKS => {
            let reload: ReloadLinksParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            reload.validate()
        }
        other => Err(format!("`{other}` is not an assembly record")),
    }
}

/// Validate a record's parameters by command name, in the vocabulary's own words.
///
/// A name this module does not state answers `Ok`: it validates what it owns, and the registry
/// validates the rest. An assembly record is one of its own: `validate_assembly`.
pub fn validate_record(name: &str, params: &serde_json::Value) -> Result<(), String> {
    let command = match name {
        CREATE_BODY => Command::CreateBody(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        CREATE_PROFILE => Command::CreateProfile(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        CUT => {
            Command::Cut(serde_json::from_value(params.clone()).map_err(|error| error.to_string())?)
        }
        BOOLEAN => Command::Boolean(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET => Command::Fillet(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DIMENSION => Command::Dimension(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DATUM_PLANE => Command::DatumPlane(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DATUM_AXIS => Command::DatumAxis(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        CHAMFER => Command::Chamfer(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET_VARIABLE => Command::FilletVariable(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DRAFT => Command::Draft(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        SWEEP => Command::Sweep(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        LOFT => Command::Loft(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        OFFSET_FACES => Command::OffsetFaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        MOVE_FACES => Command::MoveFaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        REPLACE_FACE => Command::ReplaceFace(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DELETE_FACES => Command::DeleteFaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        DEFEATURE => Command::Defeature(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        HEAL => Command::Heal(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        EXTRUDE_TO_LIMIT => Command::ExtrudeToLimit(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET_TRITANGENT => Command::FilletTritangent(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET_FACE_TO_FACE => Command::FilletFaceToFace(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILLET_VERTEX_SETBACK => Command::FilletVertexSetback(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        CONCATENATE_SURFACES => Command::ConcatenateSurfaces(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        FILL_N_SIDED => Command::FillNSided(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        PARTITION => Command::Partition(
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?,
        ),
        OCCURRENCE | FIT | MATE | REMOVE_MATE | SET_MATE_VALUE | DRAG_DOF | IMPORT_SUBASSEMBLY
        | LINK_COMPONENT | RELOAD_LINKS => {
            return validate_assembly(name, params);
        }
        WELD_MEMBER => {
            let member: WeldMemberParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return member.validate();
        }
        TRIM_MEMBER => {
            let trim: TrimMemberParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return trim.validate();
        }
        COPE_MEMBER => {
            let cope: CopeMemberParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return cope.validate();
        }
        WELD_CALLOUT => {
            let callout: crate::WeldCallout =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return validate_weld_callout(&callout);
        }
        SHEET_BASE_FLANGE => {
            let base: SheetBaseFlangeParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return base.validate();
        }
        SHEET_EDGE_FLANGE => {
            let edge: SheetEdgeFlangeParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return edge.validate();
        }
        SHEET_CORNER_RELIEF => {
            let relief: SheetCornerReliefParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return relief.validate();
        }
        CREATE_SKETCH_3D => {
            let sk: CreateSketch3DParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return sk.validate();
        }
        SKETCH3D_ADD_LINE => {
            let line: Sketch3DAddLineParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return line.validate();
        }
        SKETCH3D_ADD_ARC => {
            let arc: Sketch3DAddArcParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return arc.validate();
        }
        SKETCH3D_ADD_SPLINE => {
            let spline: Sketch3DAddSplineParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return spline.validate();
        }
        SKETCH3D_CONSTRAIN => {
            let c: Sketch3DConstrainParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return c.validate();
        }
        MOLD_SHRINKAGE => {
            let p: MoldShrinkageParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        MOLD_SPLIT => {
            let p: MoldSplitParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        OBSERVE_DRAFT_ANALYSIS => {
            let p: ObserveDraftAnalysisParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        CREATE_PIPE_ROUTE => {
            let p: CreatePipeRouteParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        CREATE_WIRE_HARNESS => {
            let p: CreateWireHarnessParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        ADD_ROUTING_FITTING => {
            let p: AddRoutingFittingParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        OBSERVE_ROUTING_BOM => {
            let p: ObserveRoutingBomParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        FAIR_CURVE => {
            let p: FairCurveParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        FAIR_SURFACE => {
            let p: FairSurfaceParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        MATCH_SURFACE => {
            let p: MatchSurfaceParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        SUBD_TO_NURBS => {
            let p: SubdToNurbsParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        NURBS_TO_SUBD => {
            let p: NurbsToSubdParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        OBSERVE_SURFACE_CONTINUITY => {
            let p: ObserveSurfaceContinuityParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return p.validate();
        }
        ADD_DATUM_FEATURE => {
            let d: AddDatumFeatureParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return d.validate();
        }
        ADD_FCF => {
            let f: AddFcfParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return f.validate();
        }
        IMPORT_DRAWING => {
            let imp: ImportDrawingParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return imp.validate();
        }
        GENERATE_TOOLPATH => {
            let tp: GenerateToolpathParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return tp.validate();
        }
        SHELL => {
            let shell: ShellParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            return validate_shell(&shell);
        }
        MIRROR => {
            let mirror: MirrorParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if mirror.id.trim().is_empty() {
                return Err(
                    "a mirror names the body it reflects, and this one names none".to_owned(),
                );
            }
            if let Some(word) = mirror.plane.as_deref() {
                plane(Some(word))?;
            }
            if let Some(origin) = mirror.origin
                && origin.iter().any(|coord| !coord.is_finite())
            {
                return Err("mirror plane origin must have finite coordinates".to_owned());
            }
            if let Some(normal) = mirror.normal
                && (normal.iter().any(|coord| !coord.is_finite())
                    || Vector3::new(normal[0], normal[1], normal[2])
                        .normalized()
                        .is_none())
            {
                return Err("mirror plane normal must be finite and non-zero".to_owned());
            }
            if let Some(unit) = &mirror.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            return Ok(());
        }
        PATTERN_LINEAR => {
            let pattern: PatternLinearParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if pattern.definition.trim().is_empty() {
                return Err(
                    "a linear pattern names the definition it places, and this one names none"
                        .to_owned(),
                );
            }
            if !(1..=9999).contains(&pattern.count) {
                return Err(crate::OccurrenceError::BadQuantity {
                    quantity: pattern.count,
                }
                .to_string());
            }
            if pattern.direction.iter().any(|coord| !coord.is_finite())
                || Vector3::new(
                    pattern.direction[0],
                    pattern.direction[1],
                    pattern.direction[2],
                )
                .normalized()
                .is_none()
            {
                return Err("pattern direction must be finite and non-zero".to_owned());
            }
            if !pattern.spacing.is_finite() || pattern.spacing < 0.0 {
                return Err(format!(
                    "`spacing` is {}; spacing must be finite and non-negative",
                    pattern.spacing
                ));
            }
            if let Some(offset) = pattern.offset
                && offset.iter().any(|coord| !coord.is_finite())
            {
                return Err("pattern offset must have finite coordinates".to_owned());
            }
            if let Some(unit) = &pattern.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            return Ok(());
        }
        PATTERN_CIRCULAR => {
            let pattern: PatternCircularParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if pattern.definition.trim().is_empty() {
                return Err(
                    "a circular pattern names the definition it places, and this one names none"
                        .to_owned(),
                );
            }
            if !(1..=9999).contains(&pattern.count) {
                return Err(crate::OccurrenceError::BadQuantity {
                    quantity: pattern.count,
                }
                .to_string());
            }
            if pattern.origin.iter().any(|coord| !coord.is_finite()) {
                return Err("circular pattern origin must have finite coordinates".to_owned());
            }
            if pattern.axis.iter().any(|coord| !coord.is_finite())
                || Vector3::new(pattern.axis[0], pattern.axis[1], pattern.axis[2])
                    .normalized()
                    .is_none()
            {
                return Err("circular pattern axis must be finite and non-zero".to_owned());
            }
            if !pattern.angle_degrees.is_finite() || pattern.angle_degrees == 0.0 {
                return Err(
                    "circular pattern `angle_degrees` must be finite and non-zero".to_owned(),
                );
            }
            if let Some(unit) = &pattern.unit
                && crate::Unit::parse(unit).is_none()
            {
                return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
            }
            return Ok(());
        }
        SET_CONFIGURATION => {
            let config: SetConfigurationParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            if config.name.trim().is_empty() {
                return Err("configuration names no configuration identity".to_owned());
            }
            for (key, value) in &config.parameters {
                if key.trim().is_empty() {
                    return Err("configuration parameter name must not be empty".to_owned());
                }
                if !value.is_finite() {
                    return Err(format!(
                        "configuration parameter `{key}` must have a finite value"
                    ));
                }
            }
            return Ok(());
        }
        REMOVE_CONFIGURATION | ACTIVATE_CONFIGURATION => {
            if name == REMOVE_CONFIGURATION {
                let config: RemoveConfigurationParams =
                    serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
                if config.name.trim().is_empty() {
                    return Err("configuration removal names no configuration identity".to_owned());
                }
            } else {
                let config: ActivateConfigurationParams =
                    serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
                if config.name.trim().is_empty() {
                    return Err(
                        "configuration activation names no configuration identity".to_owned()
                    );
                }
            }
            return Ok(());
        }
        CREATE_COIL_SPRING => {
            let spring: CoilSpringParams =
                serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
            spring.validate()?;
            return Ok(());
        }
        TORUS => {
            let radius = |key: &str| -> Result<f64, String> {
                let value = params
                    .get(key)
                    .and_then(serde_json::Value::as_f64)
                    .ok_or_else(|| format!("`doc.torus` requires numeric `{key}`"))?;
                if !value.is_finite() || value <= 0.0 {
                    return Err(format!(
                        "`{key}` is {value}; a torus radius must be finite and positive"
                    ));
                }
                Ok(value)
            };
            let major_radius = radius("major_radius")?;
            let minor_radius = radius("minor_radius")?;
            if major_radius <= minor_radius {
                return Err(format!(
                    "`major_radius` is {major_radius} and `minor_radius` is {minor_radius}; a \
                     ring torus needs a major radius greater than its minor radius"
                ));
            }
            if let Some(raw_inner) = params.get("inner_radius")
                && !raw_inner.is_null()
            {
                let inner_radius = raw_inner
                    .as_f64()
                    .ok_or_else(|| "`doc.torus` requires numeric `inner_radius`".to_owned())?;
                if !inner_radius.is_finite() || inner_radius <= 0.0 {
                    return Err(format!(
                        "`inner_radius` is {inner_radius}; a torus inner radius must be finite and positive"
                    ));
                }
                if inner_radius >= minor_radius {
                    return Err(format!(
                        "`inner_radius` is {inner_radius} and `minor_radius` is {minor_radius}; a \
                         hollow torus needs an inner radius strictly smaller than its outer minor radius"
                    ));
                }
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    validate(&command)
}

/// The planes a profile may be drawn on, as they are written.
pub const PLANES: &[&str] = &["xy", "xz", "yz"];

/// The plane a written name means, or the sentence that refuses it.
pub fn plane(word: Option<&str>) -> Result<Plane, String> {
    match word.unwrap_or("xy") {
        "xy" => Ok(Plane::xy()),
        "xz" => Ok(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        )),
        "yz" => Ok(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
        )),
        other => Err(format!(
            "`{other}` is not a plane to draw on; write xy, xz or yz"
        )),
    }
}

/// The kind of dimension a written word means: empty infers it, or `length` and `radius`.
pub fn dimension_kind(kind: &str) -> Result<(), String> {
    match kind {
        "" | "length" | "radius" => Ok(()),
        other => Err(format!(
            "`{other}` is not a dimension; write `length` or `radius`"
        )),
    }
}

/// The operation a written word means, canonicalised, or the sentence that refuses it.
///
/// One vocabulary: `difference` is the canonical name and `subtract` (and `removal`, which a
/// body combination calls it) means the same thing, so a design source and the window accept
/// one set of words.
pub fn boolean_word(word: &str) -> Result<&'static str, String> {
    match word.to_ascii_lowercase().as_str() {
        "union" => Ok("union"),
        "difference" | "subtract" | "removal" => Ok("difference"),
        "intersection" | "intersect" => Ok("intersection"),
        other => Err(format!(
            "`{other}` is not a way to combine two bodies; write union, difference or intersection"
        )),
    }
}

pub(super) fn validate_optional_name(what: &str, name: Option<&str>) -> Result<(), String> {
    if let Some(name) = name
        && name.trim().is_empty()
    {
        return Err(format!("{what} name must not be empty"));
    }
    Ok(())
}

pub(super) fn validate_unit(unit: Option<&str>) -> Result<(), String> {
    if let Some(unit) = unit
        && crate::Unit::parse(unit).is_none()
    {
        return Err(format!("`{unit}` is not a unit; write mm, cm, m or in"));
    }
    Ok(())
}

pub(super) fn validate_finite_vec3(what: &str, coords: [f64; 3]) -> Result<(), String> {
    if coords.iter().any(|coord| !coord.is_finite()) {
        return Err(format!("{what} must have finite coordinates"));
    }
    Ok(())
}

pub(super) fn validate_nonzero_vec3(what: &str, coords: [f64; 3]) -> Result<Vector3, String> {
    validate_finite_vec3(what, coords)?;
    Vector3::new(coords[0], coords[1], coords[2])
        .normalized()
        .ok_or_else(|| format!("{what} must be finite and non-zero"))
}

pub(super) fn validate_angle_tolerance(angle_tolerance: Option<f64>) -> Result<(), String> {
    if let Some(tol) = angle_tolerance
        && (!tol.is_finite() || tol < 0.0)
    {
        return Err(format!(
            "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
        ));
    }
    Ok(())
}

pub(super) fn validate_plane_ref(what: &str, plane_ref: &PlaneRef) -> Result<(), String> {
    match plane_ref {
        PlaneRef::Named(name) => {
            if name.trim().is_empty() {
                return Err(format!("{what} name must not be empty"));
            }
            Ok(())
        }
        PlaneRef::Explicit(explicit) => {
            validate_finite_vec3(&format!("{what} origin"), explicit.origin)?;
            let normal = validate_nonzero_vec3(&format!("{what} normal"), explicit.normal)?;
            if let Some(x_axis) = explicit.x_axis {
                let x_vec = validate_nonzero_vec3(&format!("{what} x_axis"), x_axis)?;
                if (x_vec - normal * x_vec.dot(normal)).normalized().is_none() {
                    return Err(format!("{what} `x_axis` must not be parallel to `normal`"));
                }
            }
            Ok(())
        }
    }
}

pub(super) fn validate_direction_ref(what: &str, dir_ref: &DirectionRef) -> Result<(), String> {
    match dir_ref {
        DirectionRef::Named(name) => {
            if name.trim().is_empty() {
                return Err(format!("{what} name must not be empty"));
            }
            Ok(())
        }
        DirectionRef::Vector(vec) => validate_nonzero_vec3(what, *vec).map(|_| ()),
    }
}

pub(super) fn validate_datum_plane(params: &DatumPlaneParams) -> Result<(), String> {
    validate_optional_name("datum plane", params.name.as_deref())?;
    if let Some(plane_name) = params.plane.as_deref()
        && plane_name.trim().is_empty()
    {
        return Err("datum plane reference must not be empty".to_owned());
    }
    if !params.offset.is_finite() {
        return Err(format!(
            "`offset` is {}; datum plane offset must be finite",
            params.offset
        ));
    }
    if let Some(origin) = params.origin {
        validate_finite_vec3("datum plane origin", origin)?;
    }
    let normal = match params.normal {
        Some(normal) => Some(validate_nonzero_vec3("datum plane normal", normal)?),
        None => None,
    };
    if let Some(x_axis) = params.x_axis {
        let x_vec = validate_nonzero_vec3("datum plane x_axis", x_axis)?;
        if let Some(n_vec) = normal
            && (x_vec - n_vec * x_vec.dot(n_vec)).normalized().is_none()
        {
            return Err("datum plane `x_axis` must not be parallel to `normal`".to_owned());
        }
    }
    validate_unit(params.unit.as_deref())
}

pub(super) fn validate_datum_axis(params: &DatumAxisParams) -> Result<(), String> {
    validate_optional_name("datum axis", params.name.as_deref())?;
    if let Some(axis_name) = params.axis.as_deref()
        && axis_name.trim().is_empty()
    {
        return Err("datum axis reference must not be empty".to_owned());
    }
    if params.axis.is_none() && params.direction.is_none() {
        return Err("datum axis must specify either `axis` or `direction`".to_owned());
    }
    if let Some(origin) = params.origin {
        validate_finite_vec3("datum axis origin", origin)?;
    }
    if let Some(direction) = params.direction {
        validate_nonzero_vec3("datum axis direction", direction)?;
    }
    validate_unit(params.unit.as_deref())
}

pub(super) fn validate_chamfer(params: &ChamferParams) -> Result<(), String> {
    if params.id.trim().is_empty() {
        return Err("a chamfer names the body it edits, and this one names none".to_owned());
    }
    match (params.distance_a, params.distance_b, params.angle) {
        (Some(_), Some(_), Some(_)) | (Some(_), None, Some(_)) | (None, Some(_), Some(_)) => {
            return Err("chamfer cannot combine `distance_a`/`distance_b` with `angle`".to_owned());
        }
        (Some(_), None, None) | (None, Some(_), None) => {
            return Err(
                "asymmetric chamfer requires both `distance_a` and `distance_b`".to_owned(),
            );
        }
        (Some(d_a), Some(d_b), None) => {
            if !d_a.is_finite() || d_a <= 0.0 {
                return Err(format!(
                    "`distance_a` is {d_a}; asymmetric chamfer distance must be finite and positive"
                ));
            }
            if !d_b.is_finite() || d_b <= 0.0 {
                return Err(format!(
                    "`distance_b` is {d_b}; asymmetric chamfer distance must be finite and positive"
                ));
            }
        }
        (None, None, Some(angle)) => {
            if !params.distance.is_finite() || params.distance <= 0.0 {
                return Err(format!(
                    "`distance` is {}; chamfer distance must be finite and positive",
                    params.distance
                ));
            }
            if !angle.is_finite() || angle <= 0.0 || angle >= 180.0 {
                return Err(format!(
                    "`angle` is {angle}; chamfer angle must be finite and strictly between 0 and 180 degrees"
                ));
            }
        }
        (None, None, None) => {
            if !params.distance.is_finite() || params.distance <= 0.0 {
                return Err(format!(
                    "`distance` is {}; chamfer distance must be finite and positive",
                    params.distance
                ));
            }
        }
    }
    validate_edge_selectors(
        "chamfer",
        params.edges.as_deref(),
        params.edge_ids.as_deref(),
        params.seed_edge,
        params.selector.as_ref(),
        true,
    )?;
    validate_angle_tolerance(params.angle_tolerance)
}

pub(super) fn validate_fillet_radius_law(law: &FilletRadiusLaw) -> Result<(), String> {
    let check_r = |what: &str, r: f64| -> Result<(), String> {
        if !r.is_finite() || r <= 0.0 {
            return Err(format!(
                "`{what}` is {r}; variable fillet radius must be finite and positive"
            ));
        }
        Ok(())
    };
    match law {
        FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => {
            check_r("r0", *r0)?;
            check_r("r1", *r1)
        }
        FilletRadiusLaw::Table { samples } => {
            if samples.is_empty() {
                return Err("variable fillet `table` law requires at least one sample".to_owned());
            }
            for (s, r) in samples {
                if !s.is_finite() || !(0.0..=1.0).contains(s) {
                    return Err(format!(
                        "variable fillet `table` sample parameter {s} must be finite and in [0, 1]"
                    ));
                }
                check_r("table radius", *r)?;
            }
            Ok(())
        }
    }
}

pub(super) fn validate_fillet_variable(params: &FilletVariableParams) -> Result<(), String> {
    if params.id.trim().is_empty() {
        return Err(
            "a variable fillet names the body it rounds, and this one names none".to_owned(),
        );
    }
    let has_single = params.edge.is_some() || params.edge_id.is_some();
    let has_multi_idx = params.edges.as_ref().is_some_and(|v| !v.is_empty());
    let has_multi_id = params.edge_ids.as_ref().is_some_and(|v| !v.is_empty());
    if !has_single && !has_multi_idx && !has_multi_id {
        return Err(
            "a variable fillet names the edge it rounds, and this one names none".to_owned(),
        );
    }
    if let Some(cw) = params.chordal_width {
        if params.continuity == Some(BlendContinuityMode::G2) {
            return Err(
                "variable fillet cannot combine `continuity: \"g2\"` with `chordal_width`"
                    .to_owned(),
            );
        }
        if !cw.is_finite() || cw <= 0.0 {
            return Err(format!(
                "`chordal_width` is {cw}; variable fillet chordal width must be finite and positive"
            ));
        }
    } else if let Some(law) = &params.law {
        validate_fillet_radius_law(law)?;
    } else {
        if !params.r0.is_finite() || params.r0 <= 0.0 {
            return Err(format!(
                "`r0` is {}; variable fillet radius must be finite and positive",
                params.r0
            ));
        }
        if !params.r1.is_finite() || params.r1 <= 0.0 {
            return Err(format!(
                "`r1` is {}; variable fillet radius must be finite and positive",
                params.r1
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_draft(params: &DraftParams) -> Result<(), String> {
    if params.id.trim().is_empty() {
        return Err("a draft names the body it tilts, and this one names none".to_owned());
    }
    if let Some(selector) = &params.selector {
        if !params.faces.is_empty() || params.face_ids.is_some() {
            return Err(
                "draft cannot combine `selector` with explicit `faces` or `face_ids`".to_owned(),
            );
        }
        selector.validate()?;
    } else if params.faces.is_empty() && params.face_ids.as_ref().is_none_or(Vec::is_empty) {
        return Err("a draft selects one or more faces, and this one selects none".to_owned());
    }
    validate_plane_ref("neutral_plane", &params.neutral_plane)?;
    validate_direction_ref("pull_direction", &params.pull_direction)?;
    if !params.angle_degrees.is_finite()
        || params.angle_degrees == 0.0
        || params.angle_degrees.abs() >= 90.0
    {
        return Err(format!(
            "`angle_degrees` is {}; draft angle must be finite, non-zero, and strictly under 90 degrees",
            params.angle_degrees
        ));
    }
    validate_unit(params.unit.as_deref())
}

pub(super) fn validate_sweep(params: &SweepParams) -> Result<(), String> {
    validate_optional_name("sweep", params.name.as_deref())?;
    if let Some(on) = params.on.as_deref()
        && on.trim().is_empty()
    {
        return Err("sweep `on` feature reference must not be empty".to_owned());
    }
    if let Some(profile) = params.profile.as_deref()
        && profile.trim().is_empty()
    {
        return Err("sweep `profile` reference must not be empty".to_owned());
    }
    if params.on.is_none() && params.profile.is_none() && params.source.is_none() {
        return Err(
            "a sweep names the profile or outline it carries, and this one names none".to_owned(),
        );
    }
    if params.path.is_none() && params.spine.is_none() && params.spine_sketch_3d.is_none() {
        return Err("a sweep needs a `path`, `spine`, or `spine_sketch_3d`".to_owned());
    }
    if let Some(sk_id) = params.spine_sketch_3d.as_deref()
        && sk_id.trim().is_empty()
    {
        return Err("sweep `spine_sketch_3d` reference must not be empty".to_owned());
    }
    if let Some(path) = &params.path {
        match path {
            SweepPath::Text(text) => {
                if text.trim().is_empty() {
                    return Err("a sweep needs a non-empty `path`".to_owned());
                }
            }
            SweepPath::Points(points) => {
                if points.len() < 2 {
                    return Err("sweep `path` needs at least two 3D points".to_owned());
                }
                for point in points {
                    validate_finite_vec3("sweep path point", *point)?;
                }
                if points.windows(2).any(|pair| {
                    Point3::new(pair[0][0], pair[0][1], pair[0][2])
                        .distance(Point3::new(pair[1][0], pair[1][1], pair[1][2]))
                        <= 0.0
                }) {
                    return Err("sweep `path` consecutive points must not coincide".to_owned());
                }
            }
            SweepPath::Curve(curve) => {
                curve.to_curve_def()?;
            }
        }
    }
    if let Some(spine) = &params.spine {
        spine.to_curve_def()?;
    }
    if let Some(plane_ref) = &params.plane {
        validate_plane_ref("sweep plane", plane_ref)?;
    }
    if let Some(twist) = params.twist_degrees
        && !twist.is_finite()
    {
        return Err(format!("`twist_degrees` is {twist}; twist must be finite"));
    }
    if let Some(twist) = params.twist_radians
        && !twist.is_finite()
    {
        return Err(format!("`twist_radians` is {twist}; twist must be finite"));
    }
    if !params.end_scale.is_finite() || params.end_scale <= 0.0 {
        return Err(format!(
            "`end_scale` is {}; end scale must be finite and positive",
            params.end_scale
        ));
    }
    if let Some(law) = &params.twist_law {
        law.validate("sweep `twist_law`")?;
    }
    if let Some(law) = &params.scale_law {
        let closed_spine = params
            .spine
            .as_deref()
            .or(match &params.path {
                Some(SweepPath::Curve(c)) => Some(c.as_ref()),
                _ => None,
            })
            .is_some_and(|curve| match curve {
                SweepCurve::Circle { span, .. } | SweepCurve::Ellipse { span, .. } => {
                    span.abs() >= std::f64::consts::TAU - 1e-5
                }
                SweepCurve::Nurbs { control, .. } => {
                    control.len() >= 2
                        && Point3::new(control[0][0], control[0][1], control[0][2]).distance(
                            Point3::new(
                                control[control.len() - 1][0],
                                control[control.len() - 1][1],
                                control[control.len() - 1][2],
                            ),
                        ) <= 1e-5
                }
                SweepCurve::Line { .. } => false,
            });
        let periodic = closed_spine
            && matches!(law, SweepLaw::CubicSpline { knots }
                if knots.len() >= 2 && (knots[0].1 - knots[knots.len() - 1].1).abs() <= 1e-6);
        law.validate_positive("sweep `scale_law`", periodic)?;
    }
    if let Some(inner_radius) = params.inner_radius
        && (!inner_radius.is_finite() || inner_radius <= 0.0)
    {
        return Err(format!(
            "`inner_radius` is {inner_radius}; hollow sweep inner radius must be finite and positive"
        ));
    }
    validate_unit(params.unit.as_deref())
}

pub(super) fn validate_inline_profile_loop(
    context: &str,
    points: &[[f64; 2]],
    arcs: &[ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> Result<(), String> {
    if points.len() < 3 {
        return Err(format!(
            "{context} inline `points` needs at least 3 vertices"
        ));
    }
    if points
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        return Err(format!(
            "{context} inline `points` must have finite coordinates"
        ));
    }
    for arc in arcs {
        if arc.after >= points.len() || !arc.through[0].is_finite() || !arc.through[1].is_finite() {
            return Err(format!("{context} has an invalid arc"));
        }
    }
    for hole in holes {
        if hole.len() < 3 || hole.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
            return Err(format!("{context} has an invalid hole loop"));
        }
    }
    Ok(())
}

pub(super) fn validate_loft(params: &LoftParams) -> Result<(), String> {
    validate_optional_name("loft", params.name.as_deref())?;
    if params.sections.len() < 2 {
        return Err("a loft needs at least two sections".to_owned());
    }
    for (idx, section) in params.sections.iter().enumerate() {
        let context = format!("loft section {idx}");
        match (&section.feature, &section.points) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{context} cannot specify both `feature` and inline `points`"
                ));
            }
            (None, None) => {
                return Err(format!(
                    "{context} must specify either `feature` or inline `points`"
                ));
            }
            (Some(feature), None) => {
                if feature.trim().is_empty() {
                    return Err(format!("{context} `feature` must not be empty"));
                }
            }
            (None, Some(points)) => {
                validate_inline_profile_loop(&context, points, &section.arcs, &section.holes)?;
            }
        }
        if let Some(plane_ref) = &section.plane {
            validate_plane_ref("loft section plane", plane_ref)?;
        }
        if !section.at.is_finite() {
            return Err(format!("{context} `at` offset must be finite"));
        }
        validate_unit(section.unit.as_deref())?;
    }
    if let Some(dir) = &params.start_tangent {
        validate_direction_ref("loft start_tangent", dir)?;
    }
    if let Some(dir) = &params.end_tangent {
        validate_direction_ref("loft end_tangent", dir)?;
    }
    if !params.start_magnitude.is_finite() || params.start_magnitude <= 0.0 {
        return Err(format!(
            "`start_magnitude` is {}; loft tangent magnitude must be finite and positive",
            params.start_magnitude
        ));
    }
    if !params.end_magnitude.is_finite() || params.end_magnitude <= 0.0 {
        return Err(format!(
            "`end_magnitude` is {}; loft tangent magnitude must be finite and positive",
            params.end_magnitude
        ));
    }
    for guide in &params.guides {
        guide.to_curve_def()?;
    }
    if !params.guides.is_empty() && (params.start_tangent.is_some() || params.end_tangent.is_some())
    {
        return Err("loft cannot combine `guides` with `start_tangent`/`end_tangent`".to_owned());
    }
    Ok(())
}

pub(super) fn validate_target_id(what: &str, id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err(format!(
            "a {what} command names the body it edits, and this one names none"
        ));
    }
    Ok(())
}

pub(super) fn validate_non_empty_faces(what: &str, faces: &[u64]) -> Result<(), String> {
    if faces.is_empty() {
        return Err(format!(
            "{what} selects one or more faces, and this one selects none"
        ));
    }
    Ok(())
}

pub(super) fn validate_offset_faces(params: &OffsetFacesParams) -> Result<(), String> {
    validate_target_id("offset_faces", &params.id)?;
    validate_non_empty_faces("offset_faces", &params.faces)?;
    if !params.distance.is_finite() {
        return Err(format!(
            "`distance` is {}; offset distance must be finite",
            params.distance
        ));
    }
    validate_optional_name("offset_faces", params.name.as_deref())
}

pub(super) fn validate_move_faces(params: &MoveFacesParams) -> Result<(), String> {
    validate_target_id("move_faces", &params.id)?;
    validate_non_empty_faces("move_faces", &params.faces)?;
    validate_finite_vec3("move_faces translation", params.translation)?;
    validate_optional_name("move_faces", params.name.as_deref())
}

pub(super) fn validate_replace_face(params: &ReplaceFaceParams) -> Result<(), String> {
    validate_target_id("replace_face", &params.id)?;
    params.surface.to_surface_def()?;
    validate_optional_name("replace_face", params.name.as_deref())
}

pub(super) fn validate_delete_faces(params: &DeleteFacesParams) -> Result<(), String> {
    validate_target_id("delete_faces", &params.id)?;
    validate_non_empty_faces("delete_faces", &params.faces)?;
    validate_optional_name("delete_faces", params.name.as_deref())
}

pub(super) fn validate_defeature(params: &DefeatureParams) -> Result<(), String> {
    validate_target_id("defeature", &params.id)?;
    if params.mode == DefeatureMode::Faces {
        validate_non_empty_faces("defeature", &params.faces)?;
    }
    if let Some(tol) = params.linear_tolerance
        && (!tol.is_finite() || tol < 0.0)
    {
        return Err(format!(
            "`linear_tolerance` is {tol}; linear tolerance must be finite and non-negative"
        ));
    }
    validate_angle_tolerance(params.angular_tolerance)?;
    validate_optional_name("defeature", params.name.as_deref())
}

pub(super) fn validate_heal(params: &HealParams) -> Result<(), String> {
    validate_target_id("heal", &params.id)?;
    if !params.sew_tolerance.is_finite() || params.sew_tolerance < 0.0 {
        return Err(format!(
            "`sew_tolerance` is {}; sew tolerance must be finite and non-negative",
            params.sew_tolerance
        ));
    }
    if !params.min_edge_length.is_finite() || params.min_edge_length < 0.0 {
        return Err(format!(
            "`min_edge_length` is {}; minimum edge length must be finite and non-negative",
            params.min_edge_length
        ));
    }
    if let Some(preset) = params.preset.as_deref()
        && !matches!(preset, "default" | "industrial")
    {
        return Err(format!(
            "`preset` is `{preset}`; heal preset must be `default` or `industrial`"
        ));
    }
    validate_optional_name("heal", params.name.as_deref())
}

pub(super) fn validate_extrude_to_limit(params: &ExtrudeToLimitParams) -> Result<(), String> {
    validate_optional_name("extrude_to_limit", params.name.as_deref())?;
    validate_unit(params.unit.as_deref())?;
    match (&params.profile, &params.points) {
        (Some(_), Some(_)) => {
            return Err(
                "extrude_to_limit cannot specify both `profile` and inline `points`".to_owned(),
            );
        }
        (None, None) => {
            return Err(
                "extrude_to_limit must specify either `profile` or inline `points`".to_owned(),
            );
        }
        (Some(profile), None) => {
            if profile.trim().is_empty() {
                return Err("extrude_to_limit `profile` must not be empty".to_owned());
            }
        }
        (None, Some(points)) => {
            validate_inline_profile_loop("extrude_to_limit", points, &params.arcs, &params.holes)?;
        }
    }
    if let Some(plane_ref) = &params.plane {
        validate_plane_ref("extrude_to_limit plane", plane_ref)?;
    }
    if !params.at.is_finite() {
        return Err(format!(
            "`at` is {}; extrude_to_limit plane offset must be finite",
            params.at
        ));
    }
    if !params.offset.is_finite() || params.offset < 0.0 {
        return Err(format!(
            "`offset` is {}; extrude_to_limit offset must be finite and non-negative",
            params.offset
        ));
    }
    if !params.below.is_finite() || params.below < 0.0 {
        return Err(format!(
            "`below` is {}; extrude_to_limit below distance must be finite and non-negative",
            params.below
        ));
    }
    if !params.thickness.is_finite() || params.thickness < 0.0 {
        return Err(format!(
            "`thickness` is {}; thin-wall thickness must be finite and non-negative",
            params.thickness
        ));
    }
    if params.limit == LimitKind::Offset {
        if params.offset <= 0.0 && params.below <= 0.0 {
            return Err(
                "extrude_to_limit with `offset` limit requires positive `offset` or `below`"
                    .to_owned(),
            );
        }
    } else if params.target.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return Err(
            "extrude_to_limit with a body limit requires a non-empty `target` body".to_owned(),
        );
    }
    Ok(())
}

pub(super) fn validate_fillet_tritangent(params: &FilletTritangentParams) -> Result<(), String> {
    validate_target_id("fillet_tritangent", &params.id)?;
    if params.face_a == params.face_b
        || params.face_a == params.face_c_remove
        || params.face_b == params.face_c_remove
    {
        return Err(
            "fillet_tritangent requires three distinct faces (`face_a`, `face_b`, `face_c_remove`)"
                .to_owned(),
        );
    }
    validate_optional_name("fillet_tritangent", params.name.as_deref())
}

pub(super) fn validate_fillet_face_to_face(params: &FilletFaceToFaceParams) -> Result<(), String> {
    validate_target_id("fillet_face_to_face", &params.id)?;
    if params.face_a == params.face_b {
        return Err(
            "fillet_face_to_face requires two distinct faces (`face_a` and `face_b`)".to_owned(),
        );
    }
    if !params.radius.is_finite() || params.radius <= 0.0 || params.radius > 100.0 {
        return Err(format!(
            "`radius` is {}; fillet_face_to_face radius must be finite and in (0, 100]",
            params.radius
        ));
    }
    validate_optional_name("fillet_face_to_face", params.name.as_deref())
}

pub(super) fn validate_fillet_vertex_setback(
    params: &FilletVertexSetbackParams,
) -> Result<(), String> {
    validate_target_id("fillet_vertex_setback", &params.id)?;
    if params.edge_setbacks.is_empty() {
        if !params.radius.is_finite() || params.radius <= 0.0 || params.radius > 100.0 {
            return Err(format!(
                "`radius` is {}; fillet_vertex_setback radius must be finite and in (0, 100]",
                params.radius
            ));
        }
        if !params.setback.is_finite() || params.setback <= params.radius || params.setback > 200.0
        {
            return Err(format!(
                "`setback` is {}; fillet_vertex_setback setback must be finite, strictly greater than radius ({}), and <= 200",
                params.setback, params.radius
            ));
        }
    } else {
        if params.edge_setbacks.len() < 3 {
            return Err(
                "fillet_vertex_setback `edge_setbacks` requires at least 3 incident edges"
                    .to_owned(),
            );
        }
        let mut seen = std::collections::BTreeSet::new();
        for spec in &params.edge_setbacks {
            if !seen.insert(spec.edge) {
                return Err(format!(
                    "duplicate edge {} in fillet_vertex_setback `edge_setbacks`",
                    spec.edge
                ));
            }
            if !spec.radius.is_finite() || spec.radius <= 0.0 || spec.radius > 100.0 {
                return Err(format!(
                    "edge {} `radius` is {}; must be finite and in (0, 100]",
                    spec.edge, spec.radius
                ));
            }
            if !spec.setback.is_finite() || spec.setback <= spec.radius || spec.setback > 200.0 {
                return Err(format!(
                    "edge {} `setback` is {}; must be finite, strictly greater than radius ({}), and <= 200",
                    spec.edge, spec.setback, spec.radius
                ));
            }
        }
    }
    validate_optional_name("fillet_vertex_setback", params.name.as_deref())
}

pub(super) fn validate_concatenate_surfaces(
    params: &ConcatenateSurfacesParams,
) -> Result<(), String> {
    if params.patches.is_empty() {
        return Err("concatenate_surfaces requires at least one NURBS surface patch".to_owned());
    }
    for patch in &params.patches {
        patch.to_nurbs_surface()?;
    }
    if !matches!(params.continuity.as_str(), "G1" | "G2") {
        return Err(format!(
            "`continuity` is `{}`; expected `G1` or `G2`",
            params.continuity
        ));
    }
    if let Some(tol) = params.tolerance
        && (!tol.is_finite() || tol <= 0.0)
    {
        return Err(format!(
            "`tolerance` is {tol}; concatenate_surfaces tolerance must be finite and positive"
        ));
    }
    validate_optional_name("concatenate_surfaces", params.name.as_deref())
}

pub(super) fn validate_fill_n_sided(params: &FillNSidedParams) -> Result<(), String> {
    if params.curves.len() < 3 {
        return Err("fill_n_sided requires at least 3 boundary curves".to_owned());
    }
    if params.tangents.len() != params.curves.len() {
        return Err(format!(
            "fill_n_sided requires one tangent per curve ({} curves, {} tangents)",
            params.curves.len(),
            params.tangents.len()
        ));
    }
    for curve in &params.curves {
        curve.to_nurbs_curve()?;
    }
    for tangent in &params.tangents {
        validate_finite_vec3("fill_n_sided tangent", *tangent)?;
    }
    if let Some(tol) = params.tolerance
        && (!tol.is_finite() || tol <= 0.0)
    {
        return Err(format!(
            "`tolerance` is {tol}; fill_n_sided tolerance must be finite and positive"
        ));
    }
    validate_optional_name("fill_n_sided", params.name.as_deref())
}

/// Validate [`PartitionParams`] for `doc.partition`.
pub fn validate_partition(params: &PartitionParams) -> Result<(), String> {
    if params.bodies.is_empty() {
        return Err("partition requires at least one body".to_owned());
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in &params.bodies {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("partition body IDs must not be blank".to_owned());
        }
        if !seen.insert(trimmed) {
            return Err(format!("duplicate partition body `{trimmed}`"));
        }
    }
    if let Some(tol) = params.fuzzy_tolerance
        && (!tol.is_finite() || tol <= 0.0)
    {
        return Err(format!(
            "`fuzzy_tolerance` is {tol}; partition fuzzy_tolerance must be finite and positive"
        ));
    }
    match &params.keep {
        PartitionKeepMode::KeepOrigins { indices }
        | PartitionKeepMode::ExcludeOrigins { indices } => {
            if indices.is_empty() {
                return Err("partition origin filter requires at least one body index".to_owned());
            }
            for &idx in indices {
                if idx >= params.bodies.len() {
                    return Err(format!(
                        "partition origin index {idx} is out of range for {} bodies",
                        params.bodies.len()
                    ));
                }
            }
        }
        PartitionKeepMode::AllVolumes
        | PartitionKeepMode::OnlyVolumes
        | PartitionKeepMode::Sheets
        | PartitionKeepMode::Wires => {}
    }
    Ok(())
}
