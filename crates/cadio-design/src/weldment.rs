//! Declarative [`Weldment::build`] structural weldment DSL.
//!
//! Lowers structural members, miter/butt trims, saddle copes, gussets, end caps, base plates,
//! and AWS A2.4 / ISO 2553 weld callouts into portable `.cadio` document program records.

use std::collections::BTreeMap;

use cadio_model::commands::{
    COPE_MEMBER, CopeMemberParams, TRIM_MEMBER, TrimMemberKind, TrimMemberParams, WELD_CALLOUT,
    WELD_MEMBER, WeldMemberParams,
};
use cadio_model::{Document, DocumentId, Record, SourceLocation, Unit, WeldCallout};

use crate::material::Material;
use crate::outline::{Closed, Profile};
use crate::sketch::IntoMm;
use crate::unit::IntoDeg;

/// Joint trim category for [`WeldmentBuilder::trim`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JointKind {
    /// Bisecting planar miter cut between two coplanar members meeting at a shared corner.
    Miter,
    /// Planar butt cut trimming a secondary member flush against a primary member's planar face.
    Butt,
    /// Exact B-Rep saddle cope trimming a secondary member against a curved primary member.
    Cope,
}

/// Typed handle to a structural member, gusset, end cap, or base plate placed inside
/// [`Weldment::build`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRef {
    id: String,
}

impl MemberRef {
    /// Local feature identifier inside the weldment (unqualified).
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl AsRef<str> for MemberRef {
    fn as_ref(&self) -> &str {
        &self.id
    }
}

#[derive(Clone, Debug)]
struct MemberEntry {
    id: String,
    params: WeldMemberParams,
    bounding_radius: f64,
    at: Option<SourceLocation>,
}

#[derive(Clone, Debug)]
struct TrimEntry {
    member: String,
    target: String,
    kind: JointKind,
    at: Option<SourceLocation>,
}

#[derive(Clone, Debug)]
struct CalloutEntry {
    callout: WeldCallout,
    at: Option<SourceLocation>,
}

/// A structural weldment authored via [`Weldment::build`].
#[derive(Clone, Debug)]
pub struct Weldment {
    name: String,
    members: Vec<MemberEntry>,
    trims: Vec<TrimEntry>,
    callouts: Vec<CalloutEntry>,
    entity_materials: BTreeMap<String, String>,
}

impl Weldment {
    /// Build a structural weldment declaratively using a [`WeldmentBuilder`] closure.
    pub fn build(name: impl Into<String>, f: impl FnOnce(&mut WeldmentBuilder)) -> Self {
        let mut builder = WeldmentBuilder::new(name);
        f(&mut builder);
        builder.finish()
    }

    /// Weldment name (used to qualify member feature IDs as `<name>/<member_id>`).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Semantic weld callouts attached to this weldment.
    pub fn weld_callouts(&self) -> Vec<WeldCallout> {
        self.callouts.iter().map(|c| c.callout.clone()).collect()
    }

    /// Per-entity display/engineering material assignments (`qualified_id -> material_name`).
    pub fn entity_materials(&self) -> &BTreeMap<String, String> {
        &self.entity_materials
    }

    /// Lower this weldment to portable `.cadio` program [`Record`]s.
    ///
    /// Automatically computes raw stock extensions for mitered member ends so 45° / arbitrary
    /// miter planes slice cleanly through the full outer cross section.
    pub fn lower(&self) -> Vec<Record> {
        let mut members = self.members.clone();
        apply_miter_stock_extensions(&mut members, &self.trims);

        let mut records =
            Vec::with_capacity(members.len() + self.trims.len() + self.callouts.len());

        for (idx, entry) in members.iter().enumerate() {
            let qualified = format!("{}/{}", self.name, entry.id);
            let params = serde_json::to_value(&entry.params).unwrap_or(serde_json::Value::Null);
            let at = entry
                .at
                .clone()
                .unwrap_or_else(|| SourceLocation::new("weldment.rs", (idx + 1) as u32));
            records.push(Record::new(qualified, WELD_MEMBER, params).at(at));
        }

        for (idx, trim) in self.trims.iter().enumerate() {
            let member_q = qualify(&self.name, &trim.member);
            let target_q = qualify(&self.name, &trim.target);
            let record_id = format!("{}/trim#{idx}", self.name);
            let mut record = match trim.kind {
                JointKind::Miter => Record::new(
                    record_id,
                    TRIM_MEMBER,
                    serde_json::to_value(&TrimMemberParams {
                        member: member_q,
                        target: Some(target_q),
                        kind: TrimMemberKind::Miter,
                        trim_both: Some(true),
                        plane_origin: None,
                        plane_normal: None,
                        keep_anchor: None,
                    })
                    .unwrap_or(serde_json::Value::Null),
                ),
                JointKind::Butt => Record::new(
                    record_id,
                    TRIM_MEMBER,
                    serde_json::to_value(&TrimMemberParams {
                        member: member_q,
                        target: Some(target_q),
                        kind: TrimMemberKind::Butt,
                        trim_both: Some(false),
                        plane_origin: None,
                        plane_normal: None,
                        keep_anchor: None,
                    })
                    .unwrap_or(serde_json::Value::Null),
                ),
                JointKind::Cope => Record::new(
                    record_id,
                    COPE_MEMBER,
                    serde_json::to_value(&CopeMemberParams {
                        member: member_q,
                        target: target_q,
                        keep_anchor: None,
                    })
                    .unwrap_or(serde_json::Value::Null),
                ),
            };
            if let Some(at) = &trim.at {
                record = record.at(at.clone());
            }
            records.push(record);
        }

        for (idx, entry) in self.callouts.iter().enumerate() {
            let mut callout = entry.callout.clone();
            callout.target_bodies = callout
                .target_bodies
                .iter()
                .map(|id| qualify(&self.name, id))
                .collect();
            let mut record = Record::new(
                format!("{}/weld#{idx}", self.name),
                WELD_CALLOUT,
                serde_json::to_value(&callout).unwrap_or(serde_json::Value::Null),
            );
            if let Some(at) = &entry.at {
                record = record.at(at.clone());
            }
            records.push(record);
        }

        records
    }

    /// Emit a standalone canonical [`Document`] for this weldment.
    pub fn to_document(&self) -> Document {
        let doc_id = DocumentId::new(&self.name)
            .or_else(|_| DocumentId::new("weldment"))
            .unwrap_or_else(|e| panic!("fallback weldment document id invalid: {e}"));
        let mut doc = Document::new(doc_id, self.name.clone(), Unit::Millimetre);
        for (entity, material) in &self.entity_materials {
            doc.entity_materials
                .insert(entity.clone(), material.clone());
        }
        for record in self.lower() {
            doc.push(record);
        }
        doc
    }
}

/// Imperative closure builder passed into [`Weldment::build`].
pub struct WeldmentBuilder {
    name: String,
    default_material: Option<String>,
    members: Vec<MemberEntry>,
    trims: Vec<TrimEntry>,
    callouts: Vec<CalloutEntry>,
    entity_materials: BTreeMap<String, String>,
}

impl WeldmentBuilder {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            default_material: None,
            members: Vec::new(),
            trims: Vec::new(),
            callouts: Vec::new(),
            entity_materials: BTreeMap::new(),
        }
    }

    pub(crate) fn finish(self) -> Weldment {
        Weldment {
            name: self.name,
            members: self.members,
            trims: self.trims,
            callouts: self.callouts,
            entity_materials: self.entity_materials,
        }
    }

    /// Set the default material applied to subsequent members, gussets, end caps, and base plates.
    pub fn material(&mut self, mat: Material) -> &mut Self {
        self.set_default_material_name(mat.as_str().to_owned());
        self
    }

    pub(crate) fn set_default_material_name(&mut self, mat: String) {
        self.default_material = Some(mat);
    }

    /// Assign a material to a specific member or plate.
    pub fn set_material(&mut self, member: impl AsRef<str>, mat: Material) -> &mut Self {
        self.set_entity_material_name(member.as_ref(), mat.as_str().to_owned());
        self
    }

    pub(crate) fn set_entity_material_name(&mut self, member: &str, mat: String) {
        let qualified = qualify(&self.name, member);
        self.entity_materials.insert(qualified, mat);
    }

    /// Place a straight structural member with `profile` along the centerline `start -> end`.
    pub fn member(
        &mut self,
        id: impl Into<String>,
        profile: &Profile<Closed>,
        start: [f64; 3],
        end: [f64; 3],
    ) -> MemberRef {
        self.member_rolled(id, profile, start, end, 0.0)
    }

    /// Place a straight structural member rolled about its spine by `roll_deg`.
    pub fn member_rolled(
        &mut self,
        id: impl Into<String>,
        profile: &Profile<Closed>,
        start: [f64; 3],
        end: [f64; 3],
        roll_deg: impl IntoDeg,
    ) -> MemberRef {
        self.member_internal(id.into(), profile, start, end, roll_deg.into_deg(), None)
    }

    pub(crate) fn member_internal(
        &mut self,
        id: String,
        profile: &Profile<Closed>,
        start: [f64; 3],
        end: [f64; 3],
        roll_deg: f64,
        at: Option<SourceLocation>,
    ) -> MemberRef {
        let (circle_radius, inner_radius) = if let Some((ro, ri)) = profile.annulus_radii() {
            (Some(ro), Some(ri))
        } else if let Some(r) = profile.circle_radius() {
            (Some(r), None)
        } else {
            (None, None)
        };
        let params = WeldMemberParams {
            profile_spec: profile.profile_spec(),
            start,
            end,
            extend_start_mm: 0.0,
            extend_end_mm: 0.0,
            roll_deg,
            x_axis: None,
            is_plate: false,
            points: profile.points().to_vec(),
            arcs: profile.arcs().to_vec(),
            holes: profile.holes().to_vec(),
            circle_radius,
            inner_radius,
            name: Some(id.clone()),
        };
        if let Some(mat) = &self.default_material {
            self.entity_materials
                .insert(qualify(&self.name, &id), mat.clone());
        }
        self.members.push(MemberEntry {
            id: id.clone(),
            params,
            bounding_radius: profile.bounding_radius(),
            at,
        });
        MemberRef { id }
    }

    /// Trim `member` against `target` using a miter, butt, or saddle-cope joint.
    pub fn trim(
        &mut self,
        member: impl AsRef<str>,
        target: impl AsRef<str>,
        kind: JointKind,
    ) -> &mut Self {
        self.trim_internal(
            member.as_ref().to_owned(),
            target.as_ref().to_owned(),
            kind,
            None,
        );
        self
    }

    pub(crate) fn trim_internal(
        &mut self,
        member: String,
        target: String,
        kind: JointKind,
        at: Option<SourceLocation>,
    ) {
        self.trims.push(TrimEntry {
            member,
            target,
            kind,
            at,
        });
    }

    /// Add a triangular structural gusset plate at `corner` extending `leg_a` along `dir_a` and
    /// `leg_b` along `dir_b`, extruded symmetrically by `thickness` along `dir_a × dir_b`.
    #[allow(clippy::too_many_arguments)]
    pub fn gusset(
        &mut self,
        id: impl Into<String>,
        corner: [f64; 3],
        dir_a: [f64; 3],
        dir_b: [f64; 3],
        leg_a: impl IntoMm,
        leg_b: impl IntoMm,
        thickness: impl IntoMm,
    ) -> MemberRef {
        self.gusset_internal(
            id.into(),
            corner,
            dir_a,
            dir_b,
            leg_a.into_mm(),
            leg_b.into_mm(),
            thickness.into_mm(),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn gusset_internal(
        &mut self,
        id: String,
        corner: [f64; 3],
        dir_a: [f64; 3],
        dir_b: [f64; 3],
        leg_a: f64,
        leg_b: f64,
        thickness: f64,
        at: Option<SourceLocation>,
    ) -> MemberRef {
        let ua = normalize3(dir_a);
        let ub = normalize3(dir_b);
        let n = normalize3(cross3(ua, ub));
        let v = normalize3(cross3(n, ua));
        let half_t = 0.5 * thickness;
        let start = [
            corner[0] - n[0] * half_t,
            corner[1] - n[1] * half_t,
            corner[2] - n[2] * half_t,
        ];
        let end = [
            corner[0] + n[0] * half_t,
            corner[1] + n[1] * half_t,
            corner[2] + n[2] * half_t,
        ];
        let b_u = dot3(ub, ua) * leg_b;
        let b_v = dot3(ub, v) * leg_b;
        let params = WeldMemberParams {
            profile_spec: format!(
                "GUSSET {}x{}x{}",
                fmt_dim(leg_a),
                fmt_dim(leg_b),
                fmt_dim(thickness)
            ),
            start,
            end,
            extend_start_mm: 0.0,
            extend_end_mm: 0.0,
            roll_deg: 0.0,
            x_axis: Some(ua),
            is_plate: true,
            points: vec![[0.0, 0.0], [leg_a, 0.0], [b_u, b_v]],
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            name: Some(id.clone()),
        };
        if let Some(mat) = &self.default_material {
            self.entity_materials
                .insert(qualify(&self.name, &id), mat.clone());
        }
        self.members.push(MemberEntry {
            id: id.clone(),
            params,
            bounding_radius: leg_a.max(leg_b),
            at,
        });
        MemberRef { id }
    }

    /// Add a rectangular end-cap plate flush at `center`, extruded along `normal` by `thickness`.
    pub fn end_cap(
        &mut self,
        id: impl Into<String>,
        center: [f64; 3],
        normal: [f64; 3],
        width: impl IntoMm,
        height: impl IntoMm,
        thickness: impl IntoMm,
    ) -> MemberRef {
        self.rect_plate_internal(
            id.into(),
            "END_CAP",
            center,
            normal,
            width.into_mm(),
            height.into_mm(),
            thickness.into_mm(),
            None,
        )
    }

    /// Add a rectangular base / mounting plate flush at `center`, extruded along `normal` by `thickness`.
    pub fn base_plate(
        &mut self,
        id: impl Into<String>,
        center: [f64; 3],
        normal: [f64; 3],
        width: impl IntoMm,
        height: impl IntoMm,
        thickness: impl IntoMm,
    ) -> MemberRef {
        self.rect_plate_internal(
            id.into(),
            "PLATE",
            center,
            normal,
            width.into_mm(),
            height.into_mm(),
            thickness.into_mm(),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rect_plate_internal(
        &mut self,
        id: String,
        prefix: &str,
        center: [f64; 3],
        normal: [f64; 3],
        width: f64,
        height: f64,
        thickness: f64,
        at: Option<SourceLocation>,
    ) -> MemberRef {
        let n = normalize3(normal);
        let end = [
            center[0] + n[0] * thickness,
            center[1] + n[1] * thickness,
            center[2] + n[2] * thickness,
        ];
        let hx = 0.5 * width;
        let hy = 0.5 * height;
        let params = WeldMemberParams {
            profile_spec: format!(
                "{prefix} {}x{}x{}",
                fmt_dim(width),
                fmt_dim(height),
                fmt_dim(thickness)
            ),
            start: center,
            end,
            extend_start_mm: 0.0,
            extend_end_mm: 0.0,
            roll_deg: 0.0,
            x_axis: None,
            is_plate: true,
            points: vec![[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]],
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            name: Some(id.clone()),
        };
        if let Some(mat) = &self.default_material {
            self.entity_materials
                .insert(qualify(&self.name, &id), mat.clone());
        }
        self.members.push(MemberEntry {
            id: id.clone(),
            params,
            bounding_radius: (hx * hx + hy * hy).sqrt(),
            at,
        });
        MemberRef { id }
    }

    /// Attach a standards-based [`WeldCallout`] (AWS A2.4 / ISO 2553) to this weldment.
    pub fn weld_callout(&mut self, callout: WeldCallout) -> &mut Self {
        self.weld_callout_internal(callout, None);
        self
    }

    pub(crate) fn weld_callout_internal(
        &mut self,
        callout: WeldCallout,
        at: Option<SourceLocation>,
    ) {
        self.callouts.push(CalloutEntry { callout, at });
    }
}

fn qualify(weldment_name: &str, id: &str) -> String {
    if id.contains('/') {
        id.to_owned()
    } else {
        format!("{weldment_name}/{id}")
    }
}

fn apply_miter_stock_extensions(members: &mut [MemberEntry], trims: &[TrimEntry]) {
    for trim in trims {
        if trim.kind != JointKind::Miter {
            continue;
        }
        let Some(idx_a) = members.iter().position(|m| m.id == trim.member) else {
            continue;
        };
        let Some(idx_b) = members.iter().position(|m| m.id == trim.target) else {
            continue;
        };
        if idx_a == idx_b {
            continue;
        }
        let a_start = members[idx_a].params.start;
        let a_end = members[idx_a].params.end;
        let b_start = members[idx_b].params.start;
        let b_end = members[idx_b].params.end;
        let r_a = members[idx_a].bounding_radius;
        let r_b = members[idx_b].bounding_radius;

        // Identify which endpoint of A is closest to which endpoint of B.
        let pairs = [
            (true, true, dist3(a_start, b_start)),
            (true, false, dist3(a_start, b_end)),
            (false, true, dist3(a_end, b_start)),
            (false, false, dist3(a_end, b_end)),
        ];
        let Some(&(a_is_start, b_is_start, gap)) = pairs.iter().min_by(|x, y| x.2.total_cmp(&y.2))
        else {
            continue;
        };

        // Unit directions pointing AWAY from the shared miter corner along each member.
        let dir_a = if a_is_start {
            normalize3([
                a_end[0] - a_start[0],
                a_end[1] - a_start[1],
                a_end[2] - a_start[2],
            ])
        } else {
            normalize3([
                a_start[0] - a_end[0],
                a_start[1] - a_end[1],
                a_start[2] - a_end[2],
            ])
        };
        let dir_b = if b_is_start {
            normalize3([
                b_end[0] - b_start[0],
                b_end[1] - b_start[1],
                b_end[2] - b_start[2],
            ])
        } else {
            normalize3([
                b_start[0] - b_end[0],
                b_start[1] - b_end[1],
                b_start[2] - b_end[2],
            ])
        };

        // Half-angle between `dir_a` and `dir_b`: the miter plane cuts each member at `half_angle`
        // to its spine, requiring at least `r / tan(half_angle)` of raw stock past the corner.
        // Clamp `tan(half_angle)` >= 0.05 (~2.86° half-angle) to guard near-parallel members.
        let half_angle = 0.5 * dot3(dir_a, dir_b).clamp(-1.0, 1.0).acos();
        let tan_half = half_angle.tan().max(0.05);
        let pad_a = (r_a * 1.5 / tan_half + 0.5 * gap + 5.0).max(r_a * 2.0 + 5.0);
        let pad_b = (r_b * 1.5 / tan_half + 0.5 * gap + 5.0).max(r_b * 2.0 + 5.0);

        if a_is_start {
            members[idx_a].params.extend_start_mm =
                members[idx_a].params.extend_start_mm.max(pad_a);
        } else {
            members[idx_a].params.extend_end_mm = members[idx_a].params.extend_end_mm.max(pad_a);
        }
        if b_is_start {
            members[idx_b].params.extend_start_mm =
                members[idx_b].params.extend_start_mm.max(pad_b);
        } else {
            members[idx_b].params.extend_end_mm = members[idx_b].params.extend_end_mm.max(pad_b);
        }
    }
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn fmt_dim(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-9 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
