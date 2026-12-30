use super::*;

impl Session {
    pub fn view(&self) -> &ViewState {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut ViewState {
        &mut self.view
    }

    /// What the drawn scene depends on: the bodies and where they sit, the preview being dragged,
    /// and display-only isolate/explode state.
    pub(crate) fn scene_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.clash_model_key_into(&mut hasher);
        self.pending
            .as_ref()
            .map(|pending| pending.recipe.params.to_string())
            .hash(&mut hasher);
        self.view.isolated.hash(&mut hasher);
        let explode = if self.view.explode == 0.0 {
            0.0_f32
        } else {
            self.view.explode
        };
        explode.to_bits().hash(&mut hasher);
        hasher.finish()
    }

    /// Hash of the model features, placements, bodies, and rollback (independent of display-only
    /// isolate/explode/camera) for detecting when model edits resolve or introduce clashes.
    pub(super) fn clash_model_key(&self) -> u64 {
        use std::hash::Hasher;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.clash_model_key_into(&mut hasher);
        hasher.finish()
    }

    fn clash_model_key_into(&self, hasher: &mut std::collections::hash_map::DefaultHasher) {
        use std::hash::Hash;
        self.document.features.len().hash(hasher);
        for feature in &self.document.features {
            feature.id.hash(hasher);
            feature.suppressed.hash(hasher);
            feature.hidden.hash(hasher);
            feature.geometry.hash(hasher);
            feature.occurrence_definition().hash(hasher);
            feature.placement.x.to_bits().hash(hasher);
            feature.placement.y.to_bits().hash(hasher);
            feature.placement.z.to_bits().hash(hasher);
            feature.placement.spin.to_bits().hash(hasher);
            feature.placement.tilt.to_bits().hash(hasher);
            feature.placement.roll.to_bits().hash(hasher);
            // A rebuilt body is a different allocation, which is what `Arc::as_ptr` says.
            feature
                .body
                .as_ref()
                .map(|body| std::sync::Arc::as_ptr(body) as usize)
                .hash(hasher);
        }
        self.rollback().hash(hasher);
    }

    /// Exact B-Rep measurement summary for the active selection.
    pub fn measure_selection(&self) -> measure::MeasureReport {
        measure::measure_selection(self)
    }

    /// World centroid and outward normal of the explicit or first selected planar face.
    pub fn selected_planar_face(
        &self,
        explicit: Option<(&str, usize)>,
    ) -> Option<measure::PlanarFaceFrame> {
        measure::selected_planar_face(self, explicit)
    }

    /// Classify the selected planar face as a cardinal sketch host plane, or refuse tilted faces.
    pub fn selected_planar_face_target(&self) -> Result<Option<measure::SketchFaceTarget>, String> {
        measure::selected_planar_face_target(self)
    }

    /// The world box the viewport has to show: every visible body, plus the feature
    /// being built, which is on screen and therefore has to be framed too.
    pub fn scene_bounds(&self) -> Option<cadio_viewer::Bounds> {
        if self.large_assembly_streaming_active() {
            return self.streaming_world_bounds();
        }
        let mut bounds: Option<cadio_viewer::Bounds> = None;
        for entity in self.scene().into_iter().filter(|entity| entity.visible) {
            if let Some(entity_bounds) = entity.bounds() {
                bounds = Some(match bounds {
                    None => entity_bounds,
                    Some(current) => current.union(entity_bounds),
                });
            }
        }
        bounds
    }

    /// Axis-aligned world bounds of one visible scene entity by feature ID.
    pub fn entity_bounds(&self, id: &str) -> Option<cadio_viewer::Bounds> {
        if self.large_assembly_streaming_active() {
            return self.streaming_entity_bounds(id);
        }
        self.scene()
            .into_iter()
            .find(|entity| entity.visible && entity.id.to_string() == id)
            .and_then(|entity| entity.bounds())
    }

    /// An assembly definition stays addressable in the tree while its
    /// instances are on screen. Pixel picking still requires visible geometry.
    pub(super) fn select_by_id(&self, id: &str) -> Option<Pick> {
        self.computed_features()
            .iter()
            .find(|f| f.id == id && f.geometry && !f.suppressed)
            .map(|f| Pick::entity(cadio_viewer::EntityId::new(&f.id)))
    }

    /// Preselection and keyboard cycling address visible bodies.
    pub fn pick_entity(&self, id: &str) -> Option<cadio_viewer::Pick> {
        if self.large_assembly_streaming_active() {
            return self.streaming_pick_entity(id);
        }
        self.scene()
            .into_iter()
            .find(|entity| {
                entity.visible
                    && entity.id.to_string() == id
                    && !(entity.faces.is_empty()
                        && entity.edges.is_empty()
                        && entity.bands.is_empty())
            })
            .map(|entity| Pick::entity(entity.id))
    }

    /// What is under a point in the viewport, in viewport pixels.
    ///
    /// The scene, the camera and the filter all come from the session, so a
    /// pointer position means the same thing to a click and to an agent asking
    /// what is under it.
    pub fn pick_at(&self, x: f32, y: f32) -> Option<Pick> {
        if self.large_assembly_streaming_active() {
            return self.streaming_pick_at(x, y, PICK_TOLERANCE);
        }
        let scene = self.scene();
        resolve_pick_with_section(
            &scene,
            &self.view.camera,
            self.view.viewport,
            cadio_viewer::Point2::new(x, y),
            self.view.selection.filter(),
            PICK_TOLERANCE,
            self.view.section.clip_plane_equation(),
        )
    }

    fn resolve_marquee_mode(
        x0: f32,
        x1: f32,
        mode: Option<cadio_viewer::MarqueeMode>,
    ) -> cadio_viewer::MarqueeMode {
        mode.unwrap_or(if x1 >= x0 {
            cadio_viewer::MarqueeMode::Window
        } else {
            cadio_viewer::MarqueeMode::Crossing
        })
    }

    /// Resolve every visible face or edge matched by the viewport marquee rectangle
    /// from `(x0, y0)` to `(x1, y1)`. When `mode` is omitted, left-to-right implies
    /// [`cadio_viewer::MarqueeMode::Window`] and right-to-left implies
    /// [`cadio_viewer::MarqueeMode::Crossing`].
    pub fn pick_rect(
        &self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        mode: Option<cadio_viewer::MarqueeMode>,
    ) -> Vec<Pick> {
        let resolved = Self::resolve_marquee_mode(x0, x1, mode);
        let scene = self.scene();
        pick_rect_with_section(
            &scene,
            &self.view.camera,
            self.view.viewport,
            cadio_viewer::Point2::new(x0, y0),
            cadio_viewer::Point2::new(x1, y1),
            resolved,
            self.view.selection.filter(),
            self.view.section.clip_plane_equation(),
        )
    }

    /// Apply a viewport marquee selection (`Window` when `x1 >= x0`, `Crossing` when `x1 < x0`).
    pub fn box_select(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        mode: Option<cadio_viewer::MarqueeMode>,
        additive: bool,
    ) -> (cadio_viewer::MarqueeMode, usize) {
        let resolved = Self::resolve_marquee_mode(x0, x1, mode);
        let hits = self.pick_rect(x0, y0, x1, y1, Some(resolved));
        self.view.selection_mut().apply_box(hits, additive);
        (resolved, self.view.selection().picks().len())
    }

    /// Put one face under the pointer, by identity rather than by position.
    ///
    /// The GPU's identity pass names an entity and a face; this is where that answer becomes a
    /// selection. The depth is left at zero because nothing here sorts by it: the pass already
    /// decided what is in front.
    pub fn select_face(&mut self, entity: &str, index: usize) {
        let pick = cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(entity),
            kind: cadio_viewer::PickKind::Face,
            index,
            depth: 0.0,
        };
        let selection = self.view_mut().selection_mut();
        selection.hover(Some(pick));
    }

    /// Which of a body's vertical edges are selected, as indices into the list the fillet
    /// takes — the same list a pick resolves through.
    ///
    /// `None` when nothing of that body is selected as an edge, which is the case the panel
    /// reads as "fillet them all".
    pub fn selected_vertical_edges(&self, id: &str) -> Option<Vec<usize>> {
        let feature = self.document.features.iter().find(|f| f.id == id)?;
        let body = feature.body.as_ref()?;
        let vertical = cadio_kernel::fillet::vertical_edges(body);
        let mut picked: Vec<usize> = Vec::new();
        for pick in self.view.selection().picks() {
            if pick.entity.to_string() != id {
                continue;
            }
            if pick.kind != cadio_viewer::PickKind::Edge {
                continue;
            }
            let Some(edge) = body.edges.get(pick.index) else {
                continue;
            };
            if let Some(position) = vertical.iter().position(|candidate| *candidate == edge.id)
                && !picked.contains(&position)
            {
                picked.push(position);
            }
        }
        (!picked.is_empty()).then_some(picked)
    }

    /// The features the selection names, in document order.
    /// The outward normal of one face of a feature's body, when that face is a plane.
    ///
    /// A picked face belongs to a number of its statement only when the statement is a box: its
    /// six sides are its four parameters, and a curved or tilted face is not one of them.
    pub fn picked_face_normal(&self, entity: &str, index: usize) -> Option<cadio_model::Vector3> {
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == entity)?;
        let body = feature.body.as_ref()?;
        let face = body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .nth(index)?;
        match body.surface(face.surface)? {
            cadio_model::SurfaceDef::Plane { normal, .. } => Some(match face.sense {
                cadio_model::Sense::Forward => *normal,
                cadio_model::Sense::Reversed => *normal * -1.0,
            }),
            _ => None,
        }
    }

    pub fn selected_feature_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .view
            .selection()
            .picks()
            .iter()
            .map(|pick| pick.entity.to_string())
            .filter(|id| {
                self.document
                    .features
                    .iter()
                    .any(|feature| &feature.id == id)
            })
            .collect();
        ids.sort_by_key(|id| {
            self.document
                .features
                .iter()
                .position(|feature| &feature.id == id)
                .unwrap_or(usize::MAX)
        });
        ids.dedup();
        ids
    }

    /// The one feature the selection addresses, if it addresses exactly one and
    /// that feature is in the document. What a ribbon tile acts on.
    pub fn selected_feature_id(&self) -> Option<&str> {
        let picks = self.view.selection().picks();
        let first = picks.first()?.entity.to_string();
        if picks.iter().any(|pick| pick.entity.to_string() != first) {
            return None;
        }
        // The id has to name a feature the document still holds: a pick of a
        // body that was deleted is stale, not a target.
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == first)?;
        Some(self.document.features[index].id.as_str())
    }
}
fn golden_angle_dir(index: usize, count: usize) -> cadio_viewer::Vec3 {
    let n = count.max(2) as f32;
    let z = (1.0 - 2.0 * (index as f32 + 0.5) / n).clamp(-1.0, 1.0);
    let r_xy = (1.0 - z * z).max(0.0).sqrt();
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let theta = index as f32 * golden_angle;
    cadio_viewer::Vec3::new(r_xy * theta.cos(), r_xy * theta.sin(), z)
        .normalize()
        .unwrap_or(cadio_viewer::Vec3::new(1.0, 0.0, 0.0))
}

fn translate_scene_entity(entity: &mut cadio_viewer::SceneEntity, delta: cadio_viewer::Vec3) {
    for ring in &mut entity.faces {
        for point in ring {
            *point = *point + delta;
        }
    }
    for (origin, _) in entity.face_axes.iter_mut().flatten() {
        *origin = *origin + delta;
    }
    for curve in &mut entity.edges {
        match curve {
            cadio_viewer::SceneCurve::Line { from, to } => {
                *from = *from + delta;
                *to = *to + delta;
            }
            cadio_viewer::SceneCurve::Arc { centre, .. }
            | cadio_viewer::SceneCurve::Ellipse { centre, .. } => {
                *centre = *centre + delta;
            }
        }
    }
    for band in &mut entity.bands {
        band.low = band.low + delta;
        band.high = band.high + delta;
    }
}

pub(super) fn apply_radial_explode(scene: &mut [cadio_viewer::SceneEntity], explode: f32) {
    let visible: Vec<(usize, cadio_viewer::Bounds, cadio_viewer::Vec3)> = scene
        .iter()
        .enumerate()
        .filter(|(_, entity)| entity.visible && entity.id.to_string() != PENDING_ID)
        .filter_map(|(index, entity)| {
            let bounds = entity.bounds()?;
            Some((index, bounds, bounds.center()))
        })
        .collect();
    if visible.len() <= 1 {
        return;
    }
    let count = visible.len();
    let centroid = visible
        .iter()
        .fold(cadio_viewer::Vec3::ZERO, |acc, (_, _, center)| {
            acc + *center
        })
        * (1.0 / count as f32);
    let Some(assembly_bounds) = visible
        .iter()
        .map(|(_, bounds, _)| *bounds)
        .reduce(cadio_viewer::Bounds::union)
    else {
        return;
    };
    let radius = ((assembly_bounds.max - assembly_bounds.min).length() * 0.5).max(1e-3);
    let t = (explode / 100.0).clamp(0.0, 1.0);
    for (rank, (index, _, center)) in visible.into_iter().enumerate() {
        let diff = center - centroid;
        let dist = diff.length();
        let dir = if dist > 1e-4 {
            diff * (1.0 / dist)
        } else {
            golden_angle_dir(rank, count)
        };
        let delta = dir * (t * (0.5 * dist + 0.35 * radius));
        translate_scene_entity(&mut scene[index], delta);
    }
}

#[inline]
fn section_plane_active(plane: [f32; 4]) -> bool {
    plane.iter().all(|v| v.is_finite())
        && (plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2]) > 1.0e-8
}

/// Signed distance matching `scene.wgsl`: fragments with `dot(world_pos, n) + w > 0.0` are discarded.
#[inline]
fn section_clip_distance(point: cadio_viewer::Vec3, plane: [f32; 4]) -> f32 {
    point.x * plane[0] + point.y * plane[1] + point.z * plane[2] + plane[3]
}

fn is_nearer_pick(candidate: &Pick, nearest: Option<&Pick>) -> bool {
    let Some(nearest) = nearest else {
        return true;
    };
    candidate
        .depth
        .total_cmp(&nearest.depth)
        .then_with(|| candidate.entity.cmp(&nearest.entity))
        .then_with(|| candidate.index.cmp(&nearest.index))
        .is_lt()
}

fn ray_triangle_unclipped_depth(
    origin: cadio_viewer::Vec3,
    dir: cadio_viewer::Vec3,
    tri: [cadio_viewer::Vec3; 3],
    camera: &CameraState,
    viewport: Viewport,
    plane: [f32; 4],
) -> Option<f32> {
    let [v0, v1, v2] = tri;
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() <= 1.0e-8 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = origin - v0;
    let u = tvec.dot(pvec) * inv_det;
    if !(-1.0e-5..=1.0 + 1.0e-5).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    if v < -1.0e-5 || u + v > 1.0 + 1.0e-5 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    if !t.is_finite() {
        return None;
    }
    let hit = origin + dir * t;
    if section_clip_distance(hit, plane) > 0.0 {
        return None;
    }
    let projected = camera.project(hit, viewport)?;
    if camera.projection() == cadio_viewer::Projection::Perspective {
        let near = (camera.distance() * 0.01).max(1.0e-4);
        let far = (camera.distance() * 100.0).max(near * 10.0);
        if projected.depth < near || projected.depth > far {
            return None;
        }
    }
    Some(projected.depth)
}

fn clip_segment_against_plane(
    a: cadio_viewer::Vec3,
    b: cadio_viewer::Vec3,
    plane: [f32; 4],
) -> Option<(cadio_viewer::Vec3, cadio_viewer::Vec3)> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let da = section_clip_distance(a, plane);
    let db = section_clip_distance(b, plane);
    if da > 0.0 && db > 0.0 {
        return None;
    }
    if da <= 0.0 && db <= 0.0 {
        return Some((a, b));
    }
    let denom = da - db;
    if denom.abs() <= 1.0e-12 {
        return None;
    }
    let t = (da / denom).clamp(0.0, 1.0);
    let crossing = a + (b - a) * t;
    if da > 0.0 {
        Some((crossing, b))
    } else {
        Some((a, crossing))
    }
}

fn clip_polygon_against_plane(
    ring: &[cadio_viewer::Vec3],
    plane: [f32; 4],
) -> Vec<cadio_viewer::Vec3> {
    if ring.len() < 3 || !ring.iter().all(|point| point.is_finite()) {
        return Vec::new();
    }
    let Some(&last) = ring.last() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(ring.len() + 1);
    let mut prev = last;
    let mut prev_dist = section_clip_distance(prev, plane);
    for &curr in ring {
        let curr_dist = section_clip_distance(curr, plane);
        let prev_in = prev_dist <= 0.0;
        let curr_in = curr_dist <= 0.0;
        if prev_in != curr_in {
            let denom = prev_dist - curr_dist;
            if denom.abs() > 1.0e-12 {
                let t = (prev_dist / denom).clamp(0.0, 1.0);
                out.push(prev + (curr - prev) * t);
            }
        }
        if curr_in {
            out.push(curr);
        }
        prev = curr;
        prev_dist = curr_dist;
    }
    if out.len() >= 3 { out } else { Vec::new() }
}

/// Resolve the nearest visible face or edge under `at`, honoring an active live section clipping
/// plane identically to the GPU ID pass (`dot(world_pos, plane.xyz) + plane.w > 0` discarded,
/// double-sided faces so exposed interior geometry is pickable).
pub(crate) fn resolve_pick_with_section(
    scene: &[cadio_viewer::SceneEntity],
    camera: &CameraState,
    viewport: Viewport,
    at: cadio_viewer::Point2,
    filter: PickFilter,
    tolerance: f32,
    section_plane: [f32; 4],
) -> Option<Pick> {
    if !section_plane_active(section_plane) {
        return Pick::resolve(scene, camera, viewport, at, filter, tolerance);
    }
    camera.view_projection(viewport)?;
    if filter.allows(cadio_viewer::PickKind::Face)
        && let Some((origin, dir)) = camera.ray(at, viewport)
    {
        let mut nearest: Option<Pick> = None;
        for entity in scene.iter().filter(|entity| entity.visible) {
            for (piece, ring) in entity.faces.iter().enumerate() {
                if ring.len() < 3
                    || !ring.iter().all(|point| point.is_finite())
                    || ring
                        .iter()
                        .all(|point| section_clip_distance(*point, section_plane) > 0.0)
                {
                    continue;
                }
                let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
                for index in 1..ring.len() - 1 {
                    if let Some(depth) = ray_triangle_unclipped_depth(
                        origin,
                        dir,
                        [ring[0], ring[index], ring[index + 1]],
                        camera,
                        viewport,
                        section_plane,
                    ) {
                        let candidate = Pick {
                            entity: entity.id.clone(),
                            kind: cadio_viewer::PickKind::Face,
                            index: owner,
                            depth,
                        };
                        if is_nearer_pick(&candidate, nearest.as_ref()) {
                            nearest = Some(candidate);
                        }
                    }
                }
            }
            for (band_idx, band) in entity.bands.iter().enumerate() {
                let owner = entity
                    .band_owners
                    .get(band_idx)
                    .copied()
                    .unwrap_or(band_idx);
                for quad in band.quads(camera, viewport) {
                    if quad.len() < 4
                        || !quad.iter().all(|point| point.is_finite())
                        || quad
                            .iter()
                            .all(|point| section_clip_distance(*point, section_plane) > 0.0)
                    {
                        continue;
                    }
                    for tri in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                        if let Some(depth) = ray_triangle_unclipped_depth(
                            origin,
                            dir,
                            tri,
                            camera,
                            viewport,
                            section_plane,
                        ) {
                            let candidate = Pick {
                                entity: entity.id.clone(),
                                kind: cadio_viewer::PickKind::Face,
                                index: owner,
                                depth,
                            };
                            if is_nearer_pick(&candidate, nearest.as_ref()) {
                                nearest = Some(candidate);
                            }
                        }
                    }
                }
            }
        }
        if nearest.is_some() {
            return nearest;
        }
    }

    if !filter.allows(cadio_viewer::PickKind::Edge) || tolerance < 0.0 {
        return None;
    }
    let mut nearest: Option<Pick> = None;
    for entity in scene.iter().filter(|entity| entity.visible) {
        for (edge_index, curve) in entity.edges.iter().enumerate() {
            let world = curve.sampled(camera, viewport);
            for segment in world.windows(2) {
                let Some((ca, cb)) =
                    clip_segment_against_plane(segment[0], segment[1], section_plane)
                else {
                    continue;
                };
                let (Some(pa), Some(pb)) =
                    (camera.project(ca, viewport), camera.project(cb, viewport))
                else {
                    continue;
                };
                let dx = pb.screen.x - pa.screen.x;
                let dy = pb.screen.y - pa.screen.y;
                let len_sq = dx * dx + dy * dy;
                let s = if len_sq <= 1.0e-12 {
                    0.0
                } else {
                    (((at.x - pa.screen.x) * dx + (at.y - pa.screen.y) * dy) / len_sq)
                        .clamp(0.0, 1.0)
                };
                let qx = pa.screen.x + dx * s;
                let qy = pa.screen.y + dy * s;
                let dist = ((at.x - qx).powi(2) + (at.y - qy).powi(2)).sqrt();
                if dist <= tolerance {
                    let candidate = Pick {
                        entity: entity.id.clone(),
                        kind: cadio_viewer::PickKind::Edge,
                        index: edge_index,
                        depth: pa.depth + (pb.depth - pa.depth) * s,
                    };
                    if is_nearer_pick(&candidate, nearest.as_ref()) {
                        nearest = Some(candidate);
                    }
                }
            }
        }
    }
    nearest
}

fn segment_hits_rect_2d(
    a: cadio_viewer::Point2,
    b: cadio_viewer::Point2,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    for (p, q) in [
        (-dx, a.x - min_x),
        (dx, max_x - a.x),
        (-dy, a.y - min_y),
        (dy, max_y - a.y),
    ] {
        if p.abs() <= f32::EPSILON {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return false;
                }
                t1 = t1.min(r);
            }
        }
    }
    t0 <= t1
}

#[allow(clippy::too_many_arguments)]
fn pick_rect_with_section(
    scene: &[cadio_viewer::SceneEntity],
    camera: &CameraState,
    viewport: Viewport,
    from: cadio_viewer::Point2,
    to: cadio_viewer::Point2,
    mode: cadio_viewer::MarqueeMode,
    filter: PickFilter,
    section_plane: [f32; 4],
) -> Vec<Pick> {
    if !section_plane_active(section_plane) {
        return Pick::in_rect(scene, camera, viewport, from, to, mode, filter);
    }
    if camera.view_projection(viewport).is_none()
        || !from.x.is_finite()
        || !from.y.is_finite()
        || !to.x.is_finite()
        || !to.y.is_finite()
    {
        return Vec::new();
    }
    let mut hits = if filter.allows(cadio_viewer::PickKind::Face) {
        let clipped_scene: Vec<cadio_viewer::SceneEntity> = scene
            .iter()
            .filter(|entity| entity.visible)
            .map(|entity| {
                let mut faces = Vec::new();
                let mut face_owners = Vec::new();
                for (piece, ring) in entity.faces.iter().enumerate() {
                    let clipped = clip_polygon_against_plane(ring, section_plane);
                    if clipped.len() >= 3 {
                        faces.push(clipped);
                        face_owners.push(entity.face_owners.get(piece).copied().unwrap_or(piece));
                    }
                }
                for (band_idx, band) in entity.bands.iter().enumerate() {
                    let owner = entity
                        .band_owners
                        .get(band_idx)
                        .copied()
                        .unwrap_or(band_idx);
                    for quad in band.quads(camera, viewport) {
                        let clipped = clip_polygon_against_plane(&quad, section_plane);
                        if clipped.len() >= 3 {
                            faces.push(clipped);
                            face_owners.push(owner);
                        }
                    }
                }
                cadio_viewer::SceneEntity {
                    id: entity.id.clone(),
                    visible: entity.visible,
                    emphasis: entity.emphasis,
                    closed: entity.closed,
                    faces,
                    face_owners,
                    face_normals: Vec::new(),
                    face_axes: Vec::new(),
                    edges: Vec::new(),
                    bands: Vec::new(),
                    band_owners: Vec::new(),
                    edge_owners: Vec::new(),
                }
            })
            .collect();
        Pick::in_rect(
            &clipped_scene,
            camera,
            viewport,
            from,
            to,
            mode,
            PickFilter::Faces,
        )
    } else {
        Vec::new()
    };

    if hits.is_empty() && filter.allows(cadio_viewer::PickKind::Edge) {
        let min_x = from.x.min(to.x);
        let max_x = from.x.max(to.x);
        let min_y = from.y.min(to.y);
        let max_y = from.y.max(to.y);
        let in_box =
            |p: cadio_viewer::Point2| p.x >= min_x && p.x <= max_x && p.y >= min_y && p.y <= max_y;
        for entity in scene.iter().filter(|entity| entity.visible) {
            for (edge_index, curve) in entity.edges.iter().enumerate() {
                let world = curve.sampled(camera, viewport);
                let mut depth_sum = 0.0_f32;
                let mut seg_count = 0usize;
                let mut all_inside = true;
                let mut any_crossing = false;
                for segment in world.windows(2) {
                    let Some((ca, cb)) =
                        clip_segment_against_plane(segment[0], segment[1], section_plane)
                    else {
                        continue;
                    };
                    let (Some(pa), Some(pb)) =
                        (camera.project(ca, viewport), camera.project(cb, viewport))
                    else {
                        all_inside = false;
                        continue;
                    };
                    seg_count += 1;
                    depth_sum += 0.5 * (pa.depth + pb.depth);
                    if !in_box(pa.screen) || !in_box(pb.screen) {
                        all_inside = false;
                    }
                    if in_box(pa.screen)
                        || in_box(pb.screen)
                        || segment_hits_rect_2d(pa.screen, pb.screen, min_x, min_y, max_x, max_y)
                    {
                        any_crossing = true;
                    }
                }
                let matched = seg_count > 0
                    && match mode {
                        cadio_viewer::MarqueeMode::Window => all_inside,
                        cadio_viewer::MarqueeMode::Crossing => any_crossing,
                    };
                if matched {
                    hits.push(Pick {
                        entity: entity.id.clone(),
                        kind: cadio_viewer::PickKind::Edge,
                        index: edge_index,
                        depth: depth_sum / seg_count as f32,
                    });
                }
            }
        }
        hits.sort_by(|left, right| {
            left.entity
                .cmp(&right.entity)
                .then_with(|| left.index.cmp(&right.index))
        });
        hits.dedup_by(|left, right| left.same_geometry(right));
    }
    hits
}
