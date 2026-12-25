//! Sheet metal session operations: base flange creation, edge bend flanges,
//! corner bend relief cutouts, read-only bend-table & flat-pattern inspection,
//! and atomic 7-bit ASCII DXF R12 flat-pattern export.

use std::sync::Arc;

use cadio_kernel::sheet_metal::{
    build_sheet_metal_body, unfold_flat_pattern, validate_sheet_metal_body,
};
use cadio_model::commands::{
    SHEET_BASE_FLANGE, SheetBaseFlangeParams, SheetCornerReliefParams, SheetEdgeFlangeParams,
};
use cadio_model::sheet_metal::{BendSpec, BendTableRow, CornerReliefSpec, SheetMetalModel};
use cadio_model::{Body, Tolerance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Feature, Recipe, Session};

/// Read-only sheet metal bend table and 2D flat-pattern summary returned by `observe.sheet_metal`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetMetalReport {
    /// Observed sheet metal feature identifier.
    pub id: String,
    /// Constant sheet thickness in millimetres.
    pub thickness_mm: f64,
    /// Default neutral-axis K-factor in `(0.0, 1.0]`.
    pub k_factor: f64,
    /// Default inside cylindrical bend radius in millimetres.
    pub inside_radius_mm: f64,
    /// Total number of planar flanges (base flange + child edge flanges).
    pub flange_count: usize,
    /// Number of bends in the sheet metal tree.
    pub bend_count: usize,
    /// Number of corner relief cutout contours in the unfolded flat pattern.
    pub relief_count: usize,
    /// Unfolded flat-pattern width along local `+X` in millimetres.
    pub flat_width_mm: f64,
    /// Unfolded flat-pattern height along local `+Y` in millimetres.
    pub flat_height_mm: f64,
    /// Minimum `[x, y]` corner of the 2D flat-pattern bounding envelope in millimetres.
    pub flat_bounds_min: [f64; 2],
    /// Maximum `[x, y]` corner of the 2D flat-pattern bounding envelope in millimetres.
    pub flat_bounds_max: [f64; 2],
    /// Exact net unfolded blank area (outer contour minus interior cutouts) in `mm²`.
    pub unfolded_area_mm2: f64,
    /// Deterministic bend table rows (`OSSB`, `BA`, `BD`, bend angle, direction, inside radius).
    pub bends: Vec<BendTableRow>,
}

/// Typed summary returned by `doc.export_flat_pattern_dxf`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportFlatPatternDxfResult {
    /// Exported sheet metal feature identifier.
    pub id: String,
    /// Destination DXF file path that was written.
    pub path: String,
    /// Unfolded flat-pattern width in millimetres.
    pub flat_width_mm: f64,
    /// Unfolded flat-pattern height in millimetres.
    pub flat_height_mm: f64,
    /// Number of bend lines written (`BEND_UP` / `BEND_DOWN`).
    pub bend_count: usize,
    /// Number of relief contours written (`RELIEF_CUT`).
    pub relief_count: usize,
    /// Canonical DXF R12 layers declared in the output file.
    pub layers: Vec<String>,
    /// File size written to disk in bytes.
    pub bytes: usize,
}

/// Prepared in-memory flat-pattern DXF payload validated before touching disk.
pub(super) struct PreparedFlatPatternDxf {
    pub(super) id: String,
    pub(super) dxf_text: String,
    pub(super) flat_width_mm: f64,
    pub(super) flat_height_mm: f64,
    pub(super) bend_count: usize,
    pub(super) relief_count: usize,
    pub(super) layers: Vec<String>,
}

/// Build the exact closed manifold B-Rep [`Body`] for a `doc.sheet_base_flange` recipe.
pub(super) fn build_sheet_base_flange_body(params: &SheetBaseFlangeParams) -> Result<Body, String> {
    let model = params.to_model()?;
    build_sheet_metal_body(&model, Tolerance::default()).map_err(|err| err.to_string())
}

impl Session {
    /// Create a constant-thickness planar sheet metal base flange feature.
    pub fn create_sheet_base_flange(
        &mut self,
        params: &SheetBaseFlangeParams,
    ) -> Result<Feature, String> {
        let model = params.to_model()?;
        let value = serde_json::to_value(params).map_err(|err| err.to_string())?;
        let feature = self
            .create_from(Recipe::new(SHEET_BASE_FLANGE, value), params.name.clone())?
            .clone();
        self.document.sheet_metals.insert(feature.id.clone(), model);
        Ok(feature)
    }

    /// Add a cylindrical edge bend flange in place onto an existing sheet metal feature.
    pub fn add_sheet_edge_flange(
        &mut self,
        params: &SheetEdgeFlangeParams,
    ) -> Result<Feature, String> {
        params.validate()?;
        let target_id = self.resolve_feature_alias(&params.id).to_owned();
        let idx = self.find_active_sheet_feature_index(&target_id)?;
        let mut model = self.require_sheet_metal_model(&target_id, idx)?.clone();

        let bend_id = params
            .bend_id
            .clone()
            .unwrap_or_else(|| model.next_bend_id());
        let spec = BendSpec {
            id: bend_id,
            parent_flange: params
                .parent_flange
                .clone()
                .unwrap_or_else(|| "base".to_owned()),
            edge_selector: params.edge.clone(),
            angle_deg: params.angle_deg,
            inside_radius_mm: params
                .inside_radius_mm
                .unwrap_or(model.default_inside_radius_mm),
            flange_length_mm: params.length_mm,
            k_factor: params.k_factor.unwrap_or(model.default_k_factor),
            direction: params.direction,
            start_offset_mm: params.start_offset_mm,
            end_offset_mm: params.end_offset_mm,
            relief: params.relief,
        };
        model.bends.push(spec);
        model.validate()?;

        let body =
            build_sheet_metal_body(&model, Tolerance::default()).map_err(|err| err.to_string())?;
        let body_arc = Arc::new(body);
        let updates = self.dependent_bodies(idx, Some(body_arc.clone()), None, None, None)?;

        self.checkpoint();
        self.document.sheet_metals.insert(target_id.clone(), model);
        self.replace_feature_body(idx, body_arc, None);
        self.apply_dependent_changes(updates);
        self.revision += 1;
        self.dirty = true;
        Ok(self.document.features[idx].clone())
    }

    /// Apply or update corner bend relief cutouts in place on an existing sheet metal feature.
    pub fn apply_sheet_corner_relief(
        &mut self,
        params: &SheetCornerReliefParams,
    ) -> Result<Feature, String> {
        params.validate()?;
        let target_id = self.resolve_feature_alias(&params.id).to_owned();
        let idx = self.find_active_sheet_feature_index(&target_id)?;
        let mut model = self.require_sheet_metal_model(&target_id, idx)?.clone();

        if model.bends.is_empty() {
            return Err(format!(
                "sheet metal feature `{target_id}` has no edge bend flanges to apply corner relief to"
            ));
        }
        let thickness = model.thickness_mm;
        let make_spec = |inside_radius: f64| {
            let mut spec = CornerReliefSpec::defaults_for(params.kind, thickness, inside_radius);
            if let Some(w) = params.width_mm {
                spec.width_mm = w;
            }
            if let Some(d) = params.depth_mm {
                spec.depth_mm = d;
            }
            spec.end = params.end;
            spec
        };
        match params.bend_id.as_deref() {
            Some(target_bend) => {
                let bend = model
                    .bends
                    .iter_mut()
                    .find(|b| b.id == target_bend)
                    .ok_or_else(|| {
                        format!("unknown bend `{target_bend}` on sheet metal feature `{target_id}`")
                    })?;
                let spec = make_spec(bend.inside_radius_mm);
                spec.validate()?;
                bend.relief = Some(spec);
            }
            None => {
                for bend in &mut model.bends {
                    let spec = make_spec(bend.inside_radius_mm);
                    spec.validate()?;
                    bend.relief = Some(spec);
                }
            }
        }
        model.validate()?;

        let body =
            build_sheet_metal_body(&model, Tolerance::default()).map_err(|err| err.to_string())?;
        let body_arc = Arc::new(body);
        let updates = self.dependent_bodies(idx, Some(body_arc.clone()), None, None, None)?;

        self.checkpoint();
        self.document.sheet_metals.insert(target_id.clone(), model);
        self.replace_feature_body(idx, body_arc, None);
        self.apply_dependent_changes(updates);
        self.revision += 1;
        self.dirty = true;
        Ok(self.document.features[idx].clone())
    }

    /// Read-only inspection of a sheet metal feature's bend table and unfolded flat pattern.
    ///
    /// Never mutates document state, revision, undo/redo stacks, or dirty flags.
    pub fn observe_sheet_metal(&self, id: Option<&str>) -> Result<SheetMetalReport, String> {
        let (target_id, model) = self.resolve_sheet_metal_target(id)?;
        let flat = unfold_flat_pattern(model).map_err(|err| err.to_string())?;
        Ok(SheetMetalReport {
            id: target_id,
            thickness_mm: model.thickness_mm,
            k_factor: model.default_k_factor,
            inside_radius_mm: model.default_inside_radius_mm,
            flange_count: 1 + model.bends.len(),
            bend_count: model.bends.len(),
            relief_count: flat.relief_contours.len(),
            flat_width_mm: flat.bounds_max[0] - flat.bounds_min[0],
            flat_height_mm: flat.bounds_max[1] - flat.bounds_min[1],
            flat_bounds_min: flat.bounds_min,
            flat_bounds_max: flat.bounds_max,
            unfolded_area_mm2: flat.unfolded_area_mm2,
            bends: flat.bend_table,
        })
    }

    /// Unfold and render a validated 7-bit ASCII DXF R12 flat pattern in memory before disk write.
    pub(super) fn prepare_flat_pattern_dxf(
        &self,
        id: Option<&str>,
    ) -> Result<PreparedFlatPatternDxf, String> {
        let (target_id, model) = self.resolve_sheet_metal_target(id)?;
        let flat = unfold_flat_pattern(model).map_err(|err| err.to_string())?;
        let dxf_text = cadio_exchange::dxf::dxf_flat_pattern_text(&flat, self.unit())
            .map_err(|err| err.to_string())?;
        Ok(PreparedFlatPatternDxf {
            id: target_id,
            dxf_text,
            flat_width_mm: flat.bounds_max[0] - flat.bounds_min[0],
            flat_height_mm: flat.bounds_max[1] - flat.bounds_min[1],
            bend_count: flat.bend_lines.len(),
            relief_count: flat.relief_contours.len(),
            layers: vec![
                cadio_exchange::dxf::LAYER_OUTER_CUT.to_owned(),
                cadio_exchange::dxf::LAYER_RELIEF_CUT.to_owned(),
                cadio_exchange::dxf::LAYER_BEND_UP.to_owned(),
                cadio_exchange::dxf::LAYER_BEND_DOWN.to_owned(),
                cadio_exchange::dxf::LAYER_DIMENSIONS.to_owned(),
            ],
        })
    }

    /// Read-only access to the active sheet metal model map (for diagnostics & tests).
    pub fn sheet_metal_model(&self, id: &str) -> Option<&SheetMetalModel> {
        let resolved = self.resolve_feature_alias(id);
        self.document.sheet_metals.get(resolved)
    }

    fn require_sheet_metal_model(
        &self,
        target_id: &str,
        feature_idx: usize,
    ) -> Result<&SheetMetalModel, String> {
        if let Some(model) = self.document.sheet_metals.get(target_id) {
            return Ok(model);
        }
        if let Some(body) = self.document.features[feature_idx].body.as_deref()
            && let Err(err) = validate_sheet_metal_body(body)
        {
            return Err(format!("feature `{target_id}`: {err}"));
        }
        Err(format!(
            "feature `{target_id}` is not a sheet metal feature (create one with `doc.sheet_base_flange`)"
        ))
    }

    fn resolve_sheet_metal_target(
        &self,
        named: Option<&str>,
    ) -> Result<(String, &SheetMetalModel), String> {
        if let Some(raw_id) = named {
            let target_id = self.resolve_feature_alias(raw_id).to_owned();
            let idx = self.find_active_sheet_feature_index(&target_id)?;
            let model = self.require_sheet_metal_model(&target_id, idx)?;
            return Ok((target_id, model));
        }

        // Prefer a single selected active sheet metal feature when present.
        if let Some(selected_id) = self.single_selected_entity()
            && let Ok(idx) = self.find_active_sheet_feature_index(&selected_id)
        {
            let model = self.require_sheet_metal_model(&selected_id, idx)?;
            return Ok((selected_id, model));
        }

        // Otherwise pick the most recent active computed sheet metal feature.
        for feature in self.computed_features().iter().rev() {
            if feature.suppressed {
                continue;
            }
            if let Some(model) = self.document.sheet_metals.get(&feature.id) {
                return Ok((feature.id.clone(), model));
            }
        }

        // If the document has a non-sheet body (e.g. sphere/torus/box), validate it so callers
        // receive the exact non-developable kernel diagnostic instead of a generic empty message.
        if let Some(feature) = self
            .computed_features()
            .iter()
            .rev()
            .find(|f| !f.suppressed && f.body.is_some())
        {
            if let Some(body) = feature.body.as_deref()
                && let Err(err) = validate_sheet_metal_body(body)
            {
                return Err(format!("feature `{}`: {err}", feature.id));
            }
            return Err(format!(
                "feature `{}` is not a sheet metal feature (create one with `doc.sheet_base_flange`)",
                feature.id
            ));
        }

        Err("document has no sheet metal feature to unfold or inspect".to_owned())
    }

    fn find_active_sheet_feature_index(&self, target_id: &str) -> Result<usize, String> {
        let Some(idx) = self
            .document
            .features
            .iter()
            .position(|f| f.id == target_id)
        else {
            return Err(format!("unknown feature `{target_id}`"));
        };
        if idx >= self.rollback() {
            return Err(format!("feature `{target_id}` is rolled back"));
        }
        if self.document.features[idx].suppressed {
            return Err(format!("feature `{target_id}` is suppressed"));
        }
        Ok(idx)
    }

    fn single_selected_entity(&self) -> Option<String> {
        let picks = self.view.selection().picks();
        let mut unique: Option<String> = None;
        for pick in picks {
            let entity = pick.entity.to_string();
            match &unique {
                None => unique = Some(entity),
                Some(prev) if prev == &entity => {}
                Some(_) => return None,
            }
        }
        unique
    }
}
