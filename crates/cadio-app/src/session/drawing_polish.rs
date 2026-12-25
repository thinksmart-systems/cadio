//! Workshop drawing polish session operations: orthographic break views and associative BOM
//! callout balloons synchronized with `observe.bom`.

use std::collections::{BTreeMap, BTreeSet};

use cadio_kernel::hlr::{
    BalloonLayoutConfig, BomBalloonTarget, BomLookup, DrawingProjection, ProjectedEdgeKind,
    ProjectionView, SectionPlane, apply_break_view, auxiliary_view, detail_view,
    layout_bom_balloons, project_scene, project_section_view, resolve_drawing_sheet_with_bom,
};
use cadio_model::Body;
use cadio_model::commands::{AddDrawingBalloonsParams, AddDrawingBreakParams};
use cadio_model::drawing::{
    AnnotationGeometry, BreakInterval, DrawingAnnotation, DrawingViewSpec, insert_break_interval,
};

use super::Session;
use super::command::CommandError;
use super::drawing::view_projection;

const DEFAULT_BALLOON_RADIUS_MM: f64 = 4.5;
const DEFAULT_BALLOON_CLEARANCE_MM: f64 = 2.5;

/// Summary returned after attaching an orthographic break interval to a drawing view.
#[derive(Clone, Debug, PartialEq)]
pub struct AddedDrawingBreak {
    pub sheet: String,
    pub view: String,
    pub orientation: String,
    pub style: String,
    pub start_mm: f64,
    pub end_mm: f64,
    pub gap_mm: f64,
    pub break_count: usize,
    pub shortened_width_mm: f64,
    pub shortened_height_mm: f64,
}

/// Summary of one placed associative BOM callout balloon.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedBomBalloon {
    pub occurrence_id: String,
    pub definition_id: String,
    pub item_number: u32,
    pub anchor_mm: [f64; 2],
    pub center_mm: [f64; 2],
    pub radius_mm: f64,
}

impl Session {
    /// Walk an occurrence feature's definition chain to its leaf definition feature ID.
    fn leaf_definition_id(&self, feature_id: &str) -> String {
        let mut current = feature_id.to_owned();
        for _ in 0..64 {
            let Some(feature) = self
                .document
                .features
                .iter()
                .find(|candidate| candidate.id == current)
            else {
                break;
            };
            match feature.occurrence() {
                Some(occ) => current = occ.definition,
                None => break,
            }
        }
        current
    }

    /// Build the live canonical BOM lookup (`occurrence_id -> (definition_id, 1-based item_number)`)
    /// synchronized with `observe.bom`.
    ///
    /// When the document has active BOM rows (`self.bom()`), every visible occurrence maps to its
    /// leaf definition's exact 1-based position in `observe.bom`. When the document has no
    /// occurrences (`self.bom()` is empty), visible standalone body features receive deterministic
    /// 1-based item numbers in creation order.
    pub fn bom_balloon_lookup(&self) -> BomLookup {
        let bom_rows = self.bom();
        let mut lookup = BTreeMap::new();
        if !bom_rows.is_empty() {
            let def_to_item: BTreeMap<&str, u32> = bom_rows
                .iter()
                .enumerate()
                .map(|(idx, row)| (row.definition.as_str(), (idx + 1) as u32))
                .collect();
            for feature in self
                .computed_features()
                .iter()
                .filter(|feature| !feature.suppressed && !feature.hidden)
            {
                if super::links::placed_body(self, feature, |f| f.placement).is_none() {
                    continue;
                }
                let def_id = if feature.occurrence().is_some() {
                    self.leaf_definition_id(&feature.id)
                } else {
                    feature.id.clone()
                };
                if let Some(&item_number) = def_to_item.get(def_id.as_str()) {
                    lookup.insert(feature.id.clone(), (def_id, item_number));
                }
            }
            return lookup;
        }

        let mut next_item = 1_u32;
        for feature in self
            .computed_features()
            .iter()
            .filter(|feature| !feature.suppressed && !feature.hidden)
        {
            if super::links::placed_body(self, feature, |f| f.placement).is_some() {
                lookup.insert(feature.id.clone(), (feature.id.clone(), next_item));
                next_item += 1;
            }
        }
        lookup
    }

    /// Attach a validated orthographic break interval to a named drawing view.
    ///
    /// Refuses atomically (leaving the sheet and document revision untouched) if the sheet or view
    /// is missing, the view is non-orthographic, the interval is invalid/overlapping, or the break
    /// leaves no surviving geometry on either side.
    pub fn add_drawing_break(
        &mut self,
        params: &AddDrawingBreakParams,
    ) -> Result<AddedDrawingBreak, CommandError> {
        let sheet_name = params.sheet.trim().to_owned();
        let view_name = params.view.trim().to_owned();
        let mut sheet = self
            .document
            .drawing_sheets
            .get(&sheet_name)
            .cloned()
            .ok_or_else(|| {
                CommandError::Refused(format!(
                    "this document states no drawing sheet `{sheet_name}`"
                ))
            })?;
        let Some(spec) = sheet.views.get_mut(&view_name) else {
            return Err(CommandError::Refused(format!(
                "view `{view_name}` is not stated on sheet `{sheet_name}`"
            )));
        };

        let interval = BreakInterval {
            orientation: params.orientation.into(),
            start_mm: params.start_mm,
            end_mm: params.end_mm,
            gap_mm: params.gap_mm,
            style: params.style.into(),
        };

        let break_count = match spec {
            DrawingViewSpec::Orthographic { breaks, .. } => {
                let updated = insert_break_interval(&view_name, breaks, interval)
                    .map_err(|err| CommandError::Refused(err.to_string()))?;
                let count = updated.len();
                *breaks = updated;
                count
            }
            other => {
                let kind = match other {
                    DrawingViewSpec::Isometric { .. } => "isometric",
                    DrawingViewSpec::Section { .. } => "section",
                    DrawingViewSpec::Detail { .. } => "detail",
                    DrawingViewSpec::Auxiliary { .. } => "auxiliary",
                    DrawingViewSpec::Orthographic { .. } => "orthographic",
                };
                return Err(CommandError::Refused(format!(
                    "invalid break on view `{view_name}`: break views are only supported on orthographic views, not `{kind}`"
                )));
            }
        };

        sheet
            .validate()
            .map_err(|err| CommandError::Refused(err.to_string()))?;

        // Validate against live scene projection before committing so out-of-range or
        // over-spanning breaks refuse atomically without mutating document revision.
        let scene = self.drawing_scene();
        let refs: Vec<(&str, &Body)> = scene
            .iter()
            .map(|(id, body)| (id.as_str(), body.as_ref()))
            .collect();
        let bom = self.bom_balloon_lookup();
        let resolved = resolve_drawing_sheet_with_bom(
            &sheet,
            &refs,
            &bom,
            self.title_block(),
            cadio_model::Tolerance::default(),
        )
        .map_err(|err| CommandError::Refused(err.to_string()))?;

        let view_size = resolved
            .views
            .iter()
            .find(|v| v.name == view_name)
            .map(|v| v.size_mm())
            .unwrap_or([0.0, 0.0]);

        self.checkpoint();
        self.document
            .drawing_sheets
            .insert(sheet_name.clone(), sheet);
        self.invalidate_caches();

        Ok(AddedDrawingBreak {
            sheet: sheet_name,
            view: view_name,
            orientation: interval.orientation.as_str().to_owned(),
            style: interval.style.as_str().to_owned(),
            start_mm: interval.start_mm,
            end_mm: interval.end_mm,
            gap_mm: interval.gap_mm,
            break_count,
            shortened_width_mm: view_size[0],
            shortened_height_mm: view_size[1],
        })
    }

    /// Attach associative BOM callout balloons to a named drawing view, synchronized with live
    /// `observe.bom` item numbers and anchored on visible occurrence geometry.
    pub fn add_drawing_balloons(
        &mut self,
        params: &AddDrawingBalloonsParams,
    ) -> Result<Vec<PlacedBomBalloon>, CommandError> {
        let sheet_name = params.sheet.trim().to_owned();
        let view_name = params.view.trim().to_owned();
        let radius_mm = params.radius_mm.unwrap_or(DEFAULT_BALLOON_RADIUS_MM);
        let min_clearance_mm = params
            .min_clearance_mm
            .unwrap_or(DEFAULT_BALLOON_CLEARANCE_MM);
        if !radius_mm.is_finite() || radius_mm <= 0.0 {
            return Err(CommandError::Refused(
                "BOM balloon `radius_mm` must be finite and greater than zero".to_owned(),
            ));
        }
        if !min_clearance_mm.is_finite() || min_clearance_mm < 0.0 {
            return Err(CommandError::Refused(
                "BOM balloon `min_clearance_mm` must be finite and non-negative".to_owned(),
            ));
        }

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
        let Some(view_spec) = sheet.views.get(&view_name).cloned() else {
            return Err(CommandError::Refused(format!(
                "view `{view_name}` is not stated on sheet `{sheet_name}`"
            )));
        };

        let scene = self.drawing_scene();
        let refs: Vec<(&str, &Body)> = scene
            .iter()
            .map(|(id, body)| (id.as_str(), body.as_ref()))
            .collect();
        let scene_ids: BTreeSet<&str> = refs.iter().map(|(id, _)| *id).collect();
        let bom = self.bom_balloon_lookup();
        let tol = cadio_model::Tolerance::default();

        let requested_targets = match &params.occurrences {
            Some(requested) => {
                if requested.is_empty() {
                    return Err(CommandError::Refused(
                        "BOM balloon `occurrences` list cannot be empty".to_owned(),
                    ));
                }
                let mut seen = BTreeSet::new();
                let mut targets = Vec::with_capacity(requested.len());
                for raw in requested {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return Err(CommandError::Refused(
                            "BOM balloon occurrence identifier cannot be empty".to_owned(),
                        ));
                    }
                    let resolved_id = self.resolve_feature_alias(trimmed).to_owned();
                    if !seen.insert(resolved_id.clone()) {
                        return Err(CommandError::Refused(format!(
                            "duplicate BOM balloon target occurrence `{resolved_id}`"
                        )));
                    }
                    if !scene_ids.contains(resolved_id.as_str()) {
                        return Err(CommandError::Refused(format!(
                            "invalid BOM balloon target `{trimmed}`: occurrence does not exist or is hidden/suppressed"
                        )));
                    }
                    let Some((definition_id, item_number)) = bom.get(&resolved_id).cloned() else {
                        return Err(CommandError::Refused(format!(
                            "invalid BOM balloon target `{trimmed}`: occurrence is not in the bill of materials"
                        )));
                    };
                    targets.push(BomBalloonTarget {
                        occurrence_id: resolved_id,
                        definition_id,
                        item_number,
                    });
                }
                Some(targets)
            }
            None => None,
        };

        let projection = project_view_for_balloons(&sheet, &view_name, &view_spec, &refs, tol)?;

        let targets = match requested_targets {
            Some(targets) => targets,
            None => {
                let visible_bodies: BTreeSet<&str> = projection
                    .segments
                    .iter()
                    .filter(|seg| {
                        matches!(
                            seg.kind,
                            ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette
                        )
                    })
                    .map(|seg| seg.source_body.as_str())
                    .collect();
                let mut targets: Vec<BomBalloonTarget> = bom
                    .iter()
                    .filter(|(occ_id, _)| visible_bodies.contains(occ_id.as_str()))
                    .map(|(occ_id, (def_id, item_number))| BomBalloonTarget {
                        occurrence_id: occ_id.clone(),
                        definition_id: def_id.clone(),
                        item_number: *item_number,
                    })
                    .collect();
                targets.sort_by(|a, b| {
                    a.item_number
                        .cmp(&b.item_number)
                        .then_with(|| a.occurrence_id.cmp(&b.occurrence_id))
                });
                if targets.is_empty() {
                    return Err(CommandError::Refused(format!(
                        "view `{view_name}` has no visible BOM occurrences to annotate with balloons"
                    )));
                }
                targets
            }
        };

        let view_scale = view_spec.placement().scale;
        let config = BalloonLayoutConfig::for_view_scale(radius_mm, min_clearance_mm, view_scale);
        let placed_geoms = layout_bom_balloons(&projection, &targets, config)
            .map_err(|err| CommandError::Refused(err.to_string()))?;

        let replaced_ids: BTreeSet<&str> = targets
            .iter()
            .map(|target| target.occurrence_id.as_str())
            .collect();

        let mut next = sheet;
        let view_annotations = next.annotations.entry(view_name.clone()).or_default();
        view_annotations.retain(|ann| match &ann.geometry {
            AnnotationGeometry::BomBalloon { occurrence_id, .. } => {
                !replaced_ids.contains(occurrence_id.as_str())
            }
            _ => true,
        });
        for geom in &placed_geoms {
            view_annotations.push(DrawingAnnotation::new(geom.clone()));
        }

        next.validate()
            .map_err(|err| CommandError::Refused(err.to_string()))?;

        // Verify the entire updated sheet resolves cleanly with live BOM sync before checkpointing.
        let resolved = resolve_drawing_sheet_with_bom(&next, &refs, &bom, self.title_block(), tol)
            .map_err(|err| CommandError::Refused(err.to_string()))?;

        self.checkpoint();
        self.document.drawing_sheets.insert(sheet_name, next);
        self.invalidate_caches();

        let placed: Vec<PlacedBomBalloon> = resolved
            .views
            .iter()
            .find(|v| v.name == view_name)
            .into_iter()
            .flat_map(|v| v.annotations.iter())
            .filter_map(|ann| match &ann.geometry {
                AnnotationGeometry::BomBalloon {
                    anchor_mm,
                    center_mm,
                    radius_mm,
                    item_number,
                    occurrence_id,
                    definition_id,
                } if replaced_ids.contains(occurrence_id.as_str()) => Some(PlacedBomBalloon {
                    occurrence_id: occurrence_id.clone(),
                    definition_id: definition_id.clone(),
                    item_number: *item_number,
                    anchor_mm: *anchor_mm,
                    center_mm: *center_mm,
                    radius_mm: *radius_mm,
                }),
                _ => None,
            })
            .collect();

        Ok(placed)
    }
}

fn project_view_for_balloons(
    sheet: &cadio_model::drawing::DrawingSheet,
    view_name: &str,
    spec: &DrawingViewSpec,
    scene: &[(&str, &Body)],
    tol: cadio_model::Tolerance,
) -> Result<DrawingProjection, CommandError> {
    match spec {
        DrawingViewSpec::Orthographic { breaks, .. } => {
            let proj = project_scene(scene, view_projection(spec), tol);
            if breaks.is_empty() {
                Ok(proj)
            } else {
                apply_break_view(view_name, &proj, breaks)
                    .map(|broken| broken.projection)
                    .map_err(|err| CommandError::Refused(err.to_string()))
            }
        }
        DrawingViewSpec::Isometric { .. } => Ok(project_scene(scene, ProjectionView::Iso, tol)),
        DrawingViewSpec::Section {
            plane_origin_mm,
            plane_normal,
            direction,
            up,
            ..
        } => {
            let plane = SectionPlane::new(*plane_origin_mm, *plane_normal)
                .map_err(|err| CommandError::Refused(err.to_string()))?;
            Ok(project_section_view(
                scene,
                plane,
                ProjectionView::Custom {
                    direction: *direction,
                    up: *up,
                },
                tol,
            ))
        }
        DrawingViewSpec::Auxiliary { direction, up, .. } => {
            auxiliary_view(scene, *direction, *up, tol)
                .map_err(|err| CommandError::Refused(err.to_string()))
        }
        DrawingViewSpec::Detail {
            parent,
            crop,
            label,
            ..
        } => {
            let Some(parent_spec) = sheet.views.get(parent) else {
                return Err(CommandError::Refused(format!(
                    "detail view `{view_name}` crops missing parent `{parent}`"
                )));
            };
            let parent_proj = project_view_for_balloons(sheet, parent, parent_spec, scene, tol)?;
            let detail = detail_view(&parent_proj, *crop, 1.0, label, tol)
                .map_err(|err| CommandError::Refused(err.to_string()))?;
            Ok(detail.to_projection(parent_proj.view))
        }
    }
}
