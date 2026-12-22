//! Backend-neutral frame construction.
//!
//! A [`Frame`] is the data a host paints: screen-space geometry, an item order
//! and emphasis per entity. Projecting, ordering and dropping unshowable
//! geometry happen here, so painting needs no access to the engineering model.

use crate::EntityId;
use crate::camera::{CameraState, Viewport};
use crate::maths::{self, Bounds, Point2, Vec3};

/// Why an item is emphasised. Colour policy stays in the host's token layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    Normal,
    Preselected,
    Selected,
    Muted,
}

/// One entity's geometry in world units, as the caller knows it.
///
/// `visible` is not an emphasis: a hidden entity gets no item at all, while a
/// [`Emphasis::Muted`] one is still painted, de-emphasised.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneEntity {
    pub id: EntityId,
    pub visible: bool,
    pub emphasis: Emphasis,
    /// Whether this entity is a closed solid. A closed body's faces have a material side, so the side
    /// away from the eye is not drawn. An open surface — a patch, a sheet — has no material side: it
    /// must be drawn from whichever side it is seen, or it vanishes when a person looks from behind.
    pub closed: bool,
    /// Face outlines, each a ring of world points.
    ///
    /// One polygon per drawn piece, which for a curved face is many pieces. `face_owners`
    /// says which face each piece belongs to, so a pointer picks the face and not the piece.
    pub faces: Vec<Vec<Vec3>>,
    /// The face each entry of `faces` belongs to. Empty means one face per polygon, which
    /// is what a mesh with no identity of its own is.
    pub face_owners: Vec<usize>,
    /// The direction each ring's material faces, as the display layer decided it: a plane's normal
    /// or its opposite under the face's sense, and for a curved ring the radial it lies on. Parallel
    /// to `faces`; empty means the scene does not say, and a reader must not guess.
    pub face_normals: Vec<Vec3>,
    /// For a ring that is a *curved* patch — a trimmed piece of a cylinder — the origin and axis
    /// its per-vertex normals come from. Empty means every ring is flat, which is what a plane is.
    pub face_axes: Vec<Option<(Vec3, Vec3)>>,
    /// Edges as the model states them: a line, or an arc about a normal.
    ///
    /// The scene does not carry a sampled polyline, because how many chords a circle needs
    /// depends on how large it is on screen; a fixed count is either wasteful or visibly
    /// faceted. [`SceneCurve::sampled`] answers that question for the projection in hand.
    pub edges: Vec<SceneCurve>,
    /// Curved faces: a band between two circles, sampled from the projection like an edge.
    pub bands: Vec<SceneBand>,
    /// Which model face each band belongs to.
    pub band_owners: Vec<usize>,
    /// Which model face each edge bounds, so a highlight can draw the selected face's own outline.
    pub edge_owners: Vec<usize>,
}

fn extend_bounds(bounds: &mut Option<Bounds>, point: Vec3) {
    if !point.is_finite() {
        return;
    }
    *bounds = Some(match *bounds {
        None => Bounds::new(point, point),
        Some(current) => Bounds::new(
            Vec3::new(
                current.min.x.min(point.x),
                current.min.y.min(point.y),
                current.min.z.min(point.z),
            ),
            Vec3::new(
                current.max.x.max(point.x),
                current.max.y.max(point.y),
                current.max.z.max(point.z),
            ),
        ),
    });
}

impl SceneEntity {
    /// Finite axis-aligned world bounds spanning `faces`, `edges`, and `bands`,
    /// or `None` when the entity carries no finite geometry.
    pub fn bounds(&self) -> Option<Bounds> {
        let mut bounds: Option<Bounds> = None;
        for ring in &self.faces {
            for point in ring {
                extend_bounds(&mut bounds, *point);
            }
        }
        for curve in &self.edges {
            for point in curve.sampled_between() {
                extend_bounds(&mut bounds, point);
            }
        }
        for band in &self.bands {
            if !band.low.is_finite()
                || !band.high.is_finite()
                || !band.normal.is_finite()
                || !band.low_radius.is_finite()
                || !band.high_radius.is_finite()
                || !band.start.is_finite()
                || !band.span.is_finite()
            {
                continue;
            }
            let (u, v) = basis_of(band.normal);
            const BAND_STEPS: usize = 64;
            for index in 0..=BAND_STEPS {
                let angle = band.start + band.span * index as f32 / BAND_STEPS as f32;
                let radial = u * angle.cos() + v * angle.sin();
                extend_bounds(&mut bounds, band.low + radial * band.low_radius);
                extend_bounds(&mut bounds, band.high + radial * band.high_radius);
            }
        }
        bounds
    }

    /// World-space polylines for this entity's edges, sampled without a projection.
    ///
    /// Curves whose samples are empty or non-finite are skipped so downstream
    /// wireframe overlays receive only valid geometry.
    pub fn edge_rings(&self) -> Vec<Vec<Vec3>> {
        self.edges
            .iter()
            .filter_map(|curve| {
                let points = curve.sampled_between();
                (points.len() >= 2 && points.iter().all(|point| point.is_finite()))
                    .then_some(points)
            })
            .collect()
    }
}

/// A polygon wound so that its right-hand normal points along `outward`.
///
/// The order of a ring's points is what a back-face cull reads, so a hand-written quad has to say
/// which side its material is on. Asking for that direction and letting the ring be reversed when it
/// disagrees keeps the statement in one place instead of in the order of six coordinates.
pub fn wound_outward(mut ring: Vec<Vec3>, outward: Vec3) -> Vec<Vec3> {
    let mut sum = Vec3::ZERO;
    for index in 0..ring.len() {
        let one = ring[index];
        let two = ring[(index + 1) % ring.len()];
        sum = sum
            + Vec3::new(
                (one.y - two.y) * (one.z + two.z),
                (one.z - two.z) * (one.x + two.x),
                (one.x - two.x) * (one.y + two.y),
            );
    }
    if sum.dot(outward) < 0.0 {
        ring.reverse();
    }
    ring
}

/// The band a curved face sweeps between two circles.
///
/// A cylinder's wall and a cone's are the same thing to the eye: a circle of one radius swept
/// to a circle of another. Carrying the band rather than its quads is what lets the number of
/// pieces follow the projection, the way a curve's chord count does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneBand {
    pub low: Vec3,
    pub low_radius: f32,
    pub high: Vec3,
    pub high_radius: f32,
    /// The *rim's* normal the arc's angles are measured about, from the lower centre — not the face's
    /// axis. For a bore they point opposite ways along the same line, so a reader that needs "which way
    /// does the material face" must not substitute this for the axis.
    pub normal: Vec3,
    pub start: f32,
    pub span: f32,
    /// Which side the material is on: `true` when the solid lies *outside* the axis, as it does for
    /// a boss, and `false` when it lies inside it, as it does for a bore. The model states this as
    /// the face's sense against a surface whose normal points away from the axis, so the renderer
    /// does not have to guess it from the triangles it draws.
    pub outward: bool,
}

impl SceneBand {
    /// How many pieces this band is drawn in at this projection.
    ///
    /// Two rules, and the finer one wins: a chord per few pixels keeps the outline right, and
    /// a piece per degree of turning keeps *shading* smooth when every piece carries one
    /// colour. The outline uses the same count, so it walks the pieces' own edges.
    pub fn segments(&self, camera: &CameraState, viewport: Viewport) -> usize {
        let across = self.low_radius.abs().max(self.high_radius.abs()).max(1e-6);
        let (u, v) = basis_of(self.normal);
        let by_pixels = arc_segments(camera, viewport, self.low, u, across, v, across, self.span);
        let by_turning = self.span.abs().to_degrees().ceil() as usize;
        by_pixels.max(by_turning).max(8)
    }

    /// How many chords this band needs for smooth-shaded GPU rendering (interpolated radial normals).
    ///
    /// Unlike CPU flat-shaded polygons, GPU fragments interpolate exact analytic normals across
    /// each quad, so chord count only needs to keep silhouette sag sub-pixel rather than 1°/facet.
    pub fn gpu_segments(&self, camera: &CameraState, viewport: Viewport) -> usize {
        let across = self.low_radius.abs().max(self.high_radius.abs()).max(1e-6);
        let (u, v) = basis_of(self.normal);
        let by_pixels = arc_segments(camera, viewport, self.low, u, across, v, across, self.span);
        let min_by_span = ((self.span.abs() / std::f32::consts::TAU) * 24.0).ceil() as usize;
        by_pixels.max(min_by_span).clamp(8, 256)
    }

    /// The quads this band covers at this projection, each a four-point ring.
    pub fn quads(&self, camera: &CameraState, viewport: Viewport) -> Vec<Vec<Vec3>> {
        let segments = self.segments(camera, viewport);
        let (u, v) = basis_of(self.normal);
        let at = |centre: Vec3, radius: f32, angle: f32| {
            centre + u * (radius * angle.cos()) + v * (radius * angle.sin())
        };
        (0..segments)
            .map(|index| {
                let a0 = self.start + self.span * index as f32 / segments as f32;
                let a1 = self.start + self.span * (index + 1) as f32 / segments as f32;
                vec![
                    at(self.low, self.low_radius, a0),
                    at(self.low, self.low_radius, a1),
                    at(self.high, self.high_radius, a1),
                    at(self.high, self.high_radius, a0),
                ]
            })
            .collect()
    }

    /// The band's **visible** boundary as one closed ring: the lower rim across the front, up
    /// the far silhouette, and the upper rim back.
    ///
    /// The rim on the far side of a curved wall is behind the surface it bounds. Drawing both
    /// rims whole put a complete ellipse *outside* the body and a stray seam beside it, which is
    /// what a person saw when hovering the wall: the outline has to be the half that faces the
    /// camera, joined by the two silhouette edges.
    pub fn outline(&self, camera: &CameraState, viewport: Viewport) -> Vec<Vec3> {
        let segments = self.segments(camera, viewport).max(8);
        let (u, v) = basis_of(self.normal);
        let at = |centre: Vec3, radius: f32, angle: f32| {
            centre + u * (radius * angle.cos()) + v * (radius * angle.sin())
        };
        // Which way the camera lies, in the band's own angles: the facing half is a quarter
        // turn either side of it.
        let toward = camera.view_from(self.low);
        let facing = toward.dot(v).atan2(toward.dot(u));
        let half = std::f32::consts::FRAC_PI_2;
        let (mut from, mut to) = (facing - half, facing + half);
        if self.span.abs() < std::f32::consts::TAU - 1e-3 {
            // A partial band shows the part of the facing half it actually covers.
            let (band_from, band_to) = (self.start, self.start + self.span);
            let clamped = (from.max(band_from), to.min(band_to));
            if clamped.1 > clamped.0 {
                (from, to) = clamped;
            } else {
                (from, to) = (band_from, band_to);
            }
        }
        let angle_at = |index: usize| from + (to - from) * index as f32 / segments as f32;
        let mut ring: Vec<Vec3> = (0..=segments)
            .map(|index| at(self.low, self.low_radius, angle_at(index)))
            .collect();
        ring.extend(
            (0..=segments)
                .rev()
                .map(|index| at(self.high, self.high_radius, angle_at(index))),
        );
        ring
    }
}

/// One chord per this many screen pixels of arc. A chord spanning four pixels has a sag of
/// about `2 / projected radius` pixels, so the error falls as the view zooms in rather than
/// staying just under a visible threshold.
const SAMPLE_PIXELS: f32 = 4.0;

/// An edge, in the model's own terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneCurve {
    Line {
        from: Vec3,
        to: Vec3,
    },
    /// A circular arc about `normal`, from `start` radians, turning `span` radians.
    Arc {
        centre: Vec3,
        normal: Vec3,
        radius: f32,
        start: f32,
        span: f32,
    },
    /// An elliptical arc: `major` along `x_axis`, `minor` across it.
    Ellipse {
        centre: Vec3,
        normal: Vec3,
        x_axis: Vec3,
        major: f32,
        minor: f32,
        start: f32,
        span: f32,
    },
}

impl SceneCurve {
    pub fn line(from: Vec3, to: Vec3) -> Self {
        Self::Line { from, to }
    }

    pub fn arc(centre: Vec3, normal: Vec3, radius: f32, start: f32, span: f32) -> Self {
        Self::Arc {
            centre,
            normal,
            radius,
            start,
            span,
        }
    }

    pub fn ellipse(
        centre: Vec3,
        normal: Vec3,
        x_axis: Vec3,
        major: f32,
        minor: f32,
        start: f32,
        span: f32,
    ) -> Self {
        Self::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        }
    }

    /// How many chords this curve needs at this projection: a line needs one.
    pub fn segments(&self, camera: &CameraState, viewport: Viewport) -> usize {
        match *self {
            Self::Line { .. } => 1,
            Self::Arc {
                centre,
                normal,
                radius,
                span,
                ..
            } => {
                let (u, v) = basis_of(normal);
                arc_segments(camera, viewport, centre, u, radius, v, radius, span)
            }
            Self::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                span,
                ..
            } => {
                let u = x_axis.normalize().unwrap_or(Vec3::new(1.0, 0.0, 0.0));
                let n = normal.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
                let v = n.cross(u).normalize().unwrap_or_else(|| basis_of(n).1);
                arc_segments(
                    camera,
                    viewport,
                    centre,
                    u,
                    major.abs().max(1e-6),
                    v,
                    minor.abs().max(1e-6),
                    span,
                )
            }
        }
    }

    /// The curve in world units, sampled for this projection.
    pub fn sampled(&self, camera: &CameraState, viewport: Viewport) -> Vec<Vec3> {
        self.sampled_at(self.segments(camera, viewport))
    }

    /// A coarse sample with no projection in hand: enough to frame a body, not to draw it.
    pub fn sampled_between(&self) -> Vec<Vec3> {
        self.sampled_at(64)
    }

    fn sampled_at(&self, segments: usize) -> Vec<Vec3> {
        match *self {
            Self::Line { from, to } => vec![from, to],
            Self::Arc {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                let (u, v) = basis_of(normal);
                (0..=segments)
                    .map(|index| {
                        let angle = start + span * index as f32 / segments as f32;
                        centre + u * (radius * angle.cos()) + v * (radius * angle.sin())
                    })
                    .collect()
            }
            Self::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => {
                let u = x_axis.normalize().unwrap_or(Vec3::new(1.0, 0.0, 0.0));
                let v = normal.cross(u);
                (0..=segments)
                    .map(|index| {
                        let angle = start + span * index as f32 / segments as f32;
                        centre + u * (major * angle.cos()) + v * (minor * angle.sin())
                    })
                    .collect()
            }
        }
    }
}

/// How many chords an arc of this projected size needs, taking the larger screen projection of
/// its two orthogonal in-plane axes so foreshortening one axis never flattens the curve to 8 chords.
#[allow(clippy::too_many_arguments)]
fn arc_segments(
    camera: &CameraState,
    viewport: Viewport,
    centre: Vec3,
    along_u: Vec3,
    radius_u: f32,
    along_v: Vec3,
    radius_v: f32,
    span: f32,
) -> usize {
    let Some(middle) = camera.project(centre, viewport) else {
        return 64;
    };
    let span_for = |axis: Vec3, radius: f32| -> f32 {
        camera
            .project(centre + axis * radius, viewport)
            .map(|rim| {
                ((rim.screen.x - middle.screen.x).powi(2)
                    + (rim.screen.y - middle.screen.y).powi(2))
                .sqrt()
            })
            .filter(|d| d.is_finite())
            .unwrap_or(0.0)
    };
    let across = span_for(along_u, radius_u).max(span_for(along_v, radius_v));
    if !across.is_finite() || across <= 0.0 {
        return 8;
    }
    ((across * span.abs() / SAMPLE_PIXELS).ceil() as usize).clamp(8, 4096)
}

/// Two unit vectors perpendicular to `normal` and to each other.
pub(crate) fn basis_of(normal: Vec3) -> (Vec3, Vec3) {
    let helper = if normal.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = normal.cross(helper).normalize().unwrap_or(helper);
    let v = normal.cross(u);
    (u, v)
}

/// A projected polyline the host strokes in screen pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    /// Index of the source edge, including when occlusion splits it into several runs.
    pub edge_index: usize,
    pub points: Vec<Point2>,
}

/// A projected face outline. `depth` orders fills back to front.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceOutline {
    /// Model face shared by all projected polygons of a surface.
    pub face_index: usize,
    pub points: Vec<Point2>,
    /// Mean depth of the outline; larger is farther.
    pub depth: f32,
    /// A point on the face and its normal, in world space: what makes "is this behind the
    /// face" answerable *at the pixel* instead of by the face's average depth.
    pub anchor: Vec3,
    pub normal: Vec3,
    /// How much light this face catches, from 0 (turned away) to 1 (square on).
    /// A flat fill times this is what makes a body read as a solid rather than
    /// as a wireframe with coloured panels.
    pub shade: f32,
}

/// One visible entity's screen-space geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameItem {
    pub entity: EntityId,
    pub emphasis: Emphasis,
    /// Farthest point of the item in world units from the eye; larger is farther.
    pub depth: f32,
    pub faces: Vec<FaceOutline>,
    pub edges: Vec<Polyline>,
}

/// Where the light comes from, in world units. A fixed direction means a body
/// looks the same from frame to frame; the face normals do the work of showing
/// shape.
pub const LIGHT: Vec3 = Vec3::new(-0.45, 0.8, 0.55);
/// How dark a face turned away from the light is allowed to get.
pub const AMBIENT: f32 = 0.55;

/// Flat shading for one face: the ambient floor plus the light it catches.
///
/// A face whose normal cannot be computed — a ring with no area, or one that
/// collapses in projection — gets the ambient value, so it still paints.
fn shade(ring: &[Vec3]) -> f32 {
    let normal = match maths::normal(ring) {
        Some(normal) => normal,
        None => return AMBIENT,
    };
    let towards = match LIGHT.normalize() {
        Some(light) => normal.dot(light).abs(),
        None => return AMBIENT,
    };
    AMBIENT + (1.0 - AMBIENT) * towards
}

/// Everything a host paints for one viewport.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub camera: CameraState,
    pub viewport: Viewport,
    /// Visible entities, back to front.
    pub items: Vec<FrameItem>,
}

impl Frame {
    /// Project a scene, or `None` when the camera and viewport cannot produce
    /// finite screen coordinates.
    ///
    /// A face or edge containing a point that cannot be projected is dropped;
    /// an entity left with no geometry gets no item.
    pub fn build(scene: &[SceneEntity], camera: &CameraState, viewport: Viewport) -> Option<Self> {
        Self::build_with(scene, camera, viewport, true)
    }

    /// A frame in which every edge is drawn, including the ones a face would
    /// cover: a wireframe shows the whole body, so nothing may be hidden.
    pub fn wireframe(
        scene: &[SceneEntity],
        camera: &CameraState,
        viewport: Viewport,
    ) -> Option<Self> {
        Self::build_with(scene, camera, viewport, false)
    }

    fn build_with(
        scene: &[SceneEntity],
        camera: &CameraState,
        viewport: Viewport,
        hide_edges: bool,
    ) -> Option<Self> {
        viewport.aspect()?;
        if !camera.is_usable() {
            return None;
        }

        let mut items = Vec::new();
        for entity in scene.iter().filter(|entity| entity.visible) {
            let mut item = FrameItem {
                entity: entity.id.clone(),
                emphasis: entity.emphasis,
                depth: 0.0,
                faces: Vec::new(),
                edges: Vec::new(),
            };
            // The same rule the GPU pipelines keep: a closed body's face whose material points away from
            // the eye is not drawn. This path has no depth buffer, so it sorts pieces back to front and
            // paints them — and at a grazing angle the far side's pieces tie with the near side's, which
            // showed as a patchwork of wedges. A scene that does not state its directions is drawn as it
            // always was.
            let stated = entity.closed && entity.face_normals.len() == entity.faces.len();
            for (piece, ring) in entity.faces.iter().enumerate() {
                if stated {
                    let centre = ring.iter().fold(Vec3::ZERO, |total, point| total + *point)
                        * (1.0 / ring.len() as f32);
                    if entity.face_normals[piece].dot(camera.view_from(centre)) < 0.0 {
                        continue;
                    }
                }
                let Some(outline) = project_outline(ring, camera, viewport) else {
                    continue;
                };
                item.depth = item.depth.max(outline.farthest);
                item.faces.push(FaceOutline {
                    face_index: entity.face_owners.get(piece).copied().unwrap_or(piece),
                    points: outline.points,
                    depth: outline.mean_depth,
                    anchor: ring.first().copied().unwrap_or(Vec3::ZERO),
                    normal: plane_normal(ring),
                    shade: shade(ring),
                });
            }
            for (edge_index, curve) in entity.edges.iter().enumerate() {
                let world = curve.sampled(camera, viewport);
                let Some(outline) = project_outline(&world, camera, viewport) else {
                    continue;
                };
                item.depth = item.depth.max(outline.farthest);
                // An edge behind a face of the same body is not on the body's
                // near side; painting it would draw the far half of the model
                // over the near half.
                let runs = if hide_edges {
                    visible_runs(&outline, camera, viewport, &item.faces)
                } else {
                    vec![outline.points]
                };
                for points in runs {
                    item.edges.push(Polyline { points, edge_index });
                }
            }
            for (i, band) in entity.bands.iter().enumerate() {
                let axis = band.normal;
                for quad in band.quads(camera, viewport) {
                    // A band's quads are its own pieces: the far half's material points away, and it is
                    // not drawn here either.
                    if entity.closed {
                        let centre = quad.iter().fold(Vec3::ZERO, |total, point| total + *point)
                            * (1.0 / quad.len() as f32);
                        let radial = (centre - band.low) - axis * (centre - band.low).dot(axis);
                        if let Some(radial) = radial.normalize() {
                            let outward = if band.outward { radial } else { radial * -1.0 };
                            if outward.dot(camera.view_from(centre)) < 0.0 {
                                continue;
                            }
                        }
                    }
                    let Some(outline) = project_outline(&quad, camera, viewport) else {
                        continue;
                    };
                    item.depth = item.depth.max(outline.farthest);
                    item.faces.push(FaceOutline {
                        face_index: entity.band_owners.get(i).copied().unwrap_or(i),
                        points: outline.points,
                        depth: outline.mean_depth,
                        anchor: quad.first().copied().unwrap_or(Vec3::ZERO),
                        normal: plane_normal(&quad),
                        shade: shade(&quad),
                    });
                }
            }
            if item.faces.is_empty() && item.edges.is_empty() {
                continue;
            }
            items.push(item);
        }

        // Back to front, with identity deciding ties so a frame is reproducible.
        items.sort_by(|left, right| {
            right
                .depth
                .total_cmp(&left.depth)
                .then_with(|| left.entity.cmp(&right.entity))
        });

        Some(Self {
            camera: *camera,
            viewport,
            items,
        })
    }
}

pub(crate) struct Outline {
    pub(crate) points: Vec<Point2>,
    pub(crate) depths: Vec<f32>,
    pub(crate) mean_depth: f32,
    pub(crate) farthest: f32,
}

/// The stretches of a projected line that no nearer face covers, each a
/// polyline of screen points.
///
/// This is a screen-space occlusion test rather than a depth buffer: a segment
/// whose midpoint falls inside a nearer face of the same body is behind it. It
/// is what keeps a hole's far rim from being drawn across the near wall.
fn visible_runs(
    outline: &Outline,
    camera: &CameraState,
    viewport: Viewport,
    faces: &[FaceOutline],
) -> Vec<Vec<Point2>> {
    let mut runs = Vec::new();
    let mut run: Vec<Point2> = Vec::new();
    for index in 0..outline.points.len().saturating_sub(1) {
        let (start, end) = (outline.points[index], outline.points[index + 1]);
        let depth = (outline.depths[index] + outline.depths[index + 1]) * 0.5;
        let middle = Point2::new((start.x + end.x) * 0.5, (start.y + end.y) * 0.5);
        if occluded(middle, depth, camera, viewport, faces) {
            if run.len() > 1 {
                runs.push(std::mem::take(&mut run));
            } else {
                run.clear();
            }
        } else {
            if run.is_empty() {
                run.push(start);
            }
            run.push(end);
        }
    }
    if run.len() > 1 {
        runs.push(run);
    }
    runs
}

/// Is this screen point behind one of these faces?
///
/// The answer is the depth of the face's own plane at that pixel, not the face's average: an
/// average is what made a rim on its own face a coin toss (dashes), and what let the far half of
/// a rim show through the wall it is behind. A plane is constant, so both stop.
fn occluded(
    point: Point2,
    depth: f32,
    camera: &CameraState,
    viewport: Viewport,
    faces: &[FaceOutline],
) -> bool {
    // A face's depth is its *mean*, so a rim drawn on it is a hair behind or in front of that
    // average depending on where the rim runs: comparing the two directly made the answer flip
    // from chord to chord. A face has to be nearer by a margin to hide what crosses it.
    faces.iter().any(|face| {
        if !face.contains(point) {
            return false;
        }
        let Some(hit) = camera.on_plane(point, viewport, face.anchor, face.normal) else {
            return false;
        };
        let Some(behind) = camera.project(hit, viewport) else {
            return false;
        };
        behind.depth + depth * 1e-3 < depth
    })
}

/// The plane a ring lies in, or +z when it is too small to say.
fn plane_normal(ring: &[Vec3]) -> Vec3 {
    let mut normal = Vec3::ZERO;
    for index in 0..ring.len() {
        let current = ring[index];
        let next = ring[(index + 1) % ring.len()];
        normal.x += (current.y - next.y) * (current.z + next.z);
        normal.y += (current.z - next.z) * (current.x + next.x);
        normal.z += (current.x - next.x) * (current.y + next.y);
    }
    normal.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0))
}

impl FaceOutline {
    /// Does this outline contain a screen point, by the even-odd rule?
    pub fn contains(&self, point: Point2) -> bool {
        let ring = &self.points;
        let mut inside = false;
        for (index, start) in ring.iter().enumerate() {
            let end = ring[(index + 1) % ring.len()];
            if (start.y > point.y) != (end.y > point.y) {
                let along = (point.y - start.y) / (end.y - start.y);
                if point.x < start.x + along * (end.x - start.x) {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

/// Project a world ring to screen points, or `None` when any point has no screen
/// position. Picking shares this with the frame, so both drop the same geometry.
pub(crate) fn project_outline(
    points: &[Vec3],
    camera: &CameraState,
    viewport: Viewport,
) -> Option<Outline> {
    if points.is_empty() {
        return None;
    }
    let mut screen = Vec::with_capacity(points.len());
    let mut depths = Vec::with_capacity(points.len());
    let mut total_depth = 0.0;
    let mut farthest = f32::NEG_INFINITY;
    for point in points {
        let projected = camera.project(*point, viewport)?;
        total_depth += projected.depth;
        farthest = farthest.max(projected.depth);
        screen.push(projected.screen);
        depths.push(projected.depth);
    }
    Some(Outline {
        points: screen,
        depths,
        mean_depth: total_depth / points.len() as f32,
        farthest,
    })
}

/// The outer boundary of a face that was drawn as several rings sharing edges.
///
/// A face is one thing to a pointer but many pieces to a fill: the top of a ring is forty-eight
/// quads, and outlining "one of them" outlines a sliver of it. An edge two pieces share is
/// interior and is dropped; what is left chains into the boundary, of which a face with a hole
/// has two rings.
pub fn boundary_rings(pieces: &[Vec<Vec3>]) -> Vec<Vec<Vec3>> {
    type Key = (u32, u32, u32);
    type Edge = (Vec3, Vec3);
    fn key(point: Vec3) -> Key {
        (point.x.to_bits(), point.y.to_bits(), point.z.to_bits())
    }
    let mut directed: std::collections::BTreeMap<(Key, Key), Edge> =
        std::collections::BTreeMap::new();
    for piece in pieces {
        for index in 0..piece.len() {
            let from = piece[index];
            let to = piece[(index + 1) % piece.len()];
            directed.entry((key(from), key(to))).or_insert((from, to));
        }
    }
    // An edge is on the boundary when the piece on the other side is not there.
    let boundary: Vec<Edge> = directed
        .iter()
        .filter(|((from, to), _)| !directed.contains_key(&(*to, *from)))
        .map(|(_, edge)| *edge)
        .collect();
    let mut next: std::collections::BTreeMap<Key, Vec<Edge>> = std::collections::BTreeMap::new();
    for (from, to) in &boundary {
        next.entry(key(*from)).or_default().push((*from, *to));
    }
    let mut rings: Vec<Vec<Vec3>> = Vec::new();
    let mut used = vec![false; boundary.len()];
    for start in 0..boundary.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut ring = vec![boundary[start].0, boundary[start].1];
        let mut tail = boundary[start].1;
        while key(tail) != key(ring[0]) {
            let Some(options) = next.get(&key(tail)) else {
                break;
            };
            let mut advanced = false;
            for (index, (from, to)) in boundary.iter().enumerate() {
                if used[index] || key(*from) != key(tail) {
                    continue;
                }
                used[index] = true;
                ring.push(*to);
                tail = *to;
                advanced = true;
                break;
            }
            let _ = options;
            if !advanced {
                break;
            }
        }
        // The walk ends where it started; a closed ring does not repeat its first point,
        // because the painter closes the path itself.
        if ring.len() >= 4 && key(ring[ring.len() - 1]) == key(ring[0]) {
            ring.pop();
        }
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    rings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_entity(id: &str) -> SceneEntity {
        SceneEntity {
            id: EntityId::new(id),
            visible: true,
            emphasis: Emphasis::Normal,
            closed: true,
            faces: Vec::new(),
            face_owners: Vec::new(),
            face_normals: Vec::new(),
            face_axes: Vec::new(),
            edges: Vec::new(),
            bands: Vec::new(),
            band_owners: Vec::new(),
            edge_owners: Vec::new(),
        }
    }

    #[test]
    fn projected_pieces_keep_the_model_face_and_edge_identity() {
        let mut entity = empty_entity("part");
        let ring = vec![
            Vec3::new(-1., 0., 0.),
            Vec3::new(1., 0., 0.),
            Vec3::new(0., 2., 0.),
        ];
        entity.faces.push(ring.clone());
        entity.face_owners.push(11);
        entity.edges.push(SceneCurve::line(ring[0], ring[1]));
        entity.edge_owners.push(11); // this is the FACE that bounds the edge
        let frame = Frame::wireframe(
            &[entity],
            &CameraState::default(),
            Viewport::new(900., 600.),
        )
        .unwrap();
        assert_eq!(frame.items[0].faces[0].face_index, 11);
        assert_eq!(frame.items[0].edges[0].edge_index, 0);
    }

    #[test]
    fn bounds_returns_none_for_empty_or_non_finite_entity() {
        let empty = empty_entity("empty");
        assert_eq!(empty.bounds(), None);

        let mut non_finite = empty_entity("nan");
        non_finite.faces.push(vec![
            Vec3::new(f32::NAN, 0.0, 0.0),
            Vec3::new(1.0, f32::INFINITY, 0.0),
        ]);
        non_finite.edges.push(SceneCurve::line(
            Vec3::new(f32::NEG_INFINITY, 0.0, 0.0),
            Vec3::new(0.0, f32::NAN, 1.0),
        ));
        non_finite.bands.push(SceneBand {
            low: Vec3::new(0.0, 0.0, f32::NAN),
            low_radius: 2.0,
            high: Vec3::new(0.0, 0.0, 5.0),
            high_radius: 2.0,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: std::f32::consts::TAU,
            outward: true,
        });
        assert_eq!(non_finite.bounds(), None);
    }

    #[test]
    fn bounds_spans_faces_edges_and_bands_and_ignores_non_finite_points() {
        let mut faces_only = empty_entity("faces");
        faces_only.visible = false;
        faces_only.faces.push(vec![
            Vec3::new(-2.0, -3.0, 1.0),
            Vec3::new(4.0, 5.0, -1.0),
            Vec3::new(f32::NAN, 999.0, 0.0),
        ]);
        let fb = faces_only.bounds().expect("faces bounds");
        assert_eq!(fb.min, Vec3::new(-2.0, -3.0, -1.0));
        assert_eq!(fb.max, Vec3::new(4.0, 5.0, 1.0));

        let mut edges_only = empty_entity("edges");
        edges_only.edges.push(SceneCurve::arc(
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            3.0,
            0.0,
            std::f32::consts::TAU,
        ));
        let eb = edges_only.bounds().expect("arc edge bounds");
        assert!((eb.min.x - 7.0).abs() < 1e-2, "min.x = {}", eb.min.x);
        assert!((eb.max.x - 13.0).abs() < 1e-2, "max.x = {}", eb.max.x);
        assert!((eb.min.y + 3.0).abs() < 1e-2, "min.y = {}", eb.min.y);
        assert!((eb.max.y - 3.0).abs() < 1e-2, "max.y = {}", eb.max.y);
        assert!((eb.min.z - 0.0).abs() < 1e-5);
        assert!((eb.max.z - 0.0).abs() < 1e-5);

        let mut bands_only = empty_entity("bands");
        bands_only.bands.push(SceneBand {
            low: Vec3::new(0.0, 0.0, -4.0),
            low_radius: 5.0,
            high: Vec3::new(0.0, 0.0, 6.0),
            high_radius: 2.0,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: std::f32::consts::TAU,
            outward: true,
        });
        let bb = bands_only.bounds().expect("band bounds");
        assert!((bb.min.x + 5.0).abs() < 1e-2);
        assert!((bb.max.x - 5.0).abs() < 1e-2);
        assert!((bb.min.y + 5.0).abs() < 1e-2);
        assert!((bb.max.y - 5.0).abs() < 1e-2);
        assert!((bb.min.z + 4.0).abs() < 1e-5);
        assert!((bb.max.z - 6.0).abs() < 1e-5);
    }

    #[test]
    fn edge_rings_samples_all_curve_variants_and_skips_non_finite() {
        let empty = empty_entity("empty");
        assert!(empty.edge_rings().is_empty());

        let mut entity = empty_entity("mixed");
        let line = SceneCurve::line(Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0));
        let arc = SceneCurve::arc(
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            3.0,
            0.0,
            std::f32::consts::TAU,
        );
        let ellipse = SceneCurve::ellipse(
            Vec3::new(0.0, 5.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            4.0,
            2.0,
            0.0,
            std::f32::consts::FRAC_PI_2,
        );
        let bad_line = SceneCurve::line(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        let bad_arc = SceneCurve::arc(
            Vec3::new(0.0, f32::INFINITY, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            1.0,
            0.0,
            1.0,
        );

        entity.edges = vec![line, bad_line, arc, bad_arc, ellipse];

        let rings = entity.edge_rings();
        assert_eq!(rings.len(), 3);
        assert_eq!(rings[0], line.sampled_between());
        assert_eq!(rings[1], arc.sampled_between());
        assert_eq!(rings[2], ellipse.sampled_between());
        assert_eq!(rings[0].len(), 2);
        assert_eq!(rings[1].len(), 65);
        assert_eq!(rings[2].len(), 65);
    }

    #[test]
    fn arc_segments_uses_perpendicular_axis_when_u_axis_is_foreshortened() {
        // Circle in the YZ plane (normal = +X): basis_of(+X) uses helper (+Y) so u = +Z, v = -Y.
        // Looking along the Front view (eye on +Z looking toward -Z), the u spoke (+Z) projects to
        // near zero screen length while v (-Y) spans the full vertical diameter.
        let mut camera = CameraState::new(Vec3::ZERO, 20.0);
        camera.set_named_view(crate::camera::NamedView::Front);
        let viewport = Viewport::new(800.0, 600.0);
        let arc = SceneCurve::arc(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            5.0,
            0.0,
            std::f32::consts::TAU,
        );
        let segs = arc.segments(&camera, viewport);
        assert!(
            segs >= 100,
            "edge-on u-axis must still pick up full vertical chord count, got {segs}"
        );
    }
}
