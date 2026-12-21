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
    #[serde(alias = "id")]
    pub body_id: String,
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
    let target = params.body_id.trim();
    if target.is_empty() {
        return Err(CommandError::InvalidParams(
            "`body_id` must not be empty".to_owned(),
        ));
    }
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

    let include_faces = matches!(params.kind, TopologyKind::All | TopologyKind::Faces);
    let include_edges = matches!(params.kind, TopologyKind::All | TopologyKind::Edges);
    let include_vertices = matches!(params.kind, TopologyKind::All | TopologyKind::Vertices);

    let face_count = if include_faces {
        body_ref.shells.iter().map(|shell| shell.faces.len()).sum()
    } else {
        0
    };
    let edge_count = if include_edges {
        body_ref.edges.len()
    } else {
        0
    };
    let vertex_count = if include_vertices {
        body_ref.vertices.len()
    } else {
        0
    };

    let total = face_count + edge_count + vertex_count;
    let start = params.offset.min(total);
    let end = start.saturating_add(limit).min(total);

    let face_range = section_range(face_count, 0, start, end);
    let faces: Vec<TopologyFaceInfo> = if face_range.is_empty() {
        Vec::new()
    } else {
        body_ref
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .enumerate()
            .skip(face_range.start)
            .take(face_range.len())
            .map(|(index, face)| summarize_face(body_ref, index, face))
            .collect()
    };

    let edge_range = section_range(edge_count, face_count, start, end);
    let edges: Vec<TopologyEdgeInfo> = body_ref.edges[edge_range.clone()]
        .iter()
        .enumerate()
        .map(|(offset, edge)| summarize_edge(body_ref, edge_range.start + offset, edge))
        .collect();

    let vertex_range = section_range(vertex_count, face_count + edge_count, start, end);
    let vertices: Vec<TopologyVertexInfo> = body_ref.vertices[vertex_range.clone()]
        .iter()
        .enumerate()
        .map(|(offset, vertex)| TopologyVertexInfo {
            index: vertex_range.start + offset,
            vertex_id: vertex.id.value(),
            point: point_array(vertex.point),
        })
        .collect();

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

fn section_range(len: usize, base: usize, start: usize, end: usize) -> std::ops::Range<usize> {
    let section_end = base + len;
    let lo = start.max(base).min(section_end);
    let hi = end.max(base).min(section_end);
    if lo >= hi {
        0..0
    } else {
        (lo - base)..(hi - base)
    }
}

fn summarize_face(body: &Body, index: usize, face: &Face) -> TopologyFaceInfo {
    let surface_def = body.surface(face.surface);
    let (surface, normal) = match surface_def {
        Some(SurfaceDef::Plane { normal, .. }) => {
            let oriented = *normal * face.sense.sign();
            ("plane", Some([oriented.x, oriented.y, oriented.z]))
        }
        Some(SurfaceDef::Cylinder { axis, .. }) => ("cylinder", Some([axis.x, axis.y, axis.z])),
        Some(SurfaceDef::Cone { axis, .. }) => ("cone", Some([axis.x, axis.y, axis.z])),
        Some(SurfaceDef::Sphere { .. }) => ("sphere", None),
        Some(SurfaceDef::Torus { axis, .. }) => ("torus", Some([axis.x, axis.y, axis.z])),
        Some(SurfaceDef::Extrusion { direction, .. }) => {
            ("extrusion", Some([direction.x, direction.y, direction.z]))
        }
        Some(SurfaceDef::Revolution { axis_dir, .. }) => {
            ("revolution", Some([axis_dir.x, axis_dir.y, axis_dir.z]))
        }
        Some(SurfaceDef::Nurbs(_)) => ("nurbs", None),
        Some(SurfaceDef::Offset { .. }) => ("offset", None),
        None => ("unknown", None),
    };
    let area = cadio_kernel::mass::face_area(body, face);
    let bbox = cadio_kernel::mass::face_bbox(body, face);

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
    let curve = match body.curve(edge.curve) {
        Some(CurveDef::Line { .. }) => "line",
        Some(CurveDef::Circle { .. }) => "circle",
        Some(CurveDef::Ellipse { .. }) => "ellipse",
        Some(CurveDef::CylinderSeam { .. }) => "cylinder_seam",
        Some(CurveDef::Nurbs(_)) => "nurbs",
        None => "unknown",
    };
    let length = cadio_kernel::mass::edge_length(body, edge);
    let bbox = cadio_kernel::mass::edge_bbox(body, edge);

    TopologyEdgeInfo {
        index,
        edge_id: edge.id.value(),
        curve: curve.to_owned(),
        start: point_array(start_pt),
        end: point_array(end_pt),
        length,
        bbox,
    }
}

fn point_array(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}
