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
        let scene = self.scene();
        Pick::resolve(
            &scene,
            &self.view.camera,
            self.view.viewport,
            cadio_viewer::Point2::new(x, y),
            self.view.selection.filter(),
            PICK_TOLERANCE,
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
        Pick::in_rect(
            &scene,
            &self.view.camera,
            self.view.viewport,
            cadio_viewer::Point2::new(x0, y0),
            cadio_viewer::Point2::new(x1, y1),
            resolved,
            self.view.selection.filter(),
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

    /// Join the cells of every body into the faces a person reads.
    ///
    /// A boolean returns its cell decomposition, which is what a later boolean is built on; a
    /// window shows faces, so the join happens once, when a document has finished replaying.
    pub fn merge_display_faces(&mut self) {
        let tolerance = cadio_model::Tolerance::default();
        for feature in &mut self.document.features {
            let Some(body) = feature.body.as_ref() else {
                continue;
            };
            let joined = cadio_kernel::solid_boolean::merge_faces(body, tolerance);
            if joined.face_count() != body.face_count() {
                feature.body = Some(std::sync::Arc::new(joined));
            }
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
    let assembly_bounds = visible
        .iter()
        .map(|(_, bounds, _)| *bounds)
        .reduce(cadio_viewer::Bounds::union)
        .expect("visible has at least two entries");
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
