//! Deterministic B-Rep Hidden-Line Removal (HLR) and 2D drawing projection.
//!
//! Derives view-dependent 2D engineering curves (`Line`, `Arc`, `Circle`) from exact
//! B-Rep topology and surface silhouettes (analytic `Cylinder`, `Cone`, `Sphere`, plus
//! `Torus`, `Revolution`, `Extrusion`, `Offset`, and `Nurbs` surfaces by grid marching
//! with refined crossings), splitting and classifying segments into `Visible`, `Hidden`,
//! `Silhouette`, `Centerline`, and `Hatch` using exact 2D analytic splitting and BVH-accelerated
//! `SurfaceEval` ray-surface occlusion without hash-order non-determinism,
//! plus planar section views with 45-degree hatching, automatic dimensions, and engineering
//! drawing assembly.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_6, PI, SQRT_2, TAU};

use cadio_model::{
    Body, CurveDef, Domain, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3,
};
use serde::{Deserialize, Serialize};

use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;
use crate::tessellate::{Triangle, rings_of, tessellate_faces};

mod occlusion;
use occlusion::{FacePrep, OccludingFace, SceneFaceCache};
mod balloon;
mod bounds;
mod break_view;
mod classify;
mod extract;
mod section;
mod sheet;
mod silhouette;

pub use balloon::*;
use bounds::*;
pub use break_view::*;
use classify::*;
use extract::*;
use section::*;
pub use sheet::*;
use silhouette::*;

/// Orthographic or custom camera view direction for 2D drawing projection.
///
/// Every view defines a deterministic right-handed orthographic camera frame
/// `(right, up, view_forward)` where `view_forward` points from the viewer into the scene
/// (`depth = p · view_forward`, so smaller depth is closer to the viewer):
/// - [`ProjectionView::Front`]: `view_forward = -Y`, `right = +X`, `up = +Z`
/// - [`ProjectionView::Back`]: `view_forward = +Y`, `right = -X`, `up = +Z`
/// - [`ProjectionView::Top`]: `view_forward = -Z`, `right = +X`, `up = +Y`
/// - [`ProjectionView::Bottom`]: `view_forward = +Z`, `right = +X`, `up = -Y`
/// - [`ProjectionView::Right`]: `view_forward = -X`, `right = +Y`, `up = +Z`
/// - [`ProjectionView::Left`]: `view_forward = +X`, `right = -Y`, `up = +Z`
/// - [`ProjectionView::Iso`]: `view_forward = [-1, -1, -1].normalize()`, `right = (view_forward × +Z).normalize()`, `up = (right × view_forward).normalize()`
/// - [`ProjectionView::Custom`]: orthonormalized `(right, up, view_forward)` from `direction` and `up`
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum ProjectionView {
    Front,
    Top,
    Right,
    Back,
    Bottom,
    Left,
    Iso,
    Custom { direction: [f64; 3], up: [f64; 3] },
}

/// Visibility classification of a projected 2D drawing segment.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProjectedEdgeKind {
    /// Unoccluded B-Rep topological edge.
    Visible,
    /// Occluded edge or occluded silhouette segment behind a closer face.
    Hidden,
    /// Unoccluded analytic silhouette boundary of a curved face.
    Silhouette,
    /// Centerline axis or crosshair for circular and symmetric features.
    Centerline,
    /// Cross-section fill segment on a planar section cut.
    Hatch,
}

impl ProjectedEdgeKind {
    fn priority(self) -> u8 {
        match self {
            Self::Visible => 4,
            Self::Silhouette => 3,
            Self::Hidden => 2,
            Self::Centerline => 1,
            Self::Hatch => 0,
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::Visible => 0,
            Self::Silhouette => 1,
            Self::Hidden => 2,
            Self::Centerline => 3,
            Self::Hatch => 4,
        }
    }
}

/// A 2D curve in the projection plane `(u, v)`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum ProjectedCurve2D {
    Line {
        start: [f64; 2],
        end: [f64; 2],
    },
    Arc {
        center: [f64; 2],
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        ccw: bool,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
}

/// One classified 2D drawing segment with provenance back to its body and edge.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectedSegment {
    pub curve: ProjectedCurve2D,
    pub kind: ProjectedEdgeKind,
    pub source_body: String,
    pub source_edge: Option<String>,
}

/// Result of projecting one or more bodies into a 2D view.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DrawingProjection {
    pub view: ProjectionView,
    pub bounds_min: [f64; 2],
    pub bounds_max: [f64; 2],
    pub segments: Vec<ProjectedSegment>,
}

impl DrawingProjection {
    /// Width and height of the 2D projection bounding box.
    pub fn bounds_size(&self) -> [f64; 2] {
        if self.is_empty() {
            return [0.0, 0.0];
        }
        [
            (self.bounds_max[0] - self.bounds_min[0]).max(0.0),
            (self.bounds_max[1] - self.bounds_min[1]).max(0.0),
        ]
    }

    /// Whether the projection contains no segments.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }
}

/// Standard third-angle orthographic drawing sheet plus an isometric view.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OrthographicSheet {
    pub front: DrawingProjection,
    pub top: DrawingProjection,
    pub right: DrawingProjection,
    pub iso: DrawingProjection,
}

/// Planar cross-section definition in 3D model coordinates.
///
/// The plane passes through `origin` with unit `normal`. Geometry on the side
/// `normal · (p - origin) <= 0` is retained; material on the positive side
/// `normal · (p - origin) > 0` in front of the cut plane is clipped away.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SectionPlane {
    pub origin: [f64; 3],
    pub normal: [f64; 3],
}

impl SectionPlane {
    /// Construct a section plane from an origin and normal, normalizing the normal
    /// and rejecting zero-length or non-finite inputs.
    pub fn new(origin: [f64; 3], normal: [f64; 3]) -> Result<Self, KernelError> {
        if !origin.iter().all(|v| v.is_finite()) || !normal.iter().all(|v| v.is_finite()) {
            return Err(KernelError::Degenerate {
                what: "section plane origin and normal must be finite",
            });
        }
        let Some(unit) = Vector3::new(normal[0], normal[1], normal[2]).normalized() else {
            return Err(KernelError::Degenerate {
                what: "section plane normal must be non-zero",
            });
        };
        Ok(Self {
            origin,
            normal: [unit.x, unit.y, unit.z],
        })
    }

    /// Section plane parallel to the world XY plane (`normal = +Z`) at elevation `z`.
    pub fn xy(z: f64) -> Self {
        Self {
            origin: [0.0, 0.0, z],
            normal: [0.0, 0.0, 1.0],
        }
    }

    /// Section plane parallel to the world XZ plane (`normal = +Y`) at coordinate `y`.
    pub fn xz(y: f64) -> Self {
        Self {
            origin: [0.0, y, 0.0],
            normal: [0.0, 1.0, 0.0],
        }
    }

    /// Section plane parallel to the world YZ plane (`normal = +X`) at coordinate `x`.
    pub fn yz(x: f64) -> Self {
        Self {
            origin: [x, 0.0, 0.0],
            normal: [1.0, 0.0, 0.0],
        }
    }

    fn validated_frame(self) -> Option<(Point3, Vector3)> {
        if !self.origin.iter().all(|v| v.is_finite()) || !self.normal.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let unit = Vector3::new(self.normal[0], self.normal[1], self.normal[2]).normalized()?;
        Some((
            Point3::new(self.origin[0], self.origin[1], self.origin[2]),
            unit,
        ))
    }
}

/// Automatic 2D engineering drawing annotation primitive.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum DrawingDimension {
    Linear {
        start: [f64; 2],
        end: [f64; 2],
        offset_pos: [f64; 2],
        value: f64,
        label: String,
    },
    Diameter {
        center: [f64; 2],
        radius: f64,
        leader_angle: f64,
        value: f64,
        label: String,
    },
    Centerline {
        start: [f64; 2],
        end: [f64; 2],
    },
}

/// Deterministic set of 2D dimensions and centerlines derived for a view projection.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DrawingAnnotations {
    pub dimensions: Vec<DrawingDimension>,
}

/// Engineering drawing title-block metadata.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TitleBlock {
    pub title: String,
    pub part_number: String,
    pub author: String,
    pub revision: String,
    pub unit_label: String,
    pub scale_label: String,
}

impl Default for TitleBlock {
    fn default() -> Self {
        Self {
            title: "Engineering Drawing".to_owned(),
            part_number: "CADIO-001".to_owned(),
            author: "Cadio".to_owned(),
            revision: "A".to_owned(),
            unit_label: "mm".to_owned(),
            scale_label: "1:1".to_owned(),
        }
    }
}

/// Complete 2D engineering drawing package combining orthographic views, annotations,
/// optional section view, and title block metadata.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EngineeringDrawing {
    pub title_block: TitleBlock,
    pub sheet: OrthographicSheet,
    pub front_annotations: DrawingAnnotations,
    pub top_annotations: DrawingAnnotations,
    pub right_annotations: DrawingAnnotations,
    pub section: Option<DrawingProjection>,
    pub section_annotations: Option<DrawingAnnotations>,
}

/// Project a single B-Rep `Body` into a 2D drawing view with hidden-line removal.
pub fn project_body(
    body: &Body,
    body_id: &str,
    view: ProjectionView,
    tol: Tolerance,
) -> DrawingProjection {
    project_scene(&[(body_id, body)], view, tol)
}

/// Project a scene of named B-Rep bodies into a 2D drawing view with mutual occlusion.
pub fn project_scene(
    bodies: &[(&str, &Body)],
    view: ProjectionView,
    tol: Tolerance,
) -> DrawingProjection {
    project_scene_internal(bodies, None, view, tol)
}

/// Project a planar cross-section view of a scene of named B-Rep bodies.
///
/// Clips solids to the retained half-space `section.normal · (p - section.origin) <= 0`,
/// extracts cut-plane boundary loops, fills cut interiors deterministically with 45-degree
/// [`ProjectedEdgeKind::Hatch`] line segments, and projects remaining HLR edges.
pub fn project_section_view(
    scene: &[(&str, &Body)],
    section: SectionPlane,
    view: ProjectionView,
    tolerance: Tolerance,
) -> DrawingProjection {
    let Some(frame) = section.validated_frame() else {
        return DrawingProjection {
            view,
            bounds_min: [0.0, 0.0],
            bounds_max: [0.0, 0.0],
            segments: Vec::new(),
        };
    };
    project_scene_internal(scene, Some(frame), view, tolerance)
}

/// Generate a standard orthographic sheet (`front`, `top`, `right`, `iso`) for a scene.
pub fn orthographic_sheet(bodies: &[(&str, &Body)], tol: Tolerance) -> OrthographicSheet {
    let cache = SceneFaceCache::new(bodies, tol);
    OrthographicSheet {
        front: project_scene_with_cache(bodies, None, ProjectionView::Front, tol, &cache),
        top: project_scene_with_cache(bodies, None, ProjectionView::Top, tol, &cache),
        right: project_scene_with_cache(bodies, None, ProjectionView::Right, tol, &cache),
        iso: project_scene_with_cache(bodies, None, ProjectionView::Iso, tol, &cache),
    }
}

/// Derive deterministic overall dimensions, circular diameter callouts, and orthogonal
/// centerlines from a [`DrawingProjection`].
pub fn auto_annotate_projection(proj: &DrawingProjection) -> DrawingAnnotations {
    if proj.is_empty() {
        return DrawingAnnotations::default();
    }

    let geom_segments: Vec<ProjectedSegment> = proj
        .segments
        .iter()
        .filter(|s| {
            !matches!(
                s.kind,
                ProjectedEdgeKind::Hatch | ProjectedEdgeKind::Centerline
            )
        })
        .cloned()
        .collect();
    let (bounds_min, bounds_max) = if geom_segments.is_empty() {
        (proj.bounds_min, proj.bounds_max)
    } else {
        compute_bounds(&geom_segments)
    };

    let width = (bounds_max[0] - bounds_min[0]).max(0.0);
    let height = (bounds_max[1] - bounds_min[1]).max(0.0);
    let diag = width.hypot(height);
    let dim_tol = (diag * 1e-6).max(1e-7);

    let mut dimensions = Vec::new();
    let offset = (width.max(height) * 0.15).max(diag * 0.08).max(1e-3);

    if width > dim_tol {
        dimensions.push(DrawingDimension::Linear {
            start: [bounds_min[0], bounds_min[1]],
            end: [bounds_max[0], bounds_min[1]],
            offset_pos: [
                0.5 * (bounds_min[0] + bounds_max[0]),
                bounds_min[1] - offset,
            ],
            value: width,
            label: format!("{width:.2}"),
        });
    }
    if height > dim_tol {
        dimensions.push(DrawingDimension::Linear {
            start: [bounds_max[0], bounds_min[1]],
            end: [bounds_max[0], bounds_max[1]],
            offset_pos: [
                bounds_max[0] + offset,
                0.5 * (bounds_min[1] + bounds_max[1]),
            ],
            value: height,
            label: format!("{height:.2}"),
        });
    }

    let circles = extract_projected_circles(&geom_segments, dim_tol);
    // Group deduplicated circles by unique center so orthogonal centerlines are emitted once
    // per center and concentric radii get cleanly staggered diameter leader angles.
    let mut center_groups: Vec<([f64; 2], Vec<f64>)> = Vec::new();
    for (center, radius) in circles {
        if let Some(group) = center_groups
            .iter_mut()
            .find(|(gc, _)| dist_2d(*gc, center) <= dim_tol)
        {
            if !group.1.iter().any(|r| (*r - radius).abs() <= dim_tol) {
                group.1.push(radius);
            }
        } else {
            center_groups.push((center, vec![radius]));
        }
    }

    for (center, mut radii) in center_groups {
        radii.sort_by(f64::total_cmp);
        let max_r = radii.last().copied().unwrap_or(0.0);
        if max_r <= dim_tol {
            continue;
        }
        let ext = max_r * 1.25;
        dimensions.push(DrawingDimension::Centerline {
            start: [center[0] - ext, center[1]],
            end: [center[0] + ext, center[1]],
        });
        dimensions.push(DrawingDimension::Centerline {
            start: [center[0], center[1] - ext],
            end: [center[0], center[1] + ext],
        });
        for (idx, radius) in radii.into_iter().enumerate() {
            let diameter = 2.0 * radius;
            let leader_angle = normalize_angle(FRAC_PI_4 + (idx as f64) * FRAC_PI_6);
            dimensions.push(DrawingDimension::Diameter {
                center,
                radius,
                leader_angle,
                value: diameter,
                label: format!("Ø{diameter:.2}"),
            });
        }
    }

    DrawingAnnotations { dimensions }
}

/// Build a complete [`EngineeringDrawing`] for a scene with automatic annotations and an
/// optional section view.
pub fn build_engineering_drawing(
    scene: &[(&str, &Body)],
    title_block: TitleBlock,
    section: Option<(SectionPlane, ProjectionView)>,
    tolerance: Tolerance,
) -> EngineeringDrawing {
    let sheet = orthographic_sheet(scene, tolerance);
    let front_annotations = auto_annotate_projection(&sheet.front);
    let top_annotations = auto_annotate_projection(&sheet.top);
    let right_annotations = auto_annotate_projection(&sheet.right);
    let (section_proj, section_annotations) = match section {
        Some((plane, view)) => {
            let proj = project_section_view(scene, plane, view, tolerance);
            let ann = auto_annotate_projection(&proj);
            (Some(proj), Some(ann))
        }
        None => (None, None),
    };
    EngineeringDrawing {
        title_block,
        sheet,
        front_annotations,
        top_annotations,
        right_annotations,
        section: section_proj,
        section_annotations,
    }
}

fn project_scene_internal(
    bodies: &[(&str, &Body)],
    section: Option<(Point3, Vector3)>,
    view: ProjectionView,
    tol: Tolerance,
) -> DrawingProjection {
    let cache = SceneFaceCache::new(bodies, tol);
    project_scene_with_cache(bodies, section, view, tol, &cache)
}

fn project_scene_with_cache<'a>(
    bodies: &[(&str, &'a Body)],
    section: Option<(Point3, Vector3)>,
    view: ProjectionView,
    tol: Tolerance,
    cache: &SceneFaceCache<'a>,
) -> DrawingProjection {
    let basis = CameraBasis::from_view(view);
    if bodies.is_empty() {
        return DrawingProjection {
            view,
            bounds_min: [0.0, 0.0],
            bounds_max: [0.0, 0.0],
            segments: Vec::new(),
        };
    }

    let scene_scale = compute_scene_scale(bodies);
    let linear_tol = if tol.linear().is_finite() && tol.linear() > 0.0 {
        tol.linear()
    } else {
        Tolerance::for_scale(scene_scale).linear()
    };
    let ang_tol = if tol.angular().is_finite() && tol.angular() > 0.0 {
        tol.angular()
    } else {
        1e-9
    };
    let tol_2d = linear_tol.max(scene_scale * 1e-9);
    let depth_eps = (linear_tol * 16.0).max(scene_scale * 1e-6);
    let area_eps = tol_2d * tol_2d * 1e-4;
    let plane_eps = (linear_tol * 4.0).max(scene_scale * 1e-8);

    let mut cut_caps = Vec::new();
    let mut candidates = Vec::new();
    let mut body_cut_loops: Vec<BodyCutLoops> = Vec::new();

    if let Some((sec_origin, sec_normal)) = section {
        let (cut_u, cut_v) = CurveDef::basis(sec_normal);
        for (body_index, (body_id, body)) in bodies.iter().enumerate() {
            let cut = clip_body_for_section(
                body, body_index, body_id, sec_origin, sec_normal, cut_u, cut_v, &basis, tol,
                tol_2d, ang_tol, plane_eps, area_eps,
            );
            let has_geometry = cut.has_geometry;
            if let Some(cap) = cut.cut_cap {
                cut_caps.push(cap);
            }
            candidates.extend(cut.cut_boundary_candidates);
            if !cut.loops_2d.is_empty() {
                body_cut_loops.push(BodyCutLoops {
                    body_index,
                    body_id: (*body_id).to_owned(),
                    loops: cut.loops_2d,
                });
            }
            if has_geometry {
                extract_body_edges(
                    body,
                    body_index,
                    body_id,
                    &basis,
                    Some((sec_origin, sec_normal, plane_eps)),
                    tol,
                    tol_2d,
                    ang_tol,
                    &mut candidates,
                );
                extract_body_silhouettes(
                    body,
                    body_index,
                    body_id,
                    &basis,
                    Some((sec_origin, sec_normal, plane_eps)),
                    tol,
                    tol_2d,
                    ang_tol,
                    cache,
                    &mut candidates,
                );
            }
        }
    } else {
        for (body_index, (body_id, body)) in bodies.iter().enumerate() {
            extract_body_edges(
                body,
                body_index,
                body_id,
                &basis,
                None,
                tol,
                tol_2d,
                ang_tol,
                &mut candidates,
            );
            extract_body_silhouettes(
                body,
                body_index,
                body_id,
                &basis,
                None,
                tol,
                tol_2d,
                ang_tol,
                cache,
                &mut candidates,
            );
        }
    }

    let occluding_faces = collect_occluding_faces(bodies, &basis, tol, tol_2d, cache);
    let face_index = FaceOccluderIndex::build(
        occluding_faces,
        cut_caps,
        section.map(|(o, n)| (o, n, plane_eps)),
        &basis,
        scene_scale,
        tol,
        tol_2d,
    );
    let splitter_index = SplitterIndex::build(&candidates, &basis, tol_2d);

    let mut raw_segments = Vec::new();
    for candidate in &candidates {
        classify_candidate(
            candidate,
            &face_index,
            &splitter_index,
            &basis,
            tol_2d,
            depth_eps,
            &mut raw_segments,
        );
    }

    if let Some((sec_origin, sec_normal)) = section
        && sec_normal.dot(basis.forward) < -1e-6
        && !body_cut_loops.is_empty()
    {
        generate_section_hatch_segments(
            &body_cut_loops,
            sec_origin,
            sec_normal,
            &face_index,
            &splitter_index,
            &basis,
            tol_2d,
            depth_eps,
            &mut raw_segments,
        );
    }

    let merged = merge_adjacent_segments(raw_segments, tol_2d, ang_tol);
    let mut segments = deduplicate_segments(merged, tol_2d, ang_tol);
    sort_segments_canonically(&mut segments);

    let (bounds_min, bounds_max) = compute_bounds(&segments);
    DrawingProjection {
        view,
        bounds_min,
        bounds_max,
        segments,
    }
}

/// Project a 3D world point `[x, y, z]` into the 2D `(u, v)` plane of `view` using the
/// exact HLR camera basis.
pub fn project_point_to_view(point: [f64; 3], view: ProjectionView) -> [f64; 2] {
    let basis = CameraBasis::from_view(view);
    let p = Vector3::new(point[0], point[1], point[2]);
    [p.dot(basis.right), p.dot(basis.up)]
}

#[derive(Clone, Copy, Debug)]
struct CameraBasis {
    right: Vector3,
    up: Vector3,
    forward: Vector3,
}

impl CameraBasis {
    fn from_view(view: ProjectionView) -> Self {
        match view {
            ProjectionView::Front => Self {
                right: Vector3::new(1.0, 0.0, 0.0),
                up: Vector3::new(0.0, 0.0, 1.0),
                forward: Vector3::new(0.0, -1.0, 0.0),
            },
            ProjectionView::Back => Self {
                right: Vector3::new(-1.0, 0.0, 0.0),
                up: Vector3::new(0.0, 0.0, 1.0),
                forward: Vector3::new(0.0, 1.0, 0.0),
            },
            ProjectionView::Top => Self {
                right: Vector3::new(1.0, 0.0, 0.0),
                up: Vector3::new(0.0, 1.0, 0.0),
                forward: Vector3::new(0.0, 0.0, -1.0),
            },
            ProjectionView::Bottom => Self {
                right: Vector3::new(1.0, 0.0, 0.0),
                up: Vector3::new(0.0, -1.0, 0.0),
                forward: Vector3::new(0.0, 0.0, 1.0),
            },
            ProjectionView::Right => Self {
                right: Vector3::new(0.0, 1.0, 0.0),
                up: Vector3::new(0.0, 0.0, 1.0),
                forward: Vector3::new(-1.0, 0.0, 0.0),
            },
            ProjectionView::Left => Self {
                right: Vector3::new(0.0, -1.0, 0.0),
                up: Vector3::new(0.0, 0.0, 1.0),
                forward: Vector3::new(1.0, 0.0, 0.0),
            },
            ProjectionView::Iso => {
                Self::from_direction(Vector3::new(-1.0, -1.0, -1.0), Vector3::new(0.0, 0.0, 1.0))
            }
            ProjectionView::Custom { direction, up } => Self::from_direction(
                Vector3::new(direction[0], direction[1], direction[2]),
                Vector3::new(up[0], up[1], up[2]),
            ),
        }
    }

    fn from_direction(direction: Vector3, up_hint: Vector3) -> Self {
        let forward = direction
            .normalized()
            .unwrap_or(Vector3::new(0.0, -1.0, 0.0));
        let mut up = up_hint.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        if forward.cross(up).length() <= 1e-12 {
            up = if forward.z.abs() < 0.9 {
                Vector3::new(0.0, 0.0, 1.0)
            } else {
                Vector3::new(0.0, 1.0, 0.0)
            };
        }
        let right = forward
            .cross(up)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let ortho_up = right
            .cross(forward)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        Self {
            right,
            up: ortho_up,
            forward,
        }
    }

    fn project(&self, p: Point3) -> ([f64; 2], f64) {
        let v = Vector3::from(p);
        ([v.dot(self.right), v.dot(self.up)], v.dot(self.forward))
    }
}

struct CutCapOccluder {
    body_index: usize,
    face_id: EntityId,
    loops_2d: Vec<Vec<[f64; 2]>>,
    min_2d: [f64; 2],
    max_2d: [f64; 2],
    min_depth: f64,
}

struct FaceOccluderIndex<'a, 'c> {
    faces: Vec<OccludingFace<'a, 'c>>,
    face_bvh: Bvh,
    cut_caps: Vec<CutCapOccluder>,
    section: Option<(Point3, Vector3, f64)>,
    basis: CameraBasis,
    min_ray_z: f64,
    inv_tol: f64,
    tol_2d: f64,
    scene_scale: f64,
}

impl<'a, 'c> FaceOccluderIndex<'a, 'c> {
    fn build(
        mut faces: Vec<OccludingFace<'a, 'c>>,
        cut_caps: Vec<CutCapOccluder>,
        section: Option<(Point3, Vector3, f64)>,
        basis: &CameraBasis,
        scene_scale: f64,
        tol: Tolerance,
        tol_2d: f64,
    ) -> Self {
        // Sort occluders strictly front-to-back by `min_depth` (breaking ties deterministically)
        // so `face_bvh.query_aabb` returns candidates closest-first and terminates early on hits.
        faces.sort_by(|a, b| {
            a.min_depth
                .total_cmp(&b.min_depth)
                .then_with(|| a.body_index.cmp(&b.body_index))
                .then_with(|| a.face.id.cmp(&b.face.id))
        });
        let mut min_ray_z = 0.0_f64;
        for f in &faces {
            if f.min_depth.is_finite() {
                min_ray_z = min_ray_z.min(f.min_depth);
            }
        }
        let min_ray_z = min_ray_z - scene_scale.max(1.0);
        let mut items = Vec::with_capacity(faces.len());
        for (idx, f) in faces.iter().enumerate() {
            let z_lo = if f.min_depth.is_finite() {
                f.min_depth
            } else {
                min_ray_z
            };
            let aabb = Aabb3::new(
                Point3::new(f.min_2d[0], f.min_2d[1], z_lo),
                Point3::new(f.max_2d[0], f.max_2d[1], z_lo),
            );
            items.push((idx, aabb));
        }
        let face_bvh = Bvh::build(&items);
        let inv_tol = tol.linear().max(scene_scale * 1e-6).max(1e-6);
        Self {
            faces,
            face_bvh,
            cut_caps,
            section,
            basis: *basis,
            min_ray_z,
            inv_tol,
            tol_2d,
            scene_scale,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum SplitPrimitive {
    Line {
        start: [f64; 2],
        end: [f64; 2],
        min_depth: f64,
    },
    Arc {
        center: [f64; 2],
        radius: f64,
        depth: f64,
        start_angle: f64,
        sweep: f64,
        is_full: bool,
    },
}

struct SplitterIndex {
    primitives: Vec<SplitPrimitive>,
    bvh: Bvh,
    min_z: f64,
}

impl SplitterIndex {
    fn build(candidates: &[CandidateEdge], basis: &CameraBasis, tol_2d: f64) -> Self {
        let mut primitives = Vec::new();
        let mut items = Vec::new();
        let mut min_z = f64::INFINITY;
        for cand in candidates {
            match &cand.curve {
                CandidateCurve::Polyline(pts) => {
                    for pair in pts.windows(2) {
                        let (q0, z0) = basis.project(pair[0]);
                        let (q1, z1) = basis.project(pair[1]);
                        if dist_2d(q0, q1) <= tol_2d {
                            continue;
                        }
                        let idx = primitives.len();
                        let depth = z0.min(z1);
                        if depth.is_finite() {
                            min_z = min_z.min(depth);
                        }
                        primitives.push(SplitPrimitive::Line {
                            start: q0,
                            end: q1,
                            min_depth: depth,
                        });
                        let z = if depth.is_finite() { depth } else { 0.0 };
                        items.push((
                            idx,
                            Aabb3::new(
                                Point3::new(q0[0].min(q1[0]), q0[1].min(q1[1]), z),
                                Point3::new(q0[0].max(q1[0]), q0[1].max(q1[1]), z),
                            ),
                        ));
                    }
                }
                CandidateCurve::CoplanarCircle {
                    center,
                    radius,
                    depth,
                    start_angle,
                    sweep,
                    is_full,
                } => {
                    if *radius <= tol_2d {
                        continue;
                    }
                    let idx = primitives.len();
                    if depth.is_finite() {
                        min_z = min_z.min(*depth);
                    }
                    primitives.push(SplitPrimitive::Arc {
                        center: *center,
                        radius: *radius,
                        depth: *depth,
                        start_angle: *start_angle,
                        sweep: *sweep,
                        is_full: *is_full,
                    });
                    let z = if depth.is_finite() { *depth } else { 0.0 };
                    items.push((
                        idx,
                        Aabb3::new(
                            Point3::new(center[0] - radius, center[1] - radius, z),
                            Point3::new(center[0] + radius, center[1] + radius, z),
                        ),
                    ));
                }
            }
        }
        let bvh = Bvh::build(&items);
        Self {
            primitives,
            bvh,
            min_z: if min_z.is_finite() { min_z - 1.0 } else { -1.0 },
        }
    }

    fn visit(
        &self,
        min_2d: [f64; 2],
        max_2d: [f64; 2],
        max_z: f64,
        pad: f64,
        mut f: impl FnMut(usize),
    ) {
        if max_z < self.min_z {
            return;
        }
        let q = Aabb3::new(
            Point3::new(min_2d[0] - pad, min_2d[1] - pad, self.min_z),
            Point3::new(max_2d[0] + pad, max_2d[1] + pad, max_z),
        );
        self.bvh.visit_aabb(q, |idx| {
            f(idx);
            true
        });
    }
}

#[derive(Clone, Debug)]
enum CandidateCurve {
    Polyline(Vec<Point3>),
    CoplanarCircle {
        center: [f64; 2],
        radius: f64,
        depth: f64,
        start_angle: f64,
        sweep: f64,
        is_full: bool,
    },
}

#[derive(Clone, Debug)]
struct CandidateEdge {
    body_index: usize,
    source_body: String,
    source_edge: Option<String>,
    adjacent_faces: Vec<EntityId>,
    base_kind: ProjectedEdgeKind,
    curve: CandidateCurve,
}

fn compute_scene_scale(bodies: &[(&str, &Body)]) -> f64 {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    let mut any = false;
    for (_, body) in bodies {
        for vertex in &body.vertices {
            any = true;
            let p = vertex.point;
            low[0] = low[0].min(p.x);
            low[1] = low[1].min(p.y);
            low[2] = low[2].min(p.z);
            high[0] = high[0].max(p.x);
            high[1] = high[1].max(p.y);
            high[2] = high[2].max(p.z);
        }
    }
    if !any {
        return 1.0;
    }
    let dx = high[0] - low[0];
    let dy = high[1] - low[1];
    let dz = high[2] - low[2];
    (dx * dx + dy * dy + dz * dz).sqrt().max(1.0)
}
