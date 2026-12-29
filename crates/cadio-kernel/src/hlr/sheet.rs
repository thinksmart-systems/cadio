//! Detail/auxiliary views, associative annotation re-evaluation, and drawing-sheet layout.

use cadio_model::drawing::{
    AnnotationGeometry, DatumSymbol, DetailCrop, DrawingAnnotation, DrawingError, DrawingSheet,
    DrawingViewSpec, LinetypeSemantic, Placement, StandardView, ToleranceSpec,
};

use super::*;

/// The callout a detail or auxiliary view places on the sheet: its boundary, its leader and
/// its label anchor.
///
/// The boundary stays in the coordinate space of the view that carries the callout, so the
/// sheet placement scales it exactly like the geometry it encircles.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CalloutBoundary {
    pub boundary: Vec<ProjectedCurve2D>,
    /// Where the leader touches the boundary.
    pub attach: [f64; 2],
    /// Where the label is anchored.
    pub label_anchor: [f64; 2],
    pub label: String,
}

/// A detail view: a parent view's geometry cropped to a region, rescaled independently,
/// with the callout the parent sheet draws around the crop.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DetailView {
    pub crop: DetailCrop,
    /// The detail's own drawing scale: `2.0` is 2:1.
    pub scale: f64,
    /// Cropped geometry, translated so the crop centre is the origin and scaled by `scale`.
    pub segments: Vec<ProjectedSegment>,
    pub bounds_min: [f64; 2],
    pub bounds_max: [f64; 2],
    pub label: String,
    /// The callout, stated in the parent view's coordinates.
    pub callout: CalloutBoundary,
}

impl DetailView {
    /// The detail as a [`DrawingProjection`] in its own local coordinates.
    pub fn to_projection(&self, view: ProjectionView) -> DrawingProjection {
        DrawingProjection {
            view,
            bounds_min: self.bounds_min,
            bounds_max: self.bounds_max,
            segments: self.segments.clone(),
        }
    }

    pub fn size(&self) -> [f64; 2] {
        [
            (self.bounds_max[0] - self.bounds_min[0]).max(0.0),
            (self.bounds_max[1] - self.bounds_min[1]).max(0.0),
        ]
    }
}

/// The callout boundary a crop states around its region, in the parent view's coordinates.
pub(super) fn detail_callout(crop: DetailCrop, label: &str) -> CalloutBoundary {
    let center = crop.center_mm();
    match crop {
        DetailCrop::Circular { radius_mm, .. } => {
            let dir = FRAC_PI_4;
            let attach = [
                center[0] + radius_mm * dir.cos(),
                center[1] + radius_mm * dir.sin(),
            ];
            let reach = radius_mm + radius_mm.max(1.0) * 0.25;
            CalloutBoundary {
                boundary: vec![ProjectedCurve2D::Circle {
                    center,
                    radius: radius_mm,
                }],
                attach,
                label_anchor: [center[0] + reach * dir.cos(), center[1] + reach * dir.sin()],
                label: label.to_owned(),
            }
        }
        DetailCrop::Rectangular { min_mm, max_mm } => {
            let corners = [
                [min_mm[0], min_mm[1]],
                [max_mm[0], min_mm[1]],
                [max_mm[0], max_mm[1]],
                [min_mm[0], max_mm[1]],
            ];
            let boundary = (0..4)
                .map(|i| ProjectedCurve2D::Line {
                    start: corners[i],
                    end: corners[(i + 1) % 4],
                })
                .collect();
            let step = (max_mm[0] - min_mm[0]).max(max_mm[1] - min_mm[1]).max(1.0) * 0.25;
            CalloutBoundary {
                boundary,
                attach: [max_mm[0], max_mm[1]],
                label_anchor: [max_mm[0] + step, max_mm[1] + step],
                label: label.to_owned(),
            }
        }
    }
}

/// Crop a parent view to a detail region and rescale it independently.
///
/// Fully contained curves stay exact `Line`/`Arc`/`Circle`; a curve that crosses the crop is
/// split and every surviving piece is stated as a line segment, so a detail never draws
/// geometry the parent did not have.
pub fn detail_view(
    parent: &DrawingProjection,
    crop: DetailCrop,
    scale: f64,
    label: &str,
    tolerance: Tolerance,
) -> Result<DetailView, KernelError> {
    crop.validate().map_err(|_| KernelError::Degenerate {
        what: "detail crop states no extent",
    })?;
    if !scale.is_finite() || scale <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "detail view scale must be positive and finite",
        });
    }
    let size = parent.bounds_size();
    let scene_scale = size[0].max(size[1]).max(1.0);
    let linear = if tolerance.linear().is_finite() && tolerance.linear() > 0.0 {
        tolerance.linear()
    } else {
        Tolerance::for_scale(scene_scale).linear()
    };
    let tol_2d = linear.max(scene_scale * 1e-9);
    let center = crop.center_mm();

    let mut segments = Vec::new();
    for seg in &parent.segments {
        for curve in clip_curve_to_crop(seg.curve, crop, tol_2d) {
            segments.push(ProjectedSegment {
                curve: scale_curve_about(curve, center, scale),
                kind: seg.kind,
                source_body: seg.source_body.clone(),
                source_edge: seg.source_edge.clone(),
            });
        }
    }
    sort_segments_canonically(&mut segments);
    let (bounds_min, bounds_max) = compute_bounds(&segments);
    Ok(DetailView {
        crop,
        scale,
        segments,
        bounds_min,
        bounds_max,
        label: label.to_owned(),
        callout: detail_callout(crop, label),
    })
}

/// Project a scene along an arbitrary viewing direction, with an optional up-axis hint.
///
/// The direction is the camera's forward axis (from the viewer into the scene), the same
/// sense [`ProjectionView::Custom`] reads it. A zero or non-finite direction, and an up hint
/// parallel to it, are refused rather than silently replaced.
pub fn auxiliary_view(
    scene: &[(&str, &Body)],
    direction: [f64; 3],
    up: Option<[f64; 3]>,
    tolerance: Tolerance,
) -> Result<DrawingProjection, KernelError> {
    if !direction.iter().all(|v| v.is_finite()) {
        return Err(KernelError::Degenerate {
            what: "auxiliary view direction must be finite",
        });
    }
    let forward = Vector3::new(direction[0], direction[1], direction[2]);
    let Some(unit) = forward.normalized() else {
        return Err(KernelError::Degenerate {
            what: "auxiliary view direction must be non-zero",
        });
    };
    let up_hint = match up {
        Some(hint) => {
            if !hint.iter().all(|v| v.is_finite()) {
                return Err(KernelError::Degenerate {
                    what: "auxiliary view up axis must be finite",
                });
            }
            let hint = Vector3::new(hint[0], hint[1], hint[2]);
            let Some(hint) = hint.normalized() else {
                return Err(KernelError::Degenerate {
                    what: "auxiliary view up axis must be non-zero",
                });
            };
            if unit.cross(hint).length() <= 1e-9 {
                return Err(KernelError::Degenerate {
                    what: "auxiliary view up axis is parallel to its direction",
                });
            }
            [hint.x, hint.y, hint.z]
        }
        None if unit.z.abs() < 0.9 => [0.0, 0.0, 1.0],
        None => [0.0, 1.0, 0.0],
    };
    Ok(project_scene(
        scene,
        ProjectionView::Custom {
            direction: [unit.x, unit.y, unit.z],
            up: up_hint,
        },
        tolerance,
    ))
}

/// One resolved measurement of an associative annotation, in view millimetres.
pub(super) fn measure_edge(
    edge_curve: &CurveDef,
    basis: &CameraBasis,
) -> ([f64; 2], f64, Vec<[f64; 2]>) {
    let steps = match edge_curve {
        CurveDef::Line { .. } => 2,
        _ => 64,
    };
    let samples: Vec<[f64; 2]> = (0..=steps)
        .map(|i| edge_curve.point_at(i as f64 / steps as f64))
        .map(|point| basis.project(point).0)
        .collect();
    let center = match edge_curve {
        CurveDef::Circle { centre, .. } => basis.project(*centre).0,
        _ => {
            let cx = samples.iter().map(|p| p[0]).sum::<f64>() / samples.len() as f64;
            let cy = samples.iter().map(|p| p[1]).sum::<f64>() / samples.len() as f64;
            [cx, cy]
        }
    };
    let radius = if matches!(edge_curve, CurveDef::Line { .. }) {
        dist_2d(samples[0], samples[1]) * 0.5
    } else {
        samples
            .iter()
            .map(|p| dist_2d(*p, center))
            .fold(0.0_f64, f64::max)
    };
    (center, radius, samples)
}

/// Re-evaluate one annotation from the live model entity it is associated with.
///
/// The annotation keeps its shape, leader angle and offset *rule* — an associative linear
/// dimension still measures along the axis it was drawn on, and a diameter dimension still
/// leads out at the same angle — while its anchors and value follow the B-Rep. A target the
/// model no longer states is refused by name rather than dropped.
pub fn remeasure_annotation(
    scene: &[(&str, &Body)],
    view: ProjectionView,
    annotation: &DrawingAnnotation,
) -> Result<AnnotationGeometry, DrawingError> {
    let Some(target) = &annotation.associative else {
        return Ok(annotation.geometry.clone());
    };
    target.validate()?;
    let Some(entity_id) = target.entity_id else {
        return Err(DrawingError::FeatureOnlyAssociation {
            body: target.body.clone(),
        });
    };
    let body = scene
        .iter()
        .find(|(name, _)| *name == target.body)
        .map(|(_, body)| *body)
        .ok_or_else(|| DrawingError::UnknownBody {
            name: target.body.clone(),
        })?;
    let curve = body
        .edge(entity_id)
        .and_then(|edge| body.curve(edge.curve))
        .ok_or_else(|| DrawingError::DanglingAssociation {
            body: target.body.clone(),
            entity: entity_id,
        })?;
    let basis = CameraBasis::from_view(view);
    if let AnnotationGeometry::Diameter { leader_angle, .. } = annotation.geometry {
        let CurveDef::Circle { centre, radius, .. } = curve else {
            return Err(DrawingError::NotMeasurable {
                what: "a diameter dimension requires a circular model edge",
            });
        };
        let diameter = 2.0 * radius;
        return Ok(AnnotationGeometry::Diameter {
            center_mm: basis.project(*centre).0,
            radius_mm: *radius,
            leader_angle,
            value_mm: diameter,
            label: format!("Ø{diameter:.2}"),
        });
    }
    let (center, radius, samples) = measure_edge(curve, &basis);
    Ok(match annotation.geometry {
        AnnotationGeometry::Radius { leader_angle, .. } => AnnotationGeometry::Radius {
            center_mm: center,
            radius_mm: radius,
            leader_angle,
            value_mm: radius,
            label: format!("R{radius:.2}"),
        },
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            ..
        } => {
            let axis = sub_2d(end_mm, start_mm);
            let len = norm_2d(axis);
            if len <= 1e-12 || samples.is_empty() {
                return Err(DrawingError::NotMeasurable {
                    what: "linear associative dimension without an axis",
                });
            }
            let dir = [axis[0] / len, axis[1] / len];
            let normal = [-dir[1], dir[0]];
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            let mut low_point = samples[0];
            for sample in &samples {
                let t = dot_2d(*sample, dir);
                if t < low {
                    low = t;
                    low_point = *sample;
                }
                high = high.max(t);
            }
            let stand_off = dot_2d(sub_2d(offset_mm, start_mm), normal);
            // The witnesses define the measurement axis. Only the dimension
            // line is offset, so resolving the result again keeps its stand-off.
            let end = std::array::from_fn(|i| low_point[i] + dir[i] * (high - low));
            AnnotationGeometry::Linear {
                start_mm: low_point,
                end_mm: end,
                offset_mm: std::array::from_fn(|i| {
                    (low_point[i] + end[i]) * 0.5 + normal[i] * stand_off
                }),
                value_mm: high - low,
                label: format!("{:.2}", high - low),
            }
        }
        _ => {
            return Err(DrawingError::NotMeasurable {
                what: "annotation shape is not measurable from an edge",
            });
        }
    })
}

/// Re-evaluate an annotation, keeping its tolerance, its datum references and its association.
pub fn reevaluate_annotation(
    scene: &[(&str, &Body)],
    view: ProjectionView,
    annotation: &DrawingAnnotation,
) -> Result<DrawingAnnotation, DrawingError> {
    let mut updated = annotation.clone();
    updated.geometry = remeasure_annotation(scene, view, annotation)?;
    Ok(updated)
}

/// Format a measured value with its tolerance in UTF-8 (`±`) or 7-bit ASCII (`+/-`).
pub fn format_toleranced_value(value: f64, tolerance: ToleranceSpec, utf8: bool) -> String {
    let base = format!("{value:.2}");
    match tolerance {
        ToleranceSpec::None => base,
        ToleranceSpec::Symmetric { plus_minus } => {
            let sign = if utf8 { "±" } else { "+/-" };
            format!("{base} {sign}{plus_minus:.2}")
        }
        ToleranceSpec::Limits { upper, lower } => format!("{base} [{lower:.2} .. {upper:.2}]"),
    }
}

/// The caption an annotation is drawn with, honoring any explicit `label_override` (such as
/// an imported DXF dimension text override) before falling back to [`annotation_label`].
pub fn resolved_annotation_label(annotation: &ResolvedAnnotation, utf8: bool) -> String {
    if let Some(override_text) = annotation
        .label_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if utf8 {
            return override_text.to_owned();
        }
        return override_text
            .replace('\u{00D8}', "%%c")
            .replace('\u{00B1}', "%%p")
            .replace('\u{00B0}', "%%d");
    }
    annotation_label(&annotation.geometry, annotation.tolerance, utf8)
}

/// The caption an annotation is drawn with, tolerance included.
pub fn annotation_label(
    geometry: &AnnotationGeometry,
    tolerance: ToleranceSpec,
    utf8: bool,
) -> String {
    match geometry {
        AnnotationGeometry::Linear { value_mm, .. } => {
            format_toleranced_value(*value_mm, tolerance, utf8)
        }
        AnnotationGeometry::Diameter { value_mm, .. } => {
            let prefix = if utf8 { "Ø" } else { "%%c" };
            format!(
                "{prefix}{}",
                format_toleranced_value(*value_mm, tolerance, utf8)
            )
        }
        AnnotationGeometry::Radius { value_mm, .. } => {
            format!("R{}", format_toleranced_value(*value_mm, tolerance, utf8))
        }
        AnnotationGeometry::Angular { value_radians, .. } => {
            let degrees = value_radians.to_degrees();
            if utf8 {
                format!("{degrees:.1}°")
            } else {
                format!("{degrees:.1} deg")
            }
        }
        AnnotationGeometry::Chamfer {
            length_mm,
            angle_radians,
            ..
        } => {
            let degrees = angle_radians.to_degrees();
            if utf8 {
                format!("C{length_mm:.2} {degrees:.0}°")
            } else {
                format!("C{length_mm:.2} {degrees:.0} deg")
            }
        }
        AnnotationGeometry::CenterMark { .. } => String::new(),
        AnnotationGeometry::LeaderNote { text, .. } => text.clone(),
        AnnotationGeometry::BomBalloon { item_number, .. } => item_number.to_string(),
    }
}

/// The linetype a projected segment is drawn with.
pub fn linetype_of(kind: ProjectedEdgeKind) -> LinetypeSemantic {
    match kind {
        ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette => {
            LinetypeSemantic::VisibleThick
        }
        ProjectedEdgeKind::Hidden => LinetypeSemantic::HiddenDashed,
        ProjectedEdgeKind::Centerline => LinetypeSemantic::Centerline,
        ProjectedEdgeKind::Hatch => LinetypeSemantic::Hatch,
    }
}

/// One drawable curve of a resolved sheet, in sheet millimetres.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedCurve {
    pub curve: ProjectedCurve2D,
    pub linetype: LinetypeSemantic,
}

/// A callout placed on a sheet, in sheet millimetres.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedCallout {
    pub boundary: Vec<ProjectedCurve2D>,
    pub attach: [f64; 2],
    pub label_anchor: [f64; 2],
    pub label: String,
}

/// A datum feature symbol placed on a sheet, in sheet millimetres.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ResolvedDatum {
    pub label: char,
    pub anchor_mm: [f64; 2],
    pub tag_mm: [f64; 2],
}

/// An annotation placed on a sheet, in sheet millimetres, with its tolerance and datums.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedAnnotation {
    pub geometry: AnnotationGeometry,
    pub tolerance: ToleranceSpec,
    pub datums: Vec<ResolvedDatum>,
    pub linetype: LinetypeSemantic,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_height_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_rotation_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_anchor: Option<String>,
}

/// One view placed on a resolved sheet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedView {
    pub name: String,
    pub label: String,
    /// The view's sheet footprint, lower-left then upper-right, in millimetres.
    pub bounds_mm: ([f64; 2], [f64; 2]),
    pub curves: Vec<ResolvedCurve>,
    pub callouts: Vec<ResolvedCallout>,
    pub annotations: Vec<ResolvedAnnotation>,
}

impl ResolvedView {
    pub fn size_mm(&self) -> [f64; 2] {
        [
            (self.bounds_mm.1[0] - self.bounds_mm.0[0]).max(0.0),
            (self.bounds_mm.1[1] - self.bounds_mm.0[1]).max(0.0),
        ]
    }
}

/// A drawing sheet resolved into drawable geometry in exact sheet millimetres.
///
/// Everything a writer needs is stated here: sheet size, title block, placed curves with their
/// linetype semantics, callouts, and annotations with tolerances and datum flags. The writers
/// add no geometry of their own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedSheet {
    pub size_mm: [f64; 2],
    pub title_block: TitleBlock,
    pub views: Vec<ResolvedView>,
}

/// One view resolved into view-local geometry, before sheet placement.
pub(super) struct ViewDraft {
    label: String,
    curves: Vec<ProjectedSegment>,
    break_curves: Vec<ResolvedCurve>,
    bounds_min: [f64; 2],
    bounds_max: [f64; 2],
    callouts: Vec<CalloutBoundary>,
    annotations: Vec<AnnotationGeometry>,
    tolerances: Vec<ToleranceSpec>,
    datums: Vec<Vec<DatumSymbol>>,
    label_overrides: Vec<Option<String>>,
    direction: ProjectionView,
    placement: Placement,
}

pub(super) fn standard_projection(view: StandardView) -> ProjectionView {
    match view {
        StandardView::Front => ProjectionView::Front,
        StandardView::Back => ProjectionView::Back,
        StandardView::Top => ProjectionView::Top,
        StandardView::Bottom => ProjectionView::Bottom,
        StandardView::Left => ProjectionView::Left,
        StandardView::Right => ProjectionView::Right,
    }
}

pub(super) fn view_projection(
    spec: &DrawingViewSpec,
    scene: &[(&str, &Body)],
    tol: Tolerance,
) -> Result<DrawingProjection, KernelError> {
    Ok(match spec {
        DrawingViewSpec::Orthographic { view, .. } => {
            project_scene(scene, standard_projection(*view), tol)
        }
        DrawingViewSpec::Isometric { .. } => project_scene(scene, ProjectionView::Iso, tol),
        DrawingViewSpec::Section {
            plane_origin_mm,
            plane_normal,
            direction,
            up,
            ..
        } => {
            let plane = SectionPlane::new(*plane_origin_mm, *plane_normal)?;
            project_section_view(
                scene,
                plane,
                ProjectionView::Custom {
                    direction: *direction,
                    up: *up,
                },
                tol,
            )
        }
        DrawingViewSpec::Auxiliary { direction, up, .. } => {
            auxiliary_view(scene, *direction, *up, tol)?
        }
        // A detail crops an already projected parent, so it states no projection of its own.
        DrawingViewSpec::Detail { .. } => DrawingProjection {
            view: ProjectionView::Front,
            bounds_min: [0.0, 0.0],
            bounds_max: [0.0, 0.0],
            segments: Vec::new(),
        },
    })
}

struct PendingBalloon {
    slot_index: usize,
    occurrence_id: String,
    definition_id: String,
    item_number: u32,
    radius_mm: f64,
}

fn resolve_view_balloons(
    projection: &DrawingProjection,
    scene: &[(&str, &Body)],
    bom: Option<&BomLookup>,
    pending: &[PendingBalloon],
    annotations: &mut [AnnotationGeometry],
) -> Result<(), DrawingError> {
    if pending.is_empty() {
        return Ok(());
    }
    let scene_ids: BTreeSet<&str> = scene.iter().map(|(name, _)| *name).collect();
    let mut targets = Vec::with_capacity(pending.len());
    for entry in pending {
        if !scene_ids.contains(entry.occurrence_id.as_str()) {
            return Err(DrawingError::InvalidBalloonTarget {
                occurrence: entry.occurrence_id.clone(),
                reason: "occurrence was removed or is no longer visible in the scene".to_owned(),
            });
        }
        let (definition_id, item_number) = match bom {
            Some(map) => map.get(&entry.occurrence_id).cloned().ok_or_else(|| {
                DrawingError::InvalidBalloonTarget {
                    occurrence: entry.occurrence_id.clone(),
                    reason: "occurrence is no longer present in the bill of materials".to_owned(),
                }
            })?,
            None => (entry.definition_id.clone(), entry.item_number),
        };
        targets.push(BomBalloonTarget {
            occurrence_id: entry.occurrence_id.clone(),
            definition_id,
            item_number,
        });
    }
    let radius_mm = pending
        .iter()
        .map(|entry| entry.radius_mm)
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let config = BalloonLayoutConfig {
        radius_mm,
        min_clearance_mm: (radius_mm * 0.55).max(1.5),
        rail_offset_mm: (radius_mm * 2.2).max(8.0),
    };
    let placed = layout_bom_balloons(projection, &targets, config)?;
    for (entry, geom) in pending.iter().zip(placed) {
        annotations[entry.slot_index] = geom;
    }
    Ok(())
}

pub(super) fn draft_view(
    name: &str,
    spec: &DrawingViewSpec,
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    bom: Option<&BomLookup>,
    tol: Tolerance,
) -> Result<ViewDraft, DrawingError> {
    let direction = match spec {
        DrawingViewSpec::Orthographic { view, .. } => standard_projection(*view),
        DrawingViewSpec::Isometric { .. } => ProjectionView::Iso,
        DrawingViewSpec::Section { direction, up, .. } => ProjectionView::Custom {
            direction: *direction,
            up: *up,
        },
        DrawingViewSpec::Auxiliary { direction, up, .. } => ProjectionView::Custom {
            direction: *direction,
            up: up.unwrap_or([0.0, 0.0, 1.0]),
        },
        DrawingViewSpec::Detail { .. } => ProjectionView::Front,
    };
    let mut projection = match spec {
        DrawingViewSpec::Detail { .. } => DrawingProjection {
            view: direction,
            bounds_min: [0.0, 0.0],
            bounds_max: [0.0, 0.0],
            segments: Vec::new(),
        },
        _ => view_projection(spec, scene, tol).map_err(|err| DrawingError::Degenerate {
            what: match err {
                KernelError::Degenerate { what } => what,
                _ => "view projection",
            },
        })?,
    };

    let mut annotations = Vec::new();
    let mut tolerances = Vec::new();
    let mut datums = Vec::new();
    let mut label_overrides = Vec::new();
    let mut pending_balloons = Vec::new();
    for annotation in sheet.annotations_of(name) {
        if let AnnotationGeometry::BomBalloon {
            radius_mm,
            item_number,
            occurrence_id,
            definition_id,
            ..
        } = &annotation.geometry
        {
            pending_balloons.push(PendingBalloon {
                slot_index: annotations.len(),
                occurrence_id: occurrence_id.clone(),
                definition_id: definition_id.clone(),
                item_number: *item_number,
                radius_mm: *radius_mm,
            });
            annotations.push(annotation.geometry.clone());
        } else {
            annotations.push(remeasure_annotation(scene, direction, annotation)?);
        }
        tolerances.push(annotation.tolerance);
        datums.push(annotation.datums.clone());
        label_overrides.push(annotation.label_override.clone());
    }

    let mut break_curves = Vec::new();
    if let DrawingViewSpec::Orthographic { breaks, .. } = spec
        && !breaks.is_empty()
    {
        let broken = apply_break_view(name, &projection, breaks)?;
        projection = broken.projection;
        break_curves = broken.break_curves;
        let mapper = &broken.mapper;
        for (idx, geom) in annotations.iter_mut().enumerate() {
            if !matches!(geom, AnnotationGeometry::BomBalloon { .. }) {
                *geom = geom.map_points(|p| mapper.map_point(p), 1.0);
            }
            for datum in &mut datums[idx] {
                datum.anchor_mm = mapper.map_point(datum.anchor_mm);
            }
        }
    }

    resolve_view_balloons(&projection, scene, bom, &pending_balloons, &mut annotations)?;

    Ok(ViewDraft {
        label: spec.label(),
        curves: projection.segments,
        break_curves,
        bounds_min: projection.bounds_min,
        bounds_max: projection.bounds_max,
        callouts: Vec::new(),
        annotations,
        tolerances,
        datums,
        label_overrides,
        direction,
        placement: spec.placement(),
    })
}

/// Resolve a formal drawing sheet into drawable geometry, honouring the authored placements.
pub fn resolve_drawing_sheet(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    title_block: TitleBlock,
    tol: Tolerance,
) -> Result<ResolvedSheet, DrawingError> {
    resolve_sheet(sheet, scene, None, title_block, tol, false)
}

/// Resolve a formal drawing sheet, synchronizing persisted BOM callout balloons with `bom`.
pub fn resolve_drawing_sheet_with_bom(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    bom: &BomLookup,
    title_block: TitleBlock,
    tol: Tolerance,
) -> Result<ResolvedSheet, DrawingError> {
    resolve_sheet(sheet, scene, Some(bom), title_block, tol, false)
}

/// Resolve a formal drawing sheet, laying its views out in a deterministic non-overlapping grid.
///
/// Rows run left to right in view-name order and wrap at the sheet's right margin; a sheet with
/// no room left for a view is refused rather than drawn over the title block.
pub fn resolve_drawing_sheet_laid_out(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    title_block: TitleBlock,
    tol: Tolerance,
) -> Result<ResolvedSheet, DrawingError> {
    resolve_sheet(sheet, scene, None, title_block, tol, true)
}

/// Resolve a formal drawing sheet laid out in a grid, synchronizing BOM callout balloons with `bom`.
pub fn resolve_drawing_sheet_laid_out_with_bom(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    bom: &BomLookup,
    title_block: TitleBlock,
    tol: Tolerance,
) -> Result<ResolvedSheet, DrawingError> {
    resolve_sheet(sheet, scene, Some(bom), title_block, tol, true)
}

pub(super) fn resolve_sheet(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    bom: Option<&BomLookup>,
    title_block: TitleBlock,
    tol: Tolerance,
    laid_out: bool,
) -> Result<ResolvedSheet, DrawingError> {
    sheet.validate()?;
    let mut drafts: BTreeMap<String, ViewDraft> = BTreeMap::new();

    for (name, spec) in &sheet.views {
        if spec.detail_parent().is_some() {
            continue;
        }
        drafts.insert(
            name.clone(),
            draft_view(name, spec, sheet, scene, bom, tol)?,
        );
    }

    let mut injections: Vec<(String, CalloutBoundary)> = Vec::new();
    for (name, spec) in &sheet.views {
        let DrawingViewSpec::Detail {
            parent,
            crop,
            label,
            ..
        } = spec
        else {
            continue;
        };
        let Some(parent_draft) = drafts.get(parent.as_str()) else {
            return Err(DrawingError::UnknownView {
                view: parent.clone(),
            });
        };
        let parent_projection = DrawingProjection {
            view: parent_draft.direction,
            bounds_min: parent_draft.bounds_min,
            bounds_max: parent_draft.bounds_max,
            segments: parent_draft.curves.clone(),
        };
        let detail = detail_view(&parent_projection, *crop, 1.0, label, tol).map_err(|err| {
            DrawingError::Degenerate {
                what: match err {
                    KernelError::Degenerate { what } => what,
                    _ => "detail view",
                },
            }
        })?;
        let direction = parent_draft.direction;
        let detail_projection = detail.to_projection(direction);
        let mut annotations = Vec::new();
        let mut tolerances = Vec::new();
        let mut datums = Vec::new();
        let mut label_overrides = Vec::new();
        let mut pending_balloons = Vec::new();
        for annotation in sheet.annotations_of(name) {
            if let AnnotationGeometry::BomBalloon {
                radius_mm,
                item_number,
                occurrence_id,
                definition_id,
                ..
            } = &annotation.geometry
            {
                pending_balloons.push(PendingBalloon {
                    slot_index: annotations.len(),
                    occurrence_id: occurrence_id.clone(),
                    definition_id: definition_id.clone(),
                    item_number: *item_number,
                    radius_mm: *radius_mm,
                });
                annotations.push(annotation.geometry.clone());
            } else {
                // A detail's annotations are stated in its parent's coordinates, the same space its crop is.
                annotations.push(remeasure_annotation(scene, direction, annotation)?);
            }
            tolerances.push(annotation.tolerance);
            datums.push(annotation.datums.clone());
            label_overrides.push(annotation.label_override.clone());
        }
        resolve_view_balloons(
            &detail_projection,
            scene,
            bom,
            &pending_balloons,
            &mut annotations,
        )?;
        drafts.insert(
            name.clone(),
            ViewDraft {
                label: label.clone(),
                curves: detail.segments,
                break_curves: Vec::new(),
                bounds_min: detail.bounds_min,
                bounds_max: detail.bounds_max,
                callouts: Vec::new(),
                annotations,
                tolerances,
                datums,
                label_overrides,
                direction,
                placement: spec.placement(),
            },
        );
        injections.push((parent.clone(), detail.callout));
    }
    for (parent, callout) in injections {
        if let Some(draft) = drafts.get_mut(&parent) {
            draft.callouts.push(callout);
        }
    }

    if laid_out {
        lay_out(&mut drafts, sheet);
    }
    Ok(place_drafts(drafts, sheet, title_block))
}

pub(super) fn lay_out(drafts: &mut BTreeMap<String, ViewDraft>, sheet: &DrawingSheet) {
    let [sheet_w, _sheet_h] = sheet.size_mm();
    let margin = 12.0_f64;
    let gap = 14.0_f64;
    let mut x = margin;
    let mut y = margin + 8.0;
    let mut row_height = 0.0_f64;
    for draft in drafts.values_mut() {
        let scale = draft.placement.scale;
        let w = (draft.bounds_max[0] - draft.bounds_min[0]).max(0.0) * scale;
        let h = (draft.bounds_max[1] - draft.bounds_min[1]).max(0.0) * scale;
        if x + w > sheet_w - margin && x > margin {
            x = margin;
            y += row_height + gap;
            row_height = 0.0;
        }
        draft.placement.origin_mm = [x, y];
        x += w + gap;
        row_height = row_height.max(h);
    }
}

pub(super) fn place_drafts(
    drafts: BTreeMap<String, ViewDraft>,
    sheet: &DrawingSheet,
    mut title_block: TitleBlock,
) -> ResolvedSheet {
    if sheet.imported.is_none()
        && (title_block.scale_label.trim().is_empty() || title_block.scale_label.trim() == "1:1")
        && let Some(primary_scale) = primary_sheet_scale(&drafts, sheet)
    {
        title_block.scale_label = format_drawing_scale(primary_scale);
    }
    let mut views = Vec::with_capacity(drafts.len());
    for (name, draft) in drafts {
        let placement = draft.placement;
        let map = |p: [f64; 2]| -> [f64; 2] {
            [
                placement.origin_mm[0] + (p[0] - draft.bounds_min[0]) * placement.scale,
                placement.origin_mm[1] + (p[1] - draft.bounds_min[1]) * placement.scale,
            ]
        };
        let mut curves = Vec::with_capacity(draft.curves.len() + draft.break_curves.len());
        for seg in &draft.curves {
            curves.push(ResolvedCurve {
                curve: map_curve(seg.curve, &map, placement.scale),
                linetype: linetype_of(seg.kind),
            });
        }
        for br in &draft.break_curves {
            curves.push(ResolvedCurve {
                curve: map_curve(br.curve, &map, placement.scale),
                linetype: br.linetype,
            });
        }
        let mut callouts = Vec::with_capacity(draft.callouts.len());
        for callout in &draft.callouts {
            callouts.push(ResolvedCallout {
                boundary: callout
                    .boundary
                    .iter()
                    .map(|curve| map_curve(*curve, &map, placement.scale))
                    .collect(),
                attach: map(callout.attach),
                label_anchor: map(callout.label_anchor),
                label: callout.label.clone(),
            });
        }
        let mut annotations = Vec::with_capacity(draft.annotations.len());
        for (index, geometry) in draft.annotations.iter().enumerate() {
            let tolerance = draft.tolerances[index];
            let placed = geometry.map_points(map, placement.scale);
            let mut placed_datums = Vec::with_capacity(draft.datums[index].len());
            for datum in &draft.datums[index] {
                let anchor = map(datum.anchor_mm);
                placed_datums.push(ResolvedDatum {
                    label: datum.label,
                    anchor_mm: anchor,
                    tag_mm: [anchor[0], anchor[1] + 6.0],
                });
            }
            let linetype = match &placed {
                AnnotationGeometry::BomBalloon { .. } => LinetypeSemantic::Callout,
                _ => LinetypeSemantic::Dimension,
            };
            annotations.push(ResolvedAnnotation {
                geometry: placed,
                tolerance,
                datums: placed_datums,
                linetype,
                label_override: draft.label_overrides[index].clone(),
                text_height_mm: None,
                text_rotation_deg: None,
                text_anchor: None,
            });
        }

        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for curve in &curves {
            let (lo, hi) = curve_bounds_2d(curve.curve);
            min[0] = min[0].min(lo[0]);
            min[1] = min[1].min(lo[1]);
            max[0] = max[0].max(hi[0]);
            max[1] = max[1].max(hi[1]);
        }
        for callout in &callouts {
            for curve in &callout.boundary {
                let (lo, hi) = curve_bounds_2d(*curve);
                min[0] = min[0].min(lo[0]);
                min[1] = min[1].min(lo[1]);
                max[0] = max[0].max(hi[0]);
                max[1] = max[1].max(hi[1]);
            }
            min[0] = min[0].min(callout.label_anchor[0]);
            min[1] = min[1].min(callout.label_anchor[1]);
            max[0] = max[0].max(callout.label_anchor[0]);
            max[1] = max[1].max(callout.label_anchor[1]);
        }
        if !min[0].is_finite() {
            min = [placement.origin_mm[0], placement.origin_mm[1]];
            max = min;
        }
        views.push(ResolvedView {
            name,
            label: draft.label,
            bounds_mm: (min, max),
            curves,
            callouts,
            annotations,
        });
    }
    ResolvedSheet {
        size_mm: sheet.size_mm(),
        title_block,
        views,
    }
}

fn primary_sheet_scale(drafts: &BTreeMap<String, ViewDraft>, sheet: &DrawingSheet) -> Option<f64> {
    let mut best: Option<(u8, &str, f64)> = None;
    for (name, draft) in drafts {
        let scale = draft.placement.scale;
        if !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        let rank = match sheet.views.get(name.as_str()) {
            Some(DrawingViewSpec::Orthographic {
                view: StandardView::Front,
                ..
            }) => 0,
            Some(DrawingViewSpec::Orthographic { .. }) => 1,
            Some(DrawingViewSpec::Section { .. } | DrawingViewSpec::Auxiliary { .. }) => 2,
            Some(DrawingViewSpec::Isometric { .. }) => 3,
            Some(DrawingViewSpec::Detail { .. }) => 4,
            None => 5,
        };
        if best.as_ref().is_none_or(|(best_rank, best_name, _)| {
            (rank, name.as_str()) < (*best_rank, *best_name)
        }) {
            best = Some((rank, name.as_str(), scale));
        }
    }
    best.map(|(_, _, scale)| scale)
}

fn format_drawing_scale(scale: f64) -> String {
    fn fmt_ratio_num(v: f64) -> String {
        let rounded = (v * 100.0).round() / 100.0;
        if (rounded - rounded.round()).abs() <= 1e-6 {
            format!("{}", rounded.round() as i64)
        } else {
            let s = format!("{rounded:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
    }
    if !scale.is_finite() || scale <= 0.0 || (scale - 1.0).abs() <= 1e-6 {
        "1:1".to_owned()
    } else if scale > 1.0 {
        format!("{}:1", fmt_ratio_num(scale))
    } else {
        format!("1:{}", fmt_ratio_num(1.0 / scale))
    }
}

pub(super) fn curve_bounds_2d(curve: ProjectedCurve2D) -> ([f64; 2], [f64; 2]) {
    match curve {
        ProjectedCurve2D::Line { start, end } => (
            [start[0].min(end[0]), start[1].min(end[1])],
            [start[0].max(end[0]), start[1].max(end[1])],
        ),
        ProjectedCurve2D::Circle { center, radius } => (
            [center[0] - radius, center[1] - radius],
            [center[0] + radius, center[1] + radius],
        ),
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let mut min = [f64::INFINITY; 2];
            let mut max = [f64::NEG_INFINITY; 2];
            let sweep = arc_sweep(start_angle, end_angle, ccw);
            for i in 0..=32 {
                let angle = start_angle + sweep * (i as f64 / 32.0) * if ccw { 1.0 } else { -1.0 };
                let p = [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ];
                min[0] = min[0].min(p[0]);
                min[1] = min[1].min(p[1]);
                max[0] = max[0].max(p[0]);
                max[1] = max[1].max(p[1]);
            }
            (min, max)
        }
    }
}

pub(super) fn map_curve(
    curve: ProjectedCurve2D,
    map: &impl Fn([f64; 2]) -> [f64; 2],
    scale: f64,
) -> ProjectedCurve2D {
    match curve {
        ProjectedCurve2D::Line { start, end } => ProjectedCurve2D::Line {
            start: map(start),
            end: map(end),
        },
        ProjectedCurve2D::Circle { center, radius } => ProjectedCurve2D::Circle {
            center: map(center),
            radius: radius * scale,
        },
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => ProjectedCurve2D::Arc {
            center: map(center),
            radius: radius * scale,
            start_angle,
            end_angle,
            ccw,
        },
    }
}

pub(super) fn scale_curve_about(
    curve: ProjectedCurve2D,
    center: [f64; 2],
    factor: f64,
) -> ProjectedCurve2D {
    let map =
        |p: [f64; 2]| -> [f64; 2] { [(p[0] - center[0]) * factor, (p[1] - center[1]) * factor] };
    map_curve(curve, &map, factor)
}

pub(super) fn clip_curve_to_crop(
    curve: ProjectedCurve2D,
    crop: DetailCrop,
    tol_2d: f64,
) -> Vec<ProjectedCurve2D> {
    if curve_is_inside(curve, crop) {
        return vec![curve];
    }
    match curve {
        ProjectedCurve2D::Line { start, end } => {
            match clip_line_to_crop(start, end, crop, tol_2d) {
                Some((from, to)) if dist_2d(from, to) > tol_2d => {
                    vec![ProjectedCurve2D::Line {
                        start: from,
                        end: to,
                    }]
                }
                _ => Vec::new(),
            }
        }
        _ => {
            let steps = match curve {
                ProjectedCurve2D::Circle { radius, .. } => {
                    circle_steps(radius.abs(), Tolerance::default())
                }
                ProjectedCurve2D::Arc { radius, .. } => {
                    circle_steps(radius.abs(), Tolerance::default())
                }
                ProjectedCurve2D::Line { .. } => 1,
            }
            .clamp(16, 256);
            let points = sample_curve_2d(curve, steps);
            let mut out = Vec::new();
            for pair in points.windows(2) {
                if let Some((from, to)) = clip_line_to_crop(pair[0], pair[1], crop, tol_2d)
                    && dist_2d(from, to) > tol_2d
                {
                    out.push(ProjectedCurve2D::Line {
                        start: from,
                        end: to,
                    });
                }
            }
            out
        }
    }
}

pub(super) fn sample_curve_2d(curve: ProjectedCurve2D, steps: usize) -> Vec<[f64; 2]> {
    match curve {
        ProjectedCurve2D::Line { start, end } => vec![start, end],
        ProjectedCurve2D::Circle { center, radius } => (0..=steps)
            .map(|i| {
                let angle = TAU * (i as f64) / (steps as f64);
                [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ]
            })
            .collect(),
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let sweep = arc_sweep(start_angle, end_angle, ccw);
            let direction = if ccw { 1.0 } else { -1.0 };
            (0..=steps)
                .map(|i| {
                    let angle = start_angle + sweep * direction * (i as f64) / (steps as f64);
                    [
                        center[0] + radius * angle.cos(),
                        center[1] + radius * angle.sin(),
                    ]
                })
                .collect()
        }
    }
}

pub(super) fn curve_is_inside(curve: ProjectedCurve2D, crop: DetailCrop) -> bool {
    match curve {
        ProjectedCurve2D::Line { start, end } => crop.contains(start) && crop.contains(end),
        // A circle's samples sit on its own boundary, so test the bulge against the crop exactly.
        ProjectedCurve2D::Circle { center, radius } => match crop {
            DetailCrop::Circular {
                center_mm,
                radius_mm,
            } => dist_2d(center, center_mm) + radius <= radius_mm,
            DetailCrop::Rectangular { min_mm, max_mm } => {
                center[0] - radius >= min_mm[0]
                    && center[0] + radius <= max_mm[0]
                    && center[1] - radius >= min_mm[1]
                    && center[1] + radius <= max_mm[1]
            }
        },
        ProjectedCurve2D::Arc { .. } => {
            sample_curve_2d(curve, 64).iter().all(|p| crop.contains(*p))
        }
    }
}

pub(super) fn clip_line_to_crop(
    a: [f64; 2],
    b: [f64; 2],
    crop: DetailCrop,
    tol_2d: f64,
) -> Option<([f64; 2], [f64; 2])> {
    let direction = sub_2d(b, a);
    match crop {
        DetailCrop::Rectangular { min_mm, max_mm } => {
            let mut t0 = 0.0_f64;
            let mut t1 = 1.0_f64;
            for (origin, delta, low, high) in [
                (a[0], direction[0], min_mm[0], max_mm[0]),
                (a[1], direction[1], min_mm[1], max_mm[1]),
            ] {
                if delta.abs() <= tol_2d {
                    if origin < low || origin > high {
                        return None;
                    }
                    continue;
                }
                let inv = 1.0 / delta;
                let mut near = (low - origin) * inv;
                let mut far = (high - origin) * inv;
                if near > far {
                    std::mem::swap(&mut near, &mut far);
                }
                t0 = t0.max(near);
                t1 = t1.min(far);
                if t0 > t1 {
                    return None;
                }
            }
            let lerp = |t: f64| [a[0] + direction[0] * t, a[1] + direction[1] * t];
            Some((lerp(t0), lerp(t1)))
        }
        DetailCrop::Circular {
            center_mm,
            radius_mm,
        } => {
            let f = sub_2d(a, center_mm);
            let qa = dot_2d(direction, direction);
            if qa <= tol_2d * tol_2d {
                return if dist_2d(a, center_mm) <= radius_mm {
                    Some((a, b))
                } else {
                    None
                };
            }
            let qb = 2.0 * dot_2d(f, direction);
            let qc = dot_2d(f, f) - radius_mm * radius_mm;
            let disc = qb * qb - 4.0 * qa * qc;
            if disc < 0.0 {
                return None;
            }
            let root = disc.sqrt();
            let t0 = ((-qb - root) / (2.0 * qa)).max(0.0);
            let t1 = ((-qb + root) / (2.0 * qa)).min(1.0);
            if t0 > t1 {
                return None;
            }
            let lerp = |t: f64| [a[0] + direction[0] * t, a[1] + direction[1] * t];
            Some((lerp(t0), lerp(t1)))
        }
    }
}
