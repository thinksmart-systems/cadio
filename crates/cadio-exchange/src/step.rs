//! STEP (ISO 10303-21 AP214/AP242) for the solids Cadio states exactly.
//!
//! The subset is stated, not implied: solids whose faces are planes bounded by straight
//! segments, plus lateral faces that are cylinders, cones, tori, revolutions or swept walls,
//! bounded by their own curves. What leaves the file is the model's own definition of each
//! surface — a cylinder's axis and origin, a cone's apex and slope, a torus's two radii, a
//! revolution's generator and axis — so a body written and read back has the same structure,
//! the same volume and the same area. Anything else is refused by name rather than skipped:
//! a reader that ignores what it does not understand reports a smaller solid than the file
//! holds, and a writer that approximates reports a solid the file does not have.
//!
//! A coedge's rim travels too: when it states a pcurve, the edge's curve is wrapped in a
//! `SURFACE_CURVE` and each pcurve names the surface whose parameters it is written in
//! (docs/adr/0037). The numbers are that surface's own parameters, so an angle is never
//! divided by a length unit and a generator's parameter is remapped through its domain.
//!
//! The file's length unit is the millimetre, whatever unit the document is written in; a file
//! read from elsewhere may state any SI prefix of the metre or a conversion such as the inch,
//! and its numbers are read into the document's unit. The document's own unit is recorded in
//! the file description, so a round trip hands back the numbers, and the unit, that it was
//! given, while a reader of the file alone is told what the numbers mean.
//!
//! Reading is organized in three explicit stages without silent tolerance inflation
//! (geometric healing belongs strictly to kernel M5 per `docs/provenance.md`):
//!
//! 1. **Stage 1 — Part 21 Lex & Entity Graph**: Tokenize `HEADER` and `DATA`,
//!    parse simple `#id = TYPE(...);` and complex `#id = ( TYPE_A(...) TYPE_B(...) );`
//!    instances, and validate the length unit.
//! 2. **Stage 2 — Analytic / NURBS / pcurve Translation**: Translate analytic curves/surfaces,
//!    polynomial and rational NURBS (`RATIONAL_B_SPLINE_CURVE`, `RATIONAL_B_SPLINE_SURFACE`),
//!    coedge pcurves, product/assembly hierarchy (`PRODUCT`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`,
//!    `AXIS2_PLACEMENT_3D`), and CAx-IF presentation styles (`COLOUR_RGB`, `STYLED_ITEM`).
//! 3. **Stage 3 — Post-Import Diagnostic Report**: Inspect shell edge pairing, boundary
//!    openness, and part/style metadata into `StepSewingDiagnostic` and `StepImportReport`
//!    without mutating geometry or widening tolerances.
//!
//! Two things about the model are not in the file, because a STEP file states geometry
//! rather than how it was made: `Body::sweep` comes back as `None`, and entity identities are
//! assigned in the order the entities are read. The tolerance **is** in the file: the writer
//! records the bound the body claims and the reader restores it, falling back to a bound
//! derived from the extent only when a file states none.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop,
    OccurrencePlacement, PCurve, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    Unit, Vector2, Vector3, Vertex,
};

/// The phrase in the file description that says which unit the document was written in.
const DESCRIPTION_UNIT: &str = "document unit: ";
/// The body's own tolerance, written after the unit so a round trip restores it instead of
/// re-deriving a different one from the extent.
const DESCRIPTION_TOLERANCE: &str = "; tolerance: ";

/// Why a body could not be written, or a file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepError {
    /// The file could not be read or written.
    Io(String),
    /// A statement is not the Part 21 syntax this subset reads, at this line.
    Malformed { line: usize, what: String },
    /// An entity name this subset does not know, named so a refusal says which.
    Unknown { entity: String },
    /// A body or a file outside the subset, with the reason and the name it refuses.
    Unsupported(String),
}

impl std::fmt::Display for StepError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StepError::Io(what) => formatter.write_str(what),
            StepError::Malformed { line, what } => write!(formatter, "line {line}: {what}"),
            StepError::Unknown { entity } => {
                write!(
                    formatter,
                    "the entity `{entity}` is not one this subset reads"
                )
            }
            StepError::Unsupported(what) => formatter.write_str(what),
        }
    }
}

impl std::error::Error for StepError {}

/// Write a body as STEP, in `unit`, with millimetres as the file's length unit.
pub fn write_step(path: &Path, body: &Body, unit: Unit) -> Result<(), StepError> {
    let text = step_text(body, unit)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Sewing / boundary-closure diagnostics collected in Stage 3 without mutating geometry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepSewingDiagnostic {
    pub total_edges: usize,
    pub paired_edges: usize,
    pub open_edges: usize,
    pub closed: bool,
    pub warnings: Vec<String>,
}

/// Post-import report combining STEP metadata, CAx-IF color, unit, and sewing diagnostics.
#[derive(Clone, Debug, PartialEq)]
pub struct StepImportReport {
    pub part_name: Option<String>,
    pub color_rgb: Option<[f64; 3]>,
    pub unit: Unit,
    pub diagnostic: StepSewingDiagnostic,
}

fn read_step_text(path: &Path) -> Result<String, StepError> {
    let bytes = std::fs::read(path)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Read STEP back into a closed solid body and the unit the file says the document is written in.
pub fn read_step(path: &Path) -> Result<(Body, Unit), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    Ok((part.build(unit)?, unit))
}

/// Read STEP into a closed solid body converted into `target_unit`.
pub fn read_step_as(path: &Path, target_unit: Unit) -> Result<(Body, Unit), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    Ok((part.build(target_unit)?, target_unit))
}

/// Read STEP into a `Body` together with a non-mutating Stage 3 `StepImportReport`.
///
/// Unlike `read_step`, shells with open boundary edges are returned as `BodyKind::Sheet`
/// with honest `open_edges` counts and warnings in `StepSewingDiagnostic` instead of being
/// silently healed or rejected.
pub fn read_step_with_report(path: &Path) -> Result<(Body, StepImportReport), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    let (body, diagnostic) = part.build_with_diagnostic(unit)?;
    let part_name = part.primary_part_name();
    let color_rgb = part.primary_color_rgb();
    Ok((
        body,
        StepImportReport {
            part_name,
            color_rgb,
            unit,
            diagnostic,
        },
    ))
}

/// Read STEP into a `Body` converted to `target_unit` together with a Stage 3 `StepImportReport`.
pub fn read_step_with_report_as(
    path: &Path,
    target_unit: Unit,
) -> Result<(Body, StepImportReport), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let (body, diagnostic) = part.build_with_diagnostic(target_unit)?;
    let part_name = part.primary_part_name();
    let color_rgb = part.primary_color_rgb();
    Ok((
        body,
        StepImportReport {
            part_name,
            color_rgb,
            unit: target_unit,
            diagnostic,
        },
    ))
}

/// Read STEP into a `Body`, Stage 3 `StepImportReport`, and semantic `StepPmiData`.
pub fn read_step_with_pmi(path: &Path) -> Result<(Body, StepImportReport, StepPmiData), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    let (body, diagnostic) = part.build_with_diagnostic(unit)?;
    let pmi = part.extract_pmi(unit)?;
    let part_name = part.primary_part_name();
    let color_rgb = part.primary_color_rgb();
    Ok((
        body,
        StepImportReport {
            part_name,
            color_rgb,
            unit,
            diagnostic,
        },
        pmi,
    ))
}

/// Read STEP into a `Body` converted to `target_unit`, Stage 3 `StepImportReport`, and semantic `StepPmiData`.
pub fn read_step_with_pmi_as(
    path: &Path,
    target_unit: Unit,
) -> Result<(Body, StepImportReport, StepPmiData), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let (body, diagnostic) = part.build_with_diagnostic(target_unit)?;
    let pmi = part.extract_pmi(target_unit)?;
    let part_name = part.primary_part_name();
    let color_rgb = part.primary_color_rgb();
    Ok((
        body,
        StepImportReport {
            part_name,
            color_rgb,
            unit: target_unit,
            diagnostic,
        },
        pmi,
    ))
}

/// Millimetres per unit, so a document in any unit becomes the file's one unit.
fn millimetres_per(unit: Unit) -> f64 {
    match unit {
        Unit::Millimetre => 1.0,
        Unit::Centimetre => 10.0,
        Unit::Metre => 1000.0,
        Unit::Inch => 25.4,
    }
}

/// A number as Part 21 writes it: short, and exactly the number it came from.
fn real(value: f64) -> String {
    let text = format!("{value}");
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

fn flag(value: bool) -> &'static str {
    if value { ".T." } else { ".F." }
}

fn references(numbers: &[u64]) -> String {
    let items: Vec<String> = numbers.iter().map(|number| format!("#{number}")).collect();
    format!("({})", items.join(","))
}

/// Reverse a 3D NURBS curve in place of its parameterization (`C_rev(t) = C(1 - t)`).
fn reverse_nurbs_curve(curve: &cadio_model::NurbsCurve) -> cadio_model::NurbsCurve {
    let u_min = curve.knots.first().copied().unwrap_or(0.0);
    let u_max = curve.knots.last().copied().unwrap_or(1.0);
    let mut control = curve.control.clone();
    control.reverse();
    let mut weights = curve.weights.clone();
    weights.reverse();
    let knots = curve
        .knots
        .iter()
        .rev()
        .map(|&k| u_min + u_max - k)
        .collect();
    cadio_model::NurbsCurve {
        degree: curve.degree,
        control,
        weights,
        knots,
    }
}

/// Reverse a 2D NURBS curve in place of its parameterization (`C_rev(t) = C(1 - t)`).
fn reverse_nurbs_curve2(curve: &cadio_model::NurbsCurve2) -> cadio_model::NurbsCurve2 {
    let u_min = curve.knots.first().copied().unwrap_or(0.0);
    let u_max = curve.knots.last().copied().unwrap_or(1.0);
    let mut control = curve.control.clone();
    control.reverse();
    let mut weights = curve.weights.clone();
    weights.reverse();
    let knots = curve
        .knots
        .iter()
        .rev()
        .map(|&k| u_min + u_max - k)
        .collect();
    cadio_model::NurbsCurve2 {
        degree: curve.degree,
        control,
        weights,
        knots,
    }
}

/// Reverse a 2D coedge pcurve so `rev.point_at(t) == pcurve.point_at(1 - t)`.
fn reverse_pcurve(pcurve: &PCurve) -> PCurve {
    match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: *to,
            to: *from,
        },
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span,
            span: -span,
        },
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        },
        PCurve::Nurbs2(nurbs) => PCurve::Nurbs2(reverse_nurbs_curve2(nurbs)),
    }
}

/// Reverse a 3D `CurveDef` so `rev.point_at(t) == curve.point_at(1 - t)`.
fn reverse_curve_def(curve: &CurveDef, tolerance: f64) -> Result<CurveDef, StepError> {
    Ok(match curve {
        CurveDef::Line {
            direction, length, ..
        } => CurveDef::Line {
            origin: curve.point_at(1.0),
            direction: *direction * -1.0,
            length: *length,
        },
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span,
            span: -span,
        },
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        },
        CurveDef::Nurbs(nurbs) => CurveDef::Nurbs(reverse_nurbs_curve(nurbs)),
        CurveDef::CylinderSeam { .. } => {
            let spline = fitted_seam(curve, tolerance)?;
            CurveDef::Nurbs(reverse_nurbs_curve(&spline))
        }
    })
}

/// The point a curve starts at, which is where an edge on it must start too.
fn curve_start(curve: &CurveDef) -> Point3 {
    match curve.clone() {
        CurveDef::Nurbs(_) => curve.point_at(0.0),
        CurveDef::Line { origin, .. } => origin,
        // A quartic seam is not written to STEP; where it starts is still a point, and asking
        // for it must not be an error the caller has to handle.
        CurveDef::CylinderSeam { .. } => curve.point_at(0.0),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            ..
        } => {
            let (u, v) = CurveDef::basis(normal);
            let along = u * (radius * start.cos()) + v * (radius * start.sin());
            centre + along
        }
        CurveDef::Ellipse { .. } => curve.point_at(0.0),
    }
}

/// The file a body writes, without writing it: a caller that writes several can refuse the
/// whole set before any file exists.
pub fn step_text(body: &Body, unit: Unit) -> Result<String, StepError> {
    step_text_with_pmi(body, unit, Unit::Millimetre, &StepPmiData::default())
}

/// Write a body as STEP in `document_unit`, encoding file geometry in explicit `file_unit`.
pub fn write_step_in_unit(
    path: &Path,
    body: &Body,
    document_unit: Unit,
    file_unit: Unit,
) -> Result<(), StepError> {
    let text = step_text_in_unit(body, document_unit, file_unit)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Render a body as STEP in `document_unit`, encoding file geometry in explicit `file_unit`.
pub fn step_text_in_unit(
    body: &Body,
    document_unit: Unit,
    file_unit: Unit,
) -> Result<String, StepError> {
    step_text_with_pmi(body, document_unit, file_unit, &StepPmiData::default())
}

/// Write a body with semantic AP242 PMI annotations as STEP in explicit `file_unit`.
pub fn write_step_with_pmi(
    path: &Path,
    body: &Body,
    document_unit: Unit,
    file_unit: Unit,
    pmi: &StepPmiData,
) -> Result<(), StepError> {
    let text = step_text_with_pmi(body, document_unit, file_unit, pmi)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Render a body with semantic AP242 PMI annotations as STEP in explicit `file_unit`.
pub fn step_text_with_pmi(
    body: &Body,
    unit: Unit,
    file_unit: Unit,
    pmi: &StepPmiData,
) -> Result<String, StepError> {
    let scale = millimetres_per(unit) / millimetres_per(file_unit);
    let mut entities = Entities::new();

    // A file this reader would refuse is not written: an empty body and a shell or a face
    // without a boundary are the three shapes a solid cannot have.
    if body.shells.is_empty() {
        return Err(StepError::Unsupported(
            "a body with no shell states no solid".to_owned(),
        ));
    }

    let application = entities.add("APPLICATION_CONTEXT", "'automotive design'".to_owned());
    let mech_ctx = entities.add(
        "MECHANICAL_CONTEXT",
        format!("'',#{application},'mechanical'"),
    );
    let unit_ref = emit_unit_entities(&mut entities, file_unit);

    // Vertices first, in the body's order: the file states them once and the reader takes
    // them in the order it meets them.
    let mut vertex_refs = BTreeMap::new();
    for vertex in &body.vertices {
        let point = entities.point(vertex.point, scale);
        let reference = entities.add("VERTEX_POINT", format!("'',#{point}"));
        vertex_refs.insert(vertex.id, reference);
    }

    let mut curve_refs = Vec::with_capacity(body.curves.len());
    for curve in &body.curves {
        curve_refs.push(curve_reference(
            &mut entities,
            curve,
            scale,
            body.tolerance.linear,
        )?);
    }

    let mut surface_refs = Vec::with_capacity(body.surfaces.len());
    for surface in &body.surfaces {
        surface_refs.push(surface_reference(
            &mut entities,
            surface,
            scale,
            body.tolerance.linear,
        )?);
    }

    // Emit `EDGE_CURVE` oriented along `edge.vertices[0] -> edge.vertices[1]`. When an edge's
    // stored curve runs backwards (`edge.vertices[0]` is closer to the curve end than its start),
    // emit a reversed curve definition so STEP readers and round-trips see `.T.` alignment.
    let edge_refs = emit_edge_curves(
        &mut entities,
        body,
        &vertex_refs,
        &curve_refs,
        &surface_refs,
        scale,
    )?;

    for shell in &body.shells {
        if shell.faces.is_empty() {
            return Err(StepError::Unsupported(format!(
                "CLOSED_SHELL: a shell of body {} has no face, so it bounds nothing",
                body.id
            )));
        }
        let mut face_refs = Vec::with_capacity(shell.faces.len());
        for face in &shell.faces {
            if face.loops.is_empty() {
                return Err(StepError::Unsupported(format!(
                    "ADVANCED_FACE: face {} has no loop, so it has no boundary",
                    face.id
                )));
            }
            let surface = *surface_refs.get(face.surface.0).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "ADVANCED_FACE: face {} lies on surface {}, and the body has no such surface",
                    face.id, face.surface.0
                ))
            })?;
            let mut bounds = Vec::with_capacity(face.loops.len());
            for (index, loop_of_coedges) in face.loops.iter().enumerate() {
                let mut oriented = Vec::with_capacity(loop_of_coedges.coedges.len());
                for coedge in &loop_of_coedges.coedges {
                    let edge = *edge_refs.get(&coedge.edge).ok_or_else(|| {
                        StepError::Unsupported(format!(
                            "EDGE_LOOP: face {} uses edge {}, and the body has no such edge",
                            face.id, coedge.edge
                        ))
                    })?;
                    oriented.push(entities.add(
                        "ORIENTED_EDGE",
                        format!(
                            "'',*,*,#{edge},{}",
                            flag(matches!(coedge.sense, Sense::Forward))
                        ),
                    ));
                }
                let edge_loop = entities.add("EDGE_LOOP", format!("'',{}", references(&oriented)));
                // A face that states its own holes says which loop is which; one written before the flag
                // existed keeps the old order — the first loop bounds it and the rest are holes in it.
                //
                // A **band** is neither: its rims are all boundary, so writing one as the outer bound and the
                // next as a hole tells a reader that a cylindrical wall is a plate with a bore in it.
                let band = !face.states_holes()
                    && face.loops.len() > 1
                    && !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }));
                let bound = if face.states_holes() {
                    if loop_of_coedges.internal {
                        "FACE_BOUND"
                    } else {
                        "FACE_OUTER_BOUND"
                    }
                } else if band {
                    "FACE_BOUND"
                } else if index == 0 {
                    "FACE_OUTER_BOUND"
                } else {
                    "FACE_BOUND"
                };
                bounds.push(entities.add(bound, format!("'',#{edge_loop},.T.")));
            }
            face_refs.push(entities.add(
                "ADVANCED_FACE",
                format!(
                    "'',{},#{surface},{}",
                    references(&bounds),
                    flag(matches!(face.sense, Sense::Forward))
                ),
            ));
        }
        let shell_ref = entities.add("CLOSED_SHELL", format!("'',{}", references(&face_refs)));
        entities.add("MANIFOLD_SOLID_BREP", format!("'',#{shell_ref}"));
    }

    if !pmi.is_empty() {
        let prod_ctx = entities.add("PRODUCT_CONTEXT", format!("'',#{application},'mechanical'"));
        let pd_ctx = entities.add(
            "PRODUCT_DEFINITION_CONTEXT",
            format!("'part definition',#{application},'design'"),
        );
        let product = entities.add("PRODUCT", format!("'part','part','',(#{prod_ctx})"));
        let formation = entities.add("PRODUCT_DEFINITION_FORMATION", format!("'','',#{product}"));
        let pd = entities.add(
            "PRODUCT_DEFINITION",
            format!("'design','',#{formation},#{pd_ctx}"),
        );
        let pds = entities.add("PRODUCT_DEFINITION_SHAPE", format!("'','',#{pd}"));
        let _ = mech_ctx;
        emit_pmi_entities(&mut entities, pds, unit_ref, scale, pmi)?;
    }

    let mut text = String::with_capacity(entities.lines.len() * 96);
    text.push_str("ISO-10303-21;\nHEADER;\n");
    let faces = if body
        .surfaces
        .iter()
        .any(|surface| matches!(surface, SurfaceDef::Nurbs(_)))
    {
        "planar, cylindrical, conical and free-form faces"
    } else {
        "planar, cylindrical and conical faces"
    };
    text.push_str(&format!(
        "FILE_DESCRIPTION(('Cadio STEP subset: {faces}; \
         {DESCRIPTION_UNIT}{}{DESCRIPTION_TOLERANCE}{},{},{}'),'2;1');\n",
        unit.as_str(),
        body.tolerance.linear,
        body.tolerance.angular,
        body.tolerance.resolution
    ));
    text.push_str("FILE_NAME('cadio.step','',(''),(''),'cadio','cadio-exchange','');\n");
    text.push_str("FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n");
    text.push_str("ENDSEC;\nDATA;\n");
    for line in &entities.lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(text)
}

/// Write one free-form patch on its own.
///
/// A body is the usual unit, but a patch can be stated and read back without one, which is
/// how the surface round trip is tested: control points, degrees and knots, with no solid
/// around them to confuse the question.
pub fn write_surface(path: &Path, surface: &cadio_model::NurbsSurface) -> Result<(), StepError> {
    let mut entities = Entities::new();
    surface_reference(
        &mut entities,
        &SurfaceDef::nurbs(surface.clone()),
        1.0,
        cadio_model::Tolerance::default().linear,
    )?;
    let mut text = String::from(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Cadio STEP subset: one free-form surface'),'2;1');\n\
         FILE_NAME('surface.step','',(''),(''),'cadio','cadio-exchange','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n",
    );
    for line in &entities.lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Read the one surface a surface file states.
///
/// A surface file carries no unit, so its numbers are millimetres by the same convention the
/// rest of this subset uses.
pub fn read_surface(path: &Path) -> Result<SurfaceDef, StepError> {
    let text = read_step_text(path)?;
    let mut part = Part21::default();
    for (line, statement) in statements(&text) {
        if statement.is_empty() {
            continue;
        }
        if statement.starts_with('#') {
            part.entity(&statement, line)?;
        } else {
            part.header(&statement, line)?;
        }
    }
    let Some((number, entity)) = part.surfaces.first().cloned() else {
        return Err(StepError::Unsupported(
            "the file states no surface this subset reads".to_owned(),
        ));
    };
    resolve_surface(&part, number, &entity, 1.0)
}

/// Entities being written, numbered as they are added.
/// The `B_SPLINE_CURVE_WITH_KNOTS` entity for one polynomial curve.
/// The seam where two equal-radius cylinders meet, as a clamped cubic B-spline.
///
/// Each span is the Hermite cubic through the seam's own endpoints and tangents: `C` at both ends and `C'` at both
/// ends, which makes the chain C¹ by construction — the fourth-order accuracy comes from the tangent being the
/// real derivative rather than a chord. The breaks are found by bisecting whichever span is currently the worst,
/// because uniform spans do not converge: the seam runs nearly vertical where it meets the cylinder's own edge, and
/// a cubic fitted to that reads first-order however many uniform spans it is given (measured: 5.9e-5 halving to
/// 2.9e-7 over seven doublings). A fit that cannot reach the body's tolerance after a thousand spans is refused.
fn fitted_seam(
    seam: &cadio_model::CurveDef,
    tolerance: f64,
) -> Result<cadio_model::NurbsCurve, StepError> {
    const EPS: f64 = 1e-6;
    let derivative = |t: f64| {
        if t <= EPS {
            (seam.point_at(t + EPS) - seam.point_at(t)) * (1.0 / EPS)
        } else if t >= 1.0 - EPS {
            (seam.point_at(t) - seam.point_at(t - EPS)) * (1.0 / EPS)
        } else {
            (seam.point_at(t + EPS) - seam.point_at(t - EPS)) * (0.5 / EPS)
        }
    };
    let build = |breaks: &[f64]| -> Result<cadio_model::NurbsCurve, StepError> {
        let spans = breaks.len() - 1;
        let mut control = Vec::with_capacity(3 * spans + 1);
        let mut knots = vec![0.0; 4];
        for span in 0..spans {
            let [low, high] = [breaks[span], breaks[span + 1]];
            let width = high - low;
            let [start, end] = [seam.point_at(low), seam.point_at(high)];
            // The spans share their endpoints: the first states all four controls, every later one states the
            // three it adds, so the chain has `3 N + 1` of them and one knot span per interval.
            if span == 0 {
                control.push(start);
            }
            control.push(start + derivative(low) * (width / 3.0));
            control.push(end + derivative(high) * (width / -3.0));
            control.push(end);
            if span + 1 < spans {
                knots.extend([high; 3]);
            }
        }
        knots.extend([1.0; 4]);
        let weights = vec![1.0; control.len()];
        cadio_model::NurbsCurve::new(3, control, weights, knots)
            .map_err(|error| StepError::Unsupported(format!("the seam cannot be fitted: {error}")))
    };
    let mut breaks: Vec<f64> = (0..=8).map(|step| step as f64 / 8.0).collect();
    loop {
        let spline = build(&breaks)?;
        let mut worst = (0.0f64, 0usize);
        for span in 0..breaks.len() - 1 {
            let (low, high) = (breaks[span], breaks[span + 1]);
            for fraction in [0.25, 0.5, 0.75] {
                let t = low + fraction * (high - low);
                let deviation = spline.point_at(t).distance(seam.point_at(t));
                if deviation > worst.0 {
                    worst = (deviation, span);
                }
            }
        }
        if worst.0 <= tolerance {
            return Ok(spline);
        }
        if breaks.len() >= 1024 {
            return Err(StepError::Unsupported(format!(
                "the seam where two equal-radius cylinders meet needs more than {} spans to fit within \
                 {tolerance}, and the worst it reaches is {}",
                breaks.len() - 1,
                worst.0
            )));
        }
        let (low, high) = (breaks[worst.1], breaks[worst.1 + 1]);
        breaks.insert(worst.1 + 1, 0.5 * (low + high));
    }
}

fn spline_entity(entities: &mut Entities, spline: &cadio_model::NurbsCurve, scale: f64) -> u64 {
    let controls: Vec<String> = spline
        .control
        .iter()
        .map(|point| format!("#{}", entities.point(*point, scale)))
        .collect();
    let (knots, multiplicities) = compress(&spline.knots);
    let multiplicities: Vec<String> = multiplicities
        .iter()
        .map(|count| count.to_string())
        .collect();
    let knots: Vec<String> = knots.iter().map(|knot| real(*knot)).collect();
    let [low, high] = spline.domain();
    let closed = spline.point_at(low).distance(spline.point_at(high)) <= 1e-9;
    let closed_flag = if closed { ".T." } else { ".F." };
    if spline.is_polynomial() {
        entities.add(
            "B_SPLINE_CURVE_WITH_KNOTS",
            format!(
                "'',{},({}),.UNSPECIFIED.,{closed_flag},.F.,({}),({}),.UNSPECIFIED.",
                spline.degree,
                controls.join(","),
                multiplicities.join(","),
                knots.join(",")
            ),
        )
    } else {
        let weights: Vec<String> = spline.weights.iter().map(|w| real(*w)).collect();
        entities.add_complex(&format!(
            "(BOUNDED_CURVE() \
             B_SPLINE_CURVE({},({}),.UNSPECIFIED.,{closed_flag},.F.) \
             B_SPLINE_CURVE_WITH_KNOTS(({}),({}),.UNSPECIFIED.) \
             CURVE() \
             GEOMETRIC_REPRESENTATION_ITEM() \
             RATIONAL_B_SPLINE_CURVE(({})) \
             REPRESENTATION_ITEM(''))",
            spline.degree,
            controls.join(","),
            multiplicities.join(","),
            knots.join(","),
            weights.join(",")
        ))
    }
}

struct Entities {
    next: u64,
    lines: Vec<String>,
}

impl Entities {
    fn new() -> Self {
        Self {
            next: 1,
            lines: Vec::new(),
        }
    }

    fn add(&mut self, entity: &str, arguments: String) -> u64 {
        let number = self.next;
        self.next += 1;
        self.lines.push(format!("#{number}={entity}({arguments});"));
        number
    }

    fn add_complex(&mut self, body: &str) -> u64 {
        let number = self.next;
        self.next += 1;
        self.lines.push(format!("#{number}={body};"));
        number
    }

    fn point(&mut self, point: Point3, scale: f64) -> u64 {
        self.add(
            "CARTESIAN_POINT",
            format!(
                "'',({},{},{})",
                real(point.x * scale),
                real(point.y * scale),
                real(point.z * scale)
            ),
        )
    }

    /// A placement whose x axis is stated, which an ellipse needs: its major axis is the curve's.
    fn placement_x(
        &mut self,
        origin: Point3,
        axis: Vector3,
        x_axis: Vector3,
        entity: &str,
        scale: f64,
    ) -> Result<u64, StepError> {
        let point = self.point(origin, scale);
        let axis_ref = self.unit_direction(axis, entity)?;
        let x_ref = self.unit_direction(x_axis, entity)?;
        Ok(self.add(
            "AXIS2_PLACEMENT_3D",
            format!("'',#{point},#{axis_ref},#{x_ref}"),
        ))
    }

    /// An axis a revolution turns about: a point and a direction, with no plane to choose.
    fn axis1_placement(
        &mut self,
        origin: Point3,
        axis: Vector3,
        entity: &str,
        scale: f64,
    ) -> Result<u64, StepError> {
        let point = self.point(origin, scale);
        let axis_ref = self.unit_direction(axis, entity)?;
        Ok(self.add("AXIS1_PLACEMENT", format!("'',#{point},#{axis_ref}")))
    }

    /// A point in a parameter plane, which the file states with two coordinates.
    fn point2(&mut self, point: Point2) -> u64 {
        self.add(
            "CARTESIAN_POINT",
            format!("'',({},{})", real(point.x), real(point.y)),
        )
    }

    fn direction2(&mut self, direction: Vector2, entity: &str) -> Result<u64, StepError> {
        let length = (direction.x * direction.x + direction.y * direction.y).sqrt();
        if !(length.is_finite() && length > 1e-12) {
            return Err(StepError::Unsupported(format!(
                "{entity}: the 2D direction ({}, {}) has no length, so it names no direction",
                real(direction.x),
                real(direction.y)
            )));
        }
        Ok(self.add(
            "DIRECTION",
            format!(
                "'',({},{})",
                real(direction.x / length),
                real(direction.y / length)
            ),
        ))
    }

    /// A placement in a parameter plane: where a 2D curve starts and which way its x axis runs.
    fn placement2(
        &mut self,
        origin: Point2,
        x_axis: Vector2,
        entity: &str,
    ) -> Result<u64, StepError> {
        let point = self.point2(origin);
        let x_ref = self.direction2(x_axis, entity)?;
        Ok(self.add("AXIS2_PLACEMENT_2D", format!("'',#{point},#{x_ref}")))
    }

    /// A circle or ellipse run between two parameters of its own, with the direction it runs.
    ///
    /// STEP's basis curve begins at parameter zero, so an arc that starts elsewhere states its
    /// start and its end as trims rather than by turning the placement, which would turn the curve.
    fn trimmed_curve(&mut self, basis: u64, start: f64, span: f64) -> u64 {
        // The trims are the run's start and end in the basis curve's own parameter: a clockwise
        // span ends *below* its start, and `.F.` says the run goes against the basis direction.
        let (low, high, sense) = (start, start + span, span >= 0.0);
        self.add(
            "TRIMMED_CURVE",
            format!(
                "'',#{basis},(PARAMETER_VALUE({})),(PARAMETER_VALUE({})),{},.PARAMETER.",
                real(low),
                real(high),
                flag(sense)
            ),
        )
    }

    /// The 2D parametric context every pcurve's representation hangs from.
    fn context2(&mut self) -> u64 {
        self.add_complex_parts(&[
            ("GEOMETRIC_REPRESENTATION_CONTEXT", "2".to_owned()),
            ("PARAMETRIC_REPRESENTATION_CONTEXT", String::new()),
            ("REPRESENTATION_CONTEXT", "'',''".to_owned()),
        ])
    }

    /// A complex instance: several partial entities under one name, which is how STEP states
    /// radicals (a rational B-spline) and a context that is a parametric 2D one.
    fn add_complex_parts(&mut self, parts: &[(&str, String)]) -> u64 {
        let number = self.next;
        self.next += 1;
        let body: String = parts
            .iter()
            .map(|(name, arguments)| format!("{name}({arguments})"))
            .collect();
        self.lines.push(format!("#{number}=({body});"));
        number
    }
    fn direction(&mut self, direction: Vector3, entity: &str) -> Result<u64, StepError> {
        if direction.normalized().is_none() {
            return Err(StepError::Unsupported(format!(
                "{entity}: the direction ({}, {}, {}) has no length, so it names no direction",
                real(direction.x),
                real(direction.y),
                real(direction.z)
            )));
        }
        Ok(self.add(
            "DIRECTION",
            format!(
                "'',({},{},{})",
                real(direction.x),
                real(direction.y),
                real(direction.z)
            ),
        ))
    }

    /// A direction a placement can carry. A surface's axis is geometry and STEP states it as
    /// a direction, which has no length, so a surface whose axis carries one cannot be
    /// written without changing it.
    fn unit_direction(&mut self, direction: Vector3, entity: &str) -> Result<u64, StepError> {
        if (direction.length() - 1.0).abs() > 1e-12 {
            return Err(StepError::Unsupported(format!(
                "{entity}: the direction ({}, {}, {}) is not a unit vector, and a STEP DIRECTION \
                 cannot carry its length",
                real(direction.x),
                real(direction.y),
                real(direction.z)
            )));
        }
        self.direction(direction, entity)
    }

    fn placement(
        &mut self,
        origin: Point3,
        axis: Vector3,
        entity: &str,
        scale: f64,
    ) -> Result<u64, StepError> {
        let point = self.point(origin, scale);
        let axis_ref = self.unit_direction(axis, entity)?;
        // The in-plane x axis is the one this model measures a circle's angles in, so a
        // reader parameterises a circle the way its edges were trimmed.
        let (x_axis, _) = CurveDef::basis(axis);
        let x_ref = self.unit_direction(x_axis, entity)?;
        Ok(self.add(
            "AXIS2_PLACEMENT_3D",
            format!("'',#{point},#{axis_ref},#{x_ref}"),
        ))
    }
}

/// The statements of a Part 21 file, each with the line it started on.
///
/// Comments and semicolons inside quoted strings are stepped over, so a statement ends only
/// where the syntax says it does.
///
/// shortcut: an escape of two quotes inside one string is read as two delimiters rather
/// than one quote, which only matters for a string holding a comment marker or a semicolon;
/// upgrade when a file this module did not write has to be read.
fn statements(text: &str) -> Vec<(usize, String)> {
    let mut finished = Vec::new();
    let mut current = String::new();
    let mut line = 1;
    let mut start = 1;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if current.trim().is_empty() && !character.is_whitespace() {
            start = line;
        }
        match character {
            '\n' => {
                line += 1;
                current.push(character);
            }
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut previous = ' ';
                for inner in characters.by_ref() {
                    if inner == '\n' {
                        line += 1;
                    }
                    if previous == '*' && inner == '/' {
                        break;
                    }
                    previous = inner;
                }
            }
            '\'' => {
                current.push(character);
                for inner in characters.by_ref() {
                    if inner == '\n' {
                        line += 1;
                    }
                    current.push(inner);
                    if inner == '\'' {
                        break;
                    }
                }
            }
            ';' => {
                finished.push((start, current.trim().to_owned()));
                current.clear();
            }
            _ => current.push(character),
        }
    }
    finished
}

/// `#12=NAME(arguments)` or `#12=(PART_A(args) PART_B(args))`.
enum ParsedInstance {
    Simple {
        number: u64,
        entity: String,
        arguments: String,
    },
    Complex {
        number: u64,
        parts: Vec<(String, String)>,
    },
}

fn instance_of(statement: &str, line: usize) -> Result<ParsedInstance, StepError> {
    let malformed = |what: String| StepError::Malformed { line, what };
    let (number, rest) = statement
        .split_once('=')
        .ok_or_else(|| malformed(format!("`{statement}` is not an entity assignment")))?;
    let number = number
        .trim()
        .strip_prefix('#')
        .and_then(|digits| digits.trim().parse::<u64>().ok())
        .ok_or_else(|| malformed(format!("`{number}` is not an entity number")))?;
    let rest_trimmed = rest.trim();
    if let Some(inner) = rest_trimmed
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts = parse_complex_parts(inner, line)?;
        return Ok(ParsedInstance::Complex { number, parts });
    }
    let open = rest_trimmed
        .find('(')
        .ok_or_else(|| malformed(format!("`{rest}` has no argument list")))?;
    let close = rest_trimmed
        .rfind(')')
        .ok_or_else(|| malformed(format!("`{rest}` has no closing parenthesis")))?;
    if close < open {
        return Err(malformed(format!("`{rest}` closes before it opens")));
    }
    Ok(ParsedInstance::Simple {
        number,
        entity: rest_trimmed[..open].trim().to_owned(),
        arguments: rest_trimmed[open + 1..close].to_owned(),
    })
}

fn parse_complex_parts(inner: &str, line: usize) -> Result<Vec<(String, String)>, StepError> {
    let malformed = |what: String| StepError::Malformed { line, what };
    let mut parts = Vec::new();
    let bytes = inner.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let name_start = pos;
        while pos < bytes.len() && bytes[pos] != b'(' && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let name = inner[name_start..pos].trim().to_owned();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'(' {
            return Err(malformed(format!(
                "expected `(` after `{name}` inside complex instance"
            )));
        }
        let arg_start = pos + 1;
        let mut depth = 1usize;
        let mut in_string = false;
        pos += 1;
        while pos < bytes.len() && depth > 0 {
            let b = bytes[pos];
            if in_string {
                if b == b'\'' {
                    in_string = false;
                }
            } else {
                match b {
                    b'\'' => in_string = true,
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
            }
            pos += 1;
        }
        if depth != 0 {
            return Err(malformed(format!(
                "unclosed parenthesis in complex instance `{name}`"
            )));
        }
        let args = inner[arg_start..pos - 1].to_owned();
        parts.push((name, args));
    }
    if parts.is_empty() {
        return Err(malformed("empty complex entity instance `()`".to_owned()));
    }
    Ok(parts)
}

/// The arguments of an entity or a list, split on the commas that are not inside them.
fn arguments_of(text: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (index, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(text[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        items.push(tail);
    }
    items
}

/// The text inside a list's parentheses.
fn inside(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(text)
}

/// An entity's arguments after its own name, which every entity here carries first.
fn named(arguments: &str, count: usize) -> Result<Vec<&str>, String> {
    let items = arguments_of(inside(arguments));
    match items.split_first() {
        Some((_, rest)) if rest.len() >= count => Ok(rest.to_vec()),
        _ => Err(format!(
            "this entity carries fewer than {count} arguments after its name"
        )),
    }
}

fn number_of(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .map_err(|_| format!("`{text}` is not a number"))
}

fn coordinates_of(text: &str) -> Result<Point3, String> {
    let values = arguments_of(inside(text));
    match values[..] {
        [x, y, z] => Ok(Point3::new(number_of(x)?, number_of(y)?, number_of(z)?)),
        // A pcurve's points live in a plane, which the file states with two coordinates. Its third
        // is zero, so the same reader serves a curve in space and one in a parameter plane.
        [x, y] => Ok(Point3::new(number_of(x)?, number_of(y)?, 0.0)),
        _ => Err(format!("`{text}` is not two or three coordinates")),
    }
}

fn direction_of(text: &str) -> Result<Vector3, String> {
    let values = arguments_of(inside(text));
    match values[..] {
        [x, y, z] => Ok(Vector3::new(number_of(x)?, number_of(y)?, number_of(z)?)),
        [x, y] => Ok(Vector3::new(number_of(x)?, number_of(y)?, 0.0)),
        _ => Err(format!("`{text}` is not a direction")),
    }
}

fn reference_of(text: &str) -> Result<u64, String> {
    text.trim()
        .strip_prefix('#')
        .and_then(|digits| digits.trim().parse::<u64>().ok())
        .ok_or_else(|| format!("`{text}` is not an entity reference"))
}

fn optional_reference_of(text: &str) -> Result<Option<u64>, String> {
    if text.trim() == "$" {
        Ok(None)
    } else {
        reference_of(text).map(Some)
    }
}

fn default_ref_direction(normal: Vector3) -> Vector3 {
    let candidate = if normal.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    (candidate - normal * normal.dot(candidate))
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0))
}

fn point_tuples_of(text: &str) -> Result<Vec<Point3>, String> {
    let trimmed = text.trim();
    if trimmed == "$" || trimmed == "()" {
        return Ok(Vec::new());
    }
    arguments_of(inside(trimmed))
        .into_iter()
        .filter(|item| !item.trim().is_empty())
        .map(coordinates_of)
        .collect()
}

fn index_tuples_of(text: &str) -> Result<Vec<Vec<usize>>, String> {
    let trimmed = text.trim();
    if trimmed == "$" || trimmed == "()" {
        return Ok(Vec::new());
    }
    arguments_of(inside(trimmed))
        .into_iter()
        .filter(|item| !item.trim().is_empty())
        .map(integers_of)
        .collect()
}

fn references_of(text: &str) -> Result<Vec<u64>, String> {
    // A control net is written as a nested list — `((#1,#2),(#3,#4))` — and a flat one means the same
    // four referents. Real files nest, so the list is flattened rather than refused.
    let mut numbers = Vec::new();
    for item in arguments_of(inside(text)) {
        let item = item.trim();
        if item.starts_with('(') {
            numbers.extend(references_of(item)?);
        } else {
            numbers.push(reference_of(item)?);
        }
    }
    Ok(numbers)
}

/// How many knots a multiplicity list expands to, which is also its control-point count.
fn expanded_len(multiplicities: &[usize]) -> usize {
    multiplicities.iter().sum()
}

/// A knot vector from the unique knots and their multiplicities.
fn expand_knots(multiplicities: &[usize], knots: &[f64]) -> Vec<f64> {
    let mut out = Vec::with_capacity(expanded_len(multiplicities));
    for (count, knot) in multiplicities.iter().zip(knots) {
        for _ in 0..*count {
            out.push(*knot);
        }
    }
    out
}

fn integer_of(text: &str) -> Result<usize, String> {
    text.trim()
        .parse::<usize>()
        .map_err(|_| format!("`{text}` is not a whole number"))
}

fn integers_of(text: &str) -> Result<Vec<usize>, String> {
    arguments_of(inside(text))
        .into_iter()
        .map(integer_of)
        .collect()
}

fn numbers_of(text: &str) -> Result<Vec<f64>, String> {
    arguments_of(inside(text))
        .into_iter()
        .map(number_of)
        .collect()
}

fn numbers_nested_of(text: &str) -> Result<Vec<f64>, String> {
    let mut numbers = Vec::new();
    for item in arguments_of(inside(text)) {
        let item = item.trim();
        if item.starts_with('(') {
            numbers.extend(numbers_nested_of(item)?);
        } else {
            numbers.push(number_of(item)?);
        }
    }
    Ok(numbers)
}

fn flag_of(text: &str) -> Result<bool, String> {
    match text.trim() {
        ".T." => Ok(true),
        ".F." => Ok(false),
        other => Err(format!("`{other}` is not .T. or .F.")),
    }
}

/// One curve entity, written the way the reader reads it.
///
/// Shared by the body writer and by the generator of a swept or revolved surface, so the curve a
/// face hangs from and the same curve around an edge cannot be written differently.
fn curve_reference(
    entities: &mut Entities,
    curve: &CurveDef,
    scale: f64,
    tolerance: f64,
) -> Result<u64, StepError> {
    let reference = match curve.clone() {
        // A polynomial spline is written as the entity the reader reads, so the pair is what proves
        // itself. A **rational** one is refused: STEP states it as a complex instance (the B-spline entity
        // and a `RATIONAL_B_SPLINE_CURVE` under the same name) and this writer emits one entity per name.
        CurveDef::Nurbs(spline) => spline_entity(entities, &spline, scale),
        // A quartic has no exact entity in this subset, so it travels as the spline that fits it: the
        // Hermite chain below is C¹ by construction and converges at h⁴, and the span count is whatever the
        // body's own tolerance demands. A fit that cannot reach it is refused rather than written with a
        // claim it does not have.
        CurveDef::CylinderSeam { .. } => {
            let spline = fitted_seam(curve, tolerance)?;
            spline_entity(entities, &spline, scale)
        }
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let point = entities.point(origin, scale);
            let direction = entities.direction(direction, "LINE")?;
            let vector = entities.add(
                "VECTOR",
                format!("'',#{direction},{}", real(length * scale)),
            );
            entities.add("LINE", format!("'',#{point},#{vector}"))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            span,
            ..
        } => {
            // The part of the circle an edge uses is not in the curve: STEP states it by
            // the edge's two ends, which is where the reader takes it from — and it takes the
            // arc **counter-clockwise about the placement's normal**, because that is what a
            // STEP circle is. A clockwise arc, which this model states with a negative span,
            // is written with its normal flipped: otherwise a quarter turn reads back as a
            // three-quarter one.
            let axis = if span < 0.0 { normal * -1.0 } else { normal };
            let placement = entities.placement(centre, axis, "CIRCLE", scale)?;
            entities.add(
                "CIRCLE",
                format!("'',#{placement},{}", real(radius * scale)),
            )
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            span,
            ..
        } => {
            // The ellipse's own placement carries its major axis; the part of it an edge uses is
            // read from the edge's two ends, counter-clockwise about the placement's normal.
            let axis = if span < 0.0 { normal * -1.0 } else { normal };
            let placement = entities.placement_x(centre, axis, x_axis, "ELLIPSE", scale)?;
            entities.add(
                "ELLIPSE",
                format!(
                    "'',#{placement},{},{}",
                    real(major * scale),
                    real(minor * scale)
                ),
            )
        }
    };
    Ok(reference)
}
/// The numbers a STEP pcurve states for a point of a surface's parameter plane.
///
/// A plane's parameters and a swept surface's `v` carry length, so the file's unit applies; an angle
/// does not; and a generator's own parameter is remapped through the generator's domain, which the
/// reader and the writer compute the same way from the curve they both hold. Doing it through one
/// pair of functions is what keeps an angle from being divided by a length scale.
fn parameters_to_file(
    surface: &SurfaceDef,
    point: Point2,
    scale: f64,
) -> Result<Point2, StepError> {
    Ok(match surface {
        SurfaceDef::Plane { .. } => Point2::new(point.x * scale, point.y * scale),
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => {
            Point2::new(point.x, point.y * scale)
        }
        SurfaceDef::Sphere { .. } | SurfaceDef::Torus { .. } | SurfaceDef::Nurbs(_) => point,
        SurfaceDef::Extrusion { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new(low + point.x * (high - low), point.y * scale)
        }
        SurfaceDef::Revolution { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new(point.x, low + point.y * (high - low))
        }
        SurfaceDef::Offset { base, .. } => return parameters_to_file(base, point, scale),
    })
}

/// The model's point for a pair a pcurve states, the inverse of [`parameters_to_file`].
fn parameters_from_file(
    surface: &SurfaceDef,
    point: Point2,
    scale: f64,
) -> Result<Point2, StepError> {
    Ok(match surface {
        SurfaceDef::Plane { .. } => Point2::new(point.x / scale, point.y / scale),
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => {
            Point2::new(point.x, point.y / scale)
        }
        SurfaceDef::Sphere { .. } | SurfaceDef::Torus { .. } | SurfaceDef::Nurbs(_) => point,
        SurfaceDef::Extrusion { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new((point.x - low) / (high - low), point.y / scale)
        }
        SurfaceDef::Revolution { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new(point.x, (point.y - low) / (high - low))
        }
        SurfaceDef::Offset { base, .. } => return parameters_from_file(base, point, scale),
    })
}

/// The domain a generator's own parameter runs over, in the numbers the file states.
fn generator_domain(generator: &CurveDef, scale: f64) -> Result<[f64; 2], StepError> {
    match generator {
        CurveDef::Line { length, .. } => Ok([0.0, length * scale]),
        // A written circle and ellipse are whole curves, whose parameter is one turn of arc.
        CurveDef::Circle { .. } | CurveDef::Ellipse { .. } => Ok([0.0, std::f64::consts::TAU]),
        CurveDef::Nurbs(spline) => Ok(spline.domain()),
        CurveDef::CylinderSeam { .. } => Err(StepError::Unsupported(
            "a pcurve on a surface swept along a quartic seam is not written: the file states the \
             seam as a fitted spline, whose parameter is not the seam's"
                .to_owned(),
        )),
    }
}

/// The one factor that turns a surface's parameter plane into a plane of equal units, which a
/// circle or an ellipse needs: a plane's two axes are both length, a sphere's and a torus's both
/// angle, and a cylinder's are one of each.
fn isotropic_factor(surface: &SurfaceDef, scale: f64) -> Result<f64, StepError> {
    match surface {
        SurfaceDef::Plane { .. } => Ok(scale),
        SurfaceDef::Sphere { .. } | SurfaceDef::Torus { .. } => Ok(1.0),
        _ => Err(StepError::Unsupported(
            "a circular pcurve on a surface whose two parameters are an angle and a length is not \
             written: STEP's parameter plane is not a plane of equal units there, so a circle in it \
             states no shape this model names"
                .to_owned(),
        )),
    }
}

/// One pcurve's 2D curve, written as the entity the reader resolves.
fn pcurve_reference(
    entities: &mut Entities,
    surface: &SurfaceDef,
    pcurve: &PCurve,
    scale: f64,
) -> Result<u64, StepError> {
    match pcurve {
        PCurve::Line2 { from, to } => {
            let from = parameters_to_file(surface, *from, scale)?;
            let to = parameters_to_file(surface, *to, scale)?;
            let point = entities.point2(from);
            let delta = Vector2::new(to.x - from.x, to.y - from.y);
            let direction = entities.direction2(delta, "LINE")?;
            let length = (delta.x * delta.x + delta.y * delta.y).sqrt();
            let vector = entities.add("VECTOR", format!("'',#{direction},{}", real(length)));
            Ok(entities.add("LINE", format!("'',#{point},#{vector}")))
        }
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => {
            let factor = isotropic_factor(surface, scale)?;
            let centre = Point2::new(centre.x * factor, centre.y * factor);
            let placement = entities.placement2(centre, Vector2::new(1.0, 0.0), "CIRCLE")?;
            let circle = entities.add(
                "CIRCLE",
                format!("'',#{placement},{}", real(radius * factor)),
            );
            Ok(entities.trimmed_curve(circle, *start, *span))
        }
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let factor = isotropic_factor(surface, scale)?;
            let centre = Point2::new(centre.x * factor, centre.y * factor);
            let placement = entities.placement2(centre, *x_axis, "ELLIPSE")?;
            let ellipse = entities.add(
                "ELLIPSE",
                format!(
                    "'',#{placement},{},{}",
                    real(major * factor),
                    real(minor * factor)
                ),
            );
            Ok(entities.trimmed_curve(ellipse, *start, *span))
        }
        PCurve::Nurbs2(spline) => {
            let mut controls = Vec::with_capacity(spline.control.len());
            for point in &spline.control {
                let point = parameters_to_file(surface, *point, scale)?;
                controls.push(format!("#{}", entities.point2(point)));
            }
            let (knots, multiplicities) = compress(&spline.knots);
            let multiplicities: Vec<String> = multiplicities
                .iter()
                .map(|count| count.to_string())
                .collect();
            let knots: Vec<String> = knots.iter().map(|knot| real(*knot)).collect();
            let closed = spline.point_at(0.0).distance(spline.point_at(1.0)) <= 1e-9;
            let arguments = format!(
                "'',{},({}),.UNSPECIFIED.,{},{},({}),({}),.UNSPECIFIED.",
                spline.degree,
                controls.join(","),
                flag(closed),
                ".F.",
                multiplicities.join(","),
                knots.join(",")
            );
            if spline
                .weights
                .iter()
                .all(|weight| (*weight - 1.0).abs() <= f64::EPSILON)
            {
                Ok(entities.add("B_SPLINE_CURVE_WITH_KNOTS", arguments))
            } else {
                let weights: Vec<String> =
                    spline.weights.iter().map(|weight| real(*weight)).collect();
                Ok(entities.add_complex_parts(&[
                    ("B_SPLINE_CURVE_WITH_KNOTS", arguments),
                    (
                        "RATIONAL_B_SPLINE_CURVE",
                        format!("({})", weights.join(",")),
                    ),
                ]))
            }
        }
    }
}

/// The `B_SPLINE_CURVE_WITH_KNOTS` entity for one polynomial curve.
/// The arguments of a partial entity in a complex instance, with its inherited name tolerated if
/// the file still states one (a complex instance states attributes, not a name).
fn partial_items(arguments: &str, count: usize) -> Result<Vec<&str>, String> {
    let items = arguments_of(inside(arguments));
    let named = items
        .first()
        .is_some_and(|item| item.trim_start().starts_with('\''));
    let rest: Vec<&str> = if named { items[1..].to_vec() } else { items };
    if rest.len() < count {
        return Err(format!(
            "this partial entity carries fewer than {count} arguments"
        ));
    }
    Ok(rest)
}

/// The millimetres one SI unit of length is worth.
fn si_millimetres(prefix: &str, name: &str) -> Result<f64, StepError> {
    if name != ".METRE." {
        return Err(StepError::Unsupported(format!(
            "SI_UNIT({prefix},{name}) is not a unit of length"
        )));
    }
    match prefix {
        ".MILLI." => Ok(1.0),
        ".CENTI." => Ok(10.0),
        "$" => Ok(1000.0),
        other => Err(StepError::Unsupported(format!(
            "SI_UNIT({other},{name}) is not a prefix this subset reads"
        ))),
    }
}

/// The start and the signed sweep a trimmed arc states, or a whole turn when it states no trim.
fn run_of(trim: Option<([f64; 2], bool)>) -> (f64, f64) {
    match trim {
        Some(([low, high], sense)) => {
            let delta = high - low;
            let span = if sense { delta } else { -delta.abs() };
            (low, span)
        }
        None => (0.0, std::f64::consts::TAU),
    }
}

/// The number inside a typed measure parameter: `LENGTH_MEASURE(25.4)` or a bare real.
fn measure_value_of(text: &str) -> Result<f64, String> {
    let text = text.trim();
    let inner = match (text.find('('), text.rfind(')')) {
        (Some(open), Some(close)) if close > open => &text[open + 1..close],
        _ => text,
    };
    number_of(inner)
}

/// The number inside a `(PARAMETER_VALUE(x))` trim.
fn trim_select_of(text: &str) -> Result<(Option<u64>, Option<f64>), String> {
    let text = text.trim();
    if text.starts_with('#') {
        return Ok((Some(reference_of(text)?), None));
    }
    let inner = text
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(text);
    let mut point = None;
    let mut param = None;
    for part in arguments_of(inner) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part.starts_with('#') {
            point = Some(reference_of(part)?);
        } else {
            param = Some(measure_value_of(part)?);
        }
    }
    if point.is_none() && param.is_none() {
        return Err(format!("expected trimming_select, found `{text}`"));
    }
    Ok((point, param))
}

/// The pcurves each edge states, grouped per surface, gathered once for the whole body.
///
/// An edge may be bounded by several faces, each with its own rim in its own parameters; a normal
/// edge states one pcurve per surface (`SURFACE_CURVE`), while a seam edge on a closed periodic or
/// closed-`u` surface meets the same surface at two parameter boundaries (`SEAM_CURVE`).
fn collect_edge_pcurves(
    body: &Body,
) -> Result<BTreeMap<u64, BTreeMap<usize, Vec<PCurve>>>, StepError> {
    let mut edge_pcurves: BTreeMap<u64, BTreeMap<usize, Vec<PCurve>>> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let Some(pcurve) = &coedge.pcurve else {
                continue;
            };
            let stated = edge_pcurves.entry(coedge.edge.value()).or_default();
            let list = stated.entry(face.surface.0).or_default();
            if !list.iter().any(|existing| existing == pcurve) {
                if list.len() >= 2 {
                    return Err(StepError::Unsupported(format!(
                        "SEAM_CURVE: edge {} states {} different pcurves on one surface, and a seam \
                         states at most two",
                        coedge.edge,
                        list.len() + 1
                    )));
                }
                list.push(pcurve.clone());
            }
        }
    }
    Ok(edge_pcurves)
}

/// What writing one body's pcurves needs besides the entities: the body, the surface entity each
/// surface was written as, the file's unit factor, and the shared 2D context (written once).
struct PcurveWrite<'a> {
    body: &'a Body,
    surface_refs: &'a [u64],
    scale: f64,
    context: &'a mut Option<u64>,
}

/// Emit all `EDGE_CURVE` records for `body`, normalizing any edge whose curve runs opposite
/// to `edge.vertices[0] -> edge.vertices[1]` onto a reversed geometry entity so every written
/// `EDGE_CURVE` states `.T.` orientation cleanly.
fn emit_edge_curves(
    entities: &mut Entities,
    body: &Body,
    vertex_refs: &BTreeMap<EntityId, u64>,
    curve_refs: &[u64],
    surface_refs: &[u64],
    scale: f64,
) -> Result<BTreeMap<EntityId, u64>, StepError> {
    let edge_pcurves = collect_edge_pcurves(body)?;
    let mut context2: Option<u64> = None;
    let mut reversed_curve_refs: BTreeMap<usize, u64> = BTreeMap::new();
    let mut edge_refs = BTreeMap::new();
    for edge in &body.edges {
        let mut curve = *curve_refs.get(edge.curve.0).ok_or_else(|| {
            StepError::Unsupported(format!(
                "EDGE_CURVE: edge {} lies on curve {}, and the body has no such curve",
                edge.id, edge.curve.0
            ))
        })?;
        let mut ends = Vec::with_capacity(2);
        for id in edge.vertices {
            ends.push(*vertex_refs.get(&id).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "EDGE_CURVE: edge {} names vertex {id}, and the body has no such vertex",
                    edge.id
                ))
            })?);
        }
        let definition = &body.curves[edge.curve.0];
        let start = curve_start(definition);
        if edge.vertices[0] != edge.vertices[1]
            && let (Some(one), Some(two)) = (
                body.vertex(edge.vertices[0]).map(|vertex| vertex.point),
                body.vertex(edge.vertices[1]).map(|vertex| vertex.point),
            )
            && one.distance(start) > two.distance(start)
        {
            curve = match reversed_curve_refs.get(&edge.curve.0).copied() {
                Some(existing) => existing,
                None => {
                    let reversed = reverse_curve_def(definition, body.tolerance.linear)?;
                    let rev_ref =
                        curve_reference(entities, &reversed, scale, body.tolerance.linear)?;
                    reversed_curve_refs.insert(edge.curve.0, rev_ref);
                    rev_ref
                }
            };
        }
        let geometry = edge_geometry(
            entities,
            edge,
            curve,
            edge_pcurves.get(&edge.id.value()),
            &mut PcurveWrite {
                body,
                surface_refs,
                scale,
                context: &mut context2,
            },
        )?;
        let reference = entities.add(
            "EDGE_CURVE",
            format!("'',#{},#{},#{geometry},.T.", ends[0], ends[1]),
        );
        edge_refs.insert(edge.id, reference);
    }
    Ok(edge_refs)
}

/// The geometry an `EDGE_CURVE` names: the curve in space, wrapped in a `SURFACE_CURVE` (or
/// `SEAM_CURVE` when an edge carries two seam pcurves on one surface) when coedges state pcurves.
fn edge_geometry(
    entities: &mut Entities,
    edge: &Edge,
    curve: u64,
    stated: Option<&BTreeMap<usize, Vec<PCurve>>>,
    write: &mut PcurveWrite<'_>,
) -> Result<u64, StepError> {
    let Some(stated) = stated else {
        return Ok(curve);
    };
    let context = match *write.context {
        Some(context) => context,
        None => {
            let context = entities.context2();
            *write.context = Some(context);
            context
        }
    };
    let mut pcurve_refs = Vec::with_capacity(stated.values().map(Vec::len).sum());
    let mut is_seam = false;
    for (index, pcurves) in stated {
        if pcurves.len() > 1 {
            is_seam = true;
        }
        let definition = write.body.surfaces.get(*index).ok_or_else(|| {
            StepError::Unsupported(format!(
                "PCURVE: edge {} states a pcurve on surface {index}, and the body has no such \
                 surface",
                edge.id
            ))
        })?;
        let surface = *write.surface_refs.get(*index).ok_or_else(|| {
            StepError::Unsupported(format!(
                "PCURVE: edge {} states a pcurve on surface {index}, and the file states no such \
                 surface",
                edge.id
            ))
        })?;
        for pcurve in pcurves {
            let curve2d = pcurve_reference(entities, definition, pcurve, write.scale)?;
            let representation = entities.add(
                "DEFINITIONAL_REPRESENTATION",
                format!("'',(#{}),#{context}", curve2d),
            );
            pcurve_refs.push(entities.add("PCURVE", format!("'',#{surface},#{representation}")));
        }
    }
    // ISO 10303-42's four arguments: the curve in space, the set of pcurves, and which is master.
    let entity_type = if is_seam {
        "SEAM_CURVE"
    } else {
        "SURFACE_CURVE"
    };
    Ok(entities.add(
        entity_type,
        format!("'',#{curve},{},.PCURVE_S1.", references(&pcurve_refs)),
    ))
}

/// Resolve one surface as the file states it into the model's own definition.
///
/// Shared by the body reader and by `read_surface`, so a surface read on its own and the
/// same surface read inside a solid cannot come out differently.
fn resolve_surface(
    part: &Part21,
    number: u64,
    surface: &SurfaceEntity,
    scale: f64,
) -> Result<SurfaceDef, StepError> {
    let mut visited = BTreeSet::new();
    resolve_surface_inner(part, number, surface, scale, &mut visited)
}

fn resolve_surface_inner(
    part: &Part21,
    number: u64,
    surface: &SurfaceEntity,
    scale: f64,
    visited: &mut BTreeSet<u64>,
) -> Result<SurfaceDef, StepError> {
    if !visited.insert(number) {
        return Err(StepError::Unsupported(format!(
            "OFFSET_SURFACE #{number}: cyclic basis surface"
        )));
    }
    let definition = match surface.clone() {
        SurfaceEntity::Nurbs {
            degree_u,
            degree_v,
            control,
            weights,
            multiplicities_u,
            multiplicities_v,
            knots_u,
            knots_v,
        } => {
            let points: Vec<Point3> = control
                .iter()
                .map(|number| {
                    // The same unit conversion as every other point reference: the file's numbers are in the
                    // file's unit and `scale` is the factor to the millimetre the model states.
                    part.point_at(*number, scale).map_err(|_| {
                        StepError::Unsupported(format!(
                            "B_SPLINE_SURFACE_WITH_KNOTS: control point {number} \
                                     is missing from the file"
                        ))
                    })
                })
                .collect::<Result<_, _>>()?;
            // A knot vector has control points plus degree plus one entries, so the
            // control counts come from the knot counts, not from them directly.
            let knot_count_u = expanded_len(&multiplicities_u);
            let knot_count_v = expanded_len(&multiplicities_v);
            if knot_count_u < degree_u + 2 || knot_count_v < degree_v + 2 {
                return Err(StepError::Unsupported(format!(
                    "B_SPLINE_SURFACE_WITH_KNOTS: {knot_count_u} by {knot_count_v} knots \
                             cannot carry a surface of degree {degree_u} by {degree_v}"
                )));
            }
            let control_count_u = knot_count_u - degree_u - 1;
            let control_count_v = knot_count_v - degree_v - 1;
            if points.len() != control_count_u * control_count_v || control_count_u == 0 {
                return Err(StepError::Unsupported(format!(
                    "B_SPLINE_SURFACE_WITH_KNOTS: {} control points do not fill a {} by \
                             {} net",
                    points.len(),
                    control_count_u,
                    control_count_v
                )));
            }
            let flat_weights = match weights {
                Some(w) => {
                    if w.len() != points.len() {
                        return Err(StepError::Unsupported(format!(
                            "RATIONAL_B_SPLINE_SURFACE: {} weights do not match {} control points",
                            w.len(),
                            points.len()
                        )));
                    }
                    w
                }
                None => vec![1.0; points.len()],
            };
            // ISO 10303-42 orders control_points_list and weights_data as [u][v] (v varying fastest).
            let mut rows = Vec::with_capacity(control_count_u);
            let mut weight_rows = Vec::with_capacity(control_count_u);
            for u in 0..control_count_u {
                let start = u * control_count_v;
                let end = start + control_count_v;
                rows.push(points[start..end].to_vec());
                weight_rows.push(flat_weights[start..end].to_vec());
            }
            let surface = cadio_model::NurbsSurface::new(
                degree_u,
                degree_v,
                rows,
                weight_rows,
                expand_knots(&multiplicities_u, &knots_u),
                expand_knots(&multiplicities_v, &knots_v),
            )
            .map_err(|error| {
                StepError::Unsupported(format!("B_SPLINE_SURFACE_WITH_KNOTS: {error}"))
            })?;
            SurfaceDef::nurbs(surface)
        }
        SurfaceEntity::Plane { placement } => {
            let (origin, normal) = part.placement_at(placement, scale)?;
            SurfaceDef::Plane { origin, normal }
        }
        SurfaceEntity::Cylinder { placement, radius } => {
            let (origin, axis) = part.placement_at(placement, scale)?;
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: radius / scale,
            }
        }
        SurfaceEntity::Extrusion {
            generator,
            direction,
        } => SurfaceDef::Extrusion {
            generator: Box::new(part.generator_of(generator, scale)?),
            // ISO 10303-42 states the sweep as a VECTOR; a file written before that states a bare
            // DIRECTION, which is still read. The vector's length is not geometry here: the surface
            // is unbounded and the face trims it (ADR 0036).
            direction: part.vector_direction(direction)?,
        },
        SurfaceEntity::Sphere { placement, radius } => {
            let (centre, _) = part.placement_at(placement, scale)?;
            SurfaceDef::Sphere {
                centre,
                radius: radius / scale,
            }
        }
        SurfaceEntity::Cone {
            placement,
            radius,
            angle,
        } => {
            let (origin, axis) = part.placement_at(placement, scale)?;
            let angle = angle * part.angle_scale();
            if !radius.is_finite() || radius < 0.0 {
                return Err(StepError::Unsupported(format!(
                    "CONICAL_SURFACE #{number}: its radius at the placement is {radius}, \
                     which must be non-negative and finite"
                )));
            }
            let slope = angle.tan();
            if !angle.is_finite()
                || angle.abs() <= 1e-12
                || angle.abs() >= std::f64::consts::FRAC_PI_2
                || !slope.is_finite()
                || slope.abs() <= 1e-12
            {
                return Err(StepError::Unsupported(format!(
                    "CONICAL_SURFACE #{number}: invalid semi-angle {angle}"
                )));
            }
            let apex = if radius > 0.0 {
                origin + axis * (-((radius / scale) / slope))
            } else {
                origin
            };
            SurfaceDef::Cone { apex, axis, slope }
        }
        SurfaceEntity::Torus {
            placement,
            major,
            minor,
        } => {
            let (centre, axis) = part.placement_at(placement, scale)?;
            // Through the model's own constructor, which normalises the axis: a file need not state
            // the axis at unit length.
            SurfaceDef::torus(centre, axis, major / scale, minor / scale)
        }
        SurfaceEntity::Revolution { generator, axis } => {
            let (origin, direction) = part.axis1_at(axis, scale)?;
            SurfaceDef::revolution(origin, direction, part.generator_of(generator, scale)?)
        }
        SurfaceEntity::Offset {
            basis_surface,
            distance,
        } => {
            if !distance.is_finite() {
                return Err(StepError::Unsupported(format!(
                    "OFFSET_SURFACE #{number}: non-finite offset distance"
                )));
            }
            let (_, base_entity) = part
                .surfaces
                .iter()
                .find(|(n, _)| *n == basis_surface)
                .ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "OFFSET_SURFACE #{number}: missing basis surface #{basis_surface}"
                    ))
                })?;
            let base = resolve_surface_inner(part, basis_surface, base_entity, scale, visited)?;
            SurfaceDef::offset(base, distance / scale)
        }
    };
    visited.remove(&number);
    Ok(definition)
}

/// Emit one surface entity and return the reference to it.
///
/// Shared by the body writer and by `write_surface`, so a surface written on its own and the
/// same surface written inside a solid are the same entity.
fn surface_reference(
    entities: &mut Entities,
    surface: &SurfaceDef,
    scale: f64,
    tolerance: f64,
) -> Result<u64, StepError> {
    let reference = match surface.clone() {
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let generator = curve_reference(entities, &generator, scale, tolerance)?;
            // ISO 10303-42 states the sweep as a VECTOR, not a bare direction.
            let direction = entities.unit_direction(direction, "SURFACE_OF_LINEAR_EXTRUSION")?;
            let vector = entities.add("VECTOR", format!("'',#{direction},{}", real(1.0)));
            entities.add(
                "SURFACE_OF_LINEAR_EXTRUSION",
                format!("'',#{generator},#{vector}"),
            )
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let placement = entities.placement(centre, axis, "TOROIDAL_SURFACE", scale)?;
            entities.add(
                "TOROIDAL_SURFACE",
                format!(
                    "'',#{placement},{},{}",
                    real(major_radius * scale),
                    real(minor_radius * scale)
                ),
            )
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let generator = curve_reference(entities, &generator, scale, tolerance)?;
            let placement =
                entities.axis1_placement(axis_origin, axis_dir, "SURFACE_OF_REVOLUTION", scale)?;
            entities.add(
                "SURFACE_OF_REVOLUTION",
                format!("'',#{generator},#{placement}"),
            )
        }
        SurfaceDef::Plane { origin, normal } => {
            let placement = entities.placement(origin, normal, "PLANE", scale)?;
            entities.add("PLANE", format!("'',#{placement}"))
        }
        SurfaceDef::Sphere { centre, radius } => {
            // A sphere's placement states its centre; its axis is the file's own up direction, which
            // carries nothing about the surface.
            let placement = entities.placement(
                centre,
                Vector3::new(0.0, 0.0, 1.0),
                "SPHERICAL_SURFACE",
                scale,
            )?;
            entities.add(
                "SPHERICAL_SURFACE",
                format!("'',#{},{}", placement, real(radius * scale)),
            )
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let placement = entities.placement(origin, axis, "CYLINDRICAL_SURFACE", scale)?;
            entities.add(
                "CYLINDRICAL_SURFACE",
                format!("'',#{placement},{}", real(radius * scale)),
            )
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            // The apex is where the radius is zero, so it is the placement point and the
            // placement radius is zero; the slope is the semi-angle.
            let placement = entities.placement(apex, axis, "CONICAL_SURFACE", scale)?;
            entities.add(
                "CONICAL_SURFACE",
                format!("'',#{placement},{},{}", real(0.0), real(slope.atan())),
            )
        }
        SurfaceDef::Offset { base, distance } => {
            let base_ref = surface_reference(entities, &base, scale, tolerance)?;
            entities.add(
                "OFFSET_SURFACE",
                format!("'',#{base_ref},{},.F.", real(distance * scale)),
            )
        }
        SurfaceDef::Nurbs(surface) => {
            if surface.control.is_empty() || surface.control[0].is_empty() {
                return Err(StepError::Unsupported(
                    "B_SPLINE_SURFACE_WITH_KNOTS: the control net is empty".to_owned(),
                ));
            }
            // ISO 10303-42 orders control_points_list and weights_data as [u][v] (v varying fastest).
            let references = surface
                .control
                .iter()
                .map(|row| {
                    let refs = row
                        .iter()
                        .map(|point| format!("#{}", entities.point(*point, scale)))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("({refs})")
                })
                .collect::<Vec<_>>()
                .join(",");
            let weights_nested = surface
                .weights
                .iter()
                .map(|row| {
                    let vals = row
                        .iter()
                        .map(|weight| real(*weight))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("({vals})")
                })
                .collect::<Vec<_>>()
                .join(",");
            let (knots_u, multiplicities_u) = compress(&surface.knots_u);
            let (knots_v, multiplicities_v) = compress(&surface.knots_v);
            let counts = |values: &[usize]| {
                values
                    .iter()
                    .map(|count| count.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let values = |values: &[f64]| {
                values
                    .iter()
                    .map(|knot| real(*knot))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            if surface.is_polynomial() {
                entities.add(
                    "B_SPLINE_SURFACE_WITH_KNOTS",
                    format!(
                        "'',{},{},({}),.UNSPECIFIED.,.F.,.F.,.F.,({}),({}),({}),({}),.UNSPECIFIED.",
                        surface.degree_u,
                        surface.degree_v,
                        references,
                        counts(&multiplicities_u),
                        counts(&multiplicities_v),
                        values(&knots_u),
                        values(&knots_v)
                    ),
                )
            } else {
                entities.add_complex(&format!(
                    "(BOUNDED_SURFACE() \
                     B_SPLINE_SURFACE({},{},({}),.UNSPECIFIED.,.F.,.F.,.F.) \
                     B_SPLINE_SURFACE_WITH_KNOTS(({}),({}),({}),({}),.UNSPECIFIED.) \
                     GEOMETRIC_REPRESENTATION_ITEM() \
                     RATIONAL_B_SPLINE_SURFACE(({})) \
                     REPRESENTATION_ITEM('') \
                     SURFACE())",
                    surface.degree_u,
                    surface.degree_v,
                    references,
                    counts(&multiplicities_u),
                    counts(&multiplicities_v),
                    values(&knots_u),
                    values(&knots_v),
                    weights_nested
                ))
            }
        }
    };
    Ok(reference)
}

/// The unique knots of a vector and how many times each appears.
fn compress(knots: &[f64]) -> (Vec<f64>, Vec<usize>) {
    let mut unique: Vec<f64> = Vec::new();
    let mut multiplicities: Vec<usize> = Vec::new();
    for knot in knots {
        match unique.last() {
            Some(last) if (last - knot).abs() <= f64::EPSILON => {
                if let Some(count) = multiplicities.last_mut() {
                    *count += 1;
                }
            }
            _ => {
                unique.push(*knot);
                multiplicities.push(1);
            }
        }
    }
    (unique, multiplicities)
}

/// One curve as the file states it, with its references unresolved.
#[derive(Clone, Debug)]
enum CurveEntity {
    /// A polynomial or rational B-spline curve (`B_SPLINE_CURVE_WITH_KNOTS`, optionally
    /// paired with `RATIONAL_B_SPLINE_CURVE` inside a Part 21 complex instance).
    Nurbs {
        degree: usize,
        control: Vec<u64>,
        weights: Option<Vec<f64>>,
        multiplicities: Vec<usize>,
        knots: Vec<f64>,
    },
    Ellipse {
        placement: u64,
        major: f64,
        minor: f64,
    },
    /// A curve stated as a wrapper around another — `SURFACE_CURVE` and its `SEAM_CURVE` and
    /// `INTERSECTION_CURVE` subtypes. Its own arguments add pcurves, which are the same curve in a
    /// surface's parameter space; this reader has no use for one, so the wrapper resolves to the curve
    /// inside it.
    Alias {
        inner: u64,
    },
    Line {
        point: u64,
        vector: u64,
    },
    Circle {
        placement: u64,
        radius: f64,
    },
    /// A curve run between two of its own parameters or points.
    Trimmed {
        basis: u64,
        trims: [Option<f64>; 2],
        trim_points: [Option<u64>; 2],
        sense: bool,
    },
    Parabola {
        placement: u64,
        focal_dist: f64,
    },
    Polyline {
        points: Vec<u64>,
    },
    CompositeCurve {
        segments: Vec<u64>,
    },
}

#[derive(Clone, Debug)]
struct TessellatedFaceEntity {
    coords_ref: u64,
    pnindex: Vec<usize>,
    triangles: Vec<[usize; 3]>,
}

/// One surface as the file states it, with its references unresolved.
#[derive(Clone, Debug)]
enum SurfaceEntity {
    Plane {
        placement: u64,
    },
    Cylinder {
        placement: u64,
        radius: f64,
    },
    Cone {
        placement: u64,
        radius: f64,
        angle: f64,
    },
    Sphere {
        placement: u64,
        radius: f64,
    },
    /// `SURFACE_OF_LINEAR_EXTRUSION`: a generator carried along a direction. Its own length is not read —
    /// a surface here is unbounded and the face that uses it trims it (ADR 0036).
    Extrusion {
        generator: u64,
        direction: u64,
    },
    /// A polynomial or rational B-spline patch (`B_SPLINE_SURFACE_WITH_KNOTS`, optionally
    /// paired with `RATIONAL_B_SPLINE_SURFACE` inside a Part 21 complex instance).
    Nurbs {
        degree_u: usize,
        degree_v: usize,
        /// Control points, with the u index varying fastest as the file orders them.
        control: Vec<u64>,
        weights: Option<Vec<f64>>,
        multiplicities_u: Vec<usize>,
        multiplicities_v: Vec<usize>,
        knots_u: Vec<f64>,
        knots_v: Vec<f64>,
    },
    /// `TOROIDAL_SURFACE`: a placement, a major radius and a minor radius (ADR 0039).
    Torus {
        placement: u64,
        major: f64,
        minor: f64,
    },
    /// `SURFACE_OF_REVOLUTION`: a generator turned about an `AXIS1_PLACEMENT`.
    Revolution {
        generator: u64,
        axis: u64,
    },
    /// `OFFSET_SURFACE`: a surface offset along its normal by `distance`.
    Offset {
        basis_surface: u64,
        distance: f64,
    },
}

#[derive(Clone, Copy, Debug)]
struct EdgeEntity {
    number: u64,
    vertices: [u64; 2],
    curve: u64,
    same_sense: bool,
}

#[derive(Clone, Copy, Debug)]
struct BoundEntity {
    loop_of_coedges: u64,
    outer: bool,
    oriented: bool,
}

#[derive(Clone, Debug)]
struct FaceEntity {
    bounds: Vec<u64>,
    surface: u64,
    same_sense: bool,
}

/// A Part 21 file as stated: entities by number, and the records that refer to them.
#[derive(Default)]
struct Part21 {
    points: BTreeMap<u64, Point3>,
    directions: BTreeMap<u64, Vector3>,
    vectors: BTreeMap<u64, (u64, f64)>,
    placements: BTreeMap<u64, [Option<u64>; 3]>,
    curves: Vec<(u64, CurveEntity)>,
    composite_segments: BTreeMap<u64, (bool, u64)>,
    surfaces: Vec<(u64, SurfaceEntity)>,
    /// A 2D placement: a point and a reference direction in a parameter plane.
    placements2: BTreeMap<u64, [u64; 2]>,
    /// An axis a revolution turns about: a point and a direction.
    axis1_placements: BTreeMap<u64, [u64; 2]>,
    /// A pcurve: the surface whose parameters it is written in, and the representation that holds
    /// its 2D curve.
    pcurves: BTreeMap<u64, [u64; 2]>,
    /// The 2D curves a `DEFINITIONAL_REPRESENTATION` states, by its number.
    definitions: BTreeMap<u64, Vec<u64>>,
    /// The pcurves a surface-curve wrapper lists.
    wrappers: BTreeMap<u64, Vec<u64>>,
    /// The millimetres one unit of a numbered length entity is worth.
    unit_scales: BTreeMap<u64, f64>,
    /// A `CONVERSION_BASED_UNIT`: the `MEASURE_WITH_UNIT` that states its factor.
    conversion: Option<u64>,
    /// A `CONVERSION_BASED_UNIT` with `PLANE_ANGLE_UNIT`: the `PLANE_ANGLE_MEASURE_WITH_UNIT` id.
    angle_conversion: Option<u64>,
    /// Numbered `CONVERSION_BASED_UNIT` id -> `MEASURE_WITH_UNIT` id.
    conversion_units: BTreeMap<u64, u64>,
    /// The value and unit a `MEASURE_WITH_UNIT` states, by its number.
    measures: BTreeMap<u64, (f64, u64)>,
    /// `SHAPE_ASPECT` id -> `(name, description, of_shape)`.
    shape_aspects: BTreeMap<u64, (String, String, u64)>,
    /// `DATUM_FEATURE` id -> `(name, description, of_shape)`.
    datum_features: BTreeMap<u64, (String, String, u64)>,
    /// `DATUM` id -> `(name, description, of_shape, identification)`.
    datums: BTreeMap<u64, (String, String, u64, String)>,
    /// `LENGTH_MEASURE_WITH_UNIT` id -> `(value, unit_ref)`.
    length_measures: BTreeMap<u64, (f64, u64)>,
    /// `VALUE_REPRESENTATION_ITEM` id -> `(name, value)`.
    value_items: BTreeMap<u64, (String, f64)>,
    /// Geometric tolerances in file order: `(kind, name, magnitude_ref, target_aspect_ref, datum_refs)`.
    geometric_tolerances: Vec<(GeometricToleranceKind, String, u64, u64, Vec<u64>)>,
    vertices: Vec<(u64, u64)>,
    edges: Vec<EdgeEntity>,
    oriented: BTreeMap<u64, (u64, bool)>,
    loops: BTreeMap<u64, Vec<u64>>,
    vertex_loops: BTreeMap<u64, u64>,
    bounds: BTreeMap<u64, BoundEntity>,
    faces: BTreeMap<u64, FaceEntity>,
    shells: BTreeMap<u64, Vec<u64>>,
    oriented_shells: BTreeMap<u64, (u64, bool)>,
    solids: Vec<u64>,
    /// `MANIFOLD_SOLID_BREP` / `BREP_WITH_VOIDS` id -> shell / oriented shell ids.
    solid_shells: BTreeMap<u64, Vec<u64>>,
    /// Shell refs from `SHELL_BASED_SURFACE_MODEL`.
    surface_models: Vec<u64>,
    /// `SHELL_BASED_SURFACE_MODEL` id -> shell ids.
    surface_model_shells: BTreeMap<u64, Vec<u64>>,
    /// `NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION` id -> representation item ids.
    non_manifold_rep_items: BTreeMap<u64, Vec<u64>>,
    /// Curve / point refs from `GEOMETRIC_CURVE_SET`.
    wire_items: Vec<u64>,
    /// `GEOMETRIC_CURVE_SET` id -> item ids.
    wire_sets: BTreeMap<u64, Vec<u64>>,
    /// CAx-IF `COLOUR_RGB` id -> normalized `[r, g, b]`.
    colors: BTreeMap<u64, [f64; 3]>,
    fill_area_style_colours: BTreeMap<u64, u64>,
    fill_area_styles: BTreeMap<u64, Vec<u64>>,
    surface_style_fill_areas: BTreeMap<u64, u64>,
    surface_side_styles: BTreeMap<u64, Vec<u64>>,
    surface_style_usages: BTreeMap<u64, u64>,
    presentation_style_assignments: BTreeMap<u64, Vec<u64>>,
    styled_items: Vec<(Vec<u64>, u64)>,
    unit: Option<Unit>,
    /// The tolerance the file states, when it states one.
    stated_tolerance: Option<Tolerance>,
    si_unit: Option<(String, String)>,
    /// Every entity as it was written, so the assembly pass can read the product chain without the
    /// typed parsers having to know about it.
    records: BTreeMap<u64, (String, String)>,
    /// Complex `REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION` id -> `ITEM_DEFINED_TRANSFORMATION` id.
    complex_transforms: BTreeMap<u64, u64>,
    /// AP242 `COORDINATES_LIST` id -> 3D point list (1-based indexed in faces).
    coordinates_lists: BTreeMap<u64, Vec<Point3>>,
    /// AP242 triangulated face id -> face triangle mesh.
    tessellated_faces: BTreeMap<u64, TessellatedFaceEntity>,
    /// AP242 `TESSELLATED_SOLID` id -> triangulated face ids.
    tessellated_solids: BTreeMap<u64, Vec<u64>>,
    tessellated_solid_ids: Vec<u64>,
}

impl Part21 {
    /// Stage 1: parse Part 21 `HEADER` and `DATA`, including complex instances, and validate `SI_UNIT`.
    fn parse(text: &str) -> Result<Self, StepError> {
        let mut part = Self::default();
        for (line, statement) in statements(text) {
            if statement.is_empty() {
                continue;
            }
            if statement.starts_with('#') {
                part.entity(&statement, line)?;
            } else {
                part.header(&statement, line)?;
            }
        }
        // The unit is validated once here and used at build time: millimetres, another SI prefix
        // of the metre, or a conversion such as the inch are all lengths this reader states.
        part.length_unit()?;
        Ok(part)
    }
    /// Read one header statement, keeping the unit the document was written in.
    fn header(&mut self, statement: &str, line: usize) -> Result<(), StepError> {
        let keyword = statement.split('(').next().unwrap_or(statement).trim();
        match keyword {
            "ISO-10303-21" | "HEADER" | "ENDSEC" | "DATA" | "END-ISO-10303-21" | "FILE_NAME"
            | "FILE_SCHEMA" => Ok(()),
            "FILE_DESCRIPTION" => {
                // A file that does not say which unit the document was written in is in
                // millimetres, which is the file's own unit.
                let Some((_, described)) = statement.split_once(DESCRIPTION_UNIT) else {
                    return Ok(());
                };
                let code: String = described
                    .chars()
                    .take_while(|character| character.is_ascii_alphanumeric())
                    .collect();
                // A file may say what tolerance its body claims. Absent means the reader
                // derives one from the extent, which is what an older file implies.
                if let Some((_, stated)) = described.split_once(DESCRIPTION_TOLERANCE) {
                    let numbers: Vec<f64> = stated
                        .chars()
                        .take_while(|character| *character != '\'')
                        .collect::<String>()
                        .split(',')
                        .filter_map(|part| part.trim().parse::<f64>().ok())
                        .collect();
                    let [linear, angular, resolution] = numbers.as_slice() else {
                        return Err(StepError::Unsupported(format!(
                            "the file description states the tolerance `{stated}`, which is not \
                             three numbers"
                        )));
                    };
                    self.stated_tolerance = Some(
                        Tolerance::stated(*linear, *angular, *resolution).ok_or_else(|| {
                            StepError::Unsupported(format!(
                                "the file states a tolerance of {linear}, {angular}, \
                                 {resolution}, which is not a usable bound"
                            ))
                        })?,
                    );
                }
                self.unit = Some(Unit::parse(&code).ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "the file description names the unit `{code}`, which is not one of mm, \
                         cm, m or in"
                    ))
                })?);
                Ok(())
            }
            other => Err(StepError::Malformed {
                line,
                what: format!("`{other}` is not a header statement this subset reads"),
            }),
        }
    }

    /// Read one entity (simple or complex instance), refusing a name outside the subset by that name.
    fn entity(&mut self, statement: &str, line: usize) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let (number, entity, arguments) = match instance_of(statement, line)? {
            ParsedInstance::Simple {
                number,
                entity,
                arguments,
            } => (number, entity, arguments),
            ParsedInstance::Complex { number, parts } => {
                return self.complex_entity(number, &parts, line);
            }
        };
        self.records
            .insert(number, (entity.clone(), arguments.clone()));
        match entity.as_str() {
            "CARTESIAN_POINT" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let point = coordinates_of(items[0]).map_err(malformed)?;
                self.points.insert(number, point);
            }
            "DIRECTION" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let direction = direction_of(items[0]).map_err(malformed)?;
                self.directions.insert(number, direction);
            }
            "VECTOR" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let direction = reference_of(items[0]).map_err(malformed)?;
                let magnitude = number_of(items[1]).map_err(malformed)?;
                self.vectors.insert(number, (direction, magnitude));
            }
            "AXIS2_PLACEMENT_3D" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let placement = [
                    Some(reference_of(items[0]).map_err(malformed)?),
                    optional_reference_of(items[1]).map_err(malformed)?,
                    optional_reference_of(items[2]).map_err(malformed)?,
                ];
                self.placements.insert(number, placement);
            }
            "PARABOLA" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Parabola {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        focal_dist: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "POLYLINE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Polyline {
                        points: references_of(items[0]).map_err(malformed)?,
                    },
                ));
            }
            "COMPOSITE_CURVE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::CompositeCurve {
                        segments: references_of(items[0]).map_err(malformed)?,
                    },
                ));
            }
            "COMPOSITE_CURVE_SEGMENT" => {
                let items = arguments_of(inside(&arguments));
                if items.len() < 3 {
                    return Err(malformed(
                        "COMPOSITE_CURVE_SEGMENT needs transition, same_sense, and parent_curve"
                            .to_owned(),
                    ));
                }
                let same_sense = flag_of(items[1]).map_err(malformed)?;
                let parent_curve = reference_of(items[2]).map_err(malformed)?;
                self.composite_segments
                    .insert(number, (same_sense, parent_curve));
            }
            "ELLIPSE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Ellipse {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        major: number_of(items[1]).map_err(malformed)?,
                        minor: number_of(items[2]).map_err(malformed)?,
                    },
                ));
            }
            "LINE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Line {
                        point: reference_of(items[0]).map_err(malformed)?,
                        vector: reference_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "B_SPLINE_CURVE_WITH_KNOTS" => {
                // `('',degree,control_points,curve_form,closed,self_intersect,multiplicities,knots)`
                let items = named(&arguments, 8).map_err(malformed)?;
                let degree = integer_of(items[0]).map_err(malformed)?;
                let control = references_of(items[1]).map_err(malformed)?;
                let multiplicities = integers_of(items[5]).map_err(malformed)?;
                let knots = numbers_of(items[6]).map_err(malformed)?;
                if multiplicities.len() != knots.len() {
                    return Err(malformed(
                        "a knot list and its multiplicities have different lengths".to_owned(),
                    ));
                }
                self.curves.push((
                    number,
                    CurveEntity::Nurbs {
                        degree,
                        control,
                        weights: None,
                        multiplicities,
                        knots,
                    },
                ));
            }
            "RATIONAL_B_SPLINE_CURVE" => {
                return Err(StepError::Unsupported(
                    "RATIONAL_B_SPLINE_CURVE must appear inside a Part 21 complex instance \
                     alongside B_SPLINE_CURVE and B_SPLINE_CURVE_WITH_KNOTS"
                        .to_owned(),
                ));
            }
            "RATIONAL_B_SPLINE_SURFACE" => {
                return Err(StepError::Unsupported(
                    "RATIONAL_B_SPLINE_SURFACE must appear inside a Part 21 complex instance \
                     alongside B_SPLINE_SURFACE and B_SPLINE_SURFACE_WITH_KNOTS"
                        .to_owned(),
                ));
            }
            "CIRCLE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Circle {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" => {
                // ISO 10303-42: `('',#curve_3d,(#pcurve,…),.PCURVE_S1.)`. A file written before the
                // pcurve list moved beside the curve states the associated surface as well —
                // `('',#curve_3d,#surface,(#pcurve,…),.PCURVE_S1.)` — and both are read.
                let items = named(&arguments, 2).map_err(malformed)?;
                let inner = reference_of(items[0]).map_err(malformed)?;
                let pcurves = if items[1].trim_start().starts_with('(') {
                    references_of(items[1]).map_err(malformed)?
                } else {
                    match items.get(2) {
                        Some(list) => references_of(list).map_err(malformed)?,
                        None => Vec::new(),
                    }
                };
                self.wrappers.insert(number, pcurves);
                self.curves.push((number, CurveEntity::Alias { inner }));
            }
            "PLANE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Plane {
                        placement: reference_of(items[0]).map_err(malformed)?,
                    },
                ));
            }
            "CYLINDRICAL_SURFACE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Cylinder {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "SURFACE_OF_LINEAR_EXTRUSION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Extrusion {
                        generator: reference_of(items[0]).map_err(malformed)?,
                        direction: reference_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "SPHERICAL_SURFACE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Sphere {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "CONICAL_SURFACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Cone {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                        angle: number_of(items[2]).map_err(malformed)?,
                    },
                ));
            }
            "B_SPLINE_SURFACE_WITH_KNOTS" => {
                let items = named(&arguments, 12).map_err(malformed)?;
                let degree_u = integer_of(items[0]).map_err(malformed)?;
                let degree_v = integer_of(items[1]).map_err(malformed)?;
                let control = references_of(items[2]).map_err(malformed)?;
                let multiplicities_u = integers_of(items[7]).map_err(malformed)?;
                let multiplicities_v = integers_of(items[8]).map_err(malformed)?;
                let knots_u = numbers_of(items[9]).map_err(malformed)?;
                let knots_v = numbers_of(items[10]).map_err(malformed)?;
                if multiplicities_u.len() != knots_u.len()
                    || multiplicities_v.len() != knots_v.len()
                {
                    return Err(malformed(
                        "a knot list and its multiplicities have different lengths".to_owned(),
                    ));
                }
                self.surfaces.push((
                    number,
                    SurfaceEntity::Nurbs {
                        degree_u,
                        degree_v,
                        control,
                        weights: None,
                        multiplicities_u,
                        multiplicities_v,
                        knots_u,
                        knots_v,
                    },
                ));
            }
            "VERTEX_POINT" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                self.vertices
                    .push((number, reference_of(items[0]).map_err(malformed)?));
            }
            "EDGE_CURVE" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                self.edges.push(EdgeEntity {
                    number,
                    vertices: [
                        reference_of(items[0]).map_err(malformed)?,
                        reference_of(items[1]).map_err(malformed)?,
                    ],
                    curve: reference_of(items[2]).map_err(malformed)?,
                    same_sense: flag_of(items[3]).map_err(malformed)?,
                });
            }
            "ORIENTED_EDGE" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                self.oriented.insert(
                    number,
                    (
                        reference_of(items[2]).map_err(malformed)?,
                        flag_of(items[3]).map_err(malformed)?,
                    ),
                );
            }
            "EDGE_LOOP" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let coedges = references_of(items[0]).map_err(malformed)?;
                self.loops.insert(number, coedges);
            }
            "VERTEX_LOOP" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let vertex = reference_of(items[0]).map_err(malformed)?;
                self.vertex_loops.insert(number, vertex);
            }
            "FACE_OUTER_BOUND" | "FACE_BOUND" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.bounds.insert(
                    number,
                    BoundEntity {
                        loop_of_coedges: reference_of(items[0]).map_err(malformed)?,
                        outer: entity == "FACE_OUTER_BOUND",
                        oriented: flag_of(items[1]).map_err(malformed)?,
                    },
                );
            }
            "ADVANCED_FACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let bounds = references_of(items[0]).map_err(malformed)?;
                self.faces.insert(
                    number,
                    FaceEntity {
                        bounds,
                        surface: reference_of(items[1]).map_err(malformed)?,
                        same_sense: flag_of(items[2]).map_err(malformed)?,
                    },
                );
            }
            "CLOSED_SHELL" | "OPEN_SHELL" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let faces = references_of(items[0]).map_err(malformed)?;
                self.shells.insert(number, faces);
            }
            "ORIENTED_CLOSED_SHELL" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.oriented_shells.insert(
                    number,
                    (
                        reference_of(items[1]).map_err(malformed)?,
                        flag_of(items[2]).map_err(malformed)?,
                    ),
                );
            }
            "MANIFOLD_SOLID_BREP" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let shell_ref = reference_of(items[0]).map_err(malformed)?;
                self.solids.push(shell_ref);
                self.solid_shells.insert(number, vec![shell_ref]);
            }
            "BREP_WITH_VOIDS" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let outer = reference_of(items[0]).map_err(malformed)?;
                let voids = references_of(items[1]).map_err(malformed)?;
                let mut all = Vec::with_capacity(1 + voids.len());
                all.push(outer);
                all.extend(voids);
                self.solids.extend(all.iter().copied());
                self.solid_shells.insert(number, all);
            }
            "SHELL_BASED_SURFACE_MODEL" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let shells = references_of(items[0]).map_err(malformed)?;
                self.surface_models.extend(shells.iter().copied());
                self.surface_model_shells.insert(number, shells);
            }
            "GEOMETRIC_CURVE_SET" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let refs = references_of(items[0]).map_err(malformed)?;
                self.wire_items.extend(refs.iter().copied());
                self.wire_sets.insert(number, refs);
            }
            "COLOUR_RGB" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let r = number_of(items[0]).map_err(malformed)?;
                let g = number_of(items[1]).map_err(malformed)?;
                let b = number_of(items[2]).map_err(malformed)?;
                self.colors.insert(number, [r, g, b]);
            }
            "FILL_AREA_STYLE_COLOUR" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let colour = reference_of(items[0]).map_err(malformed)?;
                self.fill_area_style_colours.insert(number, colour);
            }
            "FILL_AREA_STYLE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let refs = references_of(items[0]).map_err(malformed)?;
                self.fill_area_styles.insert(number, refs);
            }
            "SURFACE_STYLE_FILL_AREA" => {
                let items = arguments_of(inside(&arguments));
                let Some(first) = items.first() else {
                    return Err(malformed(
                        "SURFACE_STYLE_FILL_AREA missing fill_area_style".to_owned(),
                    ));
                };
                self.surface_style_fill_areas
                    .insert(number, reference_of(first).map_err(malformed)?);
            }
            "SURFACE_SIDE_STYLE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let refs = references_of(items[0]).map_err(malformed)?;
                self.surface_side_styles.insert(number, refs);
            }
            "SURFACE_STYLE_USAGE" => {
                let items = arguments_of(inside(&arguments));
                if items.len() < 2 {
                    return Err(malformed(
                        "SURFACE_STYLE_USAGE needs side and style".to_owned(),
                    ));
                }
                self.surface_style_usages
                    .insert(number, reference_of(items[1]).map_err(malformed)?);
            }
            "PRESENTATION_STYLE_ASSIGNMENT" => {
                let items = arguments_of(inside(&arguments));
                let Some(first) = items.first() else {
                    return Err(malformed(
                        "PRESENTATION_STYLE_ASSIGNMENT missing styles".to_owned(),
                    ));
                };
                self.presentation_style_assignments
                    .insert(number, references_of(first).map_err(malformed)?);
            }
            "STYLED_ITEM" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let styles = references_of(items[0]).map_err(malformed)?;
                let item = reference_of(items[1]).map_err(malformed)?;
                self.styled_items.push((styles, item));
            }
            "APPLICATION_CONTEXT" | "MECHANICAL_CONTEXT" => {}
            "SI_UNIT" => self.si_unit_part(Some(number), &arguments, line)?,
            "MEASURE_WITH_UNIT" => self.measure(number, &arguments, line)?,
            "CONVERSION_BASED_UNIT" => self.conversion_unit(Some(number), &arguments, line)?,
            "DIMENSIONAL_EXPONENTS" => {}
            "SHAPE_ASPECT" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let desc = unquoted(items[0]);
                let of_shape = reference_of(items[1]).map_err(malformed)?;
                self.shape_aspects.insert(number, (name, desc, of_shape));
            }
            "DATUM_FEATURE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let desc = unquoted(items[0]);
                let of_shape = reference_of(items[1]).map_err(malformed)?;
                self.datum_features.insert(number, (name, desc, of_shape));
            }
            "DATUM" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let desc = unquoted(items[0]);
                let of_shape = reference_of(items[1]).map_err(malformed)?;
                let ident = unquoted(items[3]);
                self.datums.insert(number, (name, desc, of_shape, ident));
            }
            "LENGTH_MEASURE_WITH_UNIT" => {
                let items = arguments_of(inside(&arguments));
                if items.len() < 2 {
                    return Err(malformed(
                        "LENGTH_MEASURE_WITH_UNIT needs a value and a unit".to_owned(),
                    ));
                }
                let val = measure_value_of(items[0]).map_err(malformed)?;
                let unit_ref = reference_of(items[1]).map_err(malformed)?;
                self.length_measures.insert(number, (val, unit_ref));
                if val.is_finite() && val > 0.0 {
                    self.measures.insert(number, (val, unit_ref));
                }
            }
            "COORDINATES_LIST" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let coords = point_tuples_of(items[1]).map_err(malformed)?;
                self.coordinates_lists.insert(number, coords);
            }
            "COMPLEX_TRIANGULATED_FACE" => {
                let items = named(&arguments, 7).map_err(malformed)?;
                let coords_ref = reference_of(items[0]).map_err(malformed)?;
                let pnindex = if items[4].trim() == "$" || items[4].trim() == "()" {
                    Vec::new()
                } else {
                    integers_of(items[4]).map_err(malformed)?
                };
                let strips = index_tuples_of(items[5]).map_err(malformed)?;
                let fans = index_tuples_of(items[6]).map_err(malformed)?;
                let mut triangles = Vec::new();
                for strip in strips {
                    for i in 0..strip.len().saturating_sub(2) {
                        if i % 2 == 0 {
                            triangles.push([strip[i], strip[i + 1], strip[i + 2]]);
                        } else {
                            triangles.push([strip[i + 1], strip[i], strip[i + 2]]);
                        }
                    }
                }
                for fan in fans {
                    if fan.len() >= 3 {
                        for i in 1..fan.len() - 1 {
                            triangles.push([fan[0], fan[i], fan[i + 1]]);
                        }
                    }
                }
                self.tessellated_faces.insert(
                    number,
                    TessellatedFaceEntity {
                        coords_ref,
                        pnindex,
                        triangles,
                    },
                );
            }
            "TRIANGULATED_FACE" => {
                let items = named(&arguments, 6).map_err(malformed)?;
                let coords_ref = reference_of(items[0]).map_err(malformed)?;
                let pnindex = if items[4].trim() == "$" || items[4].trim() == "()" {
                    Vec::new()
                } else {
                    integers_of(items[4]).map_err(malformed)?
                };
                let raw_tris = index_tuples_of(items[5]).map_err(malformed)?;
                let triangles = raw_tris
                    .into_iter()
                    .filter(|t| t.len() >= 3)
                    .map(|t| [t[0], t[1], t[2]])
                    .collect();
                self.tessellated_faces.insert(
                    number,
                    TessellatedFaceEntity {
                        coords_ref,
                        pnindex,
                        triangles,
                    },
                );
            }
            "TRIANGULATED_SURFACE_SET" => {
                let items = named(&arguments, 5).map_err(malformed)?;
                let coords_ref = reference_of(items[0]).map_err(malformed)?;
                let pnindex = if items[3].trim() == "$" || items[3].trim() == "()" {
                    Vec::new()
                } else {
                    integers_of(items[3]).map_err(malformed)?
                };
                let raw_tris = index_tuples_of(items[4]).map_err(malformed)?;
                let triangles = raw_tris
                    .into_iter()
                    .filter(|t| t.len() >= 3)
                    .map(|t| [t[0], t[1], t[2]])
                    .collect();
                self.tessellated_faces.insert(
                    number,
                    TessellatedFaceEntity {
                        coords_ref,
                        pnindex,
                        triangles,
                    },
                );
            }
            "TESSELLATED_SOLID" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let faces = references_of(items[0]).map_err(malformed)?;
                self.tessellated_solids.insert(number, faces);
                self.tessellated_solid_ids.push(number);
            }
            "TESSELLATED_SHAPE_REPRESENTATION" => {}
            "VALUE_REPRESENTATION_ITEM" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let val = measure_value_of(items[0]).map_err(malformed)?;
                self.value_items.insert(number, (name, val));
            }
            "FLATNESS_TOLERANCE" => {
                self.parse_geometric_tolerance(GeometricToleranceKind::Flatness, &arguments, line)?;
            }
            "PERPENDICULARITY_TOLERANCE" => {
                self.parse_geometric_tolerance(
                    GeometricToleranceKind::Perpendicularity,
                    &arguments,
                    line,
                )?;
            }
            "POSITION_TOLERANCE" => {
                self.parse_geometric_tolerance(GeometricToleranceKind::Position, &arguments, line)?;
            }
            "PARALLELISM_TOLERANCE" => {
                self.parse_geometric_tolerance(
                    GeometricToleranceKind::Parallelism,
                    &arguments,
                    line,
                )?;
            }
            "GEOMETRIC_TOLERANCE" => {
                self.parse_geometric_tolerance(GeometricToleranceKind::Flatness, &arguments, line)?;
            }
            "AXIS2_PLACEMENT_2D" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.placements2.insert(
                    number,
                    [
                        reference_of(items[0]).map_err(malformed)?,
                        reference_of(items[1]).map_err(malformed)?,
                    ],
                );
            }
            "AXIS1_PLACEMENT" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.axis1_placements.insert(
                    number,
                    [
                        reference_of(items[0]).map_err(malformed)?,
                        reference_of(items[1]).map_err(malformed)?,
                    ],
                );
            }
            "PCURVE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let surface = reference_of(items[0]).map_err(malformed)?;
                let definition = reference_of(items[1]).map_err(malformed)?;
                self.pcurves.insert(number, [surface, definition]);
            }
            "DEFINITIONAL_REPRESENTATION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let curves = references_of(items[0]).map_err(malformed)?;
                self.definitions.insert(number, curves);
            }
            "TRIMMED_CURVE" => {
                let items = named(&arguments, 5).map_err(malformed)?;
                let (p0, v0) = trim_select_of(items[1]).map_err(malformed)?;
                let (p1, v1) = trim_select_of(items[2]).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Trimmed {
                        basis: reference_of(items[0]).map_err(malformed)?,
                        trims: [v0, v1],
                        trim_points: [p0, p1],
                        sense: flag_of(items[3]).map_err(malformed)?,
                    },
                ));
            }
            "TOROIDAL_SURFACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Torus {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        major: number_of(items[1]).map_err(malformed)?,
                        minor: number_of(items[2]).map_err(malformed)?,
                    },
                ));
            }
            "SURFACE_OF_REVOLUTION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Revolution {
                        generator: reference_of(items[0]).map_err(malformed)?,
                        axis: reference_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "OFFSET_SURFACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let basis_surface = reference_of(items[0]).map_err(malformed)?;
                let distance = number_of(items[1]).map_err(malformed)?;
                if !distance.is_finite() {
                    return Err(malformed(
                        "OFFSET_SURFACE distance must be finite".to_owned(),
                    ));
                }
                let _self_intersect = flag_of(items[2]).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Offset {
                        basis_surface,
                        distance,
                    },
                ));
            }
            "LENGTH_UNIT" => {}
            "NAMED_UNIT" => {}
            "PLANE_ANGLE_UNIT" => {}
            "SOLID_ANGLE_UNIT" => {}
            "PLANE_ANGLE_MEASURE_WITH_UNIT" => self.measure(number, &arguments, line)?,
            "GEOMETRIC_REPRESENTATION_CONTEXT" => {}
            "PARAMETRIC_REPRESENTATION_CONTEXT" => {}
            "REPRESENTATION_CONTEXT" => {}
            "GLOBAL_UNIT_ASSIGNED_CONTEXT" => {}
            "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT" => {}
            "MANIFOLD_SURFACE_SHAPE_REPRESENTATION" => {}
            "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let rep_items = references_of(items[0]).map_err(malformed)?;
                self.non_manifold_rep_items.insert(number, rep_items);
            }
            "GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION" => {}
            other if is_metadata(other) => self.record_metadata_color(other, number, &arguments),
            other => {
                return Err(StepError::Unknown {
                    entity: other.to_owned(),
                });
            }
        }
        Ok(())
    }

    fn record_metadata_color(&mut self, kind: &str, number: u64, arguments: &str) {
        if kind == "DRAUGHTING_PRE_DEFINED_COLOUR" {
            let name = unquoted(named_item(arguments)).to_ascii_lowercase();
            if let Some(rgb) = predefined_step_color(&name) {
                self.colors.insert(number, rgb);
            }
        }
    }

    fn complex_entity(
        &mut self,
        number: u64,
        parts: &[(String, String)],
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let mut is_curve = false;
        let mut is_surface = false;
        let mut b_spline_curve: Option<&str> = None;
        let mut b_spline_curve_knots: Option<&str> = None;
        let mut rational_curve: Option<&str> = None;
        let mut b_spline_surface: Option<&str> = None;
        let mut b_spline_surface_knots: Option<&str> = None;
        let mut rational_surface: Option<&str> = None;
        let has_angle_unit = parts
            .iter()
            .any(|(name, _)| matches!(name.as_str(), "PLANE_ANGLE_UNIT" | "SOLID_ANGLE_UNIT"));
        let has_length_unit = parts.iter().any(|(name, _)| name == "LENGTH_UNIT");

        for (name, args) in parts {
            match name.as_str() {
                "REPRESENTATION_ITEM" | "GEOMETRIC_REPRESENTATION_ITEM" => {}
                "CURVE" | "BOUNDED_CURVE" => is_curve = true,
                "B_SPLINE_CURVE" => {
                    is_curve = true;
                    b_spline_curve = Some(args.as_str());
                }
                "B_SPLINE_CURVE_WITH_KNOTS" => {
                    is_curve = true;
                    b_spline_curve_knots = Some(args.as_str());
                }
                "RATIONAL_B_SPLINE_CURVE" => {
                    is_curve = true;
                    rational_curve = Some(args.as_str());
                }
                "SURFACE" | "BOUNDED_SURFACE" => is_surface = true,
                "B_SPLINE_SURFACE" => {
                    is_surface = true;
                    b_spline_surface = Some(args.as_str());
                }
                "B_SPLINE_SURFACE_WITH_KNOTS" => {
                    is_surface = true;
                    b_spline_surface_knots = Some(args.as_str());
                }
                "RATIONAL_B_SPLINE_SURFACE" => {
                    is_surface = true;
                    rational_surface = Some(args.as_str());
                }
                // Units and representation contexts are complex instances too; their parts were
                // read above, and they carry no geometry of their own.
                "SI_UNIT" => {
                    if !has_angle_unit || has_length_unit {
                        self.si_unit_part(Some(number), args, line)?;
                    }
                }
                "CONVERSION_BASED_UNIT" => {
                    if has_angle_unit && !has_length_unit {
                        if let Ok(items) = named(args, 1)
                            && let Ok(measure) = reference_of(items[0])
                        {
                            self.angle_conversion = Some(measure);
                        }
                    } else if !has_angle_unit || has_length_unit {
                        self.conversion_unit(Some(number), args, line)?;
                    }
                }
                "MEASURE_WITH_UNIT" => self.measure(number, args, line)?,
                "LENGTH_UNIT" => {}
                "NAMED_UNIT" => {}
                "PLANE_ANGLE_UNIT" => {}
                "SOLID_ANGLE_UNIT" => {}
                "PLANE_ANGLE_MEASURE_WITH_UNIT" => self.measure(number, args, line)?,
                "GEOMETRIC_REPRESENTATION_CONTEXT" => {}
                "PARAMETRIC_REPRESENTATION_CONTEXT" => {}
                "REPRESENTATION_CONTEXT" => {}
                "GLOBAL_UNIT_ASSIGNED_CONTEXT" => {}
                "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT" => {}
                "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION" => {
                    let items = arguments_of(inside(args));
                    let transform_item = if items.len() >= 5 {
                        items[4]
                    } else {
                        items.first().copied().unwrap_or("")
                    };
                    let transform = reference_of(transform_item).map_err(malformed)?;
                    self.complex_transforms.insert(number, transform);
                }
                "REPRESENTATION_RELATIONSHIP" | "SHAPE_REPRESENTATION_RELATIONSHIP" => {}
                other if is_metadata(other) => {}
                other => {
                    return Err(StepError::Unknown {
                        entity: other.to_owned(),
                    });
                }
            }
        }

        if is_curve && is_surface {
            return Err(StepError::Unsupported(format!(
                "complex instance #{number} states both a curve and a surface"
            )));
        }

        if is_curve {
            let weights = match rational_curve {
                Some(args) => Some(numbers_nested_of(args).map_err(malformed)?),
                None => None,
            };
            let (degree, control, multiplicities, knots) =
                match (b_spline_curve, b_spline_curve_knots) {
                    (Some(curve_args), Some(knot_args)) => {
                        let c = partial_items(curve_args, 5).map_err(malformed)?;
                        let k = partial_items(knot_args, 2).map_err(malformed)?;
                        (
                            integer_of(c[0]).map_err(malformed)?,
                            references_of(c[1]).map_err(malformed)?,
                            integers_of(k[0]).map_err(malformed)?,
                            numbers_of(k[1]).map_err(malformed)?,
                        )
                    }
                    // A complex instance this writer emits states the whole curve in one partial entity,
                    // with its trailing name argument; the standard split form is read above.
                    (None, Some(knot_args)) => {
                        let k = partial_items(knot_args, 8).map_err(malformed)?;
                        (
                            integer_of(k[0]).map_err(malformed)?,
                            references_of(k[1]).map_err(malformed)?,
                            integers_of(k[5]).map_err(malformed)?,
                            numbers_of(k[6]).map_err(malformed)?,
                        )
                    }
                    _ => {
                        return Err(malformed(
                            "complex curve instance missing B_SPLINE_CURVE_WITH_KNOTS".to_owned(),
                        ));
                    }
                };
            if multiplicities.len() != knots.len() {
                return Err(malformed(
                    "a knot list and its multiplicities have different lengths".to_owned(),
                ));
            }
            self.curves.push((
                number,
                CurveEntity::Nurbs {
                    degree,
                    control,
                    weights,
                    multiplicities,
                    knots,
                },
            ));
            return Ok(());
        }

        if is_surface {
            let weights = match rational_surface {
                Some(args) => Some(numbers_nested_of(args).map_err(malformed)?),
                None => None,
            };
            let (degree_u, degree_v, control, multiplicities_u, multiplicities_v, knots_u, knots_v) =
                match (b_spline_surface, b_spline_surface_knots) {
                    (Some(surface_args), Some(knot_args)) => {
                        let s = partial_items(surface_args, 7).map_err(malformed)?;
                        let k = partial_items(knot_args, 4).map_err(malformed)?;
                        (
                            integer_of(s[0]).map_err(malformed)?,
                            integer_of(s[1]).map_err(malformed)?,
                            references_of(s[2]).map_err(malformed)?,
                            integers_of(k[0]).map_err(malformed)?,
                            integers_of(k[1]).map_err(malformed)?,
                            numbers_of(k[2]).map_err(malformed)?,
                            numbers_of(k[3]).map_err(malformed)?,
                        )
                    }
                    (None, Some(knot_args)) => {
                        let k = partial_items(knot_args, 12).map_err(malformed)?;
                        (
                            integer_of(k[0]).map_err(malformed)?,
                            integer_of(k[1]).map_err(malformed)?,
                            references_of(k[2]).map_err(malformed)?,
                            integers_of(k[7]).map_err(malformed)?,
                            integers_of(k[8]).map_err(malformed)?,
                            numbers_of(k[9]).map_err(malformed)?,
                            numbers_of(k[10]).map_err(malformed)?,
                        )
                    }
                    _ => {
                        return Err(malformed(
                            "complex surface instance missing B_SPLINE_SURFACE_WITH_KNOTS"
                                .to_owned(),
                        ));
                    }
                };
            if multiplicities_u.len() != knots_u.len() || multiplicities_v.len() != knots_v.len() {
                return Err(malformed(
                    "a knot list and its multiplicities have different lengths".to_owned(),
                ));
            }
            self.surfaces.push((
                number,
                SurfaceEntity::Nurbs {
                    degree_u,
                    degree_v,
                    control,
                    weights,
                    multiplicities_u,
                    multiplicities_v,
                    knots_u,
                    knots_v,
                },
            ));
            return Ok(());
        }

        Ok(())
    }

    /// The millimetres one unit of the file's numbers is worth.
    ///
    /// The file may state its length in millimetres, in another SI prefix of the metre, or as a
    /// conversion from such a unit — `INCH` is `25.4` of the millimetre base. The conversion wins
    /// when both are present, because that is the unit the geometry is stated in while the SI one
    /// is only its base.
    /// Radians per file angle unit (1.0 when radians, pi/180 when `CONVERSION_BASED_UNIT('DEGREE', ...)`).
    fn angle_scale(&self) -> f64 {
        if let Some(measure) = self.angle_conversion
            && let Some(&(value, _)) = self.measures.get(&measure)
            && value.is_finite()
            && value > 0.0
        {
            return value;
        }
        1.0
    }

    fn length_unit(&self) -> Result<f64, StepError> {
        if let Some(measure) = self.conversion {
            let (value, base) = self.measures.get(&measure).copied().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "CONVERSION_BASED_UNIT names measure #{measure}, which the file does not state"
                ))
            })?;
            let base_millimetres = self.unit_scales.get(&base).copied().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "the conversion factor for unit #{measure} is stated in unit #{base}, which the \
                     file does not define"
                ))
            })?;
            let millimetres = value * base_millimetres;
            if !(millimetres.is_finite() && millimetres > 0.0) {
                return Err(StepError::Unsupported(format!(
                    "CONVERSION_BASED_UNIT states {value} of unit #{base}, and {millimetres} \
                     millimetres is not a usable length"
                )));
            }
            return Ok(millimetres);
        }
        if let Some((prefix, name)) = &self.si_unit {
            return si_millimetres(prefix, name);
        }
        Err(StepError::Unsupported(
            "the file states no length unit, so the length of its numbers is unknown".to_owned(),
        ))
    }

    /// One `SI_UNIT` as a length: its prefix says how many millimetres one unit is.
    fn si_unit_part(
        &mut self,
        number: Option<u64>,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let items = arguments_of(inside(arguments));
        let [prefix, name] = match items[..] {
            [prefix, name] => [prefix, name],
            _ => {
                return Err(malformed(
                    "SI_UNIT is not a prefix and a unit name".to_owned(),
                ));
            }
        };
        if matches!(name, ".RADIAN." | ".STERADIAN.") {
            return Ok(());
        }
        let millimetres = si_millimetres(prefix, name)?;
        self.si_unit = Some((prefix.to_owned(), name.to_owned()));
        if let Some(number) = number {
            self.unit_scales.insert(number, millimetres);
        }
        Ok(())
    }

    /// A `CONVERSION_BASED_UNIT`, whose factor is a `MEASURE_WITH_UNIT` stated elsewhere.
    fn conversion_unit(
        &mut self,
        number: Option<u64>,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        // `('name',#conversion_factor)`: one argument after the entity's own name.
        let items = named(arguments, 1).map_err(malformed)?;
        let measure = reference_of(items[0]).map_err(malformed)?;
        self.conversion = Some(measure);
        if let Some(number) = number {
            self.conversion_units.insert(number, measure);
        }
        Ok(())
    }

    /// A `MEASURE_WITH_UNIT`: a value and the unit the value is counted in.
    fn measure(&mut self, number: u64, arguments: &str, line: usize) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let items = arguments_of(inside(arguments));
        let [value, unit] = match items[..] {
            [value, unit] => [value, unit],
            _ => {
                return Err(malformed(
                    "MEASURE_WITH_UNIT is not a value and a unit".to_owned(),
                ));
            }
        };
        let value = measure_value_of(value).map_err(malformed)?;
        // A conversion factor is a ratio: zero or negative would invert or erase a solid, and a
        // number that is not finite is not a unit.
        if !(value.is_finite() && value > 0.0) {
            return Err(StepError::Unsupported(format!(
                "MEASURE_WITH_UNIT #{number} states the conversion factor {value}, and a factor must \
                 be positive and finite"
            )));
        }
        let unit = reference_of(unit).map_err(malformed)?;
        self.measures.insert(number, (value, unit));
        Ok(())
    }

    fn missing(reference: u64, kind: &str) -> StepError {
        StepError::Unsupported(format!("the file does not define {kind} #{reference}"))
    }

    fn point_at(&self, reference: u64, scale: f64) -> Result<Point3, StepError> {
        let point = self
            .points
            .get(&reference)
            .ok_or_else(|| Self::missing(reference, "point"))?;
        Ok(Point3::new(
            point.x / scale,
            point.y / scale,
            point.z / scale,
        ))
    }

    /// The whole of a curve, for a surface that is generated by one: no trim, because a surface is
    /// unbounded and the face trims it.
    fn generator_of(&self, reference: u64, scale: f64) -> Result<CurveDef, StepError> {
        let curve = self
            .curves
            .iter()
            .find(|(number, _)| *number == reference)
            .map(|(_, curve)| curve)
            .ok_or_else(|| Self::missing(reference, "curve"))?;
        match curve.clone() {
            CurveEntity::Alias { inner } => self.generator_of(inner, scale),
            CurveEntity::Nurbs {
                degree,
                control,
                weights,
                multiplicities,
                knots,
            } => self.spline(
                degree,
                &control,
                weights.as_deref(),
                &multiplicities,
                &knots,
                scale,
            ),
            CurveEntity::Ellipse {
                placement,
                major,
                minor,
            } => {
                let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                Ok(CurveDef::Ellipse {
                    centre,
                    normal,
                    x_axis,
                    major: major / scale,
                    minor: minor / scale,
                    start: 0.0,
                    span: std::f64::consts::TAU,
                })
            }
            CurveEntity::Circle { placement, radius } => {
                let (centre, normal) = self.placement_at(placement, scale)?;
                Ok(CurveDef::Circle {
                    centre,
                    normal,
                    radius: radius / scale,
                    start: 0.0,
                    span: std::f64::consts::TAU,
                })
            }
            CurveEntity::Line { point, vector } => {
                let origin = self.point_at(point, scale)?;
                let (direction, magnitude) = self
                    .vectors
                    .get(&vector)
                    .copied()
                    .ok_or_else(|| Self::missing(vector, "vector"))?;
                Ok(CurveDef::Line {
                    origin,
                    direction: self.axis_at(direction)?,
                    length: magnitude / scale,
                })
            }
            CurveEntity::Parabola {
                placement,
                focal_dist,
            } => {
                // Infer parameter range from faces using surfaces that reference this generator.
                let t_range =
                    self.infer_parabola_generator_range(reference, placement, focal_dist, scale)?;
                self.parabola_nurbs(reference, placement, focal_dist, None, Some(t_range), scale)
            }
            CurveEntity::Polyline { points } => self.polyline_nurbs(reference, &points, scale),
            CurveEntity::CompositeCurve { segments } => {
                self.composite_curve_nurbs(reference, &segments, scale)
            }
            // A generator this reader cannot state as a whole curve is refused by the surface that
            // wanted it, and the words name the curve rather than the surface alone.
            CurveEntity::Trimmed { .. } => Err(StepError::Unsupported(format!(
                "CURVE #{reference} is a trimmed curve, and a surface generator is a whole curve"
            ))),
        }
    }

    /// The curve `B_SPLINE_CURVE_WITH_KNOTS` states, with the file's unit applied to its control points.
    ///
    /// The curve validates itself before it is returned: a malformed spline — a knot count that does not match
    /// its degree and control points, a weight that is not positive — is a refusal with the file's numbers in
    /// it, not a value that panics on its first evaluation.
    fn spline(
        &self,
        degree: usize,
        control: &[u64],
        weights: Option<&[f64]>,
        multiplicities: &[usize],
        knots: &[f64],
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        let mut points = Vec::with_capacity(control.len());
        for number in control {
            // Through the same conversion every other point reference uses: the file's numbers are in the
            // file's unit, and `scale` is the factor between that unit and the millimetre the model states.
            points.push(self.point_at(*number, scale)?);
        }
        let expanded = expand_knots(multiplicities, knots);
        let weights_vec = match weights {
            Some(w) => {
                if w.len() != points.len() {
                    return Err(StepError::Unsupported(format!(
                        "RATIONAL_B_SPLINE_CURVE: {} weights do not match {} control points",
                        w.len(),
                        points.len()
                    )));
                }
                w.to_vec()
            }
            None => vec![1.0; points.len()],
        };
        cadio_model::NurbsCurve::new(degree, points, weights_vec, expanded)
            .map(CurveDef::Nurbs)
            .map_err(|error| StepError::Unsupported(format!("B_SPLINE_CURVE_WITH_KNOTS: {error}")))
    }

    /// Infer `[t0, t1]` for an untrimmed `PARABOLA` used as a surface generator from face vertices.
    fn infer_parabola_generator_range(
        &self,
        curve_ref: u64,
        placement: u64,
        focal_dist: f64,
        scale: f64,
    ) -> Result<(f64, f64), StepError> {
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let f = focal_dist / scale;
        if !(f.is_finite() && f > 0.0) {
            return Err(StepError::Unsupported(format!(
                "PARABOLA #{curve_ref} has invalid focal distance {focal_dist}"
            )));
        }
        let matching_surfaces: BTreeSet<u64> = self
            .surfaces
            .iter()
            .filter_map(|(sid, s)| match s {
                SurfaceEntity::Extrusion { generator, .. }
                | SurfaceEntity::Revolution { generator, .. }
                    if *generator == curve_ref =>
                {
                    Some(*sid)
                }
                _ => None,
            })
            .collect();
        let mut t_min = f64::INFINITY;
        let mut t_max = f64::NEG_INFINITY;
        for face in self.faces.values() {
            if !matching_surfaces.contains(&face.surface) {
                continue;
            }
            for bound_ref in &face.bounds {
                let Some(bound) = self.bounds.get(bound_ref) else {
                    continue;
                };
                let Some(oriented_refs) = self.loops.get(&bound.loop_of_coedges) else {
                    continue;
                };
                for oriented_ref in oriented_refs {
                    let Some((edge_ref, _)) = self.oriented.get(oriented_ref).copied() else {
                        continue;
                    };
                    let Some(edge) = self.edges.iter().find(|e| e.number == edge_ref) else {
                        continue;
                    };
                    for v_ref in edge.vertices {
                        let Some((_, pt_ref)) = self.vertices.iter().find(|(v, _)| *v == v_ref)
                        else {
                            continue;
                        };
                        if let Ok(pt) = self.point_at(*pt_ref, scale) {
                            let t = (pt - origin).dot(y_axis) / (2.0 * f);
                            t_min = t_min.min(t);
                            t_max = t_max.max(t);
                        }
                    }
                }
            }
        }
        if t_min.is_finite() && t_max.is_finite() && (t_max - t_min).abs() > 1e-12 {
            Ok((t_min, t_max))
        } else {
            Ok((-1.0, 1.0))
        }
    }

    /// Exact degree-2 polynomial Bezier `CurveDef::Nurbs` for a bounded `PARABOLA`.
    fn parabola_nurbs(
        &self,
        number: u64,
        placement: u64,
        focal_dist: f64,
        trim_points: Option<(Point3, Point3)>,
        t_range: Option<(f64, f64)>,
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let f = focal_dist / scale;
        if !(f.is_finite() && f > 0.0) {
            return Err(StepError::Unsupported(format!(
                "PARABOLA #{number} has invalid focal distance {focal_dist}"
            )));
        }
        let (t0, t1) = if let Some((a, b)) = t_range {
            (a, b)
        } else if let Some((from, to)) = trim_points {
            let y0 = (from - origin).dot(y_axis);
            let y1 = (to - origin).dot(y_axis);
            (y0 / (2.0 * f), y1 / (2.0 * f))
        } else {
            return Err(StepError::Unsupported(format!(
                "PARABOLA #{number} is unbounded and has no trim"
            )));
        };
        if (t1 - t0).abs() <= 1e-12 {
            return Err(StepError::Unsupported(format!(
                "PARABOLA #{number} has a degenerate zero-length trim"
            )));
        }
        let p = |t: f64| origin + x_axis * (f * t * t) + y_axis * (2.0 * f * t);
        let dp = |t: f64| x_axis * (2.0 * f * t) + y_axis * (2.0 * f);
        let c0 = p(t0);
        let c1 = c0 + dp(t0) * ((t1 - t0) * 0.5);
        let c2 = p(t1);
        cadio_model::NurbsCurve::new(
            2,
            vec![c0, c1, c2],
            vec![1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map(CurveDef::Nurbs)
        .map_err(|error| StepError::Unsupported(format!("PARABOLA #{number}: {error}")))
    }

    /// Exact degree-1 clamped `CurveDef::Nurbs` for a `POLYLINE`.
    fn polyline_nurbs(
        &self,
        number: u64,
        point_refs: &[u64],
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        let mut pts = Vec::with_capacity(point_refs.len());
        for &pt_ref in point_refs {
            let pt = self.point_at(pt_ref, scale)?;
            if pts
                .last()
                .is_none_or(|prev: &Point3| prev.distance(pt) > 1e-12)
            {
                pts.push(pt);
            }
        }
        if pts.len() < 2 {
            return Err(StepError::Unsupported(format!(
                "POLYLINE #{number} must have at least 2 distinct points"
            )));
        }
        let n = pts.len();
        let weights = vec![1.0; n];
        let mut knots = Vec::with_capacity(n + 2);
        knots.push(0.0);
        knots.push(0.0);
        for i in 1..(n - 1) {
            knots.push(i as f64 / (n - 1) as f64);
        }
        knots.push(1.0);
        knots.push(1.0);
        cadio_model::NurbsCurve::new(1, pts, weights, knots)
            .map(CurveDef::Nurbs)
            .map_err(|error| StepError::Unsupported(format!("POLYLINE #{number}: {error}")))
    }

    /// Convert a `COMPOSITE_CURVE` of `COMPOSITE_CURVE_SEGMENT`s into a single clamped `CurveDef::Nurbs`.
    fn composite_curve_nurbs(
        &self,
        number: u64,
        segment_refs: &[u64],
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        if segment_refs.is_empty() {
            return Err(StepError::Unsupported(format!(
                "COMPOSITE_CURVE #{number} has no segments"
            )));
        }
        let mut segments = Vec::with_capacity(segment_refs.len());
        for &seg_ref in segment_refs {
            let (same_sense, parent_ref) = self
                .composite_segments
                .get(&seg_ref)
                .copied()
                .ok_or_else(|| Self::missing(seg_ref, "COMPOSITE_CURVE_SEGMENT"))?;
            let mut nc = self.curve_ref_to_nurbs(parent_ref, scale)?;
            if !same_sense {
                nc = nurbs_reverse(&nc);
            }
            segments.push(nc);
        }
        let merged = nurbs_concat(&segments)
            .map_err(|e| StepError::Unsupported(format!("COMPOSITE_CURVE #{number}: {e}")))?;
        Ok(CurveDef::Nurbs(merged))
    }

    fn curve_ref_to_nurbs(
        &self,
        curve_ref: u64,
        scale: f64,
    ) -> Result<cadio_model::NurbsCurve, StepError> {
        let mut current = curve_ref;
        for _ in 0..8 {
            if let Some(CurveEntity::Alias { inner }) = self.curve_entity(current) {
                current = *inner;
            } else {
                break;
            }
        }
        let entity = self
            .curve_entity(current)
            .cloned()
            .ok_or_else(|| Self::missing(current, "curve"))?;
        match entity {
            CurveEntity::Nurbs {
                degree,
                control,
                weights,
                multiplicities,
                knots,
            } => {
                let CurveDef::Nurbs(nc) = self.spline(
                    degree,
                    &control,
                    weights.as_deref(),
                    &multiplicities,
                    &knots,
                    scale,
                )?
                else {
                    unreachable!();
                };
                Ok(nc)
            }
            CurveEntity::Polyline { points } => {
                let CurveDef::Nurbs(nc) = self.polyline_nurbs(current, &points, scale)? else {
                    unreachable!();
                };
                Ok(nc)
            }
            CurveEntity::CompositeCurve { segments } => {
                let CurveDef::Nurbs(nc) = self.composite_curve_nurbs(current, &segments, scale)?
                else {
                    unreachable!();
                };
                Ok(nc)
            }
            CurveEntity::Line { point, vector } => {
                let origin = self.point_at(point, scale)?;
                let (dir_ref, mag) = self
                    .vectors
                    .get(&vector)
                    .copied()
                    .ok_or_else(|| Self::missing(vector, "vector"))?;
                let dir = self.axis_at(dir_ref)?;
                let end = origin + dir * (mag / scale);
                cadio_model::NurbsCurve::new(
                    1,
                    vec![origin, end],
                    vec![1.0, 1.0],
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .map_err(|e| StepError::Unsupported(format!("LINE #{current}: {e}")))
            }
            CurveEntity::Trimmed {
                basis,
                trims,
                trim_points,
                sense,
            } => {
                let def =
                    self.resolve_trimmed_curve(current, basis, trims, trim_points, sense, scale)?;
                curve_def_to_nurbs(&def)
                    .map_err(|e| StepError::Unsupported(format!("TRIMMED_CURVE #{current}: {e}")))
            }
            other => {
                let def = match other {
                    CurveEntity::Circle { placement, radius } => {
                        let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                        let r = radius / scale;
                        let pt = centre + x_axis * r;
                        CurveDef::arc_between(centre, normal, r, pt, pt, true)
                    }
                    CurveEntity::Ellipse {
                        placement,
                        major,
                        minor,
                    } => {
                        let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                        CurveDef::Ellipse {
                            centre,
                            normal,
                            x_axis,
                            major: major / scale,
                            minor: minor / scale,
                            start: 0.0,
                            span: std::f64::consts::TAU,
                        }
                    }
                    _ => {
                        return Err(StepError::Unsupported(format!(
                            "COMPOSITE_CURVE_SEGMENT curve #{current} is unsupported"
                        )));
                    }
                };
                curve_def_to_nurbs(&def)
                    .map_err(|e| StepError::Unsupported(format!("CURVE #{current}: {e}")))
            }
        }
    }

    fn resolve_trimmed_curve(
        &self,
        item_ref: u64,
        basis: u64,
        trims: [Option<f64>; 2],
        trim_points: [Option<u64>; 2],
        sense: bool,
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        let mut inner = basis;
        for _ in 0..8 {
            if let Some(CurveEntity::Alias { inner: next }) = self.curve_entity(inner) {
                inner = *next;
            } else {
                break;
            }
        }
        let Some(basis_curve) = self.curve_entity(inner).cloned() else {
            return Err(Self::missing(inner, "trimmed basis curve"));
        };
        let p0 = trim_points[0]
            .map(|r| self.point_at(r, scale))
            .transpose()?;
        let p1 = trim_points[1]
            .map(|r| self.point_at(r, scale))
            .transpose()?;
        match basis_curve {
            CurveEntity::Line { point, vector } => {
                let origin = self.point_at(point, scale)?;
                let (dir_ref, mag) = self
                    .vectors
                    .get(&vector)
                    .copied()
                    .ok_or_else(|| Self::missing(vector, "vector"))?;
                let dir = self.axis_at(dir_ref)?;
                let step_scale = mag / scale;
                let from = p0.unwrap_or_else(|| {
                    let t = trims[0].unwrap_or(0.0);
                    origin + dir * (t * step_scale)
                });
                let to = p1.unwrap_or_else(|| {
                    let t = trims[1].unwrap_or(1.0);
                    origin + dir * (t * step_scale)
                });
                let (from, to) = if sense { (from, to) } else { (to, from) };
                let line_dir = (to - from).normalized().unwrap_or(dir);
                Ok(CurveDef::Line {
                    origin: from,
                    direction: line_dir,
                    length: from.distance(to),
                })
            }
            CurveEntity::Circle { placement, radius } => {
                let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                let radius = radius / scale;
                let y_axis = normal.cross(x_axis);
                let angle_scale = self.angle_scale();
                let from = p0.unwrap_or_else(|| {
                    let t = trims[0].map(|v| v * angle_scale).unwrap_or(0.0);
                    centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                });
                let to = p1.unwrap_or_else(|| {
                    let t = trims[1]
                        .map(|v| v * angle_scale)
                        .unwrap_or(std::f64::consts::TAU);
                    centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                });
                Ok(CurveDef::arc_between(
                    centre, normal, radius, from, to, sense,
                ))
            }
            CurveEntity::Ellipse {
                placement,
                major,
                minor,
            } => {
                let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                let (major, minor) = (major / scale, minor / scale);
                let y_axis = normal.cross(x_axis);
                let angle_scale = self.angle_scale();
                let angle = |pt: Point3| {
                    let off = pt - centre;
                    (y_axis.dot(off) / minor).atan2(x_axis.dot(off) / major)
                };
                let t0 = trims[0]
                    .map(|v| v * angle_scale)
                    .or_else(|| p0.map(angle))
                    .unwrap_or(0.0);
                let t1 = trims[1]
                    .map(|v| v * angle_scale)
                    .or_else(|| p1.map(angle))
                    .unwrap_or(std::f64::consts::TAU);
                let mut span = if sense { t1 - t0 } else { t0 - t1 };
                if span.abs() <= 1e-9 {
                    span = std::f64::consts::TAU;
                }
                while span <= 0.0 {
                    span += std::f64::consts::TAU;
                }
                let start_angle = if sense { t0 } else { t1 };
                Ok(CurveDef::Ellipse {
                    centre,
                    normal,
                    x_axis,
                    major,
                    minor,
                    start: start_angle,
                    span,
                })
            }
            CurveEntity::Parabola {
                placement,
                focal_dist,
            } => {
                let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                let y_axis = normal.cross(x_axis);
                let f = focal_dist / scale;
                let t0 = if let Some(pt) = p0 {
                    (pt - origin).dot(y_axis) / (2.0 * f)
                } else if let Some(v) = trims[0] {
                    (v / scale) / (2.0 * f)
                } else {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on PARABOLA #{inner} has no start trim"
                    )));
                };
                let t1 = if let Some(pt) = p1 {
                    (pt - origin).dot(y_axis) / (2.0 * f)
                } else if let Some(v) = trims[1] {
                    (v / scale) / (2.0 * f)
                } else {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on PARABOLA #{inner} has no end trim"
                    )));
                };
                let (t0, t1) = if sense { (t0, t1) } else { (t1, t0) };
                self.parabola_nurbs(inner, placement, focal_dist, None, Some((t0, t1)), scale)
            }
            CurveEntity::Nurbs {
                degree,
                control,
                weights,
                multiplicities,
                knots,
            } => self.spline(
                degree,
                &control,
                weights.as_deref(),
                &multiplicities,
                &knots,
                scale,
            ),
            CurveEntity::Polyline { points } => self.polyline_nurbs(inner, &points, scale),
            CurveEntity::CompositeCurve { segments } => {
                self.composite_curve_nurbs(inner, &segments, scale)
            }
            _ => Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref}: unsupported trimmed basis curve"
            ))),
        }
    }

    fn axis_at(&self, reference: u64) -> Result<Vector3, StepError> {
        self.directions
            .get(&reference)
            .copied()
            .ok_or_else(|| Self::missing(reference, "direction"))
    }

    /// The unit direction a `VECTOR` states, or the direction of a bare `DIRECTION` reference.
    fn vector_direction(&self, reference: u64) -> Result<Vector3, StepError> {
        let direction = match self.vectors.get(&reference).copied() {
            Some((direction, magnitude)) => {
                if !(magnitude.is_finite() && magnitude != 0.0) {
                    return Err(StepError::Unsupported(format!(
                        "VECTOR #{reference} states the magnitude {magnitude}, so its sweep has no \
                         direction"
                    )));
                }
                self.axis_at(direction)?
            }
            None => self.axis_at(reference)?,
        };
        direction.normalized().ok_or_else(|| {
            StepError::Unsupported(format!(
                "the sweep direction #{reference} has no length, so it names no direction"
            ))
        })
    }

    /// A placement's origin and axis, in the document's unit.
    /// The frame a placement states: where it is, which way is up, and which way is right.
    ///
    /// An ellipse needs the third one: its major axis is a direction *in* the plane, and without it the
    /// shape would be read as an ellipse of unknown orientation — which is a different curve.
    fn frame_at(
        &self,
        reference: u64,
        scale: f64,
    ) -> Result<(Point3, Vector3, Vector3), StepError> {
        let placement = self
            .placements
            .get(&reference)
            .ok_or_else(|| Self::missing(reference, "placement"))?;
        let origin_ref = placement[0].ok_or_else(|| Self::missing(reference, "placement point"))?;
        let normal = match placement[1] {
            Some(id) => self.axis_at(id)?.normalized().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "AXIS2_PLACEMENT_3D #{reference} has a zero-length axis"
                ))
            })?,
            None => Vector3::new(0.0, 0.0, 1.0),
        };
        let x_axis = match placement[2] {
            Some(id) => {
                let stated = self.axis_at(id)?;
                // STEP states a reference direction; the reader projects it into the plane, because a file may
                // state one that is not quite perpendicular and the basis must still be a basis.
                (stated - normal * normal.dot(stated)).normalized().ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "AXIS2_PLACEMENT_3D #{reference} states x along its own normal, so it has no basis"
                    ))
                })?
            }
            None => default_ref_direction(normal),
        };
        Ok((self.point_at(origin_ref, scale)?, normal, x_axis))
    }

    fn placement_at(&self, reference: u64, scale: f64) -> Result<(Point3, Vector3), StepError> {
        let placement = self
            .placements
            .get(&reference)
            .ok_or_else(|| Self::missing(reference, "placement"))?;
        let origin_ref = placement[0].ok_or_else(|| Self::missing(reference, "placement point"))?;
        let axis = match placement[1] {
            Some(id) => self.axis_at(id)?,
            None => Vector3::new(0.0, 0.0, 1.0),
        };
        Ok((self.point_at(origin_ref, scale)?, axis))
    }

    /// An `AXIS1_PLACEMENT`'s point and direction, in the document's unit.
    fn axis1_at(&self, reference: u64, scale: f64) -> Result<(Point3, Vector3), StepError> {
        let placement = self
            .axis1_placements
            .get(&reference)
            .ok_or_else(|| Self::missing(reference, "axis placement"))?;
        Ok((
            self.point_at(placement[0], scale)?,
            self.axis_at(placement[1])?,
        ))
    }

    /// A 2D placement's point and reference direction, the frame a parameter-plane curve states.
    fn frame2_at(&self, reference: u64) -> Result<(Point2, Vector2), StepError> {
        let placement = self
            .placements2
            .get(&reference)
            .ok_or_else(|| Self::missing(reference, "2D placement"))?;
        let point = self
            .points
            .get(&placement[0])
            .ok_or_else(|| Self::missing(placement[0], "point"))?;
        let direction = self
            .directions
            .get(&placement[1])
            .ok_or_else(|| Self::missing(placement[1], "direction"))?;
        let stated = Vector2::new(direction.x, direction.y);
        let length = (stated.x * stated.x + stated.y * stated.y).sqrt();
        if !(length.is_finite() && length > 1e-12) {
            return Err(StepError::Unsupported(format!(
                "AXIS2_PLACEMENT_2D #{reference} states a reference direction with no length"
            )));
        }
        Ok((
            Point2::new(point.x, point.y),
            Vector2::new(stated.x / length, stated.y / length),
        ))
    }

    /// One curve entity by the number the file gives it.
    fn curve_entity(&self, number: u64) -> Option<&CurveEntity> {
        self.curves
            .iter()
            .find(|(found, _)| *found == number)
            .map(|(_, curve)| curve)
    }

    /// The pcurve a `PCURVE` states for a surface, read into the model's own parameter plane.
    ///
    /// The curve is **checked, not trusted**: one that does not reproduce the edge's curve on that
    /// surface is answered as absent rather than stored, so a file whose pcurve is stated for a
    /// different trim still reads a valid body (docs/adr/0037).
    fn pcurve_of(
        &self,
        number: u64,
        surface_ref: (u64, &SurfaceDef),
        curve: &CurveDef,
        same_sense: bool,
        scale: f64,
        tolerance: f64,
    ) -> Result<Option<PCurve>, StepError> {
        let (surface_number, surface) = surface_ref;
        let [stated_surface, definition] = match self.pcurves.get(&number).copied() {
            Some(pair) => pair,
            None => return Ok(None),
        };
        if stated_surface != surface_number {
            return Ok(None);
        }
        let Some(items) = self.definitions.get(&definition) else {
            return Ok(None);
        };
        let Some(item) = items.first().copied() else {
            return Ok(None);
        };
        // A trimmed curve states its run between two of its basis's parameters; anything else is the
        // run of the whole basis curve.
        let mut basis = item;
        let mut trim = None;
        for _ in 0..8 {
            match self.curve_entity(basis) {
                Some(CurveEntity::Trimmed {
                    basis: inner,
                    trims: [Some(t0), Some(t1)],
                    sense,
                    ..
                }) => {
                    trim = Some(([*t0, *t1], *sense));
                    basis = *inner;
                }
                Some(CurveEntity::Trimmed { .. }) => return Ok(None),
                Some(_) => break,
                None => return Ok(None),
            }
        }
        let candidate = match self.curve_entity(basis).cloned() {
            Some(CurveEntity::Line { point, vector }) => {
                let Some(point) = self.points.get(&point) else {
                    return Ok(None);
                };
                let Some((reference, magnitude)) = self.vectors.get(&vector).copied() else {
                    return Ok(None);
                };
                // A DIRECTION is not promised to be unit length, so the run is measured along the
                // unit direction and the vector's magnitude is the basis parameter's span.
                let Some(direction) = self.directions.get(&reference).and_then(|direction| {
                    let length = (direction.x * direction.x + direction.y * direction.y).sqrt();
                    (length.is_finite() && length > 1e-12)
                        .then(|| Vector2::new(direction.x / length, direction.y / length))
                }) else {
                    return Ok(None);
                };
                let (from_parameter, to_parameter) = match trim {
                    Some(([low, high], sense)) => {
                        let span = if sense {
                            high - low
                        } else {
                            -(high - low).abs()
                        };
                        (low, low + span)
                    }
                    None => (0.0, magnitude),
                };
                let at = |parameter: f64| {
                    Point2::new(
                        point.x + direction.x * parameter,
                        point.y + direction.y * parameter,
                    )
                };
                PCurve::Line2 {
                    from: parameters_from_file(surface, at(from_parameter), scale)?,
                    to: parameters_from_file(surface, at(to_parameter), scale)?,
                }
            }
            Some(CurveEntity::Circle { placement, radius }) => {
                let (centre, x_axis) = match self.frame2_at(placement) {
                    Ok(frame) => frame,
                    Err(_) => return Ok(None),
                };
                let factor = match isotropic_factor(surface, scale) {
                    Ok(factor) => factor,
                    Err(_) => return Ok(None),
                };
                let base = x_axis.y.atan2(x_axis.x);
                let (start, span) = run_of(trim);
                PCurve::Circle2 {
                    centre: Point2::new(centre.x / factor, centre.y / factor),
                    radius: radius / factor,
                    start: base + start,
                    span,
                }
            }
            Some(CurveEntity::Ellipse {
                placement,
                major,
                minor,
            }) => {
                let (centre, x_axis) = match self.frame2_at(placement) {
                    Ok(frame) => frame,
                    Err(_) => return Ok(None),
                };
                let factor = match isotropic_factor(surface, scale) {
                    Ok(factor) => factor,
                    Err(_) => return Ok(None),
                };
                let (start, span) = run_of(trim);
                PCurve::Ellipse2 {
                    centre: Point2::new(centre.x / factor, centre.y / factor),
                    x_axis,
                    major: major / factor,
                    minor: minor / factor,
                    start,
                    span,
                }
            }
            Some(CurveEntity::Nurbs {
                degree,
                control,
                weights,
                multiplicities,
                knots,
            }) => {
                // A spliced sub-interval of a spline is not a spline this reader can reparameterise,
                // so a trimmed one is answered as absent rather than as a different curve.
                if trim.is_some() {
                    return Ok(None);
                }
                let mut points = Vec::with_capacity(control.len());
                for number in &control {
                    let Some(point) = self.points.get(number) else {
                        return Ok(None);
                    };
                    points.push(parameters_from_file(
                        surface,
                        Point2::new(point.x, point.y),
                        scale,
                    )?);
                }
                // The weights belong to the 2D curve's own complex instance, which the file shares
                // with its `RATIONAL_B_SPLINE_CURVE` — not to the PCURVE that references it.
                let weights = match weights {
                    Some(stated) if stated.len() == points.len() => stated,
                    Some(_) => return Ok(None),
                    None => vec![1.0; points.len()],
                };
                match cadio_model::NurbsCurve2::new(
                    degree,
                    points,
                    weights,
                    expand_knots(&multiplicities, &knots),
                ) {
                    Ok(spline) => PCurve::Nurbs2(spline),
                    Err(_) => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        let candidate = if same_sense {
            candidate
        } else {
            reverse_pcurve(&candidate)
        };
        if cadio_kernel::pcurve::agrees(surface, curve, &candidate, tolerance) {
            Ok(Some(candidate))
        } else {
            Ok(None)
        }
    }

    /// The body the file states, in `unit`.
    fn build(&self, unit: Unit) -> Result<Body, StepError> {
        let body = self.build_shells_unchecked(unit, &self.solids)?;
        cadio_kernel::validate::validate(&body).map_err(|error| {
            StepError::Unsupported(format!(
                "the file rebuilds a body that is not a closed solid: {}",
                error.check()
            ))
        })?;
        Ok(body)
    }

    /// Stage 2 + Stage 3: construct the B-Rep body and collect non-mutating sewing diagnostics.
    fn file_uncertainty(&self, target_unit: Unit) -> f64 {
        let mut best = 0.0_f64;
        for (name, arguments) in self.records.values() {
            if name != "UNCERTAINTY_MEASURE_WITH_UNIT" {
                continue;
            }
            let items = arguments_of(inside(arguments));
            if items.len() < 2 {
                continue;
            }
            let Ok(value) = measure_value_of(items[0]) else {
                continue;
            };
            let Ok(unit_ref) = reference_of(items[1]) else {
                continue;
            };
            let base_mm = self
                .unit_scales
                .get(&unit_ref)
                .copied()
                .unwrap_or_else(|| self.length_unit().unwrap_or(1.0));
            let converted = value * base_mm / millimetres_per(target_unit);
            if converted.is_finite() && converted > 0.0 {
                best = best.max(converted);
            }
        }
        best
    }

    fn build_with_diagnostic(&self, unit: Unit) -> Result<(Body, StepSewingDiagnostic), StepError> {
        if self.solids.is_empty() && !self.surface_models.is_empty() {
            let (mut body, import_warnings) =
                self.build_shells_unchecked_with_warnings(unit, &self.surface_models)?;
            body.kind = BodyKind::Sheet;
            let mut diag = diagnose_body(&body);
            diag.warnings.extend(import_warnings);
            diag.closed = false;
            if let Err(err) = cadio_kernel::validate::validate(&body) {
                diag.warnings
                    .push(format!("sheet validation: {}", err.check()));
            }
            return Ok((body, diag));
        }
        if self.solids.is_empty()
            && self.surface_models.is_empty()
            && !self.non_manifold_rep_items.is_empty()
        {
            let direct_shells: Vec<u64> = self
                .non_manifold_rep_items
                .values()
                .flatten()
                .copied()
                .filter(|item| {
                    self.shells.contains_key(item) || self.oriented_shells.contains_key(item)
                })
                .collect();
            if !direct_shells.is_empty() {
                let (mut body, import_warnings) =
                    self.build_shells_unchecked_with_warnings(unit, &direct_shells)?;
                body.kind = BodyKind::Sheet;
                let mut diag = diagnose_body(&body);
                diag.warnings.extend(import_warnings);
                diag.closed = false;
                if let Err(err) = cadio_kernel::validate::validate(&body) {
                    diag.warnings
                        .push(format!("sheet validation: {}", err.check()));
                }
                return Ok((body, diag));
            }
        }
        if self.solids.is_empty() && !self.wire_items.is_empty() {
            let (body, import_warnings) =
                self.build_wire_unchecked_with_warnings(unit, &self.wire_items)?;
            let mut diag = diagnose_body(&body);
            diag.warnings.extend(import_warnings);
            if let Err(err) = cadio_kernel::validate::validate(&body) {
                diag.warnings
                    .push(format!("wire validation: {}", err.check()));
            }
            return Ok((body, diag));
        }
        if self.solids.is_empty() && !self.tessellated_solid_ids.is_empty() {
            let (mut body, import_warnings) =
                self.build_tessellated_unchecked_with_warnings(unit)?;
            let mut diag = diagnose_body(&body);
            diag.warnings.extend(import_warnings);
            if diag.open_edges > 0 {
                body.kind = BodyKind::Sheet;
                diag.closed = false;
            }
            return Ok((body, diag));
        }
        let (mut body, import_warnings) =
            self.build_shells_unchecked_with_warnings(unit, &self.solids)?;
        let mut diag = diagnose_body(&body);
        diag.warnings.extend(import_warnings);
        if diag.open_edges > 0 {
            body.kind = BodyKind::Sheet;
            if let Err(err) = cadio_kernel::validate::validate(&body) {
                diag.warnings
                    .push(format!("sheet validation: {}", err.check()));
                diag.closed = false;
            }
        } else if let Err(err) = cadio_kernel::validate::validate(&body) {
            diag.warnings
                .push(format!("solid validation: {}", err.check()));
            diag.closed = false;
        }
        Ok((body, diag))
    }

    /// Build a single solid or surface-model body (used for multi-part assemblies), filtering
    /// entity tables to only the entities referenced by `shell_refs`.
    fn build_solid_shells(&self, unit: Unit, shell_refs: &[u64]) -> Result<Body, StepError> {
        let mut full = self.build_shells_unchecked(unit, shell_refs)?;
        prune_unused_entities(&mut full);
        cadio_kernel::validate::validate(&full).map_err(|error| {
            StepError::Unsupported(format!(
                "the file rebuilds a body that is not a closed solid: {}",
                error.check()
            ))
        })?;
        Ok(full)
    }

    fn build_wire_unchecked_with_warnings(
        &self,
        unit: Unit,
        item_refs: &[u64],
    ) -> Result<(Body, Vec<String>), StepError> {
        let scale = millimetres_per(unit) / self.length_unit()?;
        let mut import_warnings = Vec::new();
        let mut builder = Builder::new();
        let mut body = Body {
            kind: BodyKind::Wire,
            id: EntityId::new(0),
            sweep: None,
            shells: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
            surfaces: Vec::new(),
            curves: Vec::new(),
            tolerance: Tolerance::for_scale(1.0),
        };
        body.id = builder.id();

        fn push_wire_vertex(
            builder: &mut Builder,
            vertices: &mut Vec<Vertex>,
            point: Point3,
        ) -> EntityId {
            let id = builder.id();
            vertices.push(Vertex {
                id,
                point,
                tolerance: Tolerance::default(),
            });
            id
        }

        for &item_ref in item_refs {
            if self.points.contains_key(&item_ref) {
                let point = self.point_at(item_ref, scale)?;
                push_wire_vertex(&mut builder, &mut body.vertices, point);
                continue;
            }
            let Some(entity) = self.curve_entity(item_ref).cloned() else {
                return Err(Self::missing(item_ref, "wire curve"));
            };
            let (def, start_pt, end_pt) = match entity {
                CurveEntity::Trimmed {
                    basis,
                    trims,
                    trim_points,
                    sense,
                } => {
                    let mut inner = basis;
                    for _ in 0..8 {
                        if let Some(CurveEntity::Alias { inner: next }) = self.curve_entity(inner) {
                            inner = *next;
                        } else {
                            break;
                        }
                    }
                    let Some(basis_curve) = self.curve_entity(inner).cloned() else {
                        return Err(Self::missing(inner, "trimmed basis curve"));
                    };
                    let p0 = trim_points[0]
                        .map(|r| self.point_at(r, scale))
                        .transpose()?;
                    let p1 = trim_points[1]
                        .map(|r| self.point_at(r, scale))
                        .transpose()?;
                    match basis_curve {
                        CurveEntity::Line { point, vector } => {
                            let origin = self.point_at(point, scale)?;
                            let (dir_ref, mag) = self
                                .vectors
                                .get(&vector)
                                .copied()
                                .ok_or_else(|| Self::missing(vector, "vector"))?;
                            let dir = self.axis_at(dir_ref)?;
                            let step_scale = mag / scale;
                            let from = p0.unwrap_or_else(|| {
                                let t = trims[0].unwrap_or(0.0);
                                origin + dir * (t * step_scale)
                            });
                            let to = p1.unwrap_or_else(|| {
                                let t = trims[1].unwrap_or(1.0);
                                origin + dir * (t * step_scale)
                            });
                            let (from, to) = if sense { (from, to) } else { (to, from) };
                            let line_dir = (to - from).normalized().unwrap_or(dir);
                            (
                                CurveDef::Line {
                                    origin: from,
                                    direction: line_dir,
                                    length: from.distance(to),
                                },
                                from,
                                to,
                            )
                        }
                        CurveEntity::Circle { placement, radius } => {
                            let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                            let radius = radius / scale;
                            let y_axis = normal.cross(x_axis);
                            let angle_scale = self.angle_scale();
                            let from = p0.unwrap_or_else(|| {
                                let t = trims[0].map(|v| v * angle_scale).unwrap_or(0.0);
                                centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                            });
                            let to = p1.unwrap_or_else(|| {
                                let t = trims[1]
                                    .map(|v| v * angle_scale)
                                    .unwrap_or(std::f64::consts::TAU);
                                centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                            });
                            let def =
                                CurveDef::arc_between(centre, normal, radius, from, to, sense);
                            (def, from, to)
                        }
                        CurveEntity::Ellipse {
                            placement,
                            major,
                            minor,
                        } => {
                            let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                            let (major, minor) = (major / scale, minor / scale);
                            let y_axis = normal.cross(x_axis);
                            let angle_scale = self.angle_scale();
                            let angle = |pt: Point3| {
                                let off = pt - centre;
                                (y_axis.dot(off) / minor).atan2(x_axis.dot(off) / major)
                            };
                            let t0 = trims[0]
                                .map(|v| v * angle_scale)
                                .or_else(|| p0.map(angle))
                                .unwrap_or(0.0);
                            let t1 = trims[1]
                                .map(|v| v * angle_scale)
                                .or_else(|| p1.map(angle))
                                .unwrap_or(std::f64::consts::TAU);
                            let mut span = if sense { t1 - t0 } else { t0 - t1 };
                            if span.abs() <= 1e-9 {
                                span = std::f64::consts::TAU;
                            }
                            while span <= 0.0 {
                                span += std::f64::consts::TAU;
                            }
                            let start_angle = if sense { t0 } else { t1 };
                            let def = CurveDef::Ellipse {
                                centre,
                                normal,
                                x_axis,
                                major,
                                minor,
                                start: start_angle,
                                span,
                            };
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::Nurbs {
                            degree,
                            control,
                            weights,
                            multiplicities,
                            knots,
                        } => {
                            let def = self.spline(
                                degree,
                                &control,
                                weights.as_deref(),
                                &multiplicities,
                                &knots,
                                scale,
                            )?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::Parabola {
                            placement,
                            focal_dist,
                        } => {
                            let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                            let y_axis = normal.cross(x_axis);
                            let f = focal_dist / scale;
                            let t0 = if let Some(pt) = p0 {
                                (pt - origin).dot(y_axis) / (2.0 * f)
                            } else if let Some(v) = trims[0] {
                                (v / scale) / (2.0 * f)
                            } else {
                                import_warnings.push(format!(
                                    "wire item #{item_ref}: PARABOLA has no start trim"
                                ));
                                continue;
                            };
                            let t1 = if let Some(pt) = p1 {
                                (pt - origin).dot(y_axis) / (2.0 * f)
                            } else if let Some(v) = trims[1] {
                                (v / scale) / (2.0 * f)
                            } else {
                                import_warnings.push(format!(
                                    "wire item #{item_ref}: PARABOLA has no end trim"
                                ));
                                continue;
                            };
                            let (t0, t1) = if sense { (t0, t1) } else { (t1, t0) };
                            let def = self.parabola_nurbs(
                                inner,
                                placement,
                                focal_dist,
                                None,
                                Some((t0, t1)),
                                scale,
                            )?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::Polyline { points } => {
                            let def = self.polyline_nurbs(inner, &points, scale)?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::CompositeCurve { segments } => {
                            let def = self.composite_curve_nurbs(inner, &segments, scale)?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        _ => {
                            import_warnings.push(format!(
                                "wire item #{item_ref}: unsupported trimmed basis curve"
                            ));
                            continue;
                        }
                    }
                }
                CurveEntity::Line { point, vector } => {
                    let origin = self.point_at(point, scale)?;
                    let (dir_ref, mag) = self
                        .vectors
                        .get(&vector)
                        .copied()
                        .ok_or_else(|| Self::missing(vector, "vector"))?;
                    let direction = self.axis_at(dir_ref)?;
                    let length = mag / scale;
                    let end = origin + direction * length;
                    (
                        CurveDef::Line {
                            origin,
                            direction,
                            length,
                        },
                        origin,
                        end,
                    )
                }
                CurveEntity::Circle { placement, radius } => {
                    let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                    let radius = radius / scale;
                    let pt = centre + x_axis * radius;
                    let def = CurveDef::arc_between(centre, normal, radius, pt, pt, true);
                    (def, pt, pt)
                }
                CurveEntity::Ellipse {
                    placement,
                    major,
                    minor,
                } => {
                    let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                    let (major, minor) = (major / scale, minor / scale);
                    let pt = centre + x_axis * major;
                    let def = CurveDef::Ellipse {
                        centre,
                        normal,
                        x_axis,
                        major,
                        minor,
                        start: 0.0,
                        span: std::f64::consts::TAU,
                    };
                    (def, pt, pt)
                }
                CurveEntity::Nurbs {
                    degree,
                    control,
                    weights,
                    multiplicities,
                    knots,
                } => {
                    let def = self.spline(
                        degree,
                        &control,
                        weights.as_deref(),
                        &multiplicities,
                        &knots,
                        scale,
                    )?;
                    let start = def.point_at(0.0);
                    let end = def.point_at(1.0);
                    (def, start, end)
                }
                CurveEntity::Polyline { points } => {
                    let def = self.polyline_nurbs(item_ref, &points, scale)?;
                    let start = def.point_at(0.0);
                    let end = def.point_at(1.0);
                    (def, start, end)
                }
                CurveEntity::CompositeCurve { segments } => {
                    let def = self.composite_curve_nurbs(item_ref, &segments, scale)?;
                    let start = def.point_at(0.0);
                    let end = def.point_at(1.0);
                    (def, start, end)
                }
                CurveEntity::Parabola { .. } => {
                    import_warnings
                        .push(format!("wire item #{item_ref}: untrimmed PARABOLA skipped"));
                    continue;
                }
                CurveEntity::Alias { inner } => {
                    import_warnings
                        .push(format!("wire item #{item_ref}: alias to #{inner} skipped"));
                    continue;
                }
            };
            let curve_ref = CurveRef(body.curves.len());
            body.curves.push(def);
            let v0 = push_wire_vertex(&mut builder, &mut body.vertices, start_pt);
            let v1 = if start_pt.distance(end_pt) <= 1e-9 {
                v0
            } else {
                push_wire_vertex(&mut builder, &mut body.vertices, end_pt)
            };
            let edge_id = builder.id();
            body.edges.push(Edge {
                id: edge_id,
                curve: curve_ref,
                vertices: [v0, v1],
                tolerance: Tolerance::default(),
            });
        }

        if body.edges.is_empty() && body.vertices.is_empty() {
            return Err(StepError::Unsupported(
                "GEOMETRIC_CURVE_SET contains no supported wire curves or points".to_owned(),
            ));
        }
        body.tolerance = Tolerance::for_scale(2.0 * body.extent());
        Ok((body, import_warnings))
    }

    fn build_shells_unchecked(&self, unit: Unit, shell_refs: &[u64]) -> Result<Body, StepError> {
        self.build_shells_unchecked_with_warnings(unit, shell_refs)
            .map(|(body, _)| body)
    }

    fn build_shells_unchecked_with_warnings(
        &self,
        unit: Unit,
        shell_refs: &[u64],
    ) -> Result<(Body, Vec<String>), StepError> {
        // The file's own unit says what its numbers mean; the document's unit is what the model
        // states. A file with no length unit is refused by `length_unit`.
        let scale = millimetres_per(unit) / self.length_unit()?;
        let bounded_tol = self
            .file_uncertainty(unit)
            .max(0.05 / millimetres_per(unit));
        let mut import_warnings = Vec::new();
        let mut builder = Builder::new();
        let mut body = Body {
            kind: BodyKind::Solid,
            id: EntityId::new(0),
            sweep: None,
            shells: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
            surfaces: Vec::new(),
            curves: Vec::new(),
            tolerance: Tolerance::for_scale(1.0),
        };
        body.id = builder.id();

        let mut vertex_ids = BTreeMap::new();
        let mut vertex_points = BTreeMap::new();
        let mut vertex_indices = BTreeMap::new();
        for (number, point) in &self.vertices {
            let point = self.point_at(*point, scale)?;
            let id = builder.id();
            vertex_indices.insert(id, body.vertices.len());
            body.vertices.push(Vertex {
                id,
                point,
                tolerance: Tolerance::default(),
            });
            vertex_ids.insert(*number, id);
            vertex_points.insert(*number, point);
        }

        let point_of = |number: u64| {
            vertex_points
                .get(&number)
                .copied()
                .ok_or_else(|| Self::missing(number, "vertex"))
        };
        let id_of = |number: u64| {
            vertex_ids
                .get(&number)
                .copied()
                .ok_or_else(|| Self::missing(number, "vertex"))
        };

        let mut resolved: BTreeMap<u64, CurveEntity> = BTreeMap::new();
        // The curve a wrapper ultimately states, so the wrapper and the curve inside it are **one**
        // body curve: a file that names the same geometry twice states one edge curve, not two.
        let mut roots: BTreeMap<u64, u64> = BTreeMap::new();
        for (number, curve) in &self.curves {
            let mut current = curve.clone();
            let mut root = *number;
            let mut seen = BTreeSet::new();
            while let CurveEntity::Alias { inner } = current {
                if !seen.insert(inner) || seen.len() > 8 {
                    return Err(StepError::Unsupported(format!(
                        "CURVE #{number} is stated as a wrapper of #{inner}, and the chain of \
                         wrappers comes back to itself"
                    )));
                }
                root = inner;
                current = self
                    .curves
                    .iter()
                    .find(|(n, _)| *n == inner)
                    .map(|(_, c)| c.clone())
                    .ok_or_else(|| {
                        StepError::Unsupported(format!(
                            "CURVE #{number} wraps #{inner}, and the file has no such curve"
                        ))
                    })?;
            }
            resolved.insert(*number, current);
            roots.insert(*number, root);
        }

        // The 2D curves a pcurve's representation states are curves too, but they are not body
        // geometry: they are read by `pcurve_of` against the face's surface.
        let mut pcurve_curves: BTreeSet<u64> = BTreeSet::new();
        for [_, definition] in self.pcurves.values() {
            for item in self.definitions.get(definition).into_iter().flatten() {
                let mut current = *item;
                for _ in 0..8 {
                    if !pcurve_curves.insert(current) {
                        break;
                    }
                    match self.curve_entity(current) {
                        Some(CurveEntity::Trimmed { basis, .. }) => current = *basis,
                        _ => break,
                    }
                }
            }
        }

        let widen_tol = |tol: Tolerance, needed: f64| -> Tolerance {
            if needed <= tol.linear {
                return tol;
            }
            Tolerance::stated(needed, tol.angular, tol.resolution.max(needed)).unwrap_or(tol)
        };

        // Build each edge's curve oriented along `edge.vertices[0] -> edge.vertices[1]`
        // (`from -> to`). When `EDGE_CURVE.same_sense` is `.F.`, the STEP curve runs `to -> from`,
        // so we reverse analytic normals or NURBS parameterization so Cadio's invariant
        // (`curve(0) == vertices[0]`, `curve(1) == vertices[1]`) holds uniformly.
        let mut surface_ids = BTreeMap::new();
        for (number, surface) in &self.surfaces {
            let definition = resolve_surface(self, *number, surface, scale)?;
            surface_ids.insert(*number, SurfaceRef(body.surfaces.len()));
            body.surfaces.push(definition);
        }

        type EdgeCurveKey = (u64, bool, Option<(EntityId, EntityId)>);
        let mut widened_curve_tols: BTreeMap<usize, f64> = BTreeMap::new();
        let mut built_edge_curves: BTreeMap<EdgeCurveKey, CurveRef> = BTreeMap::new();
        let mut edge_curve_numbers: BTreeMap<u64, u64> = BTreeMap::new();
        let mut edge_same_sense: BTreeMap<u64, bool> = BTreeMap::new();
        let mut edge_ids = BTreeMap::new();

        for edge in &self.edges {
            let [one, two] = edge.vertices;
            let from = point_of(one)?;
            let to = point_of(two)?;
            let v_from = id_of(one)?;
            let v_to = id_of(two)?;
            edge_curve_numbers.insert(edge.number, edge.curve);
            edge_same_sense.insert(edge.number, edge.same_sense);

            let root = roots.get(&edge.curve).copied().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "EDGE_CURVE #{} is not on a curve this subset reads",
                    edge.number
                ))
            })?;
            if pcurve_curves.contains(&root) {
                return Err(StepError::Unsupported(format!(
                    "EDGE_CURVE #{} references a 2D pcurve #{root} directly",
                    edge.number
                )));
            }
            let curve_entity = resolved.get(&root).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "EDGE_CURVE #{} is not on a curve this subset reads",
                    edge.number
                ))
            })?;
            let is_intrinsic_param = matches!(
                curve_entity,
                CurveEntity::Nurbs { .. }
                    | CurveEntity::Polyline { .. }
                    | CurveEntity::CompositeCurve { .. }
            );
            let cache_key = (
                root,
                edge.same_sense,
                (!is_intrinsic_param).then_some((v_from, v_to)),
            );
            let curve = if let Some(&existing) = built_edge_curves.get(&cache_key) {
                existing
            } else {
                let mut curve_edge_tol: Option<f64> = None;
                let definition = match curve_entity.clone() {
                    CurveEntity::Alias { inner } => {
                        return Err(StepError::Unsupported(format!(
                            "CURVE #{root} is still a wrapper of #{inner} after resolution"
                        )));
                    }
                    CurveEntity::Trimmed { .. } => {
                        return Err(StepError::Unsupported(format!(
                            "CURVE #{root} is a trimmed curve, and an edge's own vertices are its trim"
                        )));
                    }
                    CurveEntity::Parabola {
                        placement,
                        focal_dist,
                    } => self.parabola_nurbs(
                        root,
                        placement,
                        focal_dist,
                        Some((from, to)),
                        None,
                        scale,
                    )?,
                    CurveEntity::Polyline { points } => {
                        let def = self.polyline_nurbs(root, &points, scale)?;
                        if edge.same_sense {
                            def
                        } else {
                            reverse_curve_def(&def, bounded_tol)?
                        }
                    }
                    CurveEntity::CompositeCurve { segments } => {
                        let def = self.composite_curve_nurbs(root, &segments, scale)?;
                        if edge.same_sense {
                            def
                        } else {
                            reverse_curve_def(&def, bounded_tol)?
                        }
                    }
                    CurveEntity::Nurbs {
                        degree,
                        control,
                        weights,
                        multiplicities,
                        knots,
                    } => {
                        let def = self.spline(
                            degree,
                            &control,
                            weights.as_deref(),
                            &multiplicities,
                            &knots,
                            scale,
                        )?;
                        if edge.same_sense {
                            def
                        } else {
                            reverse_curve_def(&def, bounded_tol)?
                        }
                    }
                    CurveEntity::Line { point, vector } => {
                        if let Some(direction) = (to - from).normalized() {
                            CurveDef::Line {
                                origin: from,
                                direction,
                                length: from.distance(to),
                            }
                        } else {
                            let origin = self.point_at(point, scale)?;
                            let (direction, magnitude) = self
                                .vectors
                                .get(&vector)
                                .copied()
                                .ok_or_else(|| Self::missing(vector, "vector"))?;
                            let dir = self.axis_at(direction)?;
                            let len = magnitude / scale;
                            if edge.same_sense {
                                CurveDef::Line {
                                    origin,
                                    direction: dir,
                                    length: len,
                                }
                            } else {
                                CurveDef::Line {
                                    origin: origin + dir * len,
                                    direction: dir * -1.0,
                                    length: len,
                                }
                            }
                        }
                    }
                    CurveEntity::Ellipse {
                        placement,
                        major,
                        minor,
                    } => {
                        let (centre, raw_normal, x_axis) = self.frame_at(placement, scale)?;
                        let normal = if edge.same_sense {
                            raw_normal
                        } else {
                            raw_normal * -1.0
                        };
                        let (major, minor) = (major / scale, minor / scale);
                        let y_axis = normal.cross(x_axis);
                        let angle = |point: Point3| {
                            let offset = point - centre;
                            (y_axis.dot(offset) / minor).atan2(x_axis.dot(offset) / major)
                        };
                        let strict_limit = major.abs().max(1.0) * 1e-9;
                        let mut max_residual = 0.0_f64;
                        for (idx, end) in [from, to].into_iter().enumerate() {
                            let theta = angle(end);
                            let on_ellipse = centre
                                + x_axis * (major * theta.cos())
                                + y_axis * (minor * theta.sin());
                            let residual = end.distance(on_ellipse);
                            if residual > strict_limit {
                                if residual > bounded_tol {
                                    return Err(StepError::Unsupported(format!(
                                        "ELLIPSE #{root}: vertex off curve (an edge ends {residual} \
                                         off the ellipse, major={major}, minor={minor})"
                                    )));
                                }
                                let needed = residual * 1.1;
                                let vid = if idx == 0 { v_from } else { v_to };
                                if let Some(&v_idx) = vertex_indices.get(&vid) {
                                    body.vertices[v_idx].tolerance =
                                        widen_tol(body.vertices[v_idx].tolerance, needed);
                                }
                                max_residual = max_residual.max(residual);
                            }
                        }
                        if max_residual > 1e-6 {
                            import_warnings.push(format!(
                                "ELLIPSE #{root}: endpoint residual {max_residual:.3e} widened \
                                 tolerance"
                            ));
                            curve_edge_tol = Some(max_residual * 1.1);
                        }
                        let start = angle(from);
                        let mut span = angle(to) - start;
                        if from.distance(to) <= minor.abs().max(1.0) * 1e-9 {
                            span = std::f64::consts::TAU;
                        }
                        while span <= 0.0 {
                            span += std::f64::consts::TAU;
                        }
                        CurveDef::Ellipse {
                            centre,
                            normal,
                            x_axis,
                            major,
                            minor,
                            start,
                            span,
                        }
                    }
                    CurveEntity::Circle { placement, radius } => {
                        let (centre, raw_normal) = self.placement_at(placement, scale)?;
                        let normal = if edge.same_sense {
                            raw_normal
                        } else {
                            raw_normal * -1.0
                        };
                        let radius = radius / scale;
                        let strict_limit = radius.abs().max(1.0) * 1e-9;
                        let mut max_residual = 0.0_f64;
                        for (idx, end) in [from, to].into_iter().enumerate() {
                            let residual = (end.distance(centre) - radius).abs();
                            if residual > strict_limit {
                                if residual > bounded_tol {
                                    return Err(StepError::Unsupported(format!(
                                        "CIRCLE #{root}: an edge ends {distance} from its centre, \
                                         which is not its radius {radius}",
                                        distance = end.distance(centre)
                                    )));
                                }
                                let needed = residual * 1.1;
                                let vid = if idx == 0 { v_from } else { v_to };
                                if let Some(&v_idx) = vertex_indices.get(&vid) {
                                    body.vertices[v_idx].tolerance =
                                        widen_tol(body.vertices[v_idx].tolerance, needed);
                                }
                                max_residual = max_residual.max(residual);
                            }
                        }
                        if max_residual > 1e-6 {
                            import_warnings.push(format!(
                                "CIRCLE #{root}: endpoint residual {max_residual:.3e} widened \
                                 tolerance"
                            ));
                            curve_edge_tol = Some(max_residual * 1.1);
                        }
                        CurveDef::arc_between(centre, normal, radius, from, to, true)
                    }
                };
                let reference = CurveRef(body.curves.len());
                body.curves.push(definition);
                if let Some(tol) = curve_edge_tol {
                    widened_curve_tols.insert(reference.0, tol);
                }
                built_edge_curves.insert(cache_key, reference);
                reference
            };

            let id = builder.id();
            let mut edge_tol = Tolerance::default();
            if let Some(&needed) = widened_curve_tols.get(&curve.0) {
                edge_tol = widen_tol(edge_tol, needed);
                for vid in [v_from, v_to] {
                    if let Some(&v_idx) = vertex_indices.get(&vid) {
                        body.vertices[v_idx].tolerance =
                            widen_tol(body.vertices[v_idx].tolerance, needed);
                    }
                }
            }
            body.edges.push(Edge {
                id,
                curve,
                vertices: [v_from, v_to],
                tolerance: edge_tol,
            });
            edge_ids.insert(edge.number, id);
        }

        for shell_ref in shell_refs {
            let (actual_shell_ref, flip_shell) = match self.oriented_shells.get(shell_ref) {
                Some(&(target, orientation)) => (target, !orientation),
                None => (*shell_ref, false),
            };
            let face_refs = self
                .shells
                .get(&actual_shell_ref)
                .ok_or_else(|| Self::missing(actual_shell_ref, "shell"))?;
            let mut faces = Vec::with_capacity(face_refs.len());
            let mut cone_apex_splits: Vec<(usize, EntityId)> = Vec::new();
            for face_ref in face_refs {
                let face = self
                    .faces
                    .get(face_ref)
                    .ok_or_else(|| Self::missing(*face_ref, "face"))?;
                if face.bounds.is_empty() {
                    return Err(StepError::Unsupported(format!(
                        "ADVANCED_FACE #{face_ref} has no bound, so it has no boundary"
                    )));
                }
                let mut loops = Vec::with_capacity(face.bounds.len());
                let mut outer_flags: Vec<bool> = Vec::with_capacity(face.bounds.len());
                let mut saw_vertex_loop = false;
                let mut vertex_loop_refs: Vec<u64> = Vec::new();
                for bound_ref in &face.bounds {
                    let bound = self
                        .bounds
                        .get(bound_ref)
                        .ok_or_else(|| Self::missing(*bound_ref, "bound"))?;
                    if let Some(&vertex_ref) = self.vertex_loops.get(&bound.loop_of_coedges) {
                        if !vertex_ids.contains_key(&vertex_ref) {
                            return Err(Self::missing(vertex_ref, "VERTEX_POINT"));
                        }
                        saw_vertex_loop = true;
                        vertex_loop_refs.push(vertex_ref);
                        continue;
                    }
                    let oriented_refs = self
                        .loops
                        .get(&bound.loop_of_coedges)
                        .ok_or_else(|| Self::missing(bound.loop_of_coedges, "loop"))?;
                    let mut coedges = Vec::with_capacity(oriented_refs.len());
                    let mut seam_choices: Vec<Vec<PCurve>> =
                        Vec::with_capacity(oriented_refs.len());
                    for oriented_ref in oriented_refs {
                        let (edge_ref, orientation) = self
                            .oriented
                            .get(oriented_ref)
                            .copied()
                            .ok_or_else(|| Self::missing(*oriented_ref, "ORIENTED_EDGE"))?;
                        let edge = edge_ids
                            .get(&edge_ref)
                            .copied()
                            .ok_or_else(|| Self::missing(edge_ref, "edge"))?;
                        // The pcurve(s) a wrapper lists for this face's surface, read against the
                        // edge's own curve: a `SURFACE_CURVE` yields one match, while a `SEAM_CURVE`
                        // yields two seam branches disambiguated by 2D loop continuity below.
                        let mut matches = Vec::new();
                        if let Some(curve_number) = edge_curve_numbers.get(&edge_ref)
                            && let Some(listed) = self.wrappers.get(curve_number)
                        {
                            let found = body.edge(edge);
                            let edge_curve =
                                found.and_then(|found| body.curve(found.curve)).cloned();
                            // The same bound `validate` will judge this rim against.
                            let tolerance = found
                                .map(|found| found.tolerance.linear)
                                .unwrap_or_else(|| Tolerance::default().linear);
                            let surface_definition = surface_ids
                                .get(&face.surface)
                                .and_then(|reference| body.surface(*reference))
                                .cloned();
                            if let (Some(edge_curve), Some(surface_definition)) =
                                (edge_curve, surface_definition)
                            {
                                let same_sense =
                                    edge_same_sense.get(&edge_ref).copied().unwrap_or(true);
                                for number in listed {
                                    if let Some(found) = self.pcurve_of(
                                        *number,
                                        (face.surface, &surface_definition),
                                        &edge_curve,
                                        same_sense,
                                        scale,
                                        tolerance,
                                    )? {
                                        matches.push(found);
                                    }
                                }
                            }
                        }
                        let pcurve = if matches.len() == 1 {
                            Some(matches[0].clone())
                        } else {
                            None
                        };
                        seam_choices.push(matches);
                        coedges.push(Coedge {
                            pcurve,
                            edge,
                            sense: if orientation {
                                Sense::Forward
                            } else {
                                Sense::Reversed
                            },
                        });
                    }
                    if !bound.oriented {
                        coedges.reverse();
                        seam_choices.reverse();
                        for coedge in &mut coedges {
                            coedge.sense = coedge.sense.flipped();
                        }
                    }
                    let count = coedges.len();
                    let was_seam: Vec<bool> = seam_choices.iter().map(|c| c.len() >= 2).collect();
                    for idx in 0..count {
                        if coedges[idx].pcurve.is_some() || !was_seam[idx] {
                            continue;
                        }
                        let oriented_ends = |p: &PCurve, sense: Sense| match sense {
                            Sense::Forward => (p.point_at(0.0), p.point_at(1.0)),
                            Sense::Reversed => (p.point_at(1.0), p.point_at(0.0)),
                        };
                        let prev = (idx + count - 1) % count;
                        let next = (idx + 1) % count;
                        let prev_end = (!was_seam[prev])
                            .then(|| {
                                coedges[prev]
                                    .pcurve
                                    .as_ref()
                                    .map(|p| oriented_ends(p, coedges[prev].sense).1)
                            })
                            .flatten();
                        let next_start = (!was_seam[next])
                            .then(|| {
                                coedges[next]
                                    .pcurve
                                    .as_ref()
                                    .map(|p| oriented_ends(p, coedges[next].sense).0)
                            })
                            .flatten();
                        let sense = coedges[idx].sense;
                        if prev_end.is_none()
                            && next_start.is_none()
                            && seam_choices[idx].len() >= 2
                        {
                            // Pure-seam loop (e.g. closed torus): pair distinct seam branches across
                            // opposite-sense coedges of the same edge rather than collapsing both onto
                            // the same boundary.
                            let edge_id = coedges[idx].edge;
                            let already_used = coedges[..idx]
                                .iter()
                                .filter(|c| c.edge == edge_id)
                                .filter_map(|c| c.pcurve.as_ref())
                                .collect::<Vec<_>>();
                            if let Some(unused) = seam_choices[idx]
                                .iter()
                                .find(|cand| !already_used.contains(cand))
                            {
                                coedges[idx].pcurve = Some(unused.clone());
                                continue;
                            }
                        }
                        if let Some(best) = seam_choices[idx].iter().min_by(|a, b| {
                            let score = |cand: &PCurve| {
                                let (st, en) = oriented_ends(cand, sense);
                                prev_end.map_or(0.0, |pe| st.distance(pe))
                                    + next_start.map_or(0.0, |ns| en.distance(ns))
                            };
                            score(a)
                                .partial_cmp(&score(b))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        }) {
                            coedges[idx].pcurve = Some(best.clone());
                        }
                    }
                    outer_flags.push(bound.outer);
                    loops.push(Loop {
                        internal: false,
                        split: None,
                        coedges,
                    });
                }
                let surface = surface_ids
                    .get(&face.surface)
                    .copied()
                    .ok_or_else(|| Self::missing(face.surface, "surface"))?;
                let plane_normal = match body.surfaces.get(surface.0) {
                    Some(&SurfaceDef::Plane { normal, .. }) => Some(normal),
                    _ => None,
                };
                let planar = plane_normal.is_some();
                if outer_flags.iter().filter(|outer| **outer).count() == 1
                    && outer_flags.len() > 1
                    && (planar || outer_flags.len() > 2)
                {
                    let at = outer_flags.iter().position(|outer| *outer).unwrap_or(0);
                    if at != 0 {
                        loops.rotate_left(at);
                    }
                    for loop_ in loops.iter_mut().skip(1) {
                        loop_.internal = true;
                    }
                } else if planar
                    && loops.len() > 1
                    && outer_flags.iter().all(|outer| !*outer)
                    && let Some(normal) = plane_normal
                {
                    let (u_axis, v_axis) = CurveDef::basis(normal);
                    let mut areas: Vec<f64> = loops
                        .iter()
                        .map(|l| loop_projected_area(&body, l, u_axis, v_axis))
                        .collect();
                    let mut max_idx = 0usize;
                    let mut max_area = areas.first().copied().unwrap_or(0.0);
                    for (idx, &area) in areas.iter().enumerate().skip(1) {
                        if area > max_area {
                            max_area = area;
                            max_idx = idx;
                        }
                    }
                    if max_area > 0.0 {
                        if max_idx != 0 {
                            loops.rotate_left(max_idx);
                            areas.rotate_left(max_idx);
                        }
                        loops[0].internal = false;
                        for (loop_, &area) in loops.iter_mut().zip(areas.iter()).skip(1) {
                            if area < max_area * (1.0 - 1e-6) {
                                loop_.internal = true;
                            }
                        }
                    }
                } else if !planar && loops.len() > 1 {
                    classify_non_planar_bounds(&body, surface, &mut loops, &outer_flags);
                }
                if loops.is_empty() && saw_vertex_loop {
                    let mut synthesized = false;
                    let sphere_params = match body.surfaces.get(surface.0) {
                        Some(&SurfaceDef::Sphere { centre, radius }) => Some((centre, radius)),
                        _ => None,
                    };
                    if let Some((centre, radius)) = sphere_params
                        && let Some(&v_ref) = vertex_loop_refs.first()
                        && let Some(&v_id) = vertex_ids.get(&v_ref)
                        && let Some(v_point) = body.vertex(v_id).map(|v| v.point)
                    {
                        let radial = (v_point - centre)
                            .normalized()
                            .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                        let tangent = CurveDef::basis(radial).0;
                        let circle_normal = radial
                            .cross(tangent)
                            .normalized()
                            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
                        let (bx, by) = CurveDef::basis(circle_normal);
                        let start = radial.dot(by).atan2(radial.dot(bx));
                        let span = (1e-5 / radius).clamp(1e-7, 1e-4);
                        let curve_ref = CurveRef(body.curves.len());
                        body.curves.push(CurveDef::Circle {
                            centre,
                            normal: circle_normal,
                            radius,
                            start,
                            span,
                        });
                        let edge_id = builder.id();
                        body.edges.push(Edge {
                            id: edge_id,
                            curve: curve_ref,
                            vertices: [v_id, v_id],
                            tolerance: Tolerance::default(),
                        });
                        loops.push(Loop {
                            internal: false,
                            split: None,
                            coedges: vec![
                                Coedge {
                                    pcurve: None,
                                    edge: edge_id,
                                    sense: Sense::Forward,
                                },
                                Coedge {
                                    pcurve: None,
                                    edge: edge_id,
                                    sense: Sense::Reversed,
                                },
                            ],
                        });
                        synthesized = true;
                    }
                    import_warnings.push(if synthesized {
                        format!(
                            "ADVANCED_FACE #{face_ref}: only degenerate VERTEX_LOOP bounds (synthesized closed-sphere seam)"
                        )
                    } else {
                        format!(
                            "ADVANCED_FACE #{face_ref}: only degenerate VERTEX_LOOP bounds"
                        )
                    });
                }
                let torus_params = match body.surfaces.get(surface.0) {
                    Some(&SurfaceDef::Torus {
                        centre,
                        axis,
                        major_radius,
                        minor_radius,
                    }) => Some((centre, axis, major_radius, minor_radius)),
                    _ => None,
                };
                if let Some((centre, axis, major_radius, minor_radius)) = torus_params {
                    let is_closed_circle = |edge_id: EntityId| -> Option<EntityId> {
                        let edge = body.edge(edge_id)?;
                        if edge.vertices[0] != edge.vertices[1] {
                            return None;
                        }
                        matches!(body.curve(edge.curve)?, CurveDef::Circle { .. })
                            .then_some(edge.vertices[0])
                    };
                    let seam_vertex = if loops.len() == 1 && loops[0].coedges.len() == 2 {
                        let c0 = &loops[0].coedges[0];
                        let c1 = &loops[0].coedges[1];
                        if c0.edge != c1.edge
                            && let (Some(v0), Some(v1)) =
                                (is_closed_circle(c0.edge), is_closed_circle(c1.edge))
                            && v0 == v1
                        {
                            Some(v0)
                        } else {
                            None
                        }
                    } else if loops.len() == 2
                        && loops[0].coedges.len() == 1
                        && loops[1].coedges.len() == 1
                    {
                        let c0 = &loops[0].coedges[0];
                        let c1 = &loops[1].coedges[0];
                        if c0.edge != c1.edge
                            && let (Some(v0), Some(v1)) =
                                (is_closed_circle(c0.edge), is_closed_circle(c1.edge))
                            && v0 == v1
                        {
                            Some(v0)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(v_id) = seam_vertex
                        && let Some(v_point) = body.vertex(v_id).map(|v| v.point)
                        && let Some(axis_unit) = axis.normalized()
                    {
                        // Construct a tiny minor-circle seam edge at `v_point` lying exactly on the
                        // torus: `validate` accepts its paired F/R uses, `heal_body` keeps it above
                        // `min_edge_length`, and `tessellate` falls through to the full closed torus
                        // `parameter_grid`.
                        let from_centre = v_point - centre;
                        let radial_dir = (from_centre - axis_unit * from_centre.dot(axis_unit))
                            .normalized()
                            .unwrap_or_else(|| CurveDef::basis(axis_unit).0);
                        let tube_centre = centre + radial_dir * major_radius;
                        let minor_normal = axis_unit
                            .cross(radial_dir)
                            .normalized()
                            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
                        let minor_vec = (v_point - tube_centre).normalized().unwrap_or(radial_dir);
                        let (bx, by) = CurveDef::basis(minor_normal);
                        let start = minor_vec.dot(by).atan2(minor_vec.dot(bx));
                        let span = (1e-5 / minor_radius).clamp(1e-7, 1e-4);
                        let curve_ref = CurveRef(body.curves.len());
                        body.curves.push(CurveDef::Circle {
                            centre: tube_centre,
                            normal: minor_normal,
                            radius: minor_radius,
                            start,
                            span,
                        });
                        let seam_edge_id = builder.id();
                        body.edges.push(Edge {
                            id: seam_edge_id,
                            curve: curve_ref,
                            vertices: [v_id, v_id],
                            tolerance: Tolerance::default(),
                        });
                        loops = vec![Loop {
                            internal: false,
                            split: None,
                            coedges: vec![
                                Coedge {
                                    pcurve: None,
                                    edge: seam_edge_id,
                                    sense: Sense::Forward,
                                },
                                Coedge {
                                    pcurve: None,
                                    edge: seam_edge_id,
                                    sense: Sense::Reversed,
                                },
                            ],
                        }];
                    }
                }
                let cone_apex = match body.surfaces.get(surface.0) {
                    Some(&SurfaceDef::Cone { apex, .. }) => Some(apex),
                    _ => None,
                };
                let mut pending_cone_apex_vertex: Option<EntityId> = None;
                if let Some(apex) = cone_apex
                    && saw_vertex_loop
                    && loops.len() == 1
                    && loops[0].coedges.len() == 1
                {
                    let has_apex_line = loops[0].coedges.iter().any(|c| {
                        body.edge(c.edge).is_some_and(|e| {
                            matches!(body.curve(e.curve), Some(CurveDef::Line { .. }))
                                && e.vertices.iter().any(|vid| {
                                    body.vertex(*vid)
                                        .is_some_and(|v| v.point.distance(apex) <= 1e-3)
                                })
                        })
                    });
                    if !has_apex_line {
                        pending_cone_apex_vertex = vertex_loop_refs
                            .iter()
                            .filter_map(|v_ref| vertex_ids.get(v_ref).copied())
                            .find(|vid| {
                                body.vertex(*vid)
                                    .is_some_and(|v| v.point.distance(apex) <= 1e-3)
                            });
                    }
                }
                let same_sense = if flip_shell {
                    !face.same_sense
                } else {
                    face.same_sense
                };
                let id = builder.id();
                if let Some(v_apex_id) = pending_cone_apex_vertex {
                    cone_apex_splits.push((faces.len(), v_apex_id));
                }
                faces.push(Face {
                    domain: None,
                    id,
                    surface,
                    sense: if same_sense {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    },
                    loops,
                    tolerance: Tolerance::default(),
                });
            }
            for (cone_face_idx, v_apex_id) in cone_apex_splits {
                let Some(cone_face) = faces.get(cone_face_idx).cloned() else {
                    continue;
                };
                if cone_face.loops.len() != 1 || cone_face.loops[0].coedges.len() != 1 {
                    continue;
                }
                let rim_coedge = &cone_face.loops[0].coedges[0];
                let orig_edge_id = rim_coedge.edge;
                let orig_sense = rim_coedge.sense;
                let Some(orig_edge) = body.edge(orig_edge_id).cloned() else {
                    continue;
                };
                if orig_edge.vertices[0] != orig_edge.vertices[1] {
                    continue;
                }
                let v0_id = orig_edge.vertices[0];
                let Some(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span,
                }) = body.curve(orig_edge.curve).cloned()
                else {
                    continue;
                };
                if (span.abs() - std::f64::consts::TAU).abs() > 1e-6 {
                    continue;
                }
                let (Some(v0_pt), Some(v_apex_pt)) = (
                    body.vertex(v0_id).map(|v| v.point),
                    body.vertex(v_apex_id).map(|v| v.point),
                ) else {
                    continue;
                };
                let full_circle = CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span,
                };
                let v1_pt = full_circle.point_at(0.5);
                let v1_id = builder.id();
                body.vertices.push(Vertex {
                    id: v1_id,
                    point: v1_pt,
                    tolerance: Tolerance::default(),
                });
                let c1_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span: span * 0.5,
                });
                let c2_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start: start + span * 0.5,
                    span: span * 0.5,
                });
                let e1_id = builder.id();
                body.edges.push(Edge {
                    id: e1_id,
                    curve: c1_ref,
                    vertices: [v0_id, v1_id],
                    tolerance: orig_edge.tolerance,
                });
                let e2_id = builder.id();
                body.edges.push(Edge {
                    id: e2_id,
                    curve: c2_ref,
                    vertices: [v1_id, v0_id],
                    tolerance: orig_edge.tolerance,
                });
                let delta0 = v_apex_pt - v0_pt;
                let delta1 = v_apex_pt - v1_pt;
                let (Some(dir0), Some(dir1)) = (delta0.normalized(), delta1.normalized()) else {
                    continue;
                };
                let g0_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Line {
                    origin: v0_pt,
                    direction: dir0,
                    length: delta0.length(),
                });
                let g1_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Line {
                    origin: v1_pt,
                    direction: dir1,
                    length: delta1.length(),
                });
                let e_g0_id = builder.id();
                body.edges.push(Edge {
                    id: e_g0_id,
                    curve: g0_ref,
                    vertices: [v0_id, v_apex_id],
                    tolerance: Tolerance::default(),
                });
                let e_g1_id = builder.id();
                body.edges.push(Edge {
                    id: e_g1_id,
                    curve: g1_ref,
                    vertices: [v1_id, v_apex_id],
                    tolerance: Tolerance::default(),
                });
                // Replace `orig_edge_id` on all sibling faces with `[e1, e2]`.
                for (idx, other_face) in faces.iter_mut().enumerate() {
                    if idx == cone_face_idx {
                        continue;
                    }
                    for loop_ in &mut other_face.loops {
                        let mut updated = Vec::with_capacity(loop_.coedges.len() + 1);
                        for c in &loop_.coedges {
                            if c.edge == orig_edge_id {
                                match c.sense {
                                    Sense::Forward => {
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e1_id,
                                            sense: Sense::Forward,
                                        });
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e2_id,
                                            sense: Sense::Forward,
                                        });
                                    }
                                    Sense::Reversed => {
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e2_id,
                                            sense: Sense::Reversed,
                                        });
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e1_id,
                                            sense: Sense::Reversed,
                                        });
                                    }
                                }
                            } else {
                                updated.push(c.clone());
                            }
                        }
                        loop_.coedges = updated;
                    }
                }
                let (loop1, loop2) = match orig_sense {
                    Sense::Forward => (
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e1_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Reversed,
                            },
                        ],
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e2_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Reversed,
                            },
                        ],
                    ),
                    Sense::Reversed => (
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e1_id,
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Reversed,
                            },
                        ],
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e2_id,
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Reversed,
                            },
                        ],
                    ),
                };
                faces[cone_face_idx].loops = vec![Loop {
                    internal: false,
                    split: None,
                    coedges: loop1,
                }];
                faces.push(Face {
                    domain: None,
                    id: builder.id(),
                    surface: cone_face.surface,
                    sense: cone_face.sense,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: loop2,
                    }],
                    tolerance: cone_face.tolerance,
                });
                body.edges.retain(|e| e.id != orig_edge_id);
            }
            body.shells.push(Shell { faces });
        }
        if body.shells.is_empty() {
            return Err(StepError::Unsupported(
                "the file holds no MANIFOLD_SOLID_BREP, so it states no solid".to_owned(),
            ));
        }
        widen_import_tolerances(&mut body, bounded_tol, &mut import_warnings);
        body.tolerance = self
            .stated_tolerance
            .map(|tol| {
                let doc_unit = self.unit.unwrap_or(Unit::Millimetre);
                if doc_unit == unit {
                    tol
                } else {
                    let ratio = millimetres_per(doc_unit) / millimetres_per(unit);
                    Tolerance::stated(tol.linear * ratio, tol.angular, tol.resolution * ratio)
                        .unwrap_or(tol)
                }
            })
            .unwrap_or_else(|| Tolerance::for_scale(2.0 * body.extent()));
        Ok((body, import_warnings))
    }

    fn build_tessellated_unchecked_with_warnings(
        &self,
        unit: Unit,
    ) -> Result<(Body, Vec<String>), StepError> {
        let scale = millimetres_per(unit) / self.length_unit()?;
        let mut import_warnings = Vec::new();
        let mut builder = Builder::new();
        let mut body = Body {
            kind: BodyKind::Solid,
            id: EntityId::new(0),
            sweep: None,
            shells: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
            surfaces: Vec::new(),
            curves: Vec::new(),
            tolerance: Tolerance::for_scale(1.0),
        };
        body.id = builder.id();

        let mut vertex_ids: BTreeMap<(u64, usize), EntityId> = BTreeMap::new();
        let mut edge_ids: BTreeMap<(EntityId, EntityId), EntityId> = BTreeMap::new();
        let mut faces = Vec::new();
        let mut skipped_degenerate = 0usize;

        for &solid_ref in &self.tessellated_solid_ids {
            let Some(face_refs) = self.tessellated_solids.get(&solid_ref) else {
                continue;
            };
            for &face_ref in face_refs {
                let Some(tface) = self.tessellated_faces.get(&face_ref) else {
                    return Err(Self::missing(face_ref, "tessellated face"));
                };
                let Some(coords) = self.coordinates_lists.get(&tface.coords_ref) else {
                    return Err(Self::missing(tface.coords_ref, "COORDINATES_LIST"));
                };
                let resolve_idx = |local_1based: usize| -> Option<usize> {
                    if local_1based == 0 {
                        return None;
                    }
                    if tface.pnindex.is_empty() {
                        Some(local_1based - 1)
                    } else {
                        tface
                            .pnindex
                            .get(local_1based - 1)
                            .and_then(|&global_1based| global_1based.checked_sub(1))
                    }
                };
                for &[i0, i1, i2] in &tface.triangles {
                    let (Some(g0), Some(g1), Some(g2)) =
                        (resolve_idx(i0), resolve_idx(i1), resolve_idx(i2))
                    else {
                        skipped_degenerate += 1;
                        continue;
                    };
                    if g0 == g1 || g1 == g2 || g0 == g2 {
                        skipped_degenerate += 1;
                        continue;
                    }
                    let (Some(&raw0), Some(&raw1), Some(&raw2)) =
                        (coords.get(g0), coords.get(g1), coords.get(g2))
                    else {
                        skipped_degenerate += 1;
                        continue;
                    };
                    let p0 = Point3::new(raw0.x / scale, raw0.y / scale, raw0.z / scale);
                    let p1 = Point3::new(raw1.x / scale, raw1.y / scale, raw1.z / scale);
                    let p2 = Point3::new(raw2.x / scale, raw2.y / scale, raw2.z / scale);
                    let Some(normal) = (p1 - p0).cross(p2 - p0).normalized() else {
                        skipped_degenerate += 1;
                        continue;
                    };
                    let get_vertex = |g: usize,
                                      pt: Point3,
                                      builder: &mut Builder,
                                      vertices: &mut Vec<Vertex>,
                                      vertex_ids: &mut BTreeMap<(u64, usize), EntityId>|
                     -> EntityId {
                        if let Some(&id) = vertex_ids.get(&(tface.coords_ref, g)) {
                            return id;
                        }
                        let id = builder.id();
                        vertices.push(Vertex {
                            id,
                            point: pt,
                            tolerance: Tolerance::default(),
                        });
                        vertex_ids.insert((tface.coords_ref, g), id);
                        id
                    };
                    let v0 = get_vertex(g0, p0, &mut builder, &mut body.vertices, &mut vertex_ids);
                    let v1 = get_vertex(g1, p1, &mut builder, &mut body.vertices, &mut vertex_ids);
                    let v2 = get_vertex(g2, p2, &mut builder, &mut body.vertices, &mut vertex_ids);
                    let mut coedges = Vec::with_capacity(3);
                    let pairs = [(v0, p0, v1, p1), (v1, p1, v2, p2), (v2, p2, v0, p0)];
                    let mut degenerate_edge = false;
                    for (va, pa, vb, pb) in pairs {
                        let (lo_v, lo_p, hi_v, hi_p, sense) = if va <= vb {
                            (va, pa, vb, pb, Sense::Forward)
                        } else {
                            (vb, pb, va, pa, Sense::Reversed)
                        };
                        let eid = if let Some(&existing) = edge_ids.get(&(lo_v, hi_v)) {
                            existing
                        } else {
                            let Some(dir) = (hi_p - lo_p).normalized() else {
                                degenerate_edge = true;
                                break;
                            };
                            let curve_ref = CurveRef(body.curves.len());
                            body.curves.push(CurveDef::Line {
                                origin: lo_p,
                                direction: dir,
                                length: lo_p.distance(hi_p),
                            });
                            let eid = builder.id();
                            body.edges.push(Edge {
                                id: eid,
                                curve: curve_ref,
                                vertices: [lo_v, hi_v],
                                tolerance: Tolerance::default(),
                            });
                            edge_ids.insert((lo_v, hi_v), eid);
                            eid
                        };
                        coedges.push(Coedge {
                            pcurve: None,
                            edge: eid,
                            sense,
                        });
                    }
                    if degenerate_edge {
                        skipped_degenerate += 1;
                        continue;
                    }
                    let surf_ref = SurfaceRef(body.surfaces.len());
                    body.surfaces.push(SurfaceDef::Plane { origin: p0, normal });
                    faces.push(Face {
                        domain: None,
                        id: builder.id(),
                        surface: surf_ref,
                        sense: Sense::Forward,
                        loops: vec![Loop {
                            internal: false,
                            split: None,
                            coedges,
                        }],
                        tolerance: Tolerance::default(),
                    });
                }
            }
        }
        if faces.is_empty() {
            return Err(StepError::Unsupported(
                "TESSELLATED_SOLID contains no valid triangles".to_owned(),
            ));
        }
        if skipped_degenerate > 0 {
            import_warnings.push(format!(
                "AP242 tessellation: skipped {skipped_degenerate} degenerate triangles"
            ));
        }
        body.shells.push(Shell { faces });
        body.tolerance = Tolerance::for_scale(2.0 * body.extent());
        cadio_kernel::pcurve::fill_pcurves(&mut body);
        Ok((body, import_warnings))
    }

    fn primary_part_name(&self) -> Option<String> {
        for (name, arguments) in self.records.values() {
            if name == "PRODUCT"
                && let Ok(items) = named(arguments, 1)
            {
                let label = unquoted(items[0]);
                if !label.is_empty() {
                    return Some(label);
                }
            }
        }
        None
    }

    fn resolve_surface_style_usage_color(&self, usage_ref: u64) -> Option<[f64; 3]> {
        let side_ref = self.surface_style_usages.get(&usage_ref)?;
        let fill_refs = self.surface_side_styles.get(side_ref)?;
        for fill_ref in fill_refs {
            if let Some(&style_ref) = self.surface_style_fill_areas.get(fill_ref)
                && let Some(color_refs) = self.fill_area_styles.get(&style_ref)
            {
                for color_ref in color_refs {
                    if let Some(&rgb_ref) = self.fill_area_style_colours.get(color_ref)
                        && let Some(&rgb) = self.colors.get(&rgb_ref)
                    {
                        return Some(rgb);
                    }
                }
            }
        }
        None
    }

    fn resolve_style_color(&self, style_assignment: u64) -> Option<[f64; 3]> {
        if let Some(usages) = self.presentation_style_assignments.get(&style_assignment) {
            for &usage_ref in usages {
                if let Some(rgb) = self.resolve_surface_style_usage_color(usage_ref) {
                    return Some(rgb);
                }
            }
        }
        self.resolve_surface_style_usage_color(style_assignment)
    }

    fn primary_color_rgb(&self) -> Option<[f64; 3]> {
        for (styles, _) in &self.styled_items {
            for &style_id in styles {
                if let Some(rgb) = self.resolve_style_color(style_id) {
                    return Some(rgb);
                }
            }
        }
        self.colors.values().next().copied()
    }
}

/// Projected unsigned polygon area of one loop on orthonormal plane axes `(u_axis, v_axis)`.
fn loop_projected_area(body: &Body, loop_: &Loop, u_axis: Vector3, v_axis: Vector3) -> f64 {
    let mut pts2: Vec<(f64, f64)> = Vec::new();
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        if let Some(curve) = body.curve(edge.curve) {
            let params: [f64; 4] = match coedge.sense {
                Sense::Forward => [0.0, 0.25, 0.5, 0.75],
                Sense::Reversed => [1.0, 0.75, 0.5, 0.25],
            };
            for t in params {
                let p = Vector3::from(curve.point_at(t));
                pts2.push((p.dot(u_axis), p.dot(v_axis)));
            }
        } else {
            let v_id = match coedge.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            };
            if let Some(v) = body.vertex(v_id) {
                let p = Vector3::from(v.point);
                pts2.push((p.dot(u_axis), p.dot(v_axis)));
            }
        }
    }
    if pts2.len() < 3 {
        return 0.0;
    }
    let mut doubled = 0.0;
    for i in 0..pts2.len() {
        let j = (i + 1) % pts2.len();
        doubled += pts2[i].0 * pts2[j].1 - pts2[j].0 * pts2[i].1;
    }
    0.5 * doubled.abs()
}

/// Classify outer vs internal hole loops on a multi-loop non-planar face when bounds do not
/// declare `FACE_OUTER_BOUND` (or when a 2-loop non-planar face must distinguish a periodic
/// band from an outer patch with an inner hole).
fn classify_non_planar_bounds(
    body: &Body,
    surface_ref: SurfaceRef,
    loops: &mut [Loop],
    outer_flags: &[bool],
) {
    use cadio_kernel::surface_eval::SurfaceEval;

    let all_unbound = outer_flags.iter().all(|outer| !*outer);
    let one_outer = outer_flags.iter().filter(|outer| **outer).count() == 1 && loops.len() == 2;
    if !all_unbound && !one_outer {
        return;
    }
    let Some(surface) = body.surfaces.get(surface_ref.0) else {
        return;
    };
    let (period_u, period_v) = SurfaceEval::period(surface);
    let tol = body.tolerance.linear.max(1e-3);

    let unwrap_step = |raw: f64, prev: f64, period: Option<f64>| -> f64 {
        let Some(p) = period else {
            return raw;
        };
        let mut val = raw;
        while val - prev > 0.5 * p {
            val -= p;
        }
        while prev - val > 0.5 * p {
            val += p;
        }
        val
    };

    let mut wraps: Vec<bool> = Vec::with_capacity(loops.len());
    let mut areas: Vec<f64> = Vec::with_capacity(loops.len());
    for loop_ in loops.iter() {
        let mut pts3: Vec<Point3> = Vec::new();
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            if let Some(curve) = body.curve(edge.curve) {
                for step in 0..8 {
                    let frac = step as f64 / 8.0;
                    let t = match coedge.sense {
                        Sense::Forward => frac,
                        Sense::Reversed => 1.0 - frac,
                    };
                    pts3.push(curve.point_at(t));
                }
            }
        }
        if pts3.len() < 3 {
            return;
        }
        let mut uv_pts: Vec<(f64, f64)> = Vec::with_capacity(pts3.len());
        let mut prev: Option<(f64, f64)> = None;
        for pt in &pts3 {
            let Some((raw_u, raw_v)) = SurfaceEval::invert(surface, *pt, None, tol)
                .or_else(|| SurfaceEval::invert(surface, *pt, None, (tol * 100.0).max(0.1)))
            else {
                return;
            };
            let (u, v) = match prev {
                Some((pu, pv)) => (
                    unwrap_step(raw_u, pu, period_u),
                    unwrap_step(raw_v, pv, period_v),
                ),
                None => (raw_u, raw_v),
            };
            prev = Some((u, v));
            uv_pts.push((u, v));
        }
        let (last_u, last_v) = prev.unwrap_or(uv_pts[0]);
        let close_u = unwrap_step(uv_pts[0].0, last_u, period_u);
        let close_v = unwrap_step(uv_pts[0].1, last_v, period_v);
        let wrapped = period_u.is_some_and(|p| (close_u - uv_pts[0].0).abs() > 0.5 * p)
            || period_v.is_some_and(|p| (close_v - uv_pts[0].1).abs() > 0.5 * p);
        wraps.push(wrapped);

        let mut doubled = 0.0;
        for i in 0..uv_pts.len() {
            let j = (i + 1) % uv_pts.len();
            doubled += uv_pts[i].0 * uv_pts[j].1 - uv_pts[j].0 * uv_pts[i].1;
        }
        areas.push(0.5 * doubled.abs());
    }

    if wraps.iter().all(|w| *w) {
        // Periodic band between full-turn rims (e.g. hollow cylinder or cone): all rims are outer.
        return;
    }

    if wraps.iter().any(|w| *w) {
        if let Some(first_wrap) = wraps.iter().position(|w| *w) {
            if first_wrap != 0 {
                loops.rotate_left(first_wrap);
                wraps.rotate_left(first_wrap);
            }
            for (loop_, &w) in loops.iter_mut().zip(wraps.iter()) {
                loop_.internal = !w;
            }
        }
        return;
    }

    if one_outer {
        if let Some(at) = outer_flags.iter().position(|outer| *outer) {
            if at != 0 {
                loops.rotate_left(at);
            }
            loops[0].internal = false;
            for loop_ in loops.iter_mut().skip(1) {
                loop_.internal = true;
            }
        }
        return;
    }

    let mut max_idx = 0usize;
    let mut max_area = areas.first().copied().unwrap_or(0.0);
    for (idx, &area) in areas.iter().enumerate().skip(1) {
        if area > max_area {
            max_area = area;
            max_idx = idx;
        }
    }
    if max_area > 0.0 {
        if max_idx != 0 {
            loops.rotate_left(max_idx);
            areas.rotate_left(max_idx);
        }
        loops[0].internal = false;
        for (loop_, &area) in loops.iter_mut().zip(areas.iter()).skip(1) {
            if area < max_area * (1.0 - 1e-6) {
                loop_.internal = true;
            }
        }
    }
}

fn diagnose_body(body: &Body) -> StepSewingDiagnostic {
    if body.kind == BodyKind::Wire {
        return StepSewingDiagnostic {
            total_edges: body.edges.len(),
            paired_edges: 0,
            open_edges: 0,
            closed: false,
            warnings: Vec::new(),
        };
    }
    let mut forward: BTreeMap<u64, usize> = BTreeMap::new();
    let mut reversed: BTreeMap<u64, usize> = BTreeMap::new();
    let mut used_edges: BTreeSet<u64> = BTreeSet::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    used_edges.insert(coedge.edge.value());
                    match coedge.sense {
                        Sense::Forward => *forward.entry(coedge.edge.value()).or_default() += 1,
                        Sense::Reversed => *reversed.entry(coedge.edge.value()).or_default() += 1,
                    }
                }
            }
        }
    }
    let total_edges = used_edges.len().max(body.edges.len());
    let mut paired_edges = 0usize;
    let mut open_edges = 0usize;
    let mut warnings = Vec::new();
    for edge in &body.edges {
        let f = forward.get(&edge.id.value()).copied().unwrap_or(0);
        let r = reversed.get(&edge.id.value()).copied().unwrap_or(0);
        let total = f + r;
        if total == 2 && f == 1 && r == 1 {
            paired_edges += 1;
        } else if total == 1 {
            open_edges += 1;
        } else if total == 0 {
            open_edges += 1;
            warnings.push(format!("edge {} is unused by any face loop", edge.id));
        } else {
            warnings.push(format!(
                "edge {} has non-manifold or same-sense uses ({f} forward, {r} reversed)",
                edge.id
            ));
        }
    }
    if open_edges > 0 {
        warnings.push(format!(
            "{open_edges} open boundary edge(s) detected; shell is not closed (requires kernel healing)"
        ));
    }
    StepSewingDiagnostic {
        total_edges,
        paired_edges,
        open_edges,
        closed: open_edges == 0
            && paired_edges == total_edges
            && total_edges > 0
            && warnings.is_empty(),
        warnings,
    }
}

fn prune_unused_entities(body: &mut Body) {
    let mut used_edges = BTreeSet::new();
    let mut used_surfaces = BTreeSet::new();
    for shell in &body.shells {
        for face in &shell.faces {
            used_surfaces.insert(face.surface.0);
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    used_edges.insert(coedge.edge);
                }
            }
        }
    }
    body.edges.retain(|e| used_edges.contains(&e.id));
    let mut used_vertices = BTreeSet::new();
    let mut used_curves = BTreeSet::new();
    for edge in &body.edges {
        used_vertices.insert(edge.vertices[0]);
        used_vertices.insert(edge.vertices[1]);
        used_curves.insert(edge.curve.0);
    }
    body.vertices.retain(|v| used_vertices.contains(&v.id));

    let mut curve_remap = BTreeMap::new();
    let mut new_curves = Vec::new();
    for (idx, curve) in body.curves.drain(..).enumerate() {
        if used_curves.contains(&idx) {
            curve_remap.insert(idx, CurveRef(new_curves.len()));
            new_curves.push(curve);
        }
    }
    body.curves = new_curves;
    for edge in &mut body.edges {
        if let Some(&mapped) = curve_remap.get(&edge.curve.0) {
            edge.curve = mapped;
        }
    }

    let mut surface_remap = BTreeMap::new();
    let mut new_surfaces = Vec::new();
    for (idx, surface) in body.surfaces.drain(..).enumerate() {
        if used_surfaces.contains(&idx) {
            surface_remap.insert(idx, SurfaceRef(new_surfaces.len()));
            new_surfaces.push(surface);
        }
    }
    body.surfaces = new_surfaces;
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            if let Some(&mapped) = surface_remap.get(&face.surface.0) {
                face.surface = mapped;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statement_ends_where_the_syntax_says_and_not_inside_a_string_or_a_comment() {
        let file = "#1=CIRCLE('a;b',#2);\n/* a comment; with a semicolon */\n#3=PLANE('',#4);\n";
        let read = statements(file);
        assert_eq!(read.len(), 2, "{read:?}");
        assert_eq!(read[0].0, 1);
        assert_eq!(read[0].1, "#1=CIRCLE('a;b',#2)");
        assert_eq!(read[1].0, 3, "the comment's newline still counts");
        assert_eq!(read[1].1, "#3=PLANE('',#4)");
    }

    #[test]
    fn a_written_number_is_the_number_it_came_from() {
        for value in [0.1, 1.0 / 3.0, 25.4, -0.0, 1e-7, 2000.0] {
            assert_eq!(number_of(&real(value)).unwrap(), value, "{}", real(value));
            assert!(real(value).contains('.'), "{} reads as a real", real(value));
        }
    }
}

/// One instance of a part in an assembly, as the file places it.
#[derive(Clone, Debug)]
pub struct Instance {
    /// The product's name, as the file spells it.
    pub name: String,
    /// Where it sits, in millimetres: a translation and a turn about z in degrees, which is what a
    /// document occurrence states.
    pub at: [f64; 3],
    pub spin: f64,
    /// The part. One assembly names one solid, and every instance is that part placed.
    pub body: Body,
}

/// What an assembly file states: which parts it holds and where each one sits.
#[derive(Clone, Debug)]
pub struct Assembly {
    pub instances: Vec<Instance>,
    pub unit: Unit,
}

/// One part definition and its placed occurrences for AP214/AP242 styled STEP assembly export.
#[derive(Clone, Debug)]
pub struct StepPartSpec {
    pub name: String,
    pub body: Body,
    pub color_rgb: Option<[f64; 3]>,
    pub placements: Vec<OccurrencePlacement>,
}

/// Multi-part assembly specification for AP214/AP242 STEP export.
#[derive(Clone, Debug)]
pub struct StepExportAssembly {
    pub name: String,
    pub unit: Unit,
    pub parts: Vec<StepPartSpec>,
}

/// A node in a hierarchical AP242 assembly tree.
#[derive(Clone, Debug)]
pub enum StepAssemblyNode {
    /// A leaf part product with its B-rep body and optional CAx-IF color.
    Part {
        name: String,
        body: Box<Body>,
        color_rgb: Option<[f64; 3]>,
    },
    /// A sub-assembly product placing child nodes with rigid placements.
    SubAssembly {
        name: String,
        children: Vec<StepAssemblyChild>,
    },
}

/// A child placement inside a parent assembly or sub-assembly.
#[derive(Clone, Debug)]
pub struct StepAssemblyChild {
    pub node: StepAssemblyNode,
    pub placements: Vec<OccurrencePlacement>,
}

/// Hierarchical AP242 assembly specification supporting arbitrary acyclic nesting.
#[derive(Clone, Debug)]
pub struct StepNestedAssembly {
    pub name: String,
    pub unit: Unit,
    pub children: Vec<StepAssemblyChild>,
}

/// Kind of semantic geometric tolerance (ISO 1101 / STEP AP242).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GeometricToleranceKind {
    Flatness,
    Perpendicularity,
    Position,
    Parallelism,
}

/// Target association for a semantic datum or geometric tolerance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PmiTarget {
    /// Associated with a product/part by name.
    Product(String),
    /// Associated with a specific face index (0-based).
    Face(usize),
    /// Associated with a specific solid index (0-based).
    Solid(usize),
}

/// A semantic datum definition (`DATUM_FEATURE` + `DATUM` + `SHAPE_ASPECT`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepDatum {
    pub label: String,
    pub name: String,
    pub target: PmiTarget,
}

/// A datum reference inside a datum reference frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatumReference {
    pub datum_label: String,
    pub precedence: usize,
}

/// A semantic geometric tolerance annotation (AP242 GD&T).
#[derive(Clone, Debug, PartialEq)]
pub struct StepGeometricTolerance {
    pub kind: GeometricToleranceKind,
    pub name: String,
    /// Nominal tolerance zone value in the document's length unit.
    pub value: f64,
    pub target: PmiTarget,
    pub datum_references: Vec<DatumReference>,
}

/// Collection of semantic PMI annotations for a STEP part or assembly.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepPmiData {
    pub datums: Vec<StepDatum>,
    pub tolerances: Vec<StepGeometricTolerance>,
}

impl StepPmiData {
    pub fn is_empty(&self) -> bool {
        self.datums.is_empty() && self.tolerances.is_empty()
    }
}

/// Write a multi-part styled assembly as AP214/AP242 STEP to `path`.
pub fn write_step_assembly(path: &Path, assembly: &StepExportAssembly) -> Result<(), StepError> {
    let text = step_assembly_text(assembly)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Write a multi-part styled assembly as AP214/AP242 STEP in explicit `file_unit`.
pub fn write_step_assembly_in_unit(
    path: &Path,
    assembly: &StepExportAssembly,
    file_unit: Unit,
) -> Result<(), StepError> {
    let text = step_assembly_text_in_unit(assembly, file_unit)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Write a nested multi-level AP242 assembly as STEP to `path`.
pub fn write_step_nested_assembly(
    path: &Path,
    assembly: &StepNestedAssembly,
) -> Result<(), StepError> {
    let text = step_nested_assembly_text(assembly)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Write a nested multi-level AP242 assembly as STEP in explicit `file_unit`.
pub fn write_step_nested_assembly_in_unit(
    path: &Path,
    assembly: &StepNestedAssembly,
    file_unit: Unit,
) -> Result<(), StepError> {
    let text = step_nested_assembly_text_in_unit(assembly, file_unit)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Render a multi-part styled assembly (`PRODUCT`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`,
/// `AXIS2_PLACEMENT_3D`, `COLOUR_RGB`/`STYLED_ITEM`) to an ISO 10303-21 STEP string.
pub fn step_assembly_text(assembly: &StepExportAssembly) -> Result<String, StepError> {
    step_assembly_text_in_unit(assembly, Unit::Millimetre)
}

/// Render a multi-part styled assembly to an ISO 10303-21 STEP string in explicit `file_unit`.
pub fn step_assembly_text_in_unit(
    assembly: &StepExportAssembly,
    file_unit: Unit,
) -> Result<String, StepError> {
    if assembly.parts.is_empty() {
        return Err(StepError::Unsupported(
            "STEP assembly must contain at least one part".to_owned(),
        ));
    }
    let nested = StepNestedAssembly {
        name: assembly.name.clone(),
        unit: assembly.unit,
        children: assembly
            .parts
            .iter()
            .map(|part| StepAssemblyChild {
                node: StepAssemblyNode::Part {
                    name: part.name.clone(),
                    body: Box::new(part.body.clone()),
                    color_rgb: part.color_rgb,
                },
                placements: part.placements.clone(),
            })
            .collect(),
    };
    step_nested_assembly_with_pmi(&nested, file_unit, &StepPmiData::default())
}

/// Render a nested multi-level AP242 assembly to an ISO 10303-21 STEP string.
pub fn step_nested_assembly_text(assembly: &StepNestedAssembly) -> Result<String, StepError> {
    step_nested_assembly_text_in_unit(assembly, Unit::Millimetre)
}

/// Render a nested multi-level AP242 assembly to an ISO 10303-21 STEP string in explicit `file_unit`.
pub fn step_nested_assembly_text_in_unit(
    assembly: &StepNestedAssembly,
    file_unit: Unit,
) -> Result<String, StepError> {
    step_nested_assembly_with_pmi(assembly, file_unit, &StepPmiData::default())
}

/// Render a nested multi-level AP242 assembly with semantic PMI annotations in explicit `file_unit`.
pub fn step_nested_assembly_with_pmi(
    assembly: &StepNestedAssembly,
    file_unit: Unit,
    pmi: &StepPmiData,
) -> Result<String, StepError> {
    if assembly.children.is_empty() {
        return Err(StepError::Unsupported(
            "STEP assembly must contain at least one part".to_owned(),
        ));
    }
    if assembly.name.trim().is_empty() {
        return Err(StepError::Unsupported(
            "STEP assembly name cannot be empty".to_owned(),
        ));
    }
    let scale = millimetres_per(assembly.unit) / millimetres_per(file_unit);
    let mut entities = Entities::new();

    let application = entities.add("APPLICATION_CONTEXT", "'automotive design'".to_owned());
    let mech_ctx = entities.add(
        "MECHANICAL_CONTEXT",
        format!("'',#{application},'mechanical'"),
    );
    let unit_ref = emit_unit_entities(&mut entities, file_unit);
    let prod_ctx = entities.add("PRODUCT_CONTEXT", format!("'',#{application},'mechanical'"));
    let pd_ctx = entities.add(
        "PRODUCT_DEFINITION_CONTEXT",
        format!("'part definition',#{application},'design'"),
    );

    // Shared origin frame.
    let origin_pt = entities.point(Point3::new(0.0, 0.0, 0.0), 1.0);
    let origin_z = entities.unit_direction(Vector3::new(0.0, 0.0, 1.0), "AXIS2_PLACEMENT_3D")?;
    let origin_x = entities.unit_direction(Vector3::new(1.0, 0.0, 0.0), "AXIS2_PLACEMENT_3D")?;
    let origin_frame = entities.add(
        "AXIS2_PLACEMENT_3D",
        format!("'',#{origin_pt},#{origin_z},#{origin_x}"),
    );

    let root_name = assembly.name.replace('\'', "''");
    let root_product = entities.add(
        "PRODUCT",
        format!("'{root_name}','{root_name}','',(#{prod_ctx})"),
    );
    let root_formation = entities.add(
        "PRODUCT_DEFINITION_FORMATION",
        format!("'','',#{root_product}"),
    );
    let root_pd = entities.add(
        "PRODUCT_DEFINITION",
        format!("'assembly','',#{root_formation},#{pd_ctx}"),
    );
    let root_pds = entities.add("PRODUCT_DEFINITION_SHAPE", format!("'','',#{root_pd}"));
    let root_rep = entities.add(
        "SHAPE_REPRESENTATION",
        format!("'{root_name}',(#{origin_frame}),#{mech_ctx}"),
    );

    let mut total_occurrences = 0usize;
    let mut tol = Tolerance::default();
    let mut ctx = AssemblyEmitCtx {
        entities: &mut entities,
        mech_ctx,
        prod_ctx,
        pd_ctx,
        origin_frame,
        scale,
        total_occurrences: &mut total_occurrences,
        tol: &mut tol,
    };
    emit_assembly_children(&mut ctx, root_pd, root_rep, &assembly.children)?;

    if total_occurrences == 0 {
        return Err(StepError::Unsupported(
            "STEP assembly has zero placed occurrences".to_owned(),
        ));
    }

    if !pmi.is_empty() {
        emit_pmi_entities(&mut entities, root_pds, unit_ref, scale, pmi)?;
    }

    let mut text = String::with_capacity(entities.lines.len() * 96);
    text.push_str("ISO-10303-21;\nHEADER;\n");
    text.push_str(&format!(
        "FILE_DESCRIPTION(('Cadio STEP assembly; {DESCRIPTION_UNIT}{}{DESCRIPTION_TOLERANCE}{},{},{}'),'2;1');\n",
        assembly.unit.as_str(),
        tol.linear,
        tol.angular,
        tol.resolution
    ));
    text.push_str("FILE_NAME('assembly.step','',(''),(''),'cadio','cadio-exchange','');\n");
    text.push_str("FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n");
    text.push_str("ENDSEC;\nDATA;\n");
    for line in &entities.lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(text)
}

struct AssemblyEmitCtx<'a> {
    entities: &'a mut Entities,
    mech_ctx: u64,
    prod_ctx: u64,
    pd_ctx: u64,
    origin_frame: u64,
    scale: f64,
    total_occurrences: &'a mut usize,
    tol: &'a mut Tolerance,
}

fn emit_assembly_children(
    ctx: &mut AssemblyEmitCtx<'_>,
    parent_pd: u64,
    parent_rep: u64,
    children: &[StepAssemblyChild],
) -> Result<(), StepError> {
    for (child_idx, child) in children.iter().enumerate() {
        let (child_name, child_pd, child_rep) = match &child.node {
            StepAssemblyNode::Part {
                name,
                body,
                color_rgb,
            } => {
                if name.trim().is_empty() {
                    return Err(StepError::Unsupported(format!(
                        "STEP assembly part at index {child_idx} has an empty name"
                    )));
                }
                if body.shells.is_empty() {
                    return Err(StepError::Unsupported(format!(
                        "STEP assembly part `{name}` has no shell"
                    )));
                }
                *ctx.tol = body.tolerance;
                let solid_ref = emit_body_brep(ctx.entities, body, ctx.scale)?;

                if let Some([r, g, b]) = color_rgb {
                    for ch in [*r, *g, *b] {
                        if !ch.is_finite() || !(0.0..=1.0).contains(&ch) {
                            return Err(StepError::Unsupported(format!(
                                "part `{name}` color channel {ch} must be within [0.0, 1.0]"
                            )));
                        }
                    }
                    let colour = ctx.entities.add(
                        "COLOUR_RGB",
                        format!("'',{},{},{}", real(*r), real(*g), real(*b)),
                    );
                    let fill_colour = ctx
                        .entities
                        .add("FILL_AREA_STYLE_COLOUR", format!("'',#{colour}"));
                    let fill_style = ctx
                        .entities
                        .add("FILL_AREA_STYLE", format!("'',(#{fill_colour})"));
                    let surf_fill = ctx
                        .entities
                        .add("SURFACE_STYLE_FILL_AREA", format!("#{fill_style}"));
                    let side_style = ctx
                        .entities
                        .add("SURFACE_SIDE_STYLE", format!("'',(#{surf_fill})"));
                    let style_usage = ctx
                        .entities
                        .add("SURFACE_STYLE_USAGE", format!(".BOTH.,#{side_style}"));
                    let psa = ctx
                        .entities
                        .add("PRESENTATION_STYLE_ASSIGNMENT", format!("(#{style_usage})"));
                    ctx.entities
                        .add("STYLED_ITEM", format!("'',(#{psa}),#{solid_ref}"));
                }

                let pname = name.replace('\'', "''");
                let product = ctx.entities.add(
                    "PRODUCT",
                    format!("'{pname}','{pname}','',(#{})", ctx.prod_ctx),
                );
                let formation = ctx
                    .entities
                    .add("PRODUCT_DEFINITION_FORMATION", format!("'','',#{product}"));
                let part_pd = ctx.entities.add(
                    "PRODUCT_DEFINITION",
                    format!("'design','',#{formation},#{}", ctx.pd_ctx),
                );
                let part_pds = ctx
                    .entities
                    .add("PRODUCT_DEFINITION_SHAPE", format!("'','',#{part_pd}"));
                let part_rep = ctx.entities.add(
                    "SHAPE_REPRESENTATION",
                    format!(
                        "'{pname}',(#{solid_ref},#{}),#{}",
                        ctx.origin_frame, ctx.mech_ctx
                    ),
                );
                ctx.entities.add(
                    "SHAPE_DEFINITION_REPRESENTATION",
                    format!("#{part_pds},#{part_rep}"),
                );
                (pname, part_pd, part_rep)
            }
            StepAssemblyNode::SubAssembly {
                name,
                children: sub_children,
            } => {
                if name.trim().is_empty() {
                    return Err(StepError::Unsupported(format!(
                        "STEP sub-assembly at index {child_idx} has an empty name"
                    )));
                }
                if sub_children.is_empty() {
                    return Err(StepError::Unsupported(format!(
                        "STEP sub-assembly `{name}` must contain at least one child"
                    )));
                }
                let sname = name.replace('\'', "''");
                let product = ctx.entities.add(
                    "PRODUCT",
                    format!("'{sname}','{sname}','',(#{})", ctx.prod_ctx),
                );
                let formation = ctx
                    .entities
                    .add("PRODUCT_DEFINITION_FORMATION", format!("'','',#{product}"));
                let sub_pd = ctx.entities.add(
                    "PRODUCT_DEFINITION",
                    format!("'assembly','',#{formation},#{}", ctx.pd_ctx),
                );
                let sub_rep = ctx.entities.add(
                    "SHAPE_REPRESENTATION",
                    format!("'{sname}',(#{}),#{}", ctx.origin_frame, ctx.mech_ctx),
                );
                emit_assembly_children(ctx, sub_pd, sub_rep, sub_children)?;
                (sname, sub_pd, sub_rep)
            }
        };

        for (occ_idx, placement) in child.placements.iter().enumerate() {
            if !placement.is_finite() {
                return Err(StepError::Unsupported(format!(
                    "node `{child_name}` occurrence {occ_idx} has non-finite placement"
                )));
            }
            *ctx.total_occurrences += 1;
            let occ_id = *ctx.total_occurrences;
            let nauo = ctx.entities.add(
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE",
                format!("'{occ_id}','{child_name}_{occ_idx}','',#{parent_pd},#{child_pd},$"),
            );
            let occ_pds = ctx
                .entities
                .add("PRODUCT_DEFINITION_SHAPE", format!("'','',#{nauo}"));
            let occ_frame = emit_placement_frame(ctx.entities, *placement, ctx.scale)?;
            let idt = ctx.entities.add(
                "ITEM_DEFINED_TRANSFORMATION",
                format!("'','',#{occ_frame},#{}", ctx.origin_frame),
            );
            let rrwt = ctx.entities.add(
                "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION",
                format!("'{occ_id}','',#{parent_rep},#{child_rep},#{idt}"),
            );
            ctx.entities.add(
                "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION",
                format!("#{rrwt},#{occ_pds}"),
            );
        }
    }
    Ok(())
}

fn decompose_euler_zyx(
    rot: [[f64; 3]; 3],
    transform_id: u64,
) -> Result<(f64, f64, f64), StepError> {
    let det = rot[0][0] * (rot[1][1] * rot[2][2] - rot[1][2] * rot[2][1])
        - rot[0][1] * (rot[1][0] * rot[2][2] - rot[1][2] * rot[2][0])
        + rot[0][2] * (rot[1][0] * rot[2][1] - rot[1][1] * rot[2][0]);
    if det <= 0.5 {
        return Err(StepError::Unsupported(format!(
            "ITEM_DEFINED_TRANSFORMATION #{transform_id} is not a proper rigid rotation (det={det:.3})"
        )));
    }
    // Decompose R = Ry(roll) * Rx(tilt) * Rz(spin) matching `emit_placement_frame`.
    let sb = (-rot[1][2]).clamp(-1.0, 1.0);
    let tilt = sb.asin();
    let cb = tilt.cos();
    let (spin, roll) = if cb.abs() > 1e-9 {
        (rot[1][0].atan2(rot[1][1]), rot[0][2].atan2(rot[2][2]))
    } else if sb > 0.0 {
        (rot[2][0].atan2(rot[0][0]), 0.0)
    } else {
        ((-rot[2][0]).atan2(rot[0][0]), 0.0)
    };
    Ok((spin.to_degrees(), tilt.to_degrees(), roll.to_degrees()))
}

fn emit_placement_frame(
    entities: &mut Entities,
    placement: OccurrencePlacement,
    scale: f64,
) -> Result<u64, StepError> {
    let (sa, ca) = placement.spin.to_radians().sin_cos();
    let (sb, cb) = placement.tilt.to_radians().sin_cos();
    let (sg, cg) = placement.roll.to_radians().sin_cos();
    // R = Ry(roll) * Rx(tilt) * Rz(spin)
    let x_dir = Vector3::new(cg * ca + sg * sb * sa, cb * sa, -sg * ca + cg * sb * sa);
    let z_dir = Vector3::new(sg * cb, -sb, cg * cb);
    let pt = entities.point(Point3::new(placement.x, placement.y, placement.z), scale);
    let z_ref = entities.unit_direction(z_dir, "AXIS2_PLACEMENT_3D")?;
    let x_ref = entities.unit_direction(x_dir, "AXIS2_PLACEMENT_3D")?;
    Ok(entities.add("AXIS2_PLACEMENT_3D", format!("'',#{pt},#{z_ref},#{x_ref}")))
}

fn emit_body_brep(entities: &mut Entities, body: &Body, scale: f64) -> Result<u64, StepError> {
    let mut vertex_refs = BTreeMap::new();
    for vertex in &body.vertices {
        let point = entities.point(vertex.point, scale);
        let reference = entities.add("VERTEX_POINT", format!("'',#{point}"));
        vertex_refs.insert(vertex.id, reference);
    }

    let mut curve_refs = Vec::with_capacity(body.curves.len());
    for curve in &body.curves {
        curve_refs.push(curve_reference(
            entities,
            curve,
            scale,
            body.tolerance.linear,
        )?);
    }

    let mut surface_refs = Vec::with_capacity(body.surfaces.len());
    for surface in &body.surfaces {
        surface_refs.push(surface_reference(
            entities,
            surface,
            scale,
            body.tolerance.linear,
        )?);
    }

    let edge_refs = emit_edge_curves(
        entities,
        body,
        &vertex_refs,
        &curve_refs,
        &surface_refs,
        scale,
    )?;

    let mut last_solid = None;
    for shell in &body.shells {
        if shell.faces.is_empty() {
            return Err(StepError::Unsupported(format!(
                "CLOSED_SHELL: a shell of body {} has no face, so it bounds nothing",
                body.id
            )));
        }
        let mut face_refs = Vec::with_capacity(shell.faces.len());
        for face in &shell.faces {
            let surface = *surface_refs.get(face.surface.0).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "ADVANCED_FACE: face {} lies on surface {}, and the body has no such surface",
                    face.id, face.surface.0
                ))
            })?;
            let mut bounds = Vec::with_capacity(face.loops.len());
            for (index, loop_of_coedges) in face.loops.iter().enumerate() {
                let mut oriented = Vec::with_capacity(loop_of_coedges.coedges.len());
                for coedge in &loop_of_coedges.coedges {
                    let edge = *edge_refs.get(&coedge.edge).ok_or_else(|| {
                        StepError::Unsupported(format!(
                            "EDGE_LOOP: face {} uses edge {}, and the body has no such edge",
                            face.id, coedge.edge
                        ))
                    })?;
                    oriented.push(entities.add(
                        "ORIENTED_EDGE",
                        format!(
                            "'',*,*,#{edge},{}",
                            flag(matches!(coedge.sense, Sense::Forward))
                        ),
                    ));
                }
                let edge_loop = entities.add("EDGE_LOOP", format!("'',{}", references(&oriented)));
                let band = !face.states_holes()
                    && face.loops.len() > 1
                    && !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }));
                let bound = if face.states_holes() {
                    if loop_of_coedges.internal {
                        "FACE_BOUND"
                    } else {
                        "FACE_OUTER_BOUND"
                    }
                } else if band {
                    "FACE_BOUND"
                } else if index == 0 {
                    "FACE_OUTER_BOUND"
                } else {
                    "FACE_BOUND"
                };
                bounds.push(entities.add(bound, format!("'',#{edge_loop},.T.")));
            }
            face_refs.push(entities.add(
                "ADVANCED_FACE",
                format!(
                    "'',{},#{surface},{}",
                    references(&bounds),
                    flag(matches!(face.sense, Sense::Forward))
                ),
            ));
        }
        let shell_ref = entities.add("CLOSED_SHELL", format!("'',{}", references(&face_refs)));
        last_solid = Some(entities.add("MANIFOLD_SOLID_BREP", format!("'',#{shell_ref}")));
    }

    last_solid
        .ok_or_else(|| StepError::Unsupported("a body with no shell states no solid".to_owned()))
}

/// Read an assembly: one or more products placed by transforms.
pub fn read_assembly(path: &Path) -> Result<Assembly, StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    part.assembly(unit)
}

/// Read an assembly converted into `target_unit`.
pub fn read_assembly_as(path: &Path, target_unit: Unit) -> Result<Assembly, StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    part.assembly(target_unit)
}

/// Read an assembly together with a Stage 3 `StepImportReport` summarizing metadata,
/// styling color, and boundary-closure diagnostics.
pub fn read_assembly_with_report(path: &Path) -> Result<(Assembly, StepImportReport), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    let (assembly, diagnostic) = part.assembly_with_diagnostic(unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit,
            diagnostic,
        },
    ))
}

/// Read an assembly converted into `target_unit` together with a Stage 3 `StepImportReport`.
pub fn read_assembly_with_report_as(
    path: &Path,
    target_unit: Unit,
) -> Result<(Assembly, StepImportReport), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let (assembly, diagnostic) = part.assembly_with_diagnostic(target_unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit: target_unit,
            diagnostic,
        },
    ))
}

/// Read an assembly together with its Stage 3 `StepImportReport` and semantic `StepPmiData`.
pub fn read_assembly_with_pmi(
    path: &Path,
) -> Result<(Assembly, StepImportReport, StepPmiData), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    let (assembly, diagnostic) = part.assembly_with_diagnostic(unit)?;
    let pmi = part.extract_pmi(unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit,
            diagnostic,
        },
        pmi,
    ))
}

/// Read an assembly converted into `target_unit`, Stage 3 `StepImportReport`, and semantic `StepPmiData`.
pub fn read_assembly_with_pmi_as(
    path: &Path,
    target_unit: Unit,
) -> Result<(Assembly, StepImportReport, StepPmiData), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let (assembly, diagnostic) = part.assembly_with_diagnostic(target_unit)?;
    let pmi = part.extract_pmi(target_unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit: target_unit,
            diagnostic,
        },
        pmi,
    ))
}

impl Part21 {
    /// The instances an assembly file states.
    fn assembly(&self, unit: Unit) -> Result<Assembly, StepError> {
        let (assembly, diag) = self.assembly_with_diagnostic(unit)?;
        if !diag.closed {
            return Err(StepError::Unsupported(format!(
                "the file rebuilds an assembly body that is not closed: {}",
                diag.warnings.join("; ")
            )));
        }
        Ok(assembly)
    }

    fn assembly_with_diagnostic(
        &self,
        unit: Unit,
    ) -> Result<(Assembly, StepSewingDiagnostic), StepError> {
        let unsupported = |what: String| StepError::Unsupported(what);
        let mut children_by_parent: BTreeMap<u64, Vec<(u64, u64, String)>> = BTreeMap::new();
        let mut child_nodes: BTreeSet<u64> = BTreeSet::new();
        let mut usage_count = 0usize;
        for (number, (name, arguments)) in &self.records {
            if name != "NEXT_ASSEMBLY_USAGE_OCCURRENCE" {
                continue;
            }
            let items = named(arguments, 4).map_err(|what| {
                unsupported(format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE #{number}: {what}"))
            })?;
            let label = unquoted(items[0]);
            let parent = reference_of(items[2]).map_err(|what| {
                unsupported(format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE #{number}: {what}"))
            })?;
            let child = reference_of(items[3]).map_err(|what| {
                unsupported(format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE #{number}: {what}"))
            })?;
            children_by_parent
                .entry(parent)
                .or_default()
                .push((*number, child, label));
            child_nodes.insert(child);
            usage_count += 1;
        }
        if usage_count == 0 {
            return Err(unsupported(
                "the file holds no NEXT_ASSEMBLY_USAGE_OCCURRENCE, so it states no assembly"
                    .to_owned(),
            ));
        }

        // Detect any cycle in the assembly product graph before traversing.
        let mut visiting: BTreeSet<u64> = BTreeSet::new();
        let mut visited: BTreeSet<u64> = BTreeSet::new();
        for &parent in children_by_parent.keys() {
            detect_assembly_cycle(parent, &children_by_parent, &mut visiting, &mut visited)?;
        }

        let roots: Vec<u64> = children_by_parent
            .keys()
            .copied()
            .filter(|parent| !child_nodes.contains(parent))
            .collect();
        if roots.is_empty() {
            return Err(unsupported(
                "cyclic assembly reference: no root product definition exists".to_owned(),
            ));
        }

        // A placement's point is a file number too, so it crosses the same unit boundary as every
        // other coordinate: the model's numbers per file number.
        let per_file = 1.0 / (millimetres_per(unit) / self.length_unit()?);
        let mut shared_body: Option<Body> = None;
        let mut part_cache: BTreeMap<u64, (Body, StepSewingDiagnostic)> = BTreeMap::new();
        let mut total_edges = 0usize;
        let mut paired_edges = 0usize;
        let mut open_edges = 0usize;
        let mut all_closed = true;
        let mut warnings = Vec::new();
        let mut seen_parts = BTreeSet::new();
        let mut instances = Vec::new();

        let identity_rot = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let identity_pos = [0.0, 0.0, 0.0];

        struct WalkCtx<'a> {
            part: &'a Part21,
            unit: Unit,
            per_file: f64,
            children_by_parent: &'a BTreeMap<u64, Vec<(u64, u64, String)>>,
            shared_body: &'a mut Option<Body>,
            part_cache: &'a mut BTreeMap<u64, (Body, StepSewingDiagnostic)>,
            total_edges: &'a mut usize,
            paired_edges: &'a mut usize,
            open_edges: &'a mut usize,
            all_closed: &'a mut bool,
            warnings: &'a mut Vec<String>,
            seen_parts: &'a mut BTreeSet<u64>,
            instances: &'a mut Vec<Instance>,
        }

        fn walk(
            ctx: &mut WalkCtx<'_>,
            node_pd: u64,
            parent_rot: [[f64; 3]; 3],
            parent_pos: [f64; 3],
        ) -> Result<(), StepError> {
            let Some(edges) = ctx.children_by_parent.get(&node_pd) else {
                return Ok(());
            };
            for (usage, child, label) in edges {
                let (local_pos, local_rot, transform_id) =
                    ctx.part.transform_of(*usage, ctx.per_file)?;
                let world_rot = multiply(parent_rot, local_rot);
                let world_pos = [
                    parent_pos[0]
                        + parent_rot[0][0] * local_pos[0]
                        + parent_rot[0][1] * local_pos[1]
                        + parent_rot[0][2] * local_pos[2],
                    parent_pos[1]
                        + parent_rot[1][0] * local_pos[0]
                        + parent_rot[1][1] * local_pos[1]
                        + parent_rot[1][2] * local_pos[2],
                    parent_pos[2]
                        + parent_rot[2][0] * local_pos[0]
                        + parent_rot[2][1] * local_pos[1]
                        + parent_rot[2][2] * local_pos[2],
                ];
                if ctx.children_by_parent.contains_key(child) {
                    walk(ctx, *child, world_rot, world_pos)?;
                } else {
                    let off_z_axis = world_rot[0][2].abs() > 1e-9
                        || world_rot[1][2].abs() > 1e-9
                        || world_rot[2][2] < 0.0;
                    let spin = if off_z_axis {
                        0.0
                    } else {
                        world_rot[1][0].atan2(world_rot[0][0]).to_degrees()
                    };
                    let name = ctx
                        .part
                        .product_name(*child)
                        .unwrap_or_else(|| label.clone());
                    let mut body = if let Some(shape) = ctx.part.definition_shape(*child) {
                        let cache_key = match &shape {
                            DefinitionShape::Shells(key, _, _) => *key,
                            DefinitionShape::Wire(key, _) => *key,
                        };
                        if let Some((cached, _)) = ctx.part_cache.get(&cache_key) {
                            cached.clone()
                        } else {
                            let (built_body, diag) = match shape {
                                DefinitionShape::Shells(_, shell_refs, false) => {
                                    match ctx.part.build_solid_shells(ctx.unit, &shell_refs) {
                                        Ok(valid_body) => {
                                            let d = diagnose_body(&valid_body);
                                            (valid_body, d)
                                        }
                                        Err(_) => {
                                            let mut raw = ctx
                                                .part
                                                .build_shells_unchecked(ctx.unit, &shell_refs)?;
                                            prune_unused_entities(&mut raw);
                                            let mut d = diagnose_body(&raw);
                                            if d.open_edges > 0 {
                                                raw.kind = BodyKind::Sheet;
                                            }
                                            d.closed = false;
                                            (raw, d)
                                        }
                                    }
                                }
                                DefinitionShape::Shells(_, shell_refs, true) => {
                                    let mut raw =
                                        ctx.part.build_shells_unchecked(ctx.unit, &shell_refs)?;
                                    prune_unused_entities(&mut raw);
                                    raw.kind = BodyKind::Sheet;
                                    let mut d = diagnose_body(&raw);
                                    d.closed = false;
                                    (raw, d)
                                }
                                DefinitionShape::Wire(_, item_refs) => {
                                    let (raw, import_warnings) = ctx
                                        .part
                                        .build_wire_unchecked_with_warnings(ctx.unit, &item_refs)?;
                                    let mut d = diagnose_body(&raw);
                                    d.warnings.extend(import_warnings);
                                    (raw, d)
                                }
                            };
                            if ctx.seen_parts.insert(cache_key) {
                                *ctx.total_edges += diag.total_edges;
                                *ctx.paired_edges += diag.paired_edges;
                                *ctx.open_edges += diag.open_edges;
                                *ctx.all_closed &= diag.closed;
                                ctx.warnings.extend(diag.warnings.clone());
                            }
                            ctx.part_cache.insert(cache_key, (built_body.clone(), diag));
                            built_body
                        }
                    } else {
                        if ctx.shared_body.is_none() {
                            let (b, d) = ctx.part.build_with_diagnostic(ctx.unit)?;
                            *ctx.total_edges += d.total_edges;
                            *ctx.paired_edges += d.paired_edges;
                            *ctx.open_edges += d.open_edges;
                            *ctx.all_closed &= d.closed;
                            ctx.warnings.extend(d.warnings.clone());
                            *ctx.shared_body = Some(b);
                        }
                        ctx.shared_body.as_ref().expect("populated").clone()
                    };
                    if off_z_axis {
                        let (spin_deg, tilt_deg, roll_deg) =
                            decompose_euler_zyx(world_rot, transform_id)?;
                        if spin_deg.abs() > 1e-12 {
                            body = body.rotated_about(cadio_model::Axis::Z, spin_deg);
                        }
                        if tilt_deg.abs() > 1e-12 {
                            body = body.rotated_about(cadio_model::Axis::X, tilt_deg);
                        }
                        if roll_deg.abs() > 1e-12 {
                            body = body.rotated_about(cadio_model::Axis::Y, roll_deg);
                        }
                    }
                    ctx.instances.push(Instance {
                        name,
                        at: world_pos,
                        spin,
                        body,
                    });
                }
            }
            Ok(())
        }

        let mut walk_ctx = WalkCtx {
            part: self,
            unit,
            per_file,
            children_by_parent: &children_by_parent,
            shared_body: &mut shared_body,
            part_cache: &mut part_cache,
            total_edges: &mut total_edges,
            paired_edges: &mut paired_edges,
            open_edges: &mut open_edges,
            all_closed: &mut all_closed,
            warnings: &mut warnings,
            seen_parts: &mut seen_parts,
            instances: &mut instances,
        };

        for root in roots {
            walk(&mut walk_ctx, root, identity_rot, identity_pos)?;
        }

        let diagnostic = StepSewingDiagnostic {
            total_edges,
            paired_edges,
            open_edges,
            closed: all_closed && open_edges == 0 && total_edges > 0,
            warnings,
        };
        Ok((Assembly { instances, unit }, diagnostic))
    }

    fn definition_shape(&self, definition: u64) -> Option<DefinitionShape> {
        let pds = self.records.iter().find_map(|(num, (name, args))| {
            if name != "PRODUCT_DEFINITION_SHAPE" {
                return None;
            }
            let items = named(args, 2).ok()?;
            (reference_of(items[1]).ok()? == definition).then_some(*num)
        })?;
        let shape_rep = self.records.values().find_map(|(name, args)| {
            if name != "SHAPE_DEFINITION_REPRESENTATION" {
                return None;
            }
            let items = arguments_of(inside(args));
            if items.len() < 2 {
                return None;
            }
            (reference_of(items[0]).ok()? == pds)
                .then(|| reference_of(items[1]).ok())
                .flatten()
        })?;
        let mut visited = BTreeSet::new();
        let mut queue = std::collections::VecDeque::from([shape_rep]);
        while let Some(rep_id) = queue.pop_front() {
            if !visited.insert(rep_id) {
                continue;
            }
            let Some((rep_name, rep_args)) = self.records.get(&rep_id) else {
                continue;
            };
            if !matches!(
                rep_name.as_str(),
                "SHAPE_REPRESENTATION"
                    | "ADVANCED_BREP_SHAPE_REPRESENTATION"
                    | "MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                    | "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                    | "GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION"
            ) {
                continue;
            }
            let items = named(rep_args, 2).ok()?;
            let rep_items = references_of(items[0]).ok()?;
            for item in &rep_items {
                if let Some(shells) = self.solid_shells.get(item) {
                    return Some(DefinitionShape::Shells(*item, shells.clone(), false));
                }
                if let Some(shells) = self.surface_model_shells.get(item) {
                    return Some(DefinitionShape::Shells(*item, shells.clone(), true));
                }
                if let Some(wire_items) = self.wire_sets.get(item) {
                    return Some(DefinitionShape::Wire(*item, wire_items.clone()));
                }
            }
            if rep_name == "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION" {
                let direct_shells: Vec<u64> = rep_items
                    .into_iter()
                    .filter(|item| {
                        self.shells.contains_key(item) || self.oriented_shells.contains_key(item)
                    })
                    .collect();
                if !direct_shells.is_empty() {
                    return Some(DefinitionShape::Shells(rep_id, direct_shells, true));
                }
            }
            for (name, args) in self.records.values() {
                if name != "SHAPE_REPRESENTATION_RELATIONSHIP"
                    && name != "REPRESENTATION_RELATIONSHIP"
                {
                    continue;
                }
                let rel_items = arguments_of(inside(args));
                if rel_items.len() < 4 {
                    continue;
                }
                let (Ok(a), Ok(b)) = (reference_of(rel_items[2]), reference_of(rel_items[3]))
                else {
                    continue;
                };
                if a == rep_id && !visited.contains(&b) {
                    queue.push_back(b);
                } else if b == rep_id && !visited.contains(&a) {
                    queue.push_back(a);
                }
            }
        }
        None
    }

    /// The product a definition describes, by the name `PRODUCT` spells.
    fn product_name(&self, definition: u64) -> Option<String> {
        let (name, arguments) = self.records.get(&definition)?;
        if name != "PRODUCT_DEFINITION" {
            return None;
        }
        let formation = reference_of(named(arguments, 3).ok()?[1]).ok()?;
        let (name, arguments) = self.records.get(&formation)?;
        if name != "PRODUCT_DEFINITION_FORMATION"
            && name != "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"
        {
            return None;
        }
        let product = reference_of(named(arguments, 2).ok()?[1]).ok()?;
        let (name, arguments) = self.records.get(&product)?;
        if name != "PRODUCT" {
            return None;
        }
        Some(unquoted(named(arguments, 1).ok()?[0]))
    }

    /// Where one usage places its part: rigid translation in `scale` units, 3x3 rotation, and transform id.
    fn transform_of(&self, usage: u64, scale: f64) -> Result<RigidTransform, StepError> {
        let unsupported = |what: String| StepError::Unsupported(what);
        let shape = self
            .records
            .iter()
            .find_map(|(number, (name, arguments))| {
                if name != "PRODUCT_DEFINITION_SHAPE" {
                    return None;
                }
                let items = named(arguments, 2).ok()?;
                (reference_of(items[1]).ok()? == usage).then_some(*number)
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE #{usage} has no PRODUCT_DEFINITION_SHAPE, so \
                     where it sits is unstated"
                ))
            })?;
        let relationship = self
            .records
            .values()
            .find_map(|(name, arguments)| {
                if name != "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION" {
                    return None;
                }
                let items = arguments_of(inside(arguments));
                if items.len() < 2 {
                    return None;
                }
                (reference_of(items[1]).ok()? == shape)
                    .then(|| reference_of(items[0]).ok())
                    .flatten()
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE #{usage}: no \
                     CONTEXT_DEPENDENT_SHAPE_REPRESENTATION says where it sits"
                ))
            })?;
        let transform = self
            .complex_transforms
            .get(&relationship)
            .copied()
            .or_else(|| {
                self.records
                    .get(&relationship)
                    .and_then(|(name, arguments)| {
                        if name != "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION" {
                            return None;
                        }
                        reference_of(named(arguments, 4).ok()?[3]).ok()
                    })
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "REPRESENTATION_RELATIONSHIP #{relationship} carries no \
                     ITEM_DEFINED_TRANSFORMATION, so the instance is not placed"
                ))
            })?;
        let (parent_frame, part_frame) = self
            .records
            .get(&transform)
            .and_then(|(name, arguments)| {
                if name != "ITEM_DEFINED_TRANSFORMATION" {
                    return None;
                }
                let items = named(arguments, 3).ok()?;
                Some((reference_of(items[1]).ok()?, reference_of(items[2]).ok()?))
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "ITEM_DEFINED_TRANSFORMATION #{transform} needs two \
                     AXIS2_PLACEMENT_3D arguments"
                ))
            })?;

        let (parent_at, parent_basis) = self.basis_of(parent_frame, scale)?;
        let (part_at, part_basis) = self.basis_of(part_frame, scale)?;
        let rotation = multiply(parent_basis, transpose(part_basis));
        let at = [
            parent_at[0]
                - (rotation[0][0] * part_at[0]
                    + rotation[0][1] * part_at[1]
                    + rotation[0][2] * part_at[2]),
            parent_at[1]
                - (rotation[1][0] * part_at[0]
                    + rotation[1][1] * part_at[1]
                    + rotation[1][2] * part_at[2]),
            parent_at[2]
                - (rotation[2][0] * part_at[0]
                    + rotation[2][1] * part_at[1]
                    + rotation[2][2] * part_at[2]),
        ];
        Ok((at, rotation, transform))
    }

    /// The frame one `AXIS2_PLACEMENT_3D` states: a translation in millimetres and its basis.
    fn basis_of(&self, placement: u64, scale: f64) -> Result<([f64; 3], [[f64; 3]; 3]), StepError> {
        let unsupported = |what: String| StepError::Unsupported(what);
        let references = self.placements.get(&placement).copied().ok_or_else(|| {
            unsupported(format!(
                "AXIS2_PLACEMENT_3D #{placement} is not in the file"
            ))
        })?;
        let origin_ref = references[0].ok_or_else(|| {
            unsupported(format!(
                "AXIS2_PLACEMENT_3D #{placement} names a point the file does not hold"
            ))
        })?;
        let point = self.points.get(&origin_ref).copied().ok_or_else(|| {
            unsupported(format!(
                "AXIS2_PLACEMENT_3D #{placement} names a point the file does not hold"
            ))
        })?;
        let axis = match references[1] {
            Some(id) => self.directions.get(&id).copied().ok_or_else(|| {
                unsupported(format!(
                    "AXIS2_PLACEMENT_3D #{placement} names an axis the file does not hold"
                ))
            })?,
            None => Vector3::new(0.0, 0.0, 1.0),
        };
        let z = unit(axis).ok_or_else(|| {
            unsupported(format!("AXIS2_PLACEMENT_3D #{placement} has no direction"))
        })?;
        let x = match references[2] {
            Some(id) => {
                let reference = self.directions.get(&id).copied().ok_or_else(|| {
                    unsupported(format!(
                        "AXIS2_PLACEMENT_3D #{placement} names a reference direction the file does not hold"
                    ))
                })?;
                // The reference direction is orthonormalised against the axis, which is the standard's own
                // rule when the two are not perpendicular.
                let along = dot(reference, z);
                unit(Vector3::new(
                    reference.x - z.x * along,
                    reference.y - z.y * along,
                    reference.z - z.z * along,
                ))
                .ok_or_else(|| {
                    unsupported(format!(
                        "AXIS2_PLACEMENT_3D #{placement} has a reference direction along its own axis"
                    ))
                })?
            }
            None => default_ref_direction(z),
        };
        let y = cross(z, x);
        Ok((
            [point.x * scale, point.y * scale, point.z * scale],
            [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]],
        ))
    }
}

/// A direction as a unit 3-array, or `None` when it has no length.
fn unit(vector: Vector3) -> Option<Vector3> {
    let length = (vector.x * vector.x + vector.y * vector.y + vector.z * vector.z).sqrt();
    (length > 1e-12).then(|| Vector3::new(vector.x / length, vector.y / length, vector.z / length))
}

fn dot(a: Vector3, b: Vector3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn cross(a: Vector3, b: Vector3) -> Vector3 {
    Vector3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

fn transpose(matrix: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = matrix[column][row];
        }
    }
    out
}

fn multiply(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = (0..3)
                .map(|inner| left[row][inner] * right[inner][column])
                .sum();
        }
    }
    out
}

fn predefined_step_color(name: &str) -> Option<[f64; 3]> {
    match name {
        "black" => Some([0.0, 0.0, 0.0]),
        "red" => Some([1.0, 0.0, 0.0]),
        "green" => Some([0.0, 1.0, 0.0]),
        "blue" => Some([0.0, 0.0, 1.0]),
        "yellow" => Some([1.0, 1.0, 0.0]),
        "magenta" => Some([1.0, 0.0, 1.0]),
        "cyan" => Some([0.0, 1.0, 1.0]),
        "white" => Some([1.0, 1.0, 1.0]),
        _ => None,
    }
}

/// A quoted string without its quotes.
fn unquoted(text: &str) -> String {
    text.trim().trim_matches('\'').to_owned()
}

/// Entity kinds that state structure rather than geometry: kept in `records`, read by the assembly
/// pass, and not the typed parsers' business.
fn is_metadata(entity: &str) -> bool {
    matches!(
        entity,
        "PRODUCT"
            | "PRODUCT_CONTEXT"
            | "PRODUCT_DEFINITION"
            | "PRODUCT_DEFINITION_FORMATION"
            | "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"
            | "PRODUCT_DEFINITION_CONTEXT"
            | "PRODUCT_DEFINITION_SHAPE"
            | "PRODUCT_DEFINITION_EFFECTIVITY"
            | "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS"
            | "PRODUCT_RELATED_PRODUCT_CATEGORY"
            | "NEXT_ASSEMBLY_USAGE_OCCURRENCE"
            | "SHAPE_REPRESENTATION"
            | "SHAPE_DEFINITION_REPRESENTATION"
            | "SHAPE_ASPECT_RELATIONSHIP"
            | "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"
            | "ITEM_DEFINED_TRANSFORMATION"
            | "REPRESENTATION"
            | "REPRESENTATION_RELATIONSHIP"
            | "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION"
            | "SHAPE_REPRESENTATION_RELATIONSHIP"
            | "APPLICATION_PROTOCOL_DEFINITION"
            | "ADVANCED_BREP_SHAPE_REPRESENTATION"
            | "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION"
            | "MECHANICAL_DESIGN_SHADED_PRESENTATION_REPRESENTATION"
            | "UNCERTAINTY_MEASURE_WITH_UNIT"
            | "PRESENTATION_LAYER_ASSIGNMENT"
            | "DRAUGHTING_PRE_DEFINED_COLOUR"
            | "DRAUGHTING_PRE_DEFINED_CURVE_FONT"
            | "DRAUGHTING_MODEL"
            | "CAMERA_MODEL_D3"
            | "CURVE_STYLE"
            | "ORGANIZATION"
            | "CALENDAR_DATE"
            | "LOCAL_TIME"
            | "DATE_AND_TIME"
            | "DATE_TIME_ROLE"
            | "COORDINATED_UNIVERSAL_TIME_OFFSET"
            | "DESIGN_CONTEXT"
            | "MEASURE_REPRESENTATION_ITEM"
            | "OVER_RIDING_STYLED_ITEM"
            | "DESCRIPTIVE_REPRESENTATION_ITEM"
            | "SURFACE_STYLE_TRANSPARENT"
            | "INVISIBILITY"
            | "APPLIED_DOCUMENT_REFERENCE"
            | "APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT"
            | "APPLIED_DATE_AND_TIME_ASSIGNMENT"
            | "APPLIED_DATE_ASSIGNMENT"
            | "APPLIED_APPROVAL_ASSIGNMENT"
            | "APPLIED_SECURITY_CLASSIFICATION_ASSIGNMENT"
            | "APPLIED_ORGANIZATION_ASSIGNMENT"
            | "APPLIED_GROUP_ASSIGNMENT"
            | "APPLIED_EFFECTIVITY_ASSIGNMENT"
            | "APPLIED_NAME_ASSIGNMENT"
            | "APPLIED_IDENTIFICATION_ASSIGNMENT"
            | "APPLIED_EXTERNAL_IDENTIFICATION_ASSIGNMENT"
            | "APPLIED_CLASSIFICATION_ASSIGNMENT"
            | "APPLIED_ACTION_ASSIGNMENT"
            | "APPLIED_CONTRACT_ASSIGNMENT"
            | "APPLIED_TIME_INTERVAL_ASSIGNMENT"
            | "OBJECT_ROLE"
            | "ROLE_ASSOCIATION"
    ) || entity.starts_with("CC_DESIGN_")
        || entity.starts_with("APPROVAL")
        || entity.starts_with("SECURITY_CLASSIFICATION")
        || entity.starts_with("PERSON")
        || entity.starts_with("PRODUCT_CATEGORY")
        || entity.starts_with("PROPERTY_DEFINITION")
        || entity.starts_with("DERIVED_UNIT")
        || entity.starts_with("DOCUMENT")
        || entity.starts_with("SURFACE_STYLE_RENDERING")
        || entity.starts_with("GENERAL_PROPERTY")
}

enum DefinitionShape {
    Shells(u64, Vec<u64>, bool),
    Wire(u64, Vec<u64>),
}

type RigidTransform = ([f64; 3], [[f64; 3]; 3], u64);

fn named_item(arguments: &str) -> &str {
    arguments_of(inside(arguments))
        .into_iter()
        .next()
        .unwrap_or("")
}

fn emit_unit_entities(entities: &mut Entities, file_unit: Unit) -> u64 {
    match file_unit {
        Unit::Millimetre => entities.add("SI_UNIT", ".MILLI.,.METRE.".to_owned()),
        Unit::Centimetre => entities.add("SI_UNIT", ".CENTI.,.METRE.".to_owned()),
        Unit::Metre => entities.add("SI_UNIT", "$,.METRE.".to_owned()),
        Unit::Inch => {
            let base = entities.add_complex("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");
            let exp = entities.add(
                "DIMENSIONAL_EXPONENTS",
                "1.0,0.0,0.0,0.0,0.0,0.0,0.0".to_owned(),
            );
            let measure =
                entities.add("MEASURE_WITH_UNIT", format!("LENGTH_MEASURE(25.4),#{base}"));
            entities.add_complex(&format!(
                "(CONVERSION_BASED_UNIT('INCH',#{measure})LENGTH_UNIT()NAMED_UNIT(#{exp}))"
            ))
        }
    }
}

fn encode_pmi_target(target: &PmiTarget) -> String {
    match target {
        PmiTarget::Product(name) => format!("product:{}", name.replace('\'', "''")),
        PmiTarget::Face(idx) => format!("face:{idx}"),
        PmiTarget::Solid(idx) => format!("solid:{idx}"),
    }
}

fn decode_pmi_target(tag: &str, fallback_product: &str) -> PmiTarget {
    if let Some(rest) = tag.strip_prefix("face:")
        && let Ok(idx) = rest.trim().parse::<usize>()
    {
        return PmiTarget::Face(idx);
    }
    if let Some(rest) = tag.strip_prefix("solid:")
        && let Ok(idx) = rest.trim().parse::<usize>()
    {
        return PmiTarget::Solid(idx);
    }
    if let Some(rest) = tag.strip_prefix("product:") {
        return PmiTarget::Product(rest.to_owned());
    }
    PmiTarget::Product(if !fallback_product.is_empty() {
        fallback_product.to_owned()
    } else {
        tag.to_owned()
    })
}

fn emit_pmi_entities(
    entities: &mut Entities,
    pds: u64,
    unit_ref: u64,
    scale: f64,
    pmi: &StepPmiData,
) -> Result<(), StepError> {
    let mut datum_refs: BTreeMap<String, u64> = BTreeMap::new();
    for datum in &pmi.datums {
        if datum.label.trim().is_empty() {
            return Err(StepError::Unsupported(
                "PMI datum label cannot be empty".to_owned(),
            ));
        }
        let target_tag = encode_pmi_target(&datum.target);
        let dname = datum.name.replace('\'', "''");
        let dlabel = datum.label.replace('\'', "''");
        entities.add(
            "DATUM_FEATURE",
            format!("'{dname}','{target_tag}',#{pds},.T."),
        );
        let d_ref = entities.add(
            "DATUM",
            format!("'{dname}','{target_tag}',#{pds},.F.,'{dlabel}'"),
        );
        datum_refs.insert(datum.label.clone(), d_ref);
    }

    for tol in &pmi.tolerances {
        if !tol.value.is_finite() || tol.value <= 0.0 {
            return Err(StepError::Unsupported(format!(
                "PMI tolerance `{}` value {} must be positive and finite",
                tol.name, tol.value
            )));
        }
        let target_tag = encode_pmi_target(&tol.target);
        let tname = tol.name.replace('\'', "''");
        let aspect = entities.add("SHAPE_ASPECT", format!("'{target_tag}','',#{pds},.T."));
        let scaled_val = tol.value * scale;
        let mag = entities.add(
            "LENGTH_MEASURE_WITH_UNIT",
            format!("LENGTH_MEASURE({}),#{unit_ref}", real(scaled_val)),
        );
        entities.add(
            "VALUE_REPRESENTATION_ITEM",
            format!("'{tname}',LENGTH_MEASURE({})", real(scaled_val)),
        );

        let mut dr_ids = Vec::with_capacity(tol.datum_references.len());
        let mut sorted_refs = tol.datum_references.clone();
        sorted_refs.sort_by_key(|r| r.precedence);
        for dr in &sorted_refs {
            let Some(&d_id) = datum_refs.get(&dr.datum_label) else {
                return Err(StepError::Unsupported(format!(
                    "PMI tolerance `{}` references unknown datum `{}`",
                    tol.name, dr.datum_label
                )));
            };
            dr_ids.push(d_id);
        }

        let entity_name = match tol.kind {
            GeometricToleranceKind::Flatness => "FLATNESS_TOLERANCE",
            GeometricToleranceKind::Perpendicularity => "PERPENDICULARITY_TOLERANCE",
            GeometricToleranceKind::Position => "POSITION_TOLERANCE",
            GeometricToleranceKind::Parallelism => "PARALLELISM_TOLERANCE",
        };

        if dr_ids.is_empty() && matches!(tol.kind, GeometricToleranceKind::Flatness) {
            entities.add(entity_name, format!("'{tname}','',#{mag},#{aspect}"));
        } else {
            entities.add(
                entity_name,
                format!("'{tname}','',#{mag},#{aspect},{}", references(&dr_ids)),
            );
        }
    }
    Ok(())
}

fn detect_assembly_cycle(
    node: u64,
    children_by_parent: &BTreeMap<u64, Vec<(u64, u64, String)>>,
    visiting: &mut BTreeSet<u64>,
    visited: &mut BTreeSet<u64>,
) -> Result<(), StepError> {
    if visited.contains(&node) {
        return Ok(());
    }
    visiting.insert(node);
    if let Some(edges) = children_by_parent.get(&node) {
        for (usage, child, _) in edges {
            if visiting.contains(child) {
                return Err(StepError::Unsupported(format!(
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE #{usage}: cyclic assembly reference \
                     involving product definition #{child}"
                )));
            }
            detect_assembly_cycle(*child, children_by_parent, visiting, visited)?;
        }
    }
    visiting.remove(&node);
    visited.insert(node);
    Ok(())
}

impl Part21 {
    fn parse_geometric_tolerance(
        &mut self,
        kind: GeometricToleranceKind,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let items = named(arguments, 3).map_err(malformed)?;
        let name = unquoted(named_item(arguments));
        let mag_ref = reference_of(items[1]).map_err(malformed)?;
        let aspect_ref = reference_of(items[2]).map_err(malformed)?;
        let datum_refs =
            if items.len() >= 4 && !items[3].trim().is_empty() && items[3].trim() != "$" {
                references_of(items[3]).map_err(malformed)?
            } else {
                Vec::new()
            };
        self.geometric_tolerances
            .push((kind, name, mag_ref, aspect_ref, datum_refs));
        Ok(())
    }

    fn unit_scale_for_ref(&self, unit_ref: u64) -> Result<f64, StepError> {
        if let Some(&mm) = self.unit_scales.get(&unit_ref) {
            return Ok(mm);
        }
        if let Some(&measure) = self.conversion_units.get(&unit_ref)
            && let Some(&(value, base)) = self.measures.get(&measure)
            && let Some(&base_mm) = self.unit_scales.get(&base)
        {
            return Ok(value * base_mm);
        }
        self.length_unit()
    }

    fn extract_pmi(&self, target_unit: Unit) -> Result<StepPmiData, StepError> {
        let target_mm = millimetres_per(target_unit);
        let fallback_product = self.primary_part_name().unwrap_or_default();

        let mut datums = Vec::new();
        for (name, desc, _of_shape, ident) in self.datums.values() {
            let target = decode_pmi_target(desc, &fallback_product);
            datums.push(StepDatum {
                label: ident.clone(),
                name: name.clone(),
                target,
            });
        }

        let mut tolerances = Vec::new();
        for (kind, name, mag_ref, aspect_ref, datum_refs) in &self.geometric_tolerances {
            let (raw_val, unit_ref) =
                self.length_measures.get(mag_ref).copied().ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "geometric tolerance `{name}` references missing LENGTH_MEASURE_WITH_UNIT #{mag_ref}"
                    ))
                })?;
            let unit_mm = self.unit_scale_for_ref(unit_ref)?;
            let value = raw_val * unit_mm / target_mm;

            let target = if let Some((sa_name, _sa_desc, _)) = self.shape_aspects.get(aspect_ref) {
                decode_pmi_target(sa_name, &fallback_product)
            } else {
                PmiTarget::Product(fallback_product.clone())
            };

            let mut refs = Vec::with_capacity(datum_refs.len());
            for (idx, dr_id) in datum_refs.iter().enumerate() {
                if let Some((_, _, _, ident)) = self.datums.get(dr_id) {
                    refs.push(DatumReference {
                        datum_label: ident.clone(),
                        precedence: idx + 1,
                    });
                }
            }

            tolerances.push(StepGeometricTolerance {
                kind: *kind,
                name: name.clone(),
                value,
                target,
                datum_references: refs,
            });
        }

        Ok(StepPmiData { datums, tolerances })
    }
}

fn nurbs_reverse(curve: &cadio_model::NurbsCurve) -> cadio_model::NurbsCurve {
    let mut control = curve.control.clone();
    control.reverse();
    let mut weights = curve.weights.clone();
    weights.reverse();
    let k_min = curve.knots.first().copied().unwrap_or(0.0);
    let k_max = curve.knots.last().copied().unwrap_or(1.0);
    let mut knots: Vec<f64> = curve
        .knots
        .iter()
        .rev()
        .map(|&k| k_min + k_max - k)
        .collect();
    // Ensure monotonic non-decreasing in case of floating-point rounding.
    for i in 1..knots.len() {
        if knots[i] < knots[i - 1] {
            knots[i] = knots[i - 1];
        }
    }
    cadio_model::NurbsCurve::new(curve.degree, control, weights, knots)
        .unwrap_or_else(|_| curve.clone())
}

fn nurbs_normalize_domain(curve: &cadio_model::NurbsCurve, start: f64, end: f64) -> Vec<f64> {
    let k_min = curve.knots.first().copied().unwrap_or(0.0);
    let k_max = curve.knots.last().copied().unwrap_or(1.0);
    let span = (k_max - k_min).max(1e-12);
    let out_span = end - start;
    curve
        .knots
        .iter()
        .map(|&k| start + ((k - k_min) / span) * out_span)
        .collect()
}

fn elevate_line_nurbs(
    a: Point3,
    b: Point3,
    target_degree: usize,
) -> Result<cadio_model::NurbsCurve, String> {
    let mut control = Vec::with_capacity(target_degree + 1);
    for i in 0..=target_degree {
        let t = i as f64 / target_degree as f64;
        control.push(Point3::new(
            a.x + (b.x - a.x) * t,
            a.y + (b.y - a.y) * t,
            a.z + (b.z - a.z) * t,
        ));
    }
    let weights = vec![1.0; target_degree + 1];
    let mut knots = vec![0.0; target_degree + 1];
    knots.extend(std::iter::repeat_n(1.0, target_degree + 1));
    cadio_model::NurbsCurve::new(target_degree, control, weights, knots).map_err(|e| e.to_string())
}

fn nurbs_concat(segments: &[cadio_model::NurbsCurve]) -> Result<cadio_model::NurbsCurve, String> {
    if segments.is_empty() {
        return Err("empty composite curve".to_owned());
    }
    if segments.len() == 1 {
        return Ok(segments[0].clone());
    }
    let target_degree = segments.iter().map(|s| s.degree).max().unwrap_or(1);
    let mut elevated = Vec::with_capacity(segments.len());
    for seg in segments {
        if seg.degree == target_degree {
            elevated.push(seg.clone());
        } else if seg.degree == 1 && seg.control.len() == 2 {
            elevated.push(elevate_line_nurbs(
                seg.control[0],
                seg.control[1],
                target_degree,
            )?);
        } else if seg.degree == 1 && seg.control.len() > 2 {
            for w in seg.control.windows(2) {
                elevated.push(elevate_line_nurbs(w[0], w[1], target_degree)?);
            }
        } else {
            return Err(format!(
                "cannot merge degree {} segment into degree {} composite curve",
                seg.degree, target_degree
            ));
        }
    }

    let n_segs = elevated.len();
    let mut control = Vec::new();
    let mut weights = Vec::new();
    let mut knots = Vec::new();

    for (idx, seg) in elevated.iter().enumerate() {
        let start = idx as f64 / n_segs as f64;
        let end = (idx + 1) as f64 / n_segs as f64;
        let seg_knots = nurbs_normalize_domain(seg, start, end);
        if idx == 0 {
            control.extend_from_slice(&seg.control);
            weights.extend_from_slice(&seg.weights);
            knots.extend_from_slice(&seg_knots[..seg_knots.len() - 1]);
        } else {
            control.extend_from_slice(&seg.control[1..]);
            weights.extend_from_slice(&seg.weights[1..]);
            knots.extend_from_slice(&seg_knots[target_degree + 1..seg_knots.len() - 1]);
        }
    }
    knots.push(1.0);
    cadio_model::NurbsCurve::new(target_degree, control, weights, knots).map_err(|e| e.to_string())
}

fn curve_def_to_nurbs(def: &CurveDef) -> Result<cadio_model::NurbsCurve, String> {
    match def {
        CurveDef::Nurbs(nc) => Ok(nc.clone()),
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let end = *origin + *direction * *length;
            cadio_model::NurbsCurve::new(
                1,
                vec![*origin, end],
                vec![1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .map_err(|e| e.to_string())
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => arc_to_nurbs(
            *centre,
            *normal,
            *radius,
            *radius,
            Vector3::new(1.0, 0.0, 0.0),
            *start,
            *span,
            true,
        ),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => arc_to_nurbs(
            *centre, *normal, *major, *minor, *x_axis, *start, *span, false,
        ),
        CurveDef::CylinderSeam { .. } => {
            Err("cylinder seam cannot be converted to NURBS".to_owned())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn arc_to_nurbs(
    centre: Point3,
    normal: Vector3,
    major: f64,
    minor: f64,
    x_axis: Vector3,
    start: f64,
    span: f64,
    pick_basis: bool,
) -> Result<cadio_model::NurbsCurve, String> {
    let n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (x_axis, y_axis) = if pick_basis {
        CurveDef::basis(n)
    } else {
        (x_axis, n.cross(x_axis))
    };
    let n_arcs = ((span.abs() / (std::f64::consts::FRAC_PI_2)).ceil() as usize).clamp(1, 8);
    let d_theta = span / n_arcs as f64;
    let half = d_theta * 0.5;
    let w_mid = half.cos();
    let inv_cos = 1.0 / w_mid.max(1e-6);

    let eval_pt =
        |theta: f64| centre + x_axis * (major * theta.cos()) + y_axis * (minor * theta.sin());

    let mut segs = Vec::with_capacity(n_arcs);
    for i in 0..n_arcs {
        let t0 = start + i as f64 * d_theta;
        let t1 = t0 + d_theta;
        let tm = (t0 + t1) * 0.5;
        let p0 = eval_pt(t0);
        let p2 = eval_pt(t1);
        let p1 =
            centre + x_axis * (major * tm.cos() * inv_cos) + y_axis * (minor * tm.sin() * inv_cos);
        segs.push(
            cadio_model::NurbsCurve::new(
                2,
                vec![p0, p1, p2],
                vec![1.0, w_mid.max(1e-6), 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .map_err(|e| e.to_string())?,
        );
    }
    nurbs_concat(&segs)
}

fn widen_import_tolerances(body: &mut Body, bounded_tol: f64, warnings: &mut Vec<String>) {
    let widen = |tol: Tolerance, needed: f64| -> Tolerance {
        let clamped = needed.min(bounded_tol);
        if clamped <= tol.linear {
            return tol;
        }
        Tolerance::stated(clamped, tol.angular, tol.resolution.max(clamped)).unwrap_or(tol)
    };

    let mut vertex_index: BTreeMap<EntityId, usize> = BTreeMap::new();
    for (idx, v) in body.vertices.iter().enumerate() {
        vertex_index.insert(v.id, idx);
    }
    let mut edge_index: BTreeMap<EntityId, usize> = BTreeMap::new();
    for (idx, e) in body.edges.iter().enumerate() {
        edge_index.insert(e.id, idx);
    }

    let initial_v_tols: Vec<f64> = body.vertices.iter().map(|v| v.tolerance.linear).collect();
    let initial_e_tols: Vec<f64> = body.edges.iter().map(|e| e.tolerance.linear).collect();
    let initial_f_tols: Vec<f64> = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .map(|f| f.tolerance.linear)
        .collect();

    // 1. Measure VertexOffCurve across all edges (Line, Circle, Ellipse, Nurbs, CylinderSeam).
    for edge in &body.edges {
        let Some(curve) = body.curves.get(edge.curve.0) else {
            continue;
        };
        for vid in edge.vertices {
            let Some(&v_idx) = vertex_index.get(&vid) else {
                continue;
            };
            let residual =
                cadio_kernel::validate::distance_to_curve(curve, body.vertices[v_idx].point);
            if residual > body.vertices[v_idx].tolerance.linear && residual <= bounded_tol {
                let needed = (residual * 1.1).min(bounded_tol).max(residual);
                body.vertices[v_idx].tolerance = widen(body.vertices[v_idx].tolerance, needed);
            }
        }
    }

    // 2. Measure CurveOffSurface across all faces' coedges.
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            let Some(surface) = body.surfaces.get(face.surface.0) else {
                continue;
            };
            let mut max_surf_res = 0.0_f64;
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let Some(&e_idx) = edge_index.get(&coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = body.curves.get(body.edges[e_idx].curve.0) else {
                        continue;
                    };
                    for step in 0..=4 {
                        let pt = curve.point_at(step as f64 / 4.0);
                        let dist = match surface {
                            SurfaceDef::Plane { origin, normal } => (Vector3::from(pt)
                                - Vector3::from(*origin))
                            .dot(*normal)
                            .abs(),
                            SurfaceDef::Cylinder {
                                origin,
                                axis,
                                radius,
                            } => {
                                let dir = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                                let out = Vector3::from(pt) - Vector3::from(*origin);
                                let radial = (out - dir * out.dot(dir)).length();
                                (radial - radius).abs()
                            }
                            SurfaceDef::Sphere { centre, radius } => {
                                (pt.distance(*centre) - radius).abs()
                            }
                            SurfaceDef::Torus { .. }
                            | SurfaceDef::Revolution { .. }
                            | SurfaceDef::Offset { .. } => {
                                cadio_kernel::surface_eval::SurfaceEval::closest_point(
                                    surface,
                                    pt,
                                    None,
                                    bounded_tol,
                                )
                                .map(|proj| proj.distance)
                                .unwrap_or(0.0)
                            }
                            _ => 0.0,
                        };
                        max_surf_res = max_surf_res.max(dist);
                    }
                }
            }
            if max_surf_res > face.tolerance.linear && max_surf_res <= bounded_tol {
                let needed = (max_surf_res * 1.1).min(bounded_tol).max(max_surf_res);
                face.tolerance = widen(face.tolerance, needed);
            }
        }
    }

    // 3. Strictly maintain tol(v) >= tol(e) >= tol(f).
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(&e_idx) = edge_index.get(&coedge.edge)
                        && body.edges[e_idx].tolerance.linear < face.tolerance.linear
                    {
                        body.edges[e_idx].tolerance =
                            widen(body.edges[e_idx].tolerance, face.tolerance.linear);
                    }
                }
            }
        }
    }
    for edge in &body.edges {
        for vid in edge.vertices {
            if let Some(&v_idx) = vertex_index.get(&vid)
                && body.vertices[v_idx].tolerance.linear < edge.tolerance.linear
            {
                body.vertices[v_idx].tolerance =
                    widen(body.vertices[v_idx].tolerance, edge.tolerance.linear);
            }
        }
    }

    let mut widened_count = 0usize;
    let mut max_widened = 0.0_f64;
    for (v, init) in body.vertices.iter().zip(initial_v_tols) {
        if v.tolerance.linear > init {
            widened_count += 1;
            max_widened = max_widened.max(v.tolerance.linear);
        }
    }
    for (e, init) in body.edges.iter().zip(initial_e_tols) {
        if e.tolerance.linear > init {
            widened_count += 1;
            max_widened = max_widened.max(e.tolerance.linear);
        }
    }
    for (f, init) in body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .zip(initial_f_tols)
    {
        if f.tolerance.linear > init {
            widened_count += 1;
            max_widened = max_widened.max(f.tolerance.linear);
        }
    }
    if widened_count > 0 {
        warnings.push(format!(
            "tolerance widening: {widened_count} entities widened up to {max_widened:.6} (cap {bounded_tol:.6})"
        ));
    }
}
