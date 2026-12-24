//! Structural weldment session operations: member extrusion, miter/butt trimming,
//! saddle coping, weld callout persistence, and deterministic cut-list generation.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadio_kernel::weldment::{
    EndTreatment, cope_member_to_body, infer_cope_keep_anchor, infer_member_keep_anchor,
    measure_cut_member, member_local_frame, trim_member_butt, trim_member_butt_to_body,
    trim_member_miter, trim_miter_pair_from_members,
};
use cadio_model::commands::{
    CopeMemberParams, TrimMemberKind, TrimMemberParams, WELD_MEMBER, WeldMemberParams,
};
use cadio_model::{Body, Plane, Point2, Point3, Profile, Segment, Tolerance, Vector3, WeldCallout};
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
                    self.checkpoint();
                    self.document.features[member_idx].body = Some(Arc::new(trimmed));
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
                let m_meta = member_meta.ok_or_else(|| {
                    format!("automatic miter trim requires `{member_id}` to be a structural member")
                })?;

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

                self.checkpoint();
                self.document.features[member_idx].body = Some(Arc::new(trimmed_a));
                if let Some(tb) = trimmed_b {
                    self.document.features[target_idx].body = Some(Arc::new(tb));
                }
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

                self.checkpoint();
                self.document.features[member_idx].body = Some(Arc::new(trimmed));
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
        self.checkpoint();
        self.document.features[member_idx].body = Some(Arc::new(coped));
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

            let (start_canon, end_canon) = canonicalize_end_treatments(
                &params,
                &meas.start_treatment,
                &meas.end_treatment,
                butt_start,
                butt_end,
                u_axis,
                v_axis,
                axis,
            );

            let len_tenths = (meas.cut_length_mm * 10.0).round() as i64;
            let len_rounded = len_tenths as f64 / 10.0;
            let material = self.entity_materials().get(&feature.id).cloned();
            let volume_mm3 = cadio_kernel::mass::volume(body).max(0.0);
            let mass_g = volume_mm3 * material_density_g_per_mm3(material.as_deref());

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
                    *qty += 1;
                    *mass += mass_g;
                })
                .or_insert((1, mass_g));

            stock_totals
                .entry(profile_spec)
                .and_modify(|(total_len, count)| {
                    *total_len += len_rounded;
                    *count += 1;
                })
                .or_insert((len_rounded, 1));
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
        let mut rows: Vec<BomRow> = cut
            .items
            .into_iter()
            .map(|item| {
                let density = material_density_g_per_mm3(item.material.as_deref());
                let approx_vol = if density > 0.0 {
                    Some(round_tenths(item.mass_g / density))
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
        let mut plate_groups: BTreeMap<(String, Option<String>), (usize, f64, f64)> =
            BTreeMap::new();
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
            let spec = effective_profile_spec(&params);
            let material = self.entity_materials().get(&feature.id).cloned();
            let vol = cadio_kernel::mass::volume(body).max(0.0);
            let mass_g = vol * material_density_g_per_mm3(material.as_deref());
            plate_groups
                .entry((spec, material))
                .and_modify(|(qty, total_vol, total_mass)| {
                    *qty += 1;
                    *total_vol += vol;
                    *total_mass += mass_g;
                })
                .or_insert((1, vol, mass_g));
        }

        for ((spec, _material), (qty, total_vol, total_mass)) in plate_groups {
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

/// Check whether the 2D cross-section of `params` is invariant under `(x, y) -> (sx * x, sy * y)`.
fn profile_preserves_transform(params: &WeldMemberParams, sx: f64, sy: f64) -> bool {
    if params.circle_radius.is_some() {
        return true;
    }
    if (sx - 1.0).abs() < 1e-12 && (sy - 1.0).abs() < 1e-12 {
        return true;
    }
    let pts = &params.points;
    if pts.is_empty() {
        return false;
    }
    let match_pt = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-4;
    if !pts
        .iter()
        .all(|&p| pts.iter().any(|&q| match_pt([sx * p[0], sy * p[1]], q)))
    {
        return false;
    }
    for arc in &params.arcs {
        let p0 = pts[arc.after];
        let p1 = pts[(arc.after + 1) % pts.len()];
        let tp = [sx * arc.through[0], sy * arc.through[1]];
        let q0 = [sx * p0[0], sy * p0[1]];
        let q1 = [sx * p1[0], sy * p1[1]];
        let found = params.arcs.iter().any(|other| {
            let op0 = pts[other.after];
            let op1 = pts[(other.after + 1) % pts.len()];
            match_pt(other.through, tp)
                && ((match_pt(op0, q0) && match_pt(op1, q1))
                    || (match_pt(op0, q1) && match_pt(op1, q0)))
        });
        if !found {
            return false;
        }
    }
    for hole in &params.holes {
        let found = params.holes.iter().any(|other| {
            other.len() == hole.len()
                && hole
                    .iter()
                    .all(|&p| other.iter().any(|&q| match_pt([sx * p[0], sy * p[1]], q)))
        });
        if !found {
            return false;
        }
    }
    true
}

/// Canonicalize the pair of end treatments under consistent whole-piece rigid symmetries (`D_2`:
/// identity, 180° roll about spine, and 180° end-for-end flips about `u` and `v`), restricted to
/// transforms that actually preserve the member's cross-section geometry.
#[allow(clippy::too_many_arguments)]
fn canonicalize_end_treatments(
    params: &WeldMemberParams,
    start: &EndTreatment,
    end: &EndTreatment,
    butt_start: bool,
    butt_end: bool,
    u_axis: Vector3,
    v_axis: Vector3,
    spine_axis: Vector3,
) -> (String, String) {
    // Proper rigid 3D rotations (det = +1) preserving the member's local frame axes:
    // (u_sign, v_sign, swap_ends) where spine_sign = if swap_ends { -1 } else { +1 }.
    const SYMMETRIES: [(f64, f64, bool); 4] = [
        (1.0, 1.0, false),
        (-1.0, -1.0, false),
        (-1.0, 1.0, true),
        (1.0, -1.0, true),
    ];

    SYMMETRIES
        .into_iter()
        .filter(|&(su, sv, _)| profile_preserves_transform(params, su, sv))
        .map(|(su, sv, swap)| {
            let ss = if swap { -1.0 } else { 1.0 };
            let (first, first_butt, second, second_butt) = if swap {
                (end, butt_end, start, butt_start)
            } else {
                (start, butt_start, end, butt_end)
            };
            let s_fmt = format_end_treatment_signed(
                first, first_butt, u_axis, v_axis, spine_axis, su, sv, ss,
            );
            let e_fmt = format_end_treatment_signed(
                second,
                second_butt,
                u_axis,
                v_axis,
                spine_axis,
                su,
                sv,
                ss,
            );
            (s_fmt, e_fmt)
        })
        .min()
        .unwrap_or_else(|| ("square".to_owned(), "square".to_owned()))
}

#[allow(clippy::too_many_arguments)]
fn format_end_treatment_signed(
    treatment: &EndTreatment,
    is_butt_hint: bool,
    u_axis: Vector3,
    v_axis: Vector3,
    spine_axis: Vector3,
    su: f64,
    sv: f64,
    ss: f64,
) -> String {
    match treatment {
        EndTreatment::Square => {
            if is_butt_hint {
                "butt".to_owned()
            } else {
                "square".to_owned()
            }
        }
        EndTreatment::Butt => "butt".to_owned(),
        EndTreatment::Miter { angle_deg, normal } => {
            let n = Vector3::new(normal[0], normal[1], normal[2]);
            let nu = round_hundredths_clean(n.dot(u_axis) * su);
            let nv = round_hundredths_clean(n.dot(v_axis) * sv);
            format!(
                "miter({:.1}deg, u={:.2}, v={:.2})",
                round_tenths(*angle_deg),
                nu,
                nv
            )
        }
        EndTreatment::Cope {
            target_radius_mm,
            intersection_angle_deg,
            axis,
        } => {
            let a = Vector3::new(axis[0], axis[1], axis[2]);
            let mut au = round_hundredths_clean(a.dot(u_axis) * su);
            let mut av = round_hundredths_clean(a.dot(v_axis) * sv);
            let mut as_ = round_hundredths_clean(a.dot(spine_axis) * ss);
            // Cylinder axes are undirected (`a` and `-a` describe the same cylinder); canonicalize
            // sign so the first non-zero component is positive.
            let flip = if au.abs() > 1e-9 {
                au < 0.0
            } else if av.abs() > 1e-9 {
                av < 0.0
            } else {
                as_ < 0.0
            };
            if flip {
                au = round_hundredths_clean(-au);
                av = round_hundredths_clean(-av);
                as_ = round_hundredths_clean(-as_);
            }
            format!(
                "cope(R{:.1}mm, {:.1}deg, [{:.2},{:.2},{:.2}])",
                round_tenths(*target_radius_mm),
                round_tenths(*intersection_angle_deg),
                au,
                av,
                as_
            )
        }
    }
}

fn round_hundredths_clean(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn material_density_g_per_mm3(material: Option<&str>) -> f64 {
    match material.unwrap_or("steel") {
        "aluminum" | "anodized_black" | "anodized_red" | "anodized_blue" => 2.70e-3,
        "stainless" | "stainless_steel" => 7.93e-3,
        "titanium" => 4.43e-3,
        "brass" => 8.50e-3,
        "copper" => 8.96e-3,
        "cast_iron" => 7.20e-3,
        "carbon_fiber" => 1.60e-3,
        "acrylic" => 1.18e-3,
        "nylon" | "abs_black" | "abs_white" => 1.14e-3,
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
