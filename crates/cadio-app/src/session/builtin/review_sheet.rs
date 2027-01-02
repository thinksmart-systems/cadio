use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::Path;

use cadio_viewer::{Bounds, CameraState, NamedView, Projection, SceneEntity, Viewport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::observe::LintParams;
use super::view::{CaptureBackend, CaptureView, RenderModeName};
use super::*;

const DEFAULT_REVIEW_WIDTH: u32 = 800;
const DEFAULT_REVIEW_HEIGHT: u32 = 600;
const DEFAULT_BACKGROUND: [u8; 3] = [18, 18, 20];
const MIN_DIMENSION: u32 = 16;
const MAX_DIMENSION: u32 = 4096;

/// Optional section plane specification for `observe.review_sheet`.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewSectionParams {
    /// Section plane axis (`x`, `y`, or `z`).
    pub axis: String,
    /// Position of the section plane along `axis`, in document units.
    /// Defaults to the active scene midpoint along `axis` (or `0.0` when empty).
    #[serde(default)]
    pub offset: Option<f64>,
    /// Reverse which half-space is clipped away (defaults to `false`).
    #[serde(default)]
    pub flip: bool,
}

/// Parameters for `observe.review_sheet`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewSheetParams {
    /// Device pixel width of the 2x2 contact sheet (`16..=4096`, default `800`).
    #[serde(default = "default_review_width")]
    #[schemars(title = "Width", range(min = 16, max = 4096))]
    pub width: u32,
    /// Device pixel height of the 2x2 contact sheet (`16..=4096`, default `600`).
    #[serde(default = "default_review_height")]
    #[schemars(title = "Height", range(min = 16, max = 4096))]
    pub height: u32,
    /// Background colour beneath the model as `[r, g, b]`.
    #[serde(default)]
    pub background: Option<[u8; 3]>,
    /// Rendering backend (`auto`, `software`, or `gpu`; defaults to `auto`).
    #[serde(default)]
    pub backend: Option<CaptureBackend>,
    /// Optional section cutaway specification (`{ "axis": "x"|"y"|"z", "offset": f64 }`).
    #[serde(default)]
    pub section: Option<ReviewSectionParams>,
    /// Optional absolute output path for the 2x2 contact-sheet PNG (governed by `allow_paths`).
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Optional absolute output path for the section cutaway PNG (requires `section`; governed by `allow_paths`).
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub section_path: Option<String>,
    /// Include inline base64 PNG payloads in the response. Defaults to `true` for images not written
    /// to disk and `false` for images written to disk so file-backed calls stay token-hygienic.
    #[serde(default)]
    pub include_images: Option<bool>,
}

fn default_review_width() -> u32 {
    DEFAULT_REVIEW_WIDTH
}

fn default_review_height() -> u32 {
    DEFAULT_REVIEW_HEIGHT
}

/// Rendered 2x2 contact-sheet image metadata and optional inline PNG payload.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewSheetImage {
    /// Base64 PNG payload when included inline (hoisted to an MCP image block over MCP).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Media type (`image/png`).
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
    pub sha256: String,
    /// Row-major 2x2 tile order (`["iso", "top", "front", "right"]`).
    pub views: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Rendered section cutaway image metadata and optional inline PNG payload.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewSectionImage {
    /// Base64 PNG payload when included inline (hoisted to an MCP image block over MCP).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Media type (`image/png`).
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
    pub sha256: String,
    /// Section plane normal axis (`x`, `y`, or `z`).
    pub axis: String,
    /// Section plane offset along `axis`, in document units.
    pub offset: f64,
    /// Whether the clipped half-space was reversed.
    pub flip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Atomic visual and numeric engineering review result returned by `observe.review_sheet`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewSheetResult {
    /// Deterministic 2x2 tiled contact sheet (`Iso`, `Top`, `Front`, `Right`).
    pub sheet: ReviewSheetImage,
    /// Optional section cutaway image when `section` was requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<ReviewSectionImage>,
    /// Rendering backend used (`gpu` or `software`).
    pub backend: String,
    /// Document revision observed (never mutated by this command).
    pub revision: u64,
    /// Number of active visible placed bodies in the document.
    pub body_count: usize,
    /// Number of pairwise geometric interferences across active bodies.
    pub clash_count: usize,
    /// Machine-readable rule and validation failures across active geometry and declared rules.
    pub rule_failures: Vec<String>,
    /// Explicit evaluation refusals (for example unverified contacts or unsupported measurements).
    pub refusals: Vec<String>,
    /// True when `clash_count == 0`, `rule_failures` is empty, and `refusals` is empty.
    pub clean: bool,
    /// Pairwise clash details when `clash_count > 0` (omitted when clean for token hygiene).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clashes: Vec<ClashPair>,
    /// Explicit rendering notes when an optimized path (such as instanced streaming) omits
    /// optional studio passes; omitted from JSON when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Build the studio [`crate::session::CaptureStyle`] shared by `view.capture` and `observe.review_sheet`.
pub(super) fn build_capture_style(
    ctx: &CallCtx<'_>,
    section_plane: [f32; 4],
    section_enabled: bool,
    render_mode: Option<RenderModeName>,
    spp: Option<u32>,
) -> crate::session::CaptureStyle {
    let view = ctx.session.view();
    crate::session::CaptureStyle {
        display: view.display(),
        material: view.material(),
        material_override: view.material_override().map(str::to_owned),
        entity_materials: ctx.session.entity_materials().clone(),
        pbr_packs: view.pbr_packs().clone(),
        unit_scale_mm: ctx.session.unit().millimetres_per_unit() as f32,
        section_plane,
        ground_shadow: view.display().paints_faces()
            && !view.display().see_through()
            && !section_enabled,
        dark_theme: match ctx.ui.theme {
            "dark" => Some(true),
            "light" => Some(false),
            _ => None,
        },
        render_mode: render_mode
            .map(RenderModeName::to_render_mode)
            .unwrap_or_else(|| view.render_mode()),
        spp: spp.unwrap_or(16).clamp(1, 512),
    }
}

/// Whether `style` (and active capture overlays) are faithfully supported by the instanced
/// streaming GPU capture pipeline.
///
/// Excludes `StudioRt`, `DisplayStyle::SeeThrough` (ghost translucency), active section-cap
/// planes, per-entity material overrides, custom global PBR overrides, and active diagnostic/3D
/// capture overlays (Zebra, Curvature Comb, 3D Sketch, PMI, CAM, Clash) so those never silently
/// lose visual fidelity on large assemblies.
pub(super) fn supports_instanced_streaming_capture(style: &crate::session::CaptureStyle) -> bool {
    let section_active =
        style.section_plane[0].abs() + style.section_plane[1].abs() + style.section_plane[2].abs()
            > 1e-6;
    let overlays_empty = crate::gpu::active_capture_overlays().is_none_or(|o| o.is_empty());
    style.render_mode == cadio_viewer::RenderMode::Interactive
        && !style.display.see_through()
        && !section_active
        && style.entity_materials.is_empty()
        && style.material_override.is_none()
        && overlays_empty
}

/// Render a single viewport frame for `ctx.session`, routing large assemblies (`>= 1,000`
/// occurrences) through [`crate::session::streaming_cache::StreamingSessionCache`] + instanced
/// GPU capture without eagerly expanding per-occurrence [`SceneEntity`] buffers.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_session_capture_frame(
    ctx: &CallCtx<'_>,
    camera: &CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    requested_view: CaptureView,
    style: crate::session::CaptureStyle,
    backend: CaptureBackend,
) -> Result<(crate::session::Capture, &'static str, Vec<String>), CommandError> {
    if ctx.session.large_assembly_streaming_active()
        && requested_view != CaptureView::Quad
        && supports_instanced_streaming_capture(&style)
        && backend != CaptureBackend::Software
        && let Some(render_instanced) = ctx.ui.capture_instanced
    {
        let viewport = Viewport::new(width as f32, height as f32);
        let streamed = ctx
            .session
            .stream_frame(
                camera,
                viewport,
                cadio_viewer::streaming::LodPolicy::default(),
            )
            .map_err(|err| CommandError::Refused(format!("streaming cache failed: {err}")))?;
        if streamed.proxy_definition_count > 0 || streamed.deferred_definition_count > 0 {
            return Err(CommandError::Refused(format!(
                "streaming cache budget cannot fit exact geometry for capture ({} proxied, {} deferred definitions); increase streaming budget or narrow the view",
                streamed.proxy_definition_count, streamed.deferred_definition_count
            )));
        }
        if let Some(gpu_cap) = crate::session::with_capture_style(style.clone(), || {
            render_instanced(&streamed.scene, camera, width, height, background)
        }) {
            let mut notes = Vec::new();
            if style.ground_shadow {
                notes.push(
                    "instanced streaming capture omits shadow-map, ground-shadow, and crevice-AO passes"
                        .to_owned(),
                );
            }
            return Ok((gpu_cap, "gpu", notes));
        }
        if backend == CaptureBackend::Gpu {
            return Err(CommandError::Refused(format!(
                "no GPU adapter here can render {width} by {height}; try `backend: \"software\"`"
            )));
        }
    }
    let scene = ctx.session.scene();
    let instances = (style.render_mode == cadio_viewer::RenderMode::StudioRt
        && backend != CaptureBackend::Software)
        .then(|| ctx.session.rt_scene_shared());
    let (capture, label) = render_capture_frame(
        &scene,
        camera,
        width,
        height,
        background,
        requested_view,
        style,
        backend,
        ctx.ui.capture,
        instances,
    )?;
    Ok((capture, label, Vec::new()))
}

/// Render a single viewport frame through the shared offscreen GPU or deterministic software path.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_capture_frame(
    scene: &[SceneEntity],
    camera: &CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    requested_view: CaptureView,
    style: crate::session::CaptureStyle,
    backend: CaptureBackend,
    gpu_hook: Option<crate::session::CaptureFn>,
    instances: Option<crate::session::CaptureInstances>,
) -> Result<(crate::session::Capture, &'static str), CommandError> {
    let software_view = requested_view.to_software_view();
    match backend {
        CaptureBackend::Software => {
            let capture = crate::session::software_capture(
                scene,
                camera,
                width,
                height,
                background,
                software_view,
                style,
            )
            .ok_or_else(|| {
                CommandError::Refused(format!(
                    "software renderer could not render {width} by {height}"
                ))
            })?;
            Ok((capture, "software"))
        }
        CaptureBackend::Gpu => {
            if requested_view == CaptureView::Quad {
                return Err(CommandError::Refused(
                    "`view: \"quad\"` requires `backend: \"software\"` or `\"auto\"`".to_owned(),
                ));
            }
            let render = gpu_hook.ok_or_else(|| {
                CommandError::Refused(
                    "this build cannot render a GPU picture: no capture hook was provided"
                        .to_owned(),
                )
            })?;
            let capture = crate::session::with_capture_input(style, instances, || {
                render(scene, camera, width, height, background)
            })
            .ok_or_else(|| {
                CommandError::Refused(format!(
                    "no GPU adapter here can render {width} by {height}; try `backend: \"software\"`"
                ))
            })?;
            Ok((capture, "gpu"))
        }
        CaptureBackend::Auto => {
            if requested_view == CaptureView::Quad {
                let capture = crate::session::software_capture(
                    scene,
                    camera,
                    width,
                    height,
                    background,
                    software_view,
                    style,
                )
                .ok_or_else(|| {
                    CommandError::Refused(format!(
                        "software renderer could not render {width} by {height}"
                    ))
                })?;
                Ok((capture, "software"))
            } else if let Some(render) = gpu_hook
                && let Some(gpu_cap) =
                    crate::session::with_capture_input(style.clone(), instances, || {
                        render(scene, camera, width, height, background)
                    })
            {
                Ok((gpu_cap, "gpu"))
            } else {
                let capture = crate::session::software_capture(
                    scene,
                    camera,
                    width,
                    height,
                    background,
                    software_view,
                    style,
                )
                .ok_or_else(|| {
                    CommandError::Refused(format!(
                        "no adapter here can render {width} by {height}; ask for a smaller picture"
                    ))
                })?;
                Ok((capture, "software"))
            }
        }
    }
}

pub(super) fn register(commands: &mut Vec<Command>) {
    commands.push(
        command::<ReviewSheetParams, ReviewSheetResult>(
            "observe.review_sheet",
            "Render a deterministic 2x2 multi-view contact sheet, optional section cutaway, and rule/clash summary",
            "Review sheet",
            Group::Observe,
            None,
            run_review_sheet,
        )
        .off_tile(),
    );
}

struct ValidatedSection {
    axis: SectionAxis,
    offset: Option<f64>,
    flip: bool,
}

fn parse_section_axis(raw: &str) -> Result<SectionAxis, CommandError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "x" => Ok(SectionAxis::X),
        "y" => Ok(SectionAxis::Y),
        "z" => Ok(SectionAxis::Z),
        _ => Err(CommandError::InvalidParams(format!(
            "unsupported section axis `{raw}`; supported axes are `x`, `y`, `z`"
        ))),
    }
}

fn validate_output_path(label: &str, raw: &str) -> Result<String, CommandError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CommandError::InvalidParams(format!(
            "`{label}` must not be empty"
        )));
    }
    let path = Path::new(trimmed);
    if path.is_dir() {
        return Err(CommandError::InvalidParams(format!(
            "`{label}` points to a directory: `{trimmed}`"
        )));
    }
    Ok(trimmed.to_owned())
}

struct ValidatedRequest {
    section: Option<ValidatedSection>,
    sheet_path: Option<String>,
    section_path: Option<String>,
}

struct SheetRenderSpec {
    base_camera: CameraState,
    bounds: Option<Bounds>,
    width: u32,
    height: u32,
    background: [u8; 3],
    requested_backend: CaptureBackend,
}

fn validate_params(params: &ReviewSheetParams) -> Result<ValidatedRequest, CommandError> {
    if !(MIN_DIMENSION..=MAX_DIMENSION).contains(&params.width)
        || !(MIN_DIMENSION..=MAX_DIMENSION).contains(&params.height)
    {
        return Err(CommandError::InvalidParams(format!(
            "`width` and `height` must be between {MIN_DIMENSION} and {MAX_DIMENSION}, got {}x{}",
            params.width, params.height
        )));
    }

    let section = match &params.section {
        Some(sec) => {
            let axis = parse_section_axis(&sec.axis)?;
            if let Some(offset) = sec.offset
                && (!offset.is_finite() || !(offset as f32).is_finite())
            {
                return Err(CommandError::InvalidParams(
                    "section `offset` must be a finite number".to_owned(),
                ));
            }
            Some(ValidatedSection {
                axis,
                offset: sec.offset,
                flip: sec.flip,
            })
        }
        None => None,
    };

    if params.section_path.is_some() && section.is_none() {
        return Err(CommandError::InvalidParams(
            "`section_path` requires `section` to be specified".to_owned(),
        ));
    }

    let sheet_path = match params.path.as_deref() {
        Some(raw) => Some(validate_output_path("path", raw)?),
        None => None,
    };
    let section_path = match params.section_path.as_deref() {
        Some(raw) => Some(validate_output_path("section_path", raw)?),
        None => None,
    };
    if let (Some(a), Some(b)) = (&sheet_path, &section_path)
        && Path::new(a) == Path::new(b)
    {
        return Err(CommandError::InvalidParams(
            "`path` and `section_path` must be distinct output files".to_owned(),
        ));
    }

    Ok(ValidatedRequest {
        section,
        sheet_path,
        section_path,
    })
}

fn fitted_named_camera(
    base: CameraState,
    named: NamedView,
    projection: Projection,
    bounds: Option<Bounds>,
    width: u32,
    height: u32,
) -> CameraState {
    let mut camera = base;
    camera.set_projection(projection);
    camera.set_named_view(named);
    if let Some(bounds) = bounds {
        camera.fit(bounds, Viewport::new(width as f32, height as f32));
    }
    camera
}

fn fitted_section_camera(
    base: CameraState,
    clip_normal: [f32; 3],
    bounds: Option<Bounds>,
    width: u32,
    height: u32,
) -> CameraState {
    let iso_pitch = (0.5_f32).sqrt().atan();
    let frac_pi_4 = std::f32::consts::FRAC_PI_4;
    let candidates = [
        (frac_pi_4, iso_pitch),
        (3.0 * frac_pi_4, iso_pitch),
        (7.0 * frac_pi_4, iso_pitch),
        (frac_pi_4, -iso_pitch),
        (5.0 * frac_pi_4, -iso_pitch),
    ];

    let mut chosen = base;
    chosen.set_projection(Projection::Perspective);
    chosen.set_named_view(NamedView::Iso);
    for (yaw, pitch) in candidates {
        let mut probe = base;
        probe.set_projection(Projection::Perspective);
        probe.set_orbit(yaw, pitch);
        let dir = probe.eye() - probe.target();
        let dot = dir.x * clip_normal[0] + dir.y * clip_normal[1] + dir.z * clip_normal[2];
        if dot > 0.1 {
            chosen = probe;
            break;
        }
    }
    if let Some(bounds) = bounds {
        chosen.fit(bounds, Viewport::new(width as f32, height as f32));
    }
    chosen
}

fn divider_pixel(bg: [u8; 3]) -> image::Rgba<u8> {
    let lum = (u16::from(bg[0]) + u16::from(bg[1]) + u16::from(bg[2])) / 3;
    if lum < 128 {
        image::Rgba([
            bg[0].saturating_add(36),
            bg[1].saturating_add(36),
            bg[2].saturating_add(40),
            255,
        ])
    } else {
        image::Rgba([
            bg[0].saturating_sub(36),
            bg[1].saturating_sub(36),
            bg[2].saturating_sub(40),
            255,
        ])
    }
}

struct ContactSheetRender {
    png: Vec<u8>,
    backend: CaptureBackend,
    backend_label: &'static str,
    notes: Vec<String>,
}

fn render_contact_sheet(
    ctx: &CallCtx<'_>,
    scene: Option<&[SceneEntity]>,
    spec: &SheetRenderSpec,
) -> Result<ContactSheetRender, CommandError> {
    let width = spec.width;
    let height = spec.height;
    let background = spec.background;
    let base_camera = spec.base_camera;
    let bounds = spec.bounds;
    let requested_backend = spec.requested_backend;

    let left_w = (width / 2).max(1);
    let right_w = width.saturating_sub(left_w).max(1);
    let top_h = (height / 2).max(1);
    let bottom_h = height.saturating_sub(top_h).max(1);

    let tiles = [
        (NamedView::Iso, Projection::Perspective, 0, 0, left_w, top_h),
        (
            NamedView::Top,
            Projection::Orthographic,
            left_w,
            0,
            right_w,
            top_h,
        ),
        (
            NamedView::Front,
            Projection::Orthographic,
            0,
            top_h,
            left_w,
            bottom_h,
        ),
        (
            NamedView::Right,
            Projection::Orthographic,
            left_w,
            top_h,
            right_w,
            bottom_h,
        ),
    ];

    let style = build_capture_style(
        ctx,
        [0.0; 4],
        false,
        Some(RenderModeName::Interactive),
        None,
    );
    let bg_px = image::Rgba([background[0], background[1], background[2], 255]);
    let mut canvas = image::RgbaImage::from_pixel(width, height, bg_px);

    let mut active_backend = requested_backend;
    let mut used_label = "software";
    let mut notes: Vec<String> = Vec::new();

    for (index, (named, projection, ox, oy, tw, th)) in tiles.into_iter().enumerate() {
        let tile_w = tw.min(width.saturating_sub(ox));
        let tile_h = th.min(height.saturating_sub(oy));
        let camera = fitted_named_camera(base_camera, named, projection, bounds, tile_w, tile_h);
        let (capture, label, tile_notes) = if let Some(scene) = scene {
            let (cap, lbl) = render_capture_frame(
                scene,
                &camera,
                tile_w,
                tile_h,
                background,
                CaptureView::Current,
                style.clone(),
                active_backend,
                ctx.ui.capture,
                None,
            )?;
            (cap, lbl, Vec::new())
        } else {
            render_session_capture_frame(
                ctx,
                &camera,
                tile_w,
                tile_h,
                background,
                CaptureView::Current,
                style.clone(),
                active_backend,
            )?
        };
        for note in tile_notes {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
        if index == 0 {
            used_label = label;
            active_backend = if label == "gpu" {
                CaptureBackend::Gpu
            } else {
                CaptureBackend::Software
            };
        }
        let decoded = image::load_from_memory_with_format(&capture.png, image::ImageFormat::Png)
            .map_err(|err| {
                CommandError::Refused(format!("failed to decode rendered tile PNG: {err}"))
            })?
            .to_rgba8();
        let copy_w = decoded.width().min(width.saturating_sub(ox));
        let copy_h = decoded.height().min(height.saturating_sub(oy));
        for y in 0..copy_h {
            for x in 0..copy_w {
                canvas.put_pixel(ox + x, oy + y, *decoded.get_pixel(x, y));
            }
        }
    }

    let divider = divider_pixel(background);
    if left_w < width {
        for y in 0..height {
            canvas.put_pixel(left_w, y, divider);
        }
    }
    if top_h < height {
        for x in 0..width {
            canvas.put_pixel(x, top_h, divider);
        }
    }

    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(canvas)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|err| {
            CommandError::Refused(format!("failed to encode 2x2 review sheet PNG: {err}"))
        })?;
    Ok(ContactSheetRender {
        png,
        backend: active_backend,
        backend_label: used_label,
        notes,
    })
}

struct EngineeringSummary {
    body_count: usize,
    clash_count: usize,
    clashes: Vec<ClashPair>,
    rule_failures: Vec<String>,
    refusals: Vec<String>,
}

fn push_unique(target: &mut Vec<String>, seen: &mut BTreeSet<String>, entry: String) {
    if seen.insert(entry.clone()) {
        target.push(entry);
    }
}

fn evaluate_engineering_summary(session: &Session) -> EngineeringSummary {
    let mut rule_failures = Vec::new();
    let mut seen_failures = BTreeSet::new();
    let mut refusals = Vec::new();
    let mut seen_refusals = BTreeSet::new();

    let body_count = match session.visible_placements() {
        Ok(placed) => placed.len(),
        Err(err) => {
            push_unique(&mut refusals, &mut seen_refusals, err);
            session
                .computed_features()
                .iter()
                .filter(|f| !f.suppressed && !f.hidden && f.body.is_some())
                .count()
        }
    };

    let mut clashes = Vec::new();
    let mut clash_count = 0usize;
    let mut exact_clash_ok = false;
    match session.evaluate_clashes(None, None) {
        Ok(report) => {
            exact_clash_ok = true;
            clash_count = report.clashes.len();
            clashes = report.clashes;
        }
        Err(err) => {
            push_unique(&mut refusals, &mut seen_refusals, err);
        }
    }

    // Run core B-Rep validity, fit, and contact checks without mutating session state.
    let lint_params = LintParams {
        check_declared_dfm: Some(false),
        ..LintParams::default()
    };
    match super::observe::lint_session(session, &lint_params) {
        Ok(lint) => {
            if !exact_clash_ok {
                clash_count = lint
                    .contacts
                    .iter()
                    .filter(|edge| edge.state == "INTERSECTING")
                    .count();
            }
            for finding in lint.findings {
                match finding.code.as_str() {
                    "intersecting" | "near_gap" => {}
                    "contact_unverified"
                    | "fit_unverified"
                    | "wall_check_unsupported"
                    | "dfm_check_unsupported" => {
                        push_unique(&mut refusals, &mut seen_refusals, finding.message);
                    }
                    _ if finding.severity == "error" => {
                        push_unique(&mut rule_failures, &mut seen_failures, finding.message);
                    }
                    _ => {}
                }
            }
        }
        Err(err) => {
            push_unique(&mut refusals, &mut seen_refusals, err.to_string());
        }
    }

    // Evaluate declared Rust DSL rules (`MinWall`, `Mass`, `Envelope`, `Fit`, `Clearance`, DFM).
    if let Some(source) = session.authored_rust_source() {
        match cadio_design::eval_rust_dsl(source) {
            Ok(evaluated) => {
                let has_rules = evaluated.parts.iter().any(|p| !p.rules().is_empty())
                    || evaluated.assemblies.iter().any(|a| !a.fits().is_empty());
                if has_rules {
                    let mut bodies = BTreeMap::new();
                    for part in &evaluated.parts {
                        match part.body() {
                            Ok(body) => {
                                bodies.insert(part.name().to_owned(), body);
                            }
                            Err(refusal) => {
                                push_unique(&mut refusals, &mut seen_refusals, refusal.reason);
                            }
                        }
                    }
                    let context = cadio_design::Context {
                        kernel: cadio_kernel::VERSION.to_owned(),
                        units: session.unit(),
                        tolerance: cadio_model::Tolerance::default(),
                    };
                    let report = cadio_design::rules::check_with_assembly(
                        &evaluated.parts,
                        &bodies,
                        &[],
                        &context,
                        &evaluated.assemblies,
                    );
                    for finding in &report.findings {
                        match finding.outcome {
                            cadio_design::Outcome::Ok => {}
                            cadio_design::Outcome::Failed => {
                                push_unique(&mut rule_failures, &mut seen_failures, finding.line());
                            }
                            cadio_design::Outcome::Refused => {
                                push_unique(&mut refusals, &mut seen_refusals, finding.line());
                            }
                        }
                    }
                }
            }
            Err(err) => {
                push_unique(
                    &mut refusals,
                    &mut seen_refusals,
                    format!("DSL evaluation failed: {err}"),
                );
            }
        }
    }

    EngineeringSummary {
        body_count,
        clash_count,
        clashes,
        rule_failures,
        refusals,
    }
}

fn write_png_file(dest: &str, bytes: &[u8]) -> Result<(), CommandError> {
    let path = Path::new(dest);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|err| {
            CommandError::Refused(format!("cannot create {}: {err}", parent.display()))
        })?;
    }
    std::fs::write(path, bytes)
        .map_err(|err| CommandError::Refused(format!("cannot write {dest}: {err}")))
}

fn run_review_sheet(
    ctx: &mut CallCtx<'_>,
    params: ReviewSheetParams,
) -> Result<ReviewSheetResult, CommandError> {
    // 1. Validate every parameter strictly BEFORE rendering or touching the filesystem.
    let ValidatedRequest {
        section: validated_section,
        sheet_path,
        section_path,
    } = validate_params(&params)?;

    let width = params.width;
    let height = params.height;
    let background = params.background.unwrap_or(DEFAULT_BACKGROUND);
    let requested_backend = params.backend.unwrap_or(CaptureBackend::Auto);

    let base_style = build_capture_style(
        ctx,
        [0.0; 4],
        false,
        Some(RenderModeName::Interactive),
        None,
    );
    let streaming_gpu = ctx.session.large_assembly_streaming_active()
        && requested_backend != CaptureBackend::Software
        && ctx.ui.capture_instanced.is_some()
        && supports_instanced_streaming_capture(&base_style);
    let eager_scene = (!streaming_gpu).then(|| ctx.session.scene());
    let bounds = ctx.session.scene_bounds();
    let mut base_camera = CameraState::default();
    base_camera.set_z_up(ctx.session.view().camera().z_up());

    // 2. Render deterministic 2x2 contact sheet (`Iso`, `Top`, `Front`, `Right`).
    let render_spec = SheetRenderSpec {
        base_camera,
        bounds,
        width,
        height,
        background,
        requested_backend,
    };
    let ContactSheetRender {
        png: sheet_png,
        backend: locked_backend,
        backend_label,
        mut notes,
    } = render_contact_sheet(ctx, eager_scene.as_deref(), &render_spec)?;

    // 3. Render optional section cutaway using the same backend and scene snapshot.
    let section_rendered = if let Some(sec) = validated_section {
        let offset = sec.offset.unwrap_or_else(|| {
            bounds
                .map(|b| match sec.axis {
                    SectionAxis::X => f64::from((b.min.x + b.max.x) * 0.5),
                    SectionAxis::Y => f64::from((b.min.y + b.max.y) * 0.5),
                    SectionAxis::Z => f64::from((b.min.z + b.max.z) * 0.5),
                })
                .unwrap_or(0.0)
        });
        let plane = crate::session::SectionPlane {
            enabled: true,
            axis: sec.axis,
            offset: offset as f32,
            flip: sec.flip,
        };
        let clip_eq = plane.clip_plane_equation();
        let section_style =
            build_capture_style(ctx, clip_eq, true, Some(RenderModeName::Interactive), None);
        let section_camera = fitted_section_camera(
            base_camera,
            [clip_eq[0], clip_eq[1], clip_eq[2]],
            bounds,
            width,
            height,
        );
        let (capture, _, sec_notes) = if let Some(scene) = eager_scene.as_deref() {
            let (cap, lbl) = render_capture_frame(
                scene,
                &section_camera,
                width,
                height,
                background,
                CaptureView::Current,
                section_style,
                locked_backend,
                ctx.ui.capture,
                None,
            )?;
            (cap, lbl, Vec::new())
        } else {
            render_session_capture_frame(
                ctx,
                &section_camera,
                width,
                height,
                background,
                CaptureView::Current,
                section_style,
                locked_backend,
            )?
        };
        for note in sec_notes {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
        Some((sec.axis, offset, sec.flip, capture))
    } else {
        None
    };

    // 4. Evaluate engineering summary without mutating session revision, undo stack, or view state.
    let summary = evaluate_engineering_summary(ctx.session);

    // 5. Write optional PNG outputs only after validation, rendering, and evaluation succeed.
    if let Some(ref dest) = sheet_path {
        write_png_file(dest, &sheet_png)?;
    }
    if let (Some(dest), Some((_, _, _, cap))) = (&section_path, &section_rendered) {
        write_png_file(dest, &cap.png)?;
    }

    let include_sheet_data = params.include_images.unwrap_or(sheet_path.is_none());
    let sheet = ReviewSheetImage {
        data: include_sheet_data.then(|| crate::session::base64(&sheet_png)),
        mime: "image/png".to_owned(),
        width,
        height,
        bytes: sheet_png.len(),
        sha256: cadio_model::content_digest(&sheet_png),
        views: vec![
            "iso".to_owned(),
            "top".to_owned(),
            "front".to_owned(),
            "right".to_owned(),
        ],
        path: sheet_path,
    };

    let include_section_data = params.include_images.unwrap_or(section_path.is_none());
    let section = section_rendered.map(|(axis, offset, flip, cap)| ReviewSectionImage {
        data: include_section_data.then(|| crate::session::base64(&cap.png)),
        mime: "image/png".to_owned(),
        width: cap.width,
        height: cap.height,
        bytes: cap.png.len(),
        sha256: cadio_model::content_digest(&cap.png),
        axis: axis.as_str().to_owned(),
        offset,
        flip,
        path: section_path,
    });

    let clean =
        summary.clash_count == 0 && summary.rule_failures.is_empty() && summary.refusals.is_empty();

    Ok(ReviewSheetResult {
        sheet,
        section,
        backend: backend_label.to_owned(),
        revision: ctx.session.revision(),
        body_count: summary.body_count,
        clash_count: summary.clash_count,
        rule_failures: summary.rule_failures,
        refusals: summary.refusals,
        clean,
        clashes: summary.clashes,
        notes,
    })
}
