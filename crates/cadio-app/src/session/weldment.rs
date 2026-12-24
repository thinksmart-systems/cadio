//! Structural weldment session operations: member extrusion, miter/butt trimming,
//! saddle coping, weld callout persistence, and deterministic cut-list generation.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadio_kernel::weldment::{
    canonicalize_cut_treatments, cope_member_to_body, infer_cope_keep_anchor,
    infer_member_keep_anchor, measure_cut_member, member_local_frame,
    required_miter_stock_extensions, trim_member_butt, trim_member_butt_to_body, trim_member_miter,
    trim_miter_pair_from_members,
};
use cadio_model::commands::{
    CopeMemberParams, TRIM_MEMBER, TrimMemberKind, TrimMemberParams, WELD_MEMBER, WeldMemberParams,
};
use cadio_model::{
    Body, Document, Plane, Point2, Point3, Profile, Segment, Tolerance, Vector3, WeldCallout,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{BomRow, Feature, Recipe, Session};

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
    params.validate()?;
    let start = Point3::new(params.start[0], params.start[1], params.start[2]);
    let end = Point3::new(params.end[0], params.end[1], params.end[2]);
    let spine = Vector3::from(end) - Vector3::from(start);
    let axis = spine
        .normalized()
        .ok_or_else(|| "weld member spine has zero length".to_owned())?;

    let eff_start = Vector3::from(start) - axis * params.extend_start_mm;
    let eff_end = Vector3::from(end) + axis * params.extend_end_mm;
    let total_len = (eff_end - eff_start).length();
    if !total_len.is_finite() || total_len <= 1e-6 {
        return Err("weld member effective length must be positive".to_owned());
    }
    let mid_v = (eff_start + eff_end) * 0.5;
    let mid = Point3::new(mid_v.x, mid_v.y, mid_v.z);
    let half = 0.5 * total_len;

    let (u_axis, _v_axis) = member_local_frame(axis, params.x_axis, params.roll_deg);
    let plane = Plane::new(mid, axis, u_axis);
    let model_profile = build_model_profile(params)?;

    cadio_kernel::extrude_on(
        &model_profile,
        plane,
        cadio_kernel::Limit::offset(half),
        cadio_kernel::Limit::offset(half),
        Tolerance::default(),
    )
    .map_err(|err| err.to_string())
}

fn build_model_profile(params: &WeldMemberParams) -> Result<Profile, String> {
    if let (Some(ro), Some(ri)) = (params.circle_radius, params.inner_radius) {
        let inner_pts = [
            Point2::new(ri, 0.0),
            Point2::new(0.0, -ri),
            Point2::new(-ri, 0.0),
            Point2::new(0.0, ri),
        ];
        let d = ri * std::f64::consts::FRAC_1_SQRT_2;
        let inner_mids = [
            Point2::new(d, -d),
            Point2::new(-d, -d),
            Point2::new(-d, d),
            Point2::new(d, d),
        ];
        let mut hole = Vec::with_capacity(4);
        for i in 0..4 {
            let seg = Segment::arc_through(inner_pts[i], inner_mids[i], inner_pts[(i + 1) % 4])
                .map_err(|e| e.words().to_owned())?;
            hole.push(seg);
        }
        return Ok(Profile::circle(ro).with_holes(vec![hole]));
    }
    if let Some(r) = params.circle_radius {
        return Ok(Profile::circle(r));
    }

    let pts = &params.points;
    let mut segments = Vec::with_capacity(pts.len());
    for i in 0..pts.len() {
        let from = Point2::new(pts[i][0], pts[i][1]);
        let to = Point2::new(pts[(i + 1) % pts.len()][0], pts[(i + 1) % pts.len()][1]);
        let seg = match params.arcs.iter().find(|a| a.after == i) {
            Some(arc) => {
                Segment::arc_through(from, Point2::new(arc.through[0], arc.through[1]), to)
                    .map_err(|e| e.words().to_owned())?
            }
            None => Segment::Line { from, to },
        };
        segments.push(seg);
    }
    let mut prof = Profile::from_segments(segments);
    if !params.holes.is_empty() {
        let hole_loops: Vec<Vec<Segment>> = params
            .holes
            .iter()
            .map(|hole| {
                (0..hole.len())
                    .map(|i| {
                        let from = Point2::new(hole[i][0], hole[i][1]);
                        let to = Point2::new(
                            hole[(i + 1) % hole.len()][0],
                            hole[(i + 1) % hole.len()][1],
                        );
                        Segment::Line { from, to }
                    })
                    .collect()
            })
            .collect();
        prof = prof.with_holes(hole_loops);
    }
    Ok(prof)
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
        let member_body = self.document.features[member_idx]
            .body
            .clone()
            .ok_or_else(|| format!("feature `{member_id}` has no solid body"))?;
        let member_meta = extract_member_params(&self.document.features[member_idx]);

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
                    let trimmed = trim_member_miter(&member_body, origin, normal, anchor, tol)
                        .map_err(|err| err.to_string())?;
                    let trimmed_arc = Arc::new(trimmed);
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
                let target_body = self.document.features[target_idx]
                    .body
                    .clone()
                    .ok_or_else(|| format!("target feature `{target_id}` has no solid body"))?;
                let target_meta = extract_member_params(&self.document.features[target_idx])
                    .ok_or_else(|| {
                        format!(
                            "automatic miter trim requires `{target_id}` to be a structural member"
                        )
                    })?;
                let mut m_meta = member_meta.ok_or_else(|| {
                    format!("automatic miter trim requires `{member_id}` to be a structural member")
                })?;
                let mut target_meta = target_meta;
                let mut member_body = member_body;
                let mut target_body = target_body;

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
                let (trimmed_a, trimmed_b) = trim_miter_pair_from_members(
                    &member_body,
                    &m_meta,
                    &target_body,
                    &target_meta,
                    explicit_anchor,
                    trim_both,
                    tol,
                )
                .map_err(|e| e.to_string())?;

                let trimmed_a_arc = Arc::new(trimmed_a);
                let trimmed_b_arc = trimmed_b.map(Arc::new);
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
                let (trimmed, is_start_end) = if let (Some(orig), Some(norm)) =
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
                    let target_body = self.document.features[target_idx]
                        .body
                        .clone()
                        .ok_or_else(|| format!("target feature `{target_id}` has no solid body"))?;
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

                let trimmed_arc = Arc::new(trimmed);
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
        let target_idx = self.find_active_feature_index(target_id)?;

        let member_body = self.document.features[member_idx]
            .body
            .clone()
            .ok_or_else(|| format!("feature `{member_id}` has no solid body"))?;
        let target_body = self.document.features[target_idx]
            .body
            .clone()
            .ok_or_else(|| format!("target feature `{target_id}` has no solid body"))?;

        let keep_anchor = match params.keep_anchor {
            Some(a) => Point3::new(a[0], a[1], a[2]),
            None => {
                let m_meta = extract_member_params(&self.document.features[member_idx])
                    .ok_or_else(|| {
                        format!(
                            "automatic cope requires `{member_id}` to be a structural member or specify `keep_anchor`"
                        )
                    })?;
                infer_cope_keep_anchor(&m_meta, &target_body).map_err(|e| e.to_string())?
            }
        };

        let coped = cope_member_to_body(&member_body, &target_body, keep_anchor, tol)
            .map_err(|err| err.to_string())?;
        let coped_arc = Arc::new(coped);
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
                BomRow {
                    definition: format!(
                        "{} L={:.1}mm ({} / {})",
                        item.profile, item.length_mm, item.start_treatment, item.end_treatment
                    ),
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
        type PlateGroupKey = (String, String, Option<String>);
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
            let material = self.entity_materials().get(&feature.id).cloned();
            let vol = cadio_kernel::mass::volume(body).max(0.0) * mult as f64;
            let mass_g = (vol * vol_scale) * material_density_g_per_mm3(material.as_deref());
            plate_groups
                .entry((spec, shape_sig, material))
                .and_modify(|(qty, total_vol, total_mass)| {
                    *qty += mult;
                    *total_vol += vol;
                    *total_mass += mass_g;
                })
                .or_insert((mult, vol, mass_g));
        }

        for ((spec, _shape_sig, _material), (qty, total_vol, total_mass)) in plate_groups {
            rows.push(BomRow {
                definition: spec.clone(),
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
    let spec = params.profile_spec.as_str();
    if spec.starts_with("BAR D")
        && let Some(r) = params.circle_radius
        && params.inner_radius.is_none()
    {
        return format!("BAR D{}", fmt_profile_dim(2.0 * r));
    }
    if spec.starts_with("CHS ")
        && let (Some(ro), Some(ri)) = (params.circle_radius, params.inner_radius)
    {
        return format!(
            "CHS {}x{}",
            fmt_profile_dim(2.0 * ro),
            fmt_profile_dim(ro - ri)
        );
    }
    if (spec.starts_with("SHS ") || spec.starts_with("RHS "))
        && let Some(hole) = params.holes.first()
        && !hole.is_empty()
    {
        let prefix = if spec.starts_with("SHS ") {
            "SHS"
        } else {
            "RHS"
        };
        let pts = &params.points;
        let (w, h, r) = if pts.len() == 4 {
            (2.0 * pts[1][0], 2.0 * pts[2][1], 0.0)
        } else if pts.len() == 8 {
            let hx = pts[2][0];
            let hy = pts[4][1];
            let cx = pts[1][0];
            (2.0 * hx, 2.0 * hy, (hx - cx).max(0.0))
        } else {
            return params.profile_spec.clone();
        };
        let ihx = hole.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let t = 0.5 * w - ihx;
        if w > 0.0 && h > 0.0 && t > 0.0 {
            return if r > 1e-9 {
                format!(
                    "{prefix} {}x{}x{} R{}",
                    fmt_profile_dim(w),
                    fmt_profile_dim(h),
                    fmt_profile_dim(t),
                    fmt_profile_dim(r)
                )
            } else {
                format!(
                    "{prefix} {}x{}x{}",
                    fmt_profile_dim(w),
                    fmt_profile_dim(h),
                    fmt_profile_dim(t)
                )
            };
        }
    }
    if spec.starts_with("L ") && params.points.len() == 6 {
        let pts = &params.points;
        let a = pts[1][0] - pts[0][0];
        let b = pts[4][1] - pts[0][1];
        let t = pts[2][1] - pts[1][1];
        if a > 0.0 && b > 0.0 && t > 0.0 {
            return format!(
                "L {}x{}x{}",
                fmt_profile_dim(a),
                fmt_profile_dim(b),
                fmt_profile_dim(t)
            );
        }
    }
    if spec.starts_with("C ") && params.points.len() == 8 {
        let pts = &params.points;
        let h = pts[6][1] - pts[0][1];
        let w = pts[1][0] - pts[0][0];
        let tw = pts[3][0] - pts[0][0];
        let tf = pts[2][1] - pts[1][1];
        if h > 0.0 && w > 0.0 && tw > 0.0 && tf > 0.0 {
            return format!(
                "C {}x{}x{}x{}",
                fmt_profile_dim(h),
                fmt_profile_dim(w),
                fmt_profile_dim(tw),
                fmt_profile_dim(tf)
            );
        }
    }
    if spec.starts_with("I ") && params.points.len() == 12 {
        let pts = &params.points;
        let h = pts[6][1] - pts[0][1];
        let w = pts[1][0] - pts[0][0];
        let tw = pts[3][0] - pts[9][0];
        let tf = pts[2][1] - pts[1][1];
        if h > 0.0 && w > 0.0 && tw > 0.0 && tf > 0.0 {
            return format!(
                "I {}x{}x{}x{}",
                fmt_profile_dim(h),
                fmt_profile_dim(w),
                fmt_profile_dim(tw),
                fmt_profile_dim(tf)
            );
        }
    }
    if spec.starts_with("CUSTOM(") {
        return cadio_design::outline::custom_profile_spec(
            params.circle_radius,
            params.inner_radius,
            &params.points,
            &params.arcs,
            &params.holes,
        );
    }
    params.profile_spec.clone()
}

fn fmt_profile_dim(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-9 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
