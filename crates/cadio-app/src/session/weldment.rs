//! Structural weldment session operations: member extrusion, miter/butt trimming,
//! saddle coping, weld callout persistence, and deterministic cut-list generation.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadio_kernel::weldment::{
    EndTreatment, cope_member_to_body, measure_cut_member, miter_bisecting_plane, trim_member_butt,
    trim_member_miter,
};
use cadio_model::commands::{
    CopeMemberParams, TrimMemberKind, TrimMemberParams, WELD_MEMBER, WeldMemberParams,
};
use cadio_model::{
    Body, Plane, Point2, Point3, Profile, Segment, Sense, SurfaceDef, Tolerance, Vector3,
    WeldCallout,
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

/// Deterministic orthonormal cross-section frame `(u, v)` perpendicular to unit `axis`.
pub(super) fn member_local_frame(
    axis: Vector3,
    explicit_x: Option<[f64; 3]>,
    roll_deg: f64,
) -> (Vector3, Vector3) {
    let base_u = if let Some(x) = explicit_x {
        let xv = Vector3::new(x[0], x[1], x[2]);
        let proj = xv - axis * xv.dot(axis);
        proj.normalized()
    } else {
        None
    };

    let u0 = base_u.unwrap_or_else(|| {
        if axis.z.abs() < 0.99 {
            let up = Vector3::new(0.0, 0.0, 1.0);
            let v_up = (up - axis * up.dot(axis))
                .normalized()
                .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            v_up.cross(axis)
                .normalized()
                .unwrap_or(Vector3::new(1.0, 0.0, 0.0))
        } else {
            let x = Vector3::new(1.0, 0.0, 0.0);
            let proj = x - axis * x.dot(axis);
            proj.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0))
        }
    });
    let v0 = axis
        .cross(u0)
        .normalized()
        .unwrap_or(Vector3::new(0.0, 1.0, 0.0));

    if roll_deg.abs() <= 1e-12 {
        return (u0, v0);
    }
    let (s, c) = roll_deg.to_radians().sin_cos();
    let u = (u0 * c + v0 * s).normalized().unwrap_or(u0);
    let v = axis.cross(u).normalized().unwrap_or(v0);
    (u, v)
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
                    let anchor = params
                        .keep_anchor
                        .map(|a| Point3::new(a[0], a[1], a[2]))
                        .or_else(|| {
                            default_anchor_from_plane(
                                &member_body,
                                origin,
                                normal,
                                member_meta.as_ref(),
                            )
                        })
                        .ok_or_else(|| "unable to infer `keep_anchor` for miter trim".to_owned())?;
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

                let (vertex, dir_a, dir_b, anchor_a, anchor_b) =
                    infer_miter_geometry(&m_meta, &target_meta)?;
                let keep_a = params
                    .keep_anchor
                    .map(|a| Point3::new(a[0], a[1], a[2]))
                    .unwrap_or(anchor_a);
                let (origin, normal) =
                    miter_bisecting_plane(vertex, dir_a, dir_b).map_err(|e| e.to_string())?;
                let trimmed_a = trim_member_miter(&member_body, origin, normal, keep_a, tol)
                    .map_err(|e| e.to_string())?;
                let trim_both = params.trim_both.unwrap_or(true);
                let trimmed_b = if trim_both {
                    Some(
                        trim_member_miter(&target_body, origin, normal, anchor_b, tol)
                            .map_err(|e| e.to_string())?,
                    )
                } else {
                    None
                };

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
                let (origin, normal, keep_anchor, is_start_end) = if let (Some(orig), Some(norm)) =
                    (params.plane_origin, params.plane_normal)
                {
                    let o = Point3::new(orig[0], orig[1], orig[2]);
                    let n = Vector3::new(norm[0], norm[1], norm[2]);
                    let a = params
                        .keep_anchor
                        .map(|p| Point3::new(p[0], p[1], p[2]))
                        .or_else(|| {
                            default_anchor_from_plane(&member_body, o, n, member_meta.as_ref())
                        })
                        .ok_or_else(|| "unable to infer `keep_anchor` for butt trim".to_owned())?;
                    let is_start = member_meta
                        .as_ref()
                        .is_some_and(|m| is_closer_to_start(m, o));
                    (o, n, a, is_start)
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
                    infer_butt_plane(
                        &m_meta,
                        &target_body,
                        params.keep_anchor.map(|p| Point3::new(p[0], p[1], p[2])),
                    )?
                };

                let trimmed = trim_member_butt(&member_body, origin, normal, keep_anchor, tol)
                    .map_err(|err| err.to_string())?;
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
                infer_far_anchor(&m_meta, &target_body)?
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

        for feature in self
            .computed_features()
            .iter()
            .filter(|f| !f.suppressed && !f.hidden)
        {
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

            let raw_start =
                format_end_treatment(&meas.start_treatment, butt_start, u_axis, v_axis, axis);
            let raw_end = format_end_treatment(&meas.end_treatment, butt_end, u_axis, v_axis, axis);
            let (start_canon, end_canon) = if raw_start <= raw_end {
                (raw_start, raw_end)
            } else {
                (raw_end, raw_start)
            };

            let len_tenths = (meas.cut_length_mm * 10.0).round() as i64;
            let len_rounded = len_tenths as f64 / 10.0;
            let material = self.entity_materials().get(&feature.id).cloned();
            let volume_mm3 = cadio_kernel::mass::volume(body).max(0.0);
            let mass_g = volume_mm3 * material_density_g_per_mm3(material.as_deref());

            let key = (
                params.profile_spec.clone(),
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
                .entry(params.profile_spec)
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
        cut.items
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
            .collect()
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

fn infer_miter_geometry(
    a: &WeldMemberParams,
    b: &WeldMemberParams,
) -> Result<(Point3, Vector3, Vector3, Point3, Point3), String> {
    let a0 = Point3::new(a.start[0], a.start[1], a.start[2]);
    let a1 = Point3::new(a.end[0], a.end[1], a.end[2]);
    let b0 = Point3::new(b.start[0], b.start[1], b.start[2]);
    let b1 = Point3::new(b.end[0], b.end[1], b.end[2]);

    let pairs = [
        (a0, a1, b0, b1, a0.distance(b0)),
        (a0, a1, b1, b0, a0.distance(b1)),
        (a1, a0, b0, b1, a1.distance(b0)),
        (a1, a0, b1, b0, a1.distance(b1)),
    ];
    let Some(&(a_near, a_far, b_near, b_far, _)) = pairs.iter().min_by(|x, y| x.4.total_cmp(&y.4))
    else {
        return Err("unable to determine miter corner between members".to_owned());
    };

    let vertex = Point3::new(
        0.5 * (a_near.x + b_near.x),
        0.5 * (a_near.y + b_near.y),
        0.5 * (a_near.z + b_near.z),
    );
    let dir_a = (Vector3::from(a_far) - Vector3::from(vertex))
        .normalized()
        .ok_or_else(|| "degenerate member A direction for miter".to_owned())?;
    let dir_b = (Vector3::from(b_far) - Vector3::from(vertex))
        .normalized()
        .ok_or_else(|| "degenerate member B direction for miter".to_owned())?;
    let anchor_a = member_solid_anchor(
        a,
        Point3::new(
            0.5 * (vertex.x + a_far.x),
            0.5 * (vertex.y + a_far.y),
            0.5 * (vertex.z + a_far.z),
        ),
    );
    let anchor_b = member_solid_anchor(
        b,
        Point3::new(
            0.5 * (vertex.x + b_far.x),
            0.5 * (vertex.y + b_far.y),
            0.5 * (vertex.z + b_far.z),
        ),
    );
    Ok((vertex, dir_a, dir_b, anchor_a, anchor_b))
}

fn infer_butt_plane(
    member: &WeldMemberParams,
    target: &Body,
    explicit_anchor: Option<Point3>,
) -> Result<(Point3, Vector3, Point3, bool), String> {
    let m0 = Point3::new(member.start[0], member.start[1], member.start[2]);
    let m1 = Point3::new(member.end[0], member.end[1], member.end[2]);
    let target_center = body_vertex_center(target)?;

    let (near, far, is_start_end) = if m0.distance(target_center) <= m1.distance(target_center) {
        (m0, m1, true)
    } else {
        (m1, m0, false)
    };
    let dir_away = (Vector3::from(far) - Vector3::from(near))
        .normalized()
        .ok_or_else(|| "degenerate member spine for butt trim".to_owned())?;
    let len = near.distance(far);
    let keep_anchor = explicit_anchor.unwrap_or_else(|| {
        let p = Vector3::from(near) + dir_away * (len * 0.75);
        member_solid_anchor(member, Point3::new(p.x, p.y, p.z))
    });

    // Cast ray from `keep_anchor` toward `near` (along `-dir_away`) against planar faces of `target`
    // facing toward `keep_anchor` (`outward_n.dot(dir_away) > 0.1`).
    let ray_origin = Vector3::from(keep_anchor);
    let ray_dir = dir_away * -1.0;
    let vertex_map: BTreeMap<cadio_model::EntityId, Point3> =
        target.vertices.iter().map(|v| (v.id, v.point)).collect();
    let edge_map: BTreeMap<cadio_model::EntityId, [cadio_model::EntityId; 2]> =
        target.edges.iter().map(|e| (e.id, e.vertices)).collect();

    let mut best_hit: Option<(f64, Point3, Vector3)> = None;
    for shell in &target.shells {
        for face in &shell.faces {
            let Some(SurfaceDef::Plane { origin, normal }) = target.surface(face.surface) else {
                continue;
            };
            let Some(unit_n) = normal.normalized() else {
                continue;
            };
            let outward_n = match face.sense {
                Sense::Forward => unit_n,
                Sense::Reversed => unit_n * -1.0,
            };
            let denom = outward_n.dot(ray_dir);
            if denom >= -0.1 {
                // Face does not face toward `keep_anchor`.
                continue;
            }
            let t = (Vector3::from(*origin) - ray_origin).dot(outward_n) / denom;
            if !t.is_finite() || t <= 1e-6 || t >= len * 1.5 {
                continue;
            }
            let hit = ray_origin + ray_dir * t;
            // Check hit point lies within face AABB (padded slightly for grazing contact).
            if !point_in_face_aabb(hit, face, &edge_map, &vertex_map, 2.0) {
                continue;
            }
            if best_hit.as_ref().is_none_or(|(best_t, _, _)| t < *best_t) {
                best_hit = Some((t, *origin, outward_n));
            }
        }
    }

    let (_, plane_origin, plane_normal) = best_hit.ok_or_else(|| {
        "no planar outer face on target intersects member spine for butt trim".to_owned()
    })?;
    Ok((plane_origin, plane_normal, keep_anchor, is_start_end))
}

fn infer_far_anchor(member: &WeldMemberParams, target: &Body) -> Result<Point3, String> {
    let m0 = Point3::new(member.start[0], member.start[1], member.start[2]);
    let m1 = Point3::new(member.end[0], member.end[1], member.end[2]);
    let target_center = body_vertex_center(target)?;
    let (near, far) = if m0.distance(target_center) <= m1.distance(target_center) {
        (m0, m1)
    } else {
        (m1, m0)
    };
    let dir = (Vector3::from(far) - Vector3::from(near))
        .normalized()
        .ok_or_else(|| "degenerate member spine for cope".to_owned())?;
    let len = near.distance(far);
    let p = Vector3::from(near) + dir * (len * 0.85);
    Ok(member_solid_anchor(member, Point3::new(p.x, p.y, p.z)))
}

/// Shift a centerline point into the solid cross-section material of a structural member
/// (critical for hollow tubes where the centerline itself lies in the interior void bore).
fn member_solid_anchor(member: &WeldMemberParams, centerline_pt: Point3) -> Point3 {
    let spine = Vector3::new(
        member.end[0] - member.start[0],
        member.end[1] - member.start[1],
        member.end[2] - member.start[2],
    );
    let Some(axis) = spine.normalized() else {
        return centerline_pt;
    };
    let (u, v) = member_local_frame(axis, member.x_axis, member.roll_deg);
    let (ox, oy) = profile_interior_offset_2d(member);
    let p = Vector3::from(centerline_pt) + u * ox + v * oy;
    Point3::new(p.x, p.y, p.z)
}

fn profile_interior_offset_2d(member: &WeldMemberParams) -> (f64, f64) {
    if let (Some(ro), Some(ri)) = (member.circle_radius, member.inner_radius) {
        return (0.5 * (ro + ri), 0.0);
    }
    if member.circle_radius.is_some() {
        return (0.0, 0.0);
    }
    if let Some(hole) = member.holes.first()
        && !member.points.is_empty()
        && !hole.is_empty()
    {
        let outer_max_x = member
            .points
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        let inner_max_x = hole.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        if outer_max_x.is_finite() && inner_max_x.is_finite() && outer_max_x > inner_max_x {
            return (0.5 * (outer_max_x + inner_max_x), 0.0);
        }
    }
    if member.points.len() >= 3 {
        if point_in_polygon_2d(0.0, 0.0, &member.points) {
            return (0.0, 0.0);
        }
        // Fallback for non-origin-containing open sections (e.g. angle iron / C-channel):
        // sample slightly inward from the first edge midpoint along the CCW left normal.
        let p0 = member.points[0];
        let p1 = member.points[1];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len = dx.hypot(dy);
        if len > 1e-9 {
            let mx = 0.5 * (p0[0] + p1[0]);
            let my = 0.5 * (p0[1] + p1[1]);
            let nx = -dy / len;
            let ny = dx / len;
            for step in [0.5, 0.25, 0.1, 1.0] {
                let cx = mx + nx * step;
                let cy = my + ny * step;
                if point_in_polygon_2d(cx, cy, &member.points) {
                    return (cx, cy);
                }
            }
        }
    }
    (0.0, 0.0)
}

fn point_in_polygon_2d(x: f64, y: f64, poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let xi = poly[i][0];
        let yi = poly[i][1];
        let xj = poly[j][0];
        let yj = poly[j][1];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn default_anchor_from_plane(
    body: &Body,
    origin: Point3,
    normal: Vector3,
    meta: Option<&WeldMemberParams>,
) -> Option<Point3> {
    let unit_n = normal.normalized()?;
    if let Some(m) = meta {
        let s = Point3::new(m.start[0], m.start[1], m.start[2]);
        let e = Point3::new(m.end[0], m.end[1], m.end[2]);
        let ds = (Vector3::from(s) - Vector3::from(origin)).dot(unit_n);
        let de = (Vector3::from(e) - Vector3::from(origin)).dot(unit_n);
        if ds > de && ds > 1e-6 {
            return Some(s);
        }
        if de > 1e-6 {
            return Some(e);
        }
    }
    body.vertices
        .iter()
        .max_by(|a, b| {
            let da = (Vector3::from(a.point) - Vector3::from(origin)).dot(unit_n);
            let db = (Vector3::from(b.point) - Vector3::from(origin)).dot(unit_n);
            da.total_cmp(&db)
        })
        .map(|v| v.point)
}

fn is_closer_to_start(meta: &WeldMemberParams, pt: Point3) -> bool {
    let s = Point3::new(meta.start[0], meta.start[1], meta.start[2]);
    let e = Point3::new(meta.end[0], meta.end[1], meta.end[2]);
    s.distance(pt) <= e.distance(pt)
}

fn body_vertex_center(body: &Body) -> Result<Point3, String> {
    if body.vertices.is_empty() {
        return Err("target body has no vertices".to_owned());
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &body.vertices {
        min[0] = min[0].min(v.point.x);
        min[1] = min[1].min(v.point.y);
        min[2] = min[2].min(v.point.z);
        max[0] = max[0].max(v.point.x);
        max[1] = max[1].max(v.point.y);
        max[2] = max[2].max(v.point.z);
    }
    Ok(Point3::new(
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ))
}

fn point_in_face_aabb(
    pt: Vector3,
    face: &cadio_model::Face,
    edge_map: &BTreeMap<cadio_model::EntityId, [cadio_model::EntityId; 2]>,
    vertex_map: &BTreeMap<cadio_model::EntityId, Point3>,
    pad: f64,
) -> bool {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut any = false;
    for lp in &face.loops {
        for ce in &lp.coedges {
            if let Some(&[v0, v1]) = edge_map.get(&ce.edge) {
                for vid in [v0, v1] {
                    if let Some(&p) = vertex_map.get(&vid) {
                        any = true;
                        min[0] = min[0].min(p.x);
                        min[1] = min[1].min(p.y);
                        min[2] = min[2].min(p.z);
                        max[0] = max[0].max(p.x);
                        max[1] = max[1].max(p.y);
                        max[2] = max[2].max(p.z);
                    }
                }
            }
        }
    }
    if !any {
        return false;
    }
    pt.x >= min[0] - pad
        && pt.x <= max[0] + pad
        && pt.y >= min[1] - pad
        && pt.y <= max[1] + pad
        && pt.z >= min[2] - pad
        && pt.z <= max[2] + pad
}

fn format_end_treatment(
    treatment: &EndTreatment,
    is_butt_hint: bool,
    u_axis: Vector3,
    v_axis: Vector3,
    spine_axis: Vector3,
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
            let nu = n.dot(u_axis).abs();
            let nv = n.dot(v_axis).abs();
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
            let au = a.dot(u_axis).abs();
            let av = a.dot(v_axis).abs();
            let as_ = a.dot(spine_axis).abs();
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
