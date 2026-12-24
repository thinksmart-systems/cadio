//! Structural weldment session operations: member extrusion, miter/butt trimming,
//! saddle coping, weld callout persistence, and deterministic cut-list generation.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadio_kernel::weldment::{
    build_weld_member_body as kernel_build_weld_member_body, canonicalize_cut_treatments,
    cope_member_to_body, infer_cope_keep_anchor, infer_member_keep_anchor, measure_cut_member,
    member_local_frame, required_miter_stock_extensions, trim_member_butt,
    trim_member_butt_to_body, trim_member_miter, trim_miter_pair_from_members,
};
use cadio_model::commands::{
    CopeMemberParams, TRIM_MEMBER, TrimMemberKind, TrimMemberParams, WELD_MEMBER, WeldMemberParams,
};
use cadio_model::{Body, Document, Point3, Tolerance, Vector3, WeldCallout};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{BomRow, Feature, Placement, Recipe, Session};

/// One grouped cut-list row returned by `observe.cut_list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CutListItem {
    /// Canonical structural profile designation (e.g. `"SHS 40x40x3 R3"`, `"CHS 25x2.5"`).
    pub profile: String,
    /// Cut length along the member spine in millimetres (rounded to 0.1 mm).
    pub length_mm: f64,
    /// Canonical end-treatment signature for the first end.
    pub start_treatment: String,
    /// Canonical end-treatment signature for the second end.
    pub end_treatment: String,
    /// Number of identical cut pieces in this group.
    pub quantity: usize,
    /// Total mass in grams for this group (or per-piece * quantity).
    pub mass_g: f64,
    /// Material assignment for this group, when specified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
}

/// Total raw linear stock required for one structural profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StockTotal {
    /// Canonical structural profile designation.
    pub profile: String,
    /// Sum of cut lengths across all members using this profile, in millimetres.
    pub total_length_mm: f64,
    /// Total number of cut pieces using this profile.
    pub count: usize,
}

/// Deterministic cut-list result returned by `observe.cut_list`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CutListResult {
    pub items: Vec<CutListItem>,
    pub stock_totals: Vec<StockTotal>,
}

/// Pre-compute miter stock extensions across all `doc.trim_member` records in `document`
/// before replay so multi-mitered members (e.g. mitered at both ends) receive their full
/// required extensions up front when `doc.weld_member` executes, preserving all cuts.
pub(super) fn precompute_miter_extensions(document: &mut Document) {
    if !document.program.iter().any(|r| r.command == TRIM_MEMBER) {
        return;
    }
    let mut member_indices: BTreeMap<String, usize> = BTreeMap::new();
    let mut members: BTreeMap<usize, WeldMemberParams> = BTreeMap::new();
    for (idx, rec) in document.program.iter().enumerate() {
        if rec.command == WELD_MEMBER
            && let Ok(params) = serde_json::from_value::<WeldMemberParams>(rec.params.clone())
        {
            member_indices.insert(rec.id.clone(), idx);
            members.insert(idx, params);
        }
    }
    if members.is_empty() {
        return;
    }

    let mut changed = false;
    for rec in &document.program {
        if rec.command != TRIM_MEMBER {
            continue;
        }
        let Ok(trim) = serde_json::from_value::<TrimMemberParams>(rec.params.clone()) else {
            continue;
        };
        if trim.kind != TrimMemberKind::Miter
            || (trim.plane_origin.is_some() && trim.plane_normal.is_some())
        {
            continue;
        }
        let Some(target_id) = trim.target.as_deref() else {
            continue;
        };
        let Some(&idx_a) = member_indices.get(&trim.member) else {
            continue;
        };
        let Some(&idx_b) = member_indices.get(target_id) else {
            continue;
        };
        if idx_a == idx_b {
            continue;
        }
        let Some(([a_s, a_e], pad_a, [b_s, b_e], pad_b)) =
            required_miter_stock_extensions(&members[&idx_a], &members[&idx_b])
        else {
            continue;
        };
        if let Some(pa) = members.get_mut(&idx_a) {
            if a_s && pad_a > pa.extend_start_mm + 1e-6 {
                pa.extend_start_mm = pad_a;
                changed = true;
            }
            if a_e && pad_a > pa.extend_end_mm + 1e-6 {
                pa.extend_end_mm = pad_a;
                changed = true;
            }
        }
        if trim.trim_both.unwrap_or(true)
            && let Some(pb) = members.get_mut(&idx_b)
        {
            if b_s && pad_b > pb.extend_start_mm + 1e-6 {
                pb.extend_start_mm = pad_b;
                changed = true;
            }
            if b_e && pad_b > pb.extend_end_mm + 1e-6 {
                pb.extend_end_mm = pad_b;
                changed = true;
            }
        }
    }

    if changed {
        for (idx, params) in members {
            if let Ok(val) = serde_json::to_value(params) {
                document.program[idx].params = val;
            }
        }
    }
}

/// Build the exact closed manifold B-Rep [`Body`] for a `doc.weld_member` recipe.
pub(super) fn build_weld_member_body(params: &WeldMemberParams) -> Result<Body, String> {
    kernel_build_weld_member_body(params, Tolerance::default()).map_err(|err| err.to_string())
}

impl Session {
    /// Create a structural weldment member (or gusset/cap/plate) feature.
    pub fn create_weld_member(&mut self, params: &WeldMemberParams) -> Result<&Feature, String> {
        params.validate()?;
        let value = serde_json::to_value(params).map_err(|err| err.to_string())?;
        self.create_from(Recipe::new(WELD_MEMBER, value), params.name.clone())
    }

    /// Trim a structural member in place via planar miter or butt cut.
    pub fn trim_member(&mut self, params: &TrimMemberParams) -> Result<Feature, String> {
        params.validate()?;
        let tol = Tolerance::default();
        let member_id = self.resolve_feature_alias(&params.member).to_owned();
        let member_idx = self.find_active_feature_index(&member_id)?;
        ensure_direct_weldment_feature(&self.document.features[member_idx], &member_id)?;
        let member_placement = self.document.features[member_idx].placement;
        let member_body_local = self.document.features[member_idx]
            .body
            .clone()
            .ok_or_else(|| format!("feature `{member_id}` has no solid body"))?;
        let mut member_body: Arc<Body> = match member_placement.apply_body(&member_body_local) {
            std::borrow::Cow::Borrowed(_) => member_body_local,
            std::borrow::Cow::Owned(placed) => Arc::new(placed),
        };
        let member_meta = extract_member_params(&self.document.features[member_idx])
            .map(|m| placed_member_params(&member_placement, &m));

        match params.kind {
            TrimMemberKind::Miter => {
                if let (Some(orig), Some(norm)) = (params.plane_origin, params.plane_normal) {
                    let origin = Point3::new(orig[0], orig[1], orig[2]);
                    let normal = Vector3::new(norm[0], norm[1], norm[2]);
                    let anchor = match params.keep_anchor {
                        Some(a) => Point3::new(a[0], a[1], a[2]),
                        None => infer_member_keep_anchor(
                            &member_body,
                            origin,
                            normal,
                            member_meta.as_ref(),
                        )
                        .map_err(|e| e.to_string())?,
                    };
                    let trimmed_world =
                        trim_member_miter(&member_body, origin, normal, anchor, tol)
                            .map_err(|err| err.to_string())?;
                    let trimmed_arc =
                        Arc::new(member_placement.unapply_body(&trimmed_world).into_owned());
                    let updates = self.dependent_bodies(
                        member_idx,
                        Some(trimmed_arc.clone()),
                        None,
                        None,
                        None,
                    )?;
                    self.checkpoint();
                    self.replace_feature_body(member_idx, trimmed_arc, None);
                    self.apply_dependent_changes(updates);
                    self.revision += 1;
                    self.dirty = true;
                    return Ok(self.document.features[member_idx].clone());
                }

                let target_raw = params.target.as_deref().ok_or_else(|| {
                    "miter trim without explicit plane requires `target`".to_owned()
                })?;
                let target_id = self.resolve_feature_alias(target_raw);
                let target_idx = self.find_active_feature_index(target_id)?;
                let target_placement = self.document.features[target_idx].placement;
                let target_body_local = self.document.features[target_idx]
                    .body
                    .clone()
                    .ok_or_else(|| format!("target feature `{target_id}` has no solid body"))?;
                let mut target_body: Arc<Body> =
                    match target_placement.apply_body(&target_body_local) {
                        std::borrow::Cow::Borrowed(_) => target_body_local,
                        std::borrow::Cow::Owned(placed) => Arc::new(placed),
                    };
                let mut target_meta = extract_member_params(&self.document.features[target_idx])
                    .map(|m| placed_member_params(&target_placement, &m))
                    .ok_or_else(|| {
                        format!(
                            "automatic miter trim requires `{target_id}` to be a structural member"
                        )
                    })?;
                let mut m_meta = member_meta.ok_or_else(|| {
                    format!("automatic miter trim requires `{member_id}` to be a structural member")
                })?;

                // Recompute miter stock extensions from the resolved member profiles and endpoints
                // so parameter updates (e.g. resizing 40mm -> 200mm tubes) still yield full miters.
                if let Some(([a_s, a_e], pad_a, [b_s, b_e], pad_b)) =
                    required_miter_stock_extensions(&m_meta, &target_meta)
                {
                    let mut rebuild_a = false;
                    if a_s && pad_a > m_meta.extend_start_mm + 1e-6 {
                        m_meta.extend_start_mm = pad_a;
                        rebuild_a = true;
                    }
                    if a_e && pad_a > m_meta.extend_end_mm + 1e-6 {
                        m_meta.extend_end_mm = pad_a;
                        rebuild_a = true;
                    }
                    if rebuild_a {
                        member_body = Arc::new(build_weld_member_body(&m_meta)?);
                    }
                    let mut rebuild_b = false;
                    if b_s && pad_b > target_meta.extend_start_mm + 1e-6 {
                        target_meta.extend_start_mm = pad_b;
                        rebuild_b = true;
                    }
                    if b_e && pad_b > target_meta.extend_end_mm + 1e-6 {
                        target_meta.extend_end_mm = pad_b;
                        rebuild_b = true;
                    }
                    if rebuild_b {
                        target_body = Arc::new(build_weld_member_body(&target_meta)?);
                    }
                }

                let explicit_anchor = params.keep_anchor.map(|a| Point3::new(a[0], a[1], a[2]));
                let trim_both = params.trim_both.unwrap_or(true);
                let (trimmed_a_world, trimmed_b_world) = trim_miter_pair_from_members(
                    &member_body,
                    &m_meta,
                    &target_body,
                    &target_meta,
                    explicit_anchor,
                    trim_both,
                    tol,
                )
                .map_err(|e| e.to_string())?;

                let trimmed_a_arc =
                    Arc::new(member_placement.unapply_body(&trimmed_a_world).into_owned());
                let trimmed_b_arc = trimmed_b_world
                    .map(|tb| Arc::new(target_placement.unapply_body(&tb).into_owned()));
                let updates = {
                    let mut staged = self.clone_document();
                    staged.replace_feature_body(member_idx, trimmed_a_arc.clone(), None);
                    if let Some(tb) = &trimmed_b_arc {
                        staged.replace_feature_body(target_idx, tb.clone(), None);
                    }
                    self.evaluate_dependencies(&mut staged)?
                };

                self.checkpoint();
                self.replace_feature_body(member_idx, trimmed_a_arc, None);
                if let Some(tb) = trimmed_b_arc {
                    self.replace_feature_body(target_idx, tb, None);
                }
                self.apply_dependent_changes(updates);
                self.revision += 1;
                self.dirty = true;
                Ok(self.document.features[member_idx].clone())
            }
            TrimMemberKind::Butt => {
                let (trimmed_world, is_start_end) = if let (Some(orig), Some(norm)) =
                    (params.plane_origin, params.plane_normal)
                {
                    let o = Point3::new(orig[0], orig[1], orig[2]);
                    let n = Vector3::new(norm[0], norm[1], norm[2]);
                    let a = match params.keep_anchor {
                        Some(p) => Point3::new(p[0], p[1], p[2]),
                        None => infer_member_keep_anchor(&member_body, o, n, member_meta.as_ref())
                            .map_err(|e| e.to_string())?,
                    };
                    let is_start = member_meta
                        .as_ref()
                        .is_some_and(|m| is_closer_to_start(m, o));
                    let body = trim_member_butt(&member_body, o, n, a, tol)
                        .map_err(|err| err.to_string())?;
                    (body, is_start)
                } else {
                    let target_raw = params.target.as_deref().ok_or_else(|| {
                        "butt trim without explicit plane requires `target`".to_owned()
                    })?;
                    let target_id = self.resolve_feature_alias(target_raw);
                    let target_idx = self.find_active_feature_index(target_id)?;
                    let target_placement = self.document.features[target_idx].placement;
                    let target_body_local = self.document.features[target_idx]
                        .body
                        .clone()
                        .ok_or_else(|| format!("target feature `{target_id}` has no solid body"))?;
                    let target_body: Arc<Body> =
                        match target_placement.apply_body(&target_body_local) {
                            std::borrow::Cow::Borrowed(_) => target_body_local,
                            std::borrow::Cow::Owned(placed) => Arc::new(placed),
                        };
                    let m_meta = member_meta.ok_or_else(|| {
                        format!(
                            "automatic butt trim requires `{member_id}` to be a structural member"
                        )
                    })?;
                    let m_start = Point3::new(m_meta.start[0], m_meta.start[1], m_meta.start[2]);
                    let m_end = Point3::new(m_meta.end[0], m_meta.end[1], m_meta.end[2]);
                    let explicit_anchor = params.keep_anchor.map(|p| Point3::new(p[0], p[1], p[2]));
                    trim_member_butt_to_body(
                        &member_body,
                        m_start,
                        m_end,
                        &target_body,
                        explicit_anchor,
                        tol,
                    )
                    .map_err(|err| err.to_string())?
                };

                let trimmed_arc =
                    Arc::new(member_placement.unapply_body(&trimmed_world).into_owned());
                let updates =
                    self.dependent_bodies(member_idx, Some(trimmed_arc.clone()), None, None, None)?;
                self.checkpoint();
                self.replace_feature_body(member_idx, trimmed_arc, None);
                self.apply_dependent_changes(updates);
                let entry = self
                    .document
                    .weld_butt_ends
                    .entry(member_id.to_owned())
                    .or_insert((false, false));
                if is_start_end {
                    entry.0 = true;
                } else {
                    entry.1 = true;
                }
                self.revision += 1;
                self.dirty = true;
                Ok(self.document.features[member_idx].clone())
            }
        }
    }

    /// Saddle-cope a secondary structural member in place against a curved primary member.
    pub fn cope_member(&mut self, params: &CopeMemberParams) -> Result<Feature, String> {
        params.validate()?;
        let tol = Tolerance::default();
        let member_id = self.resolve_feature_alias(&params.member).to_owned();
        let target_id = self.resolve_feature_alias(&params.target);
        let member_idx = self.find_active_feature_index(&member_id)?;
        ensure_direct_weldment_feature(&self.document.features[member_idx], &member_id)?;
        let target_idx = self.find_active_feature_index(target_id)?;

        let member_placement = self.document.features[member_idx].placement;
        let target_placement = self.document.features[target_idx].placement;
        let member_body_local = self.document.features[member_idx]
            .body
            .clone()
            .ok_or_else(|| format!("feature `{member_id}` has no solid body"))?;
        let target_body_local = self.document.features[target_idx]
            .body
            .clone()
            .ok_or_else(|| format!("target feature `{target_id}` has no solid body"))?;
        let member_body: Arc<Body> = match member_placement.apply_body(&member_body_local) {
            std::borrow::Cow::Borrowed(_) => member_body_local,
            std::borrow::Cow::Owned(placed) => Arc::new(placed),
        };
        let target_body: Arc<Body> = match target_placement.apply_body(&target_body_local) {
            std::borrow::Cow::Borrowed(_) => target_body_local,
            std::borrow::Cow::Owned(placed) => Arc::new(placed),
        };

        let keep_anchor = match params.keep_anchor {
            Some(a) => Point3::new(a[0], a[1], a[2]),
            None => {
                let m_meta = extract_member_params(&self.document.features[member_idx])
                    .map(|m| placed_member_params(&member_placement, &m))
                    .ok_or_else(|| {
                        format!(
                            "automatic cope requires `{member_id}` to be a structural member or specify `keep_anchor`"
                        )
                    })?;
                infer_cope_keep_anchor(&m_meta, &target_body).map_err(|e| e.to_string())?
            }
        };

        let coped_world = cope_member_to_body(&member_body, &target_body, keep_anchor, tol)
            .map_err(|err| err.to_string())?;
        let coped_arc = Arc::new(member_placement.unapply_body(&coped_world).into_owned());
        let updates =
            self.dependent_bodies(member_idx, Some(coped_arc.clone()), None, None, None)?;
        self.checkpoint();
        self.replace_feature_body(member_idx, coped_arc, None);
        self.apply_dependent_changes(updates);
        self.revision += 1;
        self.dirty = true;
        Ok(self.document.features[member_idx].clone())
    }

    /// Attach a standards-based [`WeldCallout`] to the document.
    pub fn add_weld_callout(&mut self, callout: WeldCallout) -> Result<WeldCallout, String> {
        callout.validate()?;
        self.checkpoint();
        self.document.weld_callouts.push(callout.clone());
        self.revision += 1;
        self.dirty = true;
        Ok(callout)
    }

    /// All persisted weld callouts in this session's document.
    pub fn weld_callouts(&self) -> &[WeldCallout] {
        &self.document.weld_callouts
    }

    /// Compute the deterministic structural cut list for all active linear weldment members.
    pub fn cut_list(&self) -> CutListResult {
        let tol = Tolerance::default();
        let scale = self.unit().millimetres_per_unit();
        let vol_scale = scale.powi(3);
        let (occ_counts, referenced_defs) = self.leaf_occurrence_counts();
        type GroupKey = (String, i64, String, String, Option<String>);
        let mut grouped: BTreeMap<GroupKey, (usize, f64)> = BTreeMap::new();
        let mut stock_totals: BTreeMap<String, (f64, usize)> = BTreeMap::new();

        for feature in self.computed_features().iter().filter(|f| !f.suppressed) {
            let Some(params) = extract_member_params(feature) else {
                continue;
            };
            if params.is_plate {
                continue;
            }
            let Some(body) = feature.body.as_ref() else {
                continue;
            };
            let mult = if referenced_defs.contains(&feature.id) {
                occ_counts.get(&feature.id).copied().unwrap_or(0).max(0) as usize
            } else {
                1
            };
            if mult == 0 {
                continue;
            }
            let spine = Vector3::new(
                params.end[0] - params.start[0],
                params.end[1] - params.start[1],
                params.end[2] - params.start[2],
            );
            let Some(axis) = spine.normalized() else {
                continue;
            };
            let Ok(meas) = measure_cut_member(body, axis, tol) else {
                continue;
            };

            let (u_axis, v_axis) = member_local_frame(axis, params.x_axis, params.roll_deg);
            let (butt_start, butt_end) = self
                .document
                .weld_butt_ends
                .get(&feature.id)
                .copied()
                .unwrap_or((false, false));

            let (start_canon, end_canon) = canonicalize_cut_treatments(
                &params,
                &meas.start_treatment,
                &meas.end_treatment,
                butt_start,
                butt_end,
                u_axis,
                v_axis,
                axis,
            );

            let len_tenths = ((meas.cut_length_mm * scale) * 10.0).round() as i64;
            let len_rounded = len_tenths as f64 / 10.0;
            let material = self.entity_materials().get(&feature.id).cloned();
            let volume_mm3 = cadio_kernel::mass::volume(body).max(0.0) * vol_scale;
            let mass_g = volume_mm3 * material_density_g_per_mm3(material.as_deref()) * mult as f64;

            let profile_spec = effective_profile_spec(&params);
            let key = (
                profile_spec.clone(),
                len_tenths,
                start_canon,
                end_canon,
                material,
            );
            grouped
                .entry(key)
                .and_modify(|(qty, mass)| {
                    *qty += mult;
                    *mass += mass_g;
                })
                .or_insert((mult, mass_g));

            stock_totals
                .entry(profile_spec)
                .and_modify(|(total_len, count)| {
                    *total_len += len_rounded * mult as f64;
                    *count += mult;
                })
                .or_insert((len_rounded * mult as f64, mult));
        }

        let items = grouped
            .into_iter()
            .map(
                |(
                    (profile, len_tenths, start_treatment, end_treatment, material),
                    (quantity, mass_g),
                )| {
                    CutListItem {
                        profile,
                        length_mm: len_tenths as f64 / 10.0,
                        start_treatment,
                        end_treatment,
                        quantity,
                        mass_g: round_tenths(mass_g),
                        material,
                    }
                },
            )
            .collect();

        let stock_totals = stock_totals
            .into_iter()
            .map(|(profile, (total_length_mm, count))| StockTotal {
                profile,
                total_length_mm: round_tenths(total_length_mm),
                count,
            })
            .collect();

        CutListResult {
            items,
            stock_totals,
        }
    }

    /// BOM rows synthesized from active structural weldment members/plates so `observe.bom`
    /// surfaces cut-list metadata alongside standard occurrence rows.
    pub(super) fn weldment_bom_rows(&self) -> Vec<BomRow> {
        let cut = self.cut_list();
        let unit = self.unit().as_str().to_owned();
        let scale = self.unit().millimetres_per_unit();
        let vol_scale = scale.powi(3);
        let mut rows: Vec<BomRow> = cut
            .items
            .into_iter()
            .map(|item| {
                let density = material_density_g_per_mm3(item.material.as_deref());
                let approx_vol = if density > 0.0 && vol_scale > 0.0 {
                    Some(round_tenths((item.mass_g / density) / vol_scale))
                } else {
                    None
                };
                let definition = match item.material.as_deref() {
                    Some(mat) => format!(
                        "{} L={:.1}mm ({} / {}) [{mat}]",
                        item.profile, item.length_mm, item.start_treatment, item.end_treatment
                    ),
                    None => format!(
                        "{} L={:.1}mm ({} / {})",
                        item.profile, item.length_mm, item.start_treatment, item.end_treatment
                    ),
                };
                BomRow {
                    definition,
                    name: item.profile.clone(),
                    quantity: item.quantity as i64,
                    unit: unit.clone(),
                    volume: approx_vol,
                    area: None,
                    mass_unavailable: None,
                    source_path: None,
                    source_configuration: None,
                    part_label: None,
                    profile: Some(item.profile),
                    cut_length_mm: Some(item.length_mm),
                    start_treatment: Some(item.start_treatment),
                    end_treatment: Some(item.end_treatment),
                    mass_g: Some(item.mass_g),
                }
            })
            .collect();

        // Include weldment plates (gussets, end caps, base plates) in BOM independently of linear stock.
        let (occ_counts, referenced_defs) = self.leaf_occurrence_counts();
        type PlateGroupKey = (String, String, i64, Option<String>);
        let mut plate_groups: BTreeMap<PlateGroupKey, (usize, f64, f64)> = BTreeMap::new();
        for feature in self.computed_features().iter().filter(|f| !f.suppressed) {
            let Some(params) = extract_member_params(feature) else {
                continue;
            };
            if !params.is_plate {
                continue;
            }
            let Some(body) = feature.body.as_ref() else {
                continue;
            };
            let mult = if referenced_defs.contains(&feature.id) {
                occ_counts.get(&feature.id).copied().unwrap_or(0).max(0) as usize
            } else {
                1
            };
            if mult == 0 {
                continue;
            }
            let spec = effective_profile_spec(&params);
            let shape_sig = cadio_design::outline::custom_profile_spec(
                params.circle_radius,
                params.inner_radius,
                &params.points,
                &params.arcs,
                &params.holes,
            );
            let dx = params.end[0] - params.start[0];
            let dy = params.end[1] - params.start[1];
            let dz = params.end[2] - params.start[2];
            let thick_mm = (dx * dx + dy * dy + dz * dz).sqrt() * scale;
            let thick_tenths = (thick_mm * 10.0).round() as i64;
            let material = self.entity_materials().get(&feature.id).cloned();
            let vol = cadio_kernel::mass::volume(body).max(0.0) * mult as f64;
            let mass_g = (vol * vol_scale) * material_density_g_per_mm3(material.as_deref());
            plate_groups
                .entry((spec, shape_sig, thick_tenths, material))
                .and_modify(|(qty, total_vol, total_mass)| {
                    *qty += mult;
                    *total_vol += vol;
                    *total_mass += mass_g;
                })
                .or_insert((mult, vol, mass_g));
        }

        for ((spec, shape_sig, thick_tenths, material), (qty, total_vol, total_mass)) in
            plate_groups
        {
            let mut definition =
                format!("{spec} T={:.1}mm [{shape_sig}]", thick_tenths as f64 / 10.0);
            if let Some(mat) = material.as_deref() {
                definition.push_str(&format!(" [{mat}]"));
            }
            rows.push(BomRow {
                definition,
                name: spec.clone(),
                quantity: qty as i64,
                unit: unit.clone(),
                volume: Some(round_tenths(total_vol)),
                area: None,
                mass_unavailable: None,
                source_path: None,
                source_configuration: None,
                part_label: None,
                profile: Some(spec),
                cut_length_mm: None,
                start_treatment: None,
                end_treatment: None,
                mass_g: Some(round_tenths(total_mass)),
            });
        }

        rows
    }

    fn find_active_feature_index(&self, id: &str) -> Result<usize, String> {
        self.document
            .features
            .iter()
            .position(|f| f.id == id && !f.suppressed)
            .ok_or_else(|| format!("active feature `{id}` not found"))
    }
}

fn extract_member_params(feature: &Feature) -> Option<WeldMemberParams> {
    let recipe = feature.recipe.as_ref()?;
    if recipe.command != WELD_MEMBER {
        return None;
    }
    serde_json::from_value(recipe.params.clone()).ok()
}

fn ensure_direct_weldment_feature(feature: &Feature, id: &str) -> Result<(), String> {
    if feature.occurrence().is_some() {
        return Err(format!(
            "`{id}` is a part seen in a position, not the part: trim or cope the definition"
        ));
    }
    if feature
        .recipe
        .as_ref()
        .is_some_and(|r| r.command == cadio_model::commands::MIRROR)
    {
        return Err(format!(
            "`{id}` is a mirrored feature, not an independent member: trim or cope the source feature"
        ));
    }
    Ok(())
}

fn placed_member_params(placement: &Placement, params: &WeldMemberParams) -> WeldMemberParams {
    let s = placement.apply(Point3::new(
        params.start[0],
        params.start[1],
        params.start[2],
    ));
    let e = placement.apply(Point3::new(params.end[0], params.end[1], params.end[2]));
    let local_axis = (Vector3::new(params.end[0], params.end[1], params.end[2])
        - Vector3::new(params.start[0], params.start[1], params.start[2]))
    .normalized()
    .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let orig_x = cadio_kernel::weldment::member_local_frame(local_axis, params.x_axis, 0.0).0;
    let o = placement.apply(Point3::new(0.0, 0.0, 0.0));
    let p = placement.apply(Point3::new(orig_x.x, orig_x.y, orig_x.z));
    let placed_x = [p.x - o.x, p.y - o.y, p.z - o.z];
    let mut out = params.clone();
    out.start = [s.x, s.y, s.z];
    out.end = [e.x, e.y, e.z];
    out.x_axis = Some(placed_x);
    out
}

fn is_closer_to_start(meta: &WeldMemberParams, pt: Point3) -> bool {
    let s = Point3::new(meta.start[0], meta.start[1], meta.start[2]);
    let e = Point3::new(meta.end[0], meta.end[1], meta.end[2]);
    s.distance(pt) <= e.distance(pt)
}

fn material_density_g_per_mm3(material: Option<&str>) -> f64 {
    match material.unwrap_or("steel") {
        "aluminum" | "brushed_aluminum" | "anodized_black" | "anodized_red" | "anodized_cobalt"
        | "anodized_blue" => 2.70e-3,
        "stainless" | "stainless_steel" | "chrome_steel" => 7.93e-3,
        "titanium" => 4.43e-3,
        "brass" | "polished_brass" => 8.50e-3,
        "copper" => 8.96e-3,
        "cast_iron" => 7.20e-3,
        "carbon_fiber" => 1.60e-3,
        "acrylic" | "clear_acrylic" => 1.18e-3,
        "nylon" | "abs_black" | "abs_white" | "matte_abs" => 1.14e-3,
        "rubber_grip" => 1.20e-3,
        "clay" | "slate" => 2.40e-3,
        _ => 7.85e-3, // Structural carbon steel default (7.85 g/cm³)
    }
}

fn round_tenths(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn effective_profile_spec(params: &WeldMemberParams) -> String {
    if params.profile_spec.starts_with("CUSTOM(") {
        return cadio_design::outline::custom_profile_spec(
            params.circle_radius,
            params.inner_radius,
            &params.points,
            &params.arcs,
            &params.holes,
        );
    }
    cadio_kernel::weldment::infer_profile_spec(params)
}
