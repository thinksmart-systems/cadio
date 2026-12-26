//! Wave 23 M4 modeling operations: construction datums, general edge blends,
//! variable-radius fillets, face drafting, 3D curve sweeps, and multi-section lofts.

mod blend;
mod sweep_loft;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use cadio_model::commands::{
    DATUM_AXIS, DATUM_PLANE, DatumAxisParams, DatumPlaneParams, DirectionRef, PlaneRef,
    validate_record,
};
use cadio_model::{Body, EntityId, Plane, Point3, Vector3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Feature, Placement, Recipe, Session};

pub(super) use sweep_loft::{
    build_extrude_to_limit_standalone, build_loft_standalone, build_sweep_standalone,
    build_sweep_standalone_with_spine,
};

/// Resolved non-solid construction datum geometry stored on a [`Feature`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DatumGeometry {
    Plane {
        origin: [f64; 3],
        normal: [f64; 3],
        x_axis: [f64; 3],
    },
    Axis {
        origin: [f64; 3],
        direction: [f64; 3],
    },
}

/// Summary returned by read-only `observe.tangent_chain`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TangentChainObservation {
    pub edges: Vec<usize>,
    pub edge_ids: Vec<u64>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_edge_list(
    body: &Body,
    edges: Option<&[usize]>,
    edge_ids: Option<&[u64]>,
    seed_edge: Option<usize>,
    tangent_chain: bool,
    angle_tolerance: Option<f64>,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<Vec<EntityId>, String> {
    if let Some(tol) = angle_tolerance
        && (!tol.is_finite() || tol < 0.0)
    {
        return Err(format!(
            "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
        ));
    }
    let mut seeds = Vec::new();
    if let Some(ids) = edge_ids {
        for &raw in ids {
            let id = brep_scope
                .edit_target(
                    feature_id,
                    EntityId::new(raw),
                    super::brep_scope::EntityCategory::Edge,
                    body,
                    consumer_feature,
                    rebinds,
                )?
                .ok_or_else(|| format!("edge id {raw} does not exist on target body"))?;
            if !seeds.contains(&id) {
                seeds.push(id);
            }
        }
    }
    if let Some(indices) = edges {
        for &idx in indices {
            let edge = body.edges.get(idx).ok_or_else(|| {
                format!("edge index {idx} out of range ({} edges)", body.edges.len())
            })?;
            if !seeds.contains(&edge.id) {
                seeds.push(edge.id);
            }
        }
    }
    if let Some(seed_idx) = seed_edge {
        let edge = body.edges.get(seed_idx).ok_or_else(|| {
            format!(
                "seed_edge index {seed_idx} out of range ({} edges)",
                body.edges.len()
            )
        })?;
        if !seeds.contains(&edge.id) {
            seeds.push(edge.id);
        }
    }
    if seeds.is_empty() {
        return Err("no edges selected".to_owned());
    }
    if !tangent_chain {
        return Ok(seeds);
    }
    let tol = angle_tolerance.unwrap_or(1e-6);
    let mut expanded = Vec::new();
    for seed in seeds {
        for eid in cadio_kernel::blend::propagate_tangent_chain(body, seed, tol) {
            if !expanded.contains(&eid) {
                expanded.push(eid);
            }
        }
    }
    Ok(expanded)
}

pub(super) fn resolve_single_edge(
    body: &Body,
    edge: Option<usize>,
    edge_id: Option<u64>,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<EntityId, String> {
    if let Some(raw) = edge_id {
        return brep_scope
            .edit_target(
                feature_id,
                EntityId::new(raw),
                super::brep_scope::EntityCategory::Edge,
                body,
                consumer_feature,
                rebinds,
            )?
            .ok_or_else(|| format!("edge id {raw} does not exist on target body"));
    }
    if let Some(idx) = edge {
        return body
            .edges
            .get(idx)
            .map(|e| e.id)
            .ok_or_else(|| format!("edge index {idx} out of range ({} edges)", body.edges.len()));
    }
    Err("edge selector names neither `edge` index nor `edge_id`".to_owned())
}

pub(super) fn resolve_face_list(
    body: &Body,
    faces: &[usize],
    face_ids: Option<&[u64]>,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<Vec<EntityId>, String> {
    let all_faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    let mut resolved = Vec::new();
    if let Some(ids) = face_ids {
        for &raw in ids {
            let id = brep_scope
                .edit_target(
                    feature_id,
                    EntityId::new(raw),
                    super::brep_scope::EntityCategory::Face,
                    body,
                    consumer_feature,
                    rebinds,
                )?
                .ok_or_else(|| format!("face id {raw} does not exist on target body"))?;
            if !resolved.contains(&id) {
                resolved.push(id);
            }
        }
    }
    for &idx in faces {
        let face = all_faces
            .get(idx)
            .ok_or_else(|| format!("face index {idx} out of range ({} faces)", all_faces.len()))?;
        if !resolved.contains(&face.id) {
            resolved.push(face.id);
        }
    }
    if resolved.is_empty() {
        return Err("no faces selected".to_owned());
    }
    Ok(resolved)
}

/// A plane lookup returns the identity to keep for rebuilds as well as the frame.
pub(super) type DatumPlanes<'a> = BTreeMap<&'a str, (&'a str, Plane)>;

pub(super) fn datum_name(command: &str, id: &str, name: Option<&str>) -> String {
    name.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let kind = if command == DATUM_PLANE {
                "plane"
            } else {
                "axis"
            };
            format!("Datum {kind} {id}")
        })
}

pub(super) fn resolve_plane_in_maps(
    datum_planes: &DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    word: Option<&str>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Plane, String> {
    let Some(name) = word else {
        return Ok(Plane::xy());
    };
    if let Some((_, plane)) = datum_planes.get(name) {
        return Ok(*plane);
    }
    if let Some(is_plane) = unavailable_datums.get(name) {
        if *is_plane {
            return Err(format!("datum plane `{name}` is suppressed or rolled back"));
        }
        return Err(format!("`{name}` is a datum axis, not a plane"));
    }
    if datum_axes.contains_key(name) {
        return Err(format!("`{name}` is a datum axis, not a plane"));
    }
    cadio_model::commands::plane(Some(name))
}

pub(super) fn resolve_plane_ref_in_maps(
    datum_planes: &DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
    plane_ref: &PlaneRef,
    scale: f64,
) -> Result<Plane, String> {
    match plane_ref {
        PlaneRef::Named(name) => resolve_plane_in_maps(
            datum_planes,
            datum_axes,
            Some(name.as_str()),
            unavailable_datums,
        ),
        PlaneRef::Explicit(explicit) => {
            let origin = Point3::new(
                explicit.origin[0] * scale,
                explicit.origin[1] * scale,
                explicit.origin[2] * scale,
            );
            let normal = Vector3::new(explicit.normal[0], explicit.normal[1], explicit.normal[2])
                .normalized()
                .ok_or_else(|| "plane normal must be finite and non-zero".to_owned())?;
            let x_axis = explicit
                .x_axis
                .map(|[x, y, z]| Vector3::new(x, y, z))
                .unwrap_or_else(|| {
                    let helper = if normal.x.abs() < 0.9 {
                        Vector3::new(1.0, 0.0, 0.0)
                    } else {
                        Vector3::new(0.0, 1.0, 0.0)
                    };
                    normal.cross(helper)
                });
            Ok(Plane::new(origin, normal, x_axis))
        }
    }
}

pub(super) fn resolve_direction_ref_in_maps(
    datum_planes: &DatumPlanes<'_>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
    dir_ref: &DirectionRef,
) -> Result<Vector3, String> {
    match dir_ref {
        DirectionRef::Vector(vec) => Vector3::new(vec[0], vec[1], vec[2])
            .normalized()
            .ok_or_else(|| "direction vector must be finite and non-zero".to_owned()),
        DirectionRef::Named(name) => {
            if let Some((_, dir)) = datum_axes.get(name.as_str()) {
                return Vector3::new(dir[0], dir[1], dir[2])
                    .normalized()
                    .ok_or_else(|| format!("datum axis `{name}` has zero direction"));
            }
            if let Some((_, plane)) = datum_planes.get(name.as_str()) {
                return plane
                    .normal
                    .normalized()
                    .ok_or_else(|| format!("datum plane `{name}` has zero normal"));
            }
            if unavailable_datums.contains_key(name.as_str()) {
                return Err(format!("datum `{name}` is suppressed or rolled back"));
            }
            match name.as_str() {
                "x" | "X" => Ok(Vector3::new(1.0, 0.0, 0.0)),
                "y" | "Y" => Ok(Vector3::new(0.0, 1.0, 0.0)),
                "z" | "Z" => Ok(Vector3::new(0.0, 0.0, 1.0)),
                other => Err(format!(
                    "`{other}` is not a direction or datum axis; write x, y, z, or a datum name"
                )),
            }
        }
    }
}

impl Session {
    /// Collect active (computed, non-suppressed) construction datum planes keyed by ID and name.
    pub(super) fn datum_planes_map(&self) -> DatumPlanes<'_> {
        let mut map = BTreeMap::new();
        // A display name cannot replace a stable ID, even during suppression.
        let ids: std::collections::BTreeSet<_> = self
            .document
            .features
            .iter()
            .filter(|f| matches!(f.datum, Some(DatumGeometry::Plane { .. })))
            .map(|f| f.id.as_str())
            .collect();
        for feature in self.computed_features() {
            if feature.suppressed {
                continue;
            }
            if let Some(DatumGeometry::Plane {
                origin,
                normal,
                x_axis,
            }) = feature.datum
            {
                let plane = Plane::new(
                    Point3::new(origin[0], origin[1], origin[2]),
                    Vector3::new(normal[0], normal[1], normal[2]),
                    Vector3::new(x_axis[0], x_axis[1], x_axis[2]),
                );
                let entry = (feature.id.as_str(), plane);
                map.insert(feature.id.as_str(), entry);
                if !ids.contains(feature.name.as_str()) {
                    map.insert(feature.name.as_str(), entry);
                }
            }
        }
        map
    }

    /// Resolve a standard plane word (`xy`/`xz`/`yz`) or active construction datum plane by ID/name.
    ///
    /// Returns `None` if an explicit plane name cannot be resolved (never silently falls back to XY).
    pub(crate) fn resolve_plane_frame(&self, word: Option<&str>) -> Option<Plane> {
        let Some(raw) = word.map(str::trim).filter(|s| !s.is_empty()) else {
            return Some(Plane::xy());
        };
        if let Ok(standard) = cadio_model::commands::plane(Some(raw)) {
            return Some(standard);
        }
        self.datum_planes_map().get(raw).map(|(_, plane)| *plane)
    }

    /// Collect active (computed, non-suppressed) construction datum axes keyed by ID and name.
    pub(super) fn datum_axes_map(&self) -> BTreeMap<String, ([f64; 3], [f64; 3])> {
        let mut map = BTreeMap::new();
        for feature in self.computed_features() {
            if feature.suppressed {
                continue;
            }
            if let Some(DatumGeometry::Axis { origin, direction }) = feature.datum {
                map.insert(feature.id.clone(), (origin, direction));
                map.insert(feature.name.clone(), (origin, direction));
            }
        }
        map
    }

    /// Track datum names that exist in the document but are currently suppressed or rolled back.
    pub(super) fn unavailable_datums_map(&self) -> BTreeMap<String, bool> {
        let computed = self.rollback();
        let mut map = BTreeMap::new();
        for (idx, feature) in self.document.features.iter().enumerate() {
            if !feature.suppressed && idx < computed {
                continue;
            }
            if let Some(datum) = &feature.datum {
                let is_plane = matches!(datum, DatumGeometry::Plane { .. });
                map.insert(feature.id.clone(), is_plane);
                map.insert(feature.name.clone(), is_plane);
            }
        }
        map
    }

    /// Sorted unique active datum plane names for UI selectors.
    pub fn active_datum_plane_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for feature in self.computed_features() {
            if !feature.suppressed
                && matches!(feature.datum, Some(DatumGeometry::Plane { .. }))
                && !names.contains(&feature.name)
            {
                names.push(feature.name.clone());
            }
        }
        names
    }

    /// Sorted unique active datum axis/plane direction names for UI selectors.
    pub fn active_datum_direction_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for feature in self.computed_features() {
            if !feature.suppressed && feature.datum.is_some() && !names.contains(&feature.name) {
                names.push(feature.name.clone());
            }
        }
        names
    }

    /// Shared datum-aware plane word lookup (`xy`, `xz`, `yz`, or active datum plane ID/name).
    pub fn resolve_plane_word(&self, word: Option<&str>) -> Result<Plane, String> {
        let planes = self.datum_planes_map();
        let axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        resolve_plane_in_maps(&planes, &axes, word, &unavailable)
    }

    /// Shared datum-aware [`PlaneRef`] resolver.
    pub fn resolve_plane_ref(
        &self,
        plane_ref: &PlaneRef,
        unit: Option<&str>,
    ) -> Result<Plane, String> {
        let planes = self.datum_planes_map();
        let axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        let scale = self.unit().length_scale_from(unit)?;
        resolve_plane_ref_in_maps(&planes, &axes, &unavailable, plane_ref, scale)
    }

    /// Shared datum-aware [`DirectionRef`] resolver (`x`, `y`, `z`, datum axis, datum plane normal, or vector).
    pub fn resolve_direction_ref(&self, dir_ref: &DirectionRef) -> Result<Vector3, String> {
        let planes = self.datum_planes_map();
        let axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        resolve_direction_ref_in_maps(&planes, &axes, &unavailable, dir_ref)
    }

    /// Resolve a [`cadio_model::commands::MirrorParams`] plane using active construction datums.
    pub fn resolve_mirror_plane_with_datums(
        &self,
        params: &cadio_model::commands::MirrorParams,
    ) -> Result<Plane, String> {
        let mut validation_val = serde_json::to_value(params).map_err(|error| error.to_string())?;
        let datum_planes = self.datum_planes_map();
        if let Some(plane_name) = params.plane.as_deref()
            && datum_planes.contains_key(plane_name)
            && let Some(obj) = validation_val.as_object_mut()
        {
            obj.remove("plane");
        }
        validate_record(cadio_model::commands::MIRROR, &validation_val)?;
        let base = self.resolve_plane_word(params.plane.as_deref())?;
        let scale = self.unit().length_scale_from(params.unit.as_deref())?;
        let origin = params
            .origin
            .map(|[x, y, z]| Point3::new(x * scale, y * scale, z * scale))
            .unwrap_or(base.origin);
        let normal = params
            .normal
            .map(|[x, y, z]| Vector3::new(x, y, z))
            .unwrap_or(base.normal);
        if !origin.x.is_finite() || !origin.y.is_finite() || !origin.z.is_finite() {
            return Err("mirror plane origin must have finite coordinates".to_owned());
        }
        let unit_normal = normal
            .normalized()
            .ok_or_else(|| "mirror plane normal must be finite and non-zero".to_owned())?;
        Ok(Plane::new(origin, unit_normal, base.x_axis))
    }

    /// Create a named non-solid construction datum plane in one undoable step.
    pub fn create_datum_plane(&mut self, params: DatumPlaneParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(&params).map_err(|e| e.to_string())?;
        validate_record(DATUM_PLANE, &params_value)?;
        let scale = self.unit().length_scale_from(params.unit.as_deref())?;
        let base = self.resolve_plane_word(params.plane.as_deref())?;
        let normal = params
            .normal
            .map(|[x, y, z]| Vector3::new(x, y, z))
            .unwrap_or(base.normal)
            .normalized()
            .ok_or_else(|| "datum plane normal must be finite and non-zero".to_owned())?;
        let x_axis = params
            .x_axis
            .map(|[x, y, z]| Vector3::new(x, y, z))
            .unwrap_or(base.x_axis);
        let base_origin = params
            .origin
            .map(|[x, y, z]| Point3::new(x * scale, y * scale, z * scale))
            .unwrap_or(base.origin);
        let origin = base_origin + normal * (params.offset * scale);
        let plane = Plane::new(origin, normal, x_axis);
        let datum = DatumGeometry::Plane {
            origin: [plane.origin.x, plane.origin.y, plane.origin.z],
            normal: [plane.normal.x, plane.normal.y, plane.normal.z],
            x_axis: [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z],
        };
        let recipe = Recipe::new(DATUM_PLANE, params_value);
        self.checkpoint();
        let id = self.take_id();
        let name = datum_name(DATUM_PLANE, &id, params.name.as_deref());
        self.document.features.push(Feature {
            id,
            name,
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: Some(datum),
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| "the datum plane vanished".to_owned())
    }

    /// Create a named non-solid construction datum axis in one undoable step.
    pub fn create_datum_axis(&mut self, params: DatumAxisParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(&params).map_err(|e| e.to_string())?;
        validate_record(DATUM_AXIS, &params_value)?;
        let scale = self.unit().length_scale_from(params.unit.as_deref())?;
        let axes = self.datum_axes_map();
        let planes = self.datum_planes_map();
        let unavailable = self.unavailable_datums_map();
        let (default_origin, default_dir) = if let Some(axis_name) = params.axis.as_deref() {
            if let Some((orig, dir)) = axes.get(axis_name) {
                (*orig, *dir)
            } else if let Some((_, plane)) = planes.get(axis_name) {
                (
                    [plane.origin.x, plane.origin.y, plane.origin.z],
                    [plane.normal.x, plane.normal.y, plane.normal.z],
                )
            } else if unavailable.contains_key(axis_name) {
                return Err(format!("datum `{axis_name}` is suppressed or rolled back"));
            } else {
                match axis_name {
                    "x" | "X" => ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                    "y" | "Y" => ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                    "z" | "Z" => ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                    other => {
                        return Err(format!(
                            "`{other}` is not a datum axis or plane; write x, y, z, or a datum name"
                        ));
                    }
                }
            }
        } else {
            ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        };
        let origin = params
            .origin
            .map(|[x, y, z]| [x * scale, y * scale, z * scale])
            .unwrap_or(default_origin);
        let raw_dir = params.direction.unwrap_or(default_dir);
        let unit_dir = Vector3::new(raw_dir[0], raw_dir[1], raw_dir[2])
            .normalized()
            .ok_or_else(|| "datum axis direction must be finite and non-zero".to_owned())?;
        let datum = DatumGeometry::Axis {
            origin,
            direction: [unit_dir.x, unit_dir.y, unit_dir.z],
        };
        let recipe = Recipe::new(DATUM_AXIS, params_value);
        self.checkpoint();
        let id = self.take_id();
        let name = datum_name(DATUM_AXIS, &id, params.name.as_deref());
        self.document.features.push(Feature {
            id,
            name,
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: Some(datum),
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| "the datum axis vanished".to_owned())
    }

    pub(super) fn feature_body_index(&self, id: &str, verb: &str) -> Result<(usize, Body), String> {
        let resolved_id = self.resolve_feature_alias(id);
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let feature = &self.document.features[index];
        let body = feature.body.as_ref().ok_or_else(|| {
            if feature.datum.is_some() {
                format!("`{id}` is a construction datum and has no solid body to {verb}")
            } else {
                format!("`{id}` has no solid body to {verb}")
            }
        })?;
        Ok((index, (**body).clone()))
    }
}

impl Session {
    /// Selected edges on `id` against `body.edges()` (any edge type, in pick order).
    pub fn selected_body_edges(&self, id: &str) -> Vec<usize> {
        let Some(feature) = self.document.features.iter().find(|f| f.id == id) else {
            return Vec::new();
        };
        let Some(body) = feature.body.as_ref() else {
            return Vec::new();
        };
        let mut indices = Vec::new();
        for pick in self.view.selection().picks() {
            if pick.entity.to_string() != id || pick.kind != cadio_viewer::PickKind::Edge {
                continue;
            }
            if pick.index < body.edges.len() && !indices.contains(&pick.index) {
                indices.push(pick.index);
            }
        }
        indices
    }

    /// Selected faces on `id` against `body.faces()` (in pick order).
    pub fn selected_body_faces(&self, id: &str) -> Vec<usize> {
        let Some(feature) = self.document.features.iter().find(|f| f.id == id) else {
            return Vec::new();
        };
        let Some(body) = feature.body.as_ref() else {
            return Vec::new();
        };
        let face_count = body.face_count();
        let mut indices = Vec::new();
        for pick in self.view.selection().picks() {
            if pick.entity.to_string() != id || pick.kind != cadio_viewer::PickKind::Face {
                continue;
            }
            if pick.index < face_count && !indices.contains(&pick.index) {
                indices.push(pick.index);
            }
        }
        indices
    }
}
