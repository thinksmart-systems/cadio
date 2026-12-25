//! Edge/face blend operations: chamfer, fillet, variable/tritangent fillets, surface fill.

use cadio_model::commands::{
    BlendContinuityMode, CHAMFER, CONCATENATE_SURFACES, ChamferParams, ConcatenateSurfacesParams,
    FILL_N_SIDED, FILLET, FILLET_FACE_TO_FACE, FILLET_TRITANGENT, FILLET_VARIABLE,
    FILLET_VERTEX_SETBACK, FillNSidedParams, FilletFaceToFaceParams, FilletParams, FilletRadiusLaw,
    FilletTritangentParams, FilletVariableParams, FilletVertexSetbackParams, OverflowMode,
    validate_record,
};
use cadio_model::{Body, EntityId, Tolerance, Vector3};

use super::super::{Feature, Fillet, Recipe, Session};
use super::{TangentChainObservation, resolve_edge_list, resolve_single_edge};

/// A blend refusal that names the edges or faces it was asked to blend, so an operator can see
/// which entity the kernel would not touch rather than only that something was refused.
fn blend_refusal_string(why: String, entities: &[EntityId]) -> String {
    if entities.is_empty() {
        return why;
    }
    let named = entities
        .iter()
        .map(|entity| entity.value().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!("{why} (entities {named})")
}

fn blend_refusal(error: cadio_kernel::KernelError, entities: &[EntityId]) -> String {
    blend_refusal_string(error.to_string(), entities)
}

fn default_face_a_for_edge(body: &Body, edge: EntityId) -> Result<EntityId, String> {
    body.index()
        .faces_of_edge(edge)
        .iter()
        .copied()
        .min_by_key(|f| f.value())
        .ok_or_else(|| format!("edge {} has no adjacent face for `face_a`", edge.value()))
}

impl Session {
    /// Bevel selected edges of a feature's solid body in one undoable step.
    pub fn chamfer_feature(&mut self, params: &ChamferParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(CHAMFER, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "chamfer")?;
        let mut rebinds = Vec::new();
        let edge_ids = match &params.selector {
            Some(sel) => self.select_edges_for_feature(&body, &params.id, sel)?,
            None => resolve_edge_list(
                &body,
                params.edges.as_deref(),
                params.edge_ids.as_deref(),
                params.seed_edge,
                params.tangent_chain,
                params.angle_tolerance,
                &self.brep_scope,
                &params.id,
                CHAMFER,
                &mut rebinds,
            )?,
        };
        use super::super::m5::Chamfer;
        let mut reference = || match params.face_a {
            Some(sel) => super::super::m5::resolve_face_selector(
                &body,
                sel,
                &self.brep_scope,
                &params.id,
                CHAMFER,
                &mut rebinds,
            ),
            None => default_face_a_for_edge(&body, edge_ids[0]),
        };
        let bevel = if let (Some(a), Some(b)) = (params.distance_a, params.distance_b) {
            Chamfer::Asymmetric {
                face: reference()?,
                a,
                b,
            }
        } else if let Some(angle) = params.angle {
            Chamfer::Angled {
                face: reference()?,
                distance: params.distance,
                angle: angle.to_radians(),
            }
        } else {
            Chamfer::Equal(params.distance)
        };
        let result = bevel
            .apply(&body, &edge_ids)
            .map_err(|error| blend_refusal(error, &edge_ids))?;
        let updated = self.commit_chamfer(index, result, edge_ids, bevel)?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Upgrade `doc.fillet` to support general edges / `seed_edge` / `tangent_chain` /
    /// `chordal_width` / `overflow_mode` via `cadio_kernel::blend`, while preserving
    /// legacy vertical-edge behavior.
    pub fn fillet_with_params(&mut self, params: &FilletParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET, &params_value)?;

        let force_general = params.requires_general_blend();
        if !force_general && (params.edges.is_none() || params.radius == 0.0) {
            return self.fillet_feature(&params.id, params.edges.clone(), params.radius);
        }

        // Changing the radius of a fillet the body already carries is a rebuild of that fillet's
        // own body, not a second blend applied on top of the first: a body remembers the fillet it
        // was built with, and rounding its edges again would round the round body instead.
        let filleted = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == params.id)
            .is_some_and(|feature| feature.fillet.is_some());
        if !force_general && filleted {
            return self.fillet_feature(&params.id, params.edges.clone(), params.radius);
        }

        let (index, body) = self.feature_body_index(&params.id, "fillet")?;
        if !force_general && let Some(indices) = params.edges.as_deref() {
            let vertical = cadio_kernel::fillet::vertical_edges(&body);
            if indices.iter().all(|&idx| idx < vertical.len()) {
                let chosen: Vec<EntityId> = indices
                    .iter()
                    .filter_map(|idx| vertical.get(*idx).copied())
                    .collect();
                match cadio_kernel::fillet::fillet_vertical_edges(&body, &chosen, params.radius) {
                    Ok(filleted) => {
                        let fillet = Some(Fillet {
                            radius: params.radius,
                            edges: params.edges.clone(),
                        });
                        return self.commit_body_edit(index, filleted, None, |feature| {
                            feature.fillet = fillet;
                        });
                    }
                    Err(cadio_kernel::KernelError::Unsupported { reason, .. })
                        if !reason.contains("concave") => {}
                    Err(error) => return Err(error.to_string()),
                }
            }
        }

        let mut rebinds = Vec::new();
        let edges = if let Some(sel) = &params.selector {
            self.select_edges_for_feature(&body, &params.id, sel)?
        } else if params.edges.is_none() && params.edge_ids.is_none() && params.seed_edge.is_none()
        {
            let vertical = cadio_kernel::fillet::vertical_edges(&body);
            if vertical.is_empty() {
                return Err("the body has no vertical edge to round".to_owned());
            }
            if params.tangent_chain {
                if let Some(tol) = params.angle_tolerance
                    && (!tol.is_finite() || tol < 0.0)
                {
                    return Err(format!(
                        "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
                    ));
                }
                let tol = params.angle_tolerance.unwrap_or(1e-6);
                let mut expanded = Vec::new();
                for seed in vertical {
                    for eid in cadio_kernel::blend::propagate_tangent_chain(&body, seed, tol) {
                        if !expanded.contains(&eid) {
                            expanded.push(eid);
                        }
                    }
                }
                expanded
            } else {
                vertical
            }
        } else {
            resolve_edge_list(
                &body,
                params.edges.as_deref(),
                params.edge_ids.as_deref(),
                params.seed_edge,
                params.tangent_chain,
                params.angle_tolerance,
                &self.brep_scope,
                &params.id,
                FILLET,
                &mut rebinds,
            )?
        };
        let result = if let Some(chordal_width) = params.chordal_width {
            cadio_kernel::blend::fillet_edges_chordal(
                &body,
                &edges,
                chordal_width,
                Tolerance::default(),
            )
        } else if let Some(mode) = params.overflow_mode {
            let keep_edges = resolve_edge_list(
                &body,
                params.keep_edges.as_deref(),
                params.keep_edge_ids.as_deref(),
                None,
                false,
                None,
                &self.brep_scope,
                &params.id,
                FILLET,
                &mut rebinds,
            )?;
            let kernel_mode = match mode {
                OverflowMode::TrimAtKeepEdge => cadio_kernel::blend::OverflowMode::TrimAtKeepEdge,
                OverflowMode::RollOverKeepEdge => {
                    cadio_kernel::blend::OverflowMode::RollOverKeepEdge
                }
            };
            cadio_kernel::blend::fillet_edges_with_overflow(
                &body,
                &edges,
                &keep_edges,
                params.radius,
                kernel_mode,
                Tolerance::default(),
            )
        } else if params.continuity == Some(BlendContinuityMode::G2) {
            cadio_kernel::blend::fillet_edges_g2(&body, &edges, params.radius, Tolerance::default())
        } else {
            cadio_kernel::blend::fillet_edges(&body, &edges, params.radius, Tolerance::default())
        }
        .map_err(|error| blend_refusal(error, &edges))?;
        let updated = self.apply_body_edit(index, result.body, None, Some(&result.journal))?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Create a strict rolling-ball face-to-face blend between `face_a` and `face_b` at `radius`
    /// in one undoable step.
    pub fn fillet_face_to_face_feature(
        &mut self,
        params: &FilletFaceToFaceParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET_FACE_TO_FACE, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "fillet_face_to_face")?;
        let mut rebinds = Vec::new();
        let face_a = super::super::m5::resolve_face_selector(
            &body,
            params.face_a,
            &self.brep_scope,
            &params.id,
            FILLET_FACE_TO_FACE,
            &mut rebinds,
        )?;
        let face_b = super::super::m5::resolve_face_selector(
            &body,
            params.face_b,
            &self.brep_scope,
            &params.id,
            FILLET_FACE_TO_FACE,
            &mut rebinds,
        )?;
        let mut result = cadio_kernel::blend::fillet_face_to_face(
            &body,
            face_a,
            face_b,
            params.radius,
            Tolerance::default(),
        )
        .map_err(|error| blend_refusal(error, &[face_a, face_b]))?;
        cadio_kernel::pcurve::fill_pcurves(&mut result.body);
        let updated = self.apply_body_edit(index, result.body, None, Some(&result.journal))?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Apply a mixed-valence `N >= 3` vertex setback corner blend in one undoable step.
    pub fn fillet_vertex_setback_feature(
        &mut self,
        params: &FilletVertexSetbackParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET_VERTEX_SETBACK, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "fillet_vertex_setback")?;
        let mut rebinds = Vec::new();
        let vertex = super::super::m5::resolve_vertex_selector(
            &body,
            params.vertex,
            &self.brep_scope,
            &params.id,
            FILLET_VERTEX_SETBACK,
            &mut rebinds,
        )?;
        let mut result = if params.edge_setbacks.is_empty() {
            cadio_kernel::blend::fillet_vertex_setback(
                &body,
                vertex,
                params.radius,
                params.setback,
                Tolerance::default(),
            )
            .map_err(|error| blend_refusal(error, &[vertex]))?
        } else {
            let mut specs = Vec::with_capacity(params.edge_setbacks.len());
            let mut entities = vec![vertex];
            for item in &params.edge_setbacks {
                let eid = super::super::m5::resolve_edge_selector(
                    &body,
                    item.edge,
                    &self.brep_scope,
                    &params.id,
                    FILLET_VERTEX_SETBACK,
                    &mut rebinds,
                )?;
                entities.push(eid);
                specs.push(cadio_kernel::blend::VertexEdgeSetback {
                    edge: eid,
                    radius: item.radius,
                    setback: item.setback,
                });
            }
            cadio_kernel::blend::fillet_vertex_setback_per_edge(
                &body,
                vertex,
                &specs,
                Tolerance::default(),
            )
            .map_err(|error| blend_refusal(error, &entities))?
        };
        cadio_kernel::pcurve::fill_pcurves(&mut result.body);
        let updated = self.apply_body_edit(index, result.body, None, Some(&result.journal))?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Create a constant-radius fillet tangent to `face_a`, `face_b`, and replacing `face_c_remove`.
    pub fn fillet_tritangent_feature(
        &mut self,
        params: &FilletTritangentParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET_TRITANGENT, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "fillet_tritangent")?;
        let mut rebinds = Vec::new();
        let face_a = super::super::m5::resolve_face_selector(
            &body,
            params.face_a,
            &self.brep_scope,
            &params.id,
            FILLET_TRITANGENT,
            &mut rebinds,
        )?;
        let face_b = super::super::m5::resolve_face_selector(
            &body,
            params.face_b,
            &self.brep_scope,
            &params.id,
            FILLET_TRITANGENT,
            &mut rebinds,
        )?;
        let face_c_remove = super::super::m5::resolve_face_selector(
            &body,
            params.face_c_remove,
            &self.brep_scope,
            &params.id,
            FILLET_TRITANGENT,
            &mut rebinds,
        )?;
        let mut result = cadio_kernel::blend::fillet_tritangent(
            &body,
            face_a,
            face_b,
            face_c_remove,
            Tolerance::default(),
        )
        .map_err(|error| blend_refusal(error, &[face_a, face_b, face_c_remove]))?;
        cadio_kernel::pcurve::fill_pcurves(&mut result.body);
        let updated = self.apply_body_edit(index, result.body, None, Some(&result.journal))?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Apply a variable-radius or chordal-width rolling-ball fillet to one or more edges in one undo step.
    pub fn fillet_variable_feature(
        &mut self,
        params: &FilletVariableParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET_VARIABLE, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "fillet")?;
        let mut rebinds = Vec::new();
        let mut target_edges = Vec::new();
        if params.edge.is_some() || params.edge_id.is_some() {
            let eid = resolve_single_edge(
                &body,
                params.edge,
                params.edge_id,
                &self.brep_scope,
                &params.id,
                FILLET_VARIABLE,
                &mut rebinds,
            )?;
            target_edges.push(eid);
        }
        if params.edges.is_some() || params.edge_ids.is_some() {
            let extra = resolve_edge_list(
                &body,
                params.edges.as_deref(),
                params.edge_ids.as_deref(),
                None,
                false,
                None,
                &self.brep_scope,
                &params.id,
                FILLET_VARIABLE,
                &mut rebinds,
            )?;
            for eid in extra {
                if !target_edges.contains(&eid) {
                    target_edges.push(eid);
                }
            }
        }
        // The record's chordal_width or law wins; a record written before laws existed states its two radii,
        // and those are a linear law from start to end.
        let law = match params.law.as_ref() {
            Some(FilletRadiusLaw::Linear { r0, r1 }) => cadio_kernel::blend::RadiusLaw::Linear {
                start: *r0,
                end: *r1,
            },
            Some(FilletRadiusLaw::Smooth { r0, r1 }) => cadio_kernel::blend::RadiusLaw::Smooth {
                start: *r0,
                end: *r1,
            },
            Some(FilletRadiusLaw::Table { samples }) => {
                cadio_kernel::blend::RadiusLaw::Table(samples.clone())
            }
            None => cadio_kernel::blend::RadiusLaw::Linear {
                start: params.r0,
                end: params.r1,
            },
        };
        let (body, journal) = if let Some(chordal_width) = params.chordal_width {
            let blended = cadio_kernel::blend::fillet_edges_chordal(
                &body,
                &target_edges,
                chordal_width,
                Tolerance::default(),
            )
            .map_err(|error| blend_refusal(error, &target_edges))?;
            (blended.body, Some(blended.journal))
        } else if params.continuity == Some(BlendContinuityMode::G2) {
            let blended = cadio_kernel::blend::fillet_edges_variable_with_continuity(
                &body,
                &target_edges,
                law.clone(),
                cadio_kernel::blend::BlendContinuity::G2Curvature,
                Tolerance::default(),
            )
            .map_err(|error| blend_refusal(error, &target_edges))?;
            (blended.body, Some(blended.journal))
        } else {
            let result = cadio_kernel::blend::fillet_edges_variable(
                &body,
                &target_edges,
                law.clone(),
                Tolerance::default(),
            )
            .map_err(|error| error.to_string());
            match result {
                Ok(blended) => (blended.body, Some(blended.journal)),
                Err(why) if target_edges.len() == 1 => {
                    let edge_id = target_edges[0];
                    match law {
                        cadio_kernel::blend::RadiusLaw::Linear { start, end }
                        | cadio_kernel::blend::RadiusLaw::Smooth { start, end } => {
                            let blended = cadio_kernel::fillet_variable::fillet_edge_variable(
                                &body,
                                edge_id,
                                start,
                                end,
                                Tolerance::default(),
                            )
                            .map_err(|_| blend_refusal_string(why, &[edge_id]))?;
                            (blended.body, Some(blended.journal))
                        }
                        _ => return Err(blend_refusal_string(why, &[edge_id])),
                    }
                }
                Err(why) => return Err(blend_refusal_string(why, &target_edges)),
            }
        };
        let updated = self.apply_body_edit(index, body, None, journal.as_ref())?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Concatenate NURBS surface patches along `u` into one sheet body in one undo step.
    pub fn concatenate_surfaces_feature(
        &mut self,
        params: &ConcatenateSurfacesParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(CONCATENATE_SURFACES, &params_value)?;
        let surfaces = params
            .patches
            .iter()
            .map(cadio_model::commands::NurbsSurfaceSpec::to_nurbs_surface)
            .collect::<Result<Vec<_>, _>>()?;
        let continuity = if params.continuity == "G2" {
            cadio_kernel::nurbs_ops::Continuity::G2
        } else {
            cadio_kernel::nurbs_ops::Continuity::G1
        };
        let tolerance = Tolerance::default();
        let joined = cadio_kernel::nurbs_ops::concatenate_surfaces_u(
            &surfaces,
            continuity,
            params.tolerance.unwrap_or(tolerance.linear()),
        )
        .map_err(|error| error.to_string())?;
        let body = cadio_kernel::shell::sheet_body_from_surfaces(&[joined], tolerance)?;
        self.push_body_feature(
            body,
            Recipe::new(CONCATENATE_SURFACES, params_value),
            "Concatenated surface",
            params.name.as_deref(),
        )
    }

    /// Fill an N-sided boundary loop with `G1` NURBS patches as one sheet body in one undo step.
    pub fn fill_n_sided_feature(&mut self, params: &FillNSidedParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILL_N_SIDED, &params_value)?;
        let curves = params
            .curves
            .iter()
            .map(cadio_model::commands::NurbsCurveSpec::to_nurbs_curve)
            .collect::<Result<Vec<_>, _>>()?;
        let tangents: Vec<Vector3> = params
            .tangents
            .iter()
            .map(|[x, y, z]| Vector3::new(*x, *y, *z))
            .collect();
        let tolerance = Tolerance::default();
        let patches = cadio_kernel::nurbs_ops::fill_n_sided_patch(
            &curves,
            &tangents,
            params.tolerance.unwrap_or(tolerance.linear()),
        )
        .map_err(|error| error.to_string())?;
        let body = cadio_kernel::shell::sheet_body_from_surfaces(&patches, tolerance)?;
        self.push_body_feature(
            body,
            Recipe::new(FILL_N_SIDED, params_value),
            "N-sided patch",
            params.name.as_deref(),
        )
    }

    /// Read-only tangent-chain propagation query on a feature's body.
    pub fn observe_tangent_chain(
        &self,
        id: &str,
        seed_edge: Option<usize>,
        edge_id: Option<u64>,
        angle_tolerance: Option<f64>,
    ) -> Result<TangentChainObservation, String> {
        if let Some(tol) = angle_tolerance
            && (!tol.is_finite() || tol < 0.0)
        {
            return Err(format!(
                "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
            ));
        }
        let (_, body) = self.feature_body_index(id, "inspect")?;
        let mut ignored_rebinds = Vec::new();
        let seed = resolve_single_edge(
            &body,
            seed_edge,
            edge_id,
            &self.brep_scope,
            id,
            "observe.tangent_chain",
            &mut ignored_rebinds,
        )?;
        let chain = cadio_kernel::blend::propagate_tangent_chain(
            &body,
            seed,
            angle_tolerance.unwrap_or(1e-6),
        );
        let edges = chain
            .iter()
            .filter_map(|eid| body.edges.iter().position(|e| e.id == *eid))
            .collect();
        let edge_ids = chain.into_iter().map(|eid| eid.value()).collect();
        Ok(TangentChainObservation { edges, edge_ids })
    }
}
