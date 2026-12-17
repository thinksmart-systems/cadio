//! Pure-Rust zero-dependency glTF 2.0 (`.glb` binary & self-contained `.gltf` JSON) exporter
//! and GLB inspector.
//!
//! Coordinates and occurrence translations are converted from the document `Unit` to glTF 2.0's
//! standard **metres** (`mm -> 0.001`, `cm -> 0.01`, `m -> 1.0`, `in -> 0.0254`). Every input
//! mesh is verified closed via `cadio_kernel::is_closed` before emitting any bytes.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use cadio_kernel::{Triangle, is_closed};
use cadio_model::{OccurrencePlacement, Point3, Unit};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION: u32 = 2;
const CHUNK_TYPE_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_TYPE_BIN: u32 = 0x004E_4942; // "BIN\0"
const COMPONENT_TYPE_FLOAT: u32 = 5126;
const TARGET_ARRAY_BUFFER: u32 = 34962;

/// PBR metallic-roughness material parameters for glTF 2.0 export.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfMaterial {
    pub name: String,
    pub base_color_factor: [f32; 4],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
}

impl Default for GltfMaterial {
    fn default() -> Self {
        Self {
            name: "default".to_owned(),
            base_color_factor: [0.8, 0.8, 0.8, 1.0],
            metallic_factor: 0.1,
            roughness_factor: 0.6,
        }
    }
}

/// One closed triangulated mesh referencing a material index.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfMeshObject {
    pub name: String,
    pub triangles: Vec<Triangle>,
    pub material: usize,
}

/// One scene node placing a mesh with an `OccurrencePlacement` TRS transform.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfNode {
    pub name: String,
    pub mesh: usize,
    pub placement: OccurrencePlacement,
}

/// Inspection summary recovered from a binary `.glb` asset by `read_glb_summary`.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfSummary {
    pub generator: String,
    pub mesh_count: usize,
    pub node_count: usize,
    pub material_count: usize,
    pub triangle_count: usize,
    pub byte_length: usize,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

/// Why a glTF 2.0 / GLB asset could not be written or inspected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GltfError {
    /// File system error.
    Io(String),
    /// Invalid scene graph, material parameters, or non-finite numbers.
    InvalidInput(String),
    /// An input mesh is open (edge count != 2) or empty.
    UnclosedMesh(String),
    /// Binary GLB header, chunk framing, or JSON structure was malformed.
    Malformed(String),
}

impl fmt::Display for GltfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what)
            | Self::InvalidInput(what)
            | Self::UnclosedMesh(what)
            | Self::Malformed(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for GltfError {}

/// Write a scene as binary glTF 2.0 (`.glb`) to `path`.
pub fn write_glb(
    path: &Path,
    meshes: &[GltfMeshObject],
    nodes: &[GltfNode],
    materials: &[GltfMaterial],
    unit: Unit,
) -> Result<(), GltfError> {
    let bytes = write_glb_bytes(meshes, nodes, materials, unit)?;
    std::fs::write(path, bytes)
        .map_err(|error| GltfError::Io(format!("{}: {error}", path.display())))
}

/// Encode a scene as binary glTF 2.0 (`.glb`) bytes.
pub fn write_glb_bytes(
    meshes: &[GltfMeshObject],
    nodes: &[GltfNode],
    materials: &[GltfMaterial],
    unit: Unit,
) -> Result<Vec<u8>, GltfError> {
    let (bin, json) = build_gltf_payload(meshes, nodes, materials, unit, false)?;

    let mut json_bytes = json.into_bytes();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let mut bin_bytes = bin;
    while !bin_bytes.len().is_multiple_of(4) {
        bin_bytes.push(0x00);
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
    let total_u32 = u32::try_from(total_len)
        .map_err(|_| GltfError::InvalidInput("GLB exceeds 4 GiB limit".to_owned()))?;
    let json_len_u32 = u32::try_from(json_bytes.len())
        .map_err(|_| GltfError::InvalidInput("GLB JSON chunk exceeds 4 GiB".to_owned()))?;
    let bin_len_u32 = u32::try_from(bin_bytes.len())
        .map_err(|_| GltfError::InvalidInput("GLB BIN chunk exceeds 4 GiB".to_owned()))?;

    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&GLB_VERSION.to_le_bytes());
    out.extend_from_slice(&total_u32.to_le_bytes());

    out.extend_from_slice(&json_len_u32.to_le_bytes());
    out.extend_from_slice(&CHUNK_TYPE_JSON.to_le_bytes());
    out.extend_from_slice(&json_bytes);

    out.extend_from_slice(&bin_len_u32.to_le_bytes());
    out.extend_from_slice(&CHUNK_TYPE_BIN.to_le_bytes());
    out.extend_from_slice(&bin_bytes);
    Ok(out)
}

/// Write a self-contained glTF 2.0 JSON file (`.gltf` with embedded base64 buffer) to `path`.
pub fn write_gltf(
    path: &Path,
    meshes: &[GltfMeshObject],
    nodes: &[GltfNode],
    materials: &[GltfMaterial],
    unit: Unit,
) -> Result<(), GltfError> {
    let json = write_gltf_json(meshes, nodes, materials, unit)?;
    std::fs::write(path, json)
        .map_err(|error| GltfError::Io(format!("{}: {error}", path.display())))
}

/// Encode a self-contained glTF 2.0 JSON string with an embedded `data:application/octet-stream;base64,...` buffer.
pub fn write_gltf_json(
    meshes: &[GltfMeshObject],
    nodes: &[GltfNode],
    materials: &[GltfMaterial],
    unit: Unit,
) -> Result<String, GltfError> {
    let (_bin, json) = build_gltf_payload(meshes, nodes, materials, unit, true)?;
    Ok(json)
}

/// Read and validate a `.glb` file from `path`, returning its `GltfSummary`.
pub fn read_glb_summary(path: &Path) -> Result<GltfSummary, GltfError> {
    let bytes = std::fs::read(path)
        .map_err(|error| GltfError::Io(format!("{}: {error}", path.display())))?;
    read_glb_summary_bytes(&bytes)
}

/// Read and validate binary `.glb` bytes, returning a `GltfSummary`.
pub fn read_glb_summary_bytes(bytes: &[u8]) -> Result<GltfSummary, GltfError> {
    if bytes.len() < 20 {
        return Err(GltfError::Malformed(format!(
            "GLB is {} bytes, shorter than the 12-byte header + chunk header",
            bytes.len()
        )));
    }
    let magic = read_u32(bytes, 0)?;
    if magic != GLB_MAGIC {
        return Err(GltfError::Malformed(format!(
            "invalid GLB magic 0x{magic:08x} (expected 0x{GLB_MAGIC:08x})"
        )));
    }
    let version = read_u32(bytes, 4)?;
    if version != GLB_VERSION {
        return Err(GltfError::Malformed(format!(
            "unsupported GLB version {version} (expected {GLB_VERSION})"
        )));
    }
    let declared_len = read_u32(bytes, 8)? as usize;
    if declared_len != bytes.len() {
        return Err(GltfError::Malformed(format!(
            "GLB header declares {declared_len} bytes, actual length is {}",
            bytes.len()
        )));
    }

    let json_len = read_u32(bytes, 12)? as usize;
    let json_type = read_u32(bytes, 16)?;
    if json_type != CHUNK_TYPE_JSON {
        return Err(GltfError::Malformed(
            "first GLB chunk must be JSON".to_owned(),
        ));
    }
    let json_start = 20usize;
    let json_end = json_start
        .checked_add(json_len)
        .ok_or_else(|| GltfError::Malformed("JSON chunk length overflows".to_owned()))?;
    if json_end > bytes.len() || !json_len.is_multiple_of(4) {
        return Err(GltfError::Malformed(
            "JSON chunk length is unaligned or out of bounds".to_owned(),
        ));
    }
    let json_str = std::str::from_utf8(&bytes[json_start..json_end])
        .map_err(|_| GltfError::Malformed("GLB JSON chunk is not valid UTF-8".to_owned()))?;
    let root = parse_json(json_str)?;

    let mut bin_slice: Option<&[u8]> = None;
    if json_end < bytes.len() {
        if json_end + 8 > bytes.len() {
            return Err(GltfError::Malformed(
                "truncated BIN chunk header".to_owned(),
            ));
        }
        let bin_len = read_u32(bytes, json_end)? as usize;
        let bin_type = read_u32(bytes, json_end + 4)?;
        if bin_type != CHUNK_TYPE_BIN {
            return Err(GltfError::Malformed(
                "second GLB chunk must be BIN".to_owned(),
            ));
        }
        let bin_start = json_end + 8;
        let bin_end = bin_start
            .checked_add(bin_len)
            .ok_or_else(|| GltfError::Malformed("BIN chunk length overflows".to_owned()))?;
        if bin_end > bytes.len() || !bin_len.is_multiple_of(4) {
            return Err(GltfError::Malformed(
                "BIN chunk length is unaligned or out of bounds".to_owned(),
            ));
        }
        bin_slice = Some(&bytes[bin_start..bin_end]);
    }

    summarize_gltf_json(&root, bytes.len(), bin_slice)
}

fn metres_per(unit: Unit) -> f64 {
    match unit {
        Unit::Millimetre => 0.001,
        Unit::Centimetre => 0.01,
        Unit::Metre => 1.0,
        Unit::Inch => 0.0254,
    }
}

struct BuiltMeshMeta {
    pos_accessor: usize,
    norm_accessor: usize,
    material: usize,
}

struct AccessorMeta {
    buffer_view: usize,
    count: usize,
    min: Option<[f32; 3]>,
    max: Option<[f32; 3]>,
}

struct BufferViewMeta {
    byte_offset: usize,
    byte_length: usize,
}

fn build_gltf_payload(
    meshes: &[GltfMeshObject],
    nodes: &[GltfNode],
    materials: &[GltfMaterial],
    unit: Unit,
    embed_base64: bool,
) -> Result<(Vec<u8>, String), GltfError> {
    if meshes.is_empty() {
        return Err(GltfError::InvalidInput(
            "glTF scene must contain at least one mesh".to_owned(),
        ));
    }
    if nodes.is_empty() {
        return Err(GltfError::InvalidInput(
            "glTF scene must contain at least one node".to_owned(),
        ));
    }
    if materials.is_empty() {
        return Err(GltfError::InvalidInput(
            "glTF scene must contain at least one material".to_owned(),
        ));
    }

    for mat in materials {
        if mat.base_color_factor.iter().any(|c| !c.is_finite())
            || !mat.metallic_factor.is_finite()
            || !mat.roughness_factor.is_finite()
        {
            return Err(GltfError::InvalidInput(format!(
                "material `{}` contains non-finite scalar",
                mat.name
            )));
        }
    }

    for node in nodes {
        if node.mesh >= meshes.len() {
            return Err(GltfError::InvalidInput(format!(
                "node `{}` references mesh {} out of {} meshes",
                node.name,
                node.mesh,
                meshes.len()
            )));
        }
        if !node.placement.is_finite() {
            return Err(GltfError::InvalidInput(format!(
                "node `{}` has non-finite placement",
                node.name
            )));
        }
    }

    let scale = metres_per(unit);
    let mut bin = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();
    let mut built_meshes = Vec::with_capacity(meshes.len());

    for mesh in meshes {
        if mesh.material >= materials.len() {
            return Err(GltfError::InvalidInput(format!(
                "mesh `{}` references material {} out of {} materials",
                mesh.name,
                mesh.material,
                materials.len()
            )));
        }
        if mesh.triangles.is_empty() {
            return Err(GltfError::UnclosedMesh(format!(
                "mesh `{}` has no triangles",
                mesh.name
            )));
        }
        for tri in &mesh.triangles {
            for p in [tri.a, tri.b, tri.c] {
                if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                    return Err(GltfError::InvalidInput(format!(
                        "mesh `{}` contains non-finite vertex coordinate",
                        mesh.name
                    )));
                }
            }
        }
        if !is_closed(&mesh.triangles) {
            return Err(GltfError::UnclosedMesh(format!(
                "mesh `{}` is not closed; refusing glTF export",
                mesh.name
            )));
        }

        let vert_count = mesh.triangles.len() * 3;
        while !bin.len().is_multiple_of(4) {
            bin.push(0x00);
        }
        let pos_offset = bin.len();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for tri in &mesh.triangles {
            for p in [tri.a, tri.b, tri.c] {
                let coords = [
                    (p.x * scale) as f32,
                    (p.y * scale) as f32,
                    (p.z * scale) as f32,
                ];
                for (i, c) in coords.into_iter().enumerate() {
                    min[i] = min[i].min(c);
                    max[i] = max[i].max(c);
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        let pos_len = bin.len() - pos_offset;
        let pos_view = buffer_views.len();
        buffer_views.push(BufferViewMeta {
            byte_offset: pos_offset,
            byte_length: pos_len,
        });
        let pos_acc = accessors.len();
        accessors.push(AccessorMeta {
            buffer_view: pos_view,
            count: vert_count,
            min: Some(min),
            max: Some(max),
        });

        while !bin.len().is_multiple_of(4) {
            bin.push(0x00);
        }
        let norm_offset = bin.len();
        for tri in &mesh.triangles {
            let n = triangle_normal(*tri);
            for _ in 0..3 {
                for c in n {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        let norm_len = bin.len() - norm_offset;
        let norm_view = buffer_views.len();
        buffer_views.push(BufferViewMeta {
            byte_offset: norm_offset,
            byte_length: norm_len,
        });
        let norm_acc = accessors.len();
        accessors.push(AccessorMeta {
            buffer_view: norm_view,
            count: vert_count,
            min: None,
            max: None,
        });

        built_meshes.push(BuiltMeshMeta {
            pos_accessor: pos_acc,
            norm_accessor: norm_acc,
            material: mesh.material,
        });
    }

    let bin_len = bin.len();
    let json = render_gltf_json(
        meshes,
        nodes,
        materials,
        scale,
        &built_meshes,
        &buffer_views,
        &accessors,
        bin_len,
        if embed_base64 { Some(&bin) } else { None },
    );
    Ok((bin, json))
}

#[allow(clippy::too_many_arguments)]
fn render_gltf_json(
    meshes: &[GltfMeshObject],
    nodes: &[GltfNode],
    materials: &[GltfMaterial],
    scale: f64,
    built_meshes: &[BuiltMeshMeta],
    buffer_views: &[BufferViewMeta],
    accessors: &[AccessorMeta],
    bin_len: usize,
    embedded_bin: Option<&[u8]>,
) -> String {
    let mut out = String::with_capacity(2048);
    out.push('{');
    out.push_str("\"asset\":{\"version\":\"2.0\",\"generator\":\"cadio-exchange\"}");
    out.push_str(",\"scene\":0");

    // scenes
    let node_indices: Vec<String> = (0..nodes.len()).map(|i| i.to_string()).collect();
    out.push_str(&format!(
        ",\"scenes\":[{{\"nodes\":[{}]}}] ",
        node_indices.join(",")
    ));

    // nodes
    out.push_str(",\"nodes\":[");
    for (idx, node) in nodes.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let t = [
            (node.placement.x * scale) as f32,
            (node.placement.y * scale) as f32,
            (node.placement.z * scale) as f32,
        ];
        let q = placement_quaternion(node.placement);
        out.push_str(&format!(
            "{{\"name\":{},\"mesh\":{},\"translation\":[{},{},{}],\"rotation\":[{},{},{},{}],\"scale\":[1.0,1.0,1.0]}}",
            json_string(&node.name),
            node.mesh,
            fmt_f32(t[0]),
            fmt_f32(t[1]),
            fmt_f32(t[2]),
            fmt_f32(q[0]),
            fmt_f32(q[1]),
            fmt_f32(q[2]),
            fmt_f32(q[3]),
        ));
    }
    out.push(']');

    // materials
    out.push_str(",\"materials\":[");
    for (idx, mat) in materials.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let c = mat.base_color_factor;
        out.push_str(&format!(
            "{{\"name\":{},\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{},{},{},{}],\"metallicFactor\":{},\"roughnessFactor\":{}}}}}",
            json_string(&mat.name),
            fmt_f32(c[0]),
            fmt_f32(c[1]),
            fmt_f32(c[2]),
            fmt_f32(c[3]),
            fmt_f32(mat.metallic_factor),
            fmt_f32(mat.roughness_factor),
        ));
    }
    out.push(']');

    // meshes
    out.push_str(",\"meshes\":[");
    for (idx, (mesh, meta)) in meshes.iter().zip(built_meshes).enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"name\":{},\"primitives\":[{{\"attributes\":{{\"POSITION\":{},\"NORMAL\":{}}},\"material\":{}}}]}}",
            json_string(&mesh.name),
            meta.pos_accessor,
            meta.norm_accessor,
            meta.material,
        ));
    }
    out.push(']');

    // accessors
    out.push_str(",\"accessors\":[");
    for (idx, acc) in accessors.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"bufferView\":{},\"componentType\":{COMPONENT_TYPE_FLOAT},\"count\":{},\"type\":\"VEC3\"",
            acc.buffer_view, acc.count
        ));
        if let (Some(min), Some(max)) = (acc.min, acc.max) {
            out.push_str(&format!(
                ",\"min\":[{},{},{}],\"max\":[{},{},{}]",
                fmt_f32(min[0]),
                fmt_f32(min[1]),
                fmt_f32(min[2]),
                fmt_f32(max[0]),
                fmt_f32(max[1]),
                fmt_f32(max[2]),
            ));
        }
        out.push('}');
    }
    out.push(']');

    // bufferViews
    out.push_str(",\"bufferViews\":[");
    for (idx, bv) in buffer_views.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{},\"target\":{TARGET_ARRAY_BUFFER}}}",
            bv.byte_offset, bv.byte_length
        ));
    }
    out.push(']');

    // buffers
    if let Some(bin) = embedded_bin {
        let b64 = encode_base64(bin);
        out.push_str(&format!(
            ",\"buffers\":[{{\"uri\":\"data:application/octet-stream;base64,{b64}\",\"byteLength\":{bin_len}}}]"
        ));
    } else {
        out.push_str(&format!(",\"buffers\":[{{\"byteLength\":{bin_len}}}]"));
    }

    out.push('}');
    out
}

fn triangle_normal(tri: Triangle) -> [f32; 3] {
    let ab = [tri.b.x - tri.a.x, tri.b.y - tri.a.y, tri.b.z - tri.a.z];
    let ac = [tri.c.x - tri.a.x, tri.c.y - tri.a.y, tri.c.z - tri.a.z];
    let cx = ab[1] * ac[2] - ab[2] * ac[1];
    let cy = ab[2] * ac[0] - ab[0] * ac[2];
    let cz = ab[0] * ac[1] - ab[1] * ac[0];
    let len = (cx * cx + cy * cy + cz * cz).sqrt();
    if len <= 1e-18 {
        [0.0, 0.0, 1.0]
    } else {
        [(cx / len) as f32, (cy / len) as f32, (cz / len) as f32]
    }
}

/// Convert `OccurrencePlacement` (`R = Ry(roll) * Rx(tilt) * Rz(spin)`) to a unit glTF quaternion `[x, y, z, w]`.
fn placement_quaternion(placement: OccurrencePlacement) -> [f32; 4] {
    let hz = (placement.spin.to_radians()) * 0.5;
    let hx = (placement.tilt.to_radians()) * 0.5;
    let hy = (placement.roll.to_radians()) * 0.5;

    let qz = [0.0, 0.0, hz.sin(), hz.cos()];
    let qx = [hx.sin(), 0.0, 0.0, hx.cos()];
    let qy = [0.0, hy.sin(), 0.0, hy.cos()];

    let qxz = quat_mul(qx, qz);
    let q = quat_mul(qy, qxz);
    let norm = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if norm <= 1e-18 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        [
            (q[0] / norm) as f32,
            (q[1] / norm) as f32,
            (q[2] / norm) as f32,
            (q[3] / norm) as f32,
        ]
    }
}

fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn fmt_f32(v: f32) -> String {
    let clean = if v == 0.0 { 0.0 } else { v };
    let text = format!("{clean}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

fn json_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, GltfError> {
    let slice = bytes
        .get(at..at + 4)
        .ok_or_else(|| GltfError::Malformed(format!("unexpected EOF at offset {at}")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

// ---------------------------------------------------------------------------
// Minimal zero-dependency JSON parser for GLB summary inspection
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[derive(Debug)]
enum JsonVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(BTreeMap<String, JsonVal>),
}

impl JsonVal {
    fn as_obj(&self) -> Option<&BTreeMap<String, JsonVal>> {
        match self {
            Self::Obj(m) => Some(m),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn as_usize(&self) -> Option<usize> {
        match self {
            Self::Num(n) if *n >= 0.0 && n.fract() == 0.0 => Some(*n as usize),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_val(&mut self) -> Result<JsonVal, GltfError> {
        self.skip_ws();
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err(GltfError::Malformed("unexpected end of JSON".to_owned()));
        };
        match b {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => self.parse_str().map(JsonVal::Str),
            b't' => self.expect_lit(b"true", JsonVal::Bool(true)),
            b'f' => self.expect_lit(b"false", JsonVal::Bool(false)),
            b'n' => self.expect_lit(b"null", JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_num(),
            other => Err(GltfError::Malformed(format!(
                "unexpected JSON byte `{}`",
                other as char
            ))),
        }
    }

    fn expect_lit(&mut self, lit: &[u8], val: JsonVal) -> Result<JsonVal, GltfError> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(GltfError::Malformed("invalid JSON literal".to_owned()))
        }
    }

    fn parse_str(&mut self) -> Result<String, GltfError> {
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| GltfError::Malformed("unterminated JSON escape".to_owned()))?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'u' => {
                        let hex = std::str::from_utf8(
                            self.bytes.get(self.pos..self.pos + 4).ok_or_else(|| {
                                GltfError::Malformed("short \\u escape".to_owned())
                            })?,
                        )
                        .map_err(|_| GltfError::Malformed("invalid \\u escape".to_owned()))?;
                        self.pos += 4;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| GltfError::Malformed("invalid \\u hex".to_owned()))?;
                        let ch = char::from_u32(code).ok_or_else(|| {
                            GltfError::Malformed("invalid Unicode scalar".to_owned())
                        })?;
                        out.push(ch);
                    }
                    _ => {
                        return Err(GltfError::Malformed("unsupported JSON escape".to_owned()));
                    }
                }
            } else {
                let rest = std::str::from_utf8(&self.bytes[self.pos - 1..])
                    .map_err(|_| GltfError::Malformed("invalid UTF-8 in JSON string".to_owned()))?;
                let Some(ch) = rest.chars().next() else {
                    return Err(GltfError::Malformed(
                        "unexpected end of JSON string".to_owned(),
                    ));
                };
                out.push(ch);
                self.pos += ch.len_utf8() - 1;
            }
        }
        Err(GltfError::Malformed("unterminated JSON string".to_owned()))
    }

    fn parse_num(&mut self) -> Result<JsonVal, GltfError> {
        let start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if matches!(b, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| GltfError::Malformed("invalid JSON number".to_owned()))?;
        let n: f64 = s
            .parse()
            .map_err(|_| GltfError::Malformed(format!("invalid JSON number `{s}`")))?;
        Ok(JsonVal::Num(n))
    }

    fn parse_arr(&mut self) -> Result<JsonVal, GltfError> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(JsonVal::Arr(items));
        }
        loop {
            items.push(self.parse_val()?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Arr(items));
                }
                _ => {
                    return Err(GltfError::Malformed(
                        "expected `,` or `]` in JSON array".to_owned(),
                    ));
                }
            }
        }
    }

    fn parse_obj(&mut self) -> Result<JsonVal, GltfError> {
        self.pos += 1;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(JsonVal::Obj(map));
        }
        loop {
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b'"') {
                return Err(GltfError::Malformed(
                    "expected string key in JSON object".to_owned(),
                ));
            }
            let key = self.parse_str()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err(GltfError::Malformed(
                    "expected `:` after JSON key".to_owned(),
                ));
            }
            self.pos += 1;
            let val = self.parse_val()?;
            map.insert(key, val);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Obj(map));
                }
                _ => {
                    return Err(GltfError::Malformed(
                        "expected `,` or `}` in JSON object".to_owned(),
                    ));
                }
            }
        }
    }
}

fn parse_json(text: &str) -> Result<JsonVal, GltfError> {
    let mut parser = JsonParser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    let val = parser.parse_val()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(GltfError::Malformed(
            "trailing non-whitespace bytes after GLB JSON".to_owned(),
        ));
    }
    Ok(val)
}

fn summarize_gltf_json(
    root: &JsonVal,
    byte_length: usize,
    bin_slice: Option<&[u8]>,
) -> Result<GltfSummary, GltfError> {
    let obj = root
        .as_obj()
        .ok_or_else(|| GltfError::Malformed("glTF root must be a JSON object".to_owned()))?;
    let asset = obj
        .get("asset")
        .and_then(JsonVal::as_obj)
        .ok_or_else(|| GltfError::Malformed("glTF missing `asset` object".to_owned()))?;
    let version = asset
        .get("version")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| GltfError::Malformed("glTF `asset` missing `version`".to_owned()))?;
    if version != "2.0" {
        return Err(GltfError::Malformed(format!(
            "unsupported glTF asset version `{version}`"
        )));
    }
    let generator = asset
        .get("generator")
        .and_then(JsonVal::as_str)
        .unwrap_or("")
        .to_owned();

    let meshes = obj.get("meshes").and_then(JsonVal::as_arr).unwrap_or(&[]);
    let nodes = obj.get("nodes").and_then(JsonVal::as_arr).unwrap_or(&[]);
    let materials = obj
        .get("materials")
        .and_then(JsonVal::as_arr)
        .unwrap_or(&[]);
    let accessors = obj
        .get("accessors")
        .and_then(JsonVal::as_arr)
        .unwrap_or(&[]);
    let buffer_views = obj
        .get("bufferViews")
        .and_then(JsonVal::as_arr)
        .unwrap_or(&[]);

    let mut triangle_count = 0usize;
    let mut bounds_min = [f32::INFINITY; 3];
    let mut bounds_max = [f32::NEG_INFINITY; 3];

    for mesh in meshes {
        let Some(mesh_obj) = mesh.as_obj() else {
            continue;
        };
        let Some(prims) = mesh_obj.get("primitives").and_then(JsonVal::as_arr) else {
            continue;
        };
        for prim in prims {
            let Some(prim_obj) = prim.as_obj() else {
                continue;
            };
            let Some(attrs) = prim_obj.get("attributes").and_then(JsonVal::as_obj) else {
                continue;
            };
            if let Some(pos_idx) = attrs.get("POSITION").and_then(JsonVal::as_usize) {
                let acc = accessors
                    .get(pos_idx)
                    .and_then(JsonVal::as_obj)
                    .ok_or_else(|| {
                        GltfError::Malformed(format!(
                            "POSITION accessor {pos_idx} missing or invalid"
                        ))
                    })?;
                let count = acc
                    .get("count")
                    .and_then(JsonVal::as_usize)
                    .ok_or_else(|| {
                        GltfError::Malformed("POSITION accessor missing `count`".to_owned())
                    })?;
                triangle_count += count / 3;
                if let Some(bv_idx) = acc.get("bufferView").and_then(JsonVal::as_usize)
                    && let Some(bv) = buffer_views.get(bv_idx).and_then(JsonVal::as_obj)
                    && let (Some(off), Some(len), Some(bin)) = (
                        bv.get("byteOffset").and_then(JsonVal::as_usize),
                        bv.get("byteLength").and_then(JsonVal::as_usize),
                        bin_slice,
                    )
                    && off + len > bin.len()
                {
                    return Err(GltfError::Malformed(
                        "bufferView extends past BIN chunk".to_owned(),
                    ));
                }
                if let (Some(min_arr), Some(max_arr)) = (
                    acc.get("min").and_then(JsonVal::as_arr),
                    acc.get("max").and_then(JsonVal::as_arr),
                ) && min_arr.len() == 3
                    && max_arr.len() == 3
                {
                    for i in 0..3 {
                        if let (Some(lo), Some(hi)) = (min_arr[i].as_f64(), max_arr[i].as_f64()) {
                            bounds_min[i] = bounds_min[i].min(lo as f32);
                            bounds_max[i] = bounds_max[i].max(hi as f32);
                        }
                    }
                }
            }
        }
    }

    // If nodes transform meshes, compute scene-level bounds from node TRS applied to local mesh AABBs.
    if !nodes.is_empty() && bounds_min[0].is_finite() {
        let mut scene_min = [f32::INFINITY; 3];
        let mut scene_max = [f32::NEG_INFINITY; 3];
        let mut any_node_mesh = false;
        for node in nodes {
            let Some(nobj) = node.as_obj() else {
                continue;
            };
            let Some(mesh_idx) = nobj.get("mesh").and_then(JsonVal::as_usize) else {
                continue;
            };
            let Some(mesh_obj) = meshes.get(mesh_idx).and_then(JsonVal::as_obj) else {
                continue;
            };
            let t = parse_vec3_json(nobj.get("translation")).unwrap_or([0.0, 0.0, 0.0]);
            let q = parse_quat_json(nobj.get("rotation")).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let s = parse_vec3_json(nobj.get("scale")).unwrap_or([1.0, 1.0, 1.0]);
            let Some(prims) = mesh_obj.get("primitives").and_then(JsonVal::as_arr) else {
                continue;
            };
            for prim in prims {
                let Some(pos_idx) = prim
                    .as_obj()
                    .and_then(|p| p.get("attributes"))
                    .and_then(JsonVal::as_obj)
                    .and_then(|a| a.get("POSITION"))
                    .and_then(JsonVal::as_usize)
                else {
                    continue;
                };
                let Some(acc) = accessors.get(pos_idx).and_then(JsonVal::as_obj) else {
                    continue;
                };
                let (Some(lo), Some(hi)) = (
                    parse_vec3_json(acc.get("min")),
                    parse_vec3_json(acc.get("max")),
                ) else {
                    continue;
                };
                any_node_mesh = true;
                for mask in 0..8 {
                    let corner = Point3::new(
                        if mask & 1 == 0 { lo[0] } else { hi[0] } * s[0],
                        if mask & 2 == 0 { lo[1] } else { hi[1] } * s[1],
                        if mask & 4 == 0 { lo[2] } else { hi[2] } * s[2],
                    );
                    let rotated = rotate_by_quat(corner, q);
                    let world = [
                        (rotated.x + t[0]) as f32,
                        (rotated.y + t[1]) as f32,
                        (rotated.z + t[2]) as f32,
                    ];
                    for i in 0..3 {
                        scene_min[i] = scene_min[i].min(world[i]);
                        scene_max[i] = scene_max[i].max(world[i]);
                    }
                }
            }
        }
        if any_node_mesh {
            bounds_min = scene_min;
            bounds_max = scene_max;
        }
    }

    if !bounds_min[0].is_finite() {
        bounds_min = [0.0; 3];
        bounds_max = [0.0; 3];
    }

    Ok(GltfSummary {
        generator,
        mesh_count: meshes.len(),
        node_count: nodes.len(),
        material_count: materials.len(),
        triangle_count,
        byte_length,
        bounds_min,
        bounds_max,
    })
}

fn parse_vec3_json(val: Option<&JsonVal>) -> Option<[f64; 3]> {
    let arr = val?.as_arr()?;
    if arr.len() != 3 {
        return None;
    }
    Some([arr[0].as_f64()?, arr[1].as_f64()?, arr[2].as_f64()?])
}

fn parse_quat_json(val: Option<&JsonVal>) -> Option<[f64; 4]> {
    let arr = val?.as_arr()?;
    if arr.len() != 4 {
        return None;
    }
    Some([
        arr[0].as_f64()?,
        arr[1].as_f64()?,
        arr[2].as_f64()?,
        arr[3].as_f64()?,
    ])
}

fn rotate_by_quat(p: Point3, q: [f64; 4]) -> Point3 {
    let [qx, qy, qz, qw] = q;
    let ux = qy * p.z - qz * p.y;
    let uy = qz * p.x - qx * p.z;
    let uz = qx * p.y - qy * p.x;
    let vx = qy * uz - qz * uy;
    let vy = qz * ux - qx * uz;
    let vz = qx * uy - qy * ux;
    Point3::new(
        p.x + 2.0 * (qw * ux + vx),
        p.y + 2.0 * (qw * uy + vy),
        p.z + 2.0 * (qw * uz + vz),
    )
}
