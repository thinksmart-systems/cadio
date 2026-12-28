//! Pure-Rust DXF R12 (`AC1009`) and DXF R2010 (`AC1024`) 2D engineering drawing importer.
//!
//! Preserves layers, linetypes, exact 2D entities (`LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE`,
//! `POLYLINE`/`VERTEX`/`SEQEND`), `TEXT`/`MTEXT`, `DIMENSION`, `LEADER`/`MLEADER`, and
//! title-block `INSERT`/`ATTRIB` metadata; approximates `ELLIPSE` and `SPLINE` within a
//! stated chord tolerance; and records every unsupported entity (`3DSOLID`, `IMAGE`, `XREF`,
//! `OLE2FRAME`, `WIPEOUT`, etc.) explicitly in [`DrawingImportReport::unmapped_entities`].

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use cadio_model::drawing::{
    AnnotationGeometry, DrawingAnnotation, DrawingSheet, DrawingViewSpec, LinetypeSemantic,
    Placement, StandardView,
};
use cadio_model::{
    DrawingImportError, DrawingImportReport, ImportedCallout, ImportedCurve2D, ImportedDimension,
    ImportedDrawingContent, ImportedDrawingEntity, ImportedDrawingFormat, ImportedLayer,
    ImportedTextNote, ImportedTitleBlock, NurbsCurve, Point2, Point3, Segment, Turn, Unit,
};

use crate::contour2d::segments_from_bulge;
use crate::dxf::mm_per;

use super::dxf_helpers::{
    aci_to_rgb, collect_mtext_string, decode_dxf_text_escapes, detect_unsupported_mtext_formatting,
    dxf_has_non_pos_z_ocs, dxf_pre_dispatch_unmapped_reason, dxf_skip_compound_children,
    intersect_lines_2d, mtext_first_line_down_offset, normalize_dxf_sheet_origin,
    parse_dxf_insunits, parse_dxf_mtext_layout, parse_dxf_pairs, parse_dxf_text_layout,
    sanitize_mtext, split_dxf_mtext_paragraphs,
};
use super::{classify_linetype, validate_chord_tol};

/// Parse an ASCII DXF R12 (`AC1009`) or DXF R2010 (`AC1024`) drawing string into a neutral
/// Cadio [`DrawingSheet`] and explicit provenance [`DrawingImportReport`].
pub fn import_dxf_drawing_str(
    text: &str,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    let chord_tol = validate_chord_tol(chord_tolerance_mm)?;
    if text.trim().is_empty() {
        return Err(DrawingImportError::Malformed {
            line: 1,
            what: "DXF drawing is empty".to_owned(),
        });
    }
    let pairs = parse_dxf_pairs(text)?;
    let mut acad_version = String::from("AC1009");
    let mut source_unit: Option<Unit> = None;
    let mut lim_min: Option<[f64; 2]> = None;
    let mut lim_max: Option<[f64; 2]> = None;
    let mut ext_min: Option<[f64; 2]> = None;
    let mut ext_max: Option<[f64; 2]> = None;
    let mut ltype_dashes: BTreeMap<String, String> = BTreeMap::new();
    let mut layers: BTreeMap<String, ImportedLayer> = BTreeMap::new();
    let mut raw_entities: Vec<RawDxfEntity> = Vec::new();

    let mut idx = 0usize;
    let mut saw_entities = false;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        if *code == 0 && val == "EOF" {
            break;
        }
        if *code == 0 && val == "SECTION" {
            idx += 1;
            let Some((sec_code, sec_name, sec_line)) = pairs.get(idx) else {
                return Err(DrawingImportError::Malformed {
                    line: *line,
                    what: "SECTION missing name".to_owned(),
                });
            };
            if *sec_code != 2 {
                return Err(DrawingImportError::Malformed {
                    line: *sec_line,
                    what: format!("expected section name group 2, got {sec_code}"),
                });
            }
            idx += 1;
            match sec_name.as_str() {
                "HEADER" => {
                    idx = parse_header(
                        &pairs,
                        idx,
                        &mut acad_version,
                        &mut source_unit,
                        &mut lim_min,
                        &mut lim_max,
                        &mut ext_min,
                        &mut ext_max,
                    )?;
                }
                "TABLES" => {
                    idx = parse_tables(&pairs, idx, &mut ltype_dashes, &mut layers)?;
                }
                "ENTITIES" => {
                    saw_entities = true;
                    idx = collect_entities(&pairs, idx, &mut raw_entities)?;
                }
                _ => {
                    idx = skip_to_endsec(&pairs, idx, *sec_line)?;
                }
            }
            continue;
        }
        return Err(DrawingImportError::Malformed {
            line: *line,
            what: format!("unexpected top-level DXF record ({code}, `{val}`)"),
        });
    }

    if !saw_entities {
        return Err(DrawingImportError::Malformed {
            line: 1,
            what: "DXF missing ENTITIES section".to_owned(),
        });
    }

    let format = match acad_version.as_str() {
        "AC1009" => ImportedDrawingFormat::DxfR12,
        _ => ImportedDrawingFormat::DxfR2010,
    };

    let src_u = source_unit.unwrap_or(target_unit);
    let to_mm = mm_per(src_u);
    let mut report = DrawingImportReport {
        format,
        source_version: acad_version.clone(),
        source_unit: source_unit.map(|u| u.as_str().to_owned()),
        target_unit: target_unit.as_str().to_owned(),
        layer_count: 0,
        preserved_counts: BTreeMap::new(),
        approximated_counts: BTreeMap::new(),
        approximation_tolerance_mm: None,
        unmapped_entities: Vec::new(),
    };

    let mut content = ImportedDrawingContent {
        format,
        source_version: acad_version,
        layers,
        ..Default::default()
    };

    let mut annotations: Vec<DrawingAnnotation> = Vec::new();
    let mut idx_ent = 0usize;
    while idx_ent < raw_entities.len() {
        let (etype, start_line, fields) = &raw_entities[idx_ent];
        let layer = field_str(fields, 8).unwrap_or("0").to_owned();
        if let Some(reason) = dxf_pre_dispatch_unmapped_reason(etype, fields) {
            dxf_skip_compound_children(etype, fields, &raw_entities, &mut idx_ent);
            report.record_unmapped(etype, &layer, format!("line {start_line}"), reason);
            idx_ent += 1;
            continue;
        }
        let ent_ltype = field_str(fields, 6);
        let semantic = resolve_entity_linetype(&content.layers, &ltype_dashes, &layer, ent_ltype);
        ensure_layer(&mut content.layers, &layer);
        let ent_visible = field_i32(fields, 60).unwrap_or(0) == 0;
        if dxf_has_non_pos_z_ocs(etype.as_str(), fields) {
            dxf_skip_compound_children(etype, fields, &raw_entities, &mut idx_ent);
            report.record_unmapped(
                etype,
                &layer,
                format!("line {start_line}"),
                "DXF entity uses non-+Z OCS extrusion direction (210/220/230); recorded unmapped without silent misplacement",
            );
            idx_ent += 1;
            continue;
        }

        match etype.as_str() {
            "LINE" => {
                let x0 = field_f64(fields, 10, *start_line)? * to_mm;
                let y0 = field_f64(fields, 20, *start_line)? * to_mm;
                let x1 = field_f64(fields, 11, *start_line)? * to_mm;
                let y1 = field_f64(fields, 21, *start_line)? * to_mm;
                content.entities.push(ImportedDrawingEntity {
                    layer,
                    linetype: semantic,
                    curve: ImportedCurve2D::Line {
                        start: [x0, y0],
                        end: [x1, y1],
                    },
                    visible: ent_visible,
                });
                report.record_preserved("LINE");
            }
            "CIRCLE" => {
                let cx = field_f64(fields, 10, *start_line)? * to_mm;
                let cy = field_f64(fields, 20, *start_line)? * to_mm;
                let r = field_f64(fields, 40, *start_line)? * to_mm;
                if !r.is_finite() || r <= 0.0 {
                    return Err(DrawingImportError::Malformed {
                        line: *start_line,
                        what: format!("CIRCLE radius must be positive, got {r}"),
                    });
                }
                content.entities.push(ImportedDrawingEntity {
                    layer,
                    linetype: semantic,
                    curve: ImportedCurve2D::Circle {
                        center: [cx, cy],
                        radius: r,
                    },
                    visible: ent_visible,
                });
                report.record_preserved("CIRCLE");
            }
            "ARC" => {
                let cx = field_f64(fields, 10, *start_line)? * to_mm;
                let cy = field_f64(fields, 20, *start_line)? * to_mm;
                let r = field_f64(fields, 40, *start_line)? * to_mm;
                let a0 = field_f64(fields, 50, *start_line)?.to_radians();
                let a1 = field_f64(fields, 51, *start_line)?.to_radians();
                if !r.is_finite() || r <= 0.0 {
                    return Err(DrawingImportError::Malformed {
                        line: *start_line,
                        what: format!("ARC radius must be positive, got {r}"),
                    });
                }
                content.entities.push(ImportedDrawingEntity {
                    layer,
                    linetype: semantic,
                    curve: ImportedCurve2D::Arc {
                        center: [cx, cy],
                        radius: r,
                        start_angle_rad: a0,
                        end_angle_rad: a1,
                        ccw: true,
                    },
                    visible: ent_visible,
                });
                report.record_preserved("ARC");
            }
            "LWPOLYLINE" => {
                let closed = (field_i32(fields, 70).unwrap_or(0) & 1) != 0;
                let verts = parse_lwpolyline_vertices(fields, to_mm, *start_line)?;
                emit_polyline_curves(
                    &mut content.entities,
                    &layer,
                    semantic,
                    &verts,
                    closed,
                    ent_visible,
                );
                report.record_preserved("LWPOLYLINE");
            }
            "POLYLINE" => {
                let closed = (field_i32(fields, 70).unwrap_or(0) & 1) != 0;
                let mut verts = Vec::new();
                while idx_ent + 1 < raw_entities.len() {
                    let next_type = raw_entities[idx_ent + 1].0.as_str();
                    if next_type == "VERTEX" {
                        idx_ent += 1;
                        let (_, vline, vfields) = &raw_entities[idx_ent];
                        if (field_i32(vfields, 70).unwrap_or(0) & 16) != 0 {
                            continue;
                        }
                        let x = field_f64(vfields, 10, *vline)? * to_mm;
                        let y = field_f64(vfields, 20, *vline)? * to_mm;
                        let bulge = field_opt_f64(vfields, 42).unwrap_or(0.0);
                        verts.push((x, y, bulge));
                    } else if next_type == "SEQEND" {
                        idx_ent += 1;
                        break;
                    } else {
                        break;
                    }
                }
                emit_polyline_curves(
                    &mut content.entities,
                    &layer,
                    semantic,
                    &verts,
                    closed,
                    ent_visible,
                );
                report.record_preserved("POLYLINE");
            }
            "VERTEX" | "SEQEND" | "ATTRIB" => {
                // Orphaned sub-entities outside parent POLYLINE/INSERT.
            }
            "ELLIPSE" => {
                let cx = field_f64(fields, 10, *start_line)? * to_mm;
                let cy = field_f64(fields, 20, *start_line)? * to_mm;
                let mx = field_f64(fields, 11, *start_line)? * to_mm;
                let my = field_f64(fields, 21, *start_line)? * to_mm;
                let ratio = field_opt_f64(fields, 40).unwrap_or(1.0).abs();
                let t0 = field_opt_f64(fields, 41).unwrap_or(0.0);
                let t1 = field_opt_f64(fields, 42).unwrap_or(TAU);
                let (pts, achieved_err) =
                    sample_ellipse([cx, cy], [mx, my], ratio, t0, t1, chord_tol);
                let closed = (t1 - t0).abs() >= TAU - 1e-6;
                content.entities.push(ImportedDrawingEntity {
                    layer: layer.clone(),
                    linetype: semantic,
                    curve: ImportedCurve2D::Polyline {
                        points: pts,
                        closed,
                    },
                    visible: ent_visible,
                });
                report.record_approximated("ELLIPSE", achieved_err.max(chord_tol));
                if achieved_err > chord_tol + 1e-6 {
                    report.record_unmapped(
                        "ELLIPSE",
                        &layer,
                        format!("line {start_line}"),
                        format!(
                            "achieved chord deviation {achieved_err:.4} mm exceeded requested {chord_tol:.4} mm at subdivision cap"
                        ),
                    );
                }
            }
            "SPLINE" => match sample_dxf_spline(fields, to_mm, chord_tol, *start_line)? {
                DxfSplineSample::BoundedNurbs {
                    points,
                    achieved_error_mm,
                } => {
                    let closed = (field_i32(fields, 70).unwrap_or(0) & 1) != 0;
                    if points.len() >= 2 {
                        content.entities.push(ImportedDrawingEntity {
                            layer: layer.clone(),
                            linetype: semantic,
                            curve: ImportedCurve2D::Polyline { points, closed },
                            visible: ent_visible,
                        });
                        report.record_approximated("SPLINE", achieved_error_mm.max(chord_tol));
                        if achieved_error_mm > chord_tol + 1e-6 {
                            report.record_unmapped(
                                "SPLINE",
                                &layer,
                                format!("line {start_line}"),
                                format!(
                                    "achieved chord deviation {achieved_error_mm:.4} mm exceeded requested {chord_tol:.4} mm at subdivision cap"
                                ),
                            );
                        }
                    }
                }
                DxfSplineSample::Unmapped { reason } => {
                    report.record_unmapped("SPLINE", &layer, format!("line {start_line}"), reason);
                }
            },
            "TEXT" | "MTEXT" => {
                let raw_text = collect_mtext_string(fields);
                let h = field_opt_f64(fields, 40)
                    .filter(|v| *v > 0.0)
                    .map_or(3.0, |v| v * to_mm);
                let layout_res = if etype == "MTEXT" {
                    parse_dxf_mtext_layout(fields, &raw_text)
                        .map(|(deg, anchor, vrow)| (false, deg, anchor, Some(vrow), 0.0))
                } else {
                    parse_dxf_text_layout(fields, h).map(|l| {
                        (
                            l.use_align_pt,
                            l.rot_deg,
                            l.text_anchor,
                            None,
                            l.baseline_down_off_mm,
                        )
                    })
                };
                match layout_res {
                    Err(reason) => {
                        report.record_unmapped(etype, &layer, format!("line {start_line}"), reason);
                    }
                    Ok((use_align_pt, rot, eff_anchor, vert_row, text_down_off)) => {
                        let has_second_pt = field_opt_f64(fields, 11).is_some()
                            || field_opt_f64(fields, 21).is_some();
                        let (raw_x, raw_y) = if use_align_pt && has_second_pt {
                            (
                                field_opt_f64(fields, 11).unwrap_or(0.0),
                                field_opt_f64(fields, 21).unwrap_or(0.0),
                            )
                        } else {
                            (
                                field_opt_f64(fields, 10).unwrap_or(0.0),
                                field_opt_f64(fields, 20).unwrap_or(0.0),
                            )
                        };
                        let (x, y) = (raw_x * to_mm, raw_y * to_mm);
                        let lines: Vec<&str> = if etype == "MTEXT" {
                            split_dxf_mtext_paragraphs(&raw_text)
                        } else {
                            vec![raw_text.as_str()]
                        };
                        let spacing = field_opt_f64(fields, 44)
                            .filter(|v| *v > 0.0)
                            .unwrap_or(1.0);
                        let line_step = h * (5.0 / 3.0) * spacing;
                        let base_off = vert_row.map_or(text_down_off, |r| {
                            mtext_first_line_down_offset(r, lines.len(), h, line_step)
                        });
                        let (sin_r, cos_r) = rot.to_radians().sin_cos();
                        let mut emitted = false;
                        for (line_idx, seg) in lines.into_iter().enumerate() {
                            let cleaned = decode_dxf_text_escapes(seg, false);
                            if !cleaned.is_empty() {
                                let off = base_off + line_idx as f64 * line_step;
                                maybe_extract_title_block_text(
                                    &layer,
                                    &cleaned,
                                    &mut content.title_block,
                                );
                                content.texts.push(ImportedTextNote {
                                    layer: layer.clone(),
                                    position_mm: [x + sin_r * off, y - cos_r * off],
                                    height_mm: h,
                                    rotation_deg: rot,
                                    text_anchor: eff_anchor.clone(),
                                    text: cleaned,
                                    visible: ent_visible,
                                });
                                emitted = true;
                            }
                        }
                        if emitted {
                            report.record_preserved(etype);
                        }
                    }
                }
            }
            "DIMENSION" => {
                let visible = content
                    .layers
                    .get(&layer)
                    .map(|l| l.visible && !l.frozen)
                    .unwrap_or(true);
                match parse_dxf_dimension(&layer, fields, to_mm) {
                    Ok((dim, ann)) => {
                        if visible && ent_visible {
                            annotations.push(ann);
                        }
                        content.dimensions.push(dim);
                        report.record_preserved("DIMENSION");
                    }
                    Err(reason) => {
                        report.record_unmapped(
                            "DIMENSION",
                            &layer,
                            format!("line {start_line}"),
                            reason,
                        );
                    }
                }
            }
            "LEADER" | "MLEADER" => {
                let callout = parse_dxf_leader(&layer, fields, to_mm, ent_visible);
                if callout.vertices_mm.len() >= 2 {
                    content.callouts.push(callout);
                    report.record_preserved(etype);
                } else {
                    report.record_unmapped(
                        etype,
                        &layer,
                        format!("line {start_line}"),
                        format!("DXF {etype} has fewer than 2 vertices"),
                    );
                }
            }
            "INSERT" => {
                let block_name = field_str(fields, 2).unwrap_or("<unnamed>").to_owned();
                let has_attribs = field_i32(fields, 66).unwrap_or(0) != 0;
                let mut preserved_attribs = 0usize;
                if has_attribs {
                    while idx_ent + 1 < raw_entities.len() {
                        let next_type = raw_entities[idx_ent + 1].0.as_str();
                        if next_type == "ATTRIB" {
                            idx_ent += 1;
                            let (_, _, afields) = &raw_entities[idx_ent];
                            if let (Some(tag), Some(val)) =
                                (field_str(afields, 2), field_str(afields, 1))
                            {
                                content.title_block.insert_tag(tag, val.trim().to_owned());
                                preserved_attribs += 1;
                            }
                        } else if next_type == "SEQEND" {
                            idx_ent += 1;
                            break;
                        } else {
                            break;
                        }
                    }
                }
                if preserved_attribs > 0 {
                    report.record_preserved("ATTRIB");
                }
                report.record_unmapped(
                    "INSERT",
                    layer,
                    format!("line:{start_line}"),
                    format!(
                        "DXF block reference `{block_name}` geometry is not expanded into 2D sheet entities"
                    ),
                );
            }
            other => {
                let reason = match other {
                    "3DSOLID" | "BODY" | "REGION" | "SURFACE" => {
                        "3D B-Rep solid entity is outside 2D drawing sheet scope"
                    }
                    "IMAGE" | "WIPEOUT" | "OLE2FRAME" | "OLEFRAME" => {
                        "raster/OLE embedded frame is not mapped into vector 2D sheet geometry"
                    }
                    "XREF" | "UNDERLAY" | "PDFUNDERLAY" | "DGNUNDERLAY" | "DWFUNDERLAY" => {
                        "external underlay/XREF reference is not auto-expanded on 2D import"
                    }
                    _ => "unsupported DXF entity type recorded without silent drop",
                };
                report.record_unmapped(other, layer, format!("line:{start_line}"), reason);
            }
        }
        idx_ent += 1;
    }

    if content.entities.is_empty()
        && content.dimensions.is_empty()
        && content.callouts.is_empty()
        && content.texts.is_empty()
    {
        return Err(DrawingImportError::EmptyDrawing(
            "DXF drawing contains no importable 2D entities, dimensions, or callouts".to_owned(),
        ));
    }

    report.layer_count = content.layers.len();
    let sheet_size = normalize_dxf_sheet_origin(
        &mut content,
        &mut annotations,
        lim_min,
        lim_max,
        ext_min,
        ext_max,
        to_mm,
    );
    let mut sheet = DrawingSheet::new(sheet_size);
    sheet = sheet.with_view(
        "imported",
        DrawingViewSpec::orthographic(StandardView::Front, Placement::default()),
    );
    if !annotations.is_empty() {
        sheet = sheet.with_annotations("imported", annotations);
    }
    sheet.imported = Some(content);
    sheet
        .validate()
        .map_err(|err| DrawingImportError::InvalidSheet(err.to_string()))?;

    Ok((sheet, report))
}

#[allow(clippy::too_many_arguments)]
fn parse_header(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    acad_version: &mut String,
    unit: &mut Option<Unit>,
    lim_min: &mut Option<[f64; 2]>,
    lim_max: &mut Option<[f64; 2]>,
    ext_min: &mut Option<[f64; 2]>,
    ext_max: &mut Option<[f64; 2]>,
) -> Result<usize, DrawingImportError> {
    let mut var: Option<String> = None;
    let mut px = 0.0_f64;
    let mut have_x = false;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code == 0 && val == "ENDSEC" {
            return Ok(idx);
        }
        if *code == 9 {
            var = Some(val.clone());
            have_x = false;
            continue;
        }
        let Some(v) = var.as_deref() else {
            continue;
        };
        match (v, *code) {
            ("$ACADVER", 1) => *acad_version = val.trim().to_owned(),
            ("$INSUNITS", 70) => {
                *unit = parse_dxf_insunits(val, *line)?;
            }
            ("$LIMMIN" | "$LIMMAX" | "$EXTMIN" | "$EXTMAX", 10) => {
                if let Ok(n) = val.parse::<f64>()
                    && n.is_finite()
                {
                    px = n;
                    have_x = true;
                }
            }
            ("$LIMMIN" | "$LIMMAX" | "$EXTMIN" | "$EXTMAX", 20) if have_x => {
                if let Ok(py) = val.parse::<f64>()
                    && py.is_finite()
                {
                    match v {
                        "$LIMMIN" => *lim_min = Some([px, py]),
                        "$LIMMAX" => *lim_max = Some([px, py]),
                        "$EXTMIN" => *ext_min = Some([px, py]),
                        "$EXTMAX" => *ext_max = Some([px, py]),
                        _ => {}
                    }
                }
            }
            _ => {
                let _ = line;
            }
        }
    }
    Err(DrawingImportError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated DXF HEADER section".to_owned(),
    })
}

fn parse_tables(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    ltype_dashes: &mut BTreeMap<String, String>,
    layers: &mut BTreeMap<String, ImportedLayer>,
) -> Result<usize, DrawingImportError> {
    let mut table: Option<String> = None;
    let mut rec_kind: Option<String> = None;
    let mut name = String::new();
    let mut ltype: Option<String> = None;
    let mut color = 7_i32;
    let mut flags = 0_i32;
    let mut dashes: Vec<f64> = Vec::new();

    let flush = |kind: Option<String>,
                 name: &mut String,
                 ltype: &mut Option<String>,
                 color: &mut i32,
                 flags: &mut i32,
                 dashes: &mut Vec<f64>,
                 ltype_dashes: &mut BTreeMap<String, String>,
                 layers: &mut BTreeMap<String, ImportedLayer>| {
        if let Some(k) = kind {
            match k.as_str() {
                "LTYPE" if !name.is_empty() => {
                    let pattern = dashes
                        .iter()
                        .map(|d| format!("{:.2}", d.abs()))
                        .collect::<Vec<_>>()
                        .join(",");
                    ltype_dashes.insert(name.to_ascii_uppercase(), pattern);
                }
                "LAYER" if !name.is_empty() => {
                    let lt_str = ltype.as_deref().unwrap_or("");
                    let dash_ref = ltype
                        .as_deref()
                        .and_then(|lt| ltype_dashes.get(&lt.to_ascii_uppercase()))
                        .map(String::as_str);
                    let semantic = classify_linetype(name, lt_str, dash_ref);
                    layers.insert(
                        name.clone(),
                        ImportedLayer {
                            name: name.clone(),
                            color_rgb: Some(aci_to_rgb(color.abs())),
                            aci_color: Some(*color),
                            linetype_name: ltype.clone().unwrap_or_else(|| "CONTINUOUS".to_owned()),
                            semantic,
                            visible: *color >= 0,
                            frozen: (*flags & 1) != 0,
                        },
                    );
                }
                _ => {}
            }
        }
        name.clear();
        *ltype = None;
        *color = 7;
        *flags = 0;
        dashes.clear();
    };

    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code == 0 {
            flush(
                rec_kind.take(),
                &mut name,
                &mut ltype,
                &mut color,
                &mut flags,
                &mut dashes,
                ltype_dashes,
                layers,
            );
            match val.as_str() {
                "ENDSEC" => return Ok(idx),
                "TABLE" => {
                    let Some((nc, nv, nl)) = pairs.get(idx) else {
                        return Err(DrawingImportError::Malformed {
                            line: *line,
                            what: "TABLE missing name".to_owned(),
                        });
                    };
                    if *nc != 2 {
                        return Err(DrawingImportError::Malformed {
                            line: *nl,
                            what: format!("expected table name group 2, got {nc}"),
                        });
                    }
                    table = Some(nv.clone());
                    idx += 1;
                }
                "ENDTAB" => table = None,
                other if table.as_deref() == Some(other) => {
                    rec_kind = Some(other.to_owned());
                }
                _ => {}
            }
            continue;
        }
        if rec_kind.is_some() {
            match *code {
                2 => name = val.clone(),
                6 if !val.trim().is_empty() => ltype = Some(val.trim().to_owned()),
                62 => {
                    if let Ok(c) = val.parse::<i32>() {
                        color = c;
                    }
                }
                70 => {
                    if let Ok(f) = val.parse::<i32>() {
                        flags = f;
                    }
                }
                49 => {
                    if let Ok(d) = val.parse::<f64>()
                        && d.is_finite()
                    {
                        dashes.push(d);
                    }
                }
                _ => {}
            }
        }
    }
    Err(DrawingImportError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated DXF TABLES section".to_owned(),
    })
}

type RawDxfField = (i32, String, usize);
type RawDxfEntity = (String, usize, Vec<RawDxfField>);

fn collect_entities(
    pairs: &[RawDxfField],
    mut idx: usize,
    out: &mut Vec<RawDxfEntity>,
) -> Result<usize, DrawingImportError> {
    let mut current: Option<RawDxfEntity> = None;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code == 0 {
            if let Some(ent) = current.take() {
                out.push(ent);
            }
            if val == "ENDSEC" {
                return Ok(idx);
            }
            current = Some((val.clone(), *line, Vec::new()));
            continue;
        }
        if let Some((_, _, fields)) = current.as_mut() {
            fields.push((*code, val.clone(), *line));
        }
    }
    Err(DrawingImportError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated DXF ENTITIES section".to_owned(),
    })
}

fn skip_to_endsec(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    start_line: usize,
) -> Result<usize, DrawingImportError> {
    while idx < pairs.len() {
        let (code, val, _) = &pairs[idx];
        idx += 1;
        if *code == 0 && val == "ENDSEC" {
            return Ok(idx);
        }
    }
    Err(DrawingImportError::Malformed {
        line: start_line,
        what: "unterminated DXF section".to_owned(),
    })
}

fn field_str(fields: &[(i32, String, usize)], code: i32) -> Option<&str> {
    fields
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, v, _)| v.as_str())
}

fn field_i32(fields: &[(i32, String, usize)], code: i32) -> Option<i32> {
    field_str(fields, code)?.parse::<i32>().ok()
}

fn field_opt_f64(fields: &[(i32, String, usize)], code: i32) -> Option<f64> {
    let v = field_str(fields, code)?.parse::<f64>().ok()?;
    v.is_finite().then_some(v)
}

fn field_f64(
    fields: &[(i32, String, usize)],
    code: i32,
    line: usize,
) -> Result<f64, DrawingImportError> {
    let raw = field_str(fields, code).ok_or_else(|| DrawingImportError::Malformed {
        line,
        what: format!("missing required DXF group code {code}"),
    })?;
    let val = raw
        .parse::<f64>()
        .map_err(|_| DrawingImportError::Malformed {
            line,
            what: format!("invalid numeric value `{raw}` for group {code}"),
        })?;
    if !val.is_finite() {
        return Err(DrawingImportError::Malformed {
            line,
            what: format!("non-finite numeric value `{raw}` for group {code}"),
        });
    }
    Ok(val)
}

fn resolve_entity_linetype(
    layers: &BTreeMap<String, ImportedLayer>,
    ltype_dashes: &BTreeMap<String, String>,
    layer: &str,
    entity_ltype: Option<&str>,
) -> LinetypeSemantic {
    if let Some(lt) = entity_ltype.map(str::trim)
        && !lt.is_empty()
        && !lt.eq_ignore_ascii_case("BYLAYER")
    {
        let dash = ltype_dashes
            .get(&lt.to_ascii_uppercase())
            .map(String::as_str);
        return classify_linetype(layer, lt, dash);
    }
    if let Some(ly) = layers.get(layer) {
        return ly.semantic;
    }
    classify_linetype(layer, "", None)
}

fn ensure_layer(layers: &mut BTreeMap<String, ImportedLayer>, name: &str) {
    layers
        .entry(name.to_owned())
        .or_insert_with(|| ImportedLayer {
            name: name.to_owned(),
            color_rgb: Some([0, 0, 0]),
            aci_color: Some(7),
            linetype_name: "CONTINUOUS".to_owned(),
            semantic: classify_linetype(name, "", None),
            visible: true,
            frozen: false,
        });
}

fn parse_lwpolyline_vertices(
    fields: &[(i32, String, usize)],
    to_mm: f64,
    start_line: usize,
) -> Result<Vec<(f64, f64, f64)>, DrawingImportError> {
    let mut verts: Vec<(f64, f64, f64)> = Vec::new();
    let mut cur_x: Option<f64> = None;
    let mut cur_y: Option<f64> = None;
    let mut cur_bulge = 0.0_f64;

    let flush = |verts: &mut Vec<(f64, f64, f64)>,
                 x: &mut Option<f64>,
                 y: &mut Option<f64>,
                 b: &mut f64| {
        if let (Some(xv), Some(yv)) = (x.take(), y.take()) {
            verts.push((xv, yv, *b));
            *b = 0.0;
        }
    };

    for (code, val, line) in fields {
        match *code {
            10 => {
                flush(&mut verts, &mut cur_x, &mut cur_y, &mut cur_bulge);
                let n = val
                    .parse::<f64>()
                    .map_err(|_| DrawingImportError::Malformed {
                        line: *line,
                        what: format!("invalid LWPOLYLINE x `{val}`"),
                    })?;
                cur_x = Some(n * to_mm);
            }
            20 => {
                let n = val
                    .parse::<f64>()
                    .map_err(|_| DrawingImportError::Malformed {
                        line: *line,
                        what: format!("invalid LWPOLYLINE y `{val}`"),
                    })?;
                cur_y = Some(n * to_mm);
            }
            42 => {
                if let Ok(b) = val.parse::<f64>()
                    && b.is_finite()
                {
                    cur_bulge = b;
                }
            }
            _ => {}
        }
    }
    flush(&mut verts, &mut cur_x, &mut cur_y, &mut cur_bulge);
    if verts.len() < 2 {
        return Err(DrawingImportError::Malformed {
            line: start_line,
            what: "LWPOLYLINE requires at least 2 vertices".to_owned(),
        });
    }
    Ok(verts)
}

fn emit_polyline_curves(
    out: &mut Vec<ImportedDrawingEntity>,
    layer: &str,
    linetype: LinetypeSemantic,
    verts: &[(f64, f64, f64)],
    closed: bool,
    visible: bool,
) {
    if verts.len() < 2 {
        return;
    }
    let has_bulge = verts.iter().any(|v| v.2.abs() > 1e-12);
    if !has_bulge {
        out.push(ImportedDrawingEntity {
            layer: layer.to_owned(),
            linetype,
            curve: ImportedCurve2D::Polyline {
                points: verts.iter().map(|v| [v.0, v.1]).collect(),
                closed,
            },
            visible,
        });
        return;
    }
    let count = if closed { verts.len() } else { verts.len() - 1 };
    for i in 0..count {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        let p0 = Point2::new(a.0, a.1);
        let p1 = Point2::new(b.0, b.1);
        if let Ok(segs) = segments_from_bulge(p0, p1, a.2) {
            for seg in segs {
                let curve = match seg {
                    Segment::Line { from, to } => ImportedCurve2D::Line {
                        start: [from.x, from.y],
                        end: [to.x, to.y],
                    },
                    Segment::Arc {
                        centre,
                        radius,
                        from,
                        to,
                        turn,
                    } => ImportedCurve2D::Arc {
                        center: [centre.x, centre.y],
                        radius,
                        start_angle_rad: (from.y - centre.y).atan2(from.x - centre.x),
                        end_angle_rad: (to.y - centre.y).atan2(to.x - centre.x),
                        ccw: turn == Turn::Ccw,
                    },
                };
                out.push(ImportedDrawingEntity {
                    layer: layer.to_owned(),
                    linetype,
                    curve,
                    visible,
                });
            }
        }
    }
}

fn sample_ellipse(
    center: [f64; 2],
    major_axis: [f64; 2],
    ratio: f64,
    t0: f64,
    t1: f64,
    chord_tol: f64,
) -> (Vec<[f64; 2]>, f64) {
    let a = major_axis[0].hypot(major_axis[1]).max(1e-6);
    let b = a * ratio.max(1e-6);
    let rot_rad = major_axis[1].atan2(major_axis[0]);
    let span = if (t1 - t0).abs() < 1e-9 {
        TAU
    } else if t1 < t0 {
        t1 - t0 + TAU
    } else {
        t1 - t0
    };
    let flat = cadio_kernel::sample_ellipse_arc_2d(
        cadio_model::Point2::new(center[0], center[1]),
        a,
        b,
        rot_rad,
        t0,
        span,
        chord_tol,
    );
    (
        flat.points.into_iter().map(|p| [p.x, p.y]).collect(),
        flat.max_achieved_error,
    )
}

enum DxfSplineSample {
    BoundedNurbs {
        points: Vec<[f64; 2]>,
        achieved_error_mm: f64,
    },
    Unmapped {
        reason: String,
    },
}

fn sample_dxf_spline(
    fields: &[(i32, String, usize)],
    to_mm: f64,
    chord_tol: f64,
    start_line: usize,
) -> Result<DxfSplineSample, DrawingImportError> {
    let degree = field_i32(fields, 71).unwrap_or(3).max(1) as usize;
    let mut knots = Vec::new();
    let mut ctrl_pts: Vec<Point3> = Vec::new();
    let mut weights = Vec::new();
    let mut fit_pts: Vec<[f64; 2]> = Vec::new();

    let mut pending_cx: Option<f64> = None;
    let mut pending_fx: Option<f64> = None;
    for (code, val, _) in fields {
        match *code {
            40 => {
                if let Ok(k) = val.parse::<f64>()
                    && k.is_finite()
                {
                    knots.push(k);
                }
            }
            41 => {
                if let Ok(w) = val.parse::<f64>()
                    && w.is_finite()
                    && w > 0.0
                {
                    weights.push(w);
                }
            }
            10 => pending_cx = val.parse::<f64>().ok().filter(|v| v.is_finite()),
            20 => {
                if let (Some(x), Ok(y)) = (pending_cx.take(), val.parse::<f64>())
                    && y.is_finite()
                {
                    ctrl_pts.push(Point3::new(x * to_mm, y * to_mm, 0.0));
                }
            }
            11 => pending_fx = val.parse::<f64>().ok().filter(|v| v.is_finite()),
            21 => {
                if let (Some(x), Ok(y)) = (pending_fx.take(), val.parse::<f64>())
                    && y.is_finite()
                {
                    fit_pts.push([x * to_mm, y * to_mm]);
                }
            }
            _ => {}
        }
    }

    if ctrl_pts.len() >= 2 {
        let deg = degree.min(ctrl_pts.len() - 1);
        let w = if weights.is_empty() {
            vec![1.0; ctrl_pts.len()]
        } else {
            weights
        };
        let k_vec = if knots.is_empty() {
            let n = ctrl_pts.len();
            let mut k = vec![0.0; deg + 1];
            let interior = n.saturating_sub(deg + 1);
            for i in 1..=interior {
                k.push(i as f64 / (interior + 1) as f64);
            }
            k.extend(std::iter::repeat_n(1.0, deg + 1));
            k
        } else {
            knots
        };
        match NurbsCurve::new(deg, ctrl_pts, w, k_vec) {
            Ok(curve) => {
                let flat = cadio_kernel::flatten_nurbs_curve_2d(&curve, chord_tol);
                if !flat.max_achieved_error.is_finite() {
                    return Ok(DxfSplineSample::Unmapped {
                        reason: "DXF SPLINE contains discontinuous or unbounded spans (e.g. interior knot multiplicity > degree); skipped without fabricating a bridge"
                            .to_owned(),
                    });
                }
                return Ok(DxfSplineSample::BoundedNurbs {
                    points: flat.points.into_iter().map(|p| [p.x, p.y]).collect(),
                    achieved_error_mm: flat.max_achieved_error,
                });
            }
            Err(err) => {
                return Ok(DxfSplineSample::Unmapped {
                    reason: format!(
                        "invalid NURBS SPLINE definition ({err}); cannot approximate within bounded chord tolerance"
                    ),
                });
            }
        }
    }
    if fit_pts.len() >= 2 {
        return Ok(DxfSplineSample::Unmapped {
            reason: "fit-point-only DXF SPLINE without control points/knots cannot be flattened with a bounded chord tolerance".to_owned(),
        });
    }
    Err(DrawingImportError::Malformed {
        line: start_line,
        what: "SPLINE contains fewer than 2 control or fit points".to_owned(),
    })
}

fn parse_dxf_dimension(
    layer: &str,
    fields: &[(i32, String, usize)],
    to_mm: f64,
) -> Result<(ImportedDimension, DrawingAnnotation), String> {
    let dim_type = field_i32(fields, 70).unwrap_or(0) & 0x0F;
    let kind = match dim_type {
        0 | 1 => "linear",
        2 | 5 => "angular",
        3 => "diameter",
        4 => "radius",
        6 => "ordinate",
        _ => "linear",
    }
    .to_owned();
    let pt = |xc: i32, yc: i32| -> Option<[f64; 2]> {
        let x = field_opt_f64(fields, xc)?;
        let y = field_opt_f64(fields, yc)?;
        Some([x * to_mm, y * to_mm])
    };
    let p13 = pt(13, 23);
    let p14 = pt(14, 24);
    let p15 = pt(15, 25);
    let p10 = pt(10, 20);
    let p11 = pt(11, 21);

    let mut def_points_mm = Vec::new();
    for p in [p13, p14, p10, p11, p15].into_iter().flatten() {
        def_points_mm.push(p);
    }

    // Group 42 carries radians for angular dimensions and drawing-unit lengths otherwise.
    let raw_42 = field_opt_f64(fields, 42);
    let measurement_mm = if kind == "angular" {
        None
    } else {
        raw_42.map(|m| m * to_mm)
    };

    let angular_geom = if kind == "angular" {
        resolve_dxf_angular_geometry(dim_type, p13, p14, p15, p10, raw_42)
    } else {
        None
    };

    // Infer numeric default from geometry when group 42 is omitted so `<>` substitution works.
    let rot_linear_deg = if dim_type == 0 {
        Some(field_opt_f64(fields, 50).unwrap_or(0.0))
    } else {
        None
    };
    let default_val_str = if kind == "angular" {
        let rad = angular_geom.map(|g| g.radians).or(raw_42).unwrap_or(0.0);
        format!("{:.2}\u{00B0}", rad.to_degrees())
    } else {
        let measured = measurement_mm.or_else(|| match kind.as_str() {
            "linear" => p13.zip(p14).map(|(a, b)| {
                if let Some(rot_deg) = rot_linear_deg {
                    let (sin_r, cos_r) = rot_deg.to_radians().sin_cos();
                    ((b[0] - a[0]) * cos_r + (b[1] - a[1]) * sin_r).abs()
                } else {
                    (b[0] - a[0]).hypot(b[1] - a[1])
                }
            }),
            "diameter" | "radius" => p10.zip(p15).map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1])),
            _ => None,
        });
        match measured {
            Some(m) if kind == "diameter" => format!("\u{00D8}{m:.2}"),
            Some(m) if kind == "radius" => format!("R{m:.2}"),
            Some(m) => format!("{m:.2}"),
            None => "0.00".to_owned(),
        }
    };

    let raw_override = field_str(fields, 1);
    if raw_override.is_some_and(|s| !s.is_empty() && s.trim().is_empty()) {
        return Err(
            "DXF DIMENSION group 1 whitespace-only text suppression marker (` `) is unsupported without emitting a label; skipped"
                .to_owned(),
        );
    }
    let raw_text = raw_override.unwrap_or("").trim();
    if let Some(fmt_reason) = detect_unsupported_mtext_formatting(raw_text) {
        return Err(format!(
            "DXF DIMENSION override text uses unsupported formatting: {fmt_reason}"
        ));
    }
    let has_explicit_override = !raw_text.is_empty() && raw_text != "<>";
    let text = if has_explicit_override {
        let cleaned = sanitize_mtext(raw_text);
        if cleaned.contains("<>") {
            cleaned.replace("<>", &default_val_str)
        } else {
            cleaned
        }
    } else {
        default_val_str
    };

    if kind == "linear"
        && let Some(rot_deg) = rot_linear_deg
        && let (Some(a), Some(b)) = (p13, p14)
    {
        let (sin_r, cos_r) = rot_deg.to_radians().sin_cos();
        let d_perp = -(b[0] - a[0]) * sin_r + (b[1] - a[1]) * cos_r;
        if d_perp.abs() > 1e-6 {
            return Err(format!(
                "DXF type-0 rotated linear DIMENSION witness origins are offset {:.4} mm perpendicular to group-50 axis ({rot_deg} deg); skipped without relocating witness origins",
                d_perp.abs()
            ));
        }
    }

    let dim = ImportedDimension {
        layer: layer.to_owned(),
        kind,
        text,
        measurement_mm,
        def_points_mm,
    };
    let ann = if let Some(g) = angular_geom {
        Some(DrawingAnnotation::new(AnnotationGeometry::Angular {
            vertex_mm: g.vertex,
            start_mm: g.start,
            end_mm: g.end,
            value_radians: g.radians,
            label: dim.text.clone(),
        }))
    } else {
        dimension_to_annotation(&dim, p13, p14, p10, p15, rot_linear_deg)
    }
    .map(|a| {
        if has_explicit_override {
            a.with_label_override(dim.text.clone())
        } else {
            a
        }
    });
    match ann {
        Some(ann) => Ok((dim, ann)),
        None => Err(format!(
            "DXF {} DIMENSION could not be mapped into an exportable sheet annotation",
            dim.kind
        )),
    }
}

#[derive(Clone, Copy)]
struct DxfAngularGeom {
    vertex: [f64; 2],
    start: [f64; 2],
    end: [f64; 2],
    radians: f64,
}

fn resolve_dxf_angular_geometry(
    dim_type: i32,
    p13: Option<[f64; 2]>,
    p14: Option<[f64; 2]>,
    p15: Option<[f64; 2]>,
    p10: Option<[f64; 2]>,
    raw_angle_rad: Option<f64>,
) -> Option<DxfAngularGeom> {
    let (vertex, start, end) = if dim_type == 5 {
        // 3-point angular: 15/25 = vertex, 13/23 and 14/24 = arm endpoints.
        (p15?, p13?, p14?)
    } else {
        // 2-line angular (dim_type == 2): line 1 = (13/23 -> 14/24), line 2 = (15/25 -> 10/20).
        let (a1, a2, b1, b2) = (p13?, p14?, p15?, p10?);
        let v = intersect_lines_2d(a1, a2, b1, b2)?;
        let farther = |p: [f64; 2], q: [f64; 2]| {
            let dp = (p[0] - v[0]).hypot(p[1] - v[1]);
            let dq = (q[0] - v[0]).hypot(q[1] - v[1]);
            if dp >= dq { p } else { q }
        };
        (v, farther(a1, a2), farther(b1, b2))
    };
    let v1 = [start[0] - vertex[0], start[1] - vertex[1]];
    let v2 = [end[0] - vertex[0], end[1] - vertex[1]];
    let l1 = v1[0].hypot(v1[1]);
    let l2 = v2[0].hypot(v2[1]);
    if l1 <= 1e-6 || l2 <= 1e-6 {
        return None;
    }
    let computed = (v1[0] * v2[1] - v1[1] * v2[0])
        .abs()
        .atan2(v1[0] * v2[0] + v1[1] * v2[1]);
    let radians = raw_angle_rad
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(computed);
    Some(DxfAngularGeom {
        vertex,
        start,
        end,
        radians,
    })
}

fn dimension_to_annotation(
    dim: &ImportedDimension,
    p13: Option<[f64; 2]>,
    p14: Option<[f64; 2]>,
    p10: Option<[f64; 2]>,
    p15: Option<[f64; 2]>,
    rot_linear_deg: Option<f64>,
) -> Option<DrawingAnnotation> {
    if dim.kind == "linear" {
        let (raw_s, raw_e) = match (p13, p14) {
            (Some(a), Some(b)) => (a, b),
            _ if dim.def_points_mm.len() >= 2 => (dim.def_points_mm[0], dim.def_points_mm[1]),
            _ => return None,
        };
        let (s, e, fallback_val, offset) = if let Some(rot_deg) = rot_linear_deg {
            // DXF type-0 rotated linear dimension: require collinear witness origins so extension
            // lines stay anchored at their true (13/23, 14/24) coordinates.
            let (sin_r, cos_r) = rot_deg.to_radians().sin_cos();
            let d_along = (raw_e[0] - raw_s[0]) * cos_r + (raw_e[1] - raw_s[1]) * sin_r;
            let d_perp = -(raw_e[0] - raw_s[0]) * sin_r + (raw_e[1] - raw_s[1]) * cos_r;
            if d_along.abs() <= 1e-6 || d_perp.abs() > 1e-6 {
                return None;
            }
            let off = p10.unwrap_or([
                0.5 * (raw_s[0] + raw_e[0]) - sin_r * 8.0,
                0.5 * (raw_s[1] + raw_e[1]) + cos_r * 8.0,
            ]);
            (raw_s, raw_e, d_along.abs(), off)
        } else {
            let off = p10
                .or_else(|| dim.def_points_mm.get(2).copied())
                .unwrap_or([0.5 * (raw_s[0] + raw_e[0]), raw_s[1] + 8.0]);
            (
                raw_s,
                raw_e,
                (raw_e[0] - raw_s[0]).hypot(raw_e[1] - raw_s[1]),
                off,
            )
        };
        let value_mm = dim.measurement_mm.unwrap_or(fallback_val).max(0.0);
        return Some(DrawingAnnotation::new(AnnotationGeometry::Linear {
            start_mm: s,
            end_mm: e,
            offset_mm: offset,
            value_mm,
            label: dim.text.clone(),
        }));
    }
    if dim.kind == "diameter" {
        // Per DXF AcDbDiametricDimension: 10/20 and 15/25 are opposite endpoints of the diameter.
        let (a, b) = (p10?, p15?);
        let chord = (b[0] - a[0]).hypot(b[1] - a[1]);
        if chord <= 1e-6 {
            return None;
        }
        let center_mm = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        let radius_mm = (chord * 0.5).max(0.01);
        let value_mm = dim.measurement_mm.filter(|m| *m > 0.0).unwrap_or(chord);
        let leader_angle = (b[1] - a[1]).atan2(b[0] - a[0]);
        return Some(DrawingAnnotation::new(AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            leader_angle,
            value_mm,
            label: dim.text.clone(),
        }));
    }
    if dim.kind == "radius" {
        // Per DXF AcDbRadialDimension: 10/20 is circle center, 15/25 is point on circle.
        let center_mm = p10?;
        let (radius_mm, leader_angle) = if let Some(rim) = p15 {
            let dist = (rim[0] - center_mm[0]).hypot(rim[1] - center_mm[1]);
            if dist > 1e-6 {
                (dist, (rim[1] - center_mm[1]).atan2(rim[0] - center_mm[0]))
            } else {
                let m = dim.measurement_mm.filter(|v| *v > 0.0)?;
                (m, std::f64::consts::FRAC_PI_4)
            }
        } else {
            let m = dim.measurement_mm.filter(|v| *v > 0.0)?;
            (m, std::f64::consts::FRAC_PI_4)
        };
        let value_mm = dim.measurement_mm.filter(|m| *m > 0.0).unwrap_or(radius_mm);
        return Some(DrawingAnnotation::new(AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            leader_angle,
            value_mm,
            label: dim.text.clone(),
        }));
    }
    None
}

fn parse_dxf_leader(
    layer: &str,
    fields: &[(i32, String, usize)],
    to_mm: f64,
    visible: bool,
) -> ImportedCallout {
    let mut verts = Vec::new();
    let mut pending_x: Option<f64> = None;
    for (code, val, _) in fields {
        match *code {
            10 => pending_x = val.parse::<f64>().ok().filter(|v| v.is_finite()),
            20 => {
                if let (Some(x), Ok(y)) = (pending_x.take(), val.parse::<f64>())
                    && y.is_finite()
                {
                    verts.push([x * to_mm, y * to_mm]);
                }
            }
            _ => {}
        }
    }
    let text = field_str(fields, 304)
        .or_else(|| field_str(fields, 1))
        .map(sanitize_mtext)
        .filter(|s| !s.is_empty());
    ImportedCallout {
        layer: layer.to_owned(),
        vertices_mm: verts,
        text,
        visible,
    }
}

fn maybe_extract_title_block_text(layer: &str, text: &str, tb: &mut ImportedTitleBlock) {
    let ly = layer.to_ascii_uppercase();
    if !ly.contains("SHEET") && !ly.contains("TITLE") {
        return;
    }
    if let Some((k, v)) = text.split_once(':') {
        tb.insert_tag(k, v.to_owned());
        return;
    }
    if tb.title.is_none() {
        tb.title = Some(text.to_owned());
    } else if tb.drawing_number.is_none() {
        tb.drawing_number = Some(text.to_owned());
    }
}
