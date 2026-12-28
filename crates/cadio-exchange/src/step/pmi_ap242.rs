//! Extended ISO 10303-242 (STEP AP242) semantic MBD/PMI codec.
//!
//! Emits and parses full semantic MBD/PMI models ([`cadio_model::PmiModel`]) covering:
//! - `DATUM_FEATURE`, `DATUM`, `DATUM_REFERENCE_COMPARTMENT`, and `DATUM_SYSTEM` (preserving
//!   primary/secondary/tertiary precedence and per-datum `MMC`/`LMC` modifiers),
//! - All 8 core `GEOMETRIC_TOLERANCE` subtypes (`FLATNESS_TOLERANCE`, `CYLINDRICITY_TOLERANCE`,
//!   `PARALLELISM_TOLERANCE`, `PERPENDICULARITY_TOLERANCE`, `CONCENTRICITY_TOLERANCE`,
//!   `POSITION_TOLERANCE`, `CIRCULAR_RUNOUT_TOLERANCE`, `TOTAL_RUNOUT_TOLERANCE`,
//!   `SURFACE_PROFILE_TOLERANCE`),
//! - Complex `GEOMETRIC_TOLERANCE_WITH_MODIFIERS` (`MAXIMUM_MATERIAL_REQUIREMENT`,
//!   `LEAST_MATERIAL_REQUIREMENT`, `DIAMETER`) and `UNEQUALLY_DISPOSED_GEOMETRIC_TOLERANCE`,
//! - Unit-safe tolerance scaling and lossless target anchor / standard tag round-tripping.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cadio_model::{
    Axis, Body, DatumFeature, DatumGeometryKind, DatumRefEntry, EntityId, FaceSelector,
    MaterialCondition, PmiAnchor, PmiModel, PmiStandard, SemanticFeatureControlFrame,
    SemanticGdtKind, SolidBoundary, SurfaceDef, SurfaceKindFilter, Unit,
};

use super::pmi::{emit_unit_entities, named_item};
use super::syntax::{arguments_of, inside, measure_value_of, named, reference_of, references_of};
use super::{
    DESCRIPTION_TOLERANCE, DESCRIPTION_UNIT, Entities, Part21, StepError, StepImportReport,
    emit_body_brep, millimetres_per, product, read_step_text, real, references, unquoted,
};

/// Parsed AP242 datum reference compartment (`DATUM_REFERENCE_COMPARTMENT`).
#[derive(Clone, Debug)]
pub(super) struct ParsedDatumCompartment {
    pub(super) label: String,
    pub(super) datum_refs: Vec<u64>,
    pub(super) modifier: MaterialCondition,
}

/// Parsed AP242 datum system (`DATUM_SYSTEM`).
#[derive(Clone, Debug)]
pub(super) struct ParsedDatumSystem {
    pub(super) standard: Option<PmiStandard>,
    pub(super) constituents: Vec<u64>,
}

/// Parsed AP242 semantic geometric tolerance entity (simple or complex instance).
#[derive(Clone, Debug)]
pub(super) struct ParsedAp242Tolerance {
    pub(super) characteristic: SemanticGdtKind,
    pub(super) id: String,
    pub(super) description: String,
    pub(super) magnitude_ref: u64,
    pub(super) aspect_ref: u64,
    pub(super) datum_system_refs: Vec<u64>,
    pub(super) material_condition: MaterialCondition,
    pub(super) diameter_zone: bool,
    pub(super) unequal_outer_ref: Option<u64>,
}

/// Per-file AP242 semantic PMI entity graph collected during Part 21 parsing.
#[derive(Default)]
pub(super) struct Ap242PmiStore {
    pub(super) compartments: BTreeMap<u64, ParsedDatumCompartment>,
    pub(super) datum_systems: BTreeMap<u64, ParsedDatumSystem>,
    pub(super) tolerances: Vec<ParsedAp242Tolerance>,
}

/// Parsed AP242 semantic PMI model paired with external cross-body anchor provenance.
///
/// Anchors marked `external=1` belong to another body referenced by a single-part STEP export;
/// their `body_id` and `face_id` are never rebound to the imported part's topology.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedStepPmi {
    pub pmi: PmiModel,
    pub external_datum_ids: BTreeSet<String>,
    pub external_frame_ids: BTreeSet<String>,
}

impl ImportedStepPmi {
    /// Rebind all local (non-external) datum and frame anchors to `new_body_id`, and isolate all
    /// external cross-body anchors into the `"external:"` namespace (without double-prefixing) so
    /// an imported external anchor can never silently bind onto either `new_body_id` or any
    /// pre-existing unrelated body in the destination session.
    pub fn rebind_local_body(&mut self, new_body_id: &str) {
        let isolate_external = |body_id: &mut String| {
            if !body_id.starts_with("external:") {
                *body_id = format!("external:{body_id}");
            }
        };
        for datum in &mut self.pmi.datums {
            if !self.external_datum_ids.contains(&datum.id) {
                datum.anchor.body_id = new_body_id.to_owned();
            } else {
                isolate_external(&mut datum.anchor.body_id);
            }
        }
        for frame in &mut self.pmi.frames {
            if !self.external_frame_ids.contains(&frame.id) {
                frame.target.body_id = new_body_id.to_owned();
            } else {
                isolate_external(&mut frame.target.body_id);
            }
        }
    }
}

/// Write a body with full semantic ISO 10303-242 MBD/PMI annotations as STEP to `path`.
pub fn write_step_with_semantic_pmi(
    path: &Path,
    body: &Body,
    document_unit: Unit,
    file_unit: Unit,
    pmi: &PmiModel,
) -> Result<(), StepError> {
    let text = step_text_with_semantic_pmi(body, document_unit, file_unit, pmi)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Write a single body with full semantic ISO 10303-242 MBD/PMI annotations as STEP to `path`,
/// scoping face-ordinal rebinding (`face_ord=S:F`) strictly to anchors belonging to
/// `exported_body_id` and marking cross-body anchors `external=1`.
pub fn write_step_with_semantic_pmi_for_body(
    path: &Path,
    body: &Body,
    exported_body_id: &str,
    document_unit: Unit,
    file_unit: Unit,
    pmi: &PmiModel,
) -> Result<(), StepError> {
    let text = step_text_with_semantic_pmi_for_body(
        body,
        exported_body_id,
        document_unit,
        file_unit,
        pmi,
    )?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Render a body with full semantic ISO 10303-242 MBD/PMI annotations as a Part 21 STEP string.
pub fn step_text_with_semantic_pmi(
    body: &Body,
    document_unit: Unit,
    file_unit: Unit,
    pmi: &PmiModel,
) -> Result<String, StepError> {
    // Only infer an owner body ID when every PMI anchor unambiguously targets one body;
    // multi-body PMI models must use `step_text_with_semantic_pmi_for_body` so cross-body
    // anchors are never bound to the wrong body's face ordinals.
    let distinct: BTreeSet<&str> = pmi
        .datums
        .iter()
        .map(|d| d.anchor.body_id.as_str())
        .chain(pmi.frames.iter().map(|f| f.target.body_id.as_str()))
        .collect();
    let inferred_owner = if distinct.len() == 1 {
        distinct.into_iter().next()
    } else {
        None
    };
    step_text_with_semantic_pmi_scoped(body, inferred_owner, document_unit, file_unit, pmi)
}

/// Render a single body with full semantic ISO 10303-242 MBD/PMI annotations as a Part 21 STEP
/// string, scoping `face_ord=S:F` rebinding strictly to anchors on `exported_body_id`.
pub fn step_text_with_semantic_pmi_for_body(
    body: &Body,
    exported_body_id: &str,
    document_unit: Unit,
    file_unit: Unit,
    pmi: &PmiModel,
) -> Result<String, StepError> {
    step_text_with_semantic_pmi_scoped(body, Some(exported_body_id), document_unit, file_unit, pmi)
}

fn step_text_with_semantic_pmi_scoped(
    body: &Body,
    exported_body_id: Option<&str>,
    document_unit: Unit,
    file_unit: Unit,
    pmi: &PmiModel,
) -> Result<String, StepError> {
    pmi.validate()
        .map_err(|err| StepError::Unsupported(err.to_string()))?;
    if body.shells.is_empty() {
        return Err(StepError::Unsupported(
            "a body with no shell states no solid".to_owned(),
        ));
    }

    let geom_scale = millimetres_per(document_unit) / millimetres_per(file_unit);
    let pmi_mm_to_file = 1.0 / millimetres_per(file_unit);
    let mut entities = Entities::new();

    let application = entities.add("APPLICATION_CONTEXT", "'automotive design'".to_owned());
    let prod_ctx = entities.add("PRODUCT_CONTEXT", format!("'',#{application},'mechanical'"));
    let unit_ref = emit_unit_entities(&mut entities, file_unit);

    let solids = emit_body_brep(&mut entities, body, geom_scale)?;
    let shape = product::part_shape(&mut entities, application, prod_ctx, unit_ref, &solids);
    if !pmi.is_empty() {
        let face_ordinals = body_face_ordinals(body);
        emit_semantic_pmi_entities(
            &mut entities,
            shape,
            unit_ref,
            geom_scale,
            pmi_mm_to_file,
            pmi,
            exported_body_id,
            &face_ordinals,
        )?;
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
        "FILE_DESCRIPTION(('Cadio STEP AP242 semantic PMI subset: {faces}; \
         {DESCRIPTION_UNIT}{}{DESCRIPTION_TOLERANCE}{},{},{}'),'2;1');\n",
        document_unit.as_str(),
        body.tolerance.linear(),
        body.tolerance.angular(),
        body.tolerance.resolution()
    ));
    text.push_str("FILE_NAME('cadio_ap242.step','',(''),(''),'cadio','cadio-exchange','');\n");
    text.push_str("FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));\n");
    text.push_str("ENDSEC;\nDATA;\n");
    for line in &entities.lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(text)
}

/// Read STEP AP242 file into a `Body`, Stage 3 [`StepImportReport`], and full semantic [`PmiModel`].
pub fn read_step_with_semantic_pmi(
    path: &Path,
) -> Result<(Body, StepImportReport, PmiModel), StepError> {
    let text = read_step_text(path)?;
    parse_step_with_semantic_pmi(&text)
}

/// Read STEP AP242 file converted to `target_unit` with full semantic [`PmiModel`].
pub fn read_step_with_semantic_pmi_as(
    path: &Path,
    target_unit: Unit,
) -> Result<(Body, StepImportReport, PmiModel), StepError> {
    let text = read_step_text(path)?;
    parse_step_with_semantic_pmi_as(&text, target_unit)
}

/// Parse STEP AP242 text into a `Body`, Stage 3 [`StepImportReport`], and full semantic
/// [`ImportedStepPmi`] carrying external cross-body anchor provenance.
pub fn parse_step_with_imported_pmi(
    text: &str,
) -> Result<(Body, StepImportReport, ImportedStepPmi), StepError> {
    let part = Part21::parse(text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    build_imported_pmi_result(&part, unit)
}

/// Parse STEP AP242 text into a `Body`, Stage 3 [`StepImportReport`], and full semantic [`PmiModel`].
pub fn parse_step_with_semantic_pmi(
    text: &str,
) -> Result<(Body, StepImportReport, PmiModel), StepError> {
    let (body, report, imported) = parse_step_with_imported_pmi(text)?;
    Ok((body, report, imported.pmi))
}

/// Parse STEP AP242 text into `target_unit` with full semantic [`PmiModel`].
pub fn parse_step_with_semantic_pmi_as(
    text: &str,
    target_unit: Unit,
) -> Result<(Body, StepImportReport, PmiModel), StepError> {
    let part = Part21::parse(text)?;
    let (body, report, imported) = build_imported_pmi_result(&part, target_unit)?;
    Ok((body, report, imported.pmi))
}

fn build_imported_pmi_result(
    part: &Part21,
    target_unit: Unit,
) -> Result<(Body, StepImportReport, ImportedStepPmi), StepError> {
    let (body, diagnostic) = part.build_with_diagnostic(target_unit)?;
    let coord_scale = part.length_unit()? / millimetres_per(target_unit);
    let imported = extract_imported_pmi(part, &body, coord_scale)?;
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
        imported,
    ))
}

fn step_escape(raw: &str) -> String {
    raw.replace('\'', "''")
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    let bytes = hex.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn encode_axis_byte(axis: Axis) -> u8 {
    match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

fn decode_axis_byte(b: u8) -> Option<Axis> {
    match b {
        0 => Some(Axis::X),
        1 => Some(Axis::Y),
        2 => Some(Axis::Z),
        _ => None,
    }
}

fn encode_surface_kind_byte(surface: SurfaceKindFilter) -> u8 {
    match surface {
        SurfaceKindFilter::Plane => 0,
        SurfaceKindFilter::Cylinder => 1,
        SurfaceKindFilter::Cone => 2,
        SurfaceKindFilter::Sphere => 3,
        SurfaceKindFilter::Torus => 4,
        SurfaceKindFilter::Nurbs => 5,
    }
}

fn decode_surface_kind_byte(b: u8) -> Option<SurfaceKindFilter> {
    match b {
        0 => Some(SurfaceKindFilter::Plane),
        1 => Some(SurfaceKindFilter::Cylinder),
        2 => Some(SurfaceKindFilter::Cone),
        3 => Some(SurfaceKindFilter::Sphere),
        4 => Some(SurfaceKindFilter::Torus),
        5 => Some(SurfaceKindFilter::Nurbs),
        _ => None,
    }
}

fn encode_face_selector_bytes(sel: &FaceSelector, coord_scale: f64, out: &mut Vec<u8>) {
    match sel {
        FaceSelector::All => out.push(0),
        FaceSelector::Top => out.push(1),
        FaceSelector::Bottom => out.push(2),
        FaceSelector::Front => out.push(3),
        FaceSelector::Back => out.push(4),
        FaceSelector::Left => out.push(5),
        FaceSelector::Right => out.push(6),
        FaceSelector::Sides => out.push(7),
        FaceSelector::MaxAxis { axis } => {
            out.push(8);
            out.push(encode_axis_byte(*axis));
        }
        FaceSelector::MinAxis { axis } => {
            out.push(9);
            out.push(encode_axis_byte(*axis));
        }
        FaceSelector::CoordGt { axis, value } => {
            out.push(10);
            out.push(encode_axis_byte(*axis));
            out.extend_from_slice(&(value * coord_scale).to_bits().to_le_bytes());
        }
        FaceSelector::CoordLt { axis, value } => {
            out.push(11);
            out.push(encode_axis_byte(*axis));
            out.extend_from_slice(&(value * coord_scale).to_bits().to_le_bytes());
        }
        FaceSelector::SurfaceKind { surface } => {
            out.push(12);
            out.push(encode_surface_kind_byte(*surface));
        }
        FaceSelector::Bore => out.push(13),
        FaceSelector::Boss => out.push(14),
        FaceSelector::CreatedBy { feature } => {
            out.push(15);
            let bytes = feature.as_bytes();
            let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&bytes[..len as usize]);
        }
        FaceSelector::And { selectors } => {
            out.push(16);
            let len = u32::try_from(selectors.len()).unwrap_or(u32::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            for child in selectors.iter().take(len as usize) {
                encode_face_selector_bytes(child, coord_scale, out);
            }
        }
        FaceSelector::Or { selectors } => {
            out.push(17);
            let len = u32::try_from(selectors.len()).unwrap_or(u32::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            for child in selectors.iter().take(len as usize) {
                encode_face_selector_bytes(child, coord_scale, out);
            }
        }
        FaceSelector::Not { selector } => {
            out.push(18);
            encode_face_selector_bytes(selector, coord_scale, out);
        }
    }
}

fn decode_face_selector_bytes(
    bytes: &[u8],
    pos: &mut usize,
    depth: usize,
    coord_scale: f64,
) -> Option<FaceSelector> {
    if depth > 32 {
        return None;
    }
    let tag = *bytes.get(*pos)?;
    *pos += 1;
    let take_u32 = |p: &mut usize| -> Option<u32> {
        let slice = bytes.get(*p..*p + 4)?;
        *p += 4;
        Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };
    let take_f64 = |p: &mut usize| -> Option<f64> {
        let slice = bytes.get(*p..*p + 8)?;
        *p += 8;
        let bits = u64::from_le_bytes([
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ]);
        let val = f64::from_bits(bits);
        val.is_finite().then_some(val)
    };
    match tag {
        0 => Some(FaceSelector::All),
        1 => Some(FaceSelector::Top),
        2 => Some(FaceSelector::Bottom),
        3 => Some(FaceSelector::Front),
        4 => Some(FaceSelector::Back),
        5 => Some(FaceSelector::Left),
        6 => Some(FaceSelector::Right),
        7 => Some(FaceSelector::Sides),
        8 => {
            let axis = decode_axis_byte(*bytes.get(*pos)?)?;
            *pos += 1;
            Some(FaceSelector::MaxAxis { axis })
        }
        9 => {
            let axis = decode_axis_byte(*bytes.get(*pos)?)?;
            *pos += 1;
            Some(FaceSelector::MinAxis { axis })
        }
        10 => {
            let axis = decode_axis_byte(*bytes.get(*pos)?)?;
            *pos += 1;
            let value = take_f64(pos)? * coord_scale;
            value
                .is_finite()
                .then_some(FaceSelector::CoordGt { axis, value })
        }
        11 => {
            let axis = decode_axis_byte(*bytes.get(*pos)?)?;
            *pos += 1;
            let value = take_f64(pos)? * coord_scale;
            value
                .is_finite()
                .then_some(FaceSelector::CoordLt { axis, value })
        }
        12 => {
            let surface = decode_surface_kind_byte(*bytes.get(*pos)?)?;
            *pos += 1;
            Some(FaceSelector::SurfaceKind { surface })
        }
        13 => Some(FaceSelector::Bore),
        14 => Some(FaceSelector::Boss),
        15 => {
            let len = usize::try_from(take_u32(pos)?).ok()?;
            let slice = bytes.get(*pos..*pos + len)?;
            *pos += len;
            let feature = std::str::from_utf8(slice).ok()?.to_owned();
            Some(FaceSelector::CreatedBy { feature })
        }
        16 => {
            let count = usize::try_from(take_u32(pos)?).ok()?;
            if count > 256 {
                return None;
            }
            let mut selectors = Vec::with_capacity(count);
            for _ in 0..count {
                selectors.push(decode_face_selector_bytes(
                    bytes,
                    pos,
                    depth + 1,
                    coord_scale,
                )?);
            }
            Some(FaceSelector::And { selectors })
        }
        17 => {
            let count = usize::try_from(take_u32(pos)?).ok()?;
            if count > 256 {
                return None;
            }
            let mut selectors = Vec::with_capacity(count);
            for _ in 0..count {
                selectors.push(decode_face_selector_bytes(
                    bytes,
                    pos,
                    depth + 1,
                    coord_scale,
                )?);
            }
            Some(FaceSelector::Or { selectors })
        }
        18 => {
            let inner = decode_face_selector_bytes(bytes, pos, depth + 1, coord_scale)?;
            Some(FaceSelector::Not {
                selector: Box::new(inner),
            })
        }
        _ => None,
    }
}

/// Compute the `(reconstructed_shell_idx, face_idx)` ordinal map for every face in `body`,
/// matching the exact shell order emitted by `emit_body_brep` (outer shell followed by its
/// voids) and rebuilt by `Part21::build_with_diagnostic`.
fn body_face_ordinals(body: &Body) -> BTreeMap<u64, (usize, usize)> {
    let mut outers: Vec<(Option<EntityId>, usize)> = Vec::new();
    let mut voids_by_owner: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (idx, shell) in body.shells.iter().enumerate() {
        match shell.boundary {
            Some(SolidBoundary::Void(owner)) => {
                voids_by_owner.entry(owner).or_default().push(idx);
            }
            Some(SolidBoundary::Outer(owner)) => outers.push((Some(owner), idx)),
            None => outers.push((None, idx)),
        }
    }
    let mut shell_order = Vec::with_capacity(body.shells.len());
    for (owner, s_idx) in outers {
        shell_order.push(s_idx);
        if let Some(id) = owner
            && let Some(vs) = voids_by_owner.remove(&id)
        {
            shell_order.extend(vs);
        }
    }
    for vs in voids_by_owner.into_values() {
        shell_order.extend(vs);
    }

    let mut ordinals = BTreeMap::new();
    for (reconstructed_shell_idx, orig_shell_idx) in shell_order.into_iter().enumerate() {
        for (face_idx, face) in body.shells[orig_shell_idx].faces.iter().enumerate() {
            ordinals.insert(face.id.value(), (reconstructed_shell_idx, face_idx));
        }
    }
    ordinals
}

fn parse_face_anchor_id(anchor_id: &str) -> Option<u64> {
    anchor_id
        .trim()
        .strip_prefix("face:")?
        .trim()
        .parse::<u64>()
        .ok()
}

fn encode_anchor_tag(
    anchor: &PmiAnchor,
    exported_body_id: Option<&str>,
    face_ordinals: &BTreeMap<u64, (usize, usize)>,
    coord_scale: f64,
) -> String {
    let belongs_to_exported = exported_body_id.is_some_and(|id| anchor.body_id == id);
    let mut parts = vec![format!("body={}", step_escape(&anchor.body_id))];
    let effective_fid = anchor
        .face_id
        .or_else(|| anchor.anchor_id.as_deref().and_then(parse_face_anchor_id));
    if let Some(fid) = anchor.face_id {
        parts.push(format!("face={fid}"));
    }
    if belongs_to_exported
        && let Some(fid) = effective_fid
        && let Some(&(s_idx, f_idx)) = face_ordinals.get(&fid)
    {
        parts.push(format!("face_ord={s_idx}:{f_idx}"));
    }
    if exported_body_id.is_some() && !belongs_to_exported {
        parts.push("external=1".to_owned());
    }
    if let Some(aid) = anchor.anchor_id.as_deref() {
        parts.push(format!("anchor={}", step_escape(aid)));
    }
    if let Some(sel) = anchor.selector.as_ref() {
        let mut raw = Vec::new();
        encode_face_selector_bytes(sel, coord_scale, &mut raw);
        parts.push(format!("selhex={}", encode_hex(&raw)));
    }
    parts.join(";")
}

fn decode_anchor_tag(
    tag: &str,
    fallback_body: &str,
    body: &Body,
    coord_scale: f64,
) -> (PmiAnchor, bool) {
    let mut body_id = if fallback_body.is_empty() {
        "part".to_owned()
    } else {
        fallback_body.to_owned()
    };
    let mut face_id = None;
    let mut face_ord: Option<(usize, usize)> = None;
    let mut is_external = false;
    let mut anchor_id = None;
    let mut selector: Option<FaceSelector> = None;
    let mut matched_kv = false;

    for piece in tag.split(';') {
        if let Some((k, v)) = piece.split_once('=') {
            match k.trim() {
                "body" if !v.trim().is_empty() => {
                    body_id = v.trim().to_owned();
                    matched_kv = true;
                }
                "face" => {
                    if let Ok(id) = v.trim().parse::<u64>() {
                        face_id = Some(id);
                        matched_kv = true;
                    }
                }
                "face_ord" => {
                    if let Some((s_str, f_str)) = v.trim().split_once(':')
                        && let (Ok(s_idx), Ok(f_idx)) =
                            (s_str.parse::<usize>(), f_str.parse::<usize>())
                    {
                        face_ord = Some((s_idx, f_idx));
                        matched_kv = true;
                    }
                }
                "external" => {
                    is_external = v.trim() == "1" || v.trim().eq_ignore_ascii_case("true");
                    matched_kv = true;
                }
                "anchor" if !v.trim().is_empty() => {
                    anchor_id = Some(v.trim().to_owned());
                    matched_kv = true;
                }
                "selhex" if !v.trim().is_empty() => {
                    if let Some(raw) = decode_hex(v.trim()) {
                        let mut pos = 0usize;
                        if let Some(parsed) =
                            decode_face_selector_bytes(&raw, &mut pos, 0, coord_scale)
                            && pos == raw.len()
                        {
                            selector = Some(parsed);
                            matched_kv = true;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if !is_external
        && let Some((s_idx, f_idx)) = face_ord
        && let Some(rebuilt_id) = body
            .shells
            .get(s_idx)
            .and_then(|shell| shell.faces.get(f_idx))
            .map(|face| face.id.value())
    {
        let parsed_anchor_fid = anchor_id.as_deref().and_then(parse_face_anchor_id);
        if face_id.is_some() {
            if parsed_anchor_fid == face_id {
                anchor_id = Some(format!("face:{rebuilt_id}"));
            }
            face_id = Some(rebuilt_id);
        } else if parsed_anchor_fid.is_some() {
            anchor_id = Some(format!("face:{rebuilt_id}"));
        } else {
            face_id = Some(rebuilt_id);
        }
    }

    if !matched_kv {
        if let Some(rest) = tag.strip_prefix("face:")
            && let Ok(idx) = rest.trim().parse::<u64>()
        {
            face_id = Some(idx);
        } else if let Some(rest) = tag.strip_prefix("product:") {
            body_id = rest.trim().to_owned();
            anchor_id = Some("unassociated".to_owned());
        } else if !tag.trim().is_empty() {
            anchor_id = Some(tag.trim().to_owned());
        }
    }

    if face_id.is_none() && anchor_id.is_none() && selector.is_none() {
        anchor_id = Some("unassociated".to_owned());
    }

    (
        PmiAnchor {
            body_id,
            face_id,
            anchor_id,
            selector,
        },
        is_external,
    )
}

fn decode_datum_kind(tag: &str) -> DatumGeometryKind {
    for piece in tag.split(';') {
        if let Some((k, v)) = piece.split_once('=')
            && k.trim() == "kind"
            && let Some(kind) = DatumGeometryKind::parse(v)
        {
            return kind;
        }
    }
    DatumGeometryKind::Plane
}

fn modifier_token(modifier: MaterialCondition) -> Option<&'static str> {
    match modifier {
        MaterialCondition::Rfs => None,
        MaterialCondition::Mmc => Some(".MAXIMUM_MATERIAL_REQUIREMENT."),
        MaterialCondition::Lmc => Some(".LEAST_MATERIAL_REQUIREMENT."),
    }
}

fn subtype_entity_name(kind: SemanticGdtKind) -> &'static str {
    match kind {
        SemanticGdtKind::Flatness => "FLATNESS_TOLERANCE",
        SemanticGdtKind::Cylindricity => "CYLINDRICITY_TOLERANCE",
        SemanticGdtKind::Parallelism => "PARALLELISM_TOLERANCE",
        SemanticGdtKind::Perpendicularity => "PERPENDICULARITY_TOLERANCE",
        SemanticGdtKind::Concentricity => "CONCENTRICITY_TOLERANCE",
        SemanticGdtKind::Position => "POSITION_TOLERANCE",
        SemanticGdtKind::Runout { total: false } => "CIRCULAR_RUNOUT_TOLERANCE",
        SemanticGdtKind::Runout { total: true } => "TOTAL_RUNOUT_TOLERANCE",
        SemanticGdtKind::ProfileOfSurface { .. } => "SURFACE_PROFILE_TOLERANCE",
    }
}

fn characteristic_from_entity_name(entity: &str) -> Option<SemanticGdtKind> {
    match entity {
        "FLATNESS_TOLERANCE" => Some(SemanticGdtKind::Flatness),
        "CYLINDRICITY_TOLERANCE" => Some(SemanticGdtKind::Cylindricity),
        "PARALLELISM_TOLERANCE" => Some(SemanticGdtKind::Parallelism),
        "PERPENDICULARITY_TOLERANCE" => Some(SemanticGdtKind::Perpendicularity),
        "CONCENTRICITY_TOLERANCE" => Some(SemanticGdtKind::Concentricity),
        "POSITION_TOLERANCE" => Some(SemanticGdtKind::Position),
        "CIRCULAR_RUNOUT_TOLERANCE" => Some(SemanticGdtKind::Runout { total: false }),
        "TOTAL_RUNOUT_TOLERANCE" => Some(SemanticGdtKind::Runout { total: true }),
        "SURFACE_PROFILE_TOLERANCE" => Some(SemanticGdtKind::ProfileOfSurface {
            bilateral: true,
            unequal_outer_mm: None,
        }),
        _ => None,
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal AP242 emitter receives unit scales and body-scoped ordinal table directly"
)]
pub(super) fn emit_semantic_pmi_entities(
    entities: &mut Entities,
    pds: u64,
    unit_ref: u64,
    geom_scale: f64,
    pmi_mm_to_file: f64,
    pmi: &PmiModel,
    exported_body_id: Option<&str>,
    face_ordinals: &BTreeMap<u64, (usize, usize)>,
) -> Result<(), StepError> {
    let mut datum_refs: BTreeMap<char, u64> = BTreeMap::new();
    for datum in &pmi.datums {
        datum
            .validate()
            .map_err(|err| StepError::Unsupported(err.to_string()))?;
        let d_id = step_escape(&datum.id);
        let desc = format!(
            "{};kind={}",
            encode_anchor_tag(&datum.anchor, exported_body_id, face_ordinals, geom_scale),
            datum.datum_kind.as_str()
        );
        entities.add("DATUM_FEATURE", format!("'{d_id}','{desc}',#{pds},.T."));
        let d_ref = entities.add(
            "DATUM",
            format!("'{d_id}','{desc}',#{pds},.F.,'{}'", datum.label),
        );
        datum_refs.insert(datum.label, d_ref);
    }

    for frame in &pmi.frames {
        frame
            .validate()
            .map_err(|err| StepError::Unsupported(err.to_string()))?;
        let f_id = step_escape(&frame.id);
        let target_tag =
            encode_anchor_tag(&frame.target, exported_body_id, face_ordinals, geom_scale);
        let aspect = entities.add("SHAPE_ASPECT", format!("'{target_tag}','',#{pds},.T."));

        let scaled_tol = frame.tolerance_mm * pmi_mm_to_file;
        let mag = entities.add(
            "LENGTH_MEASURE_WITH_UNIT",
            format!("LENGTH_MEASURE({}),#{unit_ref}", real(scaled_tol)),
        );
        entities.add(
            "VALUE_REPRESENTATION_ITEM",
            format!("'{f_id}',LENGTH_MEASURE({})", real(scaled_tol)),
        );

        let datum_system_ref = if frame.datum_frame.is_empty() {
            None
        } else {
            let mut comp_ids = Vec::with_capacity(frame.datum_frame.len());
            for entry in &frame.datum_frame {
                let Some(&d_ref) = datum_refs.get(&entry.label) else {
                    return Err(StepError::Unsupported(format!(
                        "AP242 PMI frame `{}` references unknown datum `{}`",
                        frame.id, entry.label
                    )));
                };
                let mods = match modifier_token(entry.modifier) {
                    Some(tok) => format!("({tok})"),
                    None => "()".to_owned(),
                };
                let comp_id = entities.add(
                    "DATUM_REFERENCE_COMPARTMENT",
                    format!(
                        "'{}','{}',#{pds},.F.,(#{d_ref}),{mods}",
                        entry.label,
                        entry.modifier.as_str()
                    ),
                );
                comp_ids.push(comp_id);
            }
            let sys_id = entities.add(
                "DATUM_SYSTEM",
                format!(
                    "'{f_id}_drf','std={}',#{pds},.F.,{}",
                    frame.standard.as_str(),
                    references(&comp_ids)
                ),
            );
            Some(sys_id)
        };

        let mut meta = vec![format!("std={}", frame.standard.as_str())];
        if frame.diameter_zone {
            meta.push("zone=diameter".to_owned());
        }
        if let SemanticGdtKind::ProfileOfSurface { bilateral, .. } = frame.characteristic {
            meta.push(format!("bilateral={bilateral}"));
        }
        let desc = meta.join(";");

        let mut mod_tokens: Vec<&'static str> = Vec::new();
        if let Some(tok) = modifier_token(frame.material_condition) {
            mod_tokens.push(tok);
        }
        if frame.diameter_zone {
            mod_tokens.push(".DIAMETER.");
        }

        let unequal_ref = match frame.characteristic {
            SemanticGdtKind::ProfileOfSurface {
                unequal_outer_mm: Some(outer),
                ..
            } => {
                let scaled_outer = outer * pmi_mm_to_file;
                Some(entities.add(
                    "LENGTH_MEASURE_WITH_UNIT",
                    format!("LENGTH_MEASURE({}),#{unit_ref}", real(scaled_outer)),
                ))
            }
            _ => None,
        };

        let subtype = subtype_entity_name(frame.characteristic);
        if datum_system_ref.is_some() || !mod_tokens.is_empty() || unequal_ref.is_some() {
            let mut parts: Vec<(&str, String)> = vec![(
                "GEOMETRIC_TOLERANCE",
                format!("'{f_id}','{desc}',#{mag},#{aspect}"),
            )];
            if let Some(ds) = datum_system_ref {
                parts.push((
                    "GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE",
                    format!("(#{ds})"),
                ));
            }
            if !mod_tokens.is_empty() {
                parts.push((
                    "GEOMETRIC_TOLERANCE_WITH_MODIFIERS",
                    format!("({})", mod_tokens.join(",")),
                ));
            }
            if let Some(uz_ref) = unequal_ref {
                parts.push((
                    "UNEQUALLY_DISPOSED_GEOMETRIC_TOLERANCE",
                    format!("#{uz_ref}"),
                ));
            }
            parts.push((subtype, String::new()));
            entities.add_complex_parts(&parts);
        } else {
            entities.add(subtype, format!("'{f_id}','{desc}',#{mag},#{aspect}"));
        }
    }
    Ok(())
}

/// Try parsing an AP242 semantic PMI simple entity. Returns `Ok(true)` if handled.
pub(super) fn parse_ap242_pmi_simple(
    part: &mut Part21,
    number: u64,
    entity: &str,
    arguments: &str,
    line: usize,
) -> Result<bool, StepError> {
    let malformed = |what: String| StepError::Malformed { line, what };
    match entity {
        "DATUM_REFERENCE_COMPARTMENT" => {
            let items = named(arguments, 4).map_err(malformed)?;
            let label = unquoted(named_item(arguments));
            let mod_desc = unquoted(items[0]);
            let datum_refs = if items.len() >= 4 && items[3].trim().starts_with('(') {
                references_of(items[3]).map_err(malformed)?
            } else {
                Vec::new()
            };
            let mut modifier =
                MaterialCondition::parse(&mod_desc).unwrap_or(MaterialCondition::Rfs);
            if let Some(mod_arg) = items.get(4) {
                let parsed_mods = parse_modifier_list(mod_arg);
                if let Some(m) = parsed_mods.0 {
                    modifier = m;
                }
            }
            part.ap242_pmi.compartments.insert(
                number,
                ParsedDatumCompartment {
                    label,
                    datum_refs,
                    modifier,
                },
            );
            Ok(true)
        }
        "DATUM_SYSTEM" => {
            let items = named(arguments, 4).map_err(malformed)?;
            let desc = unquoted(items[0]);
            let constituents = references_of(items[3]).map_err(malformed)?;
            let standard = parse_standard_from_desc(&desc);
            part.ap242_pmi.datum_systems.insert(
                number,
                ParsedDatumSystem {
                    standard,
                    constituents,
                },
            );
            Ok(true)
        }
        "CYLINDRICITY_TOLERANCE"
        | "CONCENTRICITY_TOLERANCE"
        | "CIRCULAR_RUNOUT_TOLERANCE"
        | "TOTAL_RUNOUT_TOLERANCE"
        | "SURFACE_PROFILE_TOLERANCE" => {
            let Some(characteristic) = characteristic_from_entity_name(entity) else {
                return Ok(false);
            };
            let parsed = parse_simple_ap242_tolerance(characteristic, arguments, line)?;
            part.ap242_pmi.tolerances.push(parsed);
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Also record legacy 4 simple tolerance kinds into `ap242_pmi` so `read_step_with_semantic_pmi`
/// handles both simple AP242 files and legacy 4-characteristic files seamlessly.
pub(super) fn record_legacy_simple_tolerance(
    part: &mut Part21,
    kind: super::GeometricToleranceKind,
    arguments: &str,
    line: usize,
) -> Result<(), StepError> {
    let characteristic = match kind {
        super::GeometricToleranceKind::Flatness => SemanticGdtKind::Flatness,
        super::GeometricToleranceKind::Perpendicularity => SemanticGdtKind::Perpendicularity,
        super::GeometricToleranceKind::Position => SemanticGdtKind::Position,
        super::GeometricToleranceKind::Parallelism => SemanticGdtKind::Parallelism,
    };
    let parsed = parse_simple_ap242_tolerance(characteristic, arguments, line)?;
    part.ap242_pmi.tolerances.push(parsed);
    Ok(())
}

fn parse_simple_ap242_tolerance(
    characteristic: SemanticGdtKind,
    arguments: &str,
    line: usize,
) -> Result<ParsedAp242Tolerance, StepError> {
    let malformed = |what: String| StepError::Malformed { line, what };
    let items = named(arguments, 3).map_err(malformed)?;
    let id = unquoted(named_item(arguments));
    let description = unquoted(items[0]);
    let magnitude_ref = reference_of(items[1]).map_err(malformed)?;
    let aspect_ref = reference_of(items[2]).map_err(malformed)?;
    let datum_system_refs =
        if items.len() >= 4 && !items[3].trim().is_empty() && items[3].trim() != "$" {
            references_of(items[3]).map_err(malformed)?
        } else {
            Vec::new()
        };
    Ok(ParsedAp242Tolerance {
        characteristic,
        id,
        description,
        magnitude_ref,
        aspect_ref,
        datum_system_refs,
        material_condition: MaterialCondition::Rfs,
        diameter_zone: false,
        unequal_outer_ref: None,
    })
}

/// Try parsing an AP242 semantic PMI complex instance (`GEOMETRIC_TOLERANCE` + modifiers + subtype).
/// Returns `Ok(true)` if the complex instance is a geometric tolerance and was consumed.
pub(super) fn parse_ap242_pmi_complex(
    part: &mut Part21,
    parts: &[(String, String)],
    line: usize,
) -> Result<bool, StepError> {
    let has_gt = parts.iter().any(|(name, _)| {
        name == "GEOMETRIC_TOLERANCE" || characteristic_from_entity_name(name).is_some()
    });
    if !has_gt {
        return Ok(false);
    }

    let malformed = |what: String| StepError::Malformed { line, what };
    let mut id = String::new();
    let mut description = String::new();
    let mut magnitude_ref: Option<u64> = None;
    let mut aspect_ref: Option<u64> = None;
    let mut datum_system_refs: Vec<u64> = Vec::new();
    let mut material_condition = MaterialCondition::Rfs;
    let mut diameter_zone = false;
    let mut unequal_outer_ref: Option<u64> = None;
    let mut characteristic: Option<SemanticGdtKind> = None;

    for (name, args) in parts {
        match name.as_str() {
            "GEOMETRIC_TOLERANCE" => {
                let items = named(args, 3).map_err(malformed)?;
                id = unquoted(named_item(args));
                description = unquoted(items[0]);
                magnitude_ref = Some(reference_of(items[1]).map_err(malformed)?);
                aspect_ref = Some(reference_of(items[2]).map_err(malformed)?);
            }
            "GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE" => {
                let items = arguments_of(inside(args));
                if let Some(first) = items.first()
                    && !first.trim().is_empty()
                    && first.trim() != "$"
                {
                    datum_system_refs = references_of(first).map_err(malformed)?;
                }
            }
            "GEOMETRIC_TOLERANCE_WITH_MODIFIERS" => {
                let (mc, diam) = parse_modifier_list(args);
                if let Some(m) = mc {
                    material_condition = m;
                }
                if diam {
                    diameter_zone = true;
                }
            }
            "UNEQUALLY_DISPOSED_GEOMETRIC_TOLERANCE" => {
                let items = arguments_of(inside(args));
                if let Some(first) = items.first() {
                    if let Ok(r) = reference_of(first) {
                        unequal_outer_ref = Some(r);
                    } else if let Ok(_v) = measure_value_of(first) {
                        // Inline numeric fallback if external file omits reference.
                    }
                }
            }
            "MODIFIED_GEOMETRIC_TOLERANCE" => {
                let (mc, diam) = parse_modifier_list(args);
                if let Some(m) = mc {
                    material_condition = m;
                }
                if diam {
                    diameter_zone = true;
                }
            }
            other => {
                if let Some(kind) = characteristic_from_entity_name(other) {
                    characteristic = Some(kind);
                }
            }
        }
    }

    let Some(characteristic) = characteristic else {
        return Err(malformed(
            "complex GEOMETRIC_TOLERANCE instance is missing a supported subtype".to_owned(),
        ));
    };
    let Some(magnitude_ref) = magnitude_ref else {
        return Err(malformed(
            "complex GEOMETRIC_TOLERANCE instance is missing magnitude reference".to_owned(),
        ));
    };
    let Some(aspect_ref) = aspect_ref else {
        return Err(malformed(
            "complex GEOMETRIC_TOLERANCE instance is missing target SHAPE_ASPECT reference"
                .to_owned(),
        ));
    };

    part.ap242_pmi.tolerances.push(ParsedAp242Tolerance {
        characteristic,
        id,
        description,
        magnitude_ref,
        aspect_ref,
        datum_system_refs,
        material_condition,
        diameter_zone,
        unequal_outer_ref,
    });
    Ok(true)
}

fn parse_modifier_list(raw: &str) -> (Option<MaterialCondition>, bool) {
    let upper = raw.to_ascii_uppercase();
    let mc = if upper.contains("MAXIMUM_MATERIAL_REQUIREMENT") {
        Some(MaterialCondition::Mmc)
    } else if upper.contains("LEAST_MATERIAL_REQUIREMENT") {
        Some(MaterialCondition::Lmc)
    } else {
        None
    };
    let diam = upper.contains(".DIAMETER.") || upper.contains("CYLINDRICAL");
    (mc, diam)
}

fn parse_standard_from_desc(desc: &str) -> Option<PmiStandard> {
    for piece in desc.split(';') {
        if let Some((k, v)) = piece.split_once('=')
            && k.trim() == "std"
            && let Some(std) = PmiStandard::parse(v)
        {
            return Some(std);
        }
    }
    None
}

fn extract_imported_pmi(
    part: &Part21,
    body: &Body,
    coord_scale: f64,
) -> Result<ImportedStepPmi, StepError> {
    let fallback_body = part
        .primary_part_name()
        .unwrap_or_else(|| "part".to_owned());

    let mut datums = Vec::new();
    let mut external_datum_ids = BTreeSet::new();
    for (name, desc, _of_shape, ident) in part.datums.values() {
        let Some(label) = ident
            .trim()
            .chars()
            .next()
            .filter(|c| c.is_ascii_uppercase())
        else {
            continue;
        };
        let id = if name.trim().is_empty() {
            format!("datum_{label}")
        } else {
            name.clone()
        };
        let (anchor, is_external) = decode_anchor_tag(desc, &fallback_body, body, coord_scale);
        if is_external {
            external_datum_ids.insert(id.clone());
        }
        let datum_kind = decode_datum_kind(desc);
        datums.push(DatumFeature {
            id,
            label,
            anchor,
            datum_kind,
        });
    }

    let mut frames = Vec::new();
    let mut external_frame_ids = BTreeSet::new();
    for parsed in &part.ap242_pmi.tolerances {
        let (raw_val, unit_ref) = part
            .length_measures
            .get(&parsed.magnitude_ref)
            .copied()
            .ok_or_else(|| {
                StepError::Unsupported(format!(
                    "AP242 tolerance `{}` references missing LENGTH_MEASURE_WITH_UNIT #{}",
                    parsed.id, parsed.magnitude_ref
                ))
            })?;
        let unit_mm = part.unit_scale_for_ref(unit_ref)?;
        let tolerance_mm = raw_val * unit_mm;

        let (target, target_external) =
            if let Some((sa_name, _sa_desc, _)) = part.shape_aspects.get(&parsed.aspect_ref) {
                decode_anchor_tag(sa_name, &fallback_body, body, coord_scale)
            } else {
                (PmiAnchor::named(&fallback_body, "unassociated"), false)
            };

        let mut standard = parse_standard_from_desc(&parsed.description).unwrap_or_default();
        let mut diameter_zone = parsed.diameter_zone;
        let mut bilateral_override: Option<bool> = None;
        for piece in parsed.description.split(';') {
            if let Some((k, v)) = piece.split_once('=') {
                match k.trim() {
                    "zone" if v.trim() == "diameter" => diameter_zone = true,
                    "bilateral" => bilateral_override = Some(v.trim() != "false"),
                    _ => {}
                }
            }
        }

        let mut characteristic = parsed.characteristic;
        if let SemanticGdtKind::ProfileOfSurface {
            ref mut bilateral,
            ref mut unequal_outer_mm,
        } = characteristic
        {
            if let Some(b) = bilateral_override {
                *bilateral = b;
            }
            if let Some(uz_ref) = parsed.unequal_outer_ref
                && let Some(&(uz_raw, uz_unit)) = part.length_measures.get(&uz_ref)
            {
                let uz_mm = uz_raw * part.unit_scale_for_ref(uz_unit)?;
                *unequal_outer_mm = Some(uz_mm);
            }
        }

        let mut datum_frame = Vec::new();
        for &ref_id in &parsed.datum_system_refs {
            if let Some(ds) = part.ap242_pmi.datum_systems.get(&ref_id) {
                if let Some(ds_std) = ds.standard
                    && parse_standard_from_desc(&parsed.description).is_none()
                {
                    standard = ds_std;
                }
                for &comp_id in &ds.constituents {
                    if let Some(comp) = part.ap242_pmi.compartments.get(&comp_id) {
                        let label_char = comp
                            .label
                            .trim()
                            .chars()
                            .next()
                            .filter(|c| c.is_ascii_uppercase())
                            .or_else(|| {
                                comp.datum_refs
                                    .first()
                                    .and_then(|d_id| part.datums.get(d_id))
                                    .and_then(|(_, _, _, ident)| ident.trim().chars().next())
                                    .filter(|c| c.is_ascii_uppercase())
                            });
                        if let Some(lbl) = label_char {
                            datum_frame.push(DatumRefEntry::with_modifier(lbl, comp.modifier));
                        }
                    } else if let Some((_, _, _, ident)) = part.datums.get(&comp_id)
                        && let Some(lbl) = ident
                            .trim()
                            .chars()
                            .next()
                            .filter(|c| c.is_ascii_uppercase())
                    {
                        datum_frame.push(DatumRefEntry::new(lbl));
                    }
                }
            } else if let Some((_, _, _, ident)) = part.datums.get(&ref_id)
                && let Some(lbl) = ident
                    .trim()
                    .chars()
                    .next()
                    .filter(|c| c.is_ascii_uppercase())
            {
                datum_frame.push(DatumRefEntry::new(lbl));
            }
        }

        let id = if parsed.id.trim().is_empty() {
            format!("fcf_{}", frames.len() + 1)
        } else {
            parsed.id.clone()
        };
        if target_external {
            external_frame_ids.insert(id.clone());
        }

        frames.push(SemanticFeatureControlFrame {
            id,
            standard,
            characteristic,
            diameter_zone,
            tolerance_mm,
            material_condition: parsed.material_condition,
            datum_frame,
            target,
        });
    }

    Ok(ImportedStepPmi {
        pmi: PmiModel { datums, frames },
        external_datum_ids,
        external_frame_ids,
    })
}
