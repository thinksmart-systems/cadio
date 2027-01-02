//! Browser WebAssembly host powered by `nsh-platform-web = "=0.11.0"`.
//!
//! Mounts Cadio's real Focus UI (`native_workbench`) and `wgpu` 3D viewport (`ModelRenderer` via
//! `nsh-gpu`) inside a browser page without touching any core CAD crate (`cadio-model`,
//! `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`).
//!
//! Browser-specific capabilities:
//! - Embedded built-in example documents (`Motor plate`, `Two plates`, `L-Bracket`, `Bolted flange`,
//!   `NEMA 17 mount`, `Hinge assembly`, `Heatsink housing`, `Stepped shaft`) loaded directly from
//!   memory with zero local filesystem reads.
//! - In-memory file import over NSH host events (`cadio.open_text` for `.cadio`, `.rs`, `.step`/`.stp`).
//! - In-memory artifact export (`cadio`, `step`, `stl`, `3mf`, `glb`, `svg`) dispatched as browser
//!   downloads over `host_post("cadio.download", ...)`.

use std::{cell::RefCell, rc::Rc};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::state;
use crate::session::Session;

#[path = "web_share.rs"]
pub mod share_open;

pub use share_open::{
    emit_share_error, emit_share_link, open_example_with_params, open_share_token,
};

/// Kind of embedded example document bundled into the WebAssembly host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebExampleFormat {
    /// Parametric `.cadio` document program loaded via `doc.load_text`.
    Cadio,
    /// STEP AP214/AP242 solid or multi-part assembly loaded in memory.
    Step,
}

impl WebExampleFormat {
    /// Short badge label shown in the Start screen example list.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Cadio => "CADIO",
            Self::Step => "STEP",
        }
    }
}

/// One built-in example document embedded for zero-filesystem browser launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebExample {
    pub id: &'static str,
    pub title: &'static str,
    pub filename: &'static str,
    pub format: WebExampleFormat,
    pub source: &'static str,
}

/// Built-in example documents available directly in the browser workbench.
pub const WEB_EXAMPLES: &[WebExample] = &[
    WebExample {
        id: "motor_plate",
        title: "Motor plate",
        filename: "motor_plate.cadio",
        format: WebExampleFormat::Cadio,
        source: include_str!("../../../../examples/gallery/motor_plate.cadio"),
    },
    WebExample {
        id: "two_plates",
        title: "Two plates",
        filename: "assembly-two-plates.step",
        format: WebExampleFormat::Step,
        source: include_str!("../../../../fixtures/exchange/assembly-two-plates.step"),
    },
    WebExample {
        id: "l_bracket",
        title: "L-Bracket",
        filename: "l_bracket.cadio",
        format: WebExampleFormat::Cadio,
        source: include_str!("../../../../examples/gallery/l_bracket.cadio"),
    },
    WebExample {
        id: "bolted_flange",
        title: "Bolted flange",
        filename: "bolted_flange.cadio",
        format: WebExampleFormat::Cadio,
        source: include_str!("../../../../examples/gallery/bolted_flange.cadio"),
    },
    WebExample {
        id: "nema17_mount",
        title: "NEMA 17 mount",
        filename: "nema17_mount.cadio",
        format: WebExampleFormat::Cadio,
        source: include_str!("../../../../examples/gallery/nema17_mount.cadio"),
    },
    WebExample {
        id: "hinge_assembly",
        title: "Hinge assembly",
        filename: "hinge_assembly.cadio",
        format: WebExampleFormat::Cadio,
        source: include_str!("../../../../examples/gallery/hinge_assembly.cadio"),
    },
    WebExample {
        id: "heatsink_housing",
        title: "Heatsink housing",
        filename: "heatsink_housing.cadio",
        format: WebExampleFormat::Cadio,
        source: include_str!("../../../../examples/gallery/heatsink_housing.cadio"),
    },
    WebExample {
        id: "stepped_shaft",
        title: "Stepped shaft",
        filename: "stepped_shaft.cadio",
        format: WebExampleFormat::Cadio,
        source: include_str!("../../../../examples/gallery/stepped_shaft.cadio"),
    },
];

/// Look up an embedded example by stable identifier (`motor_plate`, `two_plates`, etc.).
pub fn find_example(id: &str) -> Option<&'static WebExample> {
    let trimmed = id.trim();
    WEB_EXAMPLES.iter().find(|example| example.id == trimmed)
}

/// Supported in-browser export/download formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebExportFormat {
    /// Auto-save format: emits `.rs` when the session is losslessly represented by its authored
    /// Rust DSL source, and otherwise emits the complete `.cadio` document.
    Source,
    /// Explicit `.cadio` document program preserving all parameters, materials, configurations,
    /// custom features, links, and recorded commands.
    Cadio,
    /// Explicit standalone `.rs` Rust DSL source; refuses lossy saves when document metadata or
    /// material edits diverge from the Rust source (matching native `doc.save`).
    Rust,
    Step,
    Stl,
    ThreeMf,
    Glb,
    Dxf,
    Svg,
    Pdf,
}

impl WebExportFormat {
    /// Parse a format string from a browser host event (`"source"`, `"cadio"`, `"rs"`, `"step"`,
    /// `"stl"`, `"3mf"`, `"glb"`, `"dxf"`, `"svg"`, `"pdf"`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "source" => Some(Self::Source),
            "cadio" => Some(Self::Cadio),
            "rs" | "rust" => Some(Self::Rust),
            "step" | "stp" => Some(Self::Step),
            "stl" => Some(Self::Stl),
            "3mf" => Some(Self::ThreeMf),
            "glb" | "gltf" => Some(Self::Glb),
            "dxf" => Some(Self::Dxf),
            "svg" => Some(Self::Svg),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    /// Map a visible desktop export command ID (`ribbon::EXPORT_MENU_ITEMS`, 2D drawing toolbar,
    /// or command palette) to its in-memory browser download format.
    pub fn from_command(command_id: &str) -> Option<Self> {
        match command_id {
            "doc.export_step" => Some(Self::Step),
            "doc.export_stl" => Some(Self::Stl),
            "doc.export_3mf" => Some(Self::ThreeMf),
            "doc.export_gltf" => Some(Self::Glb),
            "doc.export_dxf" => Some(Self::Dxf),
            "doc.export_svg" => Some(Self::Svg),
            "doc.export_pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Source | Self::Cadio => "cadio",
            Self::Rust => "rs",
            Self::Step => "step",
            Self::Stl => "stl",
            Self::ThreeMf => "3mf",
            Self::Glb => "glb",
            Self::Dxf => "dxf",
            Self::Svg => "svg",
            Self::Pdf => "pdf",
        }
    }

    pub const fn mime(self) -> &'static str {
        match self {
            Self::Source | Self::Cadio | Self::Rust => "text/plain;charset=utf-8",
            Self::Step => "application/step",
            Self::Stl => "model/stl",
            Self::ThreeMf => "model/3mf",
            Self::Glb => "model/gltf-binary",
            Self::Dxf => "application/dxf",
            Self::Svg => "image/svg+xml;charset=utf-8",
            Self::Pdf => "application/pdf",
        }
    }
}

/// Serialized payload dispatched to the browser host (`cadio.download`) to trigger a file download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadPayload {
    pub filename: String,
    pub mime: String,
    pub encoding: &'static str,
    pub data: String,
    pub byte_len: usize,
}

impl DownloadPayload {
    /// Convert into the JSON envelope posted over `nsh_core::prelude::host_post("cadio.download", ...)`.
    pub fn to_json(&self) -> Value {
        json!({
            "filename": self.filename,
            "mime": self.mime,
            "encoding": self.encoding,
            "data": self.data,
            "bytes": self.byte_len,
        })
    }
}

/// Post a browser download event over the NSH host channel.
pub fn emit_download(payload: &DownloadPayload) {
    host_post("cadio.download", payload.to_json());
}

/// Request the embedding browser page to open its native file picker for `.cadio`, `.step`, `.stp`,
/// or `.rs` sources (the page replies via `player.hostEvent("cadio.open_text", ...)`).
pub fn request_browser_open() {
    host_post(
        "cadio.request_open",
        json!({ "accept": ".cadio,.step,.stp,.rs" }),
    );
}

/// Open an embedded built-in example document inside `workbench` without filesystem I/O.
///
/// Preserves any non-fresh active document in its own tab rather than overwriting unsaved edits.
pub fn open_embedded_example(workbench: &mut state::Workbench, id: &str) -> Result<String, String> {
    let example = find_example(id).ok_or_else(|| format!("unknown built-in web example `{id}`"))?;
    match example.format {
        WebExampleFormat::Cadio => {
            workbench
                .open_cadio_text(example.source)
                .map_err(|err| err.to_string())?;
            workbench.status = format!("Opened {} example", example.title);
            Ok(example.title.to_owned())
        }
        WebExampleFormat::Step => {
            workbench
                .open_step_text(example.filename, example.source)
                .map_err(|err| err.to_string())?;
            workbench.status = format!("Opened {} example (STEP)", example.title);
            Ok(example.title.to_owned())
        }
    }
}

/// Open a user-supplied text file (`.cadio`, `.rs`, `.step`, `.stp`) directly from memory.
///
/// Preserves any non-fresh active document in its own tab rather than discarding unsaved edits.
pub fn open_in_memory_text(
    workbench: &mut state::Workbench,
    filename: &str,
    text: &str,
) -> Result<String, String> {
    let trimmed_name = filename.trim();
    let lower = trimmed_name.to_ascii_lowercase();
    if lower.ends_with(".step") || lower.ends_with(".stp") {
        let label = if trimmed_name.is_empty() {
            "imported.step"
        } else {
            trimmed_name
        };
        workbench
            .open_step_text(label, text)
            .map_err(|err| err.to_string())?;
        workbench.status = format!("Imported {label}");
        return Ok(label.to_owned());
    }
    if lower.ends_with(".rs") {
        let label = if trimmed_name.is_empty() {
            "design.rs"
        } else {
            trimmed_name
        };
        workbench
            .open_rust_text(label, text)
            .map_err(|err| err.to_string())?;
        workbench.status = format!("Evaluated {label}");
        return Ok(label.to_owned());
    }
    workbench
        .open_cadio_text(text)
        .map_err(|err| err.to_string())?;
    let label = if trimmed_name.is_empty() {
        "document.cadio"
    } else {
        trimmed_name
    };
    workbench.status = format!("Opened {label}");
    Ok(label.to_owned())
}

fn sanitize_filename_stem(raw: &str) -> String {
    let stem: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim_matches('_');
    if stem.is_empty() {
        "cadio_model".to_owned()
    } else {
        stem.to_owned()
    }
}

/// Pure safe RFC 4648 standard base64 encoder for binary browser downloads (`.3mf`, `.glb`).
pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map(u32::from).unwrap_or(0);
        let b2 = chunk.get(2).copied().map(u32::from).unwrap_or(0);
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Check whether saving `session` as standalone `.rs` Rust DSL preserves every document property
/// (mirroring native `doc.save` in `session/builtin/document.rs`).
fn serialize_lossless_rust_source(
    session: &Session,
    document: &cadio_model::Document,
    filename: &str,
) -> Result<String, String> {
    if document.units != cadio_model::Unit::Millimetre {
        return Err(format!(
            "cannot save {filename} as standalone Rust DSL without losing document units ({}); save as .cadio instead",
            document.units.as_str(),
        ));
    }
    if !document.configurations.is_empty() || document.active_configuration.is_some() {
        return Err(format!(
            "cannot save {filename} as Rust DSL without losing named configurations; save as .cadio instead"
        ));
    }
    if !document.custom_features.is_empty() {
        return Err(format!(
            "cannot save {filename} as Rust DSL without losing custom feature metadata/suppression; save as .cadio instead"
        ));
    }
    if !document.links.is_empty() {
        return Err(format!(
            "cannot save {filename} as Rust DSL without losing external document links; save as .cadio instead"
        ));
    }
    if let Some(authored) = session.authored_rust_source() {
        let eval_materials = cadio_design::eval_rust_dsl(authored)
            .ok()
            .map(|evaluated| evaluated.document.entity_materials);
        if eval_materials.as_ref() != Some(&document.entity_materials) {
            return Err(format!(
                "cannot save {filename} as Rust DSL without losing material edits made outside the Rust source; edit `.material(...)` in the Code pane or save as .cadio instead"
            ));
        }
        Ok(authored.to_owned())
    } else {
        let lifted = cadio_design::lift_document(document);
        if !lifted.is_complete() {
            let sample = lifted
                .unlifted
                .iter()
                .take(3)
                .map(|u| format!("{} ({})", u.record_id, u.command))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "cannot save {filename} as Rust DSL without losing {} unsupported record(s) [{sample}]; save as .cadio instead",
                lifted.unlifted.len(),
            ));
        }
        Ok(lifted.source)
    }
}

/// Optional command parameters honored by in-memory browser exports (`doc.export_*` and
/// `cadio.export` host events).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebExportOptions {
    /// Target body or occurrence ID; absent exports all visible built bodies and occurrences.
    pub id: Option<String>,
    /// Binary vs text toggle (`doc.export_stl`: `binary: true` emits binary STL; `doc.export_gltf`:
    /// `binary: Some(false)` emits JSON `.gltf`).
    pub binary: Option<bool>,
    /// Emit a 4-view orthographic sheet for `doc.export_dxf` / `doc.export_svg`.
    pub sheet: Option<bool>,
    /// Named projection view (`front`, `top`, `right`, `back`, `bottom`, `left`, `iso`) for
    /// `doc.export_dxf` / `doc.export_svg`.
    pub view: Option<String>,
    /// Include an XZ section view in engineering drawings (`doc.export_pdf` / full drawing).
    pub include_section: bool,
    /// Optional title block overrides for engineering drawing / PDF exports.
    pub title: Option<String>,
    pub part_number: Option<String>,
    pub author: Option<String>,
    pub revision: Option<String>,
}

impl WebExportOptions {
    /// Parse and validate export parameters from a UI command or host event JSON object.
    pub fn from_params(params: &Value) -> Result<Self, String> {
        let parse_non_empty = |key: &str| -> Result<Option<String>, String> {
            let Some(raw) = params.get(key) else {
                return Ok(None);
            };
            if raw.is_null() {
                return Ok(None);
            }
            let text = raw
                .as_str()
                .ok_or_else(|| format!("export parameter `{key}` must be a string"))?;
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(format!("title block `{key}` cannot be empty"));
            }
            Ok(Some(trimmed.to_owned()))
        };
        let id = match params.get("id") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_owned()),
            Some(_) => return Err("export parameter `id` must be a non-empty string".to_owned()),
        };
        let binary = match params.get("binary") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => return Err("export parameter `binary` must be a boolean".to_owned()),
        };
        let sheet = match params.get("sheet") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => return Err("export parameter `sheet` must be a boolean".to_owned()),
        };
        let view = match params.get("view") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                let normalized = s.trim().to_ascii_lowercase();
                parse_projection_view(&normalized)?;
                Some(normalized)
            }
            Some(_) => return Err("export parameter `view` must be a string".to_owned()),
        };
        let include_section = match params.get("include_section") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                return Err("export parameter `include_section` must be a boolean".to_owned());
            }
        };
        Ok(Self {
            id,
            binary,
            sheet,
            view,
            include_section,
            title: parse_non_empty("title")?,
            part_number: parse_non_empty("part_number")?,
            author: parse_non_empty("author")?,
            revision: parse_non_empty("revision")?,
        })
    }
}

fn parse_projection_view(raw: &str) -> Result<cadio_kernel::hlr::ProjectionView, String> {
    match raw {
        "front" => Ok(cadio_kernel::hlr::ProjectionView::Front),
        "top" => Ok(cadio_kernel::hlr::ProjectionView::Top),
        "right" => Ok(cadio_kernel::hlr::ProjectionView::Right),
        "back" => Ok(cadio_kernel::hlr::ProjectionView::Back),
        "bottom" => Ok(cadio_kernel::hlr::ProjectionView::Bottom),
        "left" => Ok(cadio_kernel::hlr::ProjectionView::Left),
        "iso" => Ok(cadio_kernel::hlr::ProjectionView::Iso),
        other => Err(format!(
            "unknown projection view `{other}` (expected front, top, right, back, bottom, left, or iso)"
        )),
    }
}

fn resolve_web_export_bodies<'a>(
    session: &'a Session,
    named: Option<&str>,
    format_label: &str,
) -> Result<Vec<crate::session::links::PlacedBody<'a>>, String> {
    if let Some(id) = named {
        let feature = session
            .features()
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| format!("no body `{id}`"))?;
        if !session.computed_features().iter().any(|f| f.id == id) {
            return Err(format!("`{id}` is rolled back"));
        }
        if feature.suppressed {
            return Err(format!("`{id}` is suppressed"));
        }
        let placed = crate::session::links::placed_body(session, feature, |f| f.placement)
            .ok_or_else(|| format!("`{id}` has no body"))?;
        return Ok(vec![placed]);
    }
    let targets: Vec<crate::session::links::PlacedBody<'a>> = session
        .computed_features()
        .iter()
        .filter(|feature| !feature.suppressed && !feature.hidden)
        .filter_map(|feature| crate::session::links::placed_body(session, feature, |f| f.placement))
        .collect();
    if targets.is_empty() {
        return Err(format!(
            "there is no visible body to export as {format_label}"
        ));
    }
    Ok(targets)
}

fn encode_binary_stl(triangles: &[cadio_kernel::Triangle], unit: &str) -> Result<Vec<u8>, String> {
    const BINARY_UNIT: &str = "Cadio binary STL unit: ";
    let mut header = [b' '; 80];
    let label = format!("{BINARY_UNIT}{unit}");
    if label.len() > header.len() {
        return Err(format!(
            "the unit name `{unit}` does not fit the 80-byte header"
        ));
    }
    header[..label.len()].copy_from_slice(label.as_bytes());
    let count = u32::try_from(triangles.len())
        .map_err(|_| "a binary STL holds at most 4294967295 triangles".to_owned())?;
    let mut bytes = Vec::with_capacity(84 + 50 * triangles.len());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&count.to_le_bytes());
    for tri in triangles {
        let ab = (tri.b.x - tri.a.x, tri.b.y - tri.a.y, tri.b.z - tri.a.z);
        let ac = (tri.c.x - tri.a.x, tri.c.y - tri.a.y, tri.c.z - tri.a.z);
        let cx = ab.1 * ac.2 - ab.2 * ac.1;
        let cy = ab.2 * ac.0 - ab.0 * ac.2;
        let cz = ab.0 * ac.1 - ab.1 * ac.0;
        let len = (cx * cx + cy * cy + cz * cz).sqrt();
        let (nx, ny, nz) = if len > 1e-12 {
            (cx / len, cy / len, cz / len)
        } else {
            (0.0, 0.0, 0.0)
        };
        for value in [nx, ny, nz] {
            bytes.extend_from_slice(&(value as f32).to_le_bytes());
        }
        for point in [tri.a, tri.b, tri.c] {
            for value in [point.x, point.y, point.z] {
                bytes.extend_from_slice(&(value as f32).to_le_bytes());
            }
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
    }
    Ok(bytes)
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let clamped = c.clamp(0.0, 1.0);
    let s = if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn resolve_web_export_color_srgb(
    session: &Session,
    placed: &crate::session::links::PlacedBody<'_>,
) -> Option<[u8; 3]> {
    let mat_name = session
        .entity_materials()
        .get(&placed.feature.id)
        .or_else(|| session.entity_materials().get(placed.definition))
        .map(String::as_str)
        .unwrap_or_else(|| session.view().material_name());
    crate::gpu::MaterialPreset::parse(mat_name).map(|preset| {
        let (base, _) = preset.studio_uniforms();
        [
            linear_to_srgb_u8(base[0]),
            linear_to_srgb_u8(base[1]),
            linear_to_srgb_u8(base[2]),
        ]
    })
}

fn serialize_step_part_with_pmi(
    session: &Session,
    id: &str,
    body: &cadio_model::Body,
    unit: cadio_model::Unit,
) -> Result<String, String> {
    let pmi = session.pmi_model_for_body(id);
    if pmi.is_empty() {
        cadio_exchange::step_text(body, unit).map_err(|err| err.to_string())
    } else {
        cadio_exchange::step_text_with_semantic_pmi_for_body(
            body,
            id,
            unit,
            cadio_model::Unit::Millimetre,
            &pmi,
        )
        .map_err(|err| err.to_string())
    }
}

struct WebClosedMesh<'a> {
    object_id: String,
    body: &'a cadio_model::Body,
    color_srgb: Option<[u8; 3]>,
    mesh: Vec<cadio_kernel::Triangle>,
}

struct WebClosedExportScene<'a> {
    meshes: Vec<WebClosedMesh<'a>>,
    placements: Vec<(usize, String, cadio_model::OccurrencePlacement)>,
}

/// Deduplicate shared `Arc<Body>` definitions and validate closed positive-volume meshes once
/// per unique `(body_ptr, color_srgb)` (matching `prepare_closed_export_scene` in
/// `session/builtin/exchange.rs`), used by both browser 3MF and glTF/GLB downloads.
fn prepare_web_closed_export_scene<'a>(
    session: &Session,
    visible_bodies: &[crate::session::links::PlacedBody<'a>],
    tol: cadio_model::Tolerance,
) -> Result<WebClosedExportScene<'a>, String> {
    let mut object_indices: std::collections::BTreeMap<(usize, Option<[u8; 3]>), usize> =
        std::collections::BTreeMap::new();
    let mut meshes = Vec::new();
    let mut placements = Vec::with_capacity(visible_bodies.len());
    for placed in visible_bodies {
        let color_srgb = resolve_web_export_color_srgb(session, placed);
        let key = (std::sync::Arc::as_ptr(placed.body) as usize, color_srgb);
        let object_index = if let Some(&idx) = object_indices.get(&key) {
            idx
        } else {
            let mesh = cadio_kernel::tessellate(placed.body.as_ref(), tol)
                .map_err(|err| err.to_string())?;
            if mesh.is_empty() || !cadio_kernel::is_closed(&mesh) {
                return Err(format!("`{}` mesh is not closed", placed.feature.id));
            }
            let vol = cadio_kernel::mesh_volume(&mesh);
            if !vol.is_finite() || vol <= 0.0 {
                return Err(format!(
                    "`{}` mesh encloses non-positive volume ({vol})",
                    placed.feature.id
                ));
            }
            let idx = meshes.len();
            object_indices.insert(key, idx);
            meshes.push(WebClosedMesh {
                object_id: placed.definition.to_owned(),
                body: placed.body.as_ref(),
                color_srgb,
                mesh,
            });
            idx
        };
        placements.push((
            object_index,
            placed.feature.id.clone(),
            placed.placement.to_occurrence_placement(),
        ));
    }
    Ok(WebClosedExportScene { meshes, placements })
}

fn build_web_engineering_drawing(
    session: &Session,
    targets: &[crate::session::links::PlacedBody<'_>],
    options: &WebExportOptions,
) -> (
    cadio_kernel::hlr::EngineeringDrawing,
    cadio_exchange::pdf::DrawingGdtOverlay,
) {
    let placed: Vec<(String, std::borrow::Cow<'_, cadio_model::Body>)> = targets
        .iter()
        .map(|target| {
            (
                target.feature.id.clone(),
                target.placement.apply_body(target.body.as_ref()),
            )
        })
        .collect();
    let refs: Vec<(&str, &cadio_model::Body)> = placed
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();

    let mut tb = session.title_block();
    if let Some(title) = &options.title {
        tb.title = title.clone();
    }
    if let Some(part_number) = &options.part_number {
        tb.part_number = part_number.clone();
    }
    if let Some(author) = &options.author {
        tb.author = author.clone();
    }
    if let Some(revision) = &options.revision {
        tb.revision = revision.clone();
    }

    let section = if options.include_section {
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (_, body) in &refs {
            for v in &body.vertices {
                min_y = min_y.min(v.point.y);
                max_y = max_y.max(v.point.y);
            }
        }
        let center_y = if min_y.is_finite() && max_y.is_finite() {
            0.5 * (min_y + max_y)
        } else {
            0.0
        };
        Some((
            cadio_kernel::hlr::SectionPlane::xz(center_y),
            cadio_kernel::hlr::ProjectionView::Front,
        ))
    } else {
        None
    };

    let tol = cadio_model::Tolerance::default();
    let drawing = cadio_kernel::hlr::build_engineering_drawing(&refs, tb, section, tol);
    let mut overlay = cadio_exchange::pdf::DrawingGdtOverlay::default();
    overlay.front.weld_symbols =
        session.placed_weld_symbols_for_projection(&drawing.sheet.front, options.id.as_deref());
    (drawing, overlay)
}

/// Serialize the active session in memory into a browser [`DownloadPayload`] using default options.
pub fn export_session_download(
    session: &Session,
    format: WebExportFormat,
) -> Result<DownloadPayload, String> {
    export_session_download_with_options(session, format, &WebExportOptions::default())
}

/// Serialize the active session in memory into a browser [`DownloadPayload`], honoring explicit
/// export parameters (`id`, `binary`, `sheet`, `view`, `include_section`, title block overrides)
/// and preserving weld callout annotations in SVG, DXF, and PDF drawings.
pub fn export_session_download_with_options(
    session: &Session,
    format: WebExportFormat,
    options: &WebExportOptions,
) -> Result<DownloadPayload, String> {
    let stem = sanitize_filename_stem(session.name());
    let unit = session.unit();
    let tol = cadio_model::Tolerance::default();

    match format {
        WebExportFormat::Source => {
            let document = crate::session::program::save(session);
            let rs_filename = format!("{stem}.rs");
            if session.authored_rust_source().is_some()
                && let Ok(data) = serialize_lossless_rust_source(session, &document, &rs_filename)
            {
                let byte_len = data.len();
                return Ok(DownloadPayload {
                    filename: rs_filename,
                    mime: WebExportFormat::Rust.mime().to_owned(),
                    encoding: "utf8",
                    data,
                    byte_len,
                });
            }
            let data = document.to_text();
            let byte_len = data.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.cadio"),
                mime: WebExportFormat::Cadio.mime().to_owned(),
                encoding: "utf8",
                data,
                byte_len,
            })
        }
        WebExportFormat::Cadio => {
            let data = crate::session::program::save(session).to_text();
            let byte_len = data.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "utf8",
                data,
                byte_len,
            })
        }
        WebExportFormat::Rust => {
            let document = crate::session::program::save(session);
            let filename = format!("{stem}.{}", format.extension());
            let data = serialize_lossless_rust_source(session, &document, &filename)?;
            let byte_len = data.len();
            Ok(DownloadPayload {
                filename,
                mime: format.mime().to_owned(),
                encoding: "utf8",
                data,
                byte_len,
            })
        }
        WebExportFormat::Step => {
            let step_text = if let Some(id) = options.id.as_deref() {
                let targets = resolve_web_export_bodies(session, Some(id), "STEP")?;
                let target = &targets[0];
                let placed = target.placement.apply_body(target.body.as_ref());
                serialize_step_part_with_pmi(session, &target.feature.id, placed.as_ref(), unit)?
            } else {
                // Mirror native `session/builtin/step_export.rs`: resolve the full occurrence
                // graph via `links::document_parts` so nested subassembly frames and composed
                // occurrence quantities (`quantity > 1`) are preserved verbatim in STEP AP242.
                let model = crate::session::links::document_parts(session, "")?;
                if model.parts.is_empty() {
                    return Err("there is no visible body to export as STEP".to_owned());
                }
                if let [part] = model.parts.as_slice()
                    && part.member.as_slice() == std::slice::from_ref(&part.definition)
                {
                    let def = model
                        .definitions
                        .iter()
                        .find(|d| d.id == part.definition)
                        .ok_or_else(|| format!("missing body `{}`", part.definition))?;
                    let placement = crate::session::Placement::from_degrees(
                        part.placement.x,
                        part.placement.y,
                        part.placement.z,
                        part.placement.spin,
                        part.placement.tilt,
                        part.placement.roll,
                    );
                    let placed = placement.apply_body(def.body.as_ref());
                    serialize_step_part_with_pmi(session, &part.definition, placed.as_ref(), unit)?
                } else {
                    if !session.pmi_model().is_empty() {
                        return Err(
                            "assembly STEP export does not yet preserve semantic MBD/PMI \
                             annotations; pass `id` to export a single annotated part with \
                             STEP AP242 PMI"
                                .to_owned(),
                        );
                    }
                    let parts: Vec<cadio_exchange::step::StepOccurrence> = model
                        .parts
                        .into_iter()
                        .map(|p| cadio_exchange::step::StepOccurrence {
                            definition: p.definition,
                            placement: p.placement,
                            quantity: p.quantity,
                            parents: p.parents,
                        })
                        .collect();
                    let products = cadio_exchange::step::step_products(
                        session.name().to_owned(),
                        unit,
                        &parts,
                        model
                            .definitions
                            .into_iter()
                            .map(|def| (def.id, def.name, def.body)),
                    )
                    .map_err(|err| err.to_string())?;
                    cadio_exchange::step::step_nested_assembly_text(&products.assembly)
                        .map_err(|err| err.to_string())?
                }
            };
            let byte_len = step_text.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "utf8",
                data: step_text,
                byte_len,
            })
        }
        WebExportFormat::Stl => {
            let visible_bodies = resolve_web_export_bodies(session, options.id.as_deref(), "STL")?;
            let mut triangles = Vec::new();
            for placed in &visible_bodies {
                let placed_body = placed.placement.apply_body(placed.body.as_ref());
                let mut mesh = cadio_kernel::tessellate(placed_body.as_ref(), tol)
                    .map_err(|err| err.to_string())?;
                triangles.append(&mut mesh);
            }
            if options.binary == Some(true) {
                let bytes = encode_binary_stl(&triangles, unit.as_str())?;
                let byte_len = bytes.len();
                return Ok(DownloadPayload {
                    filename: format!("{stem}.{}", format.extension()),
                    mime: format.mime().to_owned(),
                    encoding: "base64",
                    data: encode_base64(&bytes),
                    byte_len,
                });
            }
            let stl_text = cadio_exchange::stl::write_triangles(&triangles, unit.as_str());
            let byte_len = stl_text.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "utf8",
                data: stl_text,
                byte_len,
            })
        }
        WebExportFormat::ThreeMf => {
            let visible_bodies = resolve_web_export_bodies(session, options.id.as_deref(), "3MF")?;
            let scene = prepare_web_closed_export_scene(session, &visible_bodies, tol)?;
            let objects: Vec<cadio_exchange::ThreeMfObject<'_>> = scene
                .meshes
                .into_iter()
                .map(|entry| cadio_exchange::ThreeMfObject {
                    id: entry.object_id,
                    body: entry.body,
                    color_srgb: entry.color_srgb,
                    mesh: Some(entry.mesh),
                })
                .collect();
            let items: Vec<cadio_exchange::ThreeMfItem> = scene
                .placements
                .into_iter()
                .map(|(object_index, _, placement)| cadio_exchange::ThreeMfItem {
                    object_index,
                    placement,
                })
                .collect();
            let bytes = cadio_exchange::write_3mf_bytes(&objects, &items, unit, tol)
                .map_err(|err| err.to_string())?;
            let byte_len = bytes.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "base64",
                data: encode_base64(&bytes),
                byte_len,
            })
        }
        WebExportFormat::Glb => {
            let visible_bodies = resolve_web_export_bodies(session, options.id.as_deref(), "GLB")?;
            let scene = prepare_web_closed_export_scene(session, &visible_bodies, tol)?;
            let mesh_objects: Vec<cadio_exchange::GltfMeshObject> = scene
                .meshes
                .into_iter()
                .map(|entry| cadio_exchange::GltfMeshObject {
                    name: entry.object_id,
                    triangles: entry.mesh,
                    material: 0,
                })
                .collect();
            let nodes: Vec<cadio_exchange::GltfNode> = scene
                .placements
                .into_iter()
                .map(|(mesh, name, placement)| cadio_exchange::GltfNode {
                    name,
                    mesh,
                    placement,
                })
                .collect();
            let materials = [cadio_exchange::GltfMaterial::default()];
            if options.binary == Some(false) {
                let text =
                    cadio_exchange::gltf::write_gltf_json(&mesh_objects, &nodes, &materials, unit)
                        .map_err(|err| err.to_string())?;
                let byte_len = text.len();
                return Ok(DownloadPayload {
                    filename: format!("{stem}.gltf"),
                    mime: "model/gltf+json;charset=utf-8".to_owned(),
                    encoding: "utf8",
                    data: text,
                    byte_len,
                });
            }
            let bytes = cadio_exchange::write_glb_bytes(&mesh_objects, &nodes, &materials, unit)
                .map_err(|err| err.to_string())?;
            let byte_len = bytes.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "base64",
                data: encode_base64(&bytes),
                byte_len,
            })
        }
        WebExportFormat::Dxf => {
            let targets = resolve_web_export_bodies(session, options.id.as_deref(), "DXF")?;
            let dxf = if options.sheet == Some(true) {
                let placed: Vec<(String, std::borrow::Cow<'_, cadio_model::Body>)> = targets
                    .iter()
                    .map(|t| {
                        (
                            t.feature.id.clone(),
                            t.placement.apply_body(t.body.as_ref()),
                        )
                    })
                    .collect();
                let refs: Vec<(&str, &cadio_model::Body)> = placed
                    .iter()
                    .map(|(id, body)| (id.as_str(), body.as_ref()))
                    .collect();
                let sheet_hlr = cadio_kernel::hlr::orthographic_sheet(&refs, tol);
                cadio_exchange::dxf::dxf_sheet_text(&sheet_hlr, unit)
            } else if let Some(view_name) = options.view.as_deref() {
                let view = parse_projection_view(view_name)?;
                let placed: Vec<(String, std::borrow::Cow<'_, cadio_model::Body>)> = targets
                    .iter()
                    .map(|t| {
                        (
                            t.feature.id.clone(),
                            t.placement.apply_body(t.body.as_ref()),
                        )
                    })
                    .collect();
                let refs: Vec<(&str, &cadio_model::Body)> = placed
                    .iter()
                    .map(|(id, body)| (id.as_str(), body.as_ref()))
                    .collect();
                let proj = if refs.len() == 1 && options.id.is_some() {
                    cadio_kernel::hlr::project_body(refs[0].1, refs[0].0, view, tol)
                } else {
                    cadio_kernel::hlr::project_scene(&refs, view, tol)
                };
                cadio_exchange::dxf::dxf_projection_text(&proj, unit)
            } else {
                let (drawing, overlay) = build_web_engineering_drawing(session, &targets, options);
                cadio_exchange::dxf::dxf_engineering_drawing_annotated_text(
                    &drawing, &overlay, unit,
                )
            };
            let byte_len = dxf.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "utf8",
                data: dxf,
                byte_len,
            })
        }
        WebExportFormat::Svg => {
            let targets = resolve_web_export_bodies(session, options.id.as_deref(), "SVG")?;
            let placed: Vec<(String, std::borrow::Cow<'_, cadio_model::Body>)> = targets
                .iter()
                .map(|t| {
                    (
                        t.feature.id.clone(),
                        t.placement.apply_body(t.body.as_ref()),
                    )
                })
                .collect();
            let refs: Vec<(&str, &cadio_model::Body)> = placed
                .iter()
                .map(|(id, body)| (id.as_str(), body.as_ref()))
                .collect();
            let svg = if let Some(view_name) = options.view.as_deref()
                && options.sheet != Some(true)
            {
                let view = parse_projection_view(view_name)?;
                let proj = if refs.len() == 1 && options.id.is_some() {
                    cadio_kernel::hlr::project_body(refs[0].1, refs[0].0, view, tol)
                } else {
                    cadio_kernel::hlr::project_scene(&refs, view, tol)
                };
                let welds =
                    session.placed_weld_symbols_for_projection(&proj, options.id.as_deref());
                cadio_exchange::svg_projection_with_welds(&proj, &welds, unit)
            } else {
                let sheet_hlr = cadio_kernel::hlr::orthographic_sheet(&refs, tol);
                let welds = session
                    .placed_weld_symbols_for_projection(&sheet_hlr.front, options.id.as_deref());
                cadio_exchange::svg_sheet_with_welds(&sheet_hlr, session.name(), &welds, unit)
            };
            let byte_len = svg.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "utf8",
                data: svg,
                byte_len,
            })
        }
        WebExportFormat::Pdf => {
            let targets = resolve_web_export_bodies(session, options.id.as_deref(), "PDF")?;
            let (drawing, overlay) = build_web_engineering_drawing(session, &targets, options);
            let bytes = cadio_exchange::pdf_drawing_annotated_bytes(&drawing, &overlay, unit)
                .map_err(|err| err.to_string())?;
            let byte_len = bytes.len();
            Ok(DownloadPayload {
                filename: format!("{stem}.{}", format.extension()),
                mime: format.mime().to_owned(),
                encoding: "base64",
                data: encode_base64(&bytes),
                byte_len,
            })
        }
    }
}

/// Serialize an authored production drawing sheet (`doc.export_drawing_sheet`) into an in-memory
/// browser [`DownloadPayload`] (`dxf`, `svg`, or `pdf`) without requiring a local filesystem path.
pub fn export_drawing_sheet_download(
    session: &Session,
    sheet_name: &str,
    path_or_format: &str,
    laid_out: bool,
) -> Result<DownloadPayload, crate::session::CommandError> {
    let trimmed_sheet = sheet_name.trim();
    let trimmed_target = path_or_format.trim();
    let target_path = std::path::Path::new(trimmed_target);
    let ext = target_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| trimmed_target.to_ascii_lowercase());
    let (bytes, _) = session.serialize_drawing_sheet_bytes(trimmed_sheet, &ext, laid_out)?;
    let stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| {
            !s.is_empty() && !matches!(s.to_ascii_lowercase().as_str(), "dxf" | "svg" | "pdf")
        })
        .map(sanitize_filename_stem)
        .unwrap_or_else(|| sanitize_filename_stem(trimmed_sheet));
    let byte_len = bytes.len();
    match ext.as_str() {
        "dxf" => Ok(DownloadPayload {
            filename: format!("{stem}.dxf"),
            mime: WebExportFormat::Dxf.mime().to_owned(),
            encoding: "utf8",
            data: String::from_utf8_lossy(&bytes).into_owned(),
            byte_len,
        }),
        "svg" => Ok(DownloadPayload {
            filename: format!("{stem}.svg"),
            mime: WebExportFormat::Svg.mime().to_owned(),
            encoding: "utf8",
            data: String::from_utf8_lossy(&bytes).into_owned(),
            byte_len,
        }),
        "pdf" => Ok(DownloadPayload {
            filename: format!("{stem}.pdf"),
            mime: WebExportFormat::Pdf.mime().to_owned(),
            encoding: "base64",
            data: encode_base64(&bytes),
            byte_len,
        }),
        other => Err(crate::session::CommandError::Refused(format!(
            "`{other}` is not a drawing format this writes: name a `.dxf`, `.svg` or `.pdf` file"
        ))),
    }
}

/// Route a visible UI export command (`doc.export_step`, `doc.export_stl`, `doc.export_3mf`,
/// `doc.export_gltf`, `doc.export_dxf`, `doc.export_svg`, `doc.export_pdf`,
/// `doc.export_drawing_sheet`) to in-memory browser download serialization instead of attempting
/// filesystem writes on `wasm32`.
///
/// Returns `None` for non-export commands so normal command dispatch continues unchanged.
pub fn try_web_export_command(
    workbench: &mut state::Workbench,
    command_id: &str,
    params: &Value,
) -> Option<Result<DownloadPayload, crate::session::CommandError>> {
    if command_id == cadio_model::commands::EXPORT_DRAWING_SHEET {
        let sheet = match params.get("sheet").and_then(Value::as_str) {
            Some(name) if !name.trim().is_empty() => name,
            _ => {
                let message =
                    "doc.export_drawing_sheet requires a non-empty `sheet` name".to_owned();
                workbench.status = message.clone();
                return Some(Err(crate::session::CommandError::Refused(message)));
            }
        };
        let path_or_fmt = params
            .get("path")
            .and_then(Value::as_str)
            .or_else(|| params.get("format").and_then(Value::as_str))
            .unwrap_or("pdf");
        let laid_out = params
            .get("laid_out")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        return match export_drawing_sheet_download(
            workbench.session(),
            sheet,
            path_or_fmt,
            laid_out,
        ) {
            Ok(payload) => {
                workbench.status =
                    format!("Exported {} ({} B)", payload.filename, payload.byte_len);
                Some(Ok(payload))
            }
            Err(error) => {
                workbench.status = error.to_string();
                Some(Err(error))
            }
        };
    }
    let format = WebExportFormat::from_command(command_id)?;
    let options = match WebExportOptions::from_params(params) {
        Ok(options) => options,
        Err(message) => {
            workbench.status = message.clone();
            return Some(Err(crate::session::CommandError::Refused(message)));
        }
    };
    match export_session_download_with_options(workbench.session(), format, &options) {
        Ok(payload) => {
            workbench.status = format!("Exported {} ({} B)", payload.filename, payload.byte_len);
            Some(Ok(payload))
        }
        Err(message) => {
            workbench.status = message.clone();
            Some(Err(crate::session::CommandError::Refused(message)))
        }
    }
}

/// Apply an inbound host event from the browser page (`cadio.open_example`, `cadio.open_share`,
/// `cadio.open_text`, `cadio.export`, `cadio.theme`) to `workbench`. Returns an optional download
/// payload to emit.
pub fn handle_web_host_event(
    workbench: &mut state::Workbench,
    event: &str,
    payload: &Value,
) -> Result<Option<DownloadPayload>, String> {
    match event {
        "cadio.open_example" => {
            let id = payload
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("motor_plate");
            let overrides = share_open::parse_example_params_json(payload.get("params"))?;
            open_example_with_params(workbench, id, &overrides)?;
            Ok(None)
        }
        "cadio.open_share" => {
            let token = payload
                .get("token")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    "cadio.open_share payload requires a string `token` field".to_owned()
                })?;
            open_share_token(workbench, token)?;
            Ok(None)
        }
        "cadio.open_text" => {
            let filename = payload
                .get("filename")
                .and_then(Value::as_str)
                .unwrap_or("document.cadio");
            let text = payload.get("text").and_then(Value::as_str).ok_or_else(|| {
                "cadio.open_text payload requires a string `text` field".to_owned()
            })?;
            open_in_memory_text(workbench, filename, text)?;
            Ok(None)
        }
        "cadio.export" => {
            let raw = payload
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("cadio");
            let format = WebExportFormat::parse(raw)
                .ok_or_else(|| format!("unsupported web export format `{raw}`"))?;
            let options = WebExportOptions::from_params(payload)?;
            let download =
                export_session_download_with_options(workbench.session(), format, &options)?;
            workbench.status = format!("Exported {} ({} B)", download.filename, download.byte_len);
            Ok(Some(download))
        }
        "cadio.theme" => {
            if let Some(dark) = payload.get("dark").and_then(Value::as_bool) {
                workbench.follow_system = false;
                workbench.dark = dark;
            }
            Ok(None)
        }
        other => Err(format!("unrecognized web host event `{other}`")),
    }
}

/// Root NSH component mounted by `nsh-platform-web` in the browser.
#[component]
pub fn WebWorkbenchRoot(_props: (), _cx: Scope<NoEvent>) -> impl IntoElement {
    nsh_ui_sdk::provide_layer_stack();
    let bridge = nsh_ui_sdk::use_live_agent_bridge().with_actor(super::cadio_agent_actor());
    let mut workbench = state::Workbench::at_start();
    workbench.attach_sdk_bridge(bridge);
    workbench.follow_system = true;
    workbench.system_dark = nsh_core::element::dark();
    workbench.dark = workbench.system_dark;

    let state = Rc::new(RefCell::new(workbench));
    let changed = signal(0_u64);

    for event_name in [
        "cadio.open_example",
        "cadio.open_share",
        "cadio.open_text",
        "cadio.export",
        "cadio.theme",
    ] {
        let state = state.clone();
        on_host_event(event_name, move |payload| {
            let outcome = {
                let mut wb = state.borrow_mut();
                handle_web_host_event(&mut wb, event_name, payload)
            };
            match outcome {
                Ok(Some(download)) => emit_download(&download),
                Ok(None) => {}
                Err(error) => {
                    if matches!(event_name, "cadio.open_share" | "cadio.open_example") {
                        emit_share_error("Could not open shared model link", &error);
                    }
                    state.borrow_mut().status = error;
                }
            }
            changed.update(|v| *v = v.wrapping_add(1));
        });
    }

    host_post(
        "cadio.ready",
        json!({
            "examples": WEB_EXAMPLES.iter().map(|e| json!({
                "id": e.id,
                "title": e.title,
                "format": e.format.badge(),
            })).collect::<Vec<_>>(),
        }),
    );

    super::native_workbench(state, changed)
}

/// Build the NSH `Root` descriptor for Cadio's browser WebAssembly host.
pub fn web_root() -> nsh_core::element::Root {
    nsh_core::element::Root::new::<WebWorkbenchRoot>(|| ())
        .tokens(crate::theme::nsh::default_tokens())
        .app_id("systems.thinksmart.cadio")
        .capabilities_json(
            r#"{"clipboard":true,"host":["cadio.download","cadio.request_open","cadio.share_link","cadio.share_error","cadio.ready"]}"#,
        )
}

/// Register Cadio's pure-Rust [`web_root`] with `nsh-platform-web`.
///
/// Cadio is a pure-Rust NSH application (no TSX/JS component lookup by name), so passing an empty
/// UI-set list avoids retaining the full `nsh_base::registry()` dispatch table (emoji picker,
/// terminal emulator, rich-text/HTML editor, plotting, data table) inside `cadio_app.wasm`.
#[cfg(all(feature = "nsh-web", target_arch = "wasm32"))]
pub fn register_web_app() {
    nsh_platform_web::set_ui_sets(Vec::new());
    nsh_platform_web::set_root(web_root);
}

#[cfg(all(feature = "nsh-web", target_arch = "wasm32"))]
nsh_platform_web::rust_app!(Vec::new(), web_root());

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
