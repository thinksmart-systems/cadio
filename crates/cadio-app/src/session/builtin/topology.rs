//! Paginated read-only B-Rep sub-topology query (`observe.topology`).
//!
//! Exposes stable Face/Edge/Vertex entity IDs (`EntityId::value()`) and compact geometric
//! summaries so headless agents can address `doc.fillet`, `doc.chamfer`, `doc.draft`, and
//! `doc.offset_faces` deterministically without picking pixels.

use cadio_model::{Body, CurveDef, Face, Point3, SurfaceDef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::session::{CommandError, Session};

const DEFAULT_TOPOLOGY_LIMIT: usize = 64;
const MAX_TOPOLOGY_LIMIT: usize = 500;

/// Which sub-topology kinds `observe.topology` returns.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TopologyKind {
    #[default]
    All,
    Faces,
    Edges,
    Vertices,
}

/// Parameters for `observe.topology`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopologyParams {
    /// Target body/feature ID (e.g. `"f1"`).
    pub body_id: Option<String>,
    /// Alias for `body_id`.
    pub id: Option<String>,
    /// Which sub-topology kinds to return (`"all"`, `"faces"`, `"edges"`, `"vertices"`).
    #[serde(default)]
    pub kind: TopologyKind,
    /// 0-based pagination offset.
    #[serde(default)]
    pub offset: usize,
    /// Maximum items returned per page (default 64, max 500).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Compact summary of one B-Rep face.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TopologyFaceInfo {
    pub index: usize,
    pub face_id: u64,
    pub surface: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    pub bbox: [[f64; 3]; 2],
}

/// Compact summary of one B-Rep edge.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TopologyEdgeInfo {
    pub index: usize,
    pub edge_id: u64,
    pub curve: String,
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub length: f64,
    pub bbox: [[f64; 3]; 2],
}

/// Compact summary of one B-Rep vertex.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TopologyVertexInfo {
    pub index: usize,
    pub vertex_id: u64,
    pub point: [f64; 3],
}

/// Paginated result of `observe.topology`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TopologyResult {
    pub body_id: String,
    pub kind: TopologyKind,
    pub total: usize,
    pub offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<TopologyFaceInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<TopologyEdgeInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vertices: Vec<TopologyVertexInfo>,
}

pub(crate) fn observe_topology(
    session: &Session,
    params: &TopologyParams,
) -> Result<TopologyResult, CommandError> {
    let target = params
        .body_id
        .as_deref()
        .or(params.id.as_deref())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            CommandError::InvalidParams(
                "provide `body_id` (or `id`) to observe topology".to_owned(),
            )
        })?;
    let limit = match params.limit {
        Some(0) => {
            return Err(CommandError::InvalidParams(
                "`limit` must be >= 1".to_owned(),
            ));
        }
        Some(n) => n.min(MAX_TOPOLOGY_LIMIT),
        None => DEFAULT_TOPOLOGY_LIMIT,
    };

    let placed = session
        .visible_placements()
        .map_err(CommandError::Refused)?;
    let entry = placed
        .into_iter()
        .find(|pb| pb.feature.id == target)
        .ok_or_else(|| {
            CommandError::Refused(format!("`{target}` is not an active visible body"))
        })?;
    let body = entry.placement.apply_body(entry.body);
    let body_ref = body.as_ref();

    let all_faces: Vec<TopologyFaceInfo> =
        if matches!(params.kind, TopologyKind::All | TopologyKind::Faces) {
            body_ref
                .shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .enumerate()
                .map(|(index, face)| summarize_face(body_ref, index, face))
                .collect()
        } else {
            Vec::new()
        };
    let all_edges: Vec<TopologyEdgeInfo> =
        if matches!(params.kind, TopologyKind::All | TopologyKind::Edges) {
            body_ref
                .edges
                .iter()
                .enumerate()
                .map(|(index, edge)| summarize_edge(body_ref, index, edge))
                .collect()
        } else {
            Vec::new()
        };
    let all_vertices: Vec<TopologyVertexInfo> =
        if matches!(params.kind, TopologyKind::All | TopologyKind::Vertices) {
            body_ref
                .vertices
                .iter()
                .enumerate()
                .map(|(index, vertex)| TopologyVertexInfo {
                    index,
                    vertex_id: vertex.id.value(),
                    point: point_array(vertex.point),
                })
                .collect()
        } else {
            Vec::new()
        };

    let face_count = all_faces.len();
    let edge_count = all_edges.len();
    let total = face_count + edge_count + all_vertices.len();
    let start = params.offset.min(total);
    let end = start.saturating_add(limit).min(total);

    let faces = slice_section(&all_faces, 0, start, end);
    let edges = slice_section(&all_edges, face_count, start, end);
    let vertices = slice_section(&all_vertices, face_count + edge_count, start, end);
    let truncated = end < total;
    let next_offset = truncated.then_some(end);

    Ok(TopologyResult {
        body_id: target.to_owned(),
        kind: params.kind,
        total,
        offset: start,
        next_offset,
        truncated,
        faces,
        edges,
        vertices,
    })
}

fn slice_section<T: Clone>(items: &[T], base: usize, start: usize, end: usize) -> Vec<T> {
    let section_end = base + items.len();
    let lo = start.max(base).min(section_end);
    let hi = end.max(base).min(section_end);
    if lo >= hi {
        Vec::new()
    } else {
        items[(lo - base)..(hi - base)].to_vec()
    }
}

fn summarize_face(body: &Body, index: usize, face: &Face) -> TopologyFaceInfo {
    let surface_def = body.surface(face.surface);
    let (surface, normal, area) = match surface_def {
        Some(SurfaceDef::Plane { normal, .. }) => {
            let sign = face.sense.sign();
            let oriented = *normal * sign;
            let vec_area = face
                .loops
                .iter()
                .fold(cadio_model::Vector3::new(0.0, 0.0, 0.0), |acc, lp| {
                    acc + cadio_kernel::mass::loop_vector_area(body, lp)
                });
            let area = vec_area.dot(*normal).abs();
            (
                "plane",
                Some([oriented.x, oriented.y, oriented.z]),
                Some(area),
            )
        }
        Some(SurfaceDef::Cylinder { axis, .. }) => {
            ("cylinder", Some([axis.x, axis.y, axis.z]), None)
        }
        Some(SurfaceDef::Cone { axis, .. }) => ("cone", Some([axis.x, axis.y, axis.z]), None),
        Some(SurfaceDef::Sphere { radius, .. }) => (
            "sphere",
            None,
            Some(4.0 * std::f64::consts::PI * radius * radius),
        ),
        Some(SurfaceDef::Torus { axis, .. }) => ("torus", Some([axis.x, axis.y, axis.z]), None),
        Some(SurfaceDef::Extrusion { direction, .. }) => (
            "extrusion",
            Some([direction.x, direction.y, direction.z]),
            None,
        ),
        Some(SurfaceDef::Revolution { axis_dir, .. }) => (
            "revolution",
            Some([axis_dir.x, axis_dir.y, axis_dir.z]),
            None,
        ),
        Some(SurfaceDef::Nurbs(nurbs)) => {
            ("nurbs", None, Some(cadio_kernel::mass::patch_area(nurbs)))
        }
        Some(SurfaceDef::Offset { .. }) => ("offset", None, None),
        None => ("unknown", None, None),
    };

    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for lp in &face.loops {
        for coedge in &lp.coedges {
            if let Some(edge) = body.edge(coedge.edge) {
                for vid in edge.vertices {
                    if let Some(v) = body.vertex(vid) {
                        extend_bbox(&mut min, &mut max, v.point);
                    }
                }
            }
        }
    }
    let bbox = finalize_bbox(min, max);

    TopologyFaceInfo {
        index,
        face_id: face.id.value(),
        surface: surface.to_owned(),
        normal,
        area,
        bbox,
    }
}

fn summarize_edge(body: &Body, index: usize, edge: &cadio_model::Edge) -> TopologyEdgeInfo {
    let start_pt = body
        .vertex(edge.vertices[0])
        .map(|v| v.point)
        .unwrap_or(Point3::new(0.0, 0.0, 0.0));
    let end_pt = body
        .vertex(edge.vertices[1])
        .map(|v| v.point)
        .unwrap_or(start_pt);
    let (curve, length) = match body.curve(edge.curve) {
        Some(CurveDef::Line { length, .. }) => ("line", *length),
        Some(CurveDef::Circle { radius, span, .. }) => ("circle", radius * span.abs()),
        Some(CurveDef::Ellipse {
            major, minor, span, ..
        }) => {
            let approx_perimeter = std::f64::consts::PI
                * (3.0 * (major + minor) - ((3.0 * major + minor) * (major + 3.0 * minor)).sqrt());
            (
                "ellipse",
                approx_perimeter * (span.abs() / std::f64::consts::TAU),
            )
        }
        Some(CurveDef::CylinderSeam { .. }) => ("cylinder_seam", start_pt.distance(end_pt)),
        Some(CurveDef::Nurbs(_)) => ("nurbs", start_pt.distance(end_pt)),
        None => ("unknown", start_pt.distance(end_pt)),
    };

    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    extend_bbox(&mut min, &mut max, start_pt);
    extend_bbox(&mut min, &mut max, end_pt);

    TopologyEdgeInfo {
        index,
        edge_id: edge.id.value(),
        curve: curve.to_owned(),
        start: point_array(start_pt),
        end: point_array(end_pt),
        length,
        bbox: finalize_bbox(min, max),
    }
}

fn point_array(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn extend_bbox(min: &mut [f64; 3], max: &mut [f64; 3], p: Point3) {
    let coords = [p.x, p.y, p.z];
    for i in 0..3 {
        if coords[i] < min[i] {
            min[i] = coords[i];
        }
        if coords[i] > max[i] {
            max[i] = coords[i];
        }
    }
}

fn finalize_bbox(min: [f64; 3], max: [f64; 3]) -> [[f64; 3]; 2] {
    if min[0].is_finite() {
        [min, max]
    } else {
        [[0.0; 3], [0.0; 3]]
    }
}
