//! DXF R12 (`AC1009`) parser and 2D profile extractor.

use std::path::Path;

use cadio_model::{Point2, Profile, Segment, Turn, Unit};

use crate::contour2d::{ContourCollector, ProfileImportReport, segments_from_bulge};

use super::{DxfDrawing, DxfEntity, DxfError, DxfLayer, DxfPolylineVertex, mm_per};

/// Read a DXF file from `path`.
pub fn read_dxf(path: &Path) -> Result<DxfDrawing, DxfError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))?;
    read_dxf_str(&text)
}

/// Read a DXF file from `path` and extract validated closed 2D `Profile`s in `target_unit`.
pub fn read_dxf_profiles(path: &Path, target_unit: Unit) -> Result<Vec<Profile>, DxfError> {
    read_dxf_profiles_with_report(path, target_unit).map(|(profiles, _)| profiles)
}

/// Read a DXF file from `path` and extract validated closed 2D `Profile`s in `target_unit`,
/// returning an explicit [`ProfileImportReport`] describing exact vs skipped entities.
pub fn read_dxf_profiles_with_report(
    path: &Path,
    target_unit: Unit,
) -> Result<(Vec<Profile>, ProfileImportReport), DxfError> {
    let drawing = read_dxf(path)?;
    dxf_to_profiles_with_report(&drawing, target_unit)
}

/// Read a DXF file from `path`, returning validated `Profile`s in `target_unit` alongside
/// any `$INSUNITS` source unit declared by the file.
pub fn read_dxf_profiles_with_unit(
    path: &Path,
    target_unit: Unit,
) -> Result<(Vec<Profile>, Option<Unit>), DxfError> {
    let drawing = read_dxf(path)?;
    let unit = drawing.unit;
    let profiles = dxf_to_profiles(&drawing, target_unit)?;
    Ok((profiles, unit))
}

/// Convert a parsed `DxfDrawing` into validated closed 2D `Profile`s scaled into `target_unit`.
///
/// Honors `$INSUNITS` when present (falling back to `target_unit` when absent or unitless),
/// chains open `LINE`/`ARC` segments by endpoint proximity, expands `LWPOLYLINE`/`POLYLINE`
/// bulges into circular arcs, orients outer contours CCW and nested holes CW, and refuses
/// open, degenerate, or self-crossing geometry explicitly.
pub fn dxf_to_profiles(drawing: &DxfDrawing, target_unit: Unit) -> Result<Vec<Profile>, DxfError> {
    dxf_to_profiles_with_report(drawing, target_unit).map(|(profiles, _)| profiles)
}

/// Convert a parsed `DxfDrawing` into validated closed 2D `Profile`s scaled into `target_unit`,
/// returning an explicit [`ProfileImportReport`] recording exact vs skipped entities.
pub fn dxf_to_profiles_with_report(
    drawing: &DxfDrawing,
    target_unit: Unit,
) -> Result<(Vec<Profile>, ProfileImportReport), DxfError> {
    let source_unit = drawing.unit.unwrap_or(target_unit);
    let scale = mm_per(source_unit) / mm_per(target_unit);
    let mut collector = ContourCollector::default();
    let mut report = ProfileImportReport::default();

    for entity in &drawing.entities {
        match entity {
            DxfEntity::Line { start, end, .. } => {
                let seg = Segment::Line {
                    from: Point2::new(start[0] * scale, start[1] * scale),
                    to: Point2::new(end[0] * scale, end[1] * scale),
                };
                collector
                    .push_open_segment(seg)
                    .map_err(DxfError::InvalidProfile)?;
                report.exact_entities += 1;
            }
            DxfEntity::Circle { center, radius, .. } => {
                collector
                    .push_circle(
                        Point2::new(center[0] * scale, center[1] * scale),
                        *radius * scale,
                    )
                    .map_err(DxfError::InvalidProfile)?;
                report.exact_entities += 1;
            }
            DxfEntity::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                ..
            } => {
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(DxfError::InvalidProfile(format!(
                        "ARC radius must be positive, got {radius}"
                    )));
                }
                let r = *radius * scale;
                let c = Point2::new(center[0] * scale, center[1] * scale);
                let sweep_deg = (end_angle_deg - start_angle_deg).rem_euclid(360.0);
                if sweep_deg <= 1e-9 || (sweep_deg - 360.0).abs() <= 1e-9 {
                    collector
                        .push_circle(c, r)
                        .map_err(DxfError::InvalidProfile)?;
                } else {
                    let a0 = start_angle_deg.to_radians();
                    let a1 = end_angle_deg.to_radians();
                    let from = Point2::new(c.x + r * a0.cos(), c.y + r * a0.sin());
                    let to = Point2::new(c.x + r * a1.cos(), c.y + r * a1.sin());
                    collector
                        .push_open_segment(Segment::Arc {
                            centre: c,
                            radius: r,
                            from,
                            to,
                            turn: Turn::Ccw,
                        })
                        .map_err(DxfError::InvalidProfile)?;
                }
                report.exact_entities += 1;
            }
            DxfEntity::LwPolyline {
                closed, vertices, ..
            }
            | DxfEntity::Polyline {
                closed, vertices, ..
            } => {
                push_dxf_polyline(&mut collector, *closed, vertices, scale)?;
                report.exact_entities += 1;
            }
            DxfEntity::Text { .. } => {
                report.skipped_entities += 1;
            }
        }
    }

    let profiles = collector
        .build_profiles()
        .map_err(DxfError::InvalidProfile)?;
    Ok((profiles, report))
}

fn push_dxf_polyline(
    collector: &mut ContourCollector,
    closed_flag: bool,
    vertices: &[DxfPolylineVertex],
    scale: f64,
) -> Result<(), DxfError> {
    if vertices.len() < 2 {
        return Err(DxfError::InvalidProfile(
            "polyline has fewer than two vertices".to_owned(),
        ));
    }
    let scaled_pts: Vec<Point2> = vertices
        .iter()
        .map(|v| Point2::new(v.x * scale, v.y * scale))
        .collect();
    let max_coord = scaled_pts
        .iter()
        .flat_map(|p| [p.x.abs(), p.y.abs()])
        .fold(0.0f64, f64::max);
    let tol = 1e-6 * (1.0 + max_coord);

    let endpoints_match = scaled_pts
        .first()
        .zip(scaled_pts.last())
        .is_some_and(|(a, b)| a.distance(*b) <= tol);
    let is_closed = closed_flag || endpoints_match;

    let mut segs = Vec::new();
    for i in 0..vertices.len() - 1 {
        let mut piece = segments_from_bulge(scaled_pts[i], scaled_pts[i + 1], vertices[i].bulge)
            .map_err(DxfError::InvalidProfile)?;
        segs.append(&mut piece);
    }
    if is_closed && let (Some(&last_pt), Some(last_v)) = (scaled_pts.last(), vertices.last()) {
        let mut closing = segments_from_bulge(last_pt, scaled_pts[0], last_v.bulge)
            .map_err(DxfError::InvalidProfile)?;
        segs.append(&mut closing);
        if segs.len() < 2 {
            return Err(DxfError::InvalidProfile(
                "closed polyline degenerates to fewer than two segments".to_owned(),
            ));
        }
        collector
            .push_closed_loop(segs)
            .map_err(DxfError::InvalidProfile)?;
    } else {
        if segs.is_empty() {
            return Err(DxfError::InvalidProfile(
                "open polyline has zero-length span".to_owned(),
            ));
        }
        for seg in segs {
            collector
                .push_open_segment(seg)
                .map_err(DxfError::InvalidProfile)?;
        }
    }
    Ok(())
}

/// Parse an ASCII DXF R12 string into `DxfDrawing`.
pub fn read_dxf_str(text: &str) -> Result<DxfDrawing, DxfError> {
    let pairs = parse_pairs(text)?;
    let mut acad_version = String::new();
    let mut unit: Option<Unit> = None;
    let mut linetypes = Vec::new();
    let mut layers = Vec::new();
    let mut entities = Vec::new();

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
                return Err(DxfError::Malformed {
                    line: *line,
                    what: "SECTION missing name".to_owned(),
                });
            };
            if *sec_code != 2 {
                return Err(DxfError::Malformed {
                    line: *sec_line,
                    what: format!("expected section name group 2, got {sec_code}"),
                });
            }
            idx += 1;
            match sec_name.as_str() {
                "HEADER" => {
                    idx = parse_header_section(&pairs, idx, &mut acad_version, &mut unit)?;
                }
                "TABLES" => {
                    idx = parse_tables_section(&pairs, idx, &mut linetypes, &mut layers)?;
                }
                "ENTITIES" => {
                    saw_entities = true;
                    idx = parse_entities_section(&pairs, idx, &mut entities)?;
                }
                _ => {
                    idx = skip_to_endsec(&pairs, idx, *sec_line)?;
                }
            }
            continue;
        }
        return Err(DxfError::Malformed {
            line: *line,
            what: format!("unexpected top-level DXF record ({code}, `{val}`)"),
        });
    }

    if !saw_entities {
        return Err(DxfError::Malformed {
            line: 1,
            what: "missing ENTITIES section".to_owned(),
        });
    }

    Ok(DxfDrawing {
        acad_version,
        unit,
        linetypes,
        layers,
        entities,
    })
}

fn unit_from_insunits(code: i32, line: usize) -> Result<Option<Unit>, DxfError> {
    match code {
        0 => Ok(None),
        1 => Ok(Some(Unit::Inch)),
        4 => Ok(Some(Unit::Millimetre)),
        5 => Ok(Some(Unit::Centimetre)),
        6 => Ok(Some(Unit::Metre)),
        other => Err(DxfError::Malformed {
            line,
            what: format!("unsupported DXF $INSUNITS code {other}"),
        }),
    }
}

// ---------------------------------------------------------------------------
// DXF R12 parser
// ---------------------------------------------------------------------------

fn parse_pairs(text: &str) -> Result<Vec<(i32, String, usize)>, DxfError> {
    let lines: Vec<&str> = text.lines().collect();
    if !lines.len().is_multiple_of(2) {
        return Err(DxfError::Malformed {
            line: lines.len(),
            what: "DXF has an odd number of lines (unpaired group code)".to_owned(),
        });
    }
    let mut pairs = Vec::with_capacity(lines.len() / 2);
    for (pair_idx, chunk) in lines.as_chunks::<2>().0.iter().enumerate() {
        let code_line = pair_idx * 2 + 1;
        let code: i32 = chunk[0].trim().parse().map_err(|_| DxfError::Malformed {
            line: code_line,
            what: format!("invalid DXF group code `{}`", chunk[0].trim()),
        })?;
        pairs.push((
            code,
            chunk[1].trim_end_matches('\r').trim().to_owned(),
            code_line,
        ));
    }
    Ok(pairs)
}

fn parse_header_section(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    acad_version: &mut String,
    unit: &mut Option<Unit>,
) -> Result<usize, DxfError> {
    let mut current_var: Option<String> = None;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code == 0 && val == "ENDSEC" {
            return Ok(idx);
        }
        if *code == 9 {
            current_var = Some(val.clone());
            continue;
        }
        if let Some(var) = current_var.as_deref() {
            match (var, *code) {
                ("$ACADVER", 1) => {
                    *acad_version = val.clone();
                }
                ("$INSUNITS", 70) => {
                    let num: i32 = val.parse().map_err(|_| DxfError::Malformed {
                        line: *line,
                        what: format!("invalid $INSUNITS integer `{val}`"),
                    })?;
                    *unit = unit_from_insunits(num, *line)?;
                }
                _ => {}
            }
        }
    }
    Err(DxfError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated HEADER section".to_owned(),
    })
}

fn parse_tables_section(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    linetypes: &mut Vec<String>,
    layers: &mut Vec<DxfLayer>,
) -> Result<usize, DxfError> {
    let mut current_table: Option<String> = None;
    let mut record_kind: Option<String> = None;
    let mut name = String::new();
    let mut ltype = String::from("CONTINUOUS");
    let mut color = 7i32;

    let flush_record = |kind: Option<String>,
                        name: &mut String,
                        ltype: &mut String,
                        color: &mut i32,
                        linetypes: &mut Vec<String>,
                        layers: &mut Vec<DxfLayer>| {
        if let Some(k) = kind {
            match k.as_str() {
                "LTYPE" if !name.is_empty() => linetypes.push(name.clone()),
                "LAYER" if !name.is_empty() => layers.push(DxfLayer {
                    name: name.clone(),
                    linetype: ltype.clone(),
                    color: *color,
                }),
                _ => {}
            }
        }
        name.clear();
        *ltype = String::from("CONTINUOUS");
        *color = 7;
    };

    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code == 0 {
            flush_record(
                record_kind.take(),
                &mut name,
                &mut ltype,
                &mut color,
                linetypes,
                layers,
            );
            match val.as_str() {
                "ENDSEC" => return Ok(idx),
                "TABLE" => {
                    let Some((nc, nv, nl)) = pairs.get(idx) else {
                        return Err(DxfError::Malformed {
                            line: *line,
                            what: "TABLE missing name".to_owned(),
                        });
                    };
                    if *nc != 2 {
                        return Err(DxfError::Malformed {
                            line: *nl,
                            what: format!("expected table name group 2, got {nc}"),
                        });
                    }
                    current_table = Some(nv.clone());
                    idx += 1;
                }
                "ENDTAB" => {
                    current_table = None;
                }
                other if current_table.as_deref() == Some(other) => {
                    record_kind = Some(other.to_owned());
                }
                _ => {}
            }
            continue;
        }
        if record_kind.is_some() {
            match *code {
                2 => name = val.clone(),
                6 => ltype = val.clone(),
                62 => {
                    color = val.parse().map_err(|_| DxfError::Malformed {
                        line: *line,
                        what: format!("invalid layer color `{val}`"),
                    })?;
                }
                _ => {}
            }
        }
    }
    Err(DxfError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated TABLES section".to_owned(),
    })
}

fn parse_entities_section(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    entities: &mut Vec<DxfEntity>,
) -> Result<usize, DxfError> {
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code != 0 {
            return Err(DxfError::Malformed {
                line: *line,
                what: format!("expected entity start group 0, got {code}"),
            });
        }
        if val == "ENDSEC" {
            return Ok(idx);
        }
        let kind = val.as_str();
        let entity_line = *line;
        if kind == "LWPOLYLINE" {
            let (entity, next_idx) = parse_lwpolyline(pairs, idx, entity_line)?;
            idx = next_idx;
            entities.push(entity);
            continue;
        }
        if kind == "POLYLINE" {
            let (entity, next_idx) = parse_polyline(pairs, idx, entity_line)?;
            idx = next_idx;
            entities.push(entity);
            continue;
        }

        let mut layer = String::from("0");
        let mut x1 = 0.0f64;
        let mut y1 = 0.0f64;
        let mut x2 = 0.0f64;
        let mut y2 = 0.0f64;
        let mut has_align_pt = false;
        let mut halign: u8 = 0;
        let mut radius = None;
        let mut start_angle = None;
        let mut end_angle = None;
        let mut text_val = None;

        while idx < pairs.len() && pairs[idx].0 != 0 {
            let (ec, ev, el) = &pairs[idx];
            idx += 1;
            let parse_f64 = |s: &str| parse_dxf_f64(s, *el);
            match *ec {
                1 => text_val = Some(ev.clone()),
                8 => layer = ev.clone(),
                10 => x1 = parse_f64(ev)?,
                20 => y1 = parse_f64(ev)?,
                11 => {
                    x2 = parse_f64(ev)?;
                    has_align_pt = true;
                }
                21 => {
                    y2 = parse_f64(ev)?;
                    has_align_pt = true;
                }
                40 => radius = Some(parse_f64(ev)?),
                50 => start_angle = Some(parse_f64(ev)?),
                51 => end_angle = Some(parse_f64(ev)?),
                72 => {
                    halign = ev
                        .trim()
                        .parse::<i32>()
                        .ok()
                        .filter(|v| (0..=2).contains(v))
                        .unwrap_or(0) as u8;
                }
                _ => {}
            }
        }

        match kind {
            "LINE" => {
                entities.push(DxfEntity::Line {
                    layer,
                    start: [x1, y1],
                    end: [x2, y2],
                });
            }
            "CIRCLE" => {
                let r = radius.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "CIRCLE missing radius (group 40)".to_owned(),
                })?;
                if r <= 0.0 {
                    return Err(DxfError::Malformed {
                        line: entity_line,
                        what: format!("CIRCLE radius must be positive, got {r}"),
                    });
                }
                entities.push(DxfEntity::Circle {
                    layer,
                    center: [x1, y1],
                    radius: r,
                });
            }
            "ARC" => {
                let r = radius.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "ARC missing radius (group 40)".to_owned(),
                })?;
                if r <= 0.0 {
                    return Err(DxfError::Malformed {
                        line: entity_line,
                        what: format!("ARC radius must be positive, got {r}"),
                    });
                }
                let s = start_angle.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "ARC missing start angle (group 50)".to_owned(),
                })?;
                let e = end_angle.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "ARC missing end angle (group 51)".to_owned(),
                })?;
                entities.push(DxfEntity::Arc {
                    layer,
                    center: [x1, y1],
                    radius: r,
                    start_angle_deg: s,
                    end_angle_deg: e,
                });
            }
            "TEXT" => {
                let h = radius.unwrap_or(2.5);
                if h <= 0.0 {
                    return Err(DxfError::Malformed {
                        line: entity_line,
                        what: format!("TEXT height must be positive, got {h}"),
                    });
                }
                let position = if halign != 0 && has_align_pt {
                    [x2, y2]
                } else {
                    [x1, y1]
                };
                entities.push(DxfEntity::Text {
                    layer,
                    position,
                    height: h,
                    rotation_deg: start_angle.unwrap_or(0.0),
                    text: text_val.unwrap_or_default(),
                    halign,
                });
            }
            other => {
                return Err(DxfError::UnsupportedEntity {
                    entity: other.to_owned(),
                    line: entity_line,
                });
            }
        }
    }
    Err(DxfError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated ENTITIES section".to_owned(),
    })
}

fn skip_to_endsec(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    start_line: usize,
) -> Result<usize, DxfError> {
    while idx < pairs.len() {
        let (code, val, _) = &pairs[idx];
        idx += 1;
        if *code == 0 && val == "ENDSEC" {
            return Ok(idx);
        }
    }
    Err(DxfError::Malformed {
        line: start_line,
        what: "unterminated SECTION".to_owned(),
    })
}

fn parse_dxf_f64(s: &str, line: usize) -> Result<f64, DxfError> {
    let v: f64 = s.parse().map_err(|_| DxfError::Malformed {
        line,
        what: format!("invalid DXF coordinate `{s}`"),
    })?;
    if !v.is_finite() {
        return Err(DxfError::Malformed {
            line,
            what: "non-finite DXF coordinate".to_owned(),
        });
    }
    Ok(v)
}

fn parse_dxf_i32(s: &str, line: usize) -> Result<i32, DxfError> {
    s.parse().map_err(|_| DxfError::Malformed {
        line,
        what: format!("invalid DXF integer `{s}`"),
    })
}

fn parse_lwpolyline(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    entity_line: usize,
) -> Result<(DxfEntity, usize), DxfError> {
    let mut layer = String::from("0");
    let mut flags = 0i32;
    let mut vertices = Vec::new();
    let mut current: Option<(f64, Option<f64>, f64)> = None;

    while idx < pairs.len() && pairs[idx].0 != 0 {
        let (ec, ev, el) = &pairs[idx];
        idx += 1;
        match *ec {
            8 => layer = ev.clone(),
            70 => flags = parse_dxf_i32(ev, *el)?,
            10 => {
                if let Some((x, y_opt, bulge)) = current.take() {
                    let y = y_opt.ok_or_else(|| DxfError::Malformed {
                        line: entity_line,
                        what: "LWPOLYLINE vertex missing Y coordinate (group 20)".to_owned(),
                    })?;
                    vertices.push(DxfPolylineVertex { x, y, bulge });
                }
                current = Some((parse_dxf_f64(ev, *el)?, None, 0.0));
            }
            20 => {
                let y = parse_dxf_f64(ev, *el)?;
                let Some((_, y_opt, _)) = current.as_mut() else {
                    return Err(DxfError::Malformed {
                        line: *el,
                        what: "LWPOLYLINE Y coordinate (group 20) without X (group 10)".to_owned(),
                    });
                };
                *y_opt = Some(y);
            }
            42 => {
                let bulge = parse_dxf_f64(ev, *el)?;
                if let Some((_, _, b)) = current.as_mut() {
                    *b = bulge;
                }
            }
            _ => {}
        }
    }

    if let Some((x, y_opt, bulge)) = current.take() {
        let y = y_opt.ok_or_else(|| DxfError::Malformed {
            line: entity_line,
            what: "LWPOLYLINE vertex missing Y coordinate (group 20)".to_owned(),
        })?;
        vertices.push(DxfPolylineVertex { x, y, bulge });
    }

    if vertices.is_empty() {
        return Err(DxfError::Malformed {
            line: entity_line,
            what: "LWPOLYLINE has no vertices".to_owned(),
        });
    }

    Ok((
        DxfEntity::LwPolyline {
            layer,
            closed: (flags & 1) != 0,
            vertices,
        },
        idx,
    ))
}

fn parse_polyline(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    entity_line: usize,
) -> Result<(DxfEntity, usize), DxfError> {
    let mut layer = String::from("0");
    let mut flags = 0i32;

    while idx < pairs.len() && pairs[idx].0 != 0 {
        let (ec, ev, el) = &pairs[idx];
        idx += 1;
        match *ec {
            8 => layer = ev.clone(),
            70 => flags = parse_dxf_i32(ev, *el)?,
            _ => {}
        }
    }

    if (flags & (16 | 64)) != 0 {
        return Err(DxfError::UnsupportedEntity {
            entity: "POLYLINE_MESH".to_owned(),
            line: entity_line,
        });
    }

    let mut vertices = Vec::new();
    let mut saw_seqend = false;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        if *code != 0 {
            return Err(DxfError::Malformed {
                line: *line,
                what: format!("expected VERTEX or SEQEND group 0, got {code}"),
            });
        }
        if val == "SEQEND" {
            idx += 1;
            while idx < pairs.len() && pairs[idx].0 != 0 {
                idx += 1;
            }
            saw_seqend = true;
            break;
        }
        if val != "VERTEX" {
            return Err(DxfError::Malformed {
                line: *line,
                what: format!("expected VERTEX or SEQEND inside POLYLINE, got `{val}`"),
            });
        }
        idx += 1;
        let mut x = None;
        let mut y = None;
        let mut bulge = 0.0;
        while idx < pairs.len() && pairs[idx].0 != 0 {
            let (vc, vv, vl) = &pairs[idx];
            idx += 1;
            match *vc {
                10 => x = Some(parse_dxf_f64(vv, *vl)?),
                20 => y = Some(parse_dxf_f64(vv, *vl)?),
                42 => bulge = parse_dxf_f64(vv, *vl)?,
                _ => {}
            }
        }
        let vx = x.ok_or_else(|| DxfError::Malformed {
            line: *line,
            what: "VERTEX missing X coordinate (group 10)".to_owned(),
        })?;
        let vy = y.ok_or_else(|| DxfError::Malformed {
            line: *line,
            what: "VERTEX missing Y coordinate (group 20)".to_owned(),
        })?;
        vertices.push(DxfPolylineVertex {
            x: vx,
            y: vy,
            bulge,
        });
    }

    if !saw_seqend {
        return Err(DxfError::Malformed {
            line: entity_line,
            what: "unterminated POLYLINE missing SEQEND".to_owned(),
        });
    }
    if vertices.is_empty() {
        return Err(DxfError::Malformed {
            line: entity_line,
            what: "POLYLINE has no VERTEX records".to_owned(),
        });
    }

    Ok((
        DxfEntity::Polyline {
            layer,
            closed: (flags & 1) != 0,
            vertices,
        },
        idx,
    ))
}
