//! Native `Part` evaluation support for semantic topology selectors and feature lineage.

use std::collections::BTreeMap;

use cadio_model::commands::{
    BOOLEAN, BooleanParams, CUT, ChamferParams, CutBodiesParams, SHELL, ShellParams,
};
use cadio_model::{
    Body, EdgeSelector, EntityId, FaceSelector, SurfaceDef, Tolerance, TopologyJournal,
};

use super::{Feature, resolve_edge_list, resolve_face_selector};

/// Per-feature accumulated [`TopologyJournal`] tracker for native `Part::build_with_cache`.
#[derive(Default)]
pub(super) struct NativeLineage {
    journals: BTreeMap<String, TopologyJournal>,
}

impl NativeLineage {
    /// Return the accumulated journal for `feature_id`, if any.
    pub(super) fn journal(&self, feature_id: &str) -> Option<&TopologyJournal> {
        self.journals.get(feature_id)
    }

    /// Record lineage for a newly built feature body.
    pub(super) fn record_feature(
        &mut self,
        feature: &Feature,
        identity: &str,
        built: &BTreeMap<String, (Body, u64)>,
        body: &Body,
    ) {
        let mut journal = TopologyJournal::default();
        if matches!(feature.command.as_str(), CUT | BOOLEAN)
            && let Some((parent_id, tool_ids)) =
                boolean_operand_ids(&feature.command, &feature.params)
        {
            let parent_body = built.get(&parent_id).map(|(b, _)| b);
            if let Some(parent_j) = self.journals.get(&parent_id) {
                propagate_ancestor_lineage(&mut journal, parent_j, parent_body, body);
            }
            let allow_fallback = tool_ids.len() == 1;
            let mut combined: std::collections::BTreeSet<EntityId> =
                std::collections::BTreeSet::new();
            for tool_id in &tool_ids {
                let tool_body = built.get(tool_id).map(|(b, _)| b);
                if let Some(tool_j) = self.journals.get(tool_id) {
                    propagate_tool_ancestor_lineage(
                        &mut journal,
                        tool_j,
                        tool_body,
                        parent_body,
                        body,
                    );
                }
                let tool_faces = detect_tool_faces(parent_body, tool_body, body, allow_fallback);
                combined.extend(tool_faces.iter().copied());
                set_tagged_faces(&mut journal, tool_id, &tool_faces);
            }
            let combined_vec: Vec<EntityId> = if combined.is_empty() && !allow_fallback {
                detect_tool_faces(parent_body, None, body, true)
            } else {
                combined.into_iter().collect()
            };
            set_tagged_faces(&mut journal, identity, &combined_vec);
        } else if let Some(target) = native_target_id(feature) {
            let parent_body = built.get(&target).map(|(b, _)| b);
            if let Some(parent_j) = self.journals.get(&target) {
                propagate_ancestor_lineage(&mut journal, parent_j, parent_body, body);
            }
            if identity != target.as_str() {
                let introduced = detect_introduced_faces(parent_body, body);
                set_tagged_faces(&mut journal, identity, &introduced);
            }
        } else {
            let all_faces = body_face_ids(body);
            set_tagged_faces(&mut journal, identity, &all_faces);
        }
        if let Some(target) = &feature.target {
            self.journals.insert(target.clone(), journal.clone());
        }
        self.journals.insert(identity.to_owned(), journal);
    }
}

fn native_target_id(feature: &Feature) -> Option<String> {
    if let Some(target) = &feature.target {
        return Some(target.clone());
    }
    if feature.command == SHELL {
        return serde_json::from_value::<ShellParams>(feature.params.clone())
            .ok()
            .map(|p| p.id);
    }
    None
}

/// Evaluate `doc.chamfer` natively, honoring `selector` or explicit edge addressing.
pub(super) fn eval_native_chamfer(
    target: &Body,
    journal: Option<&TopologyJournal>,
    params: &ChamferParams,
) -> Result<Body, String> {
    let edges = match &params.selector {
        Some(sel) => resolve_native_edge_selector(target, journal, sel)?,
        None => resolve_edge_list(
            target,
            params.edges.as_deref(),
            params.edge_ids.as_deref(),
            params.seed_edge,
            params.tangent_chain,
            params.angle_tolerance,
        )?,
    };
    let default_face_a = |edge_id: EntityId| {
        target
            .index()
            .faces_of_edge(edge_id)
            .iter()
            .copied()
            .min_by_key(|f| f.value())
            .ok_or_else(|| format!("edge {} has no adjacent face for `face_a`", edge_id.value()))
    };
    let result = if let (Some(d_a), Some(d_b)) = (params.distance_a, params.distance_b) {
        let face_a = match params.face_a {
            Some(sel) => resolve_face_selector(target, sel)?,
            None => default_face_a(edges[0])?,
        };
        cadio_kernel::blend::chamfer_edges_asymmetric(
            target,
            &edges,
            face_a,
            d_a,
            d_b,
            Tolerance::default(),
        )
    } else if let Some(angle_deg) = params.angle {
        let face_a = match params.face_a {
            Some(sel) => resolve_face_selector(target, sel)?,
            None => default_face_a(edges[0])?,
        };
        cadio_kernel::blend::chamfer_edges_distance_angle(
            target,
            &edges,
            face_a,
            params.distance,
            angle_deg.to_radians(),
            Tolerance::default(),
        )
    } else {
        cadio_kernel::blend::chamfer_edges(target, &edges, params.distance, Tolerance::default())
    };
    result
        .map(|res| res.body)
        .map_err(|error| error.to_string())
}

/// Evaluate `doc.shell` natively, honoring `selector`, `face_ids`, or `open`.
pub(super) fn eval_native_shell(
    target: &Body,
    journal: Option<&TopologyJournal>,
    params: &ShellParams,
) -> Result<Body, String> {
    if let Some(selector) = &params.selector {
        let open_faces = cadio_kernel::selector::select_faces_required(target, journal, selector)
            .map_err(|e| e.to_string())?;
        cadio_kernel::shell::shell_faces(target, &open_faces, params.wall, Tolerance::default())
            .map_err(|e| e.to_string())
    } else if let Some(face_ids) = &params.face_ids {
        let open_faces: Vec<EntityId> = face_ids.iter().copied().map(EntityId::new).collect();
        cadio_kernel::shell::shell_faces(target, &open_faces, params.wall, Tolerance::default())
            .map_err(|e| e.to_string())
    } else {
        cadio_kernel::shell::shell(target, params, Tolerance::default()).map_err(|e| e.to_string())
    }
}

/// Resolve an optional [`EdgeSelector`] natively against `target` and `journal`.
pub(super) fn resolve_native_edge_selector(
    target: &Body,
    journal: Option<&TopologyJournal>,
    selector: &EdgeSelector,
) -> Result<Vec<EntityId>, String> {
    cadio_kernel::selector::select_edges_required(target, journal, selector)
        .map_err(|e| e.to_string())
}

/// Resolve an optional [`FaceSelector`] natively against `target` and `journal`.
pub(super) fn resolve_native_face_selector(
    target: &Body,
    journal: Option<&TopologyJournal>,
    selector: &FaceSelector,
) -> Result<Vec<EntityId>, String> {
    cadio_kernel::selector::select_faces_required(target, journal, selector)
        .map_err(|e| e.to_string())
}

fn boolean_operand_ids(command: &str, params: &serde_json::Value) -> Option<(String, Vec<String>)> {
    if command == CUT
        && let Ok(cut) = serde_json::from_value::<CutBodiesParams>(params.clone())
    {
        return Some((cut.target, vec![cut.tool]));
    }
    serde_json::from_value::<BooleanParams>(params.clone())
        .ok()
        .map(|b| {
            let mut tools = Vec::with_capacity(1 + b.tools.len());
            tools.push(b.b);
            tools.extend(b.tools);
            (b.a, tools)
        })
}

fn propagate_ancestor_lineage(
    dst: &mut TopologyJournal,
    parent_journal: &TopologyJournal,
    parent_body: Option<&Body>,
    result_body: &Body,
) {
    let tol = result_body.tolerance.linear().max(1e-4);
    let result_ids: std::collections::BTreeSet<EntityId> =
        body_face_ids(result_body).into_iter().collect();
    for feature_id in parent_journal.feature_ids() {
        let Some(prev_ids) = parent_journal.surviving_descendants(feature_id) else {
            continue;
        };
        let mut next_ids: Vec<EntityId> = Vec::new();
        if let Some(parent) = parent_body {
            let prev_set: std::collections::BTreeSet<EntityId> = prev_ids.iter().copied().collect();
            let ancestor_surfaces: Vec<&SurfaceDef> = parent
                .shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .filter(|f| prev_set.contains(&f.id))
                .filter_map(|f| parent.surface(f.surface))
                .collect();
            for face in result_body.shells.iter().flat_map(|s| s.faces.iter()) {
                let matches_ancestor = prev_set.contains(&face.id)
                    || result_body.surface(face.surface).is_some_and(|surf| {
                        ancestor_surfaces
                            .iter()
                            .any(|anc| surfaces_coincide(surf, anc, tol))
                    });
                if matches_ancestor && !next_ids.contains(&face.id) {
                    next_ids.push(face.id);
                }
            }
        } else {
            for id in prev_ids {
                if result_ids.contains(&id) && !next_ids.contains(&id) {
                    next_ids.push(id);
                }
            }
        }
        dst.set_feature_origins(feature_id, next_ids);
    }
}

fn propagate_tool_ancestor_lineage(
    dst: &mut TopologyJournal,
    tool_journal: &TopologyJournal,
    tool_body: Option<&Body>,
    parent_body: Option<&Body>,
    result_body: &Body,
) {
    let Some(tool) = tool_body else {
        return;
    };
    let tol = result_body.tolerance.linear().max(1e-4);
    let parent_surfaces: Vec<&SurfaceDef> = parent_body
        .map(|p| {
            p.shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .filter_map(|f| p.surface(f.surface))
                .collect()
        })
        .unwrap_or_default();
    let feature_ids: Vec<String> = tool_journal.feature_ids().map(str::to_owned).collect();
    for feature_id in feature_ids {
        let Some(prev_ids) = tool_journal.surviving_descendants(&feature_id) else {
            continue;
        };
        let prev_set: std::collections::BTreeSet<EntityId> = prev_ids.iter().copied().collect();
        let ancestor_surfaces: Vec<&SurfaceDef> = tool
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .filter(|f| prev_set.contains(&f.id))
            .filter_map(|f| tool.surface(f.surface))
            .collect();
        let mut merged: Vec<EntityId> = dst.surviving_descendants(&feature_id).unwrap_or_default();
        for face in result_body.shells.iter().flat_map(|s| s.faces.iter()) {
            let Some(surf) = result_body.surface(face.surface) else {
                continue;
            };
            let on_ancestor = ancestor_surfaces
                .iter()
                .any(|anc| surfaces_coincide(surf, anc, tol));
            let on_parent = parent_surfaces
                .iter()
                .any(|p| surfaces_coincide(surf, p, tol));
            if on_ancestor && !on_parent && !merged.contains(&face.id) {
                merged.push(face.id);
            }
        }
        dst.set_feature_origins(&feature_id, merged);
    }
}

fn body_face_ids(body: &Body) -> Vec<EntityId> {
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter().map(|f| f.id))
        .collect()
}

fn set_tagged_faces(journal: &mut TopologyJournal, feature_id: &str, ids: &[EntityId]) {
    journal.set_feature_origins(feature_id, ids.iter().copied());
    if let Some((_, leaf)) = feature_id.rsplit_once('/')
        && !leaf.is_empty()
    {
        journal.set_feature_origins(leaf, ids.iter().copied());
    }
}

fn detect_tool_faces(
    parent: Option<&Body>,
    tool: Option<&Body>,
    result: &Body,
    allow_fallback: bool,
) -> Vec<EntityId> {
    let tol = result.tolerance.linear().max(1e-4);
    let parent_surfaces: Vec<&SurfaceDef> = parent
        .map(|p| {
            p.shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .filter_map(|f| p.surface(f.surface))
                .collect()
        })
        .unwrap_or_default();
    if let Some(tool_body) = tool {
        let tool_surfaces: Vec<&SurfaceDef> = tool_body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .filter_map(|f| tool_body.surface(f.surface))
            .collect();
        let matched: Vec<EntityId> = result
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .filter(|face| {
                let Some(surf) = result.surface(face.surface) else {
                    return false;
                };
                let on_tool = tool_surfaces
                    .iter()
                    .any(|t| surfaces_coincide(surf, t, tol));
                let on_parent = parent_surfaces
                    .iter()
                    .any(|p| surfaces_coincide(surf, p, tol));
                on_tool && !on_parent
            })
            .map(|face| face.id)
            .collect();
        if !matched.is_empty() || !allow_fallback {
            return matched;
        }
    }
    if !allow_fallback {
        return Vec::new();
    }
    let parent_ids: std::collections::BTreeSet<EntityId> = parent
        .map(|p| body_face_ids(p).into_iter().collect())
        .unwrap_or_default();
    result
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter(|face| !parent_ids.contains(&face.id))
        .map(|face| face.id)
        .collect()
}

fn detect_introduced_faces(parent: Option<&Body>, result: &Body) -> Vec<EntityId> {
    let Some(parent) = parent else {
        return body_face_ids(result);
    };
    let tol = result.tolerance.linear().max(1e-4);
    let parent_ids: std::collections::BTreeSet<EntityId> =
        body_face_ids(parent).into_iter().collect();
    let parent_surfaces: Vec<&SurfaceDef> = parent
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter_map(|f| parent.surface(f.surface))
        .collect();
    result
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter(|face| match result.surface(face.surface) {
            Some(SurfaceDef::Nurbs(_)) | None => !parent_ids.contains(&face.id),
            Some(surf) => !parent_surfaces
                .iter()
                .any(|p| surfaces_coincide(surf, p, tol)),
        })
        .map(|face| face.id)
        .collect()
}

fn surfaces_coincide(a: &SurfaceDef, b: &SurfaceDef, tol: f64) -> bool {
    match (a, b) {
        (
            SurfaceDef::Cylinder {
                origin: oa,
                axis: aa,
                radius: ra,
            },
            SurfaceDef::Cylinder {
                origin: ob,
                axis: ab,
                radius: rb,
            },
        ) => {
            if (ra - rb).abs() > tol {
                return false;
            }
            let (Some(na), Some(nb)) = (aa.normalized(), ab.normalized()) else {
                return false;
            };
            if na.dot(nb).abs() < 1.0 - 1e-4 {
                return false;
            }
            let delta = *ob - *oa;
            (delta - na * delta.dot(na)).length() <= tol
        }
        (
            SurfaceDef::Plane {
                origin: oa,
                normal: na,
            },
            SurfaceDef::Plane {
                origin: ob,
                normal: nb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (na.normalized(), nb.normalized()) else {
                return false;
            };
            ua.dot(ub).abs() >= 1.0 - 1e-4 && ((*ob - *oa).dot(ua)).abs() <= tol
        }
        (
            SurfaceDef::Sphere {
                centre: ca,
                radius: ra,
            },
            SurfaceDef::Sphere {
                centre: cb,
                radius: rb,
            },
        ) => (ra - rb).abs() <= tol && ca.distance(*cb) <= tol,
        (
            SurfaceDef::Cone {
                apex: aa,
                axis: axa,
                slope: sa,
            },
            SurfaceDef::Cone {
                apex: ab,
                axis: axb,
                slope: sb,
            },
        ) => {
            if (sa - sb).abs() > 1e-4 || aa.distance(*ab) > tol {
                return false;
            }
            let (Some(na), Some(nb)) = (axa.normalized(), axb.normalized()) else {
                return false;
            };
            na.dot(nb).abs() >= 1.0 - 1e-4
        }
        (
            SurfaceDef::Torus {
                centre: ca,
                axis: axa,
                major_radius: ma,
                minor_radius: mia,
            },
            SurfaceDef::Torus {
                centre: cb,
                axis: axb,
                major_radius: mb,
                minor_radius: mib,
            },
        ) => {
            if (ma - mb).abs() > tol || (mia - mib).abs() > tol || ca.distance(*cb) > tol {
                return false;
            }
            let (Some(na), Some(nb)) = (axa.normalized(), axb.normalized()) else {
                return false;
            };
            na.dot(nb).abs() >= 1.0 - 1e-4
        }
        _ => false,
    }
}
