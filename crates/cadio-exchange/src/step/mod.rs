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

mod assembly;
mod assembly_reader;
mod basis_curves;
mod basis_curves_bounds;
mod hyperbola;
mod hyperbola_sweep;
mod import_scope;
mod parameters;
mod part21_build;
mod part21_geom;
mod part21_parse;
mod part21_shells;
mod pmi;
pub mod pmi_ap242;
mod product;
mod products;
mod syntax;
mod units;

use assembly::*;
use part21_build::*;
use part21_parse::*;
use pmi::*;
use syntax::*;

pub use assembly::{
    Assembly, DatumReference, GeometricToleranceKind, Instance, PmiTarget, StepAssemblyChild,
    StepAssemblyNode, StepDatum, StepExportAssembly, StepGeometricTolerance, StepNestedAssembly,
    StepPartSpec, StepPmiData, parse_assembly, parse_assembly_with_report, read_assembly,
    read_assembly_as, read_assembly_with_pmi, read_assembly_with_pmi_as, read_assembly_with_report,
    read_assembly_with_report_as, step_assembly_text, step_assembly_text_in_unit,
    step_nested_assembly_text, step_nested_assembly_text_in_unit, step_nested_assembly_with_pmi,
    write_step_assembly, write_step_assembly_in_unit, write_step_nested_assembly,
    write_step_nested_assembly_in_unit,
};
pub use pmi_ap242::{
    ImportedStepPmi, parse_step_with_imported_pmi, parse_step_with_semantic_pmi,
    parse_step_with_semantic_pmi_as, read_step_with_semantic_pmi, read_step_with_semantic_pmi_as,
    step_text_with_semantic_pmi, step_text_with_semantic_pmi_for_body,
    write_step_with_semantic_pmi, write_step_with_semantic_pmi_for_body,
};
pub use products::{StepOccurrence, StepProducts, step_products};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop,
    OccurrencePlacement, PCurve, Point2, Point3, Sense, Shell, SolidBoundary, SurfaceDef,
    SurfaceRef, Tolerance, Unit, Vector2, Vector3, Vertex,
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
    /// A parsed file has no assembly usage. Other errors indicate a failed import.
    NoAssembly,
    /// A part-only reader was asked to flatten a file with assembly usages.
    IsAssembly,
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
            StepError::NoAssembly => {
                formatter.write_str("the file states no NEXT_ASSEMBLY_USAGE_OCCURRENCE")
            }
            StepError::IsAssembly => formatter.write_str("the file declares an assembly. Use the assembly reader to preserve its placed occurrences"),
            StepError::Unsupported(what) => formatter.write_str(what),
        }
    }
}

impl std::error::Error for StepError {}

/// Write a body as STEP, in `unit`, with millimetres as the file's length unit.
#[tracing::instrument(level = "debug", skip_all)]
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
#[tracing::instrument(level = "debug", skip_all)]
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
#[tracing::instrument(level = "debug", skip_all)]
pub fn read_step_with_report(path: &Path) -> Result<(Body, StepImportReport), StepError> {
    parse_step_with_report(&read_step_text(path)?)
}

/// Parse the same STEP data a caller has already read and identified.
pub fn parse_step_with_report(text: &str) -> Result<(Body, StepImportReport), StepError> {
    let part = Part21::parse(text)?;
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

/// Append a Part 21 real number directly to `buf` without intermediate allocations.
fn push_real(buf: &mut String, value: f64) {
    let start = buf.len();
    let _ = write!(buf, "{value}");
    if !buf.as_bytes()[start..].contains(&b'.') {
        buf.push_str(".0");
    }
}

/// Append a Part 21 reference list `(#1,#2,...)` directly to `buf`.
fn push_references(buf: &mut String, numbers: &[u64]) {
    buf.push('(');
    for (idx, number) in numbers.iter().enumerate() {
        if idx > 0 {
            buf.push(',');
        }
        let _ = write!(buf, "#{number}");
    }
    buf.push(')');
}

/// A number as Part 21 writes it: short, and exactly the number it came from.
fn real(value: f64) -> String {
    let mut text = String::with_capacity(24);
    push_real(&mut text, value);
    text
}

fn flag(value: bool) -> &'static str {
    if value { ".T." } else { ".F." }
}

fn references(numbers: &[u64]) -> String {
    let mut out = String::with_capacity(numbers.len() * 8 + 2);
    push_references(&mut out, numbers);
    out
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

/// The file a body writes, without writing it: a caller that writes several can refuse the
/// whole set before any file exists.
#[tracing::instrument(level = "debug", skip_all)]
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

    let application = entities.add("APPLICATION_CONTEXT", "'automotive design'");
    let prod_ctx = entities.add("PRODUCT_CONTEXT", format!("'',#{application},'mechanical'"));
    let unit_ref = emit_unit_entities(&mut entities, file_unit);

    let solids = emit_body_brep(&mut entities, body, scale)?;
    let shape = product::part_shape(&mut entities, application, prod_ctx, unit_ref, &solids);
    if !pmi.is_empty() {
        emit_pmi_entities(&mut entities, shape, unit_ref, scale, pmi)?;
    }

    let mut text = String::with_capacity(entities.data_str().len() + 384);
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
    let _ = writeln!(
        text,
        "FILE_DESCRIPTION(('Cadio STEP subset: {faces}; \
         {DESCRIPTION_UNIT}{}{DESCRIPTION_TOLERANCE}{},{},{}'),'2;1');",
        unit.as_str(),
        body.tolerance.linear(),
        body.tolerance.angular(),
        body.tolerance.resolution()
    );
    text.push_str("FILE_NAME('cadio.step','',(''),(''),'cadio','cadio-exchange','');\n");
    text.push_str("FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n");
    text.push_str("ENDSEC;\nDATA;\n");
    text.push_str(entities.data_str());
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
        cadio_model::Tolerance::default().linear(),
        None,
    )?;
    let mut text = String::with_capacity(entities.data_str().len() + 256);
    text.push_str(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Cadio STEP subset: one free-form surface'),'2;1');\n\
         FILE_NAME('surface.step','',(''),(''),'cadio','cadio-exchange','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n",
    );
    text.push_str(entities.data_str());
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
    let part = Part21::read(&text)?;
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
    let controls: Vec<u64> = spline
        .control
        .iter()
        .map(|point| entities.point(*point, scale))
        .collect();
    let [low, high] = spline.domain();
    let closed = spline.point_at(low).distance(spline.point_at(high)) <= 1e-9;
    entities.spline_curve(
        spline.degree,
        &controls,
        &spline.knots,
        &spline.weights,
        closed,
    )
}

struct Entities {
    next: u64,
    buf: String,
}

impl Entities {
    fn new() -> Self {
        Self {
            next: 1,
            buf: String::with_capacity(4096),
        }
    }

    fn data_str(&self) -> &str {
        &self.buf
    }

    fn add(&mut self, entity: &str, arguments: impl AsRef<str>) -> u64 {
        let number = self.next;
        self.next += 1;
        let _ = writeln!(self.buf, "#{number}={entity}({});", arguments.as_ref());
        number
    }

    fn add_fmt(&mut self, entity: &str, args: std::fmt::Arguments<'_>) -> u64 {
        let number = self.next;
        self.next += 1;
        let _ = writeln!(self.buf, "#{number}={entity}({args});");
        number
    }

    fn add_complex(&mut self, body: &str) -> u64 {
        let number = self.next;
        self.next += 1;
        let _ = writeln!(self.buf, "#{number}={body};");
        number
    }

    fn push_usize_list(buf: &mut String, values: &[usize]) {
        buf.push('(');
        for (idx, v) in values.iter().enumerate() {
            if idx > 0 {
                buf.push(',');
            }
            let _ = write!(buf, "{v}");
        }
        buf.push(')');
    }

    fn push_real_list(buf: &mut String, values: &[f64]) {
        buf.push('(');
        for (idx, &v) in values.iter().enumerate() {
            if idx > 0 {
                buf.push(',');
            }
            push_real(buf, v);
        }
        buf.push(')');
    }

    /// Spatial curves and surface trims differ only in the control points they
    /// reference. A rational curve states inherited attributes on their own
    /// partial entities, leaving just the knot data on the knot component.
    fn spline_curve(
        &mut self,
        degree: usize,
        controls: &[u64],
        knots: &[f64],
        weights: &[f64],
        closed: bool,
    ) -> u64 {
        let (knots, multiplicities) = compress(knots);
        let number = self.next;
        self.next += 1;
        let is_poly = weights.iter().all(|w| (*w - 1.0).abs() <= f64::EPSILON);
        if is_poly {
            let _ = write!(self.buf, "#{number}=B_SPLINE_CURVE_WITH_KNOTS('',{degree},");
            push_references(&mut self.buf, controls);
            let _ = write!(self.buf, ",.UNSPECIFIED.,{},.F.,", flag(closed));
            Self::push_usize_list(&mut self.buf, &multiplicities);
            self.buf.push(',');
            Self::push_real_list(&mut self.buf, &knots);
            self.buf.push_str(",.UNSPECIFIED.);\n");
        } else {
            let _ = write!(
                self.buf,
                "#{number}=(BOUNDED_CURVE() B_SPLINE_CURVE({degree},"
            );
            push_references(&mut self.buf, controls);
            let _ = write!(
                self.buf,
                ",.UNSPECIFIED.,{},.F.) B_SPLINE_CURVE_WITH_KNOTS(",
                flag(closed)
            );
            Self::push_usize_list(&mut self.buf, &multiplicities);
            self.buf.push(',');
            Self::push_real_list(&mut self.buf, &knots);
            self.buf.push_str(
                ",.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(",
            );
            Self::push_real_list(&mut self.buf, weights);
            self.buf.push_str(") REPRESENTATION_ITEM(''));\n");
        }
        number
    }

    /// Emit a polynomial or rational `B_SPLINE_SURFACE_WITH_KNOTS` directly into `self.buf`.
    fn nurbs_surface(
        &mut self,
        surface: &cadio_model::NurbsSurface,
        scale: f64,
    ) -> Result<u64, StepError> {
        if surface.control.is_empty() || surface.control[0].is_empty() {
            return Err(StepError::Unsupported(
                "B_SPLINE_SURFACE_WITH_KNOTS: the control net is empty".to_owned(),
            ));
        }
        let rows_u = surface.control.len();
        let cols_v = surface.control[0].len();
        let mut pt_refs = Vec::with_capacity(rows_u * cols_v);
        for row in &surface.control {
            for &point in row {
                pt_refs.push(self.point(point, scale));
            }
        }
        let (knots_u, multiplicities_u) = compress(&surface.knots_u);
        let (knots_v, multiplicities_v) = compress(&surface.knots_v);
        let number = self.next;
        self.next += 1;
        let push_grid_refs = |buf: &mut String| {
            buf.push('(');
            for (u, chunk) in pt_refs.chunks(cols_v).enumerate() {
                if u > 0 {
                    buf.push(',');
                }
                push_references(buf, chunk);
            }
            buf.push(')');
        };
        if surface.is_polynomial() {
            let _ = write!(
                self.buf,
                "#{number}=B_SPLINE_SURFACE_WITH_KNOTS('',{},{},",
                surface.degree_u, surface.degree_v
            );
            push_grid_refs(&mut self.buf);
            self.buf.push_str(",.UNSPECIFIED.,.F.,.F.,.F.,");
            Self::push_usize_list(&mut self.buf, &multiplicities_u);
            self.buf.push(',');
            Self::push_usize_list(&mut self.buf, &multiplicities_v);
            self.buf.push(',');
            Self::push_real_list(&mut self.buf, &knots_u);
            self.buf.push(',');
            Self::push_real_list(&mut self.buf, &knots_v);
            self.buf.push_str(",.UNSPECIFIED.);\n");
        } else {
            let _ = write!(
                self.buf,
                "#{number}=(BOUNDED_SURFACE() B_SPLINE_SURFACE({},{},",
                surface.degree_u, surface.degree_v
            );
            push_grid_refs(&mut self.buf);
            self.buf
                .push_str(",.UNSPECIFIED.,.F.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS(");
            Self::push_usize_list(&mut self.buf, &multiplicities_u);
            self.buf.push(',');
            Self::push_usize_list(&mut self.buf, &multiplicities_v);
            self.buf.push(',');
            Self::push_real_list(&mut self.buf, &knots_u);
            self.buf.push(',');
            Self::push_real_list(&mut self.buf, &knots_v);
            self.buf.push_str(
                ",.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE((",
            );
            for (u, row) in surface.weights.iter().enumerate() {
                if u > 0 {
                    self.buf.push(',');
                }
                Self::push_real_list(&mut self.buf, row);
            }
            self.buf
                .push_str(")) REPRESENTATION_ITEM('') SURFACE());\n");
        }
        Ok(number)
    }

    fn point(&mut self, point: Point3, scale: f64) -> u64 {
        let number = self.next;
        self.next += 1;
        let _ = write!(self.buf, "#{number}=CARTESIAN_POINT('',(");
        push_real(&mut self.buf, point.x * scale);
        self.buf.push(',');
        push_real(&mut self.buf, point.y * scale);
        self.buf.push(',');
        push_real(&mut self.buf, point.z * scale);
        self.buf.push_str("));\n");
        number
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
        Ok(self.add_fmt(
            "AXIS2_PLACEMENT_3D",
            format_args!("'',#{point},#{axis_ref},#{x_ref}"),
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
        Ok(self.add_fmt("AXIS1_PLACEMENT", format_args!("'',#{point},#{axis_ref}")))
    }

    /// A point in a parameter plane, which the file states with two coordinates.
    fn point2(&mut self, point: Point2) -> u64 {
        let number = self.next;
        self.next += 1;
        let _ = write!(self.buf, "#{number}=CARTESIAN_POINT('',(");
        push_real(&mut self.buf, point.x);
        self.buf.push(',');
        push_real(&mut self.buf, point.y);
        self.buf.push_str("));\n");
        number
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
        let number = self.next;
        self.next += 1;
        let _ = write!(self.buf, "#{number}=DIRECTION('',(");
        push_real(&mut self.buf, direction.x / length);
        self.buf.push(',');
        push_real(&mut self.buf, direction.y / length);
        self.buf.push_str("));\n");
        Ok(number)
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
        Ok(self.add_fmt("AXIS2_PLACEMENT_2D", format_args!("'',#{point},#{x_ref}")))
    }

    /// A circle or ellipse run between two parameters of its own, with the direction it runs.
    ///
    /// STEP's basis curve begins at parameter zero, so an arc that starts elsewhere states its
    /// start and its end as trims rather than by turning the placement, which would turn the curve.
    fn trimmed_curve(&mut self, basis: u64, start: f64, span: f64) -> u64 {
        // The trims are the run's start and end in the basis curve's own parameter: a clockwise
        // span ends *below* its start, and `.F.` says the run goes against the basis direction.
        let (low, high, sense) = (start, start + span, span >= 0.0);
        let number = self.next;
        self.next += 1;
        let _ = write!(
            self.buf,
            "#{number}=TRIMMED_CURVE('',#{basis},(PARAMETER_VALUE("
        );
        push_real(&mut self.buf, low);
        self.buf.push_str(")),(PARAMETER_VALUE(");
        push_real(&mut self.buf, high);
        let _ = writeln!(self.buf, ")),{},.PARAMETER.);", flag(sense));
        number
    }

    /// The 2D parametric context every pcurve's representation hangs from.
    fn context2(&mut self) -> u64 {
        self.add_complex(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(2)\
             PARAMETRIC_REPRESENTATION_CONTEXT()\
             REPRESENTATION_CONTEXT('',''))",
        )
    }

    /// A complex instance: several partial entities under one name, which is how STEP states
    /// radicals (a rational B-spline) and a context that is a parametric 2D one.
    fn add_complex_parts(&mut self, parts: &[(&str, String)]) -> u64 {
        let number = self.next;
        self.next += 1;
        let _ = write!(self.buf, "#{number}=(");
        for (name, arguments) in parts {
            let _ = write!(self.buf, "{name}({arguments})");
        }
        self.buf.push_str(");\n");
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
        let number = self.next;
        self.next += 1;
        let _ = write!(self.buf, "#{number}=DIRECTION('',(");
        push_real(&mut self.buf, direction.x);
        self.buf.push(',');
        push_real(&mut self.buf, direction.y);
        self.buf.push(',');
        push_real(&mut self.buf, direction.z);
        self.buf.push_str("));\n");
        Ok(number)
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
        Ok(self.add_fmt(
            "AXIS2_PLACEMENT_3D",
            format_args!("'',#{point},#{axis_ref},#{x_ref}"),
        ))
    }
}
