//! A GPU renderer: the scene's analytic surfaces, drawn with wgpu.
//!
//! The CPU path in `cadio-app` paints filled polygons with one colour each, which is why a
//! curved wall reads as facets. Here the vertices carry the normals the surfaces actually
//! have — a plane's own, a cylinder's radial direction — and the fragment shader interpolates
//! them, so a wall shades continuously without being cut into a hundred pieces.
//!
//! The projection is *not* this crate's business: the caller passes the matrix its own camera
//! produced, so the GPU and the CPU agree about where a point lands. A test compares the two.
//!
//! Two conventions cost a day between them and are worth stating: the matrix is row-major and is
//! transposed on the way into the uniform (WGSL matrices are column-major), and clip depth runs
//! from 0 at the near plane to 1 at the far one, so `a = far / (far - near)`.
//!
//! **What was measured, and how it was nearly missed:** a kernel cylinder's wall shades
//! 208 → 195 in steps of one across the picture — a ramp, which is what interpolation looks
//! like. Two earlier attempts at this measurement were wrong in opposite directions: one
//! measured a flat *cap* (a front view down the axis shows a disc) and one counted the
//! background as wall. The fixture ring, by contrast, is drawn as 48 flat quads and *should*
//! look faceted; that is its geometry, and the CPU path drew it the same way.

pub mod bvh;
mod cam_overlay;
mod curvature_comb;
mod environment;
mod geometry;
pub mod ghost_preview;
pub mod instanced;
pub mod pathtrace;
mod pathtrace_gbuffer;
#[cfg(not(target_arch = "wasm32"))]
mod pathtrace_hw;
pub mod pathtrace_instancing;
#[cfg(not(target_arch = "wasm32"))]
pub mod pathtrace_oidn;
pub(crate) mod pathtrace_present;
#[cfg(not(target_arch = "wasm32"))]
pub mod pathtrace_restir;
pub mod pathtrace_svgf;
#[cfg(not(target_arch = "wasm32"))]
pub mod pathtrace_unet;
#[cfg(target_arch = "wasm32")]
mod pathtrace_web_stubs;
#[cfg(target_arch = "wasm32")]
use pathtrace_web_stubs::pathtrace_hw;
#[cfg(target_arch = "wasm32")]
pub use pathtrace_web_stubs::{pathtrace_oidn, pathtrace_restir};
pub mod pbr;
mod pbr_presets;
mod pbr_table;
mod pipeline;
mod pmi_glyphs;
mod presentation;
mod render;
mod sketch3d_overlay;
pub mod streaming_lod;
mod stress_heatmap;
mod studio;
mod transmission;
mod upload;
pub mod viewport_overlays;
mod zebra;

use crate::session::Capture;
pub use ghost_preview::{GhostDeltaKind, GhostPreviewEntry};
pub use instanced::{GpuInstanceRecord, InstancedMemoryReport, InstancedMesh};
pub use pathtrace::render_studio_rt;
pub use pbr::{MaterialPreset, PbrPackManifest, PbrTexturePack, load_pbr_pack_from_dir};
use presentation::{Presentation, SCENE_FORMAT, Targets};
pub use render::ScenePicker;
pub use viewport_overlays::{
    CamToolpathOverlay, CamToolpathSegment, CaptureOverlays, Pmi3DIndicator, Pmi3DIndicatorKind,
    Pmi3DOverlay, active_capture_overlays, build_cam_toolpath_overlay, build_capture_overlays,
    build_pmi_3d_overlay, with_capture_overlays,
};
use wgpu::util::DeviceExt as _;

/// Maximum number of simultaneous highlights uploaded to the GPU uniform table.
pub const MAX_HIGHLIGHTS: usize = 64;

/// Maximum number of visible entities encodable in the 16-bit entity field of `R32Uint` IDs.
pub(super) const MAX_ENCODABLE_ENTITIES: usize = 0xfffe;

/// One deterministic face hit resolved directly from the GPU `R32Uint` ID buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuPickHit {
    /// Zero-based index into the uploaded [`Mesh`]'s drawn entities.
    pub entity_index: u32,
    /// Persistent entity or placed assembly occurrence identifier from the scene.
    pub entity_id: cadio_viewer::EntityId,
    /// Zero-based face index inside the entity's B-Rep topology (`face_owners` / `band_owners`).
    pub face_index: u32,
}

/// Geometric kind of a 3D viewport gizmo primitive tessellated by the GPU renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GizmoMeshKind {
    Arrow {
        origin: [f32; 3],
        axis: [f32; 3],
        length: f32,
        shaft_radius: f32,
        head_length: f32,
        head_radius: f32,
        anchor_radius: f32,
    },
    Hub {
        center: [f32; 3],
        radius: f32,
    },
    Ring {
        center: [f32; 3],
        axis: [f32; 3],
        major_radius: f32,
        tube_radius: f32,
        sweep: Option<(f32, f32)>,
    },
}

/// One 3D viewport gizmo primitive with linear RGBA colour and interaction flags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoPrimitive {
    pub kind: GizmoMeshKind,
    pub colour: [f32; 4],
    pub active: bool,
    pub hovered: bool,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct GizmoVertex {
    position: [f32; 3],
    normal: [f32; 3],
    colour: [f32; 4],
}

/// Which granularity a [`Highlight`] targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightKind {
    Face,
    Edge,
    Entity,
}

/// One highlighted face, edge, or whole drawn entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Highlight {
    pub kind: HighlightKind,
    pub entity: u32,
    pub index: u32,
    pub rgba: [f32; 4],
}

static NEXT_MESH_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    /// Which face this triangle belongs to, one-based so zero can mean "nothing here".
    id: u32,
    /// For a line, the segment's other end: the shader expands the line in screen space, which
    /// is the only way to give it a width — wgpu draws a hairline and no width is settable.
    other: [f32; 3],
    /// Which side of the segment this corner is on: +1 or -1.
    side: f32,
    /// For an edge quad, the edge's own packed identity (`pack(visible, index)`); zero on faces.
    edge_id: u32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct GpuHighlight {
    identity: u32,
    kind: u32,
    _pad: [u32; 2],
    colour: [f32; 4],
}

impl From<Highlight> for GpuHighlight {
    fn from(highlight: Highlight) -> Self {
        let (kind, identity) = match highlight.kind {
            HighlightKind::Face => (1, pack(highlight.entity, highlight.index as usize)),
            HighlightKind::Edge => (2, pack(highlight.entity, highlight.index as usize)),
            HighlightKind::Entity => (3, (highlight.entity + 1) << 16),
        };
        Self {
            identity,
            kind,
            _pad: [0; 2],
            colour: highlight.rgba,
        }
    }
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Uniforms {
    view_projection: [[f32; 4]; 4],
    light: [f32; 4],
    edge_colour: [f32; 4],
    /// Target width and height, then half the line's width and ambient occlusion radius in pixels.
    viewport: [f32; 4],
    /// Live section clipping plane `[nx, ny, nz, w]` (`[0; 4]` when disabled).
    clip_plane: [f32; 4],
    /// Homogeneous eye. A perspective eye is a point, an orthographic eye a direction.
    camera_eye: [f32; 4],
    material: [f32; 4],
    metallic: f32,
    highlight_count: u32,
    shadow_enabled: u32,
    studio_flags: u32,
    light_view_projection: [[f32; 4]; 4],
    highlights: [GpuHighlight; MAX_HIGHLIGHTS],
}

struct PickCache {
    mesh_generation: u64,
    matrix_bits: [[u32; 4]; 4],
    clip_bits: [u32; 4],
    ids: Vec<u32>,
}

#[derive(Default)]
struct GizmoBuffers {
    primitives: Vec<GizmoPrimitive>,
    solid_buffer: Option<wgpu::Buffer>,
    solid_count: u32,
    sweep_buffer: Option<wgpu::Buffer>,
    sweep_count: u32,
}

/// The scene on the GPU: one vertex buffer, rebuilt only when the geometry changes.
///
/// This is the difference between a renderer and a screenshot tool. Building the vertices and
/// uploading them every frame cost more than the drawing did (measured: 72 ms of vertex
/// building against 10 ms of drawing), so the mesh is made once and only the camera changes.
pub(super) const MAX_SECTION_CAP_PARTS: usize = 512;

#[derive(Clone, Copy, Debug)]
struct SectionPartRange {
    start: u32,
    count: u32,
    visible: u32,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
}

#[derive(Clone, Debug)]
struct EntityMeshSlice {
    id: cadio_viewer::EntityId,
    face_start: usize,
    face_len: usize,
    edge_start: usize,
    edge_len: usize,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    closed: bool,
}

#[derive(Clone, Copy, Debug)]
struct EntityMeshRange {
    visible: u32,
    face_start: u32,
    face_count: u32,
    edge_start: u32,
    edge_count: u32,
    center: [f32; 3],
}

pub struct Mesh {
    generation: u64,
    vertices: wgpu::Buffer,
    vertex_capacity: usize,
    count: u32,
    /// The body's own edges, as line pairs: they share the depth buffer with the faces, so an
    /// edge behind a wall is hidden by the same test that hides a wall behind another.
    edges: wgpu::Buffer,
    edge_capacity: usize,
    pub edge_count: u32,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    shadows: (wgpu::Buffer, u32),
    ground_catcher: (wgpu::Buffer, u32),
    section_parts: Vec<SectionPartRange>,
    entity_ranges: Vec<EntityMeshRange>,
    reference_start: u32,
    cpu_vertices: Vec<Vertex>,
    cpu_edges: Vec<Vertex>,
    entity_slices: Vec<EntityMeshSlice>,
    reference: bool,
    z_up: bool,
}

impl Mesh {
    /// Monotonic upload generation counter for verifying GPU mesh cache reuse.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// How many face vertices the mesh carries on the GPU.
    pub fn vertex_count(&self) -> u32 {
        self.count
    }

    /// How many line segments the mesh carries: a test that reads pixels has to know whether
    /// the pass had anything to draw at all.
    pub fn edge_segments(&self) -> u32 {
        self.edge_count / 6
    }

    /// Number of drawn entities (including placed assembly occurrences) encoded in this mesh.
    pub fn entity_count(&self) -> usize {
        self.entity_slices.len()
    }

    /// Persistent entity or placed-occurrence identifier for a zero-based drawn entity index.
    pub fn entity_id(&self, index: u32) -> Option<&cadio_viewer::EntityId> {
        self.entity_slices
            .get(index as usize)
            .map(|slice| &slice.id)
    }

    /// Ordered persistent entity identifiers matching the GPU ID buffer's entity index table.
    pub fn entity_ids(&self) -> impl Iterator<Item = &cadio_viewer::EntityId> {
        self.entity_slices.iter().map(|slice| &slice.id)
    }
}

/// A GPU device and the pipelines this renderer needs.
///
/// Only the two core pipelines required for the initial shaded-edges frame (`surface`, `edges`)
/// are compiled eagerly in [`Renderer::on_device`]; all optional, diagnostic, section, gizmo,
/// transmissive, shadow, and picking pipelines compile lazily on first use via `OnceCell`.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    shadow_pipeline_layout: wgpu::PipelineLayout,
    surface: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    surface_section: std::cell::OnceCell<wgpu::RenderPipeline>,
    surface_transmissive: std::cell::OnceCell<wgpu::RenderPipeline>,
    surface_transmissive_section: std::cell::OnceCell<wgpu::RenderPipeline>,
    section_stencil: std::cell::OnceCell<wgpu::RenderPipeline>,
    section_cap: std::cell::OnceCell<wgpu::RenderPipeline>,
    studio_backdrop: std::cell::OnceCell<wgpu::RenderPipeline>,
    ground_shadow: std::cell::OnceCell<wgpu::RenderPipeline>,
    ghost_surface: std::cell::OnceCell<wgpu::RenderPipeline>,
    ghost_edges: std::cell::OnceCell<wgpu::RenderPipeline>,
    ghost_preview: std::cell::OnceCell<wgpu::RenderPipeline>,
    stress_heatmap: std::cell::OnceCell<wgpu::RenderPipeline>,
    curvature_comb: std::cell::OnceCell<wgpu::RenderPipeline>,
    sketch3d_overlay: std::cell::OnceCell<wgpu::RenderPipeline>,
    viewport_overlay: std::cell::OnceCell<wgpu::RenderPipeline>,
    zebra: zebra::ZebraPass,
    highlight_faces: std::cell::OnceCell<wgpu::RenderPipeline>,
    highlight_lines: std::cell::OnceCell<wgpu::RenderPipeline>,
    gizmo_xray: std::cell::OnceCell<wgpu::RenderPipeline>,
    gizmo_solid: std::cell::OnceCell<wgpu::RenderPipeline>,
    gizmo_sweep: std::cell::OnceCell<wgpu::RenderPipeline>,
    picking: std::cell::OnceCell<wgpu::RenderPipeline>,
    picking_section: std::cell::OnceCell<wgpu::RenderPipeline>,
    shadow_map: std::cell::OnceCell<wgpu::RenderPipeline>,
    shadow_depth: wgpu::TextureView,
    shadow_bind_group: wgpu::BindGroup,
    shadow_map_key: std::cell::Cell<Option<(u64, bool)>>,
    edge_colour: std::cell::Cell<[f32; 4]>,
    section_plane: std::cell::Cell<[f32; 4]>,
    material: std::cell::Cell<MaterialPreset>,
    camera_eye: std::cell::Cell<[f32; 4]>,
    ground_shadow_on: std::cell::Cell<bool>,
    crevice_ao_override: std::cell::Cell<Option<bool>>,
    dark_theme: std::cell::Cell<bool>,
    studio_backdrop_enabled: std::cell::Cell<bool>,
    /// Device pixels per logical pixel: a line is a logical width, so it scales with the screen.
    line_scale: std::cell::Cell<f32>,
    /// See-through: faces translucent, every edge drawn, nothing depth-tested away.
    ghost: std::cell::Cell<bool>,
    /// The display style's two parts. A mode decides *what* is drawn, and the pass has to hear
    /// it: without these, `Shaded` still drew edges and `Wireframe` still drew opaque faces.
    faces: std::cell::Cell<bool>,
    edges_on: std::cell::Cell<bool>,
    highlights: std::cell::RefCell<Vec<Highlight>>,
    gizmos: std::cell::RefCell<GizmoBuffers>,
    ghost_preview_buf: std::cell::RefCell<ghost_preview::GhostPreviewBuffers>,
    stress_heatmap_buf: std::cell::RefCell<stress_heatmap::StressHeatmapBuffers>,
    curvature_comb_buf: std::cell::RefCell<curvature_comb::CurvatureCombBuffers>,
    sketch3d_overlay_buf: std::cell::RefCell<sketch3d_overlay::Sketch3DOverlayBuffers>,
    pmi_overlay_buf: std::cell::RefCell<viewport_overlays::OverlayLineBuffers>,
    cam_overlay_buf: std::cell::RefCell<viewport_overlays::OverlayLineBuffers>,
    section_cap_buffer: wgpu::Buffer,
    pick_cache: std::cell::RefCell<Option<PickCache>>,
    pick_readback: std::cell::RefCell<Option<wgpu::Buffer>>,
    frame_readback: std::cell::RefCell<Option<wgpu::Buffer>>,
    targets: Targets,
    transmission: std::cell::OnceCell<transmission::TransmissionPipeline>,
    transmissive_layout: std::cell::OnceCell<wgpu::PipelineLayout>,
    transmission_targets: std::cell::RefCell<Option<transmission::TransmissionTargets>>,
    transmission_passes: std::cell::Cell<u64>,
    presentation: Presentation,
    capture_target: std::cell::OnceCell<wgpu::Texture>,
    pick_passes: std::cell::Cell<u64>,
    uniforms: wgpu::Buffer,
    pbr: std::cell::RefCell<pbr::PbrLibrary>,
    bind_group_layout: wgpu::BindGroupLayout,
    studio: environment::StudioResources,
    bind_group: std::cell::RefCell<wgpu::BindGroup>,
    width: u32,
    height: u32,
}

/// Render the document scene as a PNG, without a window or compositor.
pub fn capture(
    scene: &[cadio_viewer::SceneEntity],
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
) -> Option<Capture> {
    capture_styled(
        scene,
        camera,
        width,
        height,
        background,
        crate::session::active_capture_style().unwrap_or_default(),
    )
}

/// Render a styled headless viewport capture honouring display mode, material preset,
/// section plane, ground contact shadow, and Dark/Light viewport theme tokens.
pub fn capture_styled(
    scene: &[cadio_viewer::SceneEntity],
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    style: crate::session::CaptureStyle,
) -> Option<Capture> {
    let overlays = viewport_overlays::active_capture_overlays().unwrap_or_default();
    if style.render_mode == cadio_viewer::RenderMode::StudioRt && !overlays.blocks_studio_rt() {
        if let Some(rt) = crate::session::active_capture_instances() {
            return pathtrace::render_instanced_still(
                rt, camera, width, height, background, &style, style.spp,
            );
        }
        return pathtrace::render_studio_rt(
            scene, camera, width, height, background, &style, style.spp,
        );
    }
    let renderer = configure_capture_renderer(width, height, background, &style, camera)?;
    renderer.apply_entity_materials(scene, &style.entity_materials);
    if !overlays.is_empty() {
        let tokens = crate::theme::tokens(renderer.dark_theme.get());
        renderer.set_zebra(overlays.zebra);
        renderer.set_curvature_comb(overlays.curvature_comb.as_deref());
        renderer.set_sketch3d_overlay(overlays.sketch3d_overlay.as_deref());
        renderer.set_pmi_overlay(overlays.pmi_overlay.as_deref());
        renderer.set_cam_overlay(overlays.cam_overlay.as_deref());
        if !overlays.clash_entities.is_empty() {
            let clash_set: std::collections::BTreeSet<&str> =
                overlays.clash_entities.iter().map(String::as_str).collect();
            let clash_rgba = linear(tokens.axis_x.r, tokens.axis_x.g, tokens.axis_x.b, 0.50);
            let mut highlights = Vec::new();
            let mut drawn_index = 0u32;
            for entity in scene {
                if !drawn(entity) {
                    continue;
                }
                if clash_set.contains(entity.id.to_string().as_str()) {
                    highlights.push(Highlight {
                        kind: HighlightKind::Entity,
                        entity: drawn_index,
                        index: 0,
                        rgba: clash_rgba,
                    });
                }
                drawn_index += 1;
            }
            if !highlights.is_empty() {
                renderer.set_highlights(&highlights);
            }
        }
    }
    let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport)?;
    let mesh = renderer.upload(scene, camera, viewport);
    let pixels = renderer.render(&mesh, matrix);
    let (w, h) = renderer.size();
    encode_capture_bgra_png(pixels, w, h, background)
}

/// Render a shared-definition, frustum-culled [`cadio_viewer::InstancedScene`] as a PNG without
/// eagerly expanding per-occurrence [`cadio_viewer::SceneEntity`] buffers.
pub fn capture_instanced(
    scene: &cadio_viewer::InstancedScene,
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
) -> Option<Capture> {
    capture_instanced_styled(
        scene,
        camera,
        width,
        height,
        background,
        crate::session::active_capture_style().unwrap_or_default(),
    )
}

/// Render a styled headless viewport capture from a shared-definition [`cadio_viewer::InstancedScene`].
///
/// Returns `None` when the requested [`crate::session::CaptureStyle`] requires features not yet
/// supported by the instanced shader (see-through ghost blending, active section-cap planes,
/// per-entity materials, or custom PBR material overrides) so callers fall back cleanly to the
/// full scene renderer.
pub fn capture_instanced_styled(
    scene: &cadio_viewer::InstancedScene,
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    style: crate::session::CaptureStyle,
) -> Option<Capture> {
    let overlays = viewport_overlays::active_capture_overlays().unwrap_or_default();
    let section_active =
        style.section_plane[0].abs() + style.section_plane[1].abs() + style.section_plane[2].abs()
            > 1e-6;
    if style.render_mode != cadio_viewer::RenderMode::Interactive
        || style.display.see_through()
        || section_active
        || !style.entity_materials.is_empty()
        || style.material_override.is_some()
        || !overlays.is_empty()
    {
        return None;
    }
    let renderer = configure_capture_renderer(width, height, background, &style, camera)?;
    let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport)?;
    let mesh = renderer.upload_instanced(scene, camera);
    let pixels = renderer.render_instanced(&mesh, matrix);
    let (w, h) = renderer.size();
    encode_capture_bgra_png(pixels, w, h, background)
}

fn configure_capture_renderer(
    width: u32,
    height: u32,
    background: [u8; 3],
    style: &crate::session::CaptureStyle,
    camera: &cadio_viewer::CameraState,
) -> Option<Renderer> {
    let renderer = Renderer::new_culling(width, height)?;
    let material = MaterialPreset::parse(style.material.label()).unwrap_or_default();
    renderer.sync_pbr_packs(&style.pbr_packs, style.unit_scale_mm);
    let dark_theme = style.dark_theme.unwrap_or_else(|| {
        ((u16::from(background[0]) + u16::from(background[1]) + u16::from(background[2])) / 3) < 128
    });
    let tokens = crate::theme::tokens(dark_theme);
    let edge = if style.display.paints_faces() {
        tokens.body_edge
    } else {
        tokens.ink
    };
    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    renderer.set_edge_colour((byte(edge.r), byte(edge.g), byte(edge.b)));
    renderer.set_ghost(style.display.see_through());
    renderer.set_parts(style.display.paints_faces(), style.display.paints_edges());
    renderer.set_material(material);
    if let Some(ref custom_global) = style.material_override {
        renderer.set_material_by_name(custom_global);
    }
    renderer.set_camera(camera);
    renderer.set_section_plane(style.section_plane);
    renderer.set_ground_shadow(style.ground_shadow);
    renderer.set_dark_theme(dark_theme);
    Some(renderer)
}

fn encode_capture_bgra_png(
    pixels: Vec<u8>,
    w: u32,
    h: u32,
    background: [u8; 3],
) -> Option<Capture> {
    let mut image = image::RgbaImage::from_raw(w, h, pixels)?;
    let bg_lin = [
        srgb_byte_to_linear(background[0]),
        srgb_byte_to_linear(background[1]),
        srgb_byte_to_linear(background[2]),
    ];
    let ground = image::Rgba([background[0], background[1], background[2], 255]);
    // The GPU target emits premultiplied BGRA over transparent; convert to RGBA and composite over
    // the requested opaque sheet ground in linear space so soft shadows and MSAA edges stay clean.
    for pixel in image.pixels_mut() {
        let [b, g, r, a] = pixel.0;
        if a == 0 {
            *pixel = ground;
        } else if a == 255 {
            *pixel = image::Rgba([r, g, b, 255]);
        } else {
            let inv_a = 1.0 - f32::from(a) / 255.0;
            *pixel = image::Rgba([
                linear_to_srgb_byte(srgb_byte_to_linear(r) + bg_lin[0] * inv_a),
                linear_to_srgb_byte(srgb_byte_to_linear(g) + bg_lin[1] * inv_a),
                linear_to_srgb_byte(srgb_byte_to_linear(b) + bg_lin[2] * inv_a),
                255,
            ]);
        }
    }
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(Capture {
        png,
        width: w,
        height: h,
    })
}

fn srgb_byte_to_linear(byte: u8) -> f32 {
    let value = f32::from(byte) / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_byte(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let srgb = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round().clamp(0.0, 255.0) as u8
}

/// A colour given in the theme's own numbers, in the linear space the sRGB target converts from.
pub fn linear(r: f32, g: f32, b: f32, a: f32) -> [f32; 4] {
    fn channel(value: f32) -> f32 {
        let value = value.clamp(0.0, 1.0);
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    [channel(r), channel(g), channel(b), a]
}

/// A theme colour (sRGB bytes) in the linear space the sRGB target converts from.
fn linear_edge(r: u8, g: u8, b: u8) -> [f32; 4] {
    let channel = |v| f32::from(v) / 255.;
    linear(channel(r), channel(g), channel(b), 1.)
}

/// Whether the pass draws this entity, and therefore whether it counts for the numbering.
///
/// The identity pass numbers the entities it *draws*, so anything reading a pick back has to
/// number them the same way; a hidden entity in between shifts every answer after it.
pub fn drawn(entity: &cadio_viewer::SceneEntity) -> bool {
    entity.visible
}

use geometry::*;
pub use geometry::{band_vertices, radial_normal};
use pipeline::*;

static SOFTWARE_ADAPTER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the active wgpu device is a CPU software rasterizer (such as Mesa lavapipe).
pub fn is_software_adapter() -> bool {
    let _ = shared_device();
    SOFTWARE_ADAPTER.load(std::sync::atomic::Ordering::Relaxed)
}

/// Active Studio RT tracing backend: hardware ray queries when the shared device supports them,
/// otherwise the software Compute BVH path.
pub fn rt_backend_name() -> &'static str {
    if shared_device().is_some_and(|(device, _)| {
        device
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
    }) {
        "hardware_ray_query"
    } else {
        "software_bvh"
    }
}

/// Studio RT denoiser that actually produced the most recent headless RT capture.
pub fn rt_denoiser_name() -> &'static str {
    pathtrace_oidn::rt_denoiser_name()
}

/// Studio RT denoiser requested by the current environment (before runtime fallback).
pub fn requested_rt_denoiser_name() -> &'static str {
    pathtrace_oidn::requested_denoiser_name()
}

#[cfg(target_arch = "wasm32")]
fn shared_device() -> Option<&'static (wgpu::Device, wgpu::Queue)> {
    // On `wasm32`, WebGPU adapter/device acquisition is asynchronous and owned by `nsh-gpu`;
    // synchronous `pollster::block_on` cannot run on the browser main thread.
    None
}

/// One device and queue for the process.
///
/// A device costs tens of milliseconds to open, and a window, a test and a screenshot all want
/// one. Opening it once means the second renderer is cheap; a machine without an adapter
/// answers `None` once, and every caller keeps its fallback.
#[cfg(not(target_arch = "wasm32"))]
#[allow(unsafe_code)]
fn shared_device() -> Option<&'static (wgpu::Device, wgpu::Queue)> {
    static DEVICE: std::sync::OnceLock<Option<(wgpu::Device, wgpu::Queue)>> =
        std::sync::OnceLock::new();
    DEVICE
        .get_or_init(|| {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            let adapter =
                match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    ..Default::default()
                }))
                .or_else(|_| {
                    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::LowPower,
                        compatible_surface: None,
                        force_fallback_adapter: true,
                        ..Default::default()
                    }))
                }) {
                    Ok(adapter) => adapter,
                    Err(error) => {
                        tracing::warn!(target: "cadio::gpu", %error, "no adapter available");
                        return None;
                    }
                };
            let is_cpu = adapter.get_info().device_type == wgpu::DeviceType::Cpu;
            SOFTWARE_ADAPTER.store(is_cpu, std::sync::atomic::Ordering::Relaxed);
            let adapter_limits = adapter.limits();
            let mut base_limits = wgpu::Limits::downlevel_defaults();
            base_limits.max_storage_buffer_binding_size =
                adapter_limits.max_storage_buffer_binding_size;
            base_limits.max_buffer_size = adapter_limits.max_buffer_size;
            base_limits.max_texture_dimension_2d = adapter_limits.max_texture_dimension_2d;

            let request_device =
                |features: wgpu::Features,
                 required_limits: wgpu::Limits,
                 experimental_features: wgpu::ExperimentalFeatures| {
                    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                        label: Some("cadio"),
                        required_features: features,
                        required_limits,
                        memory_hints: wgpu::MemoryHints::Performance,
                        trace: wgpu::Trace::Off,
                        experimental_features,
                    }))
                };

            let supports_ray_query = adapter
                .features()
                .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
            let device_result = if supports_ray_query {
                let mut rt_limits = base_limits.clone();
                rt_limits.max_blas_primitive_count = adapter_limits.max_blas_primitive_count;
                rt_limits.max_blas_geometry_count = adapter_limits.max_blas_geometry_count;
                rt_limits.max_tlas_instance_count = adapter_limits.max_tlas_instance_count;
                rt_limits.max_acceleration_structures_per_shader_stage =
                    adapter_limits.max_acceleration_structures_per_shader_stage;
                // SAFETY: hardware ray-query support was verified on the adapter above.
                let request =
                    request_device(wgpu::Features::EXPERIMENTAL_RAY_QUERY, rt_limits, unsafe {
                        wgpu::ExperimentalFeatures::enabled()
                    });
                match request {
                    Ok(pair) => Ok(pair),
                    Err(error) => {
                        tracing::warn!(
                            target: "cadio::gpu",
                            adapter = ?adapter.get_info(),
                            %error,
                            "hardware ray query device request failed, falling back to software BVH"
                        );
                        request_device(
                            wgpu::Features::empty(),
                            base_limits.clone(),
                            wgpu::ExperimentalFeatures::disabled(),
                        )
                    }
                }
            } else {
                request_device(
                    wgpu::Features::empty(),
                    base_limits.clone(),
                    wgpu::ExperimentalFeatures::disabled(),
                )
            };
            let (device, queue) = match device_result {
                Ok(pair) => pair,
                Err(error) => {
                    tracing::warn!(
                        target: "cadio::gpu",
                        adapter = ?adapter.get_info(),
                        %error,
                        "device request failed"
                    );
                    return None;
                }
            };
            // A validation error is a bug, not a warning: say so rather than drawing nothing.
            device.on_uncaptured_error(std::sync::Arc::new(|error| {
                tracing::error!(target: "cadio::gpu", %error, "uncaptured GPU error");
            }));
            Some((device, queue))
        })
        .as_ref()
}

/// One integer for an entity and a face inside it.
///
/// A body's faces are numbered from zero, so the entity has to be in the number too; sixteen bits
/// of each is more than any body this kernel builds has faces, and supports up to 65,534 placed
/// occurrences simultaneously without wrapping entity indices back to background (`0`).
fn pack(entity: u32, face: usize) -> u32 {
    debug_assert!(
        (entity as usize) < MAX_ENCODABLE_ENTITIES,
        "GPU ID buffer supports at most {MAX_ENCODABLE_ENTITIES} visible entities, got {entity}"
    );
    let clamped = entity.min((MAX_ENCODABLE_ENTITIES - 1) as u32);
    ((clamped + 1) << 16) | ((face as u32) & 0xffff)
}

/// The entity and the face back out of a packed identity, both counted from zero.
fn unpack(id: u32) -> (u32, u32) {
    ((id >> 16) - 1, id & 0xffff)
}

fn unpack_pick(id: u32) -> Option<(u32, u32)> {
    if id == 0 || (id >> 16) == 0 {
        None
    } else {
        Some(unpack(id))
    }
}

fn matrix_bits(matrix: [[f32; 4]; 4]) -> [[u32; 4]; 4] {
    matrix.map(|row| row.map(f32::to_bits))
}
