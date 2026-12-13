//! Screen-space picking.
//!
//! A pick is resolved against the same [`SceneEntity`] data and the same
//! [`CameraState`] the frame is built from, so what a host paints and what a
//! pointer hits cannot disagree. Nothing here knows about windows, buttons or
//! selection: it answers one question — which face or edge is under this point.
//!
//! Precedence: a face under the pointer wins over an edge under it. A point on
//! the filled body is therefore the body's face, and the boundary of a body is
//! reached with [`PickFilter::Edges`] rather than by aiming very carefully.

use crate::EntityId;
use crate::camera::{CameraState, Viewport};
use crate::frame::{SceneEntity, project_outline};
use crate::maths::{Point2, Vec3};

/// Which geometry a pick addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    Face,
    Edge,
    /// The whole scene entity, selected by identity in the browser or timeline.
    Entity,
}

impl PickKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Face => "face",
            Self::Edge => "edge",
            Self::Entity => "entity",
        }
    }
}

/// Which kinds of geometry a pointer may pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickFilter {
    Faces,
    Edges,
    Both,
}

/// How a rectangular marquee drag matches geometry on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarqueeMode {
    /// Left-to-right: geometry must lie completely inside the screen rectangle.
    Window,
    /// Right-to-left: geometry lies inside or intersects the screen rectangle.
    Crossing,
}

impl PickFilter {
    /// Whether a pick of `kind` belongs under this filter.
    pub fn allows(self, kind: PickKind) -> bool {
        // The filter limits pointer geometry. Tree selections name the entire entity.
        match kind {
            PickKind::Entity => true,
            PickKind::Face => self != Self::Edges,
            PickKind::Edge => self != Self::Faces,
        }
    }
}

/// A scene entity or one of its faces or edges.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub entity: EntityId,
    pub kind: PickKind,
    /// Index of the face or edge in the scene entity, which is not a frame
    /// index: a frame drops geometry it cannot project and renumbers the rest.
    /// Unused for a whole entity.
    pub index: usize,
    /// Mean depth of the picked geometry in world units; larger is farther.
    pub depth: f32,
}

impl Pick {
    pub fn entity(entity: EntityId) -> Self {
        Self {
            entity,
            kind: PickKind::Entity,
            index: 0,
            depth: 0.,
        }
    }

    /// Resolve a pointer position to the geometry under it, or `None` on a miss.
    ///
    /// `at` and `tolerance` are device pixels. A pointer within `tolerance` of a
    /// projected edge picks that edge; a pointer inside a projected face, or
    /// within `tolerance` of its outline, picks that face. A tolerance of zero
    /// puts the pointer on the line exactly and a negative one picks no edge, so
    /// the caller owns how forgiving a pointer is.
    ///
    /// Hidden entities are invisible to picking, as they are to the frame, and
    /// geometry that cannot be projected is not pickable. Among several faces,
    /// or several edges, the nearest wins; equal depths are broken by entity
    /// and index so a pick is reproducible.
    ///
    /// `depth` is the mean depth of the picked geometry rather than the depth
    /// under the pointer. That is enough to order two overlapping hits and it
    /// agrees with the frame's paint order.
    pub fn resolve(
        scene: &[SceneEntity],
        camera: &CameraState,
        viewport: Viewport,
        at: Point2,
        filter: PickFilter,
        tolerance: f32,
    ) -> Option<Self> {
        if viewport.aspect().is_none() || !camera.is_usable() {
            return None;
        }
        // A face wins over the edge under the same point.
        if filter.allows(PickKind::Face)
            && let Some(face) = nearest(scene, camera, viewport, at, tolerance, PickKind::Face)
        {
            return Some(face);
        }
        if !filter.allows(PickKind::Edge) {
            return None;
        }
        nearest(scene, camera, viewport, at, tolerance, PickKind::Edge)
    }

    /// Resolve every visible geometry item matching the marquee rectangle `(from, to)`.
    ///
    /// For [`PickFilter::Both`], matching faces take precedence over edges, falling back
    /// to matching edges only when no face matches inside the rectangle.
    pub fn in_rect(
        scene: &[SceneEntity],
        camera: &CameraState,
        viewport: Viewport,
        from: Point2,
        to: Point2,
        mode: MarqueeMode,
        filter: PickFilter,
    ) -> Vec<Self> {
        if viewport.aspect().is_none()
            || !camera.is_usable()
            || !from.x.is_finite()
            || !from.y.is_finite()
            || !to.x.is_finite()
            || !to.y.is_finite()
        {
            return Vec::new();
        }
        let rect = RectBounds {
            min_x: from.x.min(to.x),
            min_y: from.y.min(to.y),
            max_x: from.x.max(to.x),
            max_y: from.y.max(to.y),
        };
        let mut hits = if filter.allows(PickKind::Face) {
            faces_in_rect(scene, camera, viewport, rect, mode)
        } else {
            Vec::new()
        };
        if hits.is_empty() && filter.allows(PickKind::Edge) {
            hits = edges_in_rect(scene, camera, viewport, rect, mode);
        }
        hits.sort_by(|left, right| {
            left.entity
                .cmp(&right.entity)
                .then_with(|| kind_rank(left.kind).cmp(&kind_rank(right.kind)))
                .then_with(|| left.index.cmp(&right.index))
        });
        hits.dedup_by(|left, right| left.same_geometry(right));
        hits
    }

    /// Whether two picks address the same face or edge, whatever depth each
    /// reports. This is the identity a selection keeps, so one pick of the same
    /// geometry is never held twice.
    pub fn same_geometry(&self, other: &Self) -> bool {
        self.entity == other.entity && self.kind == other.kind && self.index == other.index
    }
}

#[derive(Clone, Copy)]
struct RectBounds {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl RectBounds {
    fn corners(self) -> [Point2; 4] {
        [
            Point2::new(self.min_x, self.min_y),
            Point2::new(self.max_x, self.min_y),
            Point2::new(self.max_x, self.max_y),
            Point2::new(self.min_x, self.max_y),
        ]
    }
}

fn kind_rank(kind: PickKind) -> u8 {
    match kind {
        PickKind::Face => 0,
        PickKind::Edge => 1,
        PickKind::Entity => 2,
    }
}

fn faces_in_rect(
    scene: &[SceneEntity],
    camera: &CameraState,
    viewport: Viewport,
    rect: RectBounds,
    mode: MarqueeMode,
) -> Vec<Pick> {
    let mut hits = Vec::new();
    for entity in scene.iter().filter(|entity| entity.visible) {
        let mut by_owner: std::collections::BTreeMap<usize, Vec<(Vec<Vec3>, bool)>> =
            std::collections::BTreeMap::new();
        for (piece, ring) in entity.faces.iter().enumerate() {
            let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
            by_owner
                .entry(owner)
                .or_default()
                .push((ring.clone(), true));
        }
        for (band_idx, band) in entity.bands.iter().enumerate() {
            let owner = entity
                .band_owners
                .get(band_idx)
                .copied()
                .unwrap_or(band_idx);
            let entry = by_owner.entry(owner).or_default();
            for quad in band.quads(camera, viewport) {
                entry.push((quad, true));
            }
        }
        for (owner, pieces) in by_owner {
            if pieces.is_empty() {
                continue;
            }
            let mut depth_sum = 0.0f32;
            let mut depth_count = 0usize;
            let matched = match mode {
                MarqueeMode::Window => pieces.iter().all(|(ring, closed)| {
                    let Some(projected) = project_outline(ring, camera, viewport) else {
                        return false;
                    };
                    depth_sum += projected.mean_depth;
                    depth_count += 1;
                    polyline_matches_rect(&projected.points, *closed, mode, rect)
                }),
                MarqueeMode::Crossing => pieces.iter().any(|(ring, closed)| {
                    let Some(projected) = project_outline(ring, camera, viewport) else {
                        return false;
                    };
                    if polyline_matches_rect(&projected.points, *closed, mode, rect) {
                        depth_sum += projected.mean_depth;
                        depth_count += 1;
                        true
                    } else {
                        false
                    }
                }),
            };
            if matched && depth_count > 0 {
                hits.push(Pick {
                    entity: entity.id.clone(),
                    kind: PickKind::Face,
                    index: owner,
                    depth: depth_sum / depth_count as f32,
                });
            }
        }
    }
    hits
}

fn edges_in_rect(
    scene: &[SceneEntity],
    camera: &CameraState,
    viewport: Viewport,
    rect: RectBounds,
    mode: MarqueeMode,
) -> Vec<Pick> {
    let mut hits = Vec::new();
    for entity in scene.iter().filter(|entity| entity.visible) {
        for (index, curve) in entity.edges.iter().enumerate() {
            let world = curve.sampled(camera, viewport);
            let Some(projected) = project_outline(&world, camera, viewport) else {
                continue;
            };
            if polyline_matches_rect(&projected.points, false, mode, rect) {
                hits.push(Pick {
                    entity: entity.id.clone(),
                    kind: PickKind::Edge,
                    index,
                    depth: projected.mean_depth,
                });
            }
        }
    }
    hits
}

fn point_in_rect(point: Point2, rect: RectBounds) -> bool {
    point.x >= rect.min_x && point.x <= rect.max_x && point.y >= rect.min_y && point.y <= rect.max_y
}

fn segment_intersects_rect(a: Point2, b: Point2, rect: RectBounds) -> bool {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    let checks = [
        (-dx, a.x - rect.min_x),
        (dx, rect.max_x - a.x),
        (-dy, a.y - rect.min_y),
        (dy, rect.max_y - a.y),
    ];
    for (p, q) in checks {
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

fn polyline_matches_rect(
    points: &[Point2],
    closed: bool,
    mode: MarqueeMode,
    rect: RectBounds,
) -> bool {
    if points.is_empty() {
        return false;
    }
    match mode {
        MarqueeMode::Window => points.iter().all(|point| point_in_rect(*point, rect)),
        MarqueeMode::Crossing => {
            points.iter().any(|point| point_in_rect(*point, rect))
                || segments(points, closed).any(|(a, b)| segment_intersects_rect(a, b, rect))
                || (closed && rect.corners().iter().any(|c| outline_contains(points, *c)))
        }
    }
}

/// The nearest visible geometry of one kind under the pointer.
fn nearest(
    scene: &[SceneEntity],
    camera: &CameraState,
    viewport: Viewport,
    at: Point2,
    tolerance: f32,
    kind: PickKind,
) -> Option<Pick> {
    let mut nearest: Option<Pick> = None;
    for entity in scene.iter().filter(|entity| entity.visible) {
        let pieces = match kind {
            PickKind::Entity => return None,
            PickKind::Face => entity.faces.len() + entity.bands.len(),
            PickKind::Edge => entity.edges.len(),
        };
        for piece in 0..pieces {
            // A face is already a polygon; an edge is a curve and is sampled for this
            // projection, so the pointer is on the curve it sees and not on a coarse chord.
            // A face is a polygon, a band is sampled into the quads it covers here, and an
            // edge is a curve: all three are tested in the projection that is on screen.
            let (world, index) = if kind == PickKind::Edge {
                (entity.edges[piece].sampled(camera, viewport), piece)
            } else if piece < entity.faces.len() {
                (
                    entity.faces[piece].clone(),
                    entity.face_owners.get(piece).copied().unwrap_or(piece),
                )
            } else {
                let band = piece - entity.faces.len();
                let quads = entity.bands[band].quads(camera, viewport);
                let owner = entity.band_owners.get(band).copied().unwrap_or(band);
                // Any piece of the band under the pointer is the face under the pointer.
                let mut hit = None;
                for quad in quads {
                    if let Some(projected) = project_outline(&quad, camera, viewport)
                        && face_contains(&projected.points, at, tolerance)
                    {
                        hit = Some((quad, owner, projected.mean_depth));
                        break;
                    }
                }
                match hit {
                    Some((quad, owner, _)) => (quad, owner),
                    None => continue,
                }
            };
            let Some(projected) = project_outline(&world, camera, viewport) else {
                continue;
            };
            let hit = if kind == PickKind::Face {
                face_contains(&projected.points, at, tolerance)
            } else {
                outline_near(&projected.points, false, at, tolerance)
            };
            if !hit {
                continue;
            }
            let candidate = Pick {
                entity: entity.id.clone(),
                kind,
                index,
                depth: projected.mean_depth,
            };
            if is_nearer(&candidate, nearest.as_ref()) {
                nearest = Some(candidate);
            }
        }
    }
    nearest
}

fn is_nearer(candidate: &Pick, nearest: Option<&Pick>) -> bool {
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

/// Inside the outline, or close enough to it that the fill covers the pointer.
fn face_contains(points: &[Point2], at: Point2, tolerance: f32) -> bool {
    outline_contains(points, at) || outline_near(points, true, at, tolerance)
}

/// Even-odd containment of a closed outline.
fn outline_contains(points: &[Point2], at: Point2) -> bool {
    let mut inside = false;
    for (from, to) in segments(points, true) {
        if (from.y > at.y) != (to.y > at.y) {
            let crossing = from.x + (at.y - from.y) / (to.y - from.y) * (to.x - from.x);
            if at.x < crossing {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether any segment of the outline comes within `tolerance` of the pointer.
fn outline_near(points: &[Point2], closed: bool, at: Point2, tolerance: f32) -> bool {
    segments(points, closed).any(|(from, to)| distance_to_segment(at, from, to) <= tolerance)
}

/// Consecutive point pairs, plus the closing pair when the outline is a ring.
fn segments(points: &[Point2], closed: bool) -> impl Iterator<Item = (Point2, Point2)> + '_ {
    let links = points.windows(2).map(|pair| (pair[0], pair[1]));
    let ring = (closed && points.len() > 2).then(|| (points[points.len() - 1], points[0]));
    links.chain(ring)
}

fn distance_to_segment(at: Point2, from: Point2, to: Point2) -> f32 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length_squared = dx * dx + dy * dy;
    let along = if length_squared > 0.0 {
        (((at.x - from.x) * dx + (at.y - from.y) * dy) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((at.x - (from.x + along * dx)).powi(2) + (at.y - (from.y + along * dy)).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::NamedView;
    use crate::frame::{Emphasis, SceneCurve};
    use crate::maths::Vec3;

    const VIEWPORT: Viewport = Viewport::new(800.0, 600.0);

    fn front_camera() -> CameraState {
        let mut camera = CameraState::new(Vec3::ZERO, 20.0);
        camera.set_named_view(NamedView::Front);
        camera
    }

    fn square_entity(id: &str, centre: Vec3, half: f32, visible: bool) -> SceneEntity {
        let corners = vec![
            Vec3::new(centre.x - half, centre.y - half, centre.z),
            Vec3::new(centre.x + half, centre.y - half, centre.z),
            Vec3::new(centre.x + half, centre.y + half, centre.z),
            Vec3::new(centre.x - half, centre.y + half, centre.z),
        ];
        SceneEntity {
            id: EntityId::new(id),
            visible,
            emphasis: Emphasis::Normal,
            closed: true,
            faces: vec![corners.clone()],
            face_owners: Vec::new(),
            face_normals: Vec::new(),
            face_axes: Vec::new(),
            edges: vec![
                SceneCurve::line(corners[0], corners[1]),
                SceneCurve::line(corners[1], corners[2]),
                SceneCurve::line(corners[2], corners[3]),
                SceneCurve::line(corners[3], corners[0]),
            ],
            bands: Vec::new(),
            band_owners: Vec::new(),
            edge_owners: vec![0, 0, 0, 0],
        }
    }

    #[test]
    fn window_requires_full_containment_while_crossing_matches_overlap_and_interior_boxes() {
        let camera = front_camera();
        let left = square_entity("left", Vec3::new(-3.0, 0.0, 0.0), 0.8, true);
        let right = square_entity("right", Vec3::new(3.0, 0.0, 0.0), 0.8, true);
        let hidden = square_entity("hidden", Vec3::new(-3.0, 0.0, 0.0), 0.8, false);
        let scene = vec![left.clone(), right.clone(), hidden];

        let left_pts: Vec<Point2> = left.faces[0]
            .iter()
            .map(|p| camera.project(*p, VIEWPORT).unwrap().screen)
            .collect();
        let l_min_x = left_pts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        let l_max_x = left_pts
            .iter()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let l_min_y = left_pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let l_max_y = left_pts
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max);

        // Window strictly around left, clipping only half of right via extended max_x.
        let right_mid_x = camera
            .project(Vec3::new(3.0, 0.0, 0.0), VIEWPORT)
            .unwrap()
            .screen
            .x;
        let window_hits = Pick::in_rect(
            &scene,
            &camera,
            VIEWPORT,
            Point2::new(l_min_x - 4.0, l_min_y - 4.0),
            Point2::new(right_mid_x, l_max_y + 4.0),
            MarqueeMode::Window,
            PickFilter::Both,
        );
        assert_eq!(window_hits.len(), 1);
        assert_eq!(window_hits[0].entity, EntityId::new("left"));

        // Crossing across the same span selects both visible bodies and skips hidden.
        let crossing_hits = Pick::in_rect(
            &scene,
            &camera,
            VIEWPORT,
            Point2::new(right_mid_x, l_max_y + 4.0),
            Point2::new(l_min_x - 4.0, l_min_y - 4.0),
            MarqueeMode::Crossing,
            PickFilter::Both,
        );
        let names: Vec<String> = crossing_hits.iter().map(|p| p.entity.to_string()).collect();
        assert_eq!(names, vec!["left".to_owned(), "right".to_owned()]);

        // Tiny Crossing box strictly inside the left face still hits via interior containment.
        let l_cx = (l_min_x + l_max_x) * 0.5;
        let l_cy = (l_min_y + l_max_y) * 0.5;
        let inner_crossing = Pick::in_rect(
            &scene,
            &camera,
            VIEWPORT,
            Point2::new(l_cx + 2.0, l_cy + 2.0),
            Point2::new(l_cx - 2.0, l_cy - 2.0),
            MarqueeMode::Crossing,
            PickFilter::Faces,
        );
        assert_eq!(inner_crossing.len(), 1);
        assert_eq!(inner_crossing[0].entity, EntityId::new("left"));
    }

    #[test]
    fn edges_filter_marquee_collects_vertical_edges_in_one_box() {
        let mut camera = CameraState::new(Vec3::ZERO, 25.0);
        camera.set_named_view(NamedView::Iso);
        let vertical_edges = vec![
            SceneCurve::line(Vec3::new(-2.0, 0.0, -2.0), Vec3::new(-2.0, 6.0, -2.0)),
            SceneCurve::line(Vec3::new(2.0, 0.0, -2.0), Vec3::new(2.0, 6.0, -2.0)),
            SceneCurve::line(Vec3::new(2.0, 0.0, 2.0), Vec3::new(2.0, 6.0, 2.0)),
            SceneCurve::line(Vec3::new(-2.0, 0.0, 2.0), Vec3::new(-2.0, 6.0, 2.0)),
        ];
        let prism = SceneEntity {
            id: EntityId::new("prism"),
            visible: true,
            emphasis: Emphasis::Normal,
            closed: true,
            faces: Vec::new(),
            face_owners: Vec::new(),
            face_normals: Vec::new(),
            face_axes: Vec::new(),
            edges: vertical_edges,
            bands: Vec::new(),
            band_owners: Vec::new(),
            edge_owners: Vec::new(),
        };
        let mid_min_x = 0.0;
        let mid_max_x = VIEWPORT.width;
        let mid_y = camera
            .project(Vec3::new(0.0, 3.0, 0.0), VIEWPORT)
            .unwrap()
            .screen
            .y;
        let hits = Pick::in_rect(
            &[prism],
            &camera,
            VIEWPORT,
            Point2::new(mid_max_x, mid_y + 10.0),
            Point2::new(mid_min_x, mid_y - 10.0),
            MarqueeMode::Crossing,
            PickFilter::Edges,
        );
        assert_eq!(hits.len(), 4);
        assert!(hits.iter().all(|h| h.kind == PickKind::Edge));
    }
}
