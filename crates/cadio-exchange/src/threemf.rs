//! Pure-Rust zero-dependency 3MF Core 1.2.3 reader and writer.
//!
//! Packages triangulated meshes, sRGB base materials, document units, and rigid
//! `<build><item transform="..."/>` placements inside a standard OPC/ZIP `STORE`
//! container with IEEE 802.3 CRC-32 verification.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use cadio_kernel::{Triangle, tessellate};
use cadio_model::{Body, OccurrencePlacement, Point3, Tolerance, Unit};

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP_VERSION_NEEDED: u16 = 20;
const ZIP_FLAG_UTF8: u16 = 1 << 11;
const ZIP_METHOD_STORE: u16 = 0;
const ZIP_DOS_DATE: u16 = 0x5421;

const CONTENT_TYPES_PATH: &str = "[Content_Types].xml";
const RELS_PATH: &str = "_rels/.rels";
const DEFAULT_MODEL_PATH: &str = "3D/3dmodel.model";
const REL_TYPE_3DMODEL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const MODEL_CONTENT_TYPE: &str = "application/vnd.ms-package.3dmanufacturing-3dmodel+xml";
const RELS_CONTENT_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";

const CRC32_TABLE: [u32; 256] = build_crc32_table();

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

/// Standard IEEE 802.3 CRC-32 checksum.
pub fn ieee_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = CRC32_TABLE[idx] ^ (crc >> 8);
    }
    !crc
}

/// Length units defined by the 3MF Core 1.2.3 specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreeMfUnit {
    Millimeter,
    Centimeter,
    Meter,
    Inch,
}

impl ThreeMfUnit {
    /// Convert from `cadio_model::Unit`.
    pub fn from_model_unit(unit: Unit) -> Self {
        match unit {
            Unit::Millimetre => Self::Millimeter,
            Unit::Centimetre => Self::Centimeter,
            Unit::Metre => Self::Meter,
            Unit::Inch => Self::Inch,
        }
    }

    /// Convert to `cadio_model::Unit`.
    pub fn to_model_unit(self) -> Unit {
        match self {
            Self::Millimeter => Unit::Millimetre,
            Self::Centimeter => Unit::Centimetre,
            Self::Meter => Unit::Metre,
            Self::Inch => Unit::Inch,
        }
    }

    /// The exact attribute value written in `<model unit="...">`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Millimeter => "millimeter",
            Self::Centimeter => "centimeter",
            Self::Meter => "meter",
            Self::Inch => "inch",
        }
    }

    /// Parse a 3MF `unit` attribute string.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "millimeter" => Some(Self::Millimeter),
            "centimeter" => Some(Self::Centimeter),
            "meter" => Some(Self::Meter),
            "inch" => Some(Self::Inch),
            _ => None,
        }
    }
}

impl From<Unit> for ThreeMfUnit {
    fn from(unit: Unit) -> Self {
        Self::from_model_unit(unit)
    }
}

impl From<ThreeMfUnit> for Unit {
    fn from(unit: ThreeMfUnit) -> Self {
        unit.to_model_unit()
    }
}

/// One object to write into a 3MF archive.
#[derive(Clone, Debug)]
pub struct ThreeMfObject<'a> {
    pub id: String,
    pub body: &'a Body,
    pub color_srgb: Option<[u8; 3]>,
    pub mesh: Option<Vec<Triangle>>,
}

/// One placed instance in the `<build>` element of a 3MF archive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreeMfItem {
    pub object_index: usize,
    pub placement: OccurrencePlacement,
}

/// A parsed 3MF mesh object recovered by `read_3mf` / `read_3mf_bytes`.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreeMfMeshObject {
    pub id: u32,
    pub name: String,
    pub color_srgb: Option<[u8; 3]>,
    pub triangles: Vec<Triangle>,
}

/// A parsed `<build><item .../></build>` entry recovered by `read_3mf` / `read_3mf_bytes`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreeMfBuildItem {
    pub object_id: u32,
    pub object_index: usize,
    pub placement: OccurrencePlacement,
    pub transform: [f64; 12],
}

/// Complete 3MF model recovered from an OPC/ZIP archive.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreeMfModel {
    pub unit: ThreeMfUnit,
    pub objects: Vec<ThreeMfMeshObject>,
    pub items: Vec<ThreeMfBuildItem>,
}

impl ThreeMfModel {
    /// The document unit corresponding to `self.unit`.
    pub fn model_unit(&self) -> Unit {
        self.unit.to_model_unit()
    }

    /// All triangles of all objects in declaration order, in each object's local coordinates.
    pub fn all_triangles(&self) -> Vec<Triangle> {
        let mut out = Vec::new();
        for obj in &self.objects {
            out.extend_from_slice(&obj.triangles);
        }
        out
    }

    /// Triangles of a single build item transformed into world coordinates.
    pub fn item_triangles(&self, item_index: usize) -> Option<Vec<Triangle>> {
        let item = self.items.get(item_index)?;
        let obj = self.objects.get(item.object_index)?;
        Some(
            obj.triangles
                .iter()
                .map(|&tri| transform_triangle(tri, item.transform))
                .collect(),
        )
    }

    /// All build items' triangles transformed into world coordinates.
    pub fn build_triangles(&self) -> Vec<Triangle> {
        let mut out = Vec::new();
        for (idx, _) in self.items.iter().enumerate() {
            if let Some(tris) = self.item_triangles(idx) {
                out.extend(tris);
            }
        }
        out
    }
}

/// Why a 3MF file could not be written or read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreeMfError {
    /// Tessellating a body failed.
    NotMeshed(String),
    /// Caller supplied invalid objects, items, or non-finite coordinates.
    InvalidInput(String),
    /// ZIP container or CRC-32 integrity check failed.
    Zip { entry: Option<String>, what: String },
    /// OPC structure or 3MF XML was malformed or unsupported.
    MalformedXml(String),
    /// File system error.
    Io(String),
}

impl fmt::Display for ThreeMfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMeshed(reason)
            | Self::InvalidInput(reason)
            | Self::MalformedXml(reason)
            | Self::Io(reason) => f.write_str(reason),
            Self::Zip {
                entry: Some(entry),
                what,
            } => write!(f, "ZIP entry `{entry}`: {what}"),
            Self::Zip { entry: None, what } => write!(f, "ZIP archive: {what}"),
        }
    }
}

impl std::error::Error for ThreeMfError {}

/// Write objects and build items as a 3MF Core 1.2.3 archive to `path`.
pub fn write_3mf(
    path: &Path,
    objects: &[ThreeMfObject<'_>],
    items: &[ThreeMfItem],
    unit: impl Into<ThreeMfUnit>,
    tolerance: Tolerance,
) -> Result<(), ThreeMfError> {
    let bytes = write_3mf_bytes(objects, items, unit, tolerance)?;
    std::fs::write(path, bytes)
        .map_err(|error| ThreeMfError::Io(format!("{}: {error}", path.display())))
}

/// Encode objects and build items as in-memory 3MF Core 1.2.3 archive bytes.
pub fn write_3mf_bytes(
    objects: &[ThreeMfObject<'_>],
    items: &[ThreeMfItem],
    unit: impl Into<ThreeMfUnit>,
    tolerance: Tolerance,
) -> Result<Vec<u8>, ThreeMfError> {
    let unit = unit.into();
    for item in items {
        if item.object_index >= objects.len() {
            return Err(ThreeMfError::InvalidInput(format!(
                "build item references object_index {} out of {} objects",
                item.object_index,
                objects.len()
            )));
        }
        if !item.placement.is_finite() {
            return Err(ThreeMfError::InvalidInput(format!(
                "build item for object_index {} has non-finite placement",
                item.object_index
            )));
        }
    }

    let mut meshed_objects = Vec::with_capacity(objects.len());
    for obj in objects {
        let triangles = match &obj.mesh {
            Some(tris) => tris.clone(),
            None => tessellate(obj.body, tolerance)
                .map_err(|error| ThreeMfError::NotMeshed(error.to_string()))?,
        };
        for tri in &triangles {
            for p in [tri.a, tri.b, tri.c] {
                if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                    return Err(ThreeMfError::InvalidInput(format!(
                        "object `{}` contains non-finite vertex coordinate",
                        obj.id
                    )));
                }
            }
        }
        meshed_objects.push(MeshedObject {
            name: obj.id.as_str(),
            color: obj.color_srgb,
            triangles,
        });
    }

    let model_xml = render_model_xml(&meshed_objects, items, unit);
    let content_types_xml = render_content_types_xml();
    let rels_xml = render_rels_xml();

    let entries = [
        (CONTENT_TYPES_PATH, content_types_xml.as_bytes()),
        (RELS_PATH, rels_xml.as_bytes()),
        (DEFAULT_MODEL_PATH, model_xml.as_bytes()),
    ];
    write_zip_store(&entries)
}

/// Read and validate a 3MF Core 1.2.3 archive from `path`.
pub fn read_3mf(path: &Path) -> Result<ThreeMfModel, ThreeMfError> {
    let bytes = std::fs::read(path)
        .map_err(|error| ThreeMfError::Io(format!("{}: {error}", path.display())))?;
    read_3mf_bytes(&bytes)
}

/// Read and validate a 3MF Core 1.2.3 archive from bytes.
pub fn read_3mf_bytes(bytes: &[u8]) -> Result<ThreeMfModel, ThreeMfError> {
    let entries = read_zip_store(bytes)?;
    let content_types_bytes = entries.get(CONTENT_TYPES_PATH).ok_or_else(|| {
        ThreeMfError::MalformedXml(format!("missing OPC part `{CONTENT_TYPES_PATH}`"))
    })?;
    let content_types_str = std::str::from_utf8(content_types_bytes).map_err(|_| {
        ThreeMfError::MalformedXml(format!("`{CONTENT_TYPES_PATH}` is not valid UTF-8"))
    })?;
    validate_content_types_xml(content_types_str)?;

    let rels_bytes = entries
        .get(RELS_PATH)
        .ok_or_else(|| ThreeMfError::MalformedXml(format!("missing OPC part `{RELS_PATH}`")))?;
    let rels_str = std::str::from_utf8(rels_bytes)
        .map_err(|_| ThreeMfError::MalformedXml(format!("`{RELS_PATH}` is not valid UTF-8")))?;
    let model_path = parse_model_target_from_rels(rels_str)?;

    let model_bytes = entries.get(&model_path).ok_or_else(|| {
        ThreeMfError::MalformedXml(format!("missing 3D model part `{model_path}`"))
    })?;
    let model_str = std::str::from_utf8(model_bytes)
        .map_err(|_| ThreeMfError::MalformedXml(format!("`{model_path}` is not valid UTF-8")))?;
    parse_model_xml(model_str)
}

/// Convert Cadio's Z-X-Y (`spin`, `tilt`, `roll`) + `(x, y, z)` `OccurrencePlacement`
/// into a 3MF row-major 3×4 affine matrix `[m00, m01, m02, m10, m11, m12, m20, m21, m22, tx, ty, tz]`.
///
/// In 3MF Core 1.2.3, points are row vectors `[x, y, z, 1]` multiplied on the right:
/// `x' = m00*x + m10*y + m20*z + tx`, etc. Because Cadio's column-vector matrix is
/// `R = Ry(roll) * Rx(tilt) * Rz(spin)`, the 3×3 block stored in 3MF row-major order is `R^T`.
pub fn placement_to_transform(placement: OccurrencePlacement) -> [f64; 12] {
    let r = rotation_matrix(placement.spin, placement.tilt, placement.roll);
    [
        clean_zero(r[0][0]),
        clean_zero(r[1][0]),
        clean_zero(r[2][0]),
        clean_zero(r[0][1]),
        clean_zero(r[1][1]),
        clean_zero(r[2][1]),
        clean_zero(r[0][2]),
        clean_zero(r[1][2]),
        clean_zero(r[2][2]),
        clean_zero(placement.x),
        clean_zero(placement.y),
        clean_zero(placement.z),
    ]
}

/// Convert a 3MF 3×4 affine matrix `[m00, m01, m02, m10, m11, m12, m20, m21, m22, tx, ty, tz]`
/// back into Cadio's `OccurrencePlacement` (`spin`, `tilt`, `roll`, `x`, `y`, `z`).
pub fn transform_to_placement(m: [f64; 12]) -> OccurrencePlacement {
    let r = [[m[0], m[3], m[6]], [m[1], m[4], m[7]], [m[2], m[5], m[8]]];
    let (spin, tilt, roll) = extract_euler(r);
    OccurrencePlacement {
        x: clean_zero(m[9]),
        y: clean_zero(m[10]),
        z: clean_zero(m[11]),
        spin: clean_zero(spin),
        tilt: clean_zero(tilt),
        roll: clean_zero(roll),
    }
}

fn transform_point(p: Point3, m: [f64; 12]) -> Point3 {
    Point3::new(
        p.x * m[0] + p.y * m[3] + p.z * m[6] + m[9],
        p.x * m[1] + p.y * m[4] + p.z * m[7] + m[10],
        p.x * m[2] + p.y * m[5] + p.z * m[8] + m[11],
    )
}

fn transform_triangle(tri: Triangle, m: [f64; 12]) -> Triangle {
    Triangle {
        a: transform_point(tri.a, m),
        b: transform_point(tri.b, m),
        c: transform_point(tri.c, m),
    }
}

/// Cadio canonical Euler rotation matrix: `Ry(roll) * Rx(tilt) * Rz(spin)`.
fn rotation_matrix(spin_deg: f64, tilt_deg: f64, roll_deg: f64) -> [[f64; 3]; 3] {
    let (sa, ca) = spin_deg.to_radians().sin_cos();
    let (sb, cb) = tilt_deg.to_radians().sin_cos();
    let (sg, cg) = roll_deg.to_radians().sin_cos();
    [
        [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
        [cb * sa, cb * ca, -sb],
        [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
    ]
}

/// Extract `(spin, tilt, roll)` in degrees from `R = Ry(roll) * Rx(tilt) * Rz(spin)`.
fn extract_euler(r: [[f64; 3]; 3]) -> (f64, f64, f64) {
    let sb = (-r[1][2]).clamp(-1.0, 1.0);
    let tilt = sb.asin();
    let (spin, roll) = if r[1][2] <= -(1.0 - 1e-9) {
        (r[2][0].atan2(r[0][0]), 0.0)
    } else if r[1][2] >= 1.0 - 1e-9 {
        ((-r[0][1]).atan2(r[0][0]), 0.0)
    } else {
        (r[1][0].atan2(r[1][1]), r[0][2].atan2(r[2][2]))
    };
    (spin.to_degrees(), tilt.to_degrees(), roll.to_degrees())
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}

// ---------------------------------------------------------------------------
// OPC / ZIP STORE writer & reader
// ---------------------------------------------------------------------------

struct ZipCentralRecord<'a> {
    name: &'a str,
    crc32: u32,
    size: u32,
    local_offset: u32,
}

fn write_zip_store(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, ThreeMfError> {
    let mut out = Vec::new();
    let mut central = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| {
            ThreeMfError::InvalidInput(format!("ZIP entry name `{name}` exceeds 65535 bytes"))
        })?;
        let size = u32::try_from(data.len())
            .map_err(|_| ThreeMfError::InvalidInput(format!("ZIP entry `{name}` exceeds 4 GiB")))?;
        let local_offset = u32::try_from(out.len())
            .map_err(|_| ThreeMfError::InvalidInput("ZIP archive exceeds 4 GiB".to_owned()))?;
        let crc = ieee_crc32(data);

        // Local file header (30 bytes + name)
        out.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        out.extend_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&ZIP_METHOD_STORE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.push(ZipCentralRecord {
            name,
            crc32: crc,
            size,
            local_offset,
        });
    }

    let cd_offset = u32::try_from(out.len())
        .map_err(|_| ThreeMfError::InvalidInput("ZIP archive exceeds 4 GiB".to_owned()))?;
    for rec in &central {
        let name_bytes = rec.name.as_bytes();
        let name_len = name_bytes.len() as u16;
        out.extend_from_slice(&CENTRAL_DIR_HEADER_SIG.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        out.extend_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&ZIP_METHOD_STORE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        out.extend_from_slice(&rec.crc32.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&rec.local_offset.to_le_bytes());
        out.extend_from_slice(name_bytes);
    }

    let cd_size = u32::try_from(out.len() - cd_offset as usize).map_err(|_| {
        ThreeMfError::InvalidInput("ZIP central directory exceeds 4 GiB".to_owned())
    })?;
    let entry_count = u16::try_from(central.len())
        .map_err(|_| ThreeMfError::InvalidInput("too many ZIP entries".to_owned()))?;

    // End of central directory (22 bytes)
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

fn read_u16_le(bytes: &[u8], at: usize) -> Result<u16, ThreeMfError> {
    let slice = bytes.get(at..at + 2).ok_or_else(|| ThreeMfError::Zip {
        entry: None,
        what: format!("unexpected EOF reading u16 at offset {at}"),
    })?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], at: usize) -> Result<u32, ThreeMfError> {
    let slice = bytes.get(at..at + 4).ok_or_else(|| ThreeMfError::Zip {
        entry: None,
        what: format!("unexpected EOF reading u32 at offset {at}"),
    })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn find_eocd(bytes: &[u8]) -> Result<usize, ThreeMfError> {
    if bytes.len() < 22 {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "file is shorter than a 22-byte ZIP end-of-central-directory record".to_owned(),
        });
    }
    let min_pos = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let mut pos = bytes.len() - 22;
    loop {
        if read_u32_le(bytes, pos)? == EOCD_SIG {
            let comment_len = usize::from(read_u16_le(bytes, pos + 20)?);
            if pos + 22 + comment_len == bytes.len() {
                return Ok(pos);
            }
        }
        if pos <= min_pos {
            break;
        }
        pos -= 1;
    }
    Err(ThreeMfError::Zip {
        entry: None,
        what: "missing ZIP end-of-central-directory signature (0x06054b50)".to_owned(),
    })
}

fn read_zip_store(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, ThreeMfError> {
    let eocd_at = find_eocd(bytes)?;
    let disk = read_u16_le(bytes, eocd_at + 4)?;
    let cd_disk = read_u16_le(bytes, eocd_at + 6)?;
    if disk != 0 || cd_disk != 0 {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "multi-disk ZIP archives are not supported".to_owned(),
        });
    }
    let disk_entries = read_u16_le(bytes, eocd_at + 8)?;
    let total_entries = read_u16_le(bytes, eocd_at + 10)?;
    if disk_entries != total_entries {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "split central directory is not supported".to_owned(),
        });
    }
    let cd_size = read_u32_le(bytes, eocd_at + 12)? as usize;
    let cd_offset = read_u32_le(bytes, eocd_at + 16)? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| ThreeMfError::Zip {
            entry: None,
            what: "central directory range overflows".to_owned(),
        })?;
    if cd_end > eocd_at {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "central directory extends past EOCD".to_owned(),
        });
    }

    let mut entries = BTreeMap::new();
    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if cursor + 46 > cd_end {
            return Err(ThreeMfError::Zip {
                entry: None,
                what: "central directory header truncated".to_owned(),
            });
        }
        let sig = read_u32_le(bytes, cursor)?;
        if sig != CENTRAL_DIR_HEADER_SIG {
            return Err(ThreeMfError::Zip {
                entry: None,
                what: format!("bad central directory signature 0x{sig:08x}"),
            });
        }
        let flags = read_u16_le(bytes, cursor + 8)?;
        let method = read_u16_le(bytes, cursor + 10)?;
        let expected_crc = read_u32_le(bytes, cursor + 16)?;
        let comp_size = read_u32_le(bytes, cursor + 20)? as usize;
        let uncomp_size = read_u32_le(bytes, cursor + 24)? as usize;
        let name_len = usize::from(read_u16_le(bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16_le(bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16_le(bytes, cursor + 32)?);
        let local_offset = read_u32_le(bytes, cursor + 42)? as usize;

        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > cd_end {
            return Err(ThreeMfError::Zip {
                entry: None,
                what: "central directory entry extends past central directory".to_owned(),
            });
        }
        let raw_name =
            std::str::from_utf8(&bytes[name_start..name_end]).map_err(|_| ThreeMfError::Zip {
                entry: None,
                what: "ZIP entry name is not valid UTF-8".to_owned(),
            })?;
        let name = raw_name.trim_start_matches('/').to_owned();
        cursor = name_end + extra_len + comment_len;

        if flags & 1 != 0 {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: "encrypted ZIP entries are not supported".to_owned(),
            });
        }
        if method != ZIP_METHOD_STORE {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!("compression method {method} is unsupported (expected STORE=0)"),
            });
        }
        if comp_size != uncomp_size {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "compressed size {comp_size} disagrees with uncompressed size {uncomp_size}"
                ),
            });
        }

        // Verify local file header
        if local_offset + 30 > cd_offset {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: "local file header truncated".to_owned(),
            });
        }
        let local_sig = read_u32_le(bytes, local_offset)?;
        if local_sig != LOCAL_FILE_HEADER_SIG {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!("bad local file header signature 0x{local_sig:08x}"),
            });
        }
        let local_method = read_u16_le(bytes, local_offset + 8)?;
        if local_method != ZIP_METHOD_STORE {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!("local header compression method {local_method} is not STORE=0"),
            });
        }
        let local_crc = read_u32_le(bytes, local_offset + 14)?;
        if local_crc != expected_crc {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "local CRC-32 0x{local_crc:08x} disagrees with central directory 0x{expected_crc:08x}"
                ),
            });
        }
        let local_name_len = usize::from(read_u16_le(bytes, local_offset + 26)?);
        let local_extra_len = usize::from(read_u16_le(bytes, local_offset + 28)?);
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let data_end = data_start
            .checked_add(uncomp_size)
            .ok_or_else(|| ThreeMfError::Zip {
                entry: Some(name.clone()),
                what: "entry payload overflows".to_owned(),
            })?;
        if data_end > cd_offset {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: "entry payload extends past central directory".to_owned(),
            });
        }

        let payload = &bytes[data_start..data_end];
        let actual_crc = ieee_crc32(payload);
        if actual_crc != expected_crc {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "CRC-32 mismatch: expected 0x{expected_crc:08x}, computed 0x{actual_crc:08x}"
                ),
            });
        }

        entries.insert(name, payload.to_vec());
    }

    if cursor != cd_end {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "central directory trailing bytes do not match declared size".to_owned(),
        });
    }

    Ok(entries)
}

// ---------------------------------------------------------------------------
// 3MF Core 1.2.3 XML rendering
// ---------------------------------------------------------------------------

fn render_content_types_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n\
         \x20 <Default Extension=\"rels\" ContentType=\"{RELS_CONTENT_TYPE}\"/>\n\
         \x20 <Default Extension=\"model\" ContentType=\"{MODEL_CONTENT_TYPE}\"/>\n\
         </Types>\n"
    )
}

fn render_rels_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n\
         \x20 <Relationship Target=\"/{DEFAULT_MODEL_PATH}\" Id=\"rel0\" Type=\"{REL_TYPE_3DMODEL}\"/>\n\
         </Relationships>\n"
    )
}

fn format_num(value: f64) -> String {
    let clean = if value == 0.0 { 0.0 } else { value };
    format!("{clean}")
}

pub(crate) fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

struct MeshedObject<'a> {
    name: &'a str,
    color: Option<[u8; 3]>,
    triangles: Vec<Triangle>,
}

fn render_model_xml(
    objects: &[MeshedObject<'_>],
    items: &[ThreeMfItem],
    unit: ThreeMfUnit,
) -> String {
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(&format!(
        "<model unit=\"{}\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n",
        unit.as_str()
    ));
    xml.push_str("  <resources>\n");

    // Collect distinct sRGB colors deterministically into <basematerials id="1">.
    let mut color_indices: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    for obj in objects {
        if let Some(rgb) = obj.color
            && !color_indices.contains_key(&rgb)
        {
            let idx = palette.len();
            color_indices.insert(rgb, idx);
            palette.push(rgb);
        }
    }

    let has_materials = !palette.is_empty();
    let first_object_id: u32 = if has_materials { 2 } else { 1 };
    if has_materials {
        xml.push_str("    <basematerials id=\"1\">\n");
        for (idx, [r, g, b]) in palette.iter().enumerate() {
            xml.push_str(&format!(
                "      <base name=\"material_{idx}\" displaycolor=\"#{r:02X}{g:02X}{b:02X}\"/>\n"
            ));
        }
        xml.push_str("    </basematerials>\n");
    }

    let mut object_ids = Vec::with_capacity(objects.len());
    for (idx, obj) in objects.iter().enumerate() {
        let name = obj.name;
        let color = obj.color;
        let triangles = &obj.triangles;
        let obj_id = first_object_id + idx as u32;
        object_ids.push(obj_id);
        let escaped_name = escape_xml(name);
        if let Some(rgb) = color {
            let pindex = color_indices[&rgb];
            xml.push_str(&format!(
                "    <object id=\"{obj_id}\" type=\"model\" name=\"{escaped_name}\" pid=\"1\" pindex=\"{pindex}\">\n"
            ));
        } else {
            xml.push_str(&format!(
                "    <object id=\"{obj_id}\" type=\"model\" name=\"{escaped_name}\">\n"
            ));
        }
        xml.push_str("      <mesh>\n");

        // Deduplicate vertices deterministically by normalized IEEE 754 bit pattern.
        let mut vert_map: BTreeMap<(u64, u64, u64), usize> = BTreeMap::new();
        let mut vertices: Vec<Point3> = Vec::new();
        let mut tri_indices: Vec<[usize; 3]> = Vec::with_capacity(triangles.len());
        let mut intern = |p: Point3| -> usize {
            let nx = if p.x == 0.0 { 0.0 } else { p.x };
            let ny = if p.y == 0.0 { 0.0 } else { p.y };
            let nz = if p.z == 0.0 { 0.0 } else { p.z };
            let key = (nx.to_bits(), ny.to_bits(), nz.to_bits());
            if let Some(&existing) = vert_map.get(&key) {
                existing
            } else {
                let v_idx = vertices.len();
                vert_map.insert(key, v_idx);
                vertices.push(Point3::new(nx, ny, nz));
                v_idx
            }
        };
        for tri in triangles {
            tri_indices.push([intern(tri.a), intern(tri.b), intern(tri.c)]);
        }

        xml.push_str("        <vertices>\n");
        for v in &vertices {
            xml.push_str(&format!(
                "          <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n",
                format_num(v.x),
                format_num(v.y),
                format_num(v.z)
            ));
        }
        xml.push_str("        </vertices>\n");
        xml.push_str("        <triangles>\n");
        for [v1, v2, v3] in tri_indices {
            xml.push_str(&format!(
                "          <triangle v1=\"{v1}\" v2=\"{v2}\" v3=\"{v3}\"/>\n"
            ));
        }
        xml.push_str("        </triangles>\n");
        xml.push_str("      </mesh>\n");
        xml.push_str("    </object>\n");
    }

    xml.push_str("  </resources>\n");
    xml.push_str("  <build>\n");
    for item in items {
        let obj_id = object_ids[item.object_index];
        let tf = placement_to_transform(item.placement);
        let tf_str = tf.map(format_num).join(" ");
        xml.push_str(&format!(
            "    <item objectid=\"{obj_id}\" transform=\"{tf_str}\"/>\n"
        ));
    }
    xml.push_str("  </build>\n");
    xml.push_str("</model>\n");
    xml
}

// ---------------------------------------------------------------------------
// Minimal pure-Rust XML parser for OPC + 3MF Core 1.2.3
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct XmlTag {
    pub(crate) name: String,
    pub(crate) attrs: BTreeMap<String, String>,
    pub(crate) is_open: bool,
    pub(crate) is_close: bool,
}

fn unescape_xml(raw: &str) -> Result<String, ThreeMfError> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after.find(';').ok_or_else(|| {
            ThreeMfError::MalformedXml(format!("unterminated XML entity in `{raw}`"))
        })?;
        let entity = &after[..semi];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            other if other.starts_with('#') => {
                let code = if let Some(hex) = other.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16)
                } else {
                    other[1..].parse::<u32>()
                }
                .map_err(|_| {
                    ThreeMfError::MalformedXml(format!("invalid XML char ref `&{other};`"))
                })?;
                let ch = char::from_u32(code).ok_or_else(|| {
                    ThreeMfError::MalformedXml(format!("invalid Unicode scalar `&{other};`"))
                })?;
                out.push(ch);
            }
            other => {
                return Err(ThreeMfError::MalformedXml(format!(
                    "unknown XML entity `&{other};`"
                )));
            }
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

pub(crate) fn tokenize_xml(input: &str) -> Result<Vec<XmlTag>, ThreeMfError> {
    let mut tags = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let Some(lt_rel) = input[i..].find('<') else {
            break;
        };
        i += lt_rel;
        if input[i..].starts_with("<!--") {
            let end = input[i + 4..]
                .find("-->")
                .ok_or_else(|| ThreeMfError::MalformedXml("unterminated XML comment".to_owned()))?;
            i += 4 + end + 3;
            continue;
        }
        if input[i..].starts_with("<?") {
            let end = input[i + 2..].find("?>").ok_or_else(|| {
                ThreeMfError::MalformedXml("unterminated XML processing instruction".to_owned())
            })?;
            i += 2 + end + 2;
            continue;
        }
        if input[i..].starts_with("<!") {
            let end = input[i + 2..].find('>').ok_or_else(|| {
                ThreeMfError::MalformedXml("unterminated XML declaration".to_owned())
            })?;
            i += 2 + end + 1;
            continue;
        }
        let tag_end = find_tag_end(&input[i + 1..])
            .ok_or_else(|| ThreeMfError::MalformedXml("unterminated XML tag".to_owned()))?;
        let inner = input[i + 1..i + 1 + tag_end].trim();
        i = i + 1 + tag_end + 1;
        if inner.is_empty() {
            return Err(ThreeMfError::MalformedXml("empty XML tag `<>`".to_owned()));
        }
        tags.push(parse_tag_inner(inner)?);
    }
    Ok(tags)
}

fn find_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in s.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(idx),
            None => {}
        }
    }
    None
}

fn parse_tag_inner(inner: &str) -> Result<XmlTag, ThreeMfError> {
    if let Some(rest) = inner.strip_prefix('/') {
        let name = strip_ns(rest.trim()).to_owned();
        if name.is_empty() {
            return Err(ThreeMfError::MalformedXml("empty closing tag".to_owned()));
        }
        return Ok(XmlTag {
            name,
            attrs: BTreeMap::new(),
            is_open: false,
            is_close: true,
        });
    }

    let (body, self_closing) = if let Some(stripped) = inner.strip_suffix('/') {
        (stripped.trim_end(), true)
    } else {
        (inner, false)
    };

    let bytes = body.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let name = strip_ns(&body[..pos]).to_owned();
    if name.is_empty() {
        return Err(ThreeMfError::MalformedXml(
            "missing XML element name".to_owned(),
        ));
    }

    let mut attrs = BTreeMap::new();
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let key_start = pos;
        while pos < bytes.len() && bytes[pos] != b'=' && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let key = &body[key_start..pos];
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'=' {
            return Err(ThreeMfError::MalformedXml(format!(
                "expected `=` after attribute `{key}` in `<{name}>`"
            )));
        }
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || (bytes[pos] != b'"' && bytes[pos] != b'\'') {
            return Err(ThreeMfError::MalformedXml(format!(
                "expected quoted value for attribute `{key}` in `<{name}>`"
            )));
        }
        let quote = bytes[pos];
        pos += 1;
        let val_start = pos;
        while pos < bytes.len() && bytes[pos] != quote {
            pos += 1;
        }
        if pos >= bytes.len() {
            return Err(ThreeMfError::MalformedXml(format!(
                "unterminated attribute value for `{key}` in `<{name}>`"
            )));
        }
        let val = unescape_xml(&body[val_start..pos])?;
        pos += 1;
        attrs.insert(key.to_owned(), val);
    }

    Ok(XmlTag {
        name,
        attrs,
        is_open: true,
        is_close: self_closing,
    })
}

fn strip_ns(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn validate_content_types_xml(xml: &str) -> Result<(), ThreeMfError> {
    let tags = tokenize_xml(xml)?;
    let mut has_types = false;
    let mut has_model_type = false;
    for tag in &tags {
        if tag.name == "Types" && tag.is_open {
            has_types = true;
        }
        if (tag.name == "Default" || tag.name == "Override")
            && tag.attrs.get("ContentType").map(String::as_str) == Some(MODEL_CONTENT_TYPE)
        {
            has_model_type = true;
        }
    }
    if !has_types || !has_model_type {
        return Err(ThreeMfError::MalformedXml(
            "`[Content_Types].xml` does not declare 3MF model content type".to_owned(),
        ));
    }
    Ok(())
}

fn parse_model_target_from_rels(xml: &str) -> Result<String, ThreeMfError> {
    let tags = tokenize_xml(xml)?;
    let mut has_rels = false;
    for tag in &tags {
        if tag.name == "Relationships" && tag.is_open {
            has_rels = true;
        }
        if tag.name == "Relationship"
            && tag.is_open
            && tag.attrs.get("Type").map(String::as_str) == Some(REL_TYPE_3DMODEL)
        {
            let target = tag.attrs.get("Target").ok_or_else(|| {
                ThreeMfError::MalformedXml("3D model relationship is missing `Target`".to_owned())
            })?;
            return Ok(target.trim_start_matches('/').to_owned());
        }
    }
    if !has_rels {
        return Err(ThreeMfError::MalformedXml(
            "`_rels/.rels` is missing `<Relationships>` root".to_owned(),
        ));
    }
    Err(ThreeMfError::MalformedXml(
        "`_rels/.rels` does not declare a 3D model relationship".to_owned(),
    ))
}

fn parse_srgb_hex(hex: &str) -> Result<[u8; 3], ThreeMfError> {
    let digits = hex.strip_prefix('#').ok_or_else(|| {
        ThreeMfError::MalformedXml(format!(
            "invalid 3MF displaycolor `{hex}` (expected `#RRGGBB`)"
        ))
    })?;
    if digits.len() != 6 && digits.len() != 8 {
        return Err(ThreeMfError::MalformedXml(format!(
            "invalid 3MF displaycolor `{hex}` (expected 6 or 8 hex digits)"
        )));
    }
    let r = u8::from_str_radix(&digits[0..2], 16)
        .map_err(|_| ThreeMfError::MalformedXml(format!("invalid red channel in `{hex}`")))?;
    let g = u8::from_str_radix(&digits[2..4], 16)
        .map_err(|_| ThreeMfError::MalformedXml(format!("invalid green channel in `{hex}`")))?;
    let b = u8::from_str_radix(&digits[4..6], 16)
        .map_err(|_| ThreeMfError::MalformedXml(format!("invalid blue channel in `{hex}`")))?;
    Ok([r, g, b])
}

fn parse_f64_attr(tag: &XmlTag, key: &str) -> Result<f64, ThreeMfError> {
    let raw = tag.attrs.get(key).ok_or_else(|| {
        ThreeMfError::MalformedXml(format!("<{}> missing attribute `{key}`", tag.name))
    })?;
    let value: f64 = raw.parse().map_err(|_| {
        ThreeMfError::MalformedXml(format!("<{}> invalid float `{raw}` for `{key}`", tag.name))
    })?;
    if !value.is_finite() {
        return Err(ThreeMfError::MalformedXml(format!(
            "<{}> non-finite float for `{key}`",
            tag.name
        )));
    }
    Ok(value)
}

fn parse_usize_attr(tag: &XmlTag, key: &str) -> Result<usize, ThreeMfError> {
    let raw = tag.attrs.get(key).ok_or_else(|| {
        ThreeMfError::MalformedXml(format!("<{}> missing attribute `{key}`", tag.name))
    })?;
    raw.parse::<usize>().map_err(|_| {
        ThreeMfError::MalformedXml(format!(
            "<{}> invalid integer `{raw}` for `{key}`",
            tag.name
        ))
    })
}

fn parse_u32_attr(tag: &XmlTag, key: &str) -> Result<u32, ThreeMfError> {
    let raw = tag.attrs.get(key).ok_or_else(|| {
        ThreeMfError::MalformedXml(format!("<{}> missing attribute `{key}`", tag.name))
    })?;
    raw.parse::<u32>().map_err(|_| {
        ThreeMfError::MalformedXml(format!("<{}> invalid u32 `{raw}` for `{key}`", tag.name))
    })
}

fn parse_transform_attr(raw: &str) -> Result<[f64; 12], ThreeMfError> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() != 12 {
        return Err(ThreeMfError::MalformedXml(format!(
            "3MF transform must have 12 numbers, got {}",
            parts.len()
        )));
    }
    let mut out = [0.0f64; 12];
    for (idx, part) in parts.iter().enumerate() {
        let val: f64 = part.parse().map_err(|_| {
            ThreeMfError::MalformedXml(format!("invalid number `{part}` in 3MF transform"))
        })?;
        if !val.is_finite() {
            return Err(ThreeMfError::MalformedXml(
                "non-finite number in 3MF transform".to_owned(),
            ));
        }
        out[idx] = val;
    }
    Ok(out)
}

fn parse_model_xml(xml: &str) -> Result<ThreeMfModel, ThreeMfError> {
    let tags = tokenize_xml(xml)?;
    let mut unit: Option<ThreeMfUnit> = None;
    let mut seen_model = false;
    let mut stack: Vec<String> = Vec::new();

    let mut basematerials: BTreeMap<u32, Vec<[u8; 3]>> = BTreeMap::new();
    let mut active_basemat_id: Option<u32> = None;

    struct ActiveObject {
        id: u32,
        name: String,
        pid: Option<u32>,
        pindex: Option<usize>,
        vertices: Vec<Point3>,
        tri_indices: Vec<[usize; 3]>,
    }

    struct ParsedObject {
        id: u32,
        name: String,
        pid: Option<u32>,
        pindex: Option<usize>,
        triangles: Vec<Triangle>,
    }

    let mut active_obj: Option<ActiveObject> = None;
    let mut parsed_objects: Vec<ParsedObject> = Vec::new();
    let mut raw_items: Vec<(u32, [f64; 12])> = Vec::new();

    for tag in &tags {
        if tag.is_open {
            match tag.name.as_str() {
                "model" => {
                    seen_model = true;
                    let unit_str = tag
                        .attrs
                        .get("unit")
                        .map(String::as_str)
                        .unwrap_or("millimeter");
                    unit = Some(ThreeMfUnit::parse(unit_str).ok_or_else(|| {
                        ThreeMfError::MalformedXml(format!("unsupported 3MF unit `{unit_str}`"))
                    })?);
                }
                "basematerials" => {
                    let id = parse_u32_attr(tag, "id")?;
                    basematerials.entry(id).or_default();
                    active_basemat_id = Some(id);
                }
                "base" => {
                    let mat_id = active_basemat_id.ok_or_else(|| {
                        ThreeMfError::MalformedXml("<base> outside <basematerials>".to_owned())
                    })?;
                    let color_str = tag.attrs.get("displaycolor").ok_or_else(|| {
                        ThreeMfError::MalformedXml("<base> missing `displaycolor`".to_owned())
                    })?;
                    let rgb = parse_srgb_hex(color_str)?;
                    if let Some(palette) = basematerials.get_mut(&mat_id) {
                        palette.push(rgb);
                    }
                }
                "object" => {
                    let id = parse_u32_attr(tag, "id")?;
                    let name = tag
                        .attrs
                        .get("name")
                        .cloned()
                        .unwrap_or_else(|| format!("object_{id}"));
                    let pid = if tag.attrs.contains_key("pid") {
                        Some(parse_u32_attr(tag, "pid")?)
                    } else {
                        None
                    };
                    let pindex = if tag.attrs.contains_key("pindex") {
                        Some(parse_usize_attr(tag, "pindex")?)
                    } else {
                        None
                    };
                    active_obj = Some(ActiveObject {
                        id,
                        name,
                        pid,
                        pindex,
                        vertices: Vec::new(),
                        tri_indices: Vec::new(),
                    });
                }
                "vertex" => {
                    let obj = active_obj.as_mut().ok_or_else(|| {
                        ThreeMfError::MalformedXml("<vertex> outside <object>".to_owned())
                    })?;
                    let x = parse_f64_attr(tag, "x")?;
                    let y = parse_f64_attr(tag, "y")?;
                    let z = parse_f64_attr(tag, "z")?;
                    obj.vertices.push(Point3::new(x, y, z));
                }
                "triangle" => {
                    let obj = active_obj.as_mut().ok_or_else(|| {
                        ThreeMfError::MalformedXml("<triangle> outside <object>".to_owned())
                    })?;
                    let v1 = parse_usize_attr(tag, "v1")?;
                    let v2 = parse_usize_attr(tag, "v2")?;
                    let v3 = parse_usize_attr(tag, "v3")?;
                    obj.tri_indices.push([v1, v2, v3]);
                }
                "item" => {
                    let object_id = parse_u32_attr(tag, "objectid")?;
                    let tf = match tag.attrs.get("transform") {
                        Some(raw) => parse_transform_attr(raw)?,
                        None => [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
                    };
                    raw_items.push((object_id, tf));
                }
                _ => {}
            }
            if !tag.is_close {
                stack.push(tag.name.clone());
            } else if tag.name == "basematerials" {
                active_basemat_id = None;
            } else if tag.name == "object"
                && let Some(obj) = active_obj.take()
            {
                let triangles = resolve_object_triangles(obj.id, &obj.vertices, &obj.tri_indices)?;
                parsed_objects.push(ParsedObject {
                    id: obj.id,
                    name: obj.name,
                    pid: obj.pid,
                    pindex: obj.pindex,
                    triangles,
                });
            }
        } else if tag.is_close {
            let expected = stack.pop().ok_or_else(|| {
                ThreeMfError::MalformedXml(format!("unexpected closing tag </{}>", tag.name))
            })?;
            if expected != tag.name {
                return Err(ThreeMfError::MalformedXml(format!(
                    "mismatched closing tag </{}> (expected </{expected}>)",
                    tag.name
                )));
            }
            if tag.name == "basematerials" {
                active_basemat_id = None;
            } else if tag.name == "object"
                && let Some(obj) = active_obj.take()
            {
                let triangles = resolve_object_triangles(obj.id, &obj.vertices, &obj.tri_indices)?;
                parsed_objects.push(ParsedObject {
                    id: obj.id,
                    name: obj.name,
                    pid: obj.pid,
                    pindex: obj.pindex,
                    triangles,
                });
            }
        }
    }

    if !seen_model {
        return Err(ThreeMfError::MalformedXml(
            "`3D/3dmodel.model` is missing `<model>` root".to_owned(),
        ));
    }
    if !stack.is_empty() {
        return Err(ThreeMfError::MalformedXml(format!(
            "unclosed XML element <{}>",
            stack.last().expect("non-empty")
        )));
    }

    let mut id_to_index: BTreeMap<u32, usize> = BTreeMap::new();
    let mut objects = Vec::with_capacity(parsed_objects.len());
    for ParsedObject {
        id,
        name,
        pid,
        pindex,
        triangles,
    } in parsed_objects
    {
        if id_to_index.contains_key(&id) {
            return Err(ThreeMfError::MalformedXml(format!(
                "duplicate 3MF object id {id}"
            )));
        }
        let color_srgb = match (pid, pindex) {
            (Some(pid), Some(pindex)) => {
                let palette = basematerials.get(&pid).ok_or_else(|| {
                    ThreeMfError::MalformedXml(format!(
                        "object {id} references unknown basematerials id {pid}"
                    ))
                })?;
                let rgb = palette.get(pindex).copied().ok_or_else(|| {
                    ThreeMfError::MalformedXml(format!(
                        "object {id} references pindex {pindex} out of bounds for basematerials {pid}"
                    ))
                })?;
                Some(rgb)
            }
            (Some(pid), None) => basematerials
                .get(&pid)
                .and_then(|palette| palette.first().copied()),
            _ => None,
        };
        let index = objects.len();
        id_to_index.insert(id, index);
        objects.push(ThreeMfMeshObject {
            id,
            name,
            color_srgb,
            triangles,
        });
    }

    let mut items = Vec::with_capacity(raw_items.len());
    for (object_id, transform) in raw_items {
        let &object_index = id_to_index.get(&object_id).ok_or_else(|| {
            ThreeMfError::MalformedXml(format!(
                "<build><item> references unknown objectid {object_id}"
            ))
        })?;
        items.push(ThreeMfBuildItem {
            object_id,
            object_index,
            placement: transform_to_placement(transform),
            transform,
        });
    }

    Ok(ThreeMfModel {
        unit: unit.unwrap_or(ThreeMfUnit::Millimeter),
        objects,
        items,
    })
}

fn resolve_object_triangles(
    id: u32,
    vertices: &[Point3],
    indices: &[[usize; 3]],
) -> Result<Vec<Triangle>, ThreeMfError> {
    let mut triangles = Vec::with_capacity(indices.len());
    for &[v1, v2, v3] in indices {
        if v1 >= vertices.len() || v2 >= vertices.len() || v3 >= vertices.len() {
            return Err(ThreeMfError::MalformedXml(format!(
                "object {id} triangle ({v1}, {v2}, {v3}) indexes past {} vertices",
                vertices.len()
            )));
        }
        triangles.push(Triangle {
            a: vertices[v1],
            b: vertices[v2],
            c: vertices[v3],
        });
    }
    Ok(triangles)
}
