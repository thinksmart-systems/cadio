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

/// Serialize the active session in memory into a browser [`DownloadPayload`].
pub fn export_session_download(
    session: &Session,
    format: WebExportFormat,
) -> Result<DownloadPayload, String> {
    let stem = sanitize_filename_stem(session.name());
    let unit = session.unit();
    let tol = cadio_model::Tolerance::default();

    // Resolve leaf bodies and composed world placements across arbitrary nested occurrence chains
    // (matching `Session::drawing_scene` / `Session::viewport_bodies`).
    let visible_bodies: Vec<crate::session::links::PlacedBody<'_>> = session
        .computed_features()
        .iter()
        .filter(|feature| !feature.suppressed && !feature.hidden)
        .filter_map(|feature| crate::session::links::placed_body(session, feature, |f| f.placement))
        .collect();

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
            if visible_bodies.is_empty() {
                return Err("there is no visible body to export as STEP".to_owned());
            }
            let step_text = if visible_bodies.len() == 1
                && visible_bodies[0].placement == crate::session::Placement::default()
                && visible_bodies[0].feature.occurrence().is_none()
            {
                cadio_exchange::step_text(visible_bodies[0].body.as_ref(), unit)
                    .map_err(|err| err.to_string())?
            } else {
                let parts: Vec<cadio_exchange::StepPartSpec> = visible_bodies
                    .iter()
                    .map(|placed| cadio_exchange::StepPartSpec {
                        name: placed.feature.name.clone(),
                        body: (**placed.body).clone(),
                        color_rgb: None,
                        placements: vec![placed.placement.to_occurrence_placement()],
                    })
                    .collect();
                let assembly = cadio_exchange::StepExportAssembly {
                    name: session.name().to_owned(),
                    unit,
                    parts,
                };
                cadio_exchange::step_assembly_text(&assembly).map_err(|err| err.to_string())?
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
            if visible_bodies.is_empty() {
                return Err("there is no visible body to export as STL".to_owned());
            }
            let mut triangles = Vec::new();
            for placed in &visible_bodies {
                let placed_body = placed.placement.apply_body(placed.body.as_ref());
                let mut mesh = cadio_kernel::tessellate(placed_body.as_ref(), tol)
                    .map_err(|err| err.to_string())?;
                triangles.append(&mut mesh);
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
            if visible_bodies.is_empty() {
                return Err("there is no visible body to export as 3MF".to_owned());
            }
            let mut meshes = Vec::with_capacity(visible_bodies.len());
            for placed in &visible_bodies {
                let mesh = cadio_kernel::tessellate(placed.body.as_ref(), tol)
                    .map_err(|err| err.to_string())?;
                meshes.push(mesh);
            }
            let objects: Vec<cadio_exchange::ThreeMfObject<'_>> = visible_bodies
                .iter()
                .zip(meshes)
                .map(|(placed, mesh)| cadio_exchange::ThreeMfObject {
                    id: placed.feature.id.clone(),
                    body: placed.body.as_ref(),
                    color_srgb: None,
                    mesh: Some(mesh),
                })
                .collect();
            let items: Vec<cadio_exchange::ThreeMfItem> = visible_bodies
                .iter()
                .enumerate()
                .map(|(object_index, placed)| cadio_exchange::ThreeMfItem {
                    object_index,
                    placement: placed.placement.to_occurrence_placement(),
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
            if visible_bodies.is_empty() {
                return Err("there is no visible body to export as GLB".to_owned());
            }
            let mut mesh_objects = Vec::with_capacity(visible_bodies.len());
            let mut nodes = Vec::with_capacity(visible_bodies.len());
            for (index, placed) in visible_bodies.iter().enumerate() {
                let triangles = cadio_kernel::tessellate(placed.body.as_ref(), tol)
                    .map_err(|err| err.to_string())?;
                mesh_objects.push(cadio_exchange::GltfMeshObject {
                    name: placed.feature.id.clone(),
                    triangles,
                    material: 0,
                });
                nodes.push(cadio_exchange::GltfNode {
                    name: placed.feature.name.clone(),
                    mesh: index,
                    placement: placed.placement.to_occurrence_placement(),
                });
            }
            let materials = [cadio_exchange::GltfMaterial::default()];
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
            if visible_bodies.is_empty() {
                return Err("there is no visible body to export as DXF".to_owned());
            }
            let mut drawing_view = crate::drawing::DrawingViewState::new();
            let drawing = drawing_view.drawing_for_session(session);
            let dxf = cadio_exchange::dxf::dxf_engineering_drawing_text(drawing, unit);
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
            if visible_bodies.is_empty() {
                return Err("there is no visible body to export as SVG".to_owned());
            }
            let mut drawing_view = crate::drawing::DrawingViewState::new();
            let drawing = drawing_view.drawing_for_session(session);
            let svg = cadio_exchange::svg_engineering_drawing(drawing, unit);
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
            if visible_bodies.is_empty() {
                return Err("there is no visible body to export as PDF".to_owned());
            }
            let mut drawing_view = crate::drawing::DrawingViewState::new();
            let drawing = drawing_view.drawing_for_session(session);
            let bytes =
                cadio_exchange::pdf_drawing_bytes(drawing, unit).map_err(|err| err.to_string())?;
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

/// Route a visible UI export command (`doc.export_step`, `doc.export_stl`, `doc.export_3mf`,
/// `doc.export_gltf`, `doc.export_dxf`, `doc.export_svg`, `doc.export_pdf`) to in-memory
/// browser download serialization instead of attempting filesystem writes on `wasm32`.
///
/// Returns `None` for non-export commands so normal command dispatch continues unchanged.
pub fn try_web_export_command(
    workbench: &mut state::Workbench,
    command_id: &str,
    _params: &Value,
) -> Option<Result<DownloadPayload, crate::session::CommandError>> {
    let format = WebExportFormat::from_command(command_id)?;
    match export_session_download(workbench.session(), format) {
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

/// Apply an inbound host event from the browser page (`cadio.open_example`, `cadio.open_text`,
/// `cadio.export`, `cadio.theme`) to `workbench`. Returns an optional download payload to emit.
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
            open_embedded_example(workbench, id)?;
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
            let download = export_session_download(workbench.session(), format)?;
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
            r#"{"clipboard":true,"host":["cadio.download","cadio.request_open","cadio.ready"]}"#,
        )
}

/// Register Cadio's pure-Rust UI sets and [`web_root`] with `nsh-platform-web`.
#[cfg(all(feature = "nsh-web", target_arch = "wasm32"))]
pub fn register_web_app() {
    nsh_platform_web::set_ui_sets(vec![nsh_base::registry()]);
    nsh_platform_web::set_root(web_root);
}

#[cfg(all(feature = "nsh-web", target_arch = "wasm32"))]
nsh_platform_web::rust_app!(vec![nsh_base::registry()], web_root());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_nsh::state::Workbench;

    #[test]
    fn embedded_examples_load_motor_plate_and_two_plates_without_disk() {
        let mut wb = Workbench::at_start();
        let title = open_embedded_example(&mut wb, "motor_plate").expect("load motor_plate");
        assert_eq!(title, "Motor plate");
        assert!(!wb.start);
        assert_eq!(wb.session().features().len(), 1);
        assert!(
            wb.session()
                .computed_features()
                .iter()
                .any(|f| f.body.is_some()),
            "embedded motor_plate must materialize its drilled plate body"
        );
        assert_eq!(wb.session().evaluated_parameters().get("bore"), Some(&21.0));

        let mut step_wb = Workbench::at_start();
        let step_title =
            open_embedded_example(&mut step_wb, "two_plates").expect("load two_plates");
        assert_eq!(step_title, "Two plates");
        assert!(!step_wb.start);
        assert!(
            step_wb
                .session()
                .computed_features()
                .iter()
                .any(|f| f.body.is_some()),
            "embedded STEP assembly must materialize visible bodies"
        );
    }

    #[test]
    fn in_memory_exports_serialize_cadio_step_stl_3mf_glb_and_svg() {
        let mut wb = Workbench::at_start();
        open_embedded_example(&mut wb, "motor_plate").expect("load motor_plate");

        let cadio = export_session_download(wb.session(), WebExportFormat::Cadio).expect("cadio");
        assert_eq!(cadio.encoding, "utf8");
        assert!(cadio.filename.ends_with(".cadio"));
        assert!(cadio.data.contains("# cadio-document"));

        let step = export_session_download(wb.session(), WebExportFormat::Step).expect("step");
        assert_eq!(step.encoding, "utf8");
        assert!(step.filename.ends_with(".step"));
        assert!(step.data.contains("ISO-10303-21;"));

        let stl = export_session_download(wb.session(), WebExportFormat::Stl).expect("stl");
        assert_eq!(stl.encoding, "utf8");
        assert!(stl.filename.ends_with(".stl"));
        assert!(stl.data.contains("facet normal"));

        let threemf = export_session_download(wb.session(), WebExportFormat::ThreeMf).expect("3mf");
        assert_eq!(threemf.encoding, "base64");
        assert!(threemf.filename.ends_with(".3mf"));
        let decoded_3mf = crate::agent::decode_base64(&threemf.data).expect("valid 3mf base64");
        assert_eq!(decoded_3mf.len(), threemf.byte_len);
        assert!(decoded_3mf.starts_with(b"PK\x03\x04"));

        let glb = export_session_download(wb.session(), WebExportFormat::Glb).expect("glb");
        assert_eq!(glb.encoding, "base64");
        assert!(glb.filename.ends_with(".glb"));
        let decoded_glb = crate::agent::decode_base64(&glb.data).expect("valid glb base64");
        assert_eq!(decoded_glb.len(), glb.byte_len);
        assert!(decoded_glb.starts_with(b"glTF"));

        let svg = export_session_download(wb.session(), WebExportFormat::Svg).expect("svg");
        assert_eq!(svg.encoding, "utf8");
        assert!(svg.filename.ends_with(".svg"));
        assert!(svg.data.contains("<svg"));

        let dxf = export_session_download(wb.session(), WebExportFormat::Dxf).expect("dxf");
        assert_eq!(dxf.encoding, "utf8");
        assert!(dxf.filename.ends_with(".dxf"));
        assert!(dxf.data.contains("SECTION"));

        let pdf = export_session_download(wb.session(), WebExportFormat::Pdf).expect("pdf");
        assert_eq!(pdf.encoding, "base64");
        assert!(pdf.filename.ends_with(".pdf"));
        let decoded_pdf = crate::agent::decode_base64(&pdf.data).expect("valid pdf base64");
        assert_eq!(decoded_pdf.len(), pdf.byte_len);
        assert!(decoded_pdf.starts_with(b"%PDF-"));
    }

    #[test]
    fn in_memory_step_part_and_assembly_imports_survive_cadio_download_replay_and_edits() {
        // 1. Standalone STEP solid: import in memory, add a follow-up edit, download `.cadio`,
        //    and replay into a brand-new workbench with zero filesystem access.
        let mut seed = Workbench::at_start();
        open_embedded_example(&mut seed, "motor_plate").expect("seed motor_plate");
        let single_step =
            export_session_download(seed.session(), WebExportFormat::Step).expect("export step");

        let mut wb = Workbench::at_start();
        open_in_memory_text(&mut wb, "uploaded_part.step", &single_step.data)
            .expect("open standalone STEP from memory");
        assert_eq!(wb.session().features().len(), 1);
        let imported_id = wb.session().features()[0].id.clone();
        wb.call("doc.place", json!({ "id": imported_id, "x": 12.0 }))
            .expect("place imported STEP feature");

        let downloaded_cadio =
            export_session_download(wb.session(), WebExportFormat::Cadio).expect("save .cadio");
        assert!(
            downloaded_cadio.data.contains("doc.import_step"),
            "downloaded .cadio must record the in-memory STEP import"
        );
        assert!(
            downloaded_cadio.data.contains("doc.place"),
            "downloaded .cadio must retain subsequent edits referencing the imported feature"
        );

        let mut replayed = Workbench::at_start();
        open_in_memory_text(&mut replayed, "uploaded_part.cadio", &downloaded_cadio.data)
            .expect("replay .cadio containing in-memory STEP part without disk");
        assert_eq!(replayed.session().features().len(), 1);
        let replayed_feat = &replayed.session().computed_features()[0];
        assert!(
            replayed_feat.body.is_some(),
            "replayed in-memory STEP part must materialize geometry"
        );
        assert!(
            (replayed_feat.placement.x - 12.0).abs() < 1e-4,
            "follow-up edit on imported STEP part must replay cleanly"
        );

        // 2. Multi-part STEP assembly (`two_plates`): download `.cadio` and replay without disk.
        let mut asm_wb = Workbench::at_start();
        open_embedded_example(&mut asm_wb, "two_plates").expect("open two_plates assembly");
        let asm_visible_before = asm_wb
            .session()
            .computed_features()
            .iter()
            .filter(|f| !f.hidden && !f.suppressed && f.body.is_some())
            .count();
        assert!(asm_visible_before >= 2);
        let asm_cadio = export_session_download(asm_wb.session(), WebExportFormat::Cadio)
            .expect("save assembly .cadio");
        assert!(asm_cadio.data.contains("doc.import_assembly"));

        let mut asm_replayed = Workbench::at_start();
        open_in_memory_text(&mut asm_replayed, "two_plates.cadio", &asm_cadio.data)
            .expect("replay .cadio containing in-memory STEP assembly without disk");
        let asm_visible_after = asm_replayed
            .session()
            .computed_features()
            .iter()
            .filter(|f| !f.hidden && !f.suppressed && f.body.is_some())
            .count();
        assert_eq!(asm_visible_after, asm_visible_before);
    }

    #[test]
    fn opening_browser_step_or_example_preserves_edited_active_tab_and_undo_history() {
        let mut wb = Workbench::new();
        wb.call(
            "doc.create_body",
            json!({ "width": 30.0, "height": 20.0, "above": 5.0, "below": 5.0, "name": "KeepMe" }),
        )
        .expect("create edited body");
        wb.call("doc.place", json!({ "id": "f1", "x": 5.0 }))
            .expect("add undoable edit");
        let original_tab_count = wb.tabs().tabs.len();
        let original_undo = wb.session().undo_depth();
        assert_eq!(original_tab_count, 1);
        assert!(original_undo >= 2);

        // Opening an invalid STEP payload must refuse cleanly without touching the active tab or
        // leaking a blank tab.
        assert!(open_in_memory_text(&mut wb, "broken.step", "not valid step").is_err());
        assert_eq!(wb.tabs().tabs.len(), 1);
        assert_eq!(wb.session().features()[0].name, "KeepMe");
        assert_eq!(wb.session().undo_depth(), original_undo);

        // Opening a valid browser STEP assembly opens a new tab and keeps tab 0 + its undo intact.
        open_embedded_example(&mut wb, "two_plates").expect("open two_plates in new tab");
        assert_eq!(wb.tabs().tabs.len(), 2);
        assert_eq!(wb.tabs().active, 1);

        // Opening a `.cadio` example also opens a new tab instead of clobbering the active tab.
        open_embedded_example(&mut wb, "motor_plate").expect("open motor_plate in new tab");
        assert_eq!(wb.tabs().tabs.len(), 3);
        assert_eq!(wb.tabs().active, 2);

        // Switching back to tab 0 proves the edited document and its undo history survived intact.
        wb.call("ui.switch_tab", json!({ "index": 0 }))
            .expect("switch back to tab 0");
        assert_eq!(wb.session().features().len(), 1);
        assert_eq!(wb.session().features()[0].name, "KeepMe");
        assert_eq!(wb.session().undo_depth(), original_undo);
    }

    #[test]
    fn visible_export_menu_items_route_to_in_memory_browser_downloads() {
        let mut wb = Workbench::at_start();
        open_embedded_example(&mut wb, "motor_plate").expect("load motor_plate");

        // Every visible Export menu item in the Focus top bar + glTF must map to an in-memory
        // browser download payload with valid format signatures.
        for &cmd in crate::ribbon::EXPORT_MENU_ITEMS
            .iter()
            .chain(std::iter::once(&"doc.export_gltf"))
        {
            let payload = try_web_export_command(&mut wb, cmd, &json!({}))
                .unwrap_or_else(|| panic!("expected web download route for {cmd}"))
                .unwrap_or_else(|err| panic!("web export failed for {cmd}: {err}"));
            assert!(payload.byte_len > 0, "{cmd} emitted empty payload");
            assert!(
                wb.status.contains(&payload.filename),
                "status should report exported filename for {cmd}"
            );
        }

        // Non-export commands must not be intercepted.
        assert!(try_web_export_command(&mut wb, "doc.create_body", &json!({})).is_none());

        // Empty documents refuse export cleanly and populate workbench.status.
        let mut empty = Workbench::new();
        let err = try_web_export_command(&mut empty, "doc.export_step", &json!({}))
            .expect("intercept doc.export_step")
            .expect_err("empty document cannot export STEP");
        assert!(err.to_string().contains("no visible body"));
        assert!(empty.status.contains("no visible body"));
    }

    #[test]
    fn host_events_dispatch_examples_in_memory_rust_dsl_exports_and_theme() {
        let mut wb = Workbench::at_start();

        assert!(
            handle_web_host_event(&mut wb, "cadio.open_example", &json!({ "id": "l_bracket" }))
                .expect("open l_bracket")
                .is_none()
        );
        assert!(!wb.start);

        let dl = handle_web_host_event(&mut wb, "cadio.export", &json!({ "format": "step" }))
            .expect("export step")
            .expect("download payload");
        assert!(dl.filename.ends_with(".step"));
        assert!(dl.data.contains("ISO-10303-21;"));

        let rust_dsl = "\
use cadio_design::prelude::*;

pub fn bracket() -> Part {
    Part::new(\"bracket\")
        .box_(\"body\", 20.0.mm(), 10.0.mm(), 5.0.mm(), 5.0.mm())
}
";
        handle_web_host_event(
            &mut wb,
            "cadio.open_text",
            &json!({ "filename": "bracket.rs", "text": rust_dsl }),
        )
        .expect("open rust dsl");
        let saved_rs =
            handle_web_host_event(&mut wb, "cadio.export", &json!({ "format": "source" }))
                .expect("export unmodified rust source")
                .expect("download payload");
        assert!(saved_rs.filename.ends_with(".rs"));
        assert!(saved_rs.data.contains("Part::new(\"bracket\")"));

        let saved_cadio =
            handle_web_host_event(&mut wb, "cadio.export", &json!({ "format": "cadio" }))
                .expect("explicit cadio export always emits .cadio")
                .expect("download payload");
        assert!(saved_cadio.filename.ends_with(".cadio"));
        assert!(saved_cadio.data.contains("# cadio-document"));

        handle_web_host_event(&mut wb, "cadio.theme", &json!({ "dark": false }))
            .expect("switch to light theme");
        assert!(!wb.dark);
        assert!(!wb.follow_system);
    }

    #[test]
    fn rust_backed_session_download_preserves_ui_material_edits_and_refuses_lossy_rs() {
        let rust_dsl = "\
use cadio_design::prelude::*;

pub fn bracket() -> Part {
    Part::new(\"bracket\")
        .box_(\"body\", 20.0.mm(), 10.0.mm(), 5.0.mm(), 5.0.mm())
}
";
        let mut wb = Workbench::at_start();
        open_in_memory_text(&mut wb, "bracket.rs", rust_dsl).expect("open rust dsl");
        let body_id = wb.session().features()[0].id.clone();

        // Assign a per-body material through the UI command (`view.material`), which keeps
        // `authored_rust_source` populated even though the source no longer reflects the edit.
        wb.call(
            "view.material",
            json!({ "entity": body_id, "material": "Copper" }),
        )
        .expect("assign Copper material to body");
        assert!(wb.session().authored_rust_source().is_some());

        // Explicit `.rs` export must refuse the lossy save (matching native `doc.save`).
        let rs_err = export_session_download(wb.session(), WebExportFormat::Rust)
            .expect_err("lossy .rs export must be refused after UI material edit");
        assert!(rs_err.contains("material edits"));

        // Auto-save (`Source`) and explicit `Cadio` must both fall back to / emit the complete
        // `.cadio` document preserving the material assignment across reload.
        for format in [WebExportFormat::Source, WebExportFormat::Cadio] {
            let dl = export_session_download(wb.session(), format).expect("lossless .cadio");
            assert!(dl.filename.ends_with(".cadio"));
            assert!(dl.data.contains("# cadio-document"));
            let mut reloaded = Workbench::at_start();
            open_in_memory_text(&mut reloaded, &dl.filename, &dl.data)
                .expect("reload saved .cadio");
            assert_eq!(
                reloaded
                    .session()
                    .entity_materials()
                    .get(&body_id)
                    .map(String::as_str),
                Some("copper")
            );
        }
    }

    #[test]
    fn nested_occurrence_exports_resolve_leaf_geometry_and_composed_placement() {
        let mut wb = Workbench::new();
        wb.call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0, "name": "Leaf" }),
        )
        .expect("create leaf body");
        let leaf_id = wb.session().features()[0].id.clone();

        // Place first-level occurrence `occ1` of `leaf` at x=30 (which hides `leaf`).
        wb.call(
            "doc.occurrence",
            json!({ "definition": leaf_id, "x": 30.0 }),
        )
        .expect("create first occurrence");
        let occ1_id = wb.session().features()[1].id.clone();

        // Place nested occurrence `occ2` referencing `occ1` at x=40 (which hides `occ1`),
        // leaving ONLY the nested occurrence visible with `body == None` and composed x=70.
        wb.call(
            "doc.occurrence",
            json!({ "definition": occ1_id, "x": 40.0 }),
        )
        .expect("create nested occurrence");
        let occ2 = &wb.session().computed_features()[2];
        assert!(!occ2.hidden);
        assert!(
            occ2.body.is_none(),
            "nested occurrence must have body == None to exercise occurrence resolution"
        );

        for format in [
            WebExportFormat::Step,
            WebExportFormat::Stl,
            WebExportFormat::ThreeMf,
            WebExportFormat::Glb,
            WebExportFormat::Dxf,
            WebExportFormat::Svg,
            WebExportFormat::Pdf,
        ] {
            let dl = export_session_download(wb.session(), format).unwrap_or_else(|err| {
                panic!("nested occurrence export failed for {format:?}: {err}")
            });
            assert!(dl.byte_len > 0);
            if format == WebExportFormat::Stl {
                // Leaf box spans x in [-10, 10]; composed translation (30 + 40 = 70) shifts vertices
                // into [60, 80].
                let max_x = dl
                    .data
                    .lines()
                    .filter_map(|line| {
                        let rest = line.trim().strip_prefix("vertex ")?;
                        rest.split_whitespace().next()?.parse::<f64>().ok()
                    })
                    .fold(f64::NEG_INFINITY, f64::max);
                assert!(
                    (max_x - 80.0).abs() < 1e-3,
                    "expected composed world max_x ~ 80.0 for nested occurrence, got {max_x}"
                );
            }
        }
    }
}
