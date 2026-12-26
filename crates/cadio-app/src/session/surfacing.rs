//! Wave 4A Class-A variational fairing, G1/G2/G3 surface continuity matching,
//! Catmull-Clark Sub-D <-> NURBS conversion, and read-only continuity inspection
//! on [`Session`].

use cadio_kernel::fairing::{
    FairCurveOptions, FairSurfaceOptions, MatchReference, MatchSurfaceRequest, SurfaceMatchReport,
    curve_to_wire_body, fair_body_face, fair_curve, fair_surface, match_body_faces,
    match_surface_continuity, measure_body_face_continuity, measure_surface_continuity,
};
use cadio_kernel::subd::{
    SubdToNurbsOptions, nurbs_to_subd_cage, subd_cage_to_wire_body, subd_to_nurbs_body,
};
use cadio_model::commands::{
    FAIR_CURVE, FAIR_SURFACE, FairCurveParams, FairSurfaceParams, MATCH_SURFACE,
    MatchReferenceSpec, MatchSurfaceParams, NURBS_TO_SUBD, NurbsToSubdParams,
    ObserveSurfaceContinuityParams, SUBD_TO_NURBS, SubdCageSpec, SubdToNurbsParams,
    validate_record,
};
use cadio_model::{
    Body, BodyKind, CurveDef, Face, FairingBoundaryConstraint, SurfaceDef, Tolerance,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::session::{Feature, Placement, Recipe, Session};

/// Typed result of `doc.fair_curve`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FairCurveReply {
    pub id: String,
    pub name: String,
    pub initial_energy: f64,
    pub final_energy: f64,
    pub max_deviation: f64,
    pub initial_curvature_tv: f64,
    pub final_curvature_tv: f64,
    pub iterations: usize,
    pub boundary: FairingBoundaryConstraint,
}

/// Typed result of `doc.fair_surface`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FairSurfaceReply {
    pub id: String,
    pub name: String,
    pub faces: usize,
    pub initial_energy: f64,
    pub final_energy: f64,
    pub max_deviation: f64,
    pub initial_curvature_tv: f64,
    pub final_curvature_tv: f64,
    pub iterations: usize,
    pub boundary: FairingBoundaryConstraint,
}

/// Typed result of `doc.match_surface`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatchSurfaceReply {
    pub id: String,
    pub name: String,
    pub faces: usize,
    pub achieved_order: String,
    pub max_position_gap: f64,
    pub max_g1_angle_deg: f64,
    pub max_g2_rel_curvature_err: f64,
    pub max_g2_abs_curvature_err: f64,
    pub max_g3_rel_derivative_err: f64,
    pub max_g3_abs_derivative_err: f64,
    pub sample_count: usize,
    pub g0_pass: bool,
    pub g1_pass: bool,
    pub g2_pass: bool,
    pub g3_pass: bool,
}

/// Typed result of `doc.subd_to_nurbs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubdToNurbsReply {
    pub id: String,
    pub name: String,
    pub faces: usize,
    pub volume: Option<f64>,
    pub patch_count: usize,
    pub regular_patch_count: usize,
    pub extraordinary_patch_count: usize,
    pub subdivision_levels: usize,
    pub max_g1_angle_deg: f64,
    pub watertight: bool,
}

/// Typed result of `doc.nurbs_to_subd`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NurbsToSubdReply {
    pub id: String,
    pub name: String,
    pub vertex_count: usize,
    pub quad_count: usize,
    pub crease_count: usize,
    pub max_limit_error: f64,
    pub cage: SubdCageSpec,
}

/// Read-only surface continuity diagnostic returned by `observe.surface_continuity`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SurfaceContinuityObservation {
    pub achieved_order: String,
    pub max_position_gap: f64,
    pub max_g1_angle_deg: f64,
    pub max_g2_rel_curvature_err: f64,
    pub max_g2_abs_curvature_err: f64,
    pub max_g3_rel_derivative_err: f64,
    pub max_g3_abs_derivative_err: f64,
    pub sample_count: usize,
    pub g0_pass: bool,
    pub g1_pass: bool,
    pub g2_pass: bool,
    pub g3_pass: bool,
}

impl SurfaceContinuityObservation {
    fn from_report(report: SurfaceMatchReport) -> Self {
        Self {
            achieved_order: report.achieved_order.as_str().to_owned(),
            max_position_gap: report.max_position_gap,
            max_g1_angle_deg: report.max_g1_angle_deg,
            max_g2_rel_curvature_err: report.max_g2_rel_curvature_err,
            max_g2_abs_curvature_err: report.max_g2_abs_curvature_err,
            max_g3_rel_derivative_err: report.max_g3_rel_derivative_err,
            max_g3_abs_derivative_err: report.max_g3_abs_derivative_err,
            sample_count: report.sample_count,
            g0_pass: report.g0_pass,
            g1_pass: report.g1_pass,
            g2_pass: report.g2_pass,
            g3_pass: report.g3_pass,
        }
    }
}

fn convert_match_reference(spec: &MatchReferenceSpec) -> Result<MatchReference, String> {
    match spec {
        MatchReferenceSpec::Nurbs { surface, side } => Ok(MatchReference::Nurbs {
            surface: surface.to_nurbs_surface()?,
            side: *side,
        }),
        MatchReferenceSpec::Analytic { surface } => {
            Ok(MatchReference::Analytic(surface.to_surface_def()?))
        }
    }
}

fn resolve_face_in_body<'a>(
    body: &'a Body,
    selector: u64,
    label: &str,
) -> Result<&'a Face, String> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| s.faces.iter()).collect();
    faces
        .iter()
        .copied()
        .find(|f| f.id.value() == selector)
        .or_else(|| faces.get(selector as usize).copied())
        .ok_or_else(|| format!("{label} face `{selector}` not found on body"))
}

impl Session {
    fn push_surfacing_feature(
        &mut self,
        body: Body,
        recipe: Recipe,
        default_prefix: &str,
        custom_name: Option<&str>,
    ) -> Result<Feature, String> {
        self.checkpoint();
        let id = self.take_id();
        let name = custom_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{default_prefix} {id}"));
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id,
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: Self::body_extent(&body) as f32,
            body: Some(std::sync::Arc::new(body)),
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| format!("the {default_prefix} feature vanished"))
    }

    /// Variational NURBS curve fairing (`doc.fair_curve`) with atomic refusal rollback and
    /// single-step undo.
    pub fn fair_curve_feature(
        &mut self,
        params: &FairCurveParams,
    ) -> Result<FairCurveReply, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FAIR_CURVE, &params_value)?;
        let mut opts = FairCurveOptions::new(params.boundary, params.delta_max);
        if let Some(w) = params.smoothing_weight {
            opts.smoothing_weight = w;
        }
        let tol = Tolerance::default();

        if let Some(curve_spec) = &params.curve {
            let curve = curve_spec.to_nurbs_curve()?;
            let report = fair_curve(&curve, &opts).map_err(|e| e.to_string())?;
            let wire = curve_to_wire_body(&report.curve, tol).map_err(|e| e.to_string())?;
            let feature = self.push_surfacing_feature(
                wire,
                Recipe::new(FAIR_CURVE, params_value),
                "Faired curve",
                params.name.as_deref(),
            )?;
            return Ok(FairCurveReply {
                id: feature.id,
                name: feature.name,
                initial_energy: report.initial_energy,
                final_energy: report.final_energy,
                max_deviation: report.max_deviation,
                initial_curvature_tv: report.initial_curvature_tv,
                final_curvature_tv: report.final_curvature_tv,
                iterations: report.iterations,
                boundary: params.boundary,
            });
        }

        let target_id = params.id.as_deref().ok_or_else(|| {
            "doc.fair_curve requires either inline `curve` or target `id`".to_owned()
        })?;
        let (index, body) = self.feature_body_index(target_id, "fair curve on")?;
        let edge_sel = params.edge.unwrap_or(0);
        let edge = body
            .edges
            .iter()
            .find(|e| e.id.value() == edge_sel)
            .or_else(|| body.edges.get(edge_sel as usize))
            .ok_or_else(|| format!("edge `{edge_sel}` not found on `{target_id}`"))?;
        if body.kind != BodyKind::Wire || !body.faces_of_edge(edge.id).is_empty() {
            return Err(format!(
                "doc.fair_curve on an existing body only supports standalone NURBS wire bodies; edge `{edge_sel}` on `{target_id}` belongs to a face or non-wire body (use doc.fair_surface to fair face surfaces)"
            ));
        }
        let Some(CurveDef::Nurbs(nurbs_curve)) = body.curve(edge.curve) else {
            return Err(format!(
                "edge `{edge_sel}` on `{target_id}` is not a NURBS curve"
            ));
        };
        let report = fair_curve(nurbs_curve, &opts).map_err(|e| e.to_string())?;
        let mut updated = body.clone();
        updated.curves[edge.curve.0] = CurveDef::Nurbs(report.curve.clone());

        let [t0, t1] = report.curve.domain();
        let p0 = report.curve.point_at(t0);
        let p1 = report.curve.point_at(t1);
        let [v0_id, v1_id] = edge.vertices;
        if v0_id == v1_id {
            if p0.distance(p1) > updated.tolerance.linear() {
                return Err(
                    "free fairing split the endpoints of a closed wire edge; use boundary = \"c0\" to keep the loop closed"
                        .to_owned(),
                );
            }
            if let Some(v) = updated.vertices.iter_mut().find(|v| v.id == v0_id) {
                v.point = p0;
            }
        } else {
            let v0_old = updated.vertex(v0_id).map(|v| v.point);
            let v1_old = updated.vertex(v1_id).map(|v| v.point);
            let (t0_pt, t1_pt) = match (v0_old, v1_old) {
                (Some(o0), Some(o1))
                    if o0.distance(p1) + o1.distance(p0) < o0.distance(p0) + o1.distance(p1) =>
                {
                    (p1, p0)
                }
                _ => (p0, p1),
            };
            for (vid, new_pt) in [(v0_id, t0_pt), (v1_id, t1_pt)] {
                let moved = updated
                    .vertex(vid)
                    .is_some_and(|v| v.point.distance(new_pt) > updated.tolerance.linear());
                if moved {
                    let shared_with_other = updated
                        .edges
                        .iter()
                        .any(|e| e.id != edge.id && (e.vertices[0] == vid || e.vertices[1] == vid));
                    if shared_with_other {
                        return Err(
                            "free curve fairing moved a vertex shared with another wire edge; use boundary = \"c0\" to preserve wire connectivity"
                                .to_owned(),
                        );
                    }
                    if let Some(v) = updated.vertices.iter_mut().find(|v| v.id == vid) {
                        v.point = new_pt;
                    }
                }
            }
        }
        cadio_kernel::validate::validate(&updated)
            .map_err(|err| format!("faired curve body failed validation: {}", err.check()))?;

        let feature = self.apply_body_edit(index, updated, params.name.as_deref(), None)?;
        Ok(FairCurveReply {
            id: feature.id,
            name: feature.name,
            initial_energy: report.initial_energy,
            final_energy: report.final_energy,
            max_deviation: report.max_deviation,
            initial_curvature_tv: report.initial_curvature_tv,
            final_curvature_tv: report.final_curvature_tv,
            iterations: report.iterations,
            boundary: params.boundary,
        })
    }

    /// Variational NURBS surface thin-plate fairing (`doc.fair_surface`) with atomic refusal
    /// rollback and single-step undo.
    pub fn fair_surface_feature(
        &mut self,
        params: &FairSurfaceParams,
    ) -> Result<FairSurfaceReply, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FAIR_SURFACE, &params_value)?;
        let mut opts = FairSurfaceOptions::new(params.boundary, params.delta_max);
        if let Some(w) = params.smoothing_weight {
            opts.smoothing_weight = w;
        }
        let tol = Tolerance::default();

        if let Some(surf_spec) = &params.surface {
            let surf = surf_spec.to_nurbs_surface()?;
            let report = fair_surface(&surf, &opts).map_err(|e| e.to_string())?;
            let sheet = cadio_kernel::shell::sheet_body_from_surfaces(&[report.surface], tol)?;
            let faces = sheet.face_count();
            let feature = self.push_surfacing_feature(
                sheet,
                Recipe::new(FAIR_SURFACE, params_value),
                "Faired surface",
                params.name.as_deref(),
            )?;
            return Ok(FairSurfaceReply {
                id: feature.id,
                name: feature.name,
                faces,
                initial_energy: report.initial_energy,
                final_energy: report.final_energy,
                max_deviation: report.max_deviation,
                initial_curvature_tv: report.initial_curvature_tv,
                final_curvature_tv: report.final_curvature_tv,
                iterations: report.iterations,
                boundary: params.boundary,
            });
        }

        let target_id = params.id.as_deref().ok_or_else(|| {
            "doc.fair_surface requires inline `surface` or target `id`".to_owned()
        })?;
        let (index, body) = self.feature_body_index(target_id, "fair surface on")?;
        let face_sel = params.face.unwrap_or(0);
        let (updated, report) =
            fair_body_face(&body, face_sel, &opts).map_err(|e| e.to_string())?;
        let faces = updated.face_count();
        let feature = self.apply_body_edit(index, updated, params.name.as_deref(), None)?;
        Ok(FairSurfaceReply {
            id: feature.id,
            name: feature.name,
            faces,
            initial_energy: report.initial_energy,
            final_energy: report.final_energy,
            max_deviation: report.max_deviation,
            initial_curvature_tv: report.initial_curvature_tv,
            final_curvature_tv: report.final_curvature_tv,
            iterations: report.iterations,
            boundary: params.boundary,
        })
    }

    /// G1/G2/G3 surface continuity matching (`doc.match_surface`) with atomic refusal rollback and
    /// single-step undo.
    pub fn match_surface_feature(
        &mut self,
        params: &MatchSurfaceParams,
    ) -> Result<MatchSurfaceReply, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(MATCH_SURFACE, &params_value)?;
        let c0_tol = params.c0_tolerance.unwrap_or(1e-3);
        let tol = Tolerance::default();

        if let Some(target_spec) = &params.target_surface {
            let target_surf = target_spec.to_nurbs_surface()?;
            let side = params
                .target_side
                .ok_or_else(|| "doc.match_surface inline mode requires `target_side`".to_owned())?;
            let ref_spec = params
                .reference
                .as_ref()
                .ok_or_else(|| "doc.match_surface inline mode requires `reference`".to_owned())?;
            let reference = convert_match_reference(ref_spec)?;
            let matched = match_surface_continuity(
                &target_surf,
                &MatchSurfaceRequest {
                    target_side: side,
                    reference,
                    order: params.order,
                    preserve_opposite: params.preserve_opposite,
                    c0_tolerance: c0_tol,
                },
            )
            .map_err(|e| e.to_string())?;
            let sheet = cadio_kernel::shell::sheet_body_from_surfaces(&[matched.surface], tol)?;
            let faces = sheet.face_count();
            let feature = self.push_surfacing_feature(
                sheet,
                Recipe::new(MATCH_SURFACE, params_value),
                "Matched surface",
                params.name.as_deref(),
            )?;
            let r = matched.report;
            return Ok(MatchSurfaceReply {
                id: feature.id,
                name: feature.name,
                faces,
                achieved_order: r.achieved_order.as_str().to_owned(),
                max_position_gap: r.max_position_gap,
                max_g1_angle_deg: r.max_g1_angle_deg,
                max_g2_rel_curvature_err: r.max_g2_rel_curvature_err,
                max_g2_abs_curvature_err: r.max_g2_abs_curvature_err,
                max_g3_rel_derivative_err: r.max_g3_rel_derivative_err,
                max_g3_abs_derivative_err: r.max_g3_abs_derivative_err,
                sample_count: r.sample_count,
                g0_pass: r.g0_pass,
                g1_pass: r.g1_pass,
                g2_pass: r.g2_pass,
                g3_pass: r.g3_pass,
            });
        }

        let target_id = params
            .id
            .as_deref()
            .ok_or_else(|| "doc.match_surface requires `id` or `target_surface`".to_owned())?;
        let target_face = params
            .target_face
            .ok_or_else(|| "doc.match_surface body mode requires `target_face`".to_owned())?;
        let (index, target_body) = self.feature_body_index(target_id, "match surface on")?;
        let target_placement = self.document.features[index].placement;
        let inline_ref = match &params.reference {
            Some(spec) => Some(convert_match_reference(spec)?),
            None => None,
        };
        let (updated, r) = if let Some(inline_ref) = inline_ref {
            let world_target = target_placement.apply_body(&target_body);
            let (world_updated, r) = match_body_faces(
                &world_target,
                target_face,
                None,
                None,
                params.target_side,
                Some(inline_ref),
                params.order,
                params.preserve_opposite,
                c0_tol,
            )
            .map_err(|e| e.to_string())?;
            let local_updated = target_placement.unapply_body(&world_updated).into_owned();
            if target_placement != Placement::default() {
                cadio_kernel::validate::validate(&local_updated).map_err(|err| {
                    format!("unplaced matched body failed validation: {}", err.check())
                })?;
            }
            (local_updated, r)
        } else {
            let ref_body = match params.reference_id.as_deref() {
                Some(rid) => {
                    let (ref_idx, rb) = self.feature_body_index(rid, "reference surface from")?;
                    let ref_placement = self.document.features[ref_idx].placement;
                    let world_ref = ref_placement.apply_body(&rb);
                    Some(target_placement.unapply_body(&world_ref).into_owned())
                }
                None => None,
            };
            match_body_faces(
                &target_body,
                target_face,
                ref_body.as_ref(),
                params.reference_face,
                params.target_side,
                None,
                params.order,
                params.preserve_opposite,
                c0_tol,
            )
            .map_err(|e| e.to_string())?
        };
        let faces = updated.face_count();
        let feature = self.apply_body_edit(index, updated, params.name.as_deref(), None)?;
        Ok(MatchSurfaceReply {
            id: feature.id,
            name: feature.name,
            faces,
            achieved_order: r.achieved_order.as_str().to_owned(),
            max_position_gap: r.max_position_gap,
            max_g1_angle_deg: r.max_g1_angle_deg,
            max_g2_rel_curvature_err: r.max_g2_rel_curvature_err,
            max_g2_abs_curvature_err: r.max_g2_abs_curvature_err,
            max_g3_rel_derivative_err: r.max_g3_rel_derivative_err,
            max_g3_abs_derivative_err: r.max_g3_abs_derivative_err,
            sample_count: r.sample_count,
            g0_pass: r.g0_pass,
            g1_pass: r.g1_pass,
            g2_pass: r.g2_pass,
            g3_pass: r.g3_pass,
        })
    }

    /// Catmull-Clark Sub-D cage -> watertight NURBS B-Rep body (`doc.subd_to_nurbs`).
    pub fn subd_to_nurbs_feature(
        &mut self,
        params: &SubdToNurbsParams,
    ) -> Result<SubdToNurbsReply, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(SUBD_TO_NURBS, &params_value)?;
        let cage = params.cage.to_subd_cage()?;
        let tol = Tolerance::default();
        let result = subd_to_nurbs_body(
            &cage,
            SubdToNurbsOptions {
                subdivision_levels: params.subdivision_levels,
            },
            tol,
        )
        .map_err(|e| e.to_string())?;
        let faces = result.body.face_count();
        let watertight = result.body.kind == BodyKind::Solid && result.max_seam_c0_gap <= 1e-6;
        let volume = (result.body.kind == BodyKind::Solid)
            .then(|| cadio_kernel::mass::try_volume(&result.body).ok())
            .flatten();
        let feature = self.push_surfacing_feature(
            result.body,
            Recipe::new(SUBD_TO_NURBS, params_value),
            "Sub-D NURBS",
            params.name.as_deref(),
        )?;
        Ok(SubdToNurbsReply {
            id: feature.id,
            name: feature.name,
            faces,
            volume,
            patch_count: result.patch_count,
            regular_patch_count: result.regular_patch_count,
            extraordinary_patch_count: result.extraordinary_patch_count,
            subdivision_levels: result.applied_levels,
            max_g1_angle_deg: result.max_seam_g1_angle_deg,
            watertight,
        })
    }

    /// Extract a conforming quad Sub-D control cage from a NURBS B-Rep body (`doc.nurbs_to_subd`).
    pub fn nurbs_to_subd_feature(
        &mut self,
        params: &NurbsToSubdParams,
    ) -> Result<NurbsToSubdReply, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(NURBS_TO_SUBD, &params_value)?;
        let (target_idx, target_body) =
            self.feature_body_index(&params.id, "extract Sub-D cage from")?;
        let world_body = self.document.features[target_idx]
            .placement
            .apply_body(&target_body);
        let extracted = nurbs_to_subd_cage(&world_body).map_err(|e| e.to_string())?;
        let tol = Tolerance::default();
        let wire = subd_cage_to_wire_body(&extracted.cage, tol).map_err(|e| e.to_string())?;
        let cage_spec = SubdCageSpec::from_subd_cage(&extracted.cage);
        let vertex_count = extracted.cage.vertices.len();
        let quad_count = extracted.cage.quads.len();
        let crease_count = extracted.cage.creases.len();
        let feature = self.push_surfacing_feature(
            wire,
            Recipe::new(NURBS_TO_SUBD, params_value),
            "Sub-D Cage",
            params.name.as_deref(),
        )?;
        Ok(NurbsToSubdReply {
            id: feature.id,
            name: feature.name,
            vertex_count,
            quad_count,
            crease_count,
            max_limit_error: extracted.max_vertex_deviation,
            cage: cage_spec,
        })
    }

    /// Read-only G0/G1/G2/G3 continuity diagnostic (`observe.surface_continuity`).
    /// Never mutates document state, revision counter, or undo history.
    pub fn observe_surface_continuity(
        &self,
        params: &ObserveSurfaceContinuityParams,
    ) -> Result<SurfaceContinuityObservation, String> {
        params.validate()?;
        let samples = params.samples.unwrap_or(17);

        if let Some(target_spec) = &params.surface_a {
            let target_surf = target_spec.to_nurbs_surface()?;
            let side = params.side_a.ok_or_else(|| {
                "observe.surface_continuity inline mode requires `side_a`".to_owned()
            })?;
            let ref_spec = params.reference.as_ref().ok_or_else(|| {
                "observe.surface_continuity inline mode requires `reference`".to_owned()
            })?;
            let reference = convert_match_reference(ref_spec)?;
            let report = measure_surface_continuity(&target_surf, side, &reference, samples)
                .map_err(|e| e.to_string())?;
            return Ok(SurfaceContinuityObservation::from_report(report));
        }

        let target_id = params
            .id
            .as_deref()
            .ok_or_else(|| "observe.surface_continuity requires `id` or `surface_a`".to_owned())?;
        let face_a_sel = params
            .face_a
            .ok_or_else(|| "observe.surface_continuity body mode requires `face_a`".to_owned())?;
        let (idx_a, body_a) = self.feature_body_index(target_id, "inspect continuity on")?;
        let face_a = resolve_face_in_body(&body_a, face_a_sel, "face_a")?;

        if let Some(ref_spec) = &params.reference {
            let placed_a = self.document.features[idx_a].placement.apply_body(&body_a);
            let placed_face_a = resolve_face_in_body(&placed_a, face_a_sel, "face_a")?;
            let Some(SurfaceDef::Nurbs(ns_a)) = placed_a.surface(placed_face_a.surface) else {
                return Err(
                    "face_a must be a NURBS surface when comparing against inline `reference`"
                        .to_owned(),
                );
            };
            let reference = convert_match_reference(ref_spec)?;
            let side = match params.side_a {
                Some(s) => s,
                None => match &reference {
                    MatchReference::Nurbs { surface, .. } => {
                        cadio_kernel::fairing::continuity::find_closest_nurbs_sides(ns_a, surface).0
                    }
                    MatchReference::Analytic(def) => {
                        cadio_kernel::fairing::continuity::find_closest_side_to_analytic(ns_a, def)
                            .map_err(|e| e.to_string())?
                    }
                },
            };
            let report = measure_surface_continuity(ns_a, side, &reference, samples)
                .map_err(|e| e.to_string())?;
            return Ok(SurfaceContinuityObservation::from_report(report));
        }

        let face_b_sel = params.face_b.ok_or_else(|| {
            "observe.surface_continuity body mode requires `face_b` or `reference`".to_owned()
        })?;
        let report = if let Some(ref_id) = params.reference_id.as_deref() {
            let (idx_b, body_b) = self.feature_body_index(ref_id, "inspect continuity against")?;
            let placed_a = self.document.features[idx_a].placement.apply_body(&body_a);
            let placed_b = self.document.features[idx_b].placement.apply_body(&body_b);
            let placed_face_a = resolve_face_in_body(&placed_a, face_a_sel, "face_a")?;
            let placed_face_b = resolve_face_in_body(&placed_b, face_b_sel, "face_b")?;
            measure_body_face_continuity(
                &placed_a,
                placed_face_a,
                &placed_b,
                placed_face_b,
                samples,
            )
            .map_err(|e| e.to_string())?
        } else {
            let face_b = resolve_face_in_body(&body_a, face_b_sel, "face_b")?;
            if face_a.id == face_b.id {
                return Err(
                    "observe.surface_continuity `face_a` and `face_b` must be distinct faces"
                        .to_owned(),
                );
            }
            measure_body_face_continuity(&body_a, face_a, &body_a, face_b, samples)
                .map_err(|e| e.to_string())?
        };
        Ok(SurfaceContinuityObservation::from_report(report))
    }
}
