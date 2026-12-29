//! Production drawing sheets held on a document, and writing them out.
//!
//! A sheet is stated, not drawn: the document records the views, the placements, the tolerances
//! and the datum flags, and the kernel derives the geometry and re-measures every associative
//! annotation against the live B-Rep each time the sheet is resolved. That is what keeps a
//! dimension honest after the model behind it changes, and what lets a stale association be
//! refused by name instead of drawn at its old value.

use std::collections::BTreeMap;

use cadio_model::commands::{AddDrawingAnnotationParams, AddDrawingViewParams};
use cadio_model::drawing::{
    AnnotationGeometry, AssociativeTarget, DatumSymbol, DetailCrop, DrawingAnnotation,
    DrawingSheet, DrawingViewSpec, Placement, StandardView,
};
use cadio_model::{Body, EntityId};

use super::Session;
use super::command::CommandError;

/// How a production sheet resolved: the drawable sheet plus what a caller needs to see.
pub struct ResolvedSheetOutput {
    pub sheet: cadio_kernel::hlr::ResolvedSheet,
    /// The view names on the sheet, in the sheet's own order.
    pub views: Vec<String>,
    /// Every drawn curve, summed over the views.
    pub curves: usize,
    /// How many annotations were re-measured from the live model.
    pub annotations: usize,
    /// How many detail or auxiliary callouts the sheet draws.
    pub callouts: usize,
}

/// A diameter inferred from the body needs one round feature. The two
/// ends of the same cylindrical wall name one diameter, two holes do not.
fn diameter_rim(body: &Body) -> Result<EntityId, CommandError> {
    let mut rims = body.edges.iter().filter(|edge| {
        matches!(body.curve(edge.curve), Some(cadio_model::CurveDef::Circle { span, .. })
            if (span.abs() - std::f64::consts::TAU).abs() <= body.tolerance.angular())
    });
    let first = rims.next().ok_or_else(|| {
        CommandError::Refused(
            "a diameter needs a complete circular rim or an explicit circular entity_id".into(),
        )
    })?;
    let uses = |face: &cadio_model::Face, id| {
        face.loops
            .iter()
            .flat_map(|l| &l.coedges)
            .any(|c| c.edge == id)
    };
    let wall = body.shells.iter().flat_map(|s| &s.faces).find(|face| {
        matches!(
            body.surface(face.surface),
            Some(cadio_model::SurfaceDef::Cylinder { .. })
        ) && uses(face, first.id)
    });
    if rims.any(|edge| !wall.is_some_and(|face| uses(face, edge.id))) {
        return Err(CommandError::Refused(
            "ambiguous diameter: specify the circular edge with entity_id".into(),
        ));
    }
    Ok(first.id)
}

/// Where a view's caption comes from when the caller states none.
fn default_label(kind: cadio_model::commands::DrawingViewKind, direction: Option<&str>) -> String {
    use cadio_model::commands::DrawingViewKind;
    match kind {
        DrawingViewKind::Orthographic => direction.unwrap_or("front").to_uppercase(),
        DrawingViewKind::Isometric => "ISOMETRIC".to_owned(),
        DrawingViewKind::Section => "SECTION A-A".to_owned(),
        DrawingViewKind::Detail => "DETAIL A".to_owned(),
        DrawingViewKind::Auxiliary => "AUXILIARY A".to_owned(),
    }
}

fn standard_view(direction: Option<&str>) -> Result<StandardView, String> {
    match direction
        .unwrap_or("front")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "front" => Ok(StandardView::Front),
        "back" => Ok(StandardView::Back),
        "top" => Ok(StandardView::Top),
        "bottom" => Ok(StandardView::Bottom),
        "left" => Ok(StandardView::Left),
        "right" => Ok(StandardView::Right),
        other => Err(format!(
            "`{other}` is not one of the six principal views (`front`, `back`, `top`, `bottom`, \
             `left`, `right`)"
        )),
    }
}

/// The crop a detail view states, from whichever pair of fields the caller wrote.
fn detail_crop(params: &AddDrawingViewParams) -> Result<DetailCrop, String> {
    if let Some(radius_mm) = params.crop_radius_mm {
        let center_mm = params.crop_center_mm.ok_or_else(|| {
            "a circular detail crop states `crop_center_mm` and `crop_radius_mm`".to_owned()
        })?;
        return Ok(DetailCrop::Circular {
            center_mm,
            radius_mm,
        });
    }
    match (params.crop_min_mm, params.crop_max_mm) {
        (Some(min_mm), Some(max_mm)) => Ok(DetailCrop::Rectangular { min_mm, max_mm }),
        _ => Err(
            "a detail view states a circular crop (`crop_center_mm`, `crop_radius_mm`) or a \
             rectangular one (`crop_min_mm`, `crop_max_mm`)"
                .to_owned(),
        ),
    }
}

/// The view a caller's parameters state.
pub fn drawing_view_spec(params: &AddDrawingViewParams) -> Result<DrawingViewSpec, String> {
    use cadio_model::commands::DrawingViewKind;
    let placement = Placement::new(
        params.origin_mm.unwrap_or([0.0, 0.0]),
        params.scale.unwrap_or(1.0),
    );
    let label = params
        .label
        .clone()
        .filter(|label| !label.trim().is_empty())
        .unwrap_or_else(|| default_label(params.kind, params.direction.as_deref()));
    let direction_or = |label: &str, value: Option<[f64; 3]>| -> Result<[f64; 3], String> {
        value.ok_or_else(|| format!("`{label}` states a direction as three numbers"))
    };
    Ok(match params.kind {
        DrawingViewKind::Orthographic => DrawingViewSpec::Orthographic {
            view: standard_view(params.direction.as_deref())?,
            placement,
            breaks: Vec::new(),
        },
        DrawingViewKind::Isometric => DrawingViewSpec::Isometric { placement },
        DrawingViewKind::Section => DrawingViewSpec::Section {
            plane_origin_mm: direction_or("a section view", params.plane_origin_mm)?,
            plane_normal: direction_or("a section view", params.plane_normal_mm)?,
            direction: direction_or("a section view", params.view_direction_mm)?,
            up: params.up_mm.unwrap_or([0.0, 0.0, 1.0]),
            placement,
            label,
        },
        DrawingViewKind::Detail => {
            let parent = params
                .parent
                .clone()
                .filter(|parent| !parent.trim().is_empty())
                .ok_or_else(|| "a detail view states the `parent` view it crops".to_owned())?;
            DrawingViewSpec::Detail {
                parent,
                crop: detail_crop(params)?,
                placement,
                label,
            }
        }
        DrawingViewKind::Auxiliary => DrawingViewSpec::Auxiliary {
            direction: direction_or("an auxiliary view", params.view_direction_mm)?,
            up: params.up_mm,
            placement,
            label,
        },
    })
}

/// The geometry a caller's parameters state, before the kernel re-measures it.
///
/// The anchors are the ones the caller drew on; an associative annotation states where it was
/// drawn and what it follows, and the value that is read back is the model's, not this one's.
fn annotation_geometry(params: &AddDrawingAnnotationParams) -> Result<AnnotationGeometry, String> {
    use cadio_model::commands::AnnotationKind;
    let measure = |label: &str, value: Option<[f64; 2]>| -> Result<[f64; 2], String> {
        value.ok_or_else(|| format!("`{label}` states a point as two numbers"))
    };
    Ok(match params.kind {
        AnnotationKind::Linear => {
            let start_mm = measure("start_mm", params.start_mm)?;
            let end_mm = measure("end_mm", params.end_mm)?;
            let offset_mm = params
                .offset_mm
                .unwrap_or([0.5 * (start_mm[0] + end_mm[0]), start_mm[1] + 8.0]);
            let value_mm = (end_mm[0] - start_mm[0]).hypot(end_mm[1] - start_mm[1]);
            AnnotationGeometry::Linear {
                start_mm,
                end_mm,
                offset_mm,
                value_mm,
                label: format!("{value_mm:.2}"),
            }
        }
        AnnotationKind::Diameter => {
            let radius_mm = params.radius_mm.unwrap_or(3.0);
            AnnotationGeometry::Diameter {
                center_mm: params.center_mm.unwrap_or([0.0, 0.0]),
                radius_mm,
                leader_angle: params.leader_angle.unwrap_or(std::f64::consts::FRAC_PI_4),
                value_mm: 2.0 * radius_mm,
                label: format!("Ø{:.2}", 2.0 * radius_mm),
            }
        }
        AnnotationKind::Radius => {
            let radius_mm = params.radius_mm.unwrap_or(3.0);
            AnnotationGeometry::Radius {
                center_mm: params.center_mm.unwrap_or([0.0, 0.0]),
                radius_mm,
                leader_angle: params.leader_angle.unwrap_or(std::f64::consts::FRAC_PI_4),
                value_mm: radius_mm,
                label: format!("R{radius_mm:.2}"),
            }
        }
        AnnotationKind::CenterMark => AnnotationGeometry::CenterMark {
            center_mm: params.center_mm.unwrap_or([0.0, 0.0]),
            radius_mm: params.radius_mm.unwrap_or(3.0),
        },
        AnnotationKind::LeaderNote => AnnotationGeometry::LeaderNote {
            anchor_mm: measure("anchor_mm", params.anchor_mm)?,
            knee_mm: measure("knee_mm", params.knee_mm)?,
            text: params
                .text
                .clone()
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(|| "a leader note states the `text` it says".to_owned())?,
        },
    })
}

/// The datum flags a caller's letters state, anchored on the annotation's own leader point.
fn datum_symbols(
    params: &AddDrawingAnnotationParams,
    geometry: &AnnotationGeometry,
) -> Vec<DatumSymbol> {
    let anchor = match geometry {
        AnnotationGeometry::Linear { start_mm, .. } => *start_mm,
        AnnotationGeometry::Diameter { center_mm, .. }
        | AnnotationGeometry::Radius { center_mm, .. }
        | AnnotationGeometry::CenterMark { center_mm, .. } => *center_mm,
        AnnotationGeometry::Angular { vertex_mm, .. } => *vertex_mm,
        AnnotationGeometry::Chamfer { start_mm, .. } => *start_mm,
        AnnotationGeometry::LeaderNote { anchor_mm, .. }
        | AnnotationGeometry::BomBalloon { anchor_mm, .. } => *anchor_mm,
    };
    params
        .datums
        .iter()
        .filter_map(|letter| {
            let mut chars = letter.trim().chars();
            match (chars.next(), chars.next()) {
                (Some(label), None) if label.is_ascii_uppercase() => Some(DatumSymbol {
                    label,
                    anchor_mm: anchor,
                }),
                _ => None,
            }
        })
        .collect()
}

impl Session {
    /// The production drawing sheets this document states, in name order.
    pub fn drawing_sheets(&self) -> &BTreeMap<String, DrawingSheet> {
        &self.document.drawing_sheets
    }

    /// One production drawing sheet by name.
    pub fn drawing_sheet(&self, name: &str) -> Option<&DrawingSheet> {
        self.document.drawing_sheets.get(name)
    }

    /// Whether this document states any production drawing sheet.
    pub fn has_drawing_sheets(&self) -> bool {
        !self.document.drawing_sheets.is_empty()
    }

    /// The name of the sheet a caller means: the one it named, else the first the document states.
    pub fn drawing_sheet_name(&self, named: Option<&str>) -> Result<String, CommandError> {
        match named.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => {
                if self.document.drawing_sheets.contains_key(name) {
                    Ok(name.to_owned())
                } else {
                    Err(CommandError::Refused(format!(
                        "this document states no drawing sheet `{name}`"
                    )))
                }
            }
            None => self
                .document
                .drawing_sheets
                .keys()
                .next()
                .cloned()
                .ok_or_else(|| {
                    CommandError::Refused(
                        "this document states no drawing sheet: create one with \
                         `doc.create_drawing_sheet`"
                            .to_owned(),
                    )
                }),
        }
    }

    /// State a named production drawing sheet, replacing one of the same name.
    pub fn create_drawing_sheet(
        &mut self,
        name: &str,
        size: cadio_model::drawing::SheetSize,
        placement: Placement,
    ) -> Result<(), CommandError> {
        let name = name.trim().to_owned();
        let mut sheet = match self.document.drawing_sheets.get(&name) {
            // A sheet stated again keeps the views it already had: restating its size is an
            // edit to the sheet, not a second sheet that throws away the drawing on it.
            Some(existing) => existing.clone(),
            None => DrawingSheet::new(size),
        };
        sheet.size = size;
        sheet.placement = placement;
        sheet
            .validate()
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        self.checkpoint();
        if sheet.imported.is_none() {
            self.document.drawing_inputs.remove(&name);
        }
        self.document.drawing_sheets.insert(name, sheet);
        self.invalidate_caches();
        Ok(())
    }

    /// State a view on a named sheet.
    pub fn add_drawing_view(
        &mut self,
        params: &AddDrawingViewParams,
    ) -> Result<DrawingViewSpec, CommandError> {
        let name = params.sheet.trim().to_owned();
        let view = params.view.trim().to_owned();
        if view.is_empty() {
            return Err(CommandError::Refused(
                "a drawing view needs a non-empty `view` name".to_owned(),
            ));
        }
        let spec = drawing_view_spec(params).map_err(CommandError::Refused)?;
        spec.validate()
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        let sheet = self
            .document
            .drawing_sheets
            .get(&name)
            .cloned()
            .ok_or_else(|| {
                CommandError::Refused(format!("this document states no drawing sheet `{name}`"))
            })?;
        if let Some(parent) = spec.detail_parent()
            && !sheet.views.contains_key(parent)
        {
            return Err(CommandError::Refused(format!(
                "a detail view crops `{parent}`, which this sheet does not state"
            )));
        }
        let next = sheet.with_view(view, spec.clone());
        next.validate()
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        self.checkpoint();
        self.document.drawing_sheets.insert(name, next);
        self.invalidate_caches();
        Ok(spec)
    }

    /// State an associative annotation on a view, re-measured from the model it follows.
    ///
    /// Answers the annotation's own position in the view's list — the identity a caller removes
    /// it by — and the annotation as the kernel measured it just now.
    pub fn add_drawing_annotation(
        &mut self,
        params: &AddDrawingAnnotationParams,
    ) -> Result<(usize, DrawingAnnotation), CommandError> {
        let sheet_name = params.sheet.trim().to_owned();
        let view = params.view.trim().to_owned();
        let tolerance = params.tolerance_spec().map_err(CommandError::Refused)?;
        let geometry = annotation_geometry(params).map_err(CommandError::Refused)?;
        let datums = datum_symbols(params, &geometry);
        let target = self.associative_target(params)?;
        let annotation = DrawingAnnotation {
            geometry,
            tolerance,
            datums,
            associative: Some(target),
            label_override: None,
        };
        annotation
            .validate()
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        let sheet = self
            .document
            .drawing_sheets
            .get(&sheet_name)
            .cloned()
            .ok_or_else(|| {
                CommandError::Refused(format!(
                    "this document states no drawing sheet `{sheet_name}`"
                ))
            })?;
        let Some(spec) = sheet.views.get(&view) else {
            return Err(CommandError::Refused(format!(
                "view `{view}` is not stated on sheet `{sheet_name}`"
            )));
        };
        let direction = view_projection(spec);
        // The value is the model's, measured now: an annotation that refused here is one whose
        // association is stale, and saying so is better than drawing it at the value that was
        // written down when the geometry was different.
        let scene = self.drawing_scene();
        let refs: Vec<(&str, &Body)> = scene
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_ref()))
            .collect();
        let measured = cadio_kernel::hlr::reevaluate_annotation(&refs, direction, &annotation)
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        let mut next = sheet;
        let stated = next.annotations.entry(view.clone()).or_default();
        stated.push(measured.clone());
        let index = stated.len();
        next.validate()
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        self.checkpoint();
        self.document.drawing_sheets.insert(sheet_name, next);
        self.invalidate_caches();
        Ok((index, measured))
    }

    /// The body/entity a caller's annotation follows, refusing one the document does not state.
    fn associative_target(
        &self,
        params: &AddDrawingAnnotationParams,
    ) -> Result<AssociativeTarget, CommandError> {
        let body = params.body.trim().to_owned();
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == body || feature.name == body)
            .ok_or_else(|| {
                CommandError::Refused(format!(
                    "the model states no body named `{body}` to measure"
                ))
            })?;
        let Some(placed) = super::links::placed_body(self, feature, |f| f.placement) else {
            return Err(CommandError::Refused(format!(
                "`{body}` states no body: only a body with geometry can be measured"
            )));
        };
        let geometry = placed.body;
        let entity = match params.entity_id {
            Some(raw) => {
                let id = EntityId::new(raw);
                if geometry.edge(id).is_none() {
                    return Err(CommandError::Refused(format!(
                        "body `{}` carries no edge `{id}`; the association is stale",
                        feature.id
                    )));
                }
                Some(id)
            }
            None if matches!(params.kind, cadio_model::commands::AnnotationKind::Diameter) => {
                Some(diameter_rim(geometry)?)
            }
            None => geometry
                .edges
                .iter()
                .find(|edge| {
                    matches!(
                        geometry.curve(edge.curve),
                        Some(cadio_model::CurveDef::Circle { .. })
                    )
                })
                .or_else(|| geometry.edges.first())
                .map(|edge| edge.id),
        };
        match entity {
            Some(id) => Ok(AssociativeTarget::entity(feature.id.clone(), id)),
            None => Err(CommandError::Refused(format!(
                "body `{}` states no edge to measure",
                feature.id
            ))),
        }
    }

    /// The visible, computed bodies a drawing resolves against, by the name the document gives them.
    pub fn drawing_scene(&self) -> Vec<(String, std::borrow::Cow<'_, Body>)> {
        self.computed_features()
            .iter()
            .filter(|feature| !feature.suppressed && !feature.hidden)
            .filter_map(|feature| {
                let placed = super::links::placed_body(self, feature, |f| f.placement)?;
                Some((feature.id.clone(), placed.placement.apply_body(placed.body)))
            })
            .collect()
    }

    /// The computed bodies currently visible in the 3D viewport, respecting `view.isolated()`
    /// (matching `Session::scene` visibility rules, including an isolated body marked `hidden`).
    pub fn viewport_bodies(&self) -> Vec<(String, std::borrow::Cow<'_, Body>)> {
        let isolated = self
            .view()
            .isolated()
            .filter(|id| self.document_feature(id).is_some());
        self.computed_features()
            .iter()
            .filter(|feature| match isolated {
                Some(target) => !feature.suppressed && feature.id == target,
                None => !feature.suppressed && !feature.hidden,
            })
            .filter_map(|feature| {
                let placed = super::links::placed_body(self, feature, |f| f.placement)?;
                Some((feature.id.clone(), placed.placement.apply_body(placed.body)))
            })
            .collect()
    }

    /// Per-entity world translation delta applied by display-only radial assembly explode
    /// (`view.explode`), empty when explode is inactive or fewer than two bodies are visible.
    pub fn viewport_explode_deltas(&self) -> std::collections::BTreeMap<String, [f32; 3]> {
        let explode = self.view().explode();
        if explode <= 0.0 {
            return std::collections::BTreeMap::new();
        }
        let bodies = self.viewport_bodies();
        let visible: Vec<(String, cadio_viewer::Bounds, cadio_viewer::Vec3)> = bodies
            .iter()
            .filter_map(|(id, body)| {
                let mut min = [f32::INFINITY; 3];
                let mut max = [f32::NEG_INFINITY; 3];
                for v in &body.vertices {
                    let p = v.point;
                    min[0] = min[0].min(p.x as f32);
                    min[1] = min[1].min(p.y as f32);
                    min[2] = min[2].min(p.z as f32);
                    max[0] = max[0].max(p.x as f32);
                    max[1] = max[1].max(p.y as f32);
                    max[2] = max[2].max(p.z as f32);
                }
                if !min[0].is_finite() {
                    return None;
                }
                let bounds = cadio_viewer::Bounds::new(
                    cadio_viewer::Vec3::new(min[0], min[1], min[2]),
                    cadio_viewer::Vec3::new(max[0], max[1], max[2]),
                );
                Some((id.clone(), bounds, bounds.center()))
            })
            .collect();
        if visible.len() <= 1 {
            return std::collections::BTreeMap::new();
        }
        let count = visible.len();
        let centroid = visible
            .iter()
            .fold(cadio_viewer::Vec3::ZERO, |acc, (_, _, c)| acc + *c)
            * (1.0 / count as f32);
        let Some(assembly_bounds) = visible
            .iter()
            .map(|(_, b, _)| *b)
            .reduce(cadio_viewer::Bounds::union)
        else {
            return std::collections::BTreeMap::new();
        };
        let radius = ((assembly_bounds.max - assembly_bounds.min).length() * 0.5).max(1e-3);
        let t = (explode / 100.0).clamp(0.0, 1.0);
        let mut out = std::collections::BTreeMap::new();
        for (rank, (id, _, center)) in visible.into_iter().enumerate() {
            let diff = center - centroid;
            let dist = diff.length();
            let dir = if dist > 1e-4 {
                diff * (1.0 / dist)
            } else {
                let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
                let y = 1.0 - 2.0 * (rank as f32 + 0.5) / count as f32;
                let r = (1.0 - y * y).max(0.0).sqrt();
                let theta = golden * rank as f32;
                cadio_viewer::Vec3::new(theta.cos() * r, y, theta.sin() * r)
            };
            let delta = dir * (t * (0.5 * dist + 0.35 * radius));
            out.insert(id, [delta.x, delta.y, delta.z]);
        }
        out
    }

    /// Resolve one production sheet into drawable geometry in exact sheet millimetres.
    pub fn resolve_drawing_sheet(
        &self,
        name: &str,
        laid_out: bool,
    ) -> Result<ResolvedSheetOutput, CommandError> {
        let sheet = self.document.drawing_sheets.get(name).ok_or_else(|| {
            CommandError::Refused(format!("this document states no drawing sheet `{name}`"))
        })?;
        let title_block = self.title_block();
        if let Some(imported) = sheet.imported.as_ref() {
            return Ok(super::pmi_import::resolve_imported_drawing_sheet(
                sheet,
                imported,
                title_block,
            ));
        }
        let scene = self.drawing_scene();
        let refs: Vec<(&str, &Body)> = scene
            .iter()
            .map(|(id, body)| (id.as_str(), body.as_ref()))
            .collect();
        let bom = self.bom_balloon_lookup();
        let resolved = if laid_out {
            cadio_kernel::hlr::resolve_drawing_sheet_laid_out_with_bom(
                sheet,
                &refs,
                &bom,
                title_block,
                cadio_model::Tolerance::default(),
            )
        } else {
            cadio_kernel::hlr::resolve_drawing_sheet_with_bom(
                sheet,
                &refs,
                &bom,
                title_block,
                cadio_model::Tolerance::default(),
            )
        }
        .map_err(|error| CommandError::Refused(error.to_string()))?;
        let views: Vec<String> = resolved
            .views
            .iter()
            .map(|view| view.name.clone())
            .collect();
        let curves = resolved
            .views
            .iter()
            .map(|view| view.curves.len())
            .sum::<usize>();
        let annotations = resolved
            .views
            .iter()
            .map(|view| view.annotations.len())
            .sum::<usize>();
        let callouts = resolved
            .views
            .iter()
            .map(|view| view.callouts.len())
            .sum::<usize>();
        Ok(ResolvedSheetOutput {
            sheet: resolved,
            views,
            curves,
            annotations,
            callouts,
        })
    }

    /// Write one resolved production sheet out as DXF, SVG or PDF, by its path's extension.
    pub fn export_drawing_sheet(
        &self,
        name: &str,
        path: &str,
        laid_out: bool,
    ) -> Result<ExportDrawingSheet, CommandError> {
        if path.trim().is_empty() {
            return Err(CommandError::Refused(
                "name a path for the drawing sheet: an export does not write into the working \
                 directory"
                    .to_owned(),
            ));
        }
        let resolved = self.resolve_drawing_sheet(name, laid_out)?;
        let target = std::path::Path::new(path);
        let extension = target
            .extension()
            .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let pmi = self.projected_pmi_for_resolved_sheet(name, &resolved.sheet);
        let bytes = match extension.as_str() {
            "dxf" => {
                let text = cadio_exchange::dxf_resolved_sheet_text_with_pmi(&resolved.sheet, &pmi)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                let bytes = text.len();
                std::fs::write(target, text).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", target.display()))
                })?;
                bytes
            }
            "svg" => {
                let welds = self.placed_weld_symbols_for_resolved_sheet(name, &resolved.sheet);
                let text =
                    cadio_exchange::svg_resolved_sheet_with_pmi(&resolved.sheet, &welds, &pmi)
                        .map_err(|error| CommandError::Refused(error.to_string()))?;
                let bytes = text.len();
                std::fs::write(target, text).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", target.display()))
                })?;
                bytes
            }
            "pdf" => {
                let welds = self.placed_weld_symbols_for_resolved_sheet(name, &resolved.sheet);
                let document = cadio_exchange::pdf_resolved_sheet_bytes_with_pmi(
                    &resolved.sheet,
                    &welds,
                    &pmi,
                )
                .map_err(|error| CommandError::Refused(error.to_string()))?;
                let bytes = document.len();
                std::fs::write(target, document).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", target.display()))
                })?;
                bytes
            }
            other => {
                return Err(CommandError::Refused(format!(
                    "`{other}` is not a drawing format this writes: name a `.dxf`, `.svg` or \
                     `.pdf` file"
                )));
            }
        };
        Ok(ExportDrawingSheet {
            path: path.to_owned(),
            format: extension,
            bytes,
            views: resolved.views,
            curves: resolved.curves,
            annotations: resolved.annotations,
            callouts: resolved.callouts,
            size_mm: resolved.sheet.size_mm,
        })
    }

    fn export_scene_for_welds(
        &self,
        exported_id: Option<&str>,
    ) -> Vec<(String, std::borrow::Cow<'_, Body>)> {
        match exported_id {
            Some(target) => self
                .computed_features()
                .iter()
                .filter(|feature| !feature.suppressed && feature.id == target)
                .filter_map(|feature| {
                    let placed = super::links::placed_body(self, feature, |f| f.placement)?;
                    Some((feature.id.clone(), placed.placement.apply_body(placed.body)))
                })
                .collect(),
            None => self.drawing_scene(),
        }
    }

    /// Project the session's semantic [`cadio_model::WeldCallout`]s into placed 2D weld symbols
    /// for a single [`cadio_kernel::hlr::DrawingProjection`], filtered to `exported_id` when given.
    pub fn placed_weld_symbols_for_projection(
        &self,
        proj: &cadio_kernel::hlr::DrawingProjection,
        exported_id: Option<&str>,
    ) -> Vec<cadio_exchange::PlacedWeldSymbol> {
        let callouts = self.weld_callouts();
        if callouts.is_empty() {
            return Vec::new();
        }
        let exported_scene = self.export_scene_for_welds(exported_id);
        let exported_ids: std::collections::BTreeSet<&str> =
            exported_scene.iter().map(|(id, _)| id.as_str()).collect();
        let span = proj.bounds_size()[0].max(proj.bounds_size()[1]).max(20.0);
        let sym_scale = (span / 180.0).clamp(1.0, 2.8);
        let dx = (span * 0.07).clamp(10.0, 32.0);
        let row_step = 15.0 * sym_scale;
        let top_clearance = 10.0 * sym_scale;
        // Auto-generated bottom overall dimension sits at `bounds_min[1] - span * 0.15`
        // (see `cadio_kernel::hlr::annotate_projection`), so clear past the dimension line
        // and its text label before stacking lower weld callouts.
        let bot_clearance = (span * 0.15 + 12.0 * sym_scale).max(24.0);
        let mid_y = 0.5 * (proj.bounds_min[1] + proj.bounds_max[1]);

        let mut upper: Vec<(usize, &cadio_model::WeldCallout, [f64; 2])> = Vec::new();
        let mut lower: Vec<(usize, &cadio_model::WeldCallout, [f64; 2])> = Vec::new();
        for (idx, callout) in callouts.iter().enumerate() {
            if callout.target_bodies.is_empty()
                || !callout
                    .target_bodies
                    .iter()
                    .all(|t| exported_ids.contains(t.as_str()))
            {
                continue;
            }
            let Some(anchor_3d) = weld_callout_anchor_3d(callout, &exported_scene) else {
                continue;
            };
            let anchor = cadio_kernel::hlr::project_point_to_view(anchor_3d, proj.view);
            if anchor[1] >= mid_y {
                upper.push((idx, callout, anchor));
            } else {
                lower.push((idx, callout, anchor));
            }
        }

        // With `extend_right == true`, sorting each band by `anchor[0]` descending places the
        // rightmost callout closest to the view edge and progressively steps further-left callouts
        // outward, so leader lines never cross sibling reference lines or tails.
        upper.sort_by(|a, b| b.2[0].total_cmp(&a.2[0]).then_with(|| a.0.cmp(&b.0)));
        lower.sort_by(|a, b| b.2[0].total_cmp(&a.2[0]).then_with(|| a.0.cmp(&b.0)));

        let mut placed: Vec<(usize, cadio_exchange::PlacedWeldSymbol)> =
            Vec::with_capacity(upper.len() + lower.len());
        for (row, (idx, callout, anchor)) in upper.into_iter().enumerate() {
            let ref_origin = [
                anchor[0] + dx,
                proj.bounds_max[1] + top_clearance + (row as f64) * row_step,
            ];
            placed.push((
                idx,
                cadio_exchange::PlacedWeldSymbol {
                    callout: callout.clone(),
                    anchor,
                    ref_origin,
                    extend_right: true,
                },
            ));
        }
        for (row, (idx, callout, anchor)) in lower.into_iter().enumerate() {
            let ref_origin = [
                anchor[0] + dx,
                proj.bounds_min[1] - bot_clearance - (row as f64) * row_step,
            ];
            placed.push((
                idx,
                cadio_exchange::PlacedWeldSymbol {
                    callout: callout.clone(),
                    anchor,
                    ref_origin,
                    extend_right: true,
                },
            ));
        }
        placed.sort_by_key(|(idx, _)| *idx);
        placed.into_iter().map(|(_, ws)| ws).collect()
    }

    /// Project the session's semantic [`cadio_model::WeldCallout`]s onto a resolved sheet in
    /// sheet millimetres using the primary view's exact [`cadio_kernel::hlr::ProjectionView`]
    /// and sheet placement transform.
    pub fn placed_weld_symbols_for_resolved_sheet(
        &self,
        sheet_name: &str,
        resolved: &cadio_kernel::hlr::ResolvedSheet,
    ) -> Vec<cadio_exchange::PlacedWeldSymbol> {
        let callouts = self.weld_callouts();
        if callouts.is_empty() {
            return Vec::new();
        }
        let Some(primary_view) = resolved.views.first() else {
            return Vec::new();
        };
        let Some(sheet_spec) = self.document.drawing_sheets.get(sheet_name) else {
            return Vec::new();
        };
        let Some(view_spec) = sheet_spec.views.get(&primary_view.name) else {
            return Vec::new();
        };
        let proj_view = view_projection(view_spec);
        let view_scale = view_spec.placement().scale;

        let scene = self.drawing_scene();
        let exported_ids: std::collections::BTreeSet<&str> =
            scene.iter().map(|(id, _)| id.as_str()).collect();
        let c_lo = resolved_view_curves_min(primary_view);
        let v_lo = scene_view_bounds_min(&scene, proj_view).unwrap_or([0.0, 0.0]);
        let (_, v_hi_mm) = primary_view.bounds_mm;
        let [sheet_w, sheet_h] = resolved.size_mm;

        let margin_x = 12.0;
        let symbol_w = 48.0;
        let max_ref_x = (sheet_w - margin_x - symbol_w).max(margin_x);
        let min_y = 16.0;
        let max_y = (sheet_h - 12.0).max(min_y + 14.0);
        let row_step = 14.0;
        let col_step = 52.0;

        let col_0 = (v_hi_mm[0] + 8.0).clamp(margin_x, max_ref_x);
        let mut columns = vec![col_0];
        let mut rx = col_0 + col_step;
        while rx <= max_ref_x + 1e-6 {
            columns.push(rx.min(max_ref_x));
            rx += col_step;
        }
        let mut lx = col_0 - col_step;
        while lx >= margin_x - 1e-6 {
            columns.push(lx.max(margin_x));
            lx -= col_step;
        }

        let mut col_idx = 0usize;
        let mut cur_y = (v_hi_mm[1] + 6.0).clamp(min_y, max_y);

        callouts
            .iter()
            .filter(|callout| {
                !callout.target_bodies.is_empty()
                    && callout
                        .target_bodies
                        .iter()
                        .all(|t| exported_ids.contains(t.as_str()))
            })
            .filter_map(|callout| {
                let anchor_3d = weld_callout_anchor_3d(callout, &scene)?;
                let anchor_view = cadio_kernel::hlr::project_point_to_view(anchor_3d, proj_view);
                let anchor = [
                    c_lo[0] + (anchor_view[0] - v_lo[0]) * view_scale,
                    c_lo[1] + (anchor_view[1] - v_lo[1]) * view_scale,
                ];
                let ref_x = columns[col_idx % columns.len()];
                let ref_origin = [ref_x, cur_y];
                if cur_y - row_step >= min_y {
                    cur_y -= row_step;
                } else {
                    cur_y = max_y;
                    col_idx += 1;
                }
                Some(cadio_exchange::PlacedWeldSymbol {
                    callout: callout.clone(),
                    anchor,
                    ref_origin,
                    extend_right: true,
                })
            })
            .collect()
    }
}

fn resolved_view_curves_min(view: &cadio_kernel::hlr::ResolvedView) -> [f64; 2] {
    use cadio_kernel::hlr::ProjectedCurve2D;
    let mut min = [f64::INFINITY; 2];
    for rc in &view.curves {
        match rc.curve {
            ProjectedCurve2D::Line { start, end } => {
                min[0] = min[0].min(start[0]).min(end[0]);
                min[1] = min[1].min(start[1]).min(end[1]);
            }
            ProjectedCurve2D::Circle { center, radius }
            | ProjectedCurve2D::Arc { center, radius, .. } => {
                min[0] = min[0].min(center[0] - radius);
                min[1] = min[1].min(center[1] - radius);
            }
        }
    }
    if min.iter().all(|v| v.is_finite()) {
        min
    } else {
        view.bounds_mm.0
    }
}

fn scene_view_bounds_min(
    scene: &[(String, std::borrow::Cow<'_, Body>)],
    proj_view: cadio_kernel::hlr::ProjectionView,
) -> Option<[f64; 2]> {
    let mut min = [f64::INFINITY; 2];
    let mut any = false;
    for (_, body) in scene {
        for v in &body.vertices {
            let p = cadio_kernel::hlr::project_point_to_view(
                [v.point.x, v.point.y, v.point.z],
                proj_view,
            );
            min[0] = min[0].min(p[0]);
            min[1] = min[1].min(p[1]);
            any = true;
        }
    }
    if any && min.iter().all(|v| v.is_finite()) {
        Some(min)
    } else {
        None
    }
}

fn body_bounds_3d(body: &Body) -> Option<([f64; 3], [f64; 3])> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in &body.vertices {
        let p = [v.point.x, v.point.y, v.point.z];
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    if lo.iter().all(|v| v.is_finite()) && hi.iter().all(|v| v.is_finite()) {
        Some((lo, hi))
    } else {
        None
    }
}

fn weld_callout_anchor_3d(
    callout: &cadio_model::WeldCallout,
    scene: &[(String, std::borrow::Cow<'_, Body>)],
) -> Option<[f64; 3]> {
    let mut target_boxes = Vec::new();
    for target in &callout.target_bodies {
        let (_, body) = scene.iter().find(|(id, _)| id == target)?;
        target_boxes.push(body_bounds_3d(body)?);
    }
    if target_boxes.len() >= 2 {
        let (a_lo, a_hi) = target_boxes[0];
        let (b_lo, b_hi) = target_boxes[1];
        // Midpoint of the overlap (or closest gap) between the first two mating bodies.
        let mut mid = [0.0; 3];
        for i in 0..3 {
            let overlap_lo = a_lo[i].max(b_lo[i]);
            let overlap_hi = a_hi[i].min(b_hi[i]);
            mid[i] = 0.5 * (overlap_lo + overlap_hi);
        }
        return Some(mid);
    }
    target_boxes.first().map(|(lo, hi)| {
        [
            0.5 * (lo[0] + hi[0]),
            0.5 * (lo[1] + hi[1]),
            0.5 * (lo[2] + hi[2]),
        ]
    })
}

/// What writing a production sheet out reported.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportDrawingSheet {
    pub path: String,
    /// The format the extension named: `dxf`, `svg` or `pdf`.
    pub format: String,
    pub bytes: usize,
    pub views: Vec<String>,
    pub curves: usize,
    pub annotations: usize,
    pub callouts: usize,
    /// The sheet's trim size, width then height, in millimetres.
    pub size_mm: [f64; 2],
}

/// The projection a stated view resolves through, which is the space its annotations live in.
pub fn view_projection(spec: &DrawingViewSpec) -> cadio_kernel::hlr::ProjectionView {
    use cadio_kernel::hlr::ProjectionView;
    match spec {
        DrawingViewSpec::Orthographic { view, .. } => match view {
            StandardView::Front => ProjectionView::Front,
            StandardView::Back => ProjectionView::Back,
            StandardView::Top => ProjectionView::Top,
            StandardView::Bottom => ProjectionView::Bottom,
            StandardView::Left => ProjectionView::Left,
            StandardView::Right => ProjectionView::Right,
        },
        DrawingViewSpec::Isometric { .. } => ProjectionView::Iso,
        DrawingViewSpec::Section { direction, up, .. }
        | DrawingViewSpec::Auxiliary {
            direction,
            up: Some(up),
            ..
        } => ProjectionView::Custom {
            direction: *direction,
            up: *up,
        },
        DrawingViewSpec::Auxiliary { direction, .. } => ProjectionView::Custom {
            direction: *direction,
            up: [0.0, 0.0, 1.0],
        },
        DrawingViewSpec::Detail { .. } => ProjectionView::Front,
    }
}
