//! Deterministic B-Rep Hidden-Line Removal (HLR) and 2D drawing projection.
//!
//! Derives view-dependent 2D engineering curves (`Line`, `Arc`, `Circle`) from exact
//! B-Rep topology and analytic surface silhouettes (`Cylinder`, `Cone`, `Sphere`),
//! splitting and classifying segments into `Visible`, `Hidden`, `Silhouette`, `Centerline`,
//! and `Hatch` using exact 2D analytic splitting and BVH-accelerated `SurfaceEval` ray-surface
//! occlusion without hash-order non-determinism,
//! plus planar section views with 45-degree hatching, automatic dimensions, and engineering
//! drawing assembly.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_6, PI, SQRT_2, TAU};

use cadio_model::{
    Body, CurveDef, Domain, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3,
};
use serde::{Deserialize, Serialize};

use crate::classify::{PreparedFaceTrim, PreparedRayFace};
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;
use crate::tessellate::{Triangle, rings_of, tessellate_faces};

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
    OrthographicSheet {
        front: project_scene(bodies, ProjectionView::Front, tol),
        top: project_scene(bodies, ProjectionView::Top, tol),
        right: project_scene(bodies, ProjectionView::Right, tol),
        iso: project_scene(bodies, ProjectionView::Iso, tol),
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
    let linear_tol = if tol.linear.is_finite() && tol.linear > 0.0 {
        tol.linear
    } else {
        Tolerance::for_scale(scene_scale).linear
    };
    let ang_tol = if tol.angular.is_finite() && tol.angular > 0.0 {
        tol.angular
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
                &mut candidates,
            );
        }
    }

    let occluding_faces = collect_occluding_faces(bodies, &basis, tol, tol_2d);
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

struct OccludingFace<'a> {
    body_index: usize,
    body: &'a Body,
    face: &'a Face,
    surface: &'a SurfaceDef,
    is_planar: bool,
    min_2d: [f64; 2],
    max_2d: [f64; 2],
    min_depth: f64,
    ray_face: Option<PreparedRayFace<'a>>,
    analytic_trim: std::cell::OnceCell<Option<PreparedFaceTrim<'a>>>,
}

struct CutCapOccluder {
    body_index: usize,
    face_id: EntityId,
    loops_2d: Vec<Vec<[f64; 2]>>,
    min_2d: [f64; 2],
    max_2d: [f64; 2],
    min_depth: f64,
}

struct FaceOccluderIndex<'a> {
    faces: Vec<OccludingFace<'a>>,
    face_bvh: Bvh,
    cut_caps: Vec<CutCapOccluder>,
    section: Option<(Point3, Vector3, f64)>,
    basis: CameraBasis,
    min_ray_z: f64,
    tol: Tolerance,
    inv_tol: f64,
    tol_2d: f64,
    scene_scale: f64,
}

impl<'a> FaceOccluderIndex<'a> {
    fn build(
        faces: Vec<OccludingFace<'a>>,
        cut_caps: Vec<CutCapOccluder>,
        section: Option<(Point3, Vector3, f64)>,
        basis: &CameraBasis,
        scene_scale: f64,
        tol: Tolerance,
        tol_2d: f64,
    ) -> Self {
        let mut items = Vec::with_capacity(faces.len());
        let mut min_ray_z = 0.0_f64;
        for (idx, f) in faces.iter().enumerate() {
            if f.min_depth.is_finite() {
                min_ray_z = min_ray_z.min(f.min_depth);
            }
            let aabb = Aabb3::new(
                Point3::new(f.min_2d[0], f.min_2d[1], 0.0),
                Point3::new(f.max_2d[0], f.max_2d[1], 0.0),
            );
            items.push((idx, aabb));
        }
        let face_bvh = Bvh::build(&items);
        let inv_tol = tol.linear.max(scene_scale * 1e-6).max(1e-6);
        Self {
            faces,
            face_bvh,
            cut_caps,
            section,
            basis: *basis,
            min_ray_z: min_ray_z - scene_scale.max(1.0),
            tol,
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
}

impl SplitterIndex {
    fn build(candidates: &[CandidateEdge], basis: &CameraBasis, tol_2d: f64) -> Self {
        let mut primitives = Vec::new();
        let mut items = Vec::new();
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
                        primitives.push(SplitPrimitive::Line {
                            start: q0,
                            end: q1,
                            min_depth: z0.min(z1),
                        });
                        items.push((
                            idx,
                            Aabb3::new(
                                Point3::new(q0[0].min(q1[0]), q0[1].min(q1[1]), 0.0),
                                Point3::new(q0[0].max(q1[0]), q0[1].max(q1[1]), 0.0),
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
                    primitives.push(SplitPrimitive::Arc {
                        center: *center,
                        radius: *radius,
                        depth: *depth,
                        start_angle: *start_angle,
                        sweep: *sweep,
                        is_full: *is_full,
                    });
                    items.push((
                        idx,
                        Aabb3::new(
                            Point3::new(center[0] - radius, center[1] - radius, 0.0),
                            Point3::new(center[0] + radius, center[1] + radius, 0.0),
                        ),
                    ));
                }
            }
        }
        let bvh = Bvh::build(&items);
        Self { primitives, bvh }
    }

    fn query(&self, min_2d: [f64; 2], max_2d: [f64; 2], pad: f64) -> Vec<usize> {
        let q = Aabb3::new(
            Point3::new(min_2d[0] - pad, min_2d[1] - pad, -1.0),
            Point3::new(max_2d[0] + pad, max_2d[1] + pad, 1.0),
        );
        self.bvh.query_aabb(q)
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

fn collect_occluding_faces<'a>(
    bodies: &[(&str, &'a Body)],
    basis: &CameraBasis,
    tol: Tolerance,
    tol_2d: f64,
) -> Vec<OccludingFace<'a>> {
    let mut faces = Vec::new();
    for (body_index, (_, body)) in bodies.iter().enumerate() {
        for shell in &body.shells {
            for face in &shell.faces {
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                if let SurfaceDef::Plane { normal, .. } = surface {
                    let oriented_n = if face.sense == Sense::Forward {
                        *normal
                    } else {
                        *normal * -1.0
                    };
                    if oriented_n.dot(basis.forward) >= -1e-12 {
                        continue;
                    }
                }
                let Some((min_2d, max_2d, min_depth)) =
                    compute_face_2d_bounds(body, face, surface, basis, tol, tol_2d)
                else {
                    continue;
                };
                let ray_face = matches!(
                    surface,
                    SurfaceDef::Torus { .. }
                        | SurfaceDef::Revolution { .. }
                        | SurfaceDef::Extrusion { .. }
                        | SurfaceDef::Offset { .. }
                        | SurfaceDef::Nurbs(_)
                )
                .then(|| PreparedRayFace::new(body, face, tol))
                .flatten();
                faces.push(OccludingFace {
                    body_index,
                    body,
                    face,
                    surface,
                    is_planar: matches!(surface, SurfaceDef::Plane { .. }),
                    min_2d,
                    max_2d,
                    min_depth,
                    ray_face,
                    analytic_trim: std::cell::OnceCell::new(),
                });
            }
        }
    }
    faces
}

fn compute_face_2d_bounds(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    basis: &CameraBasis,
    _tol: Tolerance,
    tol_2d: f64,
) -> Option<([f64; 2], [f64; 2], f64)> {
    let mut min_2d = [f64::INFINITY; 2];
    let mut max_2d = [f64::NEG_INFINITY; 2];
    let mut min_depth = f64::INFINITY;
    let mut any = false;

    let mut add_point = |p: Point3| {
        let (q, z) = basis.project(p);
        min_2d[0] = min_2d[0].min(q[0]);
        min_2d[1] = min_2d[1].min(q[1]);
        max_2d[0] = max_2d[0].max(q[0]);
        max_2d[1] = max_2d[1].max(q[1]);
        min_depth = min_depth.min(z);
        any = true;
    };

    let mut loop_points = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if let Some(edge) = body.edge(coedge.edge) {
                for &v in &edge.vertices {
                    if let Some(vert) = body.vertex(v) {
                        add_point(vert.point);
                        loop_points.push(vert.point);
                    }
                }
                if let Some(curve) = body.curve(edge.curve) {
                    for k in 0..=8 {
                        let pt = curve.point_at(k as f64 / 8.0);
                        add_point(pt);
                        loop_points.push(pt);
                    }
                }
            }
        }
    }

    expand_bounds_for_surface(
        body,
        face,
        surface,
        basis,
        &loop_points,
        &mut min_2d,
        &mut max_2d,
        &mut min_depth,
        &mut any,
    );

    if !any {
        return None;
    }
    let diag = (max_2d[0] - min_2d[0]).hypot(max_2d[1] - min_2d[1]);
    let pad = (diag * 0.01).max(tol_2d * 16.0);
    Some((
        [min_2d[0] - pad, min_2d[1] - pad],
        [max_2d[0] + pad, max_2d[1] + pad],
        min_depth - pad,
    ))
}

fn add_point_to_bounds(
    p: Point3,
    basis: &CameraBasis,
    min_2d: &mut [f64; 2],
    max_2d: &mut [f64; 2],
    min_depth: &mut f64,
    any: &mut bool,
) {
    let (q, z) = basis.project(p);
    min_2d[0] = min_2d[0].min(q[0]);
    min_2d[1] = min_2d[1].min(q[1]);
    max_2d[0] = max_2d[0].max(q[0]);
    max_2d[1] = max_2d[1].max(q[1]);
    *min_depth = min_depth.min(z);
    *any = true;
}

#[allow(clippy::too_many_arguments)]
fn add_cylinder_caps_to_bounds(
    origin: Point3,
    unit_a: Vector3,
    v_lo: f64,
    v_hi: f64,
    r: f64,
    basis: &CameraBasis,
    min_2d: &mut [f64; 2],
    max_2d: &mut [f64; 2],
    min_depth: &mut f64,
    any: &mut bool,
) {
    for v in [v_lo, v_hi] {
        let (c2, zc) = basis.project(origin + unit_a * v);
        min_2d[0] = min_2d[0].min(c2[0] - r);
        min_2d[1] = min_2d[1].min(c2[1] - r);
        max_2d[0] = max_2d[0].max(c2[0] + r);
        max_2d[1] = max_2d[1].max(c2[1] + r);
        *min_depth = min_depth.min(zc - r);
        *any = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_bounds_for_surface(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    basis: &CameraBasis,
    loop_points: &[Point3],
    min_2d: &mut [f64; 2],
    max_2d: &mut [f64; 2],
    min_depth: &mut f64,
    any: &mut bool,
) {
    match surface {
        SurfaceDef::Sphere { centre, radius } => {
            let (c2, zc) = basis.project(*centre);
            let r = radius.abs();
            min_2d[0] = min_2d[0].min(c2[0] - r);
            min_2d[1] = min_2d[1].min(c2[1] - r);
            max_2d[0] = max_2d[0].max(c2[0] + r);
            max_2d[1] = max_2d[1].max(c2[1] + r);
            *min_depth = min_depth.min(zc - r);
            *any = true;
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            if let Some(unit_a) = axis.normalized() {
                let mut v_lo = f64::INFINITY;
                let mut v_hi = f64::NEG_INFINITY;
                for p in loop_points {
                    let v = (*p - *origin).dot(unit_a);
                    v_lo = v_lo.min(v);
                    v_hi = v_hi.max(v);
                }
                if let Some(dom) = face.domain {
                    v_lo = v_lo.min(dom.v0);
                    v_hi = v_hi.max(dom.v1);
                }
                if v_lo.is_finite() && v_hi.is_finite() {
                    add_cylinder_caps_to_bounds(
                        *origin,
                        unit_a,
                        v_lo,
                        v_hi,
                        radius.abs(),
                        basis,
                        min_2d,
                        max_2d,
                        min_depth,
                        any,
                    );
                }
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            if let Some(unit_a) = axis.normalized() {
                let mut v_lo = f64::INFINITY;
                let mut v_hi = f64::NEG_INFINITY;
                for p in loop_points {
                    let v = (*p - *apex).dot(unit_a);
                    v_lo = v_lo.min(v);
                    v_hi = v_hi.max(v);
                }
                if let Some(dom) = face.domain {
                    v_lo = v_lo.min(dom.v0);
                    v_hi = v_hi.max(dom.v1);
                }
                if v_lo.is_finite() && v_hi.is_finite() {
                    for v in [v_lo, v_hi] {
                        add_cylinder_caps_to_bounds(
                            *apex,
                            unit_a,
                            v,
                            v,
                            (slope * v).abs(),
                            basis,
                            min_2d,
                            max_2d,
                            min_depth,
                            any,
                        );
                    }
                }
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let r_outer = major_radius.abs() + minor_radius.abs();
            let h = minor_radius.abs();
            if let Some(unit_a) = axis.normalized() {
                add_cylinder_caps_to_bounds(
                    *centre, unit_a, -h, h, r_outer, basis, min_2d, max_2d, min_depth, any,
                );
            } else {
                let (c2, zc) = basis.project(*centre);
                min_2d[0] = min_2d[0].min(c2[0] - r_outer);
                min_2d[1] = min_2d[1].min(c2[1] - r_outer);
                max_2d[0] = max_2d[0].max(c2[0] + r_outer);
                max_2d[1] = max_2d[1].max(c2[1] + r_outer);
                *min_depth = min_depth.min(zc - r_outer);
                *any = true;
            }
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            if let Some(unit_a) = axis_dir.normalized() {
                let mut v_lo = f64::INFINITY;
                let mut v_hi = f64::NEG_INFINITY;
                let mut r_max = 0.0_f64;
                let (t0, t1) = face.domain.map_or((0.0, 1.0), |d| (d.v0, d.v1));
                const STEPS: usize = 24;
                for k in 0..=STEPS {
                    let t = t0 + (t1 - t0) * (k as f64) / (STEPS as f64);
                    let pt = generator.point_at(t);
                    let d = pt - *axis_origin;
                    let along = d.dot(unit_a);
                    let radial = (d - unit_a * along).length();
                    v_lo = v_lo.min(along);
                    v_hi = v_hi.max(along);
                    r_max = r_max.max(radial);
                }
                if let CurveDef::Nurbs(nc) = generator.as_ref() {
                    for &pt in &nc.control {
                        let d = pt - *axis_origin;
                        let along = d.dot(unit_a);
                        let radial = (d - unit_a * along).length();
                        v_lo = v_lo.min(along);
                        v_hi = v_hi.max(along);
                        r_max = r_max.max(radial);
                    }
                }
                if v_lo.is_finite() && v_hi.is_finite() {
                    add_cylinder_caps_to_bounds(
                        *axis_origin,
                        unit_a,
                        v_lo,
                        v_hi,
                        r_max,
                        basis,
                        min_2d,
                        max_2d,
                        min_depth,
                        any,
                    );
                }
            }
        }
        SurfaceDef::Nurbs(ns) => {
            // Convex hull property of rational B-splines guarantees conservative bounds.
            for row in &ns.control {
                for &pt in row {
                    add_point_to_bounds(pt, basis, min_2d, max_2d, min_depth, any);
                }
            }
        }
        SurfaceDef::Offset { base, distance } => {
            expand_bounds_for_surface(
                body,
                face,
                base,
                basis,
                loop_points,
                min_2d,
                max_2d,
                min_depth,
                any,
            );
            if *any {
                let d = distance.abs();
                min_2d[0] -= d;
                min_2d[1] -= d;
                max_2d[0] += d;
                max_2d[1] += d;
                *min_depth -= d;
            }
        }
        SurfaceDef::Extrusion { .. } => {
            if let Some(dom) = curved_face_domain(body, face, surface) {
                const N: usize = 16;
                for i in 0..=N {
                    let u = dom.u0 + (dom.u1 - dom.u0) * (i as f64) / (N as f64);
                    for j in 0..=N {
                        let v = dom.v0 + (dom.v1 - dom.v0) * (j as f64) / (N as f64);
                        add_point_to_bounds(
                            surface.eval(u, v).point,
                            basis,
                            min_2d,
                            max_2d,
                            min_depth,
                            any,
                        );
                    }
                }
            }
        }
        SurfaceDef::Plane { .. } => {}
    }
}

fn build_edge_adjacency(body: &Body) -> BTreeMap<EntityId, Vec<&Face>> {
    let mut map: BTreeMap<EntityId, Vec<&Face>> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    map.entry(coedge.edge).or_default().push(face);
                }
            }
        }
    }
    map
}

fn is_seam_edge(body: &Body, refs: &[&Face], tol: Tolerance) -> bool {
    if refs.is_empty() {
        return false;
    }
    // Single periodic face using the same edge twice (e.g. cylinder/cone lateral seam).
    if refs.len() >= 2 && refs.iter().all(|f| f.id == refs[0].id) {
        return true;
    }
    // Smooth seam between two faces lying on the exact same analytic surface (e.g. two
    // hemispheres sharing an equator on one Sphere).
    if refs.len() == 2 && refs[0].id != refs[1].id {
        let (Some(s0), Some(s1)) = (body.surface(refs[0].surface), body.surface(refs[1].surface))
        else {
            return false;
        };
        return same_oriented_surface(s0, refs[0].sense, s1, refs[1].sense, tol.linear.max(1e-9));
    }
    false
}

fn same_oriented_surface(a: &SurfaceDef, sa: Sense, b: &SurfaceDef, sb: Sense, tol: f64) -> bool {
    match (a, b) {
        (
            SurfaceDef::Sphere {
                centre: ca,
                radius: ra,
            },
            SurfaceDef::Sphere {
                centre: cb,
                radius: rb,
            },
        ) => sa == sb && ca.distance(*cb) <= tol && (ra - rb).abs() <= tol,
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
            let n0 = if sa == Sense::Forward {
                *na
            } else {
                *na * -1.0
            };
            let n1 = if sb == Sense::Forward {
                *nb
            } else {
                *nb * -1.0
            };
            n0.dot(n1) >= 1.0 - 1e-9 && ((*ob - *oa).dot(n0)).abs() <= tol
        }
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
            let (Some(ua), Some(ub)) = (aa.normalized(), ab.normalized()) else {
                return false;
            };
            let dot = ua.dot(ub);
            if dot.abs() < 1.0 - 1e-9 || (ra - rb).abs() > tol {
                return false;
            }
            let diff = *ob - *oa;
            let perp = diff - ua * diff.dot(ua);
            if perp.length() > tol {
                return false;
            }
            sa == sb
        }
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_body_edges(
    body: &Body,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let adjacency = build_edge_adjacency(body);
    for edge in &body.edges {
        let refs = adjacency.get(&edge.id).map(Vec::as_slice).unwrap_or(&[]);
        if is_seam_edge(body, refs, tol) {
            continue;
        }
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        let mut adjacent_faces = Vec::new();
        for f in refs {
            if !adjacent_faces.contains(&f.id) {
                adjacent_faces.push(f.id);
            }
        }
        for candidate_curve in project_curve_def(curve, basis, section, tol, tol_2d, ang_tol) {
            out.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: Some(edge.id.to_string()),
                adjacent_faces: adjacent_faces.clone(),
                base_kind: ProjectedEdgeKind::Visible,
                curve: candidate_curve,
            });
        }
    }
}

fn project_curve_def(
    curve: &CurveDef,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
) -> Vec<CandidateCurve> {
    match curve {
        CurveDef::Line { .. } => {
            let mut p0 = curve.point_at(0.0);
            let mut p1 = curve.point_at(1.0);
            if let Some((sec_origin, sec_normal, plane_eps)) = section {
                let Some((c0, c1)) =
                    clip_segment_to_section(p0, p1, sec_origin, sec_normal, plane_eps)
                else {
                    return Vec::new();
                };
                p0 = c0;
                p1 = c1;
            }
            let (q0, _) = basis.project(p0);
            let (q1, _) = basis.project(p1);
            if dist_2d(q0, q1) <= tol_2d {
                return Vec::new();
            }
            vec![CandidateCurve::Polyline(vec![p0, p1])]
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            if *radius <= tol_2d || span.abs() <= 1e-12 {
                return Vec::new();
            }
            let unit_n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let alignment = unit_n.dot(basis.forward);
            let perp_thresh = 1.0 - ang_tol.max(1e-6);

            let sub_arcs: Vec<(f64, f64)> =
                if let Some((sec_origin, sec_normal, plane_eps)) = section {
                    clip_circle_angles_to_section(
                        *centre, unit_n, *radius, *start, *span, sec_origin, sec_normal, plane_eps,
                    )
                } else {
                    vec![(*start, *span)]
                };

            let mut results = Vec::new();
            let (cu, cv) = CurveDef::basis(unit_n);
            for (arc_start, arc_span) in sub_arcs {
                if arc_span.abs() <= 1e-12 {
                    continue;
                }
                if alignment.abs() >= perp_thresh {
                    let (c2, depth) = basis.project(*centre);
                    let p_start = *centre
                        + cu * (*radius * arc_start.cos())
                        + cv * (*radius * arc_start.sin());
                    let (s2, _) = basis.project(p_start);
                    let start_angle = (s2[1] - c2[1]).atan2(s2[0] - c2[0]);
                    let is_full = (arc_span.abs() - TAU).abs() <= 1e-7;
                    let cu2 = [cu.dot(basis.right), cu.dot(basis.up)];
                    let cv2 = [cv.dot(basis.right), cv.dot(basis.up)];
                    let det2 = cross_2d(cu2, cv2);
                    let ccw = if det2 * arc_span >= 0.0 { 1.0 } else { -1.0 };
                    let sweep = if is_full {
                        TAU * ccw
                    } else {
                        arc_span.abs() * ccw
                    };
                    results.push(CandidateCurve::CoplanarCircle {
                        center: c2,
                        radius: *radius,
                        depth,
                        start_angle,
                        sweep,
                        is_full,
                    });
                    continue;
                }

                // Foreshortened or edge-on circle: sample along its 3D arc.
                let is_full = (arc_span.abs() - TAU).abs() <= 1e-7;
                let steps = circle_steps(*radius, tol);
                let count = ((steps as f64 * arc_span.abs() / TAU).ceil() as usize).max(4);
                let pts: Vec<Point3> = if alignment.abs() <= 1e-6 && is_full {
                    let extreme_dir = unit_n.cross(basis.forward).normalized().unwrap_or(cu);
                    let extreme_angle = extreme_dir.dot(cv).atan2(extreme_dir.dot(cu));
                    let dir_sign = if arc_span >= 0.0 { 1.0 } else { -1.0 };
                    (0..=count)
                        .map(|i| {
                            let angle =
                                extreme_angle + dir_sign * TAU * (i as f64) / (count as f64);
                            *centre + cu * (*radius * angle.cos()) + cv * (*radius * angle.sin())
                        })
                        .collect()
                } else {
                    (0..=count)
                        .map(|i| {
                            let angle = arc_start + arc_span * (i as f64) / (count as f64);
                            *centre + cu * (*radius * angle.cos()) + cv * (*radius * angle.sin())
                        })
                        .collect()
                };
                results.push(CandidateCurve::Polyline(pts));
            }
            results
        }
        CurveDef::Ellipse {
            major, minor, span, ..
        } => {
            if span.abs() <= 1e-12 {
                return Vec::new();
            }
            let steps = circle_steps(major.abs().max(minor.abs()), tol);
            let count = ((steps as f64 * span.abs() / TAU).ceil() as usize).max(8);
            let pts: Vec<Point3> = (0..=count)
                .map(|i| curve.point_at(i as f64 / count as f64))
                .collect();
            clip_polyline_by_section(pts, section)
        }
        CurveDef::Nurbs(nurbs) => {
            let steps = if nurbs.degree == 1 && nurbs.control.len() == 2 {
                1
            } else if nurbs.degree <= 2 && nurbs.control.len() <= 3 {
                16
            } else {
                64
            };
            let pts: Vec<Point3> = (0..=steps)
                .map(|i| curve.point_at(i as f64 / steps as f64))
                .collect();
            clip_polyline_by_section(pts, section)
        }
        CurveDef::CylinderSeam { .. } => {
            const STEPS: usize = 64;
            let pts: Vec<Point3> = (0..=STEPS)
                .map(|i| curve.point_at(i as f64 / STEPS as f64))
                .collect();
            clip_polyline_by_section(pts, section)
        }
    }
}

fn circle_steps(radius: f64, tol: Tolerance) -> usize {
    let sag = tol.linear.max(1e-9);
    let r = radius.abs().max(1e-9);
    let ratio = (1.0 - sag / r).clamp(-1.0, 1.0);
    let angle = 2.0 * ratio.acos();
    if angle <= 1e-6 {
        return 512;
    }
    (TAU / angle).ceil().clamp(16.0, 512.0) as usize
}

#[allow(clippy::too_many_arguments)]
fn extract_body_silhouettes(
    body: &Body,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let mut processed_spheres: Vec<usize> = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            match surface {
                SurfaceDef::Cylinder {
                    origin,
                    axis,
                    radius,
                } => {
                    extract_cylinder_silhouettes(
                        body, face, *origin, *axis, *radius, body_index, body_id, basis, section,
                        tol, tol_2d, out,
                    );
                }
                SurfaceDef::Cone { apex, axis, slope } => {
                    extract_cone_silhouettes(
                        body, face, *apex, *axis, *slope, body_index, body_id, basis, section, tol,
                        tol_2d, out,
                    );
                }
                SurfaceDef::Sphere { centre, radius } => {
                    // Collect all faces sharing this Sphere surface ref so two hemispheres
                    // of one sphere produce one unified silhouette and mutually exclude self-occlusion.
                    let mut sphere_faces = Vec::new();
                    if !processed_spheres.contains(&face.surface.0) {
                        processed_spheres.push(face.surface.0);
                        for sh in &body.shells {
                            for f in &sh.faces {
                                if f.surface == face.surface {
                                    sphere_faces.push(f);
                                }
                            }
                        }
                        extract_sphere_silhouettes(
                            body,
                            &sphere_faces,
                            *centre,
                            *radius,
                            body_index,
                            body_id,
                            basis,
                            section,
                            tol,
                            tol_2d,
                            ang_tol,
                            out,
                        );
                    }
                }
                SurfaceDef::Torus { .. }
                | SurfaceDef::Revolution { .. }
                | SurfaceDef::Extrusion { .. }
                | SurfaceDef::Offset { .. }
                | SurfaceDef::Nurbs(_) => {
                    extract_curved_surface_silhouettes(
                        body, face, surface, body_index, body_id, basis, section, tol, tol_2d, out,
                    );
                }
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SilhouetteGridEdge {
    H(usize, usize),
    V(usize, usize),
}

fn curved_face_domain(body: &Body, face: &Face, surface: &SurfaceDef) -> Option<Domain> {
    if let Some(d) = face.domain
        && d.u0.is_finite()
        && d.u1.is_finite()
        && d.v0.is_finite()
        && d.v1.is_finite()
        && d.u1 > d.u0
        && d.v1 > d.v0
    {
        return Some(d);
    }
    match surface {
        SurfaceDef::Torus { .. } => Some(Domain::new(0.0, TAU, 0.0, TAU)),
        SurfaceDef::Revolution { .. } => Some(Domain::new(0.0, TAU, 0.0, 1.0)),
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            (u0.is_finite()
                && u1.is_finite()
                && v0.is_finite()
                && v1.is_finite()
                && u1 > u0
                && v1 > v0)
                .then_some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let unit_dir = direction.normalized()?;
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vertex in edge.vertices {
                            if let Some(pt) = body.vertex(vertex).map(|v| v.point) {
                                let along = unit_dir.dot(Vector3::from(pt));
                                low = low.min(along);
                                high = high.max(along);
                            }
                        }
                    }
                }
            }
            if !low.is_finite() || !high.is_finite() || (high - low).abs() <= 1e-12 {
                return Some(Domain::new(0.0, 1.0, 0.0, 1.0));
            }
            let mut g_min = f64::INFINITY;
            let mut g_max = f64::NEG_INFINITY;
            for k in 0..=4 {
                let u = (k as f64) * 0.25;
                let along = unit_dir.dot(Vector3::from(generator.point_at(u)));
                g_min = g_min.min(along);
                g_max = g_max.max(along);
            }
            let v0 = low - g_max;
            let v1 = high - g_min;
            if v1 > v0 + 1e-12 {
                Some(Domain::new(0.0, 1.0, v0, v1))
            } else {
                Some(Domain::new(0.0, 1.0, 0.0, 1.0))
            }
        }
        SurfaceDef::Offset { base, .. } => curved_face_domain(body, face, base),
        _ => None,
    }
}

fn refine_silhouette_crossing(
    surface: &SurfaceDef,
    view_forward: Vector3,
    a: (f64, f64),
    b: (f64, f64),
    fa: f64,
    fb: f64,
) -> (f64, f64) {
    if fa == 0.0 {
        return a;
    }
    if fb == 0.0 {
        return b;
    }
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let mut f0 = fa;
    let mut f1 = fb;
    let mut best_t = (fa.abs() / (fa.abs() + fb.abs())).clamp(0.0, 1.0);
    for iter in 0..12 {
        let tm = if iter % 2 == 0 && (f1 - f0).abs() > 1e-18 {
            let sec = t0 - f0 * (t1 - t0) / (f1 - f0);
            let margin = 0.05 * (t1 - t0);
            if sec.is_finite() && sec > t0 + margin && sec < t1 - margin {
                sec
            } else {
                0.5 * (t0 + t1)
            }
        } else {
            0.5 * (t0 + t1)
        };
        let um = a.0 + (b.0 - a.0) * tm;
        let vm = a.1 + (b.1 - a.1) * tm;
        let fm = surface.eval(um, vm).normal.dot(view_forward);
        best_t = tm;
        if fm.abs() <= 1e-12 || (t1 - t0) <= 1e-12 {
            break;
        }
        if (fm >= 0.0) == (f0 >= 0.0) {
            t0 = tm;
            f0 = fm;
        } else {
            t1 = tm;
            f1 = fm;
        }
    }
    (a.0 + (b.0 - a.0) * best_t, a.1 + (b.1 - a.1) * best_t)
}

#[allow(clippy::too_many_arguments)]
fn extract_curved_surface_silhouettes(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let Some(domain) = curved_face_domain(body, face, surface) else {
        return;
    };
    let (nu, nv): (usize, usize) = match surface {
        SurfaceDef::Torus { .. } => (64, 64),
        SurfaceDef::Revolution { .. } => (64, 48),
        SurfaceDef::Extrusion { .. } => (64, 24),
        SurfaceDef::Offset { .. } | SurfaceDef::Nurbs(_) => (48, 48),
        _ => return,
    };

    let (period_u, period_v) = surface.period();
    let closes_period = |period: Option<f64>, low: f64, high: f64| -> bool {
        period.is_some_and(|p| p > 0.0 && (high - low - p).abs() <= 1e-6 * p.abs().max(1.0))
    };
    let wrap_u = closes_period(period_u, domain.u0, domain.u1);
    let wrap_v = closes_period(period_v, domain.v0, domain.v1);

    let us: Vec<f64> = (0..=nu)
        .map(|i| domain.u0 + (domain.u1 - domain.u0) * (i as f64) / (nu as f64))
        .collect();
    let vs: Vec<f64> = (0..=nv)
        .map(|j| domain.v0 + (domain.v1 - domain.v0) * (j as f64) / (nv as f64))
        .collect();

    let mut f_grid = vec![vec![0.0_f64; nv + 1]; nu + 1];
    let mut valid_grid = vec![vec![false; nv + 1]; nu + 1];
    for i in 0..=nu {
        for j in 0..=nv {
            if wrap_u && i == nu {
                f_grid[i][j] = f_grid[0][j];
                valid_grid[i][j] = valid_grid[0][j];
            } else if wrap_v && j == nv {
                f_grid[i][j] = f_grid[i][0];
                valid_grid[i][j] = valid_grid[i][0];
            } else {
                let sample = surface.eval(us[i], vs[j]);
                let valid = sample.normal.dot(sample.normal) > 1e-24;
                valid_grid[i][j] = valid;
                f_grid[i][j] = if valid {
                    sample.normal.dot(basis.forward)
                } else {
                    0.0
                };
            }
        }
    }

    let canon_h = |i: usize, j: usize| -> SilhouetteGridEdge {
        SilhouetteGridEdge::H(i, if wrap_v && j == nv { 0 } else { j })
    };
    let canon_v = |i: usize, j: usize| -> SilhouetteGridEdge {
        SilhouetteGridEdge::V(if wrap_u && i == nu { 0 } else { i }, j)
    };

    let mut crossings: BTreeMap<SilhouetteGridEdge, (f64, f64)> = BTreeMap::new();
    let mut resolve_edge = |edge: SilhouetteGridEdge| -> (f64, f64) {
        if let Some(&uv) = crossings.get(&edge) {
            return uv;
        }
        let uv = match edge {
            SilhouetteGridEdge::H(i, j) => refine_silhouette_crossing(
                surface,
                basis.forward,
                (us[i], vs[j]),
                (us[i + 1], vs[j]),
                f_grid[i][j],
                f_grid[i + 1][j],
            ),
            SilhouetteGridEdge::V(i, j) => refine_silhouette_crossing(
                surface,
                basis.forward,
                (us[i], vs[j]),
                (us[i], vs[j + 1]),
                f_grid[i][j],
                f_grid[i][j + 1],
            ),
        };
        crossings.insert(edge, uv);
        uv
    };

    let mut adj: BTreeMap<SilhouetteGridEdge, Vec<SilhouetteGridEdge>> = BTreeMap::new();
    let mut raw_segments: Vec<(SilhouetteGridEdge, SilhouetteGridEdge)> = Vec::new();
    let mut add_seg = |a: SilhouetteGridEdge, b: SilhouetteGridEdge| {
        if a == b {
            return;
        }
        resolve_edge(a);
        resolve_edge(b);
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
        raw_segments.push((a, b));
    };

    for i in 0..nu {
        for j in 0..nv {
            if !(valid_grid[i][j]
                && valid_grid[i + 1][j]
                && valid_grid[i + 1][j + 1]
                && valid_grid[i][j + 1])
            {
                continue;
            }
            let f0 = f_grid[i][j];
            let f1 = f_grid[i + 1][j];
            let f2 = f_grid[i + 1][j + 1];
            let f3 = f_grid[i][j + 1];
            // A flat face perpendicular to the view direction has n·v ≈ 0 across the entire cell;
            // skip floating-point sign noise on planar patches whose edges are already extracted.
            if f0.abs().max(f1.abs()).max(f2.abs()).max(f3.abs()) <= 1e-9 {
                continue;
            }
            let b0 = f0 >= 0.0;
            let b1 = f1 >= 0.0;
            let b2 = f2 >= 0.0;
            let b3 = f3 >= 0.0;
            let mask = (b0 as u8) | ((b1 as u8) << 1) | ((b2 as u8) << 2) | ((b3 as u8) << 3);
            if mask == 0 || mask == 15 {
                continue;
            }
            let e0 = canon_h(i, j);
            let e1 = canon_v(i + 1, j);
            let e2 = canon_h(i, j + 1);
            let e3 = canon_v(i, j);
            match mask {
                1 | 14 => add_seg(e3, e0),
                2 | 13 => add_seg(e0, e1),
                3 | 12 => add_seg(e3, e1),
                4 | 11 => add_seg(e1, e2),
                6 | 9 => add_seg(e0, e2),
                7 | 8 => add_seg(e3, e2),
                5 | 10 => {
                    let u_mid = 0.5 * (us[i] + us[i + 1]);
                    let v_mid = 0.5 * (vs[j] + vs[j + 1]);
                    let f_mid = surface.eval(u_mid, v_mid).normal.dot(basis.forward);
                    let center_pos = f_mid >= 0.0;
                    if (mask == 5 && center_pos) || (mask == 10 && !center_pos) {
                        add_seg(e3, e2);
                        add_seg(e0, e1);
                    } else {
                        add_seg(e3, e0);
                        add_seg(e1, e2);
                    }
                }
                _ => {}
            }
        }
    }

    if raw_segments.is_empty() {
        return;
    }

    let seg_key = |a: SilhouetteGridEdge, b: SilhouetteGridEdge| {
        if a <= b { (a, b) } else { (b, a) }
    };
    let mut visited: BTreeSet<(SilhouetteGridEdge, SilhouetteGridEdge)> = BTreeSet::new();
    let mut uv_chains: Vec<Vec<(f64, f64)>> = Vec::new();

    // Walk open chains (degree != 2) first, then closed loops.
    for pass in 0..2 {
        let keys: Vec<SilhouetteGridEdge> = adj.keys().copied().collect();
        for start in keys {
            let deg = adj.get(&start).map_or(0, Vec::len);
            if pass == 0 && deg == 2 {
                continue;
            }
            let neighbors = adj.get(&start).cloned().unwrap_or_default();
            for first_next in neighbors {
                let k = seg_key(start, first_next);
                if visited.contains(&k) {
                    continue;
                }
                visited.insert(k);
                let mut chain = vec![crossings[&start], crossings[&first_next]];
                let mut prev = start;
                let mut curr = first_next;
                while curr != start {
                    let Some(cands) = adj.get(&curr) else {
                        break;
                    };
                    let mut next_opt = None;
                    for &cand in cands {
                        if cand == prev {
                            continue;
                        }
                        let ck = seg_key(curr, cand);
                        if !visited.contains(&ck) {
                            visited.insert(ck);
                            next_opt = Some(cand);
                            break;
                        }
                    }
                    let Some(next) = next_opt else {
                        break;
                    };
                    chain.push(crossings[&next]);
                    prev = curr;
                    curr = next;
                }
                if chain.len() >= 2 {
                    uv_chains.push(chain);
                }
            }
        }
    }

    let has_trim = !face.loops.is_empty();
    let prepared_trim = (has_trim && !uv_chains.is_empty())
        .then(|| PreparedFaceTrim::new(body, face, tol))
        .flatten();
    let in_face_uv = |uv| {
        prepared_trim
            .as_ref()
            .is_some_and(|trim| trim.contains_uv(uv))
    };
    let mut polylines_3d: Vec<Vec<Point3>> = Vec::new();
    let eval_pt = |uv: (f64, f64)| -> Point3 { surface.eval(uv.0, uv.1).point };
    let unwrap_periodic = |base: f64, target: f64, period: Option<f64>, wrap: bool| -> f64 {
        if wrap
            && let Some(p) = period
            && p > 0.0
        {
            let mut shifted = target;
            while shifted - base > 0.5 * p {
                shifted -= p;
            }
            while shifted - base < -0.5 * p {
                shifted += p;
            }
            shifted
        } else {
            target
        }
    };
    let wrap_into_domain = |val: f64, low: f64, period: Option<f64>, wrap: bool| -> f64 {
        if wrap
            && let Some(p) = period
            && p > 0.0
        {
            low + (val - low).rem_euclid(p)
        } else {
            val
        }
    };

    for chain in uv_chains {
        if !has_trim {
            polylines_3d.push(chain.into_iter().map(eval_pt).collect());
            continue;
        }
        let mut current: Vec<Point3> = Vec::new();
        for pair in chain.windows(2) {
            let uv0 = pair[0];
            let uv1_raw = pair[1];
            let uv1 = (
                unwrap_periodic(uv0.0, uv1_raw.0, period_u, wrap_u),
                unwrap_periodic(uv0.1, uv1_raw.1, period_v, wrap_v),
            );
            let in0 = in_face_uv(uv0);
            let in1 = in_face_uv(uv1_raw);
            if in0 && in1 {
                let uv_mid = (
                    wrap_into_domain(0.5 * (uv0.0 + uv1.0), domain.u0, period_u, wrap_u),
                    wrap_into_domain(0.5 * (uv0.1 + uv1.1), domain.v0, period_v, wrap_v),
                );
                if in_face_uv(uv_mid) {
                    let p0 = eval_pt(uv0);
                    let p1 = eval_pt(uv1_raw);
                    if current.is_empty() {
                        current.push(p0);
                    }
                    current.push(p1);
                } else if current.len() >= 2 {
                    polylines_3d.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            } else if !in0 && !in1 {
                if current.len() >= 2 {
                    polylines_3d.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            } else {
                // Binary search the trim boundary crossing along the unwrapped (uv0, uv1).
                let mut t_in = if in0 { 0.0 } else { 1.0 };
                let mut t_out = if in0 { 1.0 } else { 0.0 };
                for _ in 0..12 {
                    let tm = 0.5 * (t_in + t_out);
                    let uvm = (
                        wrap_into_domain(uv0.0 + (uv1.0 - uv0.0) * tm, domain.u0, period_u, wrap_u),
                        wrap_into_domain(uv0.1 + (uv1.1 - uv0.1) * tm, domain.v0, period_v, wrap_v),
                    );
                    if in_face_uv(uvm) {
                        t_in = tm;
                    } else {
                        t_out = tm;
                    }
                }
                let uv_cross = (
                    wrap_into_domain(uv0.0 + (uv1.0 - uv0.0) * t_in, domain.u0, period_u, wrap_u),
                    wrap_into_domain(uv0.1 + (uv1.1 - uv0.1) * t_in, domain.v0, period_v, wrap_v),
                );
                let p_cross = eval_pt(uv_cross);
                if in0 {
                    if current.is_empty() {
                        current.push(eval_pt(uv0));
                    }
                    current.push(p_cross);
                    if current.len() >= 2 {
                        polylines_3d.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                } else {
                    if current.len() >= 2 {
                        polylines_3d.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                    current.push(p_cross);
                    current.push(eval_pt(uv1_raw));
                }
            }
        }
        if current.len() >= 2 {
            polylines_3d.push(current);
        }
    }

    for pts in polylines_3d {
        let mut cleaned: Vec<Point3> = Vec::with_capacity(pts.len());
        for p in pts {
            if cleaned.last().is_none_or(|last| last.distance(p) > 1e-9) {
                cleaned.push(p);
            }
        }
        if cleaned.len() < 2 {
            continue;
        }
        for curve in clip_polyline_by_section(cleaned, section) {
            if let CandidateCurve::Polyline(ref seg_pts) = curve {
                let has_visible_len = seg_pts.windows(2).any(|w| {
                    let (q0, _) = basis.project(w[0]);
                    let (q1, _) = basis.project(w[1]);
                    dist_2d(q0, q1) > tol_2d
                });
                if !has_visible_len {
                    continue;
                }
            }
            out.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![face.id],
                base_kind: ProjectedEdgeKind::Silhouette,
                curve,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_cylinder_silhouettes(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let Some(unit_axis) = axis.normalized() else {
        return;
    };
    let Some(side) = unit_axis.cross(basis.forward).normalized() else {
        // Viewing straight along the cylinder axis: silhouette coincides with rim circles.
        return;
    };
    let (rc, uc) = CurveDef::basis(unit_axis);
    for sign in [1.0, -1.0] {
        let radial = side * sign;
        let theta_sil = radial.dot(uc).atan2(radial.dot(rc));
        let intervals = slice_face_loops_at_angle(body, face, origin, unit_axis, theta_sil, tol);
        for (t0, t1) in intervals {
            if (t1 - t0).abs() <= tol.linear.max(1e-9) {
                continue;
            }
            let mut p0 = origin + radial * radius + unit_axis * t0;
            let mut p1 = origin + radial * radius + unit_axis * t1;
            if let Some((sec_origin, sec_normal, plane_eps)) = section {
                let Some((c0, c1)) =
                    clip_segment_to_section(p0, p1, sec_origin, sec_normal, plane_eps)
                else {
                    continue;
                };
                p0 = c0;
                p1 = c1;
            }
            let (q0, _) = basis.project(p0);
            let (q1, _) = basis.project(p1);
            if dist_2d(q0, q1) <= tol_2d {
                continue;
            }
            out.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![face.id],
                base_kind: ProjectedEdgeKind::Silhouette,
                curve: CandidateCurve::Polyline(vec![p0, p1]),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_cone_silhouettes(
    body: &Body,
    face: &Face,
    apex: Point3,
    axis: Vector3,
    slope: f64,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let Some(unit_axis) = axis.normalized() else {
        return;
    };
    let v_par = unit_axis.dot(basis.forward);
    let v_perp = basis.forward - unit_axis * v_par;
    let d = v_perp.length();
    if d <= 1e-9 {
        return;
    }
    let cos_alpha = (slope * v_par) / d;
    if cos_alpha.abs() >= 1.0 - 1e-9 {
        return;
    }
    let e1 = v_perp * (1.0 / d);
    let e2 = unit_axis.cross(e1);
    let alpha = cos_alpha.acos();
    let (sin_a, cos_a) = alpha.sin_cos();
    let (rc, uc) = CurveDef::basis(unit_axis);

    for sign in [1.0, -1.0] {
        let radial = e1 * cos_a + e2 * (sin_a * sign);
        // For positive nappe (slope * v > 0), radial point has angle atan2(radial·uc, radial·rc).
        // For negative nappe (slope * v < 0), point is at angle + PI.
        let theta_pos = radial.dot(uc).atan2(radial.dot(rc));
        for (theta_query, positive_nappe) in [(theta_pos, true), (theta_pos + PI, false)] {
            let intervals =
                slice_face_loops_at_angle(body, face, apex, unit_axis, theta_query, tol);
            for (v0, v1) in intervals {
                let mid = 0.5 * (v0 + v1);
                let matches_nappe = if positive_nappe {
                    slope * mid > 0.0
                } else {
                    slope * mid < 0.0
                };
                if !matches_nappe || (v1 - v0).abs() <= tol.linear.max(1e-9) {
                    continue;
                }
                let mut p0 = apex + (unit_axis + radial * slope) * v0;
                let mut p1 = apex + (unit_axis + radial * slope) * v1;
                if let Some((sec_origin, sec_normal, plane_eps)) = section {
                    let Some((c0, c1)) =
                        clip_segment_to_section(p0, p1, sec_origin, sec_normal, plane_eps)
                    else {
                        continue;
                    };
                    p0 = c0;
                    p1 = c1;
                }
                let (q0, _) = basis.project(p0);
                let (q1, _) = basis.project(p1);
                if dist_2d(q0, q1) <= tol_2d {
                    continue;
                }
                out.push(CandidateEdge {
                    body_index,
                    source_body: body_id.to_owned(),
                    source_edge: None,
                    adjacent_faces: vec![face.id],
                    base_kind: ProjectedEdgeKind::Silhouette,
                    curve: CandidateCurve::Polyline(vec![p0, p1]),
                });
            }
        }
    }
}

/// Sample a single coedge into a 3D polyline with both endpoints included in coedge traversal order.
fn sample_coedge_points(body: &Body, coedge: &cadio_model::Coedge, tol: Tolerance) -> Vec<Point3> {
    let Some(edge) = body.edge(coedge.edge) else {
        return Vec::new();
    };
    let Some(curve) = body.curve(edge.curve) else {
        return Vec::new();
    };
    let steps = match curve {
        CurveDef::Line { .. } => 1,
        CurveDef::Circle { radius, span, .. } => {
            ((circle_steps(*radius, tol) as f64 * span.abs() / TAU).ceil() as usize).max(4)
        }
        CurveDef::Ellipse {
            major, minor, span, ..
        } => ((circle_steps(major.abs().max(minor.abs()), tol) as f64 * span.abs() / TAU).ceil()
            as usize)
            .max(8),
        CurveDef::Nurbs(nurbs) => {
            if nurbs.degree == 1 && nurbs.control.len() == 2 {
                1
            } else if nurbs.degree <= 2 && nurbs.control.len() <= 3 {
                16
            } else {
                64
            }
        }
        CurveDef::CylinderSeam { .. } => 64,
    };
    let mut pts: Vec<Point3> = (0..=steps)
        .map(|i| curve.point_at(i as f64 / steps as f64))
        .collect();
    if coedge.sense == Sense::Reversed {
        pts.reverse();
    }
    pts
}

/// Slice a revolved/cylindrical face's boundary loops in `(angle, axial)` coordinates at `theta_target`.
fn slice_face_loops_at_angle(
    body: &Body,
    face: &Face,
    origin: Point3,
    unit_axis: Vector3,
    theta_target: f64,
    tol: Tolerance,
) -> Vec<(f64, f64)> {
    let (rc, uc) = CurveDef::basis(unit_axis);
    let mut loops_unwrapped: Vec<Vec<(f64, f64)>> = Vec::new();

    for loop_ in &face.loops {
        let mut pts: Vec<Point3> = Vec::new();
        for coedge in &loop_.coedges {
            let coedge_pts = sample_coedge_points(body, coedge, tol);
            for (idx, p) in coedge_pts.into_iter().enumerate() {
                if idx == 0 && pts.last().is_some_and(|last| last.distance(p) <= 1e-9) {
                    continue;
                }
                pts.push(p);
            }
        }
        if pts.len() < 2 {
            continue;
        }
        let mut unwrapped: Vec<(f64, f64)> = Vec::with_capacity(pts.len() + 1);
        for p in &pts {
            let offset = *p - origin;
            let axial = offset.dot(unit_axis);
            let raw = offset.dot(uc).atan2(offset.dot(rc));
            let theta = if let Some(&(prev, _)) = unwrapped.last() {
                let mut delta = (raw - prev).rem_euclid(TAU);
                if delta > PI {
                    delta -= TAU;
                }
                prev + delta
            } else {
                raw
            };
            unwrapped.push((theta, axial));
        }
        if pts
            .first()
            .zip(pts.last())
            .is_some_and(|(a, b)| a.distance(*b) > 1e-9)
        {
            let first_offset = pts[0] - origin;
            let first_axial = first_offset.dot(unit_axis);
            let first_raw = first_offset.dot(uc).atan2(first_offset.dot(rc));
            let prev = unwrapped.last().expect("non-empty").0;
            let mut delta = (first_raw - prev).rem_euclid(TAU);
            if delta > PI {
                delta -= TAU;
            }
            unwrapped.push((prev + delta, first_axial));
        }
        loops_unwrapped.push(unwrapped);
    }

    let min_len = tol.linear.max(1e-9);
    let slice_with_offset = |eps_ang: f64| -> Vec<(f64, f64)> {
        let mut crossings = Vec::new();
        for unwrapped in &loops_unwrapped {
            let min_t = unwrapped
                .iter()
                .map(|(th, _)| *th)
                .fold(f64::INFINITY, f64::min);
            let max_t = unwrapped
                .iter()
                .map(|(th, _)| *th)
                .fold(f64::NEG_INFINITY, f64::max);
            let k_min = ((min_t - theta_target) / TAU).floor() as i64 - 1;
            let k_max = ((max_t - theta_target) / TAU).ceil() as i64 + 1;
            for k in k_min..=k_max {
                let target = theta_target + (k as f64) * TAU;
                let probe = target + eps_ang;
                if probe < min_t - 1e-9 || probe > max_t + 1e-9 {
                    continue;
                }
                for pair in unwrapped.windows(2) {
                    let (ta, va) = pair[0];
                    let (tb, vb) = pair[1];
                    if (tb - ta).abs() <= 1e-12 {
                        continue;
                    }
                    let lo = ta.min(tb);
                    let hi = ta.max(tb);
                    if probe >= lo && probe < hi {
                        let frac = ((target - ta) / (tb - ta)).clamp(0.0, 1.0);
                        crossings.push(va + (vb - va) * frac);
                    }
                }
            }
        }
        crossings.sort_by(f64::total_cmp);
        let mut out = Vec::new();
        for &[a, b] in crossings.as_chunks::<2>().0 {
            if (b - a).abs() > min_len {
                out.push((a, b));
            }
        }
        out
    };

    // Querying both sides of `theta_target` avoids floating-point seam misses at `0 / 2π`
    // while filtering out boundary edges of partial angular sweeps (which are B-Rep edges).
    const PROBE_EPS: f64 = 1e-7;
    let pos = slice_with_offset(PROBE_EPS);
    let neg = slice_with_offset(-PROBE_EPS);
    let mut intervals = Vec::new();
    for &(a0, a1) in &pos {
        for &(b0, b1) in &neg {
            let lo = a0.max(b0);
            let hi = a1.min(b1);
            if hi - lo > min_len {
                intervals.push((lo, hi));
            }
        }
    }
    intervals
}

#[allow(clippy::too_many_arguments)]
fn extract_sphere_silhouettes(
    body: &Body,
    sphere_faces: &[&Face],
    centre: Point3,
    radius: f64,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    out: &mut Vec<CandidateEdge>,
) {
    if radius <= tol_2d || sphere_faces.is_empty() {
        return;
    }
    let (c2, depth) = basis.project(centre);
    let adjacent_faces: Vec<EntityId> = sphere_faces.iter().map(|f| f.id).collect();
    let steps = circle_steps(radius, tol).max(64);
    let mut active = vec![false; steps];

    for (i, flag) in active.iter_mut().enumerate() {
        let angle = (i as f64 + 0.5) * TAU / (steps as f64);
        let dir = basis.right * angle.cos() + basis.up * angle.sin();
        let p = centre + dir * radius;
        let in_section = match section {
            Some((sec_origin, sec_normal, plane_eps)) => {
                (p - sec_origin).dot(sec_normal) <= plane_eps
            }
            None => true,
        };
        *flag = in_section
            && sphere_faces
                .iter()
                .any(|face| point_on_sphere_face(body, face, centre, radius, p, tol, ang_tol));
    }

    if active.iter().all(|a| *a) {
        out.push(CandidateEdge {
            body_index,
            source_body: body_id.to_owned(),
            source_edge: None,
            adjacent_faces,
            base_kind: ProjectedEdgeKind::Silhouette,
            curve: CandidateCurve::CoplanarCircle {
                center: c2,
                radius,
                depth,
                start_angle: 0.0,
                sweep: TAU,
                is_full: true,
            },
        });
        return;
    }

    // Collect contiguous active runs on the circle.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut idx = 0;
    while idx < steps {
        if !active[idx] {
            idx += 1;
            continue;
        }
        let start = idx;
        while idx < steps && active[idx] {
            idx += 1;
        }
        runs.push((start, idx));
    }
    if runs.len() > 1
        && let (Some(first), Some(last)) = (runs.first().copied(), runs.last().copied())
        && first.0 == 0
        && last.1 == steps
    {
        runs[0] = (last.0, first.1 + steps);
        runs.pop();
    }

    for (s_idx, e_idx) in runs {
        let start_angle = (s_idx as f64) * TAU / (steps as f64);
        let sweep = ((e_idx - s_idx) as f64) * TAU / (steps as f64);
        if sweep <= 1e-9 {
            continue;
        }
        out.push(CandidateEdge {
            body_index,
            source_body: body_id.to_owned(),
            source_edge: None,
            adjacent_faces: adjacent_faces.clone(),
            base_kind: ProjectedEdgeKind::Silhouette,
            curve: CandidateCurve::CoplanarCircle {
                center: c2,
                radius,
                depth,
                start_angle,
                sweep,
                is_full: false,
            },
        });
    }
}

fn point_on_sphere_face(
    body: &Body,
    face: &Face,
    centre: Point3,
    radius: f64,
    point: Point3,
    tol: Tolerance,
    ang_tol: f64,
) -> bool {
    let _ = ang_tol;
    let Some(unit_p) = (point - centre).normalized() else {
        return false;
    };
    let rings = rings_of(body, face, tol);
    if rings.is_empty() {
        return true;
    }
    if rings.len() == 1 {
        let trim = &rings[0];
        let middle = trim
            .iter()
            .fold(Vector3::ZERO, |acc, p| acc + Vector3::from(*p))
            * (1.0 / trim.len() as f64);
        let from_centre = middle - Vector3::from(centre);
        let axis = match from_centre.normalized() {
            Some(ax) if from_centre.length() > tol.linear => ax,
            _ => {
                let mut sum = Vector3::ZERO;
                for i in 0..trim.len() {
                    let a = Vector3::from(trim[i]);
                    let b = Vector3::from(trim[(i + 1) % trim.len()]);
                    sum = sum + a.cross(b);
                }
                let Some(n) = sum.normalized() else {
                    return false;
                };
                if face.sense == Sense::Forward {
                    n
                } else {
                    n * -1.0
                }
            }
        };
        let cos_limit = if from_centre.length() <= tol.linear {
            0.0
        } else {
            trim.iter()
                .filter_map(|q| (*q - centre).normalized().map(|u| u.dot(axis)))
                .fold(1.0_f64, f64::min)
        };
        let _ = radius;
        return unit_p.dot(axis) >= cos_limit - 1e-5;
    }
    if rings.len() == 2 {
        let mean = |ring: &[Point3]| -> Vector3 {
            ring.iter()
                .fold(Vector3::ZERO, |acc, p| acc + Vector3::from(*p))
                * (1.0 / ring.len() as f64)
        };
        let Some(axis) = (mean(&rings[0]) - mean(&rings[1])).normalized() else {
            return false;
        };
        let band_range = |ring: &[Point3]| -> (f64, f64) {
            let mut lo = 1.0_f64;
            let mut hi = -1.0_f64;
            for q in ring {
                if let Some(u) = (*q - centre).normalized() {
                    let d = u.dot(axis);
                    lo = lo.min(d);
                    hi = hi.max(d);
                }
            }
            (lo, hi)
        };
        let (lo0, hi0) = band_range(&rings[0]);
        let (lo1, hi1) = band_range(&rings[1]);
        let min_d = hi0.min(hi1);
        let max_d = lo0.max(lo1);
        let d = unit_p.dot(axis);
        return d >= min_d.min(max_d) - 1e-5 && d <= min_d.max(max_d) + 1e-5;
    }
    false
}

fn classify_candidate(
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_>,
    splitter_index: &SplitterIndex,
    basis: &CameraBasis,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    match &candidate.curve {
        CandidateCurve::Polyline(points) => {
            for pair in points.windows(2) {
                classify_line_segment(
                    pair[0],
                    pair[1],
                    candidate,
                    face_index,
                    splitter_index,
                    basis,
                    tol_2d,
                    depth_eps,
                    out,
                );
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
            classify_coplanar_circle(
                *center,
                *radius,
                *depth,
                *start_angle,
                *sweep,
                *is_full,
                candidate,
                face_index,
                splitter_index,
                tol_2d,
                depth_eps,
                out,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn classify_line_segment(
    p0: Point3,
    p1: Point3,
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_>,
    splitter_index: &SplitterIndex,
    basis: &CameraBasis,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    let (q0, z0) = basis.project(p0);
    let (q1, z1) = basis.project(p1);
    let len_2d = dist_2d(q0, q1);
    if len_2d <= tol_2d {
        return;
    }
    let seg_min = [q0[0].min(q1[0]), q0[1].min(q1[1])];
    let seg_max = [q0[0].max(q1[0]), q0[1].max(q1[1])];
    let z_max = z0.max(z1);

    let mut params = vec![0.0_f64, 1.0_f64];
    let eps_t = (tol_2d / len_2d).min(1e-6);

    for idx in splitter_index.query(seg_min, seg_max, tol_2d) {
        match splitter_index.primitives[idx] {
            SplitPrimitive::Line {
                start,
                end,
                min_depth,
            } => {
                if min_depth > z_max + depth_eps {
                    continue;
                }
                collect_segment_split_params(q0, q1, start, end, eps_t, tol_2d, &mut params);
            }
            SplitPrimitive::Arc {
                center,
                radius,
                depth,
                start_angle,
                sweep,
                is_full,
            } => {
                if depth > z_max + depth_eps {
                    continue;
                }
                collect_segment_circle_split_params(
                    q0,
                    q1,
                    center,
                    radius,
                    start_angle,
                    sweep,
                    is_full,
                    eps_t,
                    tol_2d,
                    &mut params,
                );
            }
        }
    }

    params.sort_by(f64::total_cmp);
    params.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

    let mut intervals: Vec<(f64, f64, ProjectedEdgeKind)> = Vec::new();
    for pair in params.windows(2) {
        let (t0, t1) = (pair[0], pair[1]);
        if (t1 - t0) * len_2d <= tol_2d {
            continue;
        }
        let tm = 0.5 * (t0 + t1);
        let qm = [q0[0] + (q1[0] - q0[0]) * tm, q0[1] + (q1[1] - q0[1]) * tm];
        let zm = z0 + (z1 - z0) * tm;
        let hidden = is_point_occluded(qm, zm, candidate, face_index, depth_eps);
        let kind = if hidden {
            ProjectedEdgeKind::Hidden
        } else {
            candidate.base_kind
        };
        if let Some(last) = intervals.last_mut()
            && last.2 == kind
            && (last.1 - t0).abs() <= 1e-9
        {
            last.1 = t1;
        } else {
            intervals.push((t0, t1, kind));
        }
    }

    for (t0, t1, kind) in intervals {
        let start = [q0[0] + (q1[0] - q0[0]) * t0, q0[1] + (q1[1] - q0[1]) * t0];
        let end = [q0[0] + (q1[0] - q0[0]) * t1, q0[1] + (q1[1] - q0[1]) * t1];
        if dist_2d(start, end) <= tol_2d {
            continue;
        }
        out.push(ProjectedSegment {
            curve: ProjectedCurve2D::Line { start, end },
            kind,
            source_body: candidate.source_body.clone(),
            source_edge: candidate.source_edge.clone(),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn classify_coplanar_circle(
    center: [f64; 2],
    radius: f64,
    depth: f64,
    start_angle: f64,
    sweep: f64,
    is_full: bool,
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_>,
    splitter_index: &SplitterIndex,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    let c_min = [center[0] - radius, center[1] - radius];
    let c_max = [center[0] + radius, center[1] + radius];
    let mut params = vec![0.0_f64, 1.0_f64];

    for idx in splitter_index.query(c_min, c_max, tol_2d) {
        match splitter_index.primitives[idx] {
            SplitPrimitive::Line {
                start,
                end,
                min_depth,
            } => {
                if min_depth > depth + depth_eps {
                    continue;
                }
                collect_circle_segment_split_params(
                    center,
                    radius,
                    start_angle,
                    sweep,
                    start,
                    end,
                    tol_2d,
                    &mut params,
                );
            }
            SplitPrimitive::Arc {
                center: c1,
                radius: r1,
                depth: d1,
                start_angle: s1,
                sweep: sw1,
                is_full: full1,
            } => {
                if d1 > depth + depth_eps {
                    continue;
                }
                collect_circle_circle_split_params(
                    center,
                    radius,
                    start_angle,
                    sweep,
                    c1,
                    r1,
                    s1,
                    sw1,
                    full1,
                    tol_2d,
                    &mut params,
                );
            }
        }
    }

    params.sort_by(f64::total_cmp);
    params.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

    let mut intervals: Vec<(f64, f64, ProjectedEdgeKind)> = Vec::new();
    for pair in params.windows(2) {
        let (s0, s1) = (pair[0], pair[1]);
        if (s1 - s0) * sweep.abs() * radius <= tol_2d {
            continue;
        }
        let sm = 0.5 * (s0 + s1);
        let theta = start_angle + sweep * sm;
        let qm = [
            center[0] + radius * theta.cos(),
            center[1] + radius * theta.sin(),
        ];
        let hidden = is_point_occluded(qm, depth, candidate, face_index, depth_eps);
        let kind = if hidden {
            ProjectedEdgeKind::Hidden
        } else {
            candidate.base_kind
        };
        if let Some(last) = intervals.last_mut()
            && last.2 == kind
            && (last.1 - s0).abs() <= 1e-9
        {
            last.1 = s1;
        } else {
            intervals.push((s0, s1, kind));
        }
    }

    // Wrap-around merge for a full circle when start and end intervals share the same visibility.
    if is_full
        && intervals.len() > 1
        && intervals.first().map(|x| x.2) == intervals.last().map(|x| x.2)
    {
        let last = intervals.pop().expect("len > 1");
        intervals[0].0 = last.0 - 1.0;
    }

    if is_full && intervals.len() == 1 && (intervals[0].1 - intervals[0].0 - 1.0).abs() <= 1e-6 {
        out.push(ProjectedSegment {
            curve: ProjectedCurve2D::Circle { center, radius },
            kind: intervals[0].2,
            source_body: candidate.source_body.clone(),
            source_edge: candidate.source_edge.clone(),
        });
        return;
    }

    let ccw = sweep >= 0.0;
    for (s0, s1, kind) in intervals {
        let a0 = normalize_angle(start_angle + sweep * s0);
        let a1 = normalize_angle(start_angle + sweep * s1);
        out.push(ProjectedSegment {
            curve: ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle: a0,
                end_angle: a1,
                ccw,
            },
            kind,
            source_body: candidate.source_body.clone(),
            source_edge: candidate.source_edge.clone(),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_segment_circle_split_params(
    q0: [f64; 2],
    q1: [f64; 2],
    center: [f64; 2],
    radius: f64,
    start_angle: f64,
    sweep: f64,
    is_full: bool,
    eps_t: f64,
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let d = sub_2d(q1, q0);
    let f = sub_2d(q0, center);
    let aa = dot_2d(d, d);
    if aa <= tol_2d * tol_2d {
        return;
    }
    let bb = 2.0 * dot_2d(f, d);
    let cc = dot_2d(f, f) - radius * radius;
    let disc = bb * bb - 4.0 * aa * cc;
    if disc < -1e-9 * aa * radius * radius {
        return;
    }
    let sqrt_d = disc.max(0.0).sqrt();
    for sign in [-1.0, 1.0] {
        let t = (-bb + sign * sqrt_d) / (2.0 * aa);
        if t > eps_t && t < 1.0 - eps_t {
            if is_full {
                params.push(t);
            } else {
                let pt = [q0[0] + d[0] * t, q0[1] + d[1] * t];
                let angle = (pt[1] - center[1]).atan2(pt[0] - center[0]);
                if arc_parameter(angle, start_angle, sweep).is_some() {
                    params.push(t);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_circle_circle_split_params(
    c0: [f64; 2],
    r0: f64,
    start0: f64,
    sweep0: f64,
    c1: [f64; 2],
    r1: f64,
    start1: f64,
    sweep1: f64,
    is_full1: bool,
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let dx = c1[0] - c0[0];
    let dy = c1[1] - c0[1];
    let d = dx.hypot(dy);
    if d <= tol_2d || d > r0 + r1 + tol_2d || d < (r0 - r1).abs() - tol_2d {
        return;
    }
    let a = (r0 * r0 - r1 * r1 + d * d) / (2.0 * d);
    let h2 = r0 * r0 - a * a;
    if h2 < -tol_2d * (r0 + r1) {
        return;
    }
    let h = h2.max(0.0).sqrt();
    let ux = dx / d;
    let uy = dy / d;
    let px = c0[0] + a * ux;
    let py = c0[1] + a * uy;
    for sign in [-1.0, 1.0] {
        let pt = [px + sign * h * (-uy), py + sign * h * ux];
        let ang0 = (pt[1] - c0[1]).atan2(pt[0] - c0[0]);
        if let Some(s) = arc_parameter(ang0, start0, sweep0)
            && s > 1e-7
            && s < 1.0 - 1e-7
        {
            if is_full1 {
                params.push(s);
            } else {
                let ang1 = (pt[1] - c1[1]).atan2(pt[0] - c1[0]);
                if arc_parameter(ang1, start1, sweep1).is_some() {
                    params.push(s);
                }
            }
        }
    }
}

fn collect_segment_split_params(
    q0: [f64; 2],
    q1: [f64; 2],
    a: [f64; 2],
    b: [f64; 2],
    eps_t: f64,
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let r = sub_2d(q1, q0);
    let s = sub_2d(b, a);
    let r_len2 = dot_2d(r, r);
    let s_len2 = dot_2d(s, s);
    if r_len2 <= tol_2d * tol_2d || s_len2 <= tol_2d * tol_2d {
        return;
    }
    let denom = cross_2d(r, s);
    let qp = sub_2d(a, q0);
    let scale = (r_len2 * s_len2).sqrt();
    if denom.abs() <= 1e-12 * scale {
        // Collinear check: project triangle edge endpoints onto q0->q1 if close to the line.
        let perp_dist = cross_2d(qp, r).abs() / r_len2.sqrt();
        if perp_dist <= tol_2d {
            for p in [a, b] {
                let t = dot_2d(sub_2d(p, q0), r) / r_len2;
                if t > eps_t && t < 1.0 - eps_t {
                    params.push(t);
                }
            }
        }
        return;
    }
    let t = cross_2d(qp, s) / denom;
    let u = cross_2d(qp, r) / denom;
    let eps_u = (tol_2d / s_len2.sqrt()).min(1e-5);
    if t > eps_t && t < 1.0 - eps_t && u >= -eps_u && u <= 1.0 + eps_u {
        params.push(t);
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_circle_segment_split_params(
    center: [f64; 2],
    radius: f64,
    start_angle: f64,
    sweep: f64,
    a: [f64; 2],
    b: [f64; 2],
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let d = sub_2d(b, a);
    let f = sub_2d(a, center);
    let aa = dot_2d(d, d);
    if aa <= tol_2d * tol_2d {
        return;
    }
    let bb = 2.0 * dot_2d(f, d);
    let cc = dot_2d(f, f) - radius * radius;
    let disc = bb * bb - 4.0 * aa * cc;
    if disc < -1e-9 * aa * radius * radius {
        return;
    }
    let sqrt_d = disc.max(0.0).sqrt();
    let eps_u = (tol_2d / aa.sqrt()).min(1e-5);
    for sign in [-1.0, 1.0] {
        let u = (-bb + sign * sqrt_d) / (2.0 * aa);
        if u >= -eps_u && u <= 1.0 + eps_u {
            let uc = u.clamp(0.0, 1.0);
            let pt = [a[0] + d[0] * uc, a[1] + d[1] * uc];
            let angle = (pt[1] - center[1]).atan2(pt[0] - center[0]);
            if let Some(s) = arc_parameter(angle, start_angle, sweep)
                && s > 1e-7
                && s < 1.0 - 1e-7
            {
                params.push(s);
            }
        }
    }
}

fn arc_parameter(angle: f64, start_angle: f64, sweep: f64) -> Option<f64> {
    if sweep.abs() <= 1e-12 {
        return None;
    }
    let delta = if sweep > 0.0 {
        (angle - start_angle).rem_euclid(TAU)
    } else {
        (start_angle - angle).rem_euclid(TAU)
    };
    let abs_sweep = sweep.abs();
    if delta <= abs_sweep + 1e-7 {
        Some((delta / abs_sweep).clamp(0.0, 1.0))
    } else {
        None
    }
}

fn should_skip_face(
    body_index: usize,
    face_id: EntityId,
    is_planar: bool,
    candidate: &CandidateEdge,
) -> bool {
    if body_index != candidate.body_index || !candidate.adjacent_faces.contains(&face_id) {
        return false;
    }
    // Planar adjacent faces cannot self-occlude their own boundary edge, and analytic
    // silhouettes never self-occlude against their own generating surface.
    is_planar || candidate.base_kind == ProjectedEdgeKind::Silhouette
}

fn is_point_occluded(
    q: [f64; 2],
    z: f64,
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_>,
    depth_eps: f64,
) -> bool {
    let ray_origin =
        Point3::new(0.0, 0.0, 0.0) + face_index.basis.right * q[0] + face_index.basis.up * q[1];
    let ray_dir = face_index.basis.forward;

    for cap in &face_index.cut_caps {
        if should_skip_face(cap.body_index, cap.face_id, true, candidate) {
            continue;
        }
        if cap.min_depth >= z - depth_eps {
            continue;
        }
        if q[0] < cap.min_2d[0] - face_index.tol_2d
            || q[0] > cap.max_2d[0] + face_index.tol_2d
            || q[1] < cap.min_2d[1] - face_index.tol_2d
            || q[1] > cap.max_2d[1] + face_index.tol_2d
        {
            continue;
        }
        if let Some((sec_origin, sec_normal, _)) = face_index.section {
            let denom = sec_normal.dot(ray_dir);
            if denom.abs() > 1e-12 {
                let t_hit = (sec_origin - ray_origin).dot(sec_normal) / denom;
                if t_hit < z - depth_eps && point_in_loops_2d(q, &cap.loops_2d) {
                    return true;
                }
            }
        }
    }

    let query_box = Aabb3::new(
        Point3::new(q[0] - face_index.tol_2d, q[1] - face_index.tol_2d, -1.0),
        Point3::new(q[0] + face_index.tol_2d, q[1] + face_index.tol_2d, 1.0),
    );
    let candidate_faces = face_index.face_bvh.query_aabb(query_box);
    for idx in candidate_faces {
        let occ = &face_index.faces[idx];
        if should_skip_face(occ.body_index, occ.face.id, occ.is_planar, candidate) {
            continue;
        }
        if occ.min_depth >= z - depth_eps {
            continue;
        }
        if ray_hits_occluding_face(
            occ, candidate, ray_origin, ray_dir, z, depth_eps, face_index,
        ) {
            return true;
        }
    }
    false
}

fn ray_hits_occluding_face(
    occ: &OccludingFace<'_>,
    candidate: &CandidateEdge,
    ray_origin: Point3,
    ray_dir: Vector3,
    z_cand: f64,
    depth_eps: f64,
    face_index: &FaceOccluderIndex<'_>,
) -> bool {
    let within_section = |p: Point3| -> bool {
        match face_index.section {
            Some((sec_origin, sec_normal, plane_eps)) => {
                (p - sec_origin).dot(sec_normal) <= plane_eps
            }
            None => true,
        }
    };
    let adj_curved = !occ.is_planar
        && occ.body_index == candidate.body_index
        && candidate.adjacent_faces.contains(&occ.face.id);
    let margin = if adj_curved {
        depth_eps.max(face_index.scene_scale * 5e-4)
    } else {
        depth_eps
    };

    let valid_domain = occ.face.domain.filter(|d| {
        d.u0.is_finite()
            && d.u1.is_finite()
            && d.v0.is_finite()
            && d.v1.is_finite()
            && d.u1 > d.u0
            && d.v1 > d.v0
    });
    let check_analytic_t = |t: f64| -> bool {
        if !t.is_finite() || t >= z_cand - margin {
            return false;
        }
        let p = ray_origin + ray_dir * t;
        if !within_section(p) {
            return false;
        }
        let Some((u, v)) = occ.surface.invert(p, valid_domain, face_index.inv_tol) else {
            return false;
        };
        if adj_curved && occ.surface.eval(u, v).normal.dot(ray_dir).abs() <= 0.1 {
            return false;
        }
        occ.analytic_trim
            .get_or_init(|| PreparedFaceTrim::new(occ.body, occ.face, face_index.tol))
            .as_ref()
            .is_some_and(|trim| trim.contains_uv((u, v)))
    };

    match occ.surface {
        SurfaceDef::Plane { origin, normal } => {
            let denom = normal.dot(ray_dir);
            if denom.abs() <= 1e-12 {
                return false;
            }
            let t = (*origin - ray_origin).dot(*normal) / denom;
            check_analytic_t(t)
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let Some(a) = axis.normalized() else {
                return false;
            };
            let oc = ray_origin - *origin;
            let dp = oc - a * oc.dot(a);
            let dd = ray_dir - a * ray_dir.dot(a);
            let aa = dd.dot(dd);
            if aa <= 1e-18 {
                return false;
            }
            let bb = 2.0 * dp.dot(dd);
            let cc = dp.dot(dp) - radius * radius;
            let disc = bb * bb - 4.0 * aa * cc;
            if disc < 0.0 {
                return false;
            }
            let sq = disc.sqrt();
            check_analytic_t((-bb - sq) / (2.0 * aa)) || check_analytic_t((-bb + sq) / (2.0 * aa))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let oc = ray_origin - *centre;
            let bb = 2.0 * oc.dot(ray_dir);
            let cc = oc.dot(oc) - radius * radius;
            let disc = bb * bb - 4.0 * cc;
            if disc < 0.0 {
                return false;
            }
            let sq = disc.sqrt();
            check_analytic_t(0.5 * (-bb - sq)) || check_analytic_t(0.5 * (-bb + sq))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let Some(a) = axis.normalized() else {
                return false;
            };
            let k2 = slope * slope;
            let oc = ray_origin - *apex;
            let da = ray_dir.dot(a);
            let oa = oc.dot(a);
            let d_perp = ray_dir - a * da;
            let o_perp = oc - a * oa;
            let aa = d_perp.dot(d_perp) - k2 * da * da;
            let bb = 2.0 * (o_perp.dot(d_perp) - k2 * oa * da);
            let cc = o_perp.dot(o_perp) - k2 * oa * oa;
            if aa.abs() <= 1e-14 {
                if bb.abs() <= 1e-14 {
                    return false;
                }
                return check_analytic_t(-cc / bb);
            }
            let disc = bb * bb - 4.0 * aa * cc;
            if disc < 0.0 {
                return false;
            }
            let sq = disc.sqrt();
            check_analytic_t((-bb - sq) / (2.0 * aa)) || check_analytic_t((-bb + sq) / (2.0 * aa))
        }
        SurfaceDef::Torus { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Extrusion { .. }
        | SurfaceDef::Offset { .. }
        | SurfaceDef::Nurbs(_) => {
            let ray_origin_far = ray_origin + ray_dir * face_index.min_ray_z;
            let hits = occ
                .ray_face
                .as_ref()
                .map_or_else(Vec::new, |prepared| prepared.hits(ray_origin_far, ray_dir));
            let graze_eps = depth_eps.max(face_index.scene_scale * 1e-5);
            for hit in hits {
                if adj_curved && hit.grazing {
                    continue;
                }
                let z_hit = face_index.min_ray_z + hit.t;
                let req_margin = if hit.grazing { graze_eps } else { margin };
                if z_hit < z_cand - req_margin && within_section(hit.point) {
                    return true;
                }
            }
            false
        }
    }
}

fn point_in_loops_2d(q: [f64; 2], loops: &[Vec<[f64; 2]>]) -> bool {
    let mut inside = false;
    for lp in loops {
        let n = lp.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let pi = lp[i];
            let pj = lp[j];
            let crosses = (pi[1] > q[1]) != (pj[1] > q[1]);
            if crosses {
                let x_int = (pj[0] - pi[0]) * (q[1] - pi[1]) / (pj[1] - pi[1]) + pi[0];
                if q[0] < x_int {
                    inside = !inside;
                }
            }
            j = i;
        }
    }
    inside
}

fn merge_adjacent_segments(
    segments: Vec<ProjectedSegment>,
    tol_2d: f64,
    ang_tol: f64,
) -> Vec<ProjectedSegment> {
    let mut out: Vec<ProjectedSegment> = Vec::with_capacity(segments.len());
    for seg in segments {
        if let Some(prev) = out.last_mut()
            && try_merge_pair(prev, &seg, tol_2d, ang_tol)
        {
            continue;
        }
        out.push(seg);
    }
    out
}

fn try_merge_pair(
    prev: &mut ProjectedSegment,
    next: &ProjectedSegment,
    tol_2d: f64,
    ang_tol: f64,
) -> bool {
    if prev.kind != next.kind
        || prev.source_body != next.source_body
        || prev.source_edge != next.source_edge
    {
        return false;
    }
    match (&mut prev.curve, &next.curve) {
        (ProjectedCurve2D::Line { start, end }, ProjectedCurve2D::Line { start: ns, end: ne }) => {
            if dist_2d(*end, *ns) > tol_2d {
                return false;
            }
            let d1 = sub_2d(*end, *start);
            let d2 = sub_2d(*ne, *ns);
            let l1 = norm_2d(d1);
            let l2 = norm_2d(d2);
            if l1 <= tol_2d || l2 <= tol_2d {
                return false;
            }
            let cos = dot_2d(d1, d2) / (l1 * l2);
            if cos >= 1.0 - ang_tol.max(1e-6) {
                *end = *ne;
                return true;
            }
            false
        }
        (
            ProjectedCurve2D::Arc {
                center: c1,
                radius: r1,
                start_angle: s1,
                end_angle: e1,
                ccw: ccw1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                start_angle: s2,
                end_angle: e2,
                ccw: ccw2,
            },
        ) => {
            if dist_2d(*c1, *c2) > tol_2d || (*r1 - *r2).abs() > tol_2d || *ccw1 != *ccw2 {
                return false;
            }
            if angle_diff(*e1, *s2) > 1e-6 {
                return false;
            }
            let total = arc_sweep(*s1, *e1, *ccw1) + arc_sweep(*s2, *e2, *ccw2);
            if (total - TAU).abs() <= 1e-5 {
                prev.curve = ProjectedCurve2D::Circle {
                    center: *c1,
                    radius: *r1,
                };
            } else {
                *e1 = *e2;
            }
            true
        }
        _ => false,
    }
}

fn deduplicate_segments(
    segments: Vec<ProjectedSegment>,
    tol_2d: f64,
    ang_tol: f64,
) -> Vec<ProjectedSegment> {
    // Process higher-priority segments first (Visible > Silhouette > Hidden > Centerline > Hatch),
    // then longer segments first within the same priority, so subsumption is exact and deterministic.
    let mut ordered = segments;
    ordered.sort_by(|a, b| {
        b.kind
            .priority()
            .cmp(&a.kind.priority())
            .then_with(|| curve_measure(&b.curve).total_cmp(&curve_measure(&a.curve)))
            .then_with(|| b.source_edge.is_some().cmp(&a.source_edge.is_some()))
            .then_with(|| a.source_body.cmp(&b.source_body))
            .then_with(|| a.source_edge.cmp(&b.source_edge))
    });

    let mut kept: Vec<ProjectedSegment> = Vec::with_capacity(ordered.len());
    for seg in ordered {
        let covered = kept
            .iter()
            .any(|existing| segment_subsumes(existing, &seg, tol_2d, ang_tol));
        if !covered {
            kept.push(seg);
        }
    }
    kept
}

fn curve_measure(curve: &ProjectedCurve2D) -> f64 {
    match *curve {
        ProjectedCurve2D::Line { start, end } => dist_2d(start, end),
        ProjectedCurve2D::Circle { radius, .. } => TAU * radius,
        ProjectedCurve2D::Arc {
            radius,
            start_angle,
            end_angle,
            ccw,
            ..
        } => radius * arc_sweep(start_angle, end_angle, ccw),
    }
}

fn segment_subsumes(
    existing: &ProjectedSegment,
    candidate: &ProjectedSegment,
    tol_2d: f64,
    ang_tol: f64,
) -> bool {
    if (existing.kind == ProjectedEdgeKind::Centerline
        || candidate.kind == ProjectedEdgeKind::Centerline)
        && existing.kind != candidate.kind
    {
        return false;
    }
    if existing.kind == ProjectedEdgeKind::Hidden && candidate.kind == ProjectedEdgeKind::Hatch {
        return false;
    }
    match (&existing.curve, &candidate.curve) {
        (
            ProjectedCurve2D::Line { start: a0, end: a1 },
            ProjectedCurve2D::Line { start: b0, end: b1 },
        ) => {
            let (ea0, ea1) = canonical_line(*a0, *a1);
            let (eb0, eb1) = canonical_line(*b0, *b1);
            if dist_2d(ea0, eb0) <= tol_2d && dist_2d(ea1, eb1) <= tol_2d {
                return existing.kind.priority() >= candidate.kind.priority();
            }
            // Collinear containment check for subsumed hidden segments or same-body collinear lines.
            let allow_subsegment = existing.kind.priority() > candidate.kind.priority()
                || (existing.kind == candidate.kind
                    && existing.source_body == candidate.source_body);
            if !allow_subsegment {
                return false;
            }
            line_contains_line(*a0, *a1, *b0, *b1, tol_2d)
        }
        (
            ProjectedCurve2D::Circle {
                center: c1,
                radius: r1,
            },
            ProjectedCurve2D::Circle {
                center: c2,
                radius: r2,
            },
        ) => {
            dist_2d(*c1, *c2) <= tol_2d
                && (*r1 - *r2).abs() <= tol_2d
                && existing.kind.priority() >= candidate.kind.priority()
        }
        (
            ProjectedCurve2D::Circle {
                center: c1,
                radius: r1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                ..
            },
        ) => {
            dist_2d(*c1, *c2) <= tol_2d
                && (*r1 - *r2).abs() <= tol_2d
                && (existing.kind.priority() > candidate.kind.priority()
                    || (existing.kind == candidate.kind
                        && existing.source_body == candidate.source_body))
        }
        (
            ProjectedCurve2D::Arc {
                center: c1,
                radius: r1,
                start_angle: s1,
                end_angle: e1,
                ccw: ccw1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                start_angle: s2,
                end_angle: e2,
                ccw: ccw2,
            },
        ) => {
            let _ = ang_tol;
            if dist_2d(*c1, *c2) > tol_2d || (*r1 - *r2).abs() > tol_2d {
                return false;
            }
            let same_arc = (*ccw1 == *ccw2
                && angle_diff(*s1, *s2) <= 1e-6
                && angle_diff(*e1, *e2) <= 1e-6)
                || (*ccw1 != *ccw2 && angle_diff(*s1, *e2) <= 1e-6 && angle_diff(*e1, *s2) <= 1e-6);
            same_arc && existing.kind.priority() >= candidate.kind.priority()
        }
        (ProjectedCurve2D::Circle { center, radius }, ProjectedCurve2D::Line { start, end })
            if candidate.kind == ProjectedEdgeKind::Silhouette
                && existing.kind.priority() > candidate.kind.priority() =>
        {
            let chord_tol = (tol_2d * 4.0).max(*radius * 1e-3);
            let len = dist_2d(*start, *end);
            let mid = [0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])];
            let mid_r = (*radius * *radius - 0.25 * len * len).max(0.0).sqrt();
            len <= 0.5 * *radius
                && (dist_2d(*start, *center) - *radius).abs() <= chord_tol
                && (dist_2d(mid, *center) - mid_r).abs() <= chord_tol
                && (dist_2d(*end, *center) - *radius).abs() <= chord_tol
        }
        (
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ccw,
            },
            ProjectedCurve2D::Line { start, end },
        ) if candidate.kind == ProjectedEdgeKind::Silhouette
            && existing.kind.priority() > candidate.kind.priority() =>
        {
            let chord_tol = (tol_2d * 4.0).max(*radius * 1e-3);
            let len = dist_2d(*start, *end);
            let mid = [0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])];
            let mid_r = (*radius * *radius - 0.25 * len * len).max(0.0).sqrt();
            let mid_angle = (mid[1] - center[1]).atan2(mid[0] - center[0]);
            len <= 0.5 * *radius
                && (dist_2d(*start, *center) - *radius).abs() <= chord_tol
                && (dist_2d(mid, *center) - mid_r).abs() <= chord_tol
                && (dist_2d(*end, *center) - *radius).abs() <= chord_tol
                && angle_in_arc(mid_angle, *start_angle, *end_angle, *ccw)
        }
        _ => false,
    }
}

fn line_contains_line(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2], tol_2d: f64) -> bool {
    let dir = sub_2d(a1, a0);
    let len2 = dot_2d(dir, dir);
    if len2 <= tol_2d * tol_2d {
        return false;
    }
    let len = len2.sqrt();
    for p in [b0, b1] {
        let offset = sub_2d(p, a0);
        let perp = cross_2d(offset, dir).abs() / len;
        if perp > tol_2d {
            return false;
        }
        let t = dot_2d(offset, dir) / len2;
        let eps = tol_2d / len;
        if t < -eps || t > 1.0 + eps {
            return false;
        }
    }
    true
}

fn sort_segments_canonically(segments: &mut [ProjectedSegment]) {
    segments.sort_by(compare_segments);
}

fn compare_segments(a: &ProjectedSegment, b: &ProjectedSegment) -> Ordering {
    a.kind
        .sort_rank()
        .cmp(&b.kind.sort_rank())
        .then_with(|| a.source_body.cmp(&b.source_body))
        .then_with(|| a.source_edge.cmp(&b.source_edge))
        .then_with(|| compare_curves(&a.curve, &b.curve))
}

fn compare_curves(a: &ProjectedCurve2D, b: &ProjectedCurve2D) -> Ordering {
    let rank = |c: &ProjectedCurve2D| match c {
        ProjectedCurve2D::Line { .. } => 0u8,
        ProjectedCurve2D::Arc { .. } => 1u8,
        ProjectedCurve2D::Circle { .. } => 2u8,
    };
    rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
        (
            ProjectedCurve2D::Line { start: s1, end: e1 },
            ProjectedCurve2D::Line { start: s2, end: e2 },
        ) => s1[0]
            .total_cmp(&s2[0])
            .then_with(|| s1[1].total_cmp(&s2[1]))
            .then_with(|| e1[0].total_cmp(&e2[0]))
            .then_with(|| e1[1].total_cmp(&e2[1])),
        (
            ProjectedCurve2D::Arc {
                center: c1,
                radius: r1,
                start_angle: s1,
                end_angle: e1,
                ccw: w1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                start_angle: s2,
                end_angle: e2,
                ccw: w2,
            },
        ) => c1[0]
            .total_cmp(&c2[0])
            .then_with(|| c1[1].total_cmp(&c2[1]))
            .then_with(|| r1.total_cmp(r2))
            .then_with(|| s1.total_cmp(s2))
            .then_with(|| e1.total_cmp(e2))
            .then_with(|| w1.cmp(w2)),
        (
            ProjectedCurve2D::Circle {
                center: c1,
                radius: r1,
            },
            ProjectedCurve2D::Circle {
                center: c2,
                radius: r2,
            },
        ) => c1[0]
            .total_cmp(&c2[0])
            .then_with(|| c1[1].total_cmp(&c2[1]))
            .then_with(|| r1.total_cmp(r2)),
        _ => Ordering::Equal,
    })
}

fn compute_bounds(segments: &[ProjectedSegment]) -> ([f64; 2], [f64; 2]) {
    if segments.is_empty() {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let mut include = |p: [f64; 2]| {
        min[0] = min[0].min(p[0]);
        min[1] = min[1].min(p[1]);
        max[0] = max[0].max(p[0]);
        max[1] = max[1].max(p[1]);
    };

    for seg in segments {
        match seg.curve {
            ProjectedCurve2D::Line { start, end } => {
                include(start);
                include(end);
            }
            ProjectedCurve2D::Circle { center, radius } => {
                include([center[0] - radius, center[1] - radius]);
                include([center[0] + radius, center[1] + radius]);
            }
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ccw,
            } => {
                include([
                    center[0] + radius * start_angle.cos(),
                    center[1] + radius * start_angle.sin(),
                ]);
                include([
                    center[0] + radius * end_angle.cos(),
                    center[1] + radius * end_angle.sin(),
                ]);
                for cardinal in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
                    if angle_in_arc(cardinal, start_angle, end_angle, ccw) {
                        include([
                            center[0] + radius * cardinal.cos(),
                            center[1] + radius * cardinal.sin(),
                        ]);
                    }
                }
            }
        }
    }
    if !min[0].is_finite() {
        ([0.0, 0.0], [0.0, 0.0])
    } else {
        (min, max)
    }
}

fn angle_in_arc(theta: f64, start: f64, end: f64, ccw: bool) -> bool {
    let sweep = arc_sweep(start, end, ccw);
    let offset = if ccw {
        (theta - start).rem_euclid(TAU)
    } else {
        (start - theta).rem_euclid(TAU)
    };
    offset <= sweep + 1e-12
}

fn arc_sweep(start: f64, end: f64, ccw: bool) -> f64 {
    let raw = if ccw {
        (end - start).rem_euclid(TAU)
    } else {
        (start - end).rem_euclid(TAU)
    };
    if raw <= 1e-12 { TAU } else { raw }
}

fn normalize_angle(a: f64) -> f64 {
    let r = a.rem_euclid(TAU);
    if (r - TAU).abs() <= 1e-12 { 0.0 } else { r }
}

fn angle_diff(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(TAU);
    d.min(TAU - d)
}

fn canonical_line(a: [f64; 2], b: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let cmp = a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1]));
    if cmp != Ordering::Greater {
        (a, b)
    } else {
        (b, a)
    }
}

fn sub_2d(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn norm_2d(a: [f64; 2]) -> f64 {
    dot_2d(a, a).sqrt()
}

fn dist_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    norm_2d(sub_2d(a, b))
}

fn compare_point3(a: Point3, b: Point3) -> Ordering {
    a.x.total_cmp(&b.x)
        .then_with(|| a.y.total_cmp(&b.y))
        .then_with(|| a.z.total_cmp(&b.z))
}

fn compare_point2(a: [f64; 2], b: [f64; 2]) -> Ordering {
    a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1]))
}

fn plane_crossing(a: Point3, da: f64, b: Point3, db: f64) -> Point3 {
    let (p0, d0, p1, d1) = if compare_point3(a, b) != Ordering::Greater {
        (a, da, b, db)
    } else {
        (b, db, a, da)
    };
    let denom = d0 - d1;
    let t = if denom.abs() <= 1e-18 {
        0.5
    } else {
        (d0 / denom).clamp(0.0, 1.0)
    };
    Point3::new(
        p0.x + (p1.x - p0.x) * t,
        p0.y + (p1.y - p0.y) * t,
        p0.z + (p1.z - p0.z) * t,
    )
}

fn clip_segment_to_section(
    p0: Point3,
    p1: Point3,
    sec_origin: Point3,
    sec_normal: Vector3,
    plane_eps: f64,
) -> Option<(Point3, Point3)> {
    let d0 = (p0 - sec_origin).dot(sec_normal);
    let d1 = (p1 - sec_origin).dot(sec_normal);
    if d0 > plane_eps && d1 > plane_eps {
        return None;
    }
    if d0 <= plane_eps && d1 <= plane_eps {
        return Some((p0, p1));
    }
    let cross = plane_crossing(p0, d0, p1, d1);
    if d0 <= plane_eps {
        Some((p0, cross))
    } else {
        Some((cross, p1))
    }
}

fn clip_polyline_by_section(
    pts: Vec<Point3>,
    section: Option<(Point3, Vector3, f64)>,
) -> Vec<CandidateCurve> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let Some((sec_origin, sec_normal, plane_eps)) = section else {
        return vec![CandidateCurve::Polyline(pts)];
    };
    let mut runs: Vec<Vec<Point3>> = Vec::new();
    let mut current: Vec<Point3> = Vec::new();
    for pair in pts.windows(2) {
        if let Some((a, b)) =
            clip_segment_to_section(pair[0], pair[1], sec_origin, sec_normal, plane_eps)
        {
            if current.last().is_some_and(|last| last.distance(a) <= 1e-9) {
                current.push(b);
            } else {
                if current.len() >= 2 {
                    runs.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                current.push(a);
                current.push(b);
            }
        } else if current.len() >= 2 {
            runs.push(std::mem::take(&mut current));
        } else {
            current.clear();
        }
    }
    if current.len() >= 2 {
        runs.push(current);
    }
    runs.into_iter().map(CandidateCurve::Polyline).collect()
}

#[allow(clippy::too_many_arguments)]
fn clip_circle_angles_to_section(
    centre: Point3,
    unit_n: Vector3,
    radius: f64,
    start: f64,
    span: f64,
    sec_origin: Point3,
    sec_normal: Vector3,
    plane_eps: f64,
) -> Vec<(f64, f64)> {
    let c0 = (centre - sec_origin).dot(sec_normal);
    let (cu, cv) = CurveDef::basis(unit_n);
    let a = radius * cu.dot(sec_normal);
    let b = radius * cv.dot(sec_normal);
    let amp = a.hypot(b);
    if amp <= 1e-12 * radius.max(1.0) {
        return if c0 <= plane_eps {
            vec![(start, span)]
        } else {
            Vec::new()
        };
    }
    let rhs = (-c0 + plane_eps) / amp;
    if rhs >= 1.0 - 1e-12 {
        return vec![(start, span)];
    }
    if rhs <= -1.0 + 1e-12 {
        return Vec::new();
    }

    let alpha = rhs.clamp(-1.0, 1.0).acos();
    let phi = b.atan2(a);
    let valid_lo = phi + alpha;
    let valid_hi = phi + TAU - alpha;

    let arc_lo = start.min(start + span);
    let arc_hi = start.max(start + span);
    let k_min = ((arc_lo - valid_hi) / TAU).floor() as i64 - 1;
    let k_max = ((arc_hi - valid_lo) / TAU).ceil() as i64 + 1;

    let mut pieces = Vec::new();
    for k in k_min..=k_max {
        let shift = (k as f64) * TAU;
        let lo = arc_lo.max(valid_lo + shift);
        let hi = arc_hi.min(valid_hi + shift);
        if hi - lo > 1e-9 {
            if span >= 0.0 {
                pieces.push((lo, hi - lo));
            } else {
                pieces.push((hi, -(hi - lo)));
            }
        }
    }
    pieces
}

struct BodySectionResult {
    has_geometry: bool,
    cut_cap: Option<CutCapOccluder>,
    cut_boundary_candidates: Vec<CandidateEdge>,
    loops_2d: Vec<Vec<[f64; 2]>>,
}

#[derive(Clone, Copy)]
enum PlaneSide {
    Below,
    On,
    Above,
}

#[allow(clippy::too_many_arguments)]
fn clip_body_for_section(
    body: &Body,
    body_index: usize,
    body_id: &str,
    sec_origin: Point3,
    sec_normal: Vector3,
    cut_u: Vector3,
    cut_v: Vector3,
    basis: &CameraBasis,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    plane_eps: f64,
    area_eps: f64,
) -> BodySectionResult {
    let mut has_geometry = false;
    let mut cut_boundary_candidates = Vec::new();
    let mut loops_2d = Vec::new();

    let Ok(face_meshes) = tessellate_faces(body, tol) else {
        return BodySectionResult {
            has_geometry: false,
            cut_cap: None,
            cut_boundary_candidates,
            loops_2d,
        };
    };

    let existing_face_ids: Vec<EntityId> = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .map(|f| f.id)
        .collect();
    let cut_face_id = (1_u64..)
        .map(EntityId::new)
        .find(|id| !existing_face_ids.contains(id))
        .unwrap_or_else(|| EntityId::new(u64::MAX));

    let signed_dist = |p: Point3| (p - sec_origin).dot(sec_normal);
    let snap_on = |p: Point3| {
        let d = signed_dist(p);
        p + sec_normal * (-d)
    };
    let classify_side = |d: f64| {
        if d < -plane_eps {
            PlaneSide::Below
        } else if d > plane_eps {
            PlaneSide::Above
        } else {
            PlaneSide::On
        }
    };
    let to_cut_2d = |p: Point3| -> [f64; 2] {
        let delta = p - sec_origin;
        [delta.dot(cut_u), delta.dot(cut_v)]
    };
    let from_cut_2d = |uv: [f64; 2]| -> Point3 { sec_origin + cut_u * uv[0] + cut_v * uv[1] };

    let mut cut_half_edges: Vec<([f64; 2], [f64; 2])> = Vec::new();

    for (_face_id, triangles) in face_meshes {
        for tri in triangles {
            let clipped = clip_triangle_to_halfspace(
                tri,
                &signed_dist,
                &snap_on,
                &classify_side,
                sec_normal,
                area_eps,
            );
            for sub_tri in clipped {
                has_geometry = true;
                for (u, v) in [
                    (sub_tri.a, sub_tri.b),
                    (sub_tri.b, sub_tri.c),
                    (sub_tri.c, sub_tri.a),
                ] {
                    if signed_dist(u).abs() <= plane_eps && signed_dist(v).abs() <= plane_eps {
                        let u2 = to_cut_2d(u);
                        let v2 = to_cut_2d(v);
                        if dist_2d(u2, v2) > tol_2d {
                            // Reverse wall half-edge (u -> v) to (v -> u) for the outward (+n) cap.
                            cut_half_edges.push((v2, u2));
                        }
                    }
                }
            }
        }
    }

    let snap_tol = tol_2d.max(1e-7);
    let boundary_edges = cancel_opposite_half_edges(cut_half_edges, snap_tol);
    let raw_loops = chain_cut_loops(boundary_edges, snap_tol);

    let mut outer_loops: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut hole_loops: Vec<Vec<[f64; 2]>> = Vec::new();

    for raw in raw_loops {
        let simplified = simplify_closed_polygon(raw, tol_2d * 0.25);
        if simplified.len() < 3 {
            continue;
        }
        let area = polygon_signed_area(&simplified);
        if area.abs() <= area_eps {
            continue;
        }

        let proj_loop: Vec<[f64; 2]> = simplified
            .iter()
            .map(|&uv| basis.project(from_cut_2d(uv)).0)
            .collect();
        loops_2d.push(proj_loop);

        let cut_faces_parallel = sec_normal.dot(basis.forward).abs() >= 1.0 - ang_tol.max(1e-6);
        if cut_faces_parallel && let Some((c_uv, r)) = fit_circle_loop(&simplified, tol_2d) {
            let c_3d = from_cut_2d(c_uv);
            let (c2, depth) = basis.project(c_3d);
            cut_boundary_candidates.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![cut_face_id],
                base_kind: ProjectedEdgeKind::Visible,
                curve: CandidateCurve::CoplanarCircle {
                    center: c2,
                    radius: r,
                    depth,
                    start_angle: 0.0,
                    sweep: TAU,
                    is_full: true,
                },
            });
        } else {
            let mut pts_3d: Vec<Point3> = simplified.iter().map(|&uv| from_cut_2d(uv)).collect();
            if let Some(&first) = pts_3d.first() {
                pts_3d.push(first);
            }
            cut_boundary_candidates.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![cut_face_id],
                base_kind: ProjectedEdgeKind::Visible,
                curve: CandidateCurve::Polyline(pts_3d),
            });
        }

        if area > 0.0 {
            outer_loops.push(simplified);
        } else {
            hole_loops.push(simplified);
        }
    }

    let cut_cap = if sec_normal.dot(basis.forward) < -1e-12 && !loops_2d.is_empty() {
        let mut min_2d = [f64::INFINITY; 2];
        let mut max_2d = [f64::NEG_INFINITY; 2];
        let mut min_depth = f64::INFINITY;
        for lp in &loops_2d {
            for &p in lp {
                min_2d[0] = min_2d[0].min(p[0]);
                min_2d[1] = min_2d[1].min(p[1]);
                max_2d[0] = max_2d[0].max(p[0]);
                max_2d[1] = max_2d[1].max(p[1]);
            }
        }
        for lp in outer_loops.iter().chain(hole_loops.iter()) {
            for &uv in lp {
                let (_, z) = basis.project(from_cut_2d(uv));
                min_depth = min_depth.min(z);
            }
        }
        Some(CutCapOccluder {
            body_index,
            face_id: cut_face_id,
            loops_2d: loops_2d.clone(),
            min_2d,
            max_2d,
            min_depth,
        })
    } else {
        None
    };

    BodySectionResult {
        has_geometry: has_geometry || cut_cap.is_some(),
        cut_cap,
        cut_boundary_candidates,
        loops_2d,
    }
}

fn clip_triangle_to_halfspace(
    tri: Triangle,
    signed_dist: &impl Fn(Point3) -> f64,
    snap_on: &impl Fn(Point3) -> Point3,
    classify_side: &impl Fn(f64) -> PlaneSide,
    sec_normal: Vector3,
    area_eps: f64,
) -> Vec<Triangle> {
    let verts = [tri.a, tri.b, tri.c];
    let dists = [
        signed_dist(verts[0]),
        signed_dist(verts[1]),
        signed_dist(verts[2]),
    ];
    let sides = [
        classify_side(dists[0]),
        classify_side(dists[1]),
        classify_side(dists[2]),
    ];

    let below_count = sides
        .iter()
        .filter(|s| matches!(s, PlaneSide::Below))
        .count();
    let above_count = sides
        .iter()
        .filter(|s| matches!(s, PlaneSide::Above))
        .count();

    if below_count == 0 && above_count == 0 {
        let normal = (tri.b - tri.a).cross(tri.c - tri.a);
        if normal.dot(sec_normal) > 0.0 && normal.length() > area_eps {
            return vec![Triangle {
                a: snap_on(tri.a),
                b: snap_on(tri.b),
                c: snap_on(tri.c),
            }];
        }
        return Vec::new();
    }

    if above_count == 0 {
        let map_v = |i: usize| {
            if matches!(sides[i], PlaneSide::On) {
                snap_on(verts[i])
            } else {
                verts[i]
            }
        };
        return vec![Triangle {
            a: map_v(0),
            b: map_v(1),
            c: map_v(2),
        }];
    }

    if below_count == 0 {
        return Vec::new();
    }

    if below_count == 1 && above_count == 1 {
        let b_idx = sides
            .iter()
            .position(|s| matches!(s, PlaneSide::Below))
            .expect("one below");
        let i1 = (b_idx + 1) % 3;
        let i2 = (b_idx + 2) % 3;
        if matches!(sides[i1], PlaneSide::On) {
            let x = plane_crossing(verts[b_idx], dists[b_idx], verts[i2], dists[i2]);
            return vec![Triangle {
                a: verts[b_idx],
                b: snap_on(verts[i1]),
                c: x,
            }];
        } else {
            let x = plane_crossing(verts[b_idx], dists[b_idx], verts[i1], dists[i1]);
            return vec![Triangle {
                a: verts[b_idx],
                b: x,
                c: snap_on(verts[i2]),
            }];
        }
    }

    if below_count == 1 && above_count == 2 {
        let b_idx = sides
            .iter()
            .position(|s| matches!(s, PlaneSide::Below))
            .expect("one below");
        let i1 = (b_idx + 1) % 3;
        let i2 = (b_idx + 2) % 3;
        let x1 = plane_crossing(verts[b_idx], dists[b_idx], verts[i1], dists[i1]);
        let x2 = plane_crossing(verts[b_idx], dists[b_idx], verts[i2], dists[i2]);
        return vec![Triangle {
            a: verts[b_idx],
            b: x1,
            c: x2,
        }];
    }

    // Two Below, one Above.
    let a_idx = sides
        .iter()
        .position(|s| matches!(s, PlaneSide::Above))
        .expect("one above");
    let i1 = (a_idx + 1) % 3;
    let i2 = (a_idx + 2) % 3;
    let x1 = plane_crossing(verts[a_idx], dists[a_idx], verts[i1], dists[i1]);
    let x2 = plane_crossing(verts[a_idx], dists[a_idx], verts[i2], dists[i2]);
    vec![
        Triangle {
            a: verts[i1],
            b: verts[i2],
            c: x2,
        },
        Triangle {
            a: verts[i1],
            b: x2,
            c: x1,
        },
    ]
}

fn cancel_opposite_half_edges(
    mut edges: Vec<([f64; 2], [f64; 2])>,
    snap_tol: f64,
) -> Vec<([f64; 2], [f64; 2])> {
    let min_x = |e: &([f64; 2], [f64; 2])| e.0[0].min(e.1[0]);
    edges.sort_by(|a, b| {
        min_x(a)
            .total_cmp(&min_x(b))
            .then_with(|| compare_point2(a.0, b.0))
            .then_with(|| compare_point2(a.1, b.1))
    });

    let mut cancelled = vec![false; edges.len()];
    for i in 0..edges.len() {
        if cancelled[i] {
            continue;
        }
        let (p0, p1) = edges[i];
        let limit_x = min_x(&edges[i]) + snap_tol;
        for j in (i + 1)..edges.len() {
            if min_x(&edges[j]) > limit_x {
                break;
            }
            if cancelled[j] {
                continue;
            }
            let (q0, q1) = edges[j];
            if dist_2d(p0, q1) <= snap_tol && dist_2d(p1, q0) <= snap_tol {
                cancelled[i] = true;
                cancelled[j] = true;
                break;
            }
        }
    }

    edges
        .into_iter()
        .enumerate()
        .filter_map(|(idx, edge)| if cancelled[idx] { None } else { Some(edge) })
        .collect()
}

fn chain_cut_loops(mut edges: Vec<([f64; 2], [f64; 2])>, snap_tol: f64) -> Vec<Vec<[f64; 2]>> {
    edges.sort_by(|a, b| compare_point2(a.0, b.0).then_with(|| compare_point2(a.1, b.1)));
    let mut visited = vec![false; edges.len()];
    let mut loops = Vec::new();

    for start_idx in 0..edges.len() {
        if visited[start_idx] {
            continue;
        }
        visited[start_idx] = true;
        let origin = edges[start_idx].0;
        let mut curr = edges[start_idx].1;
        let mut pts = vec![origin, curr];

        loop {
            if pts.len() >= 4 && dist_2d(curr, origin) <= snap_tol {
                pts.pop();
                loops.push(pts);
                break;
            }
            let mut best: Option<(usize, f64)> = None;
            for (j, &(s, _)) in edges.iter().enumerate() {
                if visited[j] {
                    continue;
                }
                let d = dist_2d(curr, s);
                if d <= snap_tol && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((j, d));
                }
            }
            let Some((next_idx, _)) = best else {
                break;
            };
            visited[next_idx] = true;
            curr = edges[next_idx].1;
            pts.push(curr);
        }
    }
    loops
}

fn simplify_closed_polygon(mut pts: Vec<[f64; 2]>, eps: f64) -> Vec<[f64; 2]> {
    if pts.len() < 3 {
        return pts;
    }
    let mut changed = true;
    while changed && pts.len() >= 3 {
        changed = false;
        let n = pts.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let prev = pts[(i + n - 1) % n];
            let curr = pts[i];
            let next = pts[(i + 1) % n];
            let seg = sub_2d(next, prev);
            let len = norm_2d(seg);
            if len <= eps {
                changed = true;
                continue;
            }
            let offset = sub_2d(curr, prev);
            let perp = cross_2d(offset, seg).abs() / len;
            let along = dot_2d(offset, seg) / (len * len);
            if perp <= eps && (-1e-6..=1.0 + 1e-6).contains(&along) {
                changed = true;
                continue;
            }
            out.push(curr);
        }
        pts = out;
    }
    pts
}

fn polygon_signed_area(pts: &[[f64; 2]]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += cross_2d(a, b);
    }
    0.5 * sum
}

fn fit_circle_loop(pts: &[[f64; 2]], tol_2d: f64) -> Option<([f64; 2], f64)> {
    let n = pts.len();
    if n < 12 {
        return None;
    }
    let p0 = pts[0];
    let p1 = pts[n / 3];
    let p2 = pts[(2 * n) / 3];
    let d = 2.0 * (p0[0] * (p1[1] - p2[1]) + p1[0] * (p2[1] - p0[1]) + p2[0] * (p0[1] - p1[1]));
    if d.abs() <= 1e-12 {
        return None;
    }
    let n0 = dot_2d(p0, p0);
    let n1 = dot_2d(p1, p1);
    let n2 = dot_2d(p2, p2);
    let cx = (n0 * (p1[1] - p2[1]) + n1 * (p2[1] - p0[1]) + n2 * (p0[1] - p1[1])) / d;
    let cy = (n0 * (p2[0] - p1[0]) + n1 * (p0[0] - p2[0]) + n2 * (p1[0] - p0[0])) / d;
    let center = [cx, cy];
    let radius = dist_2d(p0, center);
    if radius <= tol_2d {
        return None;
    }
    let radial_tol = (radius * 1e-4).max(tol_2d * 2.0);
    let mut total_sweep = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        if (dist_2d(a, center) - radius).abs() > radial_tol {
            return None;
        }
        let ang_a = (a[1] - cy).atan2(a[0] - cx);
        let ang_b = (b[1] - cy).atan2(b[0] - cx);
        let mut step = (ang_b - ang_a).rem_euclid(TAU);
        if step > PI {
            step -= TAU;
        }
        total_sweep += step;
    }
    if (total_sweep.abs() - TAU).abs() > 1e-3 {
        return None;
    }
    Some((center, radius))
}

struct BodyCutLoops {
    body_index: usize,
    body_id: String,
    loops: Vec<Vec<[f64; 2]>>,
}

struct ArcGroup {
    center: [f64; 2],
    radius: f64,
    intervals: Vec<(f64, f64)>,
}

#[allow(clippy::too_many_arguments)]
fn generate_section_hatch_segments(
    body_cut_loops: &[BodyCutLoops],
    sec_origin: Point3,
    sec_normal: Vector3,
    face_index: &FaceOccluderIndex<'_>,
    splitter_index: &SplitterIndex,
    basis: &CameraBasis,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    let mut min_pt = [f64::INFINITY; 2];
    let mut max_pt = [f64::NEG_INFINITY; 2];
    let mut min_loop_span = f64::INFINITY;

    for entry in body_cut_loops {
        for lp in &entry.loops {
            let mut lmin = [f64::INFINITY; 2];
            let mut lmax = [f64::NEG_INFINITY; 2];
            for &p in lp {
                min_pt[0] = min_pt[0].min(p[0]);
                min_pt[1] = min_pt[1].min(p[1]);
                max_pt[0] = max_pt[0].max(p[0]);
                max_pt[1] = max_pt[1].max(p[1]);
                lmin[0] = lmin[0].min(p[0]);
                lmin[1] = lmin[1].min(p[1]);
                lmax[0] = lmax[0].max(p[0]);
                lmax[1] = lmax[1].max(p[1]);
            }
            let span = (lmax[0] - lmin[0]).min(lmax[1] - lmin[1]);
            if span > tol_2d {
                min_loop_span = min_loop_span.min(span);
            }
        }
    }
    if !min_pt[0].is_finite() {
        return;
    }
    let overall_diag = (max_pt[0] - min_pt[0]).hypot(max_pt[1] - min_pt[1]);
    if overall_diag <= tol_2d {
        return;
    }
    let min_span = if min_loop_span.is_finite() {
        min_loop_span
    } else {
        overall_diag
    };
    let spacing = (overall_diag / 18.0)
        .min(min_span * 0.45)
        .max(overall_diag / 80.0)
        .max(tol_2d * 16.0);

    let (cut_u, cut_v) = CurveDef::basis(sec_normal);
    let (q_origin, _) = basis.project(sec_origin);
    let c0 = [cut_u.dot(basis.right), cut_u.dot(basis.up)];
    let c1 = [cut_v.dot(basis.right), cut_v.dot(basis.up)];
    let det = c0[0] * c1[1] - c1[0] * c0[1];
    if det.abs() <= 1e-12 {
        return;
    }
    let lift_2d_to_plane = |q: [f64; 2]| -> Point3 {
        let dq = sub_2d(q, q_origin);
        let u_cut = (dq[0] * c1[1] - dq[1] * c1[0]) / det;
        let v_cut = (c0[0] * dq[1] - c0[1] * dq[0]) / det;
        sec_origin + cut_u * u_cut + cut_v * v_cut
    };

    for entry in body_cut_loops {
        let mut t_min = f64::INFINITY;
        let mut t_max = f64::NEG_INFINITY;
        let mut st_loops: Vec<Vec<[f64; 2]>> = Vec::with_capacity(entry.loops.len());
        for lp in &entry.loops {
            let mut st_lp = Vec::with_capacity(lp.len());
            for &[x, y] in lp {
                let s = (x + y) / SQRT_2;
                let t = (y - x) / SQRT_2;
                t_min = t_min.min(t);
                t_max = t_max.max(t);
                st_lp.push([s, t]);
            }
            st_loops.push(st_lp);
        }
        if !t_min.is_finite() || t_max - t_min <= tol_2d {
            continue;
        }

        let k_start = (t_min / spacing).floor() as i64;
        let k_end = (t_max / spacing).ceil() as i64;
        let hatch_candidate = CandidateEdge {
            body_index: entry.body_index,
            source_body: entry.body_id.clone(),
            source_edge: None,
            adjacent_faces: Vec::new(),
            base_kind: ProjectedEdgeKind::Hatch,
            curve: CandidateCurve::Polyline(Vec::new()),
        };

        for k in k_start..=k_end {
            let tk = (k as f64 + 0.5) * spacing;
            if tk <= t_min || tk >= t_max {
                continue;
            }
            let mut s_cross = Vec::new();
            for st_lp in &st_loops {
                let n = st_lp.len();
                for i in 0..n {
                    let [s0, t0] = st_lp[i];
                    let [s1, t1] = st_lp[(i + 1) % n];
                    if (t0 <= tk && t1 > tk) || (t1 <= tk && t0 > tk) {
                        let frac = (tk - t0) / (t1 - t0);
                        s_cross.push(s0 + (s1 - s0) * frac);
                    }
                }
            }
            s_cross.sort_by(f64::total_cmp);
            for &[sa, sb] in s_cross.as_chunks::<2>().0 {
                if sb - sa <= tol_2d {
                    continue;
                }
                let q0 = [(sa - tk) / SQRT_2, (sa + tk) / SQRT_2];
                let q1 = [(sb - tk) / SQRT_2, (sb + tk) / SQRT_2];
                let p0 = lift_2d_to_plane(q0);
                let p1 = lift_2d_to_plane(q1);
                let mut visible_or_hidden = Vec::new();
                classify_line_segment(
                    p0,
                    p1,
                    &hatch_candidate,
                    face_index,
                    splitter_index,
                    basis,
                    tol_2d,
                    depth_eps,
                    &mut visible_or_hidden,
                );
                for seg in visible_or_hidden {
                    if seg.kind == ProjectedEdgeKind::Hatch {
                        out.push(seg);
                    }
                }
            }
        }
    }
}

fn extract_projected_circles(segments: &[ProjectedSegment], tol: f64) -> Vec<([f64; 2], f64)> {
    let mut circles: Vec<([f64; 2], f64)> = Vec::new();
    let mut arc_groups: Vec<ArcGroup> = Vec::new();

    for seg in segments {
        match seg.curve {
            ProjectedCurve2D::Circle { center, radius } if radius > tol => {
                circles.push((center, radius));
            }
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ccw,
            } if radius > tol => {
                let sweep = arc_sweep(start_angle, end_angle, ccw);
                if sweep >= TAU - 1e-4 {
                    circles.push((center, radius));
                    continue;
                }
                let interval = if ccw {
                    (normalize_angle(start_angle), sweep)
                } else {
                    (normalize_angle(end_angle), sweep)
                };
                if let Some(group) = arc_groups
                    .iter_mut()
                    .find(|g| dist_2d(g.center, center) <= tol && (g.radius - radius).abs() <= tol)
                {
                    group.intervals.push(interval);
                } else {
                    arc_groups.push(ArcGroup {
                        center,
                        radius,
                        intervals: vec![interval],
                    });
                }
            }
            _ => {}
        }
    }

    for group in arc_groups {
        if angular_coverage_is_full(&group.intervals) {
            circles.push((group.center, group.radius));
        }
    }

    circles.sort_by(|a, b| {
        a.0[0]
            .total_cmp(&b.0[0])
            .then_with(|| a.0[1].total_cmp(&b.0[1]))
            .then_with(|| a.1.total_cmp(&b.1))
    });

    let mut unique: Vec<([f64; 2], f64)> = Vec::new();
    for (center, radius) in circles {
        if !unique
            .iter()
            .any(|(uc, ur)| dist_2d(*uc, center) <= tol && (*ur - radius).abs() <= tol)
        {
            unique.push((center, radius));
        }
    }
    unique
}

fn angular_coverage_is_full(intervals: &[(f64, f64)]) -> bool {
    let mut linear: Vec<(f64, f64)> = Vec::with_capacity(intervals.len() * 2);
    for &(start, sweep) in intervals {
        let s = normalize_angle(start);
        let e = s + sweep.min(TAU);
        if e <= TAU {
            linear.push((s, e));
        } else {
            linear.push((s, TAU));
            linear.push((0.0, e - TAU));
        }
    }
    if linear.is_empty() {
        return false;
    }
    linear.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut covered = 0.0;
    let mut cur_s = linear[0].0;
    let mut cur_e = linear[0].1;
    for &(s, e) in &linear[1..] {
        if s <= cur_e + 1e-4 {
            cur_e = cur_e.max(e);
        } else {
            covered += cur_e - cur_s;
            cur_s = s;
            cur_e = e;
        }
    }
    covered += cur_e - cur_s;
    covered >= TAU - 1e-3
}

// ---------------------------------------------------------------------------
// Detail views, auxiliary views, associative dimensions, and resolved sheets
// ---------------------------------------------------------------------------

use cadio_model::drawing::{
    AnnotationGeometry, DatumSymbol, DetailCrop, DrawingAnnotation, DrawingError, DrawingSheet,
    DrawingViewSpec, LinetypeSemantic, Placement, StandardView, ToleranceSpec,
};

/// The callout a detail or auxiliary view places on the sheet: its boundary, its leader and
/// its label anchor.
///
/// The boundary stays in the coordinate space of the view that carries the callout, so the
/// sheet placement scales it exactly like the geometry it encircles.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CalloutBoundary {
    pub boundary: Vec<ProjectedCurve2D>,
    /// Where the leader touches the boundary.
    pub attach: [f64; 2],
    /// Where the label is anchored.
    pub label_anchor: [f64; 2],
    pub label: String,
}

/// A detail view: a parent view's geometry cropped to a region, rescaled independently,
/// with the callout the parent sheet draws around the crop.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DetailView {
    pub crop: DetailCrop,
    /// The detail's own drawing scale: `2.0` is 2:1.
    pub scale: f64,
    /// Cropped geometry, translated so the crop centre is the origin and scaled by `scale`.
    pub segments: Vec<ProjectedSegment>,
    pub bounds_min: [f64; 2],
    pub bounds_max: [f64; 2],
    pub label: String,
    /// The callout, stated in the parent view's coordinates.
    pub callout: CalloutBoundary,
}

impl DetailView {
    /// The detail as a [`DrawingProjection`] in its own local coordinates.
    pub fn to_projection(&self, view: ProjectionView) -> DrawingProjection {
        DrawingProjection {
            view,
            bounds_min: self.bounds_min,
            bounds_max: self.bounds_max,
            segments: self.segments.clone(),
        }
    }

    pub fn size(&self) -> [f64; 2] {
        [
            (self.bounds_max[0] - self.bounds_min[0]).max(0.0),
            (self.bounds_max[1] - self.bounds_min[1]).max(0.0),
        ]
    }
}

/// The callout boundary a crop states around its region, in the parent view's coordinates.
fn detail_callout(crop: DetailCrop, label: &str) -> CalloutBoundary {
    let center = crop.center_mm();
    match crop {
        DetailCrop::Circular { radius_mm, .. } => {
            let dir = FRAC_PI_4;
            let attach = [
                center[0] + radius_mm * dir.cos(),
                center[1] + radius_mm * dir.sin(),
            ];
            let reach = radius_mm + radius_mm.max(1.0) * 0.25;
            CalloutBoundary {
                boundary: vec![ProjectedCurve2D::Circle {
                    center,
                    radius: radius_mm,
                }],
                attach,
                label_anchor: [center[0] + reach * dir.cos(), center[1] + reach * dir.sin()],
                label: label.to_owned(),
            }
        }
        DetailCrop::Rectangular { min_mm, max_mm } => {
            let corners = [
                [min_mm[0], min_mm[1]],
                [max_mm[0], min_mm[1]],
                [max_mm[0], max_mm[1]],
                [min_mm[0], max_mm[1]],
            ];
            let boundary = (0..4)
                .map(|i| ProjectedCurve2D::Line {
                    start: corners[i],
                    end: corners[(i + 1) % 4],
                })
                .collect();
            let step = (max_mm[0] - min_mm[0]).max(max_mm[1] - min_mm[1]).max(1.0) * 0.25;
            CalloutBoundary {
                boundary,
                attach: [max_mm[0], max_mm[1]],
                label_anchor: [max_mm[0] + step, max_mm[1] + step],
                label: label.to_owned(),
            }
        }
    }
}

/// Crop a parent view to a detail region and rescale it independently.
///
/// Fully contained curves stay exact `Line`/`Arc`/`Circle`; a curve that crosses the crop is
/// split and every surviving piece is stated as a line segment, so a detail never draws
/// geometry the parent did not have.
pub fn detail_view(
    parent: &DrawingProjection,
    crop: DetailCrop,
    scale: f64,
    label: &str,
    tolerance: Tolerance,
) -> Result<DetailView, KernelError> {
    crop.validate().map_err(|_| KernelError::Degenerate {
        what: "detail crop states no extent",
    })?;
    if !scale.is_finite() || scale <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "detail view scale must be positive and finite",
        });
    }
    let size = parent.bounds_size();
    let scene_scale = size[0].max(size[1]).max(1.0);
    let linear = if tolerance.linear.is_finite() && tolerance.linear > 0.0 {
        tolerance.linear
    } else {
        Tolerance::for_scale(scene_scale).linear
    };
    let tol_2d = linear.max(scene_scale * 1e-9);
    let center = crop.center_mm();

    let mut segments = Vec::new();
    for seg in &parent.segments {
        for curve in clip_curve_to_crop(seg.curve, crop, tol_2d) {
            segments.push(ProjectedSegment {
                curve: scale_curve_about(curve, center, scale),
                kind: seg.kind,
                source_body: seg.source_body.clone(),
                source_edge: seg.source_edge.clone(),
            });
        }
    }
    sort_segments_canonically(&mut segments);
    let (bounds_min, bounds_max) = compute_bounds(&segments);
    Ok(DetailView {
        crop,
        scale,
        segments,
        bounds_min,
        bounds_max,
        label: label.to_owned(),
        callout: detail_callout(crop, label),
    })
}

/// Project a scene along an arbitrary viewing direction, with an optional up-axis hint.
///
/// The direction is the camera's forward axis (from the viewer into the scene), the same
/// sense [`ProjectionView::Custom`] reads it. A zero or non-finite direction, and an up hint
/// parallel to it, are refused rather than silently replaced.
pub fn auxiliary_view(
    scene: &[(&str, &Body)],
    direction: [f64; 3],
    up: Option<[f64; 3]>,
    tolerance: Tolerance,
) -> Result<DrawingProjection, KernelError> {
    if !direction.iter().all(|v| v.is_finite()) {
        return Err(KernelError::Degenerate {
            what: "auxiliary view direction must be finite",
        });
    }
    let forward = Vector3::new(direction[0], direction[1], direction[2]);
    let Some(unit) = forward.normalized() else {
        return Err(KernelError::Degenerate {
            what: "auxiliary view direction must be non-zero",
        });
    };
    let up_hint = match up {
        Some(hint) => {
            if !hint.iter().all(|v| v.is_finite()) {
                return Err(KernelError::Degenerate {
                    what: "auxiliary view up axis must be finite",
                });
            }
            let hint = Vector3::new(hint[0], hint[1], hint[2]);
            let Some(hint) = hint.normalized() else {
                return Err(KernelError::Degenerate {
                    what: "auxiliary view up axis must be non-zero",
                });
            };
            if unit.cross(hint).length() <= 1e-9 {
                return Err(KernelError::Degenerate {
                    what: "auxiliary view up axis is parallel to its direction",
                });
            }
            [hint.x, hint.y, hint.z]
        }
        None if unit.z.abs() < 0.9 => [0.0, 0.0, 1.0],
        None => [0.0, 1.0, 0.0],
    };
    Ok(project_scene(
        scene,
        ProjectionView::Custom {
            direction: [unit.x, unit.y, unit.z],
            up: up_hint,
        },
        tolerance,
    ))
}

/// One resolved measurement of an associative annotation, in view millimetres.
fn measure_edge(edge_curve: &CurveDef, basis: &CameraBasis) -> ([f64; 2], f64, Vec<[f64; 2]>) {
    let steps = match edge_curve {
        CurveDef::Line { .. } => 2,
        _ => 64,
    };
    let samples: Vec<[f64; 2]> = (0..=steps)
        .map(|i| edge_curve.point_at(i as f64 / steps as f64))
        .map(|point| basis.project(point).0)
        .collect();
    let center = match edge_curve {
        CurveDef::Circle { centre, .. } => basis.project(*centre).0,
        _ => {
            let cx = samples.iter().map(|p| p[0]).sum::<f64>() / samples.len() as f64;
            let cy = samples.iter().map(|p| p[1]).sum::<f64>() / samples.len() as f64;
            [cx, cy]
        }
    };
    let radius = if matches!(edge_curve, CurveDef::Line { .. }) {
        dist_2d(samples[0], samples[1]) * 0.5
    } else {
        samples
            .iter()
            .map(|p| dist_2d(*p, center))
            .fold(0.0_f64, f64::max)
    };
    (center, radius, samples)
}

/// Re-evaluate one annotation from the live model entity it is associated with.
///
/// The annotation keeps its shape, leader angle and offset *rule* — an associative linear
/// dimension still measures along the axis it was drawn on, and a diameter dimension still
/// leads out at the same angle — while its anchors and value follow the B-Rep. A target the
/// model no longer states is refused by name rather than dropped.
pub fn remeasure_annotation(
    scene: &[(&str, &Body)],
    view: ProjectionView,
    annotation: &DrawingAnnotation,
) -> Result<AnnotationGeometry, DrawingError> {
    let Some(target) = &annotation.associative else {
        return Ok(annotation.geometry.clone());
    };
    target.validate()?;
    let Some(entity_id) = target.entity_id else {
        return Err(DrawingError::FeatureOnlyAssociation {
            body: target.body.clone(),
        });
    };
    let body = scene
        .iter()
        .find(|(name, _)| *name == target.body)
        .map(|(_, body)| *body)
        .ok_or_else(|| DrawingError::UnknownBody {
            name: target.body.clone(),
        })?;
    let curve = body
        .edge(entity_id)
        .and_then(|edge| body.curve(edge.curve))
        .ok_or_else(|| DrawingError::DanglingAssociation {
            body: target.body.clone(),
            entity: entity_id,
        })?;
    let basis = CameraBasis::from_view(view);
    if let AnnotationGeometry::Diameter { leader_angle, .. } = annotation.geometry {
        let CurveDef::Circle { centre, radius, .. } = curve else {
            return Err(DrawingError::NotMeasurable {
                what: "a diameter dimension requires a circular model edge",
            });
        };
        let diameter = 2.0 * radius;
        return Ok(AnnotationGeometry::Diameter {
            center_mm: basis.project(*centre).0,
            radius_mm: *radius,
            leader_angle,
            value_mm: diameter,
            label: format!("Ø{diameter:.2}"),
        });
    }
    let (center, radius, samples) = measure_edge(curve, &basis);
    Ok(match annotation.geometry {
        AnnotationGeometry::Radius { leader_angle, .. } => AnnotationGeometry::Radius {
            center_mm: center,
            radius_mm: radius,
            leader_angle,
            value_mm: radius,
            label: format!("R{radius:.2}"),
        },
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            ..
        } => {
            let axis = sub_2d(end_mm, start_mm);
            let len = norm_2d(axis);
            if len <= 1e-12 || samples.is_empty() {
                return Err(DrawingError::NotMeasurable {
                    what: "linear associative dimension without an axis",
                });
            }
            let dir = [axis[0] / len, axis[1] / len];
            let normal = [-dir[1], dir[0]];
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            let mut low_point = samples[0];
            let mut high_point = samples[0];
            for sample in &samples {
                let t = dot_2d(*sample, dir);
                if t < low {
                    low = t;
                    low_point = *sample;
                }
                if t > high {
                    high = t;
                    high_point = *sample;
                }
            }
            let stand_off = dot_2d(sub_2d(offset_mm, start_mm), normal);
            let start = [
                low_point[0] + normal[0] * stand_off,
                low_point[1] + normal[1] * stand_off,
            ];
            let end = [
                high_point[0] + normal[0] * stand_off,
                high_point[1] + normal[1] * stand_off,
            ];
            AnnotationGeometry::Linear {
                start_mm: start,
                end_mm: end,
                offset_mm: [0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])],
                value_mm: high - low,
                label: format!("{:.2}", high - low),
            }
        }
        _ => {
            return Err(DrawingError::NotMeasurable {
                what: "annotation shape is not measurable from an edge",
            });
        }
    })
}

/// Re-evaluate an annotation, keeping its tolerance, its datum references and its association.
pub fn reevaluate_annotation(
    scene: &[(&str, &Body)],
    view: ProjectionView,
    annotation: &DrawingAnnotation,
) -> Result<DrawingAnnotation, DrawingError> {
    let mut updated = annotation.clone();
    updated.geometry = remeasure_annotation(scene, view, annotation)?;
    Ok(updated)
}

/// Format a measured value with its tolerance in UTF-8 (`±`) or 7-bit ASCII (`+/-`).
pub fn format_toleranced_value(value: f64, tolerance: ToleranceSpec, utf8: bool) -> String {
    let base = format!("{value:.2}");
    match tolerance {
        ToleranceSpec::None => base,
        ToleranceSpec::Symmetric { plus_minus } => {
            let sign = if utf8 { "±" } else { "+/-" };
            format!("{base} {sign}{plus_minus:.2}")
        }
        ToleranceSpec::Limits { upper, lower } => format!("{base} [{lower:.2} .. {upper:.2}]"),
    }
}

/// The caption an annotation is drawn with, tolerance included.
pub fn annotation_label(
    geometry: &AnnotationGeometry,
    tolerance: ToleranceSpec,
    utf8: bool,
) -> String {
    match geometry {
        AnnotationGeometry::Linear { value_mm, .. } => {
            format_toleranced_value(*value_mm, tolerance, utf8)
        }
        AnnotationGeometry::Diameter { value_mm, .. } => {
            let prefix = if utf8 { "Ø" } else { "%%c" };
            format!(
                "{prefix}{}",
                format_toleranced_value(*value_mm, tolerance, utf8)
            )
        }
        AnnotationGeometry::Radius { value_mm, .. } => {
            format!("R{}", format_toleranced_value(*value_mm, tolerance, utf8))
        }
        AnnotationGeometry::Angular { value_radians, .. } => {
            let degrees = value_radians.to_degrees();
            if utf8 {
                format!("{degrees:.1}°")
            } else {
                format!("{degrees:.1} deg")
            }
        }
        AnnotationGeometry::Chamfer {
            length_mm,
            angle_radians,
            ..
        } => {
            let degrees = angle_radians.to_degrees();
            if utf8 {
                format!("C{length_mm:.2} {degrees:.0}°")
            } else {
                format!("C{length_mm:.2} {degrees:.0} deg")
            }
        }
        AnnotationGeometry::CenterMark { .. } => String::new(),
        AnnotationGeometry::LeaderNote { text, .. } => text.clone(),
    }
}

/// The linetype a projected segment is drawn with.
pub fn linetype_of(kind: ProjectedEdgeKind) -> LinetypeSemantic {
    match kind {
        ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette => {
            LinetypeSemantic::VisibleThick
        }
        ProjectedEdgeKind::Hidden => LinetypeSemantic::HiddenDashed,
        ProjectedEdgeKind::Centerline => LinetypeSemantic::Centerline,
        ProjectedEdgeKind::Hatch => LinetypeSemantic::Hatch,
    }
}

/// One drawable curve of a resolved sheet, in sheet millimetres.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedCurve {
    pub curve: ProjectedCurve2D,
    pub linetype: LinetypeSemantic,
}

/// A callout placed on a sheet, in sheet millimetres.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedCallout {
    pub boundary: Vec<ProjectedCurve2D>,
    pub attach: [f64; 2],
    pub label_anchor: [f64; 2],
    pub label: String,
}

/// A datum feature symbol placed on a sheet, in sheet millimetres.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ResolvedDatum {
    pub label: char,
    pub anchor_mm: [f64; 2],
    pub tag_mm: [f64; 2],
}

/// An annotation placed on a sheet, in sheet millimetres, with its tolerance and datums.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedAnnotation {
    pub geometry: AnnotationGeometry,
    pub tolerance: ToleranceSpec,
    pub datums: Vec<ResolvedDatum>,
    pub linetype: LinetypeSemantic,
}

/// One view placed on a resolved sheet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedView {
    pub name: String,
    pub label: String,
    /// The view's sheet footprint, lower-left then upper-right, in millimetres.
    pub bounds_mm: ([f64; 2], [f64; 2]),
    pub curves: Vec<ResolvedCurve>,
    pub callouts: Vec<ResolvedCallout>,
    pub annotations: Vec<ResolvedAnnotation>,
}

impl ResolvedView {
    pub fn size_mm(&self) -> [f64; 2] {
        [
            (self.bounds_mm.1[0] - self.bounds_mm.0[0]).max(0.0),
            (self.bounds_mm.1[1] - self.bounds_mm.0[1]).max(0.0),
        ]
    }
}

/// A drawing sheet resolved into drawable geometry in exact sheet millimetres.
///
/// Everything a writer needs is stated here: sheet size, title block, placed curves with their
/// linetype semantics, callouts, and annotations with tolerances and datum flags. The writers
/// add no geometry of their own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedSheet {
    pub size_mm: [f64; 2],
    pub title_block: TitleBlock,
    pub views: Vec<ResolvedView>,
}

/// One view resolved into view-local geometry, before sheet placement.
struct ViewDraft {
    label: String,
    curves: Vec<ProjectedSegment>,
    bounds_min: [f64; 2],
    bounds_max: [f64; 2],
    callouts: Vec<CalloutBoundary>,
    annotations: Vec<AnnotationGeometry>,
    tolerances: Vec<ToleranceSpec>,
    datums: Vec<Vec<DatumSymbol>>,
    direction: ProjectionView,
    placement: Placement,
}

fn standard_projection(view: StandardView) -> ProjectionView {
    match view {
        StandardView::Front => ProjectionView::Front,
        StandardView::Back => ProjectionView::Back,
        StandardView::Top => ProjectionView::Top,
        StandardView::Bottom => ProjectionView::Bottom,
        StandardView::Left => ProjectionView::Left,
        StandardView::Right => ProjectionView::Right,
    }
}

fn view_projection(
    spec: &DrawingViewSpec,
    scene: &[(&str, &Body)],
    tol: Tolerance,
) -> Result<DrawingProjection, KernelError> {
    Ok(match spec {
        DrawingViewSpec::Orthographic { view, .. } => {
            project_scene(scene, standard_projection(*view), tol)
        }
        DrawingViewSpec::Isometric { .. } => project_scene(scene, ProjectionView::Iso, tol),
        DrawingViewSpec::Section {
            plane_origin_mm,
            plane_normal,
            direction,
            up,
            ..
        } => {
            let plane = SectionPlane::new(*plane_origin_mm, *plane_normal)?;
            project_section_view(
                scene,
                plane,
                ProjectionView::Custom {
                    direction: *direction,
                    up: *up,
                },
                tol,
            )
        }
        DrawingViewSpec::Auxiliary { direction, up, .. } => {
            auxiliary_view(scene, *direction, *up, tol)?
        }
        // A detail crops an already projected parent, so it states no projection of its own.
        DrawingViewSpec::Detail { .. } => DrawingProjection {
            view: ProjectionView::Front,
            bounds_min: [0.0, 0.0],
            bounds_max: [0.0, 0.0],
            segments: Vec::new(),
        },
    })
}

fn draft_view(
    name: &str,
    spec: &DrawingViewSpec,
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    tol: Tolerance,
) -> Result<ViewDraft, DrawingError> {
    let direction = match spec {
        DrawingViewSpec::Orthographic { view, .. } => standard_projection(*view),
        DrawingViewSpec::Isometric { .. } => ProjectionView::Iso,
        DrawingViewSpec::Section { direction, up, .. } => ProjectionView::Custom {
            direction: *direction,
            up: *up,
        },
        DrawingViewSpec::Auxiliary { direction, up, .. } => ProjectionView::Custom {
            direction: *direction,
            up: up.unwrap_or([0.0, 0.0, 1.0]),
        },
        DrawingViewSpec::Detail { .. } => ProjectionView::Front,
    };
    let projection = match spec {
        DrawingViewSpec::Detail { .. } => DrawingProjection {
            view: direction,
            bounds_min: [0.0, 0.0],
            bounds_max: [0.0, 0.0],
            segments: Vec::new(),
        },
        _ => view_projection(spec, scene, tol).map_err(|err| DrawingError::Degenerate {
            what: match err {
                KernelError::Degenerate { what } => what,
                _ => "view projection",
            },
        })?,
    };

    let mut annotations = Vec::new();
    let mut tolerances = Vec::new();
    let mut datums = Vec::new();
    for annotation in sheet.annotations_of(name) {
        annotations.push(remeasure_annotation(scene, direction, annotation)?);
        tolerances.push(annotation.tolerance);
        datums.push(annotation.datums.clone());
    }

    Ok(ViewDraft {
        label: spec.label(),
        curves: projection.segments.clone(),
        bounds_min: projection.bounds_min,
        bounds_max: projection.bounds_max,
        callouts: Vec::new(),
        annotations,
        tolerances,
        datums,
        direction,
        placement: spec.placement(),
    })
}

/// Resolve a formal drawing sheet into drawable geometry, honouring the authored placements.
pub fn resolve_drawing_sheet(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    title_block: TitleBlock,
    tol: Tolerance,
) -> Result<ResolvedSheet, DrawingError> {
    resolve_sheet(sheet, scene, title_block, tol, false)
}

/// Resolve a formal drawing sheet, laying its views out in a deterministic non-overlapping grid.
///
/// Rows run left to right in view-name order and wrap at the sheet's right margin; a sheet with
/// no room left for a view is refused rather than drawn over the title block.
pub fn resolve_drawing_sheet_laid_out(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    title_block: TitleBlock,
    tol: Tolerance,
) -> Result<ResolvedSheet, DrawingError> {
    resolve_sheet(sheet, scene, title_block, tol, true)
}

fn resolve_sheet(
    sheet: &DrawingSheet,
    scene: &[(&str, &Body)],
    title_block: TitleBlock,
    tol: Tolerance,
    laid_out: bool,
) -> Result<ResolvedSheet, DrawingError> {
    sheet.validate()?;
    let mut drafts: BTreeMap<String, ViewDraft> = BTreeMap::new();

    for (name, spec) in &sheet.views {
        if spec.detail_parent().is_some() {
            continue;
        }
        drafts.insert(name.clone(), draft_view(name, spec, sheet, scene, tol)?);
    }

    let mut injections: Vec<(String, CalloutBoundary)> = Vec::new();
    for (name, spec) in &sheet.views {
        let DrawingViewSpec::Detail {
            parent,
            crop,
            label,
            ..
        } = spec
        else {
            continue;
        };
        let Some(parent_draft) = drafts.get(parent.as_str()) else {
            return Err(DrawingError::UnknownView {
                view: parent.clone(),
            });
        };
        let parent_projection = DrawingProjection {
            view: parent_draft.direction,
            bounds_min: parent_draft.bounds_min,
            bounds_max: parent_draft.bounds_max,
            segments: parent_draft.curves.clone(),
        };
        let detail = detail_view(&parent_projection, *crop, 1.0, label, tol).map_err(|err| {
            DrawingError::Degenerate {
                what: match err {
                    KernelError::Degenerate { what } => what,
                    _ => "detail view",
                },
            }
        })?;
        let direction = parent_draft.direction;
        let mut annotations = Vec::new();
        let mut tolerances = Vec::new();
        let mut datums = Vec::new();
        for annotation in sheet.annotations_of(name) {
            // A detail's annotations are stated in its parent's coordinates, the same space its crop is.
            annotations.push(remeasure_annotation(scene, direction, annotation)?);
            tolerances.push(annotation.tolerance);
            datums.push(annotation.datums.clone());
        }
        drafts.insert(
            name.clone(),
            ViewDraft {
                label: label.clone(),
                curves: detail.segments,
                bounds_min: detail.bounds_min,
                bounds_max: detail.bounds_max,
                callouts: Vec::new(),
                annotations,
                tolerances,
                datums,
                direction,
                placement: spec.placement(),
            },
        );
        injections.push((parent.clone(), detail.callout));
    }
    for (parent, callout) in injections {
        if let Some(draft) = drafts.get_mut(&parent) {
            draft.callouts.push(callout);
        }
    }

    if laid_out {
        lay_out(&mut drafts, sheet);
    }
    Ok(place_drafts(drafts, sheet, title_block))
}

fn lay_out(drafts: &mut BTreeMap<String, ViewDraft>, sheet: &DrawingSheet) {
    let [sheet_w, _sheet_h] = sheet.size_mm();
    let margin = 12.0_f64;
    let gap = 14.0_f64;
    let mut x = margin;
    let mut y = margin + 8.0;
    let mut row_height = 0.0_f64;
    for draft in drafts.values_mut() {
        let scale = draft.placement.scale;
        let w = (draft.bounds_max[0] - draft.bounds_min[0]).max(0.0) * scale;
        let h = (draft.bounds_max[1] - draft.bounds_min[1]).max(0.0) * scale;
        if x + w > sheet_w - margin && x > margin {
            x = margin;
            y += row_height + gap;
            row_height = 0.0;
        }
        draft.placement.origin_mm = [x, y];
        x += w + gap;
        row_height = row_height.max(h);
    }
}

fn place_drafts(
    drafts: BTreeMap<String, ViewDraft>,
    sheet: &DrawingSheet,
    title_block: TitleBlock,
) -> ResolvedSheet {
    let mut views = Vec::with_capacity(drafts.len());
    for (name, draft) in drafts {
        let placement = draft.placement;
        let map = |p: [f64; 2]| -> [f64; 2] {
            [
                placement.origin_mm[0] + (p[0] - draft.bounds_min[0]) * placement.scale,
                placement.origin_mm[1] + (p[1] - draft.bounds_min[1]) * placement.scale,
            ]
        };
        let mut curves = Vec::with_capacity(draft.curves.len());
        for seg in &draft.curves {
            curves.push(ResolvedCurve {
                curve: map_curve(seg.curve, &map, placement.scale),
                linetype: linetype_of(seg.kind),
            });
        }
        let mut callouts = Vec::with_capacity(draft.callouts.len());
        for callout in &draft.callouts {
            callouts.push(ResolvedCallout {
                boundary: callout
                    .boundary
                    .iter()
                    .map(|curve| map_curve(*curve, &map, placement.scale))
                    .collect(),
                attach: map(callout.attach),
                label_anchor: map(callout.label_anchor),
                label: callout.label.clone(),
            });
        }
        let mut annotations = Vec::with_capacity(draft.annotations.len());
        for (index, geometry) in draft.annotations.iter().enumerate() {
            let tolerance = draft.tolerances[index];
            let placed = geometry.map_points(map, placement.scale);
            let mut placed_datums = Vec::with_capacity(draft.datums[index].len());
            for datum in &draft.datums[index] {
                let anchor = map(datum.anchor_mm);
                placed_datums.push(ResolvedDatum {
                    label: datum.label,
                    anchor_mm: anchor,
                    tag_mm: [anchor[0], anchor[1] + 6.0],
                });
            }
            annotations.push(ResolvedAnnotation {
                geometry: placed,
                tolerance,
                datums: placed_datums,
                linetype: LinetypeSemantic::Dimension,
            });
        }

        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for curve in &curves {
            let (lo, hi) = curve_bounds_2d(curve.curve);
            min[0] = min[0].min(lo[0]);
            min[1] = min[1].min(lo[1]);
            max[0] = max[0].max(hi[0]);
            max[1] = max[1].max(hi[1]);
        }
        for callout in &callouts {
            for curve in &callout.boundary {
                let (lo, hi) = curve_bounds_2d(*curve);
                min[0] = min[0].min(lo[0]);
                min[1] = min[1].min(lo[1]);
                max[0] = max[0].max(hi[0]);
                max[1] = max[1].max(hi[1]);
            }
            min[0] = min[0].min(callout.label_anchor[0]);
            min[1] = min[1].min(callout.label_anchor[1]);
            max[0] = max[0].max(callout.label_anchor[0]);
            max[1] = max[1].max(callout.label_anchor[1]);
        }
        if !min[0].is_finite() {
            min = [placement.origin_mm[0], placement.origin_mm[1]];
            max = min;
        }
        views.push(ResolvedView {
            name,
            label: draft.label,
            bounds_mm: (min, max),
            curves,
            callouts,
            annotations,
        });
    }
    ResolvedSheet {
        size_mm: sheet.size_mm(),
        title_block,
        views,
    }
}

fn curve_bounds_2d(curve: ProjectedCurve2D) -> ([f64; 2], [f64; 2]) {
    match curve {
        ProjectedCurve2D::Line { start, end } => (
            [start[0].min(end[0]), start[1].min(end[1])],
            [start[0].max(end[0]), start[1].max(end[1])],
        ),
        ProjectedCurve2D::Circle { center, radius } => (
            [center[0] - radius, center[1] - radius],
            [center[0] + radius, center[1] + radius],
        ),
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let mut min = [f64::INFINITY; 2];
            let mut max = [f64::NEG_INFINITY; 2];
            let sweep = arc_sweep(start_angle, end_angle, ccw);
            for i in 0..=32 {
                let angle = start_angle + sweep * (i as f64 / 32.0) * if ccw { 1.0 } else { -1.0 };
                let p = [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ];
                min[0] = min[0].min(p[0]);
                min[1] = min[1].min(p[1]);
                max[0] = max[0].max(p[0]);
                max[1] = max[1].max(p[1]);
            }
            (min, max)
        }
    }
}

fn map_curve(
    curve: ProjectedCurve2D,
    map: &impl Fn([f64; 2]) -> [f64; 2],
    scale: f64,
) -> ProjectedCurve2D {
    match curve {
        ProjectedCurve2D::Line { start, end } => ProjectedCurve2D::Line {
            start: map(start),
            end: map(end),
        },
        ProjectedCurve2D::Circle { center, radius } => ProjectedCurve2D::Circle {
            center: map(center),
            radius: radius * scale,
        },
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => ProjectedCurve2D::Arc {
            center: map(center),
            radius: radius * scale,
            start_angle,
            end_angle,
            ccw,
        },
    }
}

fn scale_curve_about(curve: ProjectedCurve2D, center: [f64; 2], factor: f64) -> ProjectedCurve2D {
    let map =
        |p: [f64; 2]| -> [f64; 2] { [(p[0] - center[0]) * factor, (p[1] - center[1]) * factor] };
    map_curve(curve, &map, factor)
}

fn clip_curve_to_crop(
    curve: ProjectedCurve2D,
    crop: DetailCrop,
    tol_2d: f64,
) -> Vec<ProjectedCurve2D> {
    if curve_is_inside(curve, crop) {
        return vec![curve];
    }
    match curve {
        ProjectedCurve2D::Line { start, end } => {
            match clip_line_to_crop(start, end, crop, tol_2d) {
                Some((from, to)) if dist_2d(from, to) > tol_2d => {
                    vec![ProjectedCurve2D::Line {
                        start: from,
                        end: to,
                    }]
                }
                _ => Vec::new(),
            }
        }
        _ => {
            let steps = match curve {
                ProjectedCurve2D::Circle { radius, .. } => {
                    circle_steps(radius.abs(), Tolerance::default())
                }
                ProjectedCurve2D::Arc { radius, .. } => {
                    circle_steps(radius.abs(), Tolerance::default())
                }
                ProjectedCurve2D::Line { .. } => 1,
            }
            .clamp(16, 256);
            let points = sample_curve_2d(curve, steps);
            let mut out = Vec::new();
            for pair in points.windows(2) {
                if let Some((from, to)) = clip_line_to_crop(pair[0], pair[1], crop, tol_2d)
                    && dist_2d(from, to) > tol_2d
                {
                    out.push(ProjectedCurve2D::Line {
                        start: from,
                        end: to,
                    });
                }
            }
            out
        }
    }
}

fn sample_curve_2d(curve: ProjectedCurve2D, steps: usize) -> Vec<[f64; 2]> {
    match curve {
        ProjectedCurve2D::Line { start, end } => vec![start, end],
        ProjectedCurve2D::Circle { center, radius } => (0..=steps)
            .map(|i| {
                let angle = TAU * (i as f64) / (steps as f64);
                [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ]
            })
            .collect(),
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let sweep = arc_sweep(start_angle, end_angle, ccw);
            let direction = if ccw { 1.0 } else { -1.0 };
            (0..=steps)
                .map(|i| {
                    let angle = start_angle + sweep * direction * (i as f64) / (steps as f64);
                    [
                        center[0] + radius * angle.cos(),
                        center[1] + radius * angle.sin(),
                    ]
                })
                .collect()
        }
    }
}

fn curve_is_inside(curve: ProjectedCurve2D, crop: DetailCrop) -> bool {
    match curve {
        ProjectedCurve2D::Line { start, end } => crop.contains(start) && crop.contains(end),
        // A circle's samples sit on its own boundary, so test the bulge against the crop exactly.
        ProjectedCurve2D::Circle { center, radius } => match crop {
            DetailCrop::Circular {
                center_mm,
                radius_mm,
            } => dist_2d(center, center_mm) + radius <= radius_mm,
            DetailCrop::Rectangular { min_mm, max_mm } => {
                center[0] - radius >= min_mm[0]
                    && center[0] + radius <= max_mm[0]
                    && center[1] - radius >= min_mm[1]
                    && center[1] + radius <= max_mm[1]
            }
        },
        ProjectedCurve2D::Arc { .. } => {
            sample_curve_2d(curve, 64).iter().all(|p| crop.contains(*p))
        }
    }
}

fn clip_line_to_crop(
    a: [f64; 2],
    b: [f64; 2],
    crop: DetailCrop,
    tol_2d: f64,
) -> Option<([f64; 2], [f64; 2])> {
    let direction = sub_2d(b, a);
    match crop {
        DetailCrop::Rectangular { min_mm, max_mm } => {
            let mut t0 = 0.0_f64;
            let mut t1 = 1.0_f64;
            for (origin, delta, low, high) in [
                (a[0], direction[0], min_mm[0], max_mm[0]),
                (a[1], direction[1], min_mm[1], max_mm[1]),
            ] {
                if delta.abs() <= tol_2d {
                    if origin < low || origin > high {
                        return None;
                    }
                    continue;
                }
                let inv = 1.0 / delta;
                let mut near = (low - origin) * inv;
                let mut far = (high - origin) * inv;
                if near > far {
                    std::mem::swap(&mut near, &mut far);
                }
                t0 = t0.max(near);
                t1 = t1.min(far);
                if t0 > t1 {
                    return None;
                }
            }
            let lerp = |t: f64| [a[0] + direction[0] * t, a[1] + direction[1] * t];
            Some((lerp(t0), lerp(t1)))
        }
        DetailCrop::Circular {
            center_mm,
            radius_mm,
        } => {
            let f = sub_2d(a, center_mm);
            let qa = dot_2d(direction, direction);
            if qa <= tol_2d * tol_2d {
                return if dist_2d(a, center_mm) <= radius_mm {
                    Some((a, b))
                } else {
                    None
                };
            }
            let qb = 2.0 * dot_2d(f, direction);
            let qc = dot_2d(f, f) - radius_mm * radius_mm;
            let disc = qb * qb - 4.0 * qa * qc;
            if disc < 0.0 {
                return None;
            }
            let root = disc.sqrt();
            let t0 = ((-qb - root) / (2.0 * qa)).max(0.0);
            let t1 = ((-qb + root) / (2.0 * qa)).min(1.0);
            if t0 > t1 {
                return None;
            }
            let lerp = |t: f64| [a[0] + direction[0] * t, a[1] + direction[1] * t];
            Some((lerp(t0), lerp(t1)))
        }
    }
}
