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

use crate::session::Capture;
use wgpu::util::DeviceExt as _;

/// Maximum number of simultaneous highlights uploaded to the GPU uniform table.
pub const MAX_HIGHLIGHTS: usize = 64;

/// Studio surface material preset used by the GPU viewport shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaterialPreset {
    #[default]
    Clay,
    Aluminum,
    Slate,
    Acrylic,
}

impl MaterialPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clay => "clay",
            Self::Aluminum => "aluminum",
            Self::Slate => "slate",
            Self::Acrylic => "acrylic",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "clay" => Some(Self::Clay),
            "aluminum" => Some(Self::Aluminum),
            "slate" => Some(Self::Slate),
            "acrylic" => Some(Self::Acrylic),
            _ => None,
        }
    }

    /// `(albedo_r, albedo_g, albedo_b, ambient_floor)`,
    /// `(spec_strength, shininess, fresnel_strength, key_weight)`, and
    /// `(metalness, rim_weight, broad_spec_strength, broad_shininess)` in linear space.
    fn studio_uniforms(self) -> ([f32; 4], [f32; 4], [f32; 4]) {
        match self {
            Self::Clay => (
                [0.65, 0.66, 0.69, 0.46],
                [0.08, 18.0, 0.02, 0.30],
                [0.00, 0.04, 0.01, 6.0],
            ),
            Self::Aluminum => (
                [0.78, 0.82, 0.88, 0.16],
                [0.92, 46.0, 0.32, 0.54],
                [0.68, 0.16, 0.28, 10.0],
            ),
            Self::Slate => (
                [0.16, 0.19, 0.24, 0.26],
                [0.24, 28.0, 0.16, 0.48],
                [0.05, 0.12, 0.06, 8.0],
            ),
            Self::Acrylic => (
                [0.28, 0.50, 0.76, 0.28],
                [0.80, 108.0, 0.38, 0.48],
                [0.00, 0.14, 0.10, 18.0],
            ),
        }
    }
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
    /// Target width and height, then half the line's width, all in device pixels.
    viewport: [f32; 4],
    /// Live section clipping plane `[nx, ny, nz, w]` (`[0; 4]` when disabled).
    clip_plane: [f32; 4],
    /// World-space camera eye `[x, y, z, 1.0]` when set, or `[0.0; 4]` for fallback view dir.
    camera_pos: [f32; 4],
    /// Material base linear albedo `[r, g, b]` and ambient floor `a`.
    material_albedo: [f32; 4],
    /// Material parameters `[spec_strength, shininess, fresnel_strength, key_weight]`.
    material_params: [f32; 4],
    /// Secondary material studio parameters `[metalness, rim_weight, broad_spec_strength, broad_shininess]`.
    material_extra: [f32; 4],
    highlight_count: u32,
    _padding: [u32; 3],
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
pub struct Mesh {
    generation: u64,
    vertices: wgpu::Buffer,
    count: u32,
    /// The body's own edges, as line pairs: they share the depth buffer with the faces, so an
    /// edge behind a wall is hidden by the same test that hides a wall behind another.
    edges: wgpu::Buffer,
    pub edge_count: u32,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    shadow_quad: wgpu::Buffer,
}

impl Mesh {
    /// Monotonic upload generation counter for verifying GPU mesh cache reuse.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// How many line segments the mesh carries: a test that reads pixels has to know whether
    /// the pass had anything to draw at all.
    pub fn edge_segments(&self) -> u32 {
        self.edge_count / 6
    }
}

/// A GPU device and the pipelines this renderer needs.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::RenderPipeline,
    surface_section: wgpu::RenderPipeline,
    section_stencil: wgpu::RenderPipeline,
    section_cap: wgpu::RenderPipeline,
    ground_shadow: wgpu::RenderPipeline,
    ghost_surface: wgpu::RenderPipeline,
    ghost_edges: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    highlight_faces: wgpu::RenderPipeline,
    highlight_lines: wgpu::RenderPipeline,
    gizmo_xray: wgpu::RenderPipeline,
    gizmo_solid: wgpu::RenderPipeline,
    gizmo_sweep: wgpu::RenderPipeline,
    picking: wgpu::RenderPipeline,
    picking_section: wgpu::RenderPipeline,
    edge_colour: std::cell::Cell<[f32; 4]>,
    section_plane: std::cell::Cell<[f32; 4]>,
    material: std::cell::Cell<MaterialPreset>,
    camera_eye: std::cell::Cell<[f32; 4]>,
    ground_shadow_on: std::cell::Cell<bool>,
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
    section_cap_buffer: wgpu::Buffer,
    pick_cache: std::cell::RefCell<Option<PickCache>>,
    pick_readback: std::cell::RefCell<Option<wgpu::Buffer>>,
    frame_readback: std::cell::RefCell<Option<wgpu::Buffer>>,
    pick_passes: std::cell::Cell<u64>,
    ids: wgpu::Texture,
    pick_depth: wgpu::Texture,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    colour: wgpu::Texture,
    depth: wgpu::Texture,
    resolved: wgpu::Texture,
    width: u32,
    height: u32,
}

/// The frame as gpui draws it: an image in the atlas, with the channels swapped to BGRA.
///
/// This is part of the price of presenting an offscreen frame, so it lives next to the render
/// that produces it rather than in the shell: the cost a viewport pays is `render` plus this.
/// One frame of what the session describes, rendered here and encoded as PNG.
///
/// This is not a screen capture: no compositor, no other window and no pointer can be in the picture,
/// because the picture is the model projected by this renderer. `None` when this machine has no
/// adapter that can render at that size, which the command turns into a sentence.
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
    let renderer = Renderer::new_culling(width, height)?;
    let material = match style.material {
        crate::session::MaterialPreset::Clay => MaterialPreset::Clay,
        crate::session::MaterialPreset::Aluminum => MaterialPreset::Aluminum,
        crate::session::MaterialPreset::Slate => MaterialPreset::Slate,
        crate::session::MaterialPreset::Acrylic => MaterialPreset::Acrylic,
    };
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
    let eye = camera.eye();
    renderer.set_camera_eye([eye.x, eye.y, eye.z]);
    renderer.set_section_plane(style.section_plane);
    renderer.set_ground_shadow(style.ground_shadow);
    let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);
    let matrix = camera.view_projection(viewport)?;
    let mesh = renderer.upload(scene, camera, viewport);
    let pixels = renderer.render(&mesh, matrix);
    let (w, h) = renderer.size();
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

pub fn image_from(
    pixels: Vec<u8>,
    size: (u32, u32),
) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
    let buffer = image::RgbaImage::from_raw(size.0, size.1, pixels)?;
    let frames: smallvec::SmallVec<[image::Frame; 1]> =
        smallvec::smallvec![image::Frame::new(buffer)];
    Some(std::sync::Arc::new(gpui_kit::RenderImage::new(frames)))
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
    fn channel(value: u8) -> f32 {
        let value = f32::from(value) / 255.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    [channel(r), channel(g), channel(b), 1.0]
}

/// Whether the pass draws this entity, and therefore whether it counts for the numbering.
///
/// The identity pass numbers the entities it *draws*, so anything reading a pick back has to
/// number them the same way; a hidden entity in between shifts every answer after it.
pub fn drawn(entity: &cadio_viewer::SceneEntity) -> bool {
    entity.visible
}

impl Renderer {
    /// Open a renderer for a frame of this size, or `None` when the machine has no adapter.
    ///
    /// A renderer that cannot open is not an error: the caller keeps its CPU path, and a test
    /// machine without a GPU still runs.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        // Faces are closed solids with a stated material side, so the side away from the person is
        // not drawn at all: no two-sided shading of a body's inside, no fill rate spent on it, and the
        // depth buffer holds only surfaces that can be seen. `new_culling` is the same renderer, kept
        // as an explicit name so a probe can say what it is measuring.
        Self::with_cull(width, height, Some(wgpu::Face::Back))
    }

    /// The same renderer with back faces culled, so a probe can measure what culling would do to the
    /// silhouette *before* the application is allowed to do it.
    #[doc(hidden)]
    pub fn new_culling(width: u32, height: u32) -> Option<Self> {
        Self::with_cull(width, height, Some(wgpu::Face::Back))
    }

    fn with_cull(width: u32, height: u32, cull: Option<wgpu::Face>) -> Option<Self> {
        let (device, queue) = shared_device()?.clone();
        // A target larger than the adapter allows is scaled down rather than refused: the image
        // is drawn into the canvas's rect either way, so the cost of a small display limit is a
        // softer picture, not a missing one.
        let limit = device.limits().max_texture_dimension_2d;
        let longest = width.max(height);
        let (width, height) = if longest > limit {
            let factor = limit as f32 / longest as f32;
            (
                ((width as f32 * factor) as u32).max(1),
                ((height as f32 * factor) as u32).max(1),
            )
        } else {
            (width, height)
        };

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio surface"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let surface = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio surface"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_surface"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_surface"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: cull,
                // The view basis is (right, up, forward) with `right x up == -forward`, so the
                // projection mirrors handedness: a triangle wound counter-clockwise seen from the
                // material's outside arrives on screen clockwise. Stating that here is what lets a
                // back-face cull keep the side a person can see; with the default it kept the other.
                // Measured, not assumed: with `Ccw` a box in this scene draws the three faces the eye
                // can see (0 of 15,246 painted samples name a face pointing away); with `Cw` it
                // draws the three it cannot.
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                // The tie between an edge and the face it bounds is broken here rather than by a
                // nudge on the edge: a polygon offset moves a face a few depth-buffer units away
                // from the eye, which is the granularity of the buffer itself. The edge then wins
                // its own tie with no bias at all, and an edge *behind* another face still loses —
                // a constant nudge on the edges could not promise the second half, and did not.
                bias: wgpu::DepthBiasState {
                    constant: 5,
                    slope_scale: 2.5,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let surface_section = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio surface section"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_surface"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_surface_section"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 5,
                    slope_scale: 2.5,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        // The edge pass: the body's own lines, drawn into the same colour and depth as the
        // faces. An edge behind a wall is hidden by the same test that hides one wall behind
        // another, so nothing has to decide *which* face a line belongs to — which is what the
        // CPU culling got wrong. The bias brings a line forward by a depth unit or two so an
        // edge lying exactly on a face it bounds wins the tie instead of disappearing into it.
        let edges = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio edges"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_edge"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_edge"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                // The view basis is (right, up, forward) with `right x up == -forward`, so the
                // projection mirrors handedness: a triangle wound counter-clockwise seen from the
                // material's outside arrives on screen clockwise. Stating that here is what lets a
                // back-face cull keep the side a person can see; with the default it kept the other.
                // Measured, not assumed: with `Ccw` a box in this scene draws the three faces the eye
                // can see (0 of 15,246 painted samples name a face pointing away); with `Cw` it
                // draws the three it cannot.
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        // See-through is a second pair of pipelines rather than a flag: a pipeline cannot change
        // its depth test, and this one must draw what is behind. Blending is order-dependent, so
        // this is a drawing convention, not transparency — see the ADR.
        let ghost_surface = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio ghost faces"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_surface"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_ghost"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: cull,
                // The view basis is (right, up, forward) with `right x up == -forward`, so the
                // projection mirrors handedness: a triangle wound counter-clockwise seen from the
                // material's outside arrives on screen clockwise. Stating that here is what lets a
                // back-face cull keep the side a person can see; with the default it kept the other.
                // Measured, not assumed: with `Ccw` a box in this scene draws the three faces the eye
                // can see (0 of 15,246 painted samples name a face pointing away); with `Cw` it
                // draws the three it cannot.
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                // Translucent, and still occluded: the nearest surface writes depth, so nothing
                // behind it is blended over it. Without this the far side of a body was painted
                // on top of the near side, which read as inverted perspective.
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                // The tie between an edge and the face it bounds is broken here rather than by a
                // nudge on the edge: a polygon offset moves a face a few depth-buffer units away
                // from the eye, which is the granularity of the buffer itself. The edge then wins
                // its own tie with no bias at all, and an edge *behind* another face still loses —
                // a constant nudge on the edges could not promise the second half, and did not.
                bias: wgpu::DepthBiasState {
                    constant: 5,
                    slope_scale: 2.5,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let ghost_edges = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio ghost edges"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_edge"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_edge"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                // The view basis is (right, up, forward) with `right x up == -forward`, so the
                // projection mirrors handedness: a triangle wound counter-clockwise seen from the
                // material's outside arrives on screen clockwise. Stating that here is what lets a
                // back-face cull keep the side a person can see; with the default it kept the other.
                // Measured, not assumed: with `Ccw` a box in this scene draws the three faces the eye
                // can see (0 of 15,246 painted samples name a face pointing away); with `Cw` it
                // draws the three it cannot.
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                // An edge is drawn where the depth buffer says nothing nearer covers it — the same
                // rule as the shaded modes, so a rim behind a cap stays hidden.
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        // The selection is drawn by the same pass, from the same geometry, through the same
        // depth: a highlighted face behind the body is hidden like anything else. What is
        // selected is an identity, and the shader discards a fragment that is not it.
        let highlight_faces = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio highlight faces"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_face_identity"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_highlight_face"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: cull,
                // The view basis is (right, up, forward) with `right x up == -forward`, so the
                // projection mirrors handedness: a triangle wound counter-clockwise seen from the
                // material's outside arrives on screen clockwise. Stating that here is what lets a
                // back-face cull keep the side a person can see; with the default it kept the other.
                // Measured, not assumed: with `Ccw` a box in this scene draws the three faces the eye
                // can see (0 of 15,246 painted samples name a face pointing away); with `Cw` it
                // draws the three it cannot.
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let highlight_lines = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio highlight lines"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_highlight_edge"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_highlight_line"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                // The view basis is (right, up, forward) with `right x up == -forward`, so the
                // projection mirrors handedness: a triangle wound counter-clockwise seen from the
                // material's outside arrives on screen clockwise. Stating that here is what lets a
                // back-face cull keep the side a person can see; with the default it kept the other.
                // Measured, not assumed: with `Ccw` a box in this scene draws the three faces the eye
                // can see (0 of 15,246 painted samples name a face pointing away); with `Cw` it
                // draws the three it cannot.
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let section_stencil = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio section stencil"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_surface"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_section_stencil"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Always,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::DecrementWrap,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Always,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::IncrementWrap,
                    },
                    read_mask: 0xff,
                    write_mask: 0xff,
                },
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let section_cap = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio section cap"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_section_cap"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_section_cap"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Keep,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Keep,
                    },
                    read_mask: 0xff,
                    write_mask: 0x00,
                },
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let ground_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio ground shadow"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_ground_shadow"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: cull,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let gizmo_xray = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio gizmo xray"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_gizmo"),
                compilation_options: Default::default(),
                buffers: &[GIZMO_VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo_xray"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let gizmo_solid = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio gizmo solid"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_gizmo"),
                compilation_options: Default::default(),
                buffers: &[GIZMO_VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo_solid"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let gizmo_sweep = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio gizmo sweep"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_gizmo"),
                compilation_options: Default::default(),
                buffers: &[GIZMO_VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo_sweep"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        // The identity pass: no antialiasing, no colour, one integer per pixel. A pointer asks
        // for exactly one of them, which is why this is cheaper than any screen-space search.
        let picking = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio ids"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_id"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_id"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R32Uint,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: cull,
                // The view basis is (right, up, forward) with `right x up == -forward`, so the
                // projection mirrors handedness: a triangle wound counter-clockwise seen from the
                // material's outside arrives on screen clockwise. Stating that here is what lets a
                // back-face cull keep the side a person can see; with the default it kept the other.
                // Measured, not assumed: with `Ccw` a box in this scene draws the three faces the eye
                // can see (0 of 15,246 painted samples name a face pointing away); with `Cw` it
                // draws the three it cannot.
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: PICK_DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                // The tie between an edge and the face it bounds is broken here rather than by a
                // nudge on the edge: a polygon offset moves a face a few depth-buffer units away
                // from the eye, which is the granularity of the buffer itself. The edge then wins
                // its own tie with no bias at all, and an edge *behind* another face still loses —
                // a constant nudge on the edges could not promise the second half, and did not.
                bias: wgpu::DepthBiasState {
                    constant: 5,
                    slope_scale: 2.5,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let picking_section = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio ids section"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_id"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_id"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R32Uint,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: PICK_DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 5,
                    slope_scale: 2.5,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let section_cap_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio section cap"),
            size: (6 * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let (colour, depth, resolved) = targets(&device, width, height);
        let (ids, pick_depth) = pick_targets(&device, width, height);
        Some(Self {
            device,
            queue,
            surface,
            surface_section,
            section_stencil,
            section_cap,
            ground_shadow,
            ghost_surface,
            ghost_edges,
            edges,
            highlight_faces,
            highlight_lines,
            gizmo_xray,
            gizmo_solid,
            gizmo_sweep,
            picking,
            picking_section,
            edge_colour: std::cell::Cell::new(linear_edge(0x19, 0x1d, 0x24)),
            section_plane: std::cell::Cell::new([0.0; 4]),
            material: std::cell::Cell::new(MaterialPreset::Clay),
            camera_eye: std::cell::Cell::new([0.0; 4]),
            ground_shadow_on: std::cell::Cell::new(false),
            line_scale: std::cell::Cell::new(1.0),
            ghost: std::cell::Cell::new(false),
            faces: std::cell::Cell::new(true),
            edges_on: std::cell::Cell::new(true),
            highlights: std::cell::RefCell::new(Vec::new()),
            gizmos: std::cell::RefCell::new(GizmoBuffers::default()),
            section_cap_buffer,
            pick_cache: std::cell::RefCell::new(None),
            pick_readback: std::cell::RefCell::new(None),
            frame_readback: std::cell::RefCell::new(None),
            pick_passes: std::cell::Cell::new(0),
            ids,
            pick_depth,
            uniforms,
            bind_group,
            colour,
            depth,
            resolved,
            width,
            height,
        })
    }

    /// How finely the curved faces have to be drawn at this projection, in chords per band.
    ///
    /// The same rule the CPU frame uses — a chord every few pixels, and a piece per degree of
    /// turning — bucketed so a dolly does not rebuild the mesh on every frame.
    pub fn density(
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
    ) -> usize {
        scene
            .iter()
            .filter(|entity| drawn(entity))
            .flat_map(|entity| entity.bands.iter())
            .map(|band| band.segments(camera, viewport))
            .max()
            .unwrap_or(48)
            // Bucketed to eight chords, not to a power of two: rounding 360 up to 512 would spend
            // forty per cent more triangles to draw the same wall.
            .clamp(16, 512)
            .div_ceil(8)
            * 8
    }

    /// How finely the model's edges have to be drawn at this projection, in chords per curve.
    ///
    /// Tracked separately from curved bands so zooming in or fitting after a resize still
    /// re-uploads faceted circular edges even when `density` stays fixed at 360 or 48.
    pub fn edge_density(
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
    ) -> usize {
        scene
            .iter()
            .filter(|entity| drawn(entity))
            .flat_map(|entity| entity.edges.iter())
            .map(|curve| curve.segments(camera, viewport))
            .max()
            .unwrap_or(1)
            .clamp(1, 4096)
            .div_ceil(8)
            * 8
    }

    /// The scene as a vertex buffer. Call it when the model changes, not every frame.
    pub fn upload(
        &self,
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
    ) -> Mesh {
        let mut vertices: Vec<Vertex> = Vec::new();
        for (visible, entity) in scene.iter().filter(|entity| drawn(entity)).enumerate() {
            let visible = visible as u32;
            let start = vertices.len();
            // An identity has to say which entity as well as which face: two bodies both have
            // a face nought. The two are packed into one integer, which is what the id pass
            // writes and what a pick unpacks.
            push_entity_faces(&mut vertices, entity, visible);
            for (piece, band) in entity.bands.iter().enumerate() {
                let owner = entity.band_owners.get(piece).copied().unwrap_or(piece);
                // A band is drawn as finely as it is large on screen, not at a fixed rate: the
                // count comes from the projection, which is the difference between a wall and a
                // run of facets when a person zooms in.
                let segments = band.segments(camera, viewport);
                push_band(&mut vertices, band, pack(visible, owner), segments);
            }
            // An open surface has no material side, so culling would erase it whenever a person looks
            // from behind: it is carried twice, the second copy wound the other way round with its
            // normals flipped. A closed body — every face of the model — needs none of this.
            if !entity.closed {
                let owned: Vec<Vertex> = vertices[start..].to_vec();
                for triangle in owned.chunks(3) {
                    for vertex in [triangle[0], triangle[2], triangle[1]] {
                        vertices.push(Vertex {
                            normal: [-vertex.normal[0], -vertex.normal[1], -vertex.normal[2]],
                            ..vertex
                        });
                    }
                }
            }
        }
        let empty = vertices.is_empty();
        let (bounds_min, bounds_max) = if empty {
            ([0.0; 3], [0.0; 3])
        } else {
            mesh_bounds(&vertices)
        };
        if empty {
            // An empty scene still needs a buffer to bind.
            vertices.push(Vertex {
                position: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                id: 0,
                other: [0.0; 3],
                side: 0.0,
                edge_id: 0,
            });
        }
        let count = if empty { 0 } else { vertices.len() as u32 };
        let shadow_vertices = shadow_quad_vertices(bounds_min, bounds_max);
        let shadow_quad = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio shadow quad"),
                contents: bytemuck::cast_slice(&shadow_vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let vertices = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        // The lines are the faces' own boundaries: a box's twelve edges, a ring's four rims, a
        // tube's two. Taking them from the faces rather than from a separate edge list means the
        // line and the surface it bounds cannot disagree about where the body is — and every
        // line carries both the identity of the face it bounds and its own edge identity.
        let mut edge_vertices: Vec<Vertex> = Vec::new();
        for (visible, entity) in scene.iter().filter(|entity| drawn(entity)).enumerate() {
            let visible = visible as u32;
            // The lines are the model's own edges, sampled from the projection: a circle stays a
            // circle at any zoom. There is deliberately no fallback that synthesises them from the
            // faces' polygon boundaries — that fallback drew a cap's rim as its fifty-point ring
            // *and* drew the far side's rings through the body, because a boundary is not an edge
            // and carries no identity. A scene with no edges draws no lines.
            for (index, curve) in entity.edges.iter().enumerate() {
                // A scene that states its edges without owners still draws them: the identity falls
                // back to the first face, which is what a one-face body means.
                let owner = entity.edge_owners.get(index).copied().unwrap_or(0);
                let points = curve.sampled(camera, viewport);
                push_line(
                    &mut edge_vertices,
                    &points,
                    pack(visible, owner),
                    pack(visible, index),
                );
            }
        }
        let edge_count = edge_vertices.len() as u32;
        let edges = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio edges"),
                contents: bytemuck::cast_slice(&edge_vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        Mesh {
            generation: NEXT_MESH_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            vertices,
            count,
            edges,
            edge_count,
            bounds_min,
            bounds_max,
            shadow_quad,
        }
    }

    /// How many device pixels a logical pixel is, which is what a line's width is measured in.
    pub fn set_line_scale(&self, scale: f32) {
        self.line_scale.set(scale.max(0.25));
    }

    /// A line is a quarter of a logical pixel each side of its centre.
    fn half_line(&self) -> f32 {
        0.625 * self.line_scale.get()
    }

    /// Draw the model see-through: translucent faces and every edge, hidden ones included.
    pub fn set_ghost(&self, ghost: bool) {
        self.ghost.set(ghost);
    }

    /// Which parts of the model this pass draws: faces, edges, or both.
    pub fn set_parts(&self, faces: bool, edges: bool) {
        self.faces.set(faces);
        self.edges_on.set(edges);
    }

    /// Select the studio material preset used for surface shading (defaults to [`MaterialPreset::Clay`]).
    pub fn set_material(&self, preset: MaterialPreset) {
        self.material.set(preset);
    }

    /// Provide the world-space camera eye for view-dependent specular and Fresnel shading.
    pub fn set_camera_eye(&self, eye: [f32; 3]) {
        if eye.iter().all(|v| v.is_finite()) {
            self.camera_eye.set([eye[0], eye[1], eye[2], 1.0]);
        } else {
            self.camera_eye.set([0.0; 4]);
        }
    }

    /// Enable or disable the soft ground contact shadow under the scene (defaults to `false`).
    pub fn set_ground_shadow(&self, enabled: bool) {
        self.ground_shadow_on.set(enabled);
    }

    /// Replace the 3D viewport gizmo primitives rendered on top of the scene (defaults empty).
    pub fn set_gizmos(&self, primitives: &[GizmoPrimitive]) {
        let mut state = self.gizmos.borrow_mut();
        if state.primitives == primitives {
            return;
        }
        state.primitives.clear();
        state.primitives.extend_from_slice(primitives);
        if primitives.is_empty() {
            state.solid_buffer = None;
            state.solid_count = 0;
            state.sweep_buffer = None;
            state.sweep_count = 0;
            return;
        }
        let mut solid = Vec::new();
        let mut sweep = Vec::new();
        for primitive in primitives {
            tessellate_gizmo(primitive, &mut solid, &mut sweep);
        }
        state.solid_count = solid.len() as u32;
        state.solid_buffer = if solid.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio gizmos"),
                        contents: bytemuck::cast_slice(&solid),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
        state.sweep_count = sweep.len() as u32;
        state.sweep_buffer = if sweep.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio gizmo sweep"),
                        contents: bytemuck::cast_slice(&sweep),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Replace the active highlight list (up to [`MAX_HIGHLIGHTS`], first match wins).
    pub fn set_highlights(&self, highlights: &[Highlight]) {
        let mut stored = self.highlights.borrow_mut();
        stored.clear();
        stored.extend(highlights.iter().copied().take(MAX_HIGHLIGHTS));
    }

    /// What is selected: an identity packed the way a pick packs it, or zero for nothing.
    pub fn set_highlight(&self, identity: u32, rgba: [f32; 4]) {
        if identity == 0 || (identity >> 16) == 0 {
            self.set_highlights(&[]);
            return;
        }
        let (entity, face) = unpack(identity);
        self.set_highlights(&[Highlight {
            kind: HighlightKind::Face,
            entity,
            index: face,
            rgba,
        }]);
    }

    /// How many GPU identity passes this renderer has executed.
    pub fn pick_passes(&self) -> u64 {
        self.pick_passes.get()
    }

    /// The identity a pick packs: the drawn entity's index and the face inside it.
    pub fn identity(entity: u32, face: usize) -> u32 {
        pack(entity, face)
    }

    /// The colour the body's own edges are drawn in, as sRGB bytes.
    pub fn set_edge_colour(&self, rgb: (u8, u8, u8)) {
        self.edge_colour.set(linear_edge(rgb.0, rgb.1, rgb.2));
    }

    /// Set the GPU section clipping plane (`[0; 4]` disables section clipping).
    pub fn set_section_plane(&self, plane: [f32; 4]) {
        self.section_plane.set(plane);
    }

    fn section_active(&self) -> bool {
        let p = self.section_plane.get();
        p[0] * p[0] + p[1] * p[1] + p[2] * p[2] > 0.25
    }

    fn uniforms(&self, view_projection: [[f32; 4]; 4]) -> Uniforms {
        let stored = self.highlights.borrow();
        let highlight_count = stored.len().min(MAX_HIGHLIGHTS) as u32;
        let mut highlights = [bytemuck::Zeroable::zeroed(); MAX_HIGHLIGHTS];
        for (dst, src) in highlights.iter_mut().zip(stored.iter().copied()) {
            *dst = GpuHighlight::from(src);
        }
        let (material_albedo, material_params, material_extra) =
            self.material.get().studio_uniforms();
        Uniforms {
            // WGSL matrices are column-major and the viewer's is row-major, so it is
            // transposed on the way to the shader. Getting this wrong does not shift the
            // picture, it shears it: the first version drew a diagonal band across the
            // viewport and every other test still passed.
            view_projection: transpose(view_projection),
            light: [0.56, 0.76, 0.33, 0.0],
            edge_colour: self.edge_colour.get(),
            viewport: [self.width as f32, self.height as f32, self.half_line(), 0.0],
            clip_plane: self.section_plane.get(),
            camera_pos: self.camera_eye.get(),
            material_albedo,
            material_params,
            material_extra,
            highlight_count,
            _padding: [0; 3],
            highlights,
        }
    }

    fn ensure_readback<'a>(
        &self,
        slot: &'a std::cell::RefCell<Option<wgpu::Buffer>>,
        label: &'static str,
        size: u64,
    ) -> std::cell::RefMut<'a, wgpu::Buffer> {
        std::cell::RefMut::map(slot.borrow_mut(), |cached| {
            cached.get_or_insert_with(|| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })
            })
        })
    }

    /// Which face is under this pixel, or `None` where there is nothing.
    ///
    /// The identity is the face, not the triangle: every vertex of a curved wall carries its
    /// face's id, so a pointer anywhere on that wall answers with the same number.
    /// The full identity image is cached per `(mesh.generation, view_projection)` so repeated
    /// queries with a stationary camera and mesh need no GPU pass or blocking poll.
    pub fn pick(
        &self,
        mesh: &Mesh,
        view_projection: [[f32; 4]; 4],
        x: u32,
        y: u32,
    ) -> Option<(u32, u32)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let bits = matrix_bits(view_projection);
        let clip_bits = self.section_plane.get().map(f32::to_bits);
        let pixel_index = (y as usize) * (self.width as usize) + (x as usize);
        if let Some(cache) = self.pick_cache.borrow().as_ref()
            && cache.mesh_generation == mesh.generation
            && cache.matrix_bits == bits
            && cache.clip_bits == clip_bits
        {
            return unpack_pick(cache.ids[pixel_index]);
        }

        if mesh.count == 0 {
            *self.pick_cache.borrow_mut() = Some(PickCache {
                mesh_generation: mesh.generation,
                matrix_bits: bits,
                clip_bits,
                ids: vec![0; (self.width as usize) * (self.height as usize)],
            });
            return None;
        }

        self.queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&self.uniforms(view_projection)),
        );
        let ids_view = self.ids.create_view(&Default::default());
        let depth_view = self.pick_depth.create_view(&Default::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio ids"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio ids"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ids_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(if self.section_active() {
                &self.picking_section
            } else {
                &self.picking
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.draw(0..mesh.count, 0..1);
        }

        let unpadded = self.width * 4;
        let bytes_per_row = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = self.ensure_readback(
            &self.pick_readback,
            "cadio id readback",
            u64::from(bytes_per_row) * u64::from(self.height),
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.ids,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let mut ids = Vec::with_capacity((self.width as usize) * (self.height as usize));
        {
            let mapped = slice.get_mapped_range();
            let row_bytes = unpadded as usize;
            for row in 0..self.height as usize {
                let start = row * (bytes_per_row as usize);
                for &chunk in mapped[start..start + row_bytes].as_chunks::<4>().0 {
                    ids.push(u32::from_le_bytes(chunk));
                }
            }
        }
        readback.unmap();
        self.pick_passes.set(self.pick_passes.get() + 1);
        let answer = unpack_pick(ids[pixel_index]);
        *self.pick_cache.borrow_mut() = Some(PickCache {
            mesh_generation: mesh.generation,
            matrix_bits: bits,
            clip_bits,
            ids,
        });
        answer
    }

    /// Draw the uploaded mesh and return the frame as RGBA8, top row first.
    /// The size the target actually is, which is **not** always the size that was asked for: an adapter
    /// with a 2048 limit clamps a larger request, and a frame read back at the asked-for size would then
    /// be the wrong number of bytes for its dimensions.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn render(&self, mesh: &Mesh, view_projection: [[f32; 4]; 4]) -> Vec<u8> {
        let (width, height) = (self.width, self.height);
        self.queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&self.uniforms(view_projection)),
        );

        let ghost = self.ghost.get();
        let faces = self.faces.get();
        let edges_on = self.edges_on.get();
        let section_active = self.section_active();
        if section_active && mesh.count > 0 && !ghost && faces {
            let cap = section_cap_quad(self.section_plane.get(), mesh.bounds_min, mesh.bounds_max);
            self.queue
                .write_buffer(&self.section_cap_buffer, 0, bytemuck::cast_slice(&cap));
        }

        let (has_face_highlights, has_any_highlights) = {
            let highlights = self.highlights.borrow();
            (
                highlights
                    .iter()
                    .any(|h| matches!(h.kind, HighlightKind::Face | HighlightKind::Entity)),
                !highlights.is_empty(),
            )
        };

        let colour_view = self.colour.create_view(&Default::default());
        let depth_view = self.depth.create_view(&Default::default());
        let resolved_view = self.resolved.create_view(&Default::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour_view,
                    resolve_target: Some(&resolved_view),
                    ops: wgpu::Operations {
                        // Transparent, not a colour: the frame is drawn *over* the sheet and the
                        // ground grid, and an opaque clear hides both — which is what a person
                        // saw as "the scene went grey and the grid vanished".
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if mesh.count > 0 && !ghost && faces {
                if section_active {
                    pass.set_pipeline(&self.surface_section);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(0..mesh.count, 0..1);

                    pass.set_pipeline(&self.section_stencil);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(0..mesh.count, 0..1);

                    pass.set_pipeline(&self.section_cap);
                    pass.set_stencil_reference(0);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                    pass.draw(0..6, 0..1);
                } else {
                    pass.set_pipeline(&self.surface);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(0..mesh.count, 0..1);
                }
            }
            if self.ground_shadow_on.get() && mesh.count > 0 && faces && !ghost && !section_active {
                pass.set_pipeline(&self.ground_shadow);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.shadow_quad.slice(..));
                pass.draw(0..6, 0..1);
            }
            if mesh.count > 0 && ghost {
                pass.set_pipeline(&self.ghost_surface);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.count, 0..1);
            }
            // The lines go through the same depth attachment the faces just filled, which is the
            // whole point: occlusion is the hardware's answer, not a comparison of a face's mean
            // depth against a chord's.
            if has_face_highlights && mesh.count > 0 && (faces || ghost) {
                pass.set_pipeline(&self.highlight_faces);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.count, 0..1);
            }
            if mesh.edge_count > 0 && (edges_on || ghost) {
                let pipeline = if ghost {
                    &self.ghost_edges
                } else {
                    &self.edges
                };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            if has_any_highlights && mesh.edge_count > 0 && (edges_on || faces || ghost) {
                pass.set_pipeline(&self.highlight_lines);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            let gizmos = self.gizmos.borrow();
            if gizmos.solid_count > 0
                && let Some(ref solid_buffer) = gizmos.solid_buffer
            {
                pass.set_pipeline(&self.gizmo_xray);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);

                pass.set_pipeline(&self.gizmo_solid);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);
            }
            if gizmos.sweep_count > 0
                && let Some(ref sweep_buffer) = gizmos.sweep_buffer
            {
                pass.set_pipeline(&self.gizmo_sweep);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, sweep_buffer.slice(..));
                pass.draw(0..gizmos.sweep_count, 0..1);
            }
        }

        // A texture copy's row pitch must be a multiple of 256 bytes, so the readback buffer is
        // padded and the padding is stripped when the frame becomes an image.
        let unpadded = width * 4;
        let bytes_per_row = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = self.ensure_readback(
            &self.frame_readback,
            "cadio readback",
            u64::from(bytes_per_row) * u64::from(height),
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.resolved,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let mut frame = Vec::with_capacity((unpadded * height) as usize);
        {
            let mapped = slice.get_mapped_range();
            for row in 0..height {
                let start = (row * bytes_per_row) as usize;
                frame.extend_from_slice(&mapped[start..start + unpadded as usize]);
            }
        }
        readback.unmap();
        frame
    }
}

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
const PICK_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// How a vertex is laid out, for both the shading pass and the identity pass.
const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<Vertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &[
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: 24,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 28,
            shader_location: 3,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32,
            offset: 40,
            shader_location: 4,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: 44,
            shader_location: 5,
        },
    ],
};

/// Vertex layout for 3D viewport gizmo meshes.
const GIZMO_VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<GizmoVertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &[
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 24,
            shader_location: 2,
        },
    ],
};

/// One integer per pixel: the face under the pointer, or zero for nothing.
fn pick_targets(device: &wgpu::Device, width: u32, height: u32) -> (wgpu::Texture, wgpu::Texture) {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let ids = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadio ids"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadio pick depth"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: PICK_DEPTH,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    (ids, depth)
}
const SAMPLES: u32 = 4;

static SOFTWARE_ADAPTER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the active wgpu device is a CPU software rasterizer (such as Mesa lavapipe).
pub fn is_software_adapter() -> bool {
    let _ = shared_device();
    SOFTWARE_ADAPTER.load(std::sync::atomic::Ordering::Relaxed)
}

/// One device and queue for the process.
///
/// A device costs tens of milliseconds to open, and a window, a test and a screenshot all want
/// one. Opening it once means the second renderer is cheap; a machine without an adapter
/// answers `None` once, and every caller keeps its fallback.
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
                }))
                .or_else(|_| {
                    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::LowPower,
                        compatible_surface: None,
                        force_fallback_adapter: true,
                    }))
                }) {
                    Ok(adapter) => adapter,
                    Err(error) => {
                        eprintln!("cadio-gpu: no adapter available: {error}");
                        return None;
                    }
                };
            let is_cpu = adapter.get_info().device_type == wgpu::DeviceType::Cpu;
            SOFTWARE_ADAPTER.store(is_cpu, std::sync::atomic::Ordering::Relaxed);
            let (device, queue) =
                match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("cadio"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults(),
                    memory_hints: wgpu::MemoryHints::Performance,
                    trace: wgpu::Trace::Off,
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                })) {
                    Ok(pair) => pair,
                    Err(error) => {
                        eprintln!(
                            "cadio-gpu: device request failed on {:?}: {error}",
                            adapter.get_info()
                        );
                        return None;
                    }
                };
            // A validation error is a bug, not a warning: say so rather than drawing nothing.
            device.on_uncaptured_error(std::sync::Arc::new(|error| {
                eprintln!("cadio-gpu: {error}");
            }));
            Some((device, queue))
        })
        .as_ref()
}

/// The targets one frame needs, made once and reused.
fn targets(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::Texture, wgpu::Texture) {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let colour = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadio colour"),
        size,
        mip_level_count: 1,
        sample_count: SAMPLES,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadio depth"),
        size,
        mip_level_count: 1,
        sample_count: SAMPLES,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let resolved = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadio resolved"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    (colour, depth, resolved)
}

const SHADER: &str = r#"
struct Highlight {
    identity: u32,
    kind: u32,
    pad0: u32,
    pad1: u32,
    colour: vec4<f32>,
};

struct Uniforms {
    view_projection: mat4x4<f32>,
    light: vec4<f32>,
    edge_colour: vec4<f32>,
    viewport: vec4<f32>,
    clip_plane: vec4<f32>,
    camera_pos: vec4<f32>,
    material_albedo: vec4<f32>,
    material_params: vec4<f32>,
    material_extra: vec4<f32>,
    highlight_count: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
    highlights: array<Highlight, 64u>,
};
@group(0) @binding(0) var<uniform> uniforms: Uniforms;

fn clipped(world_pos: vec3<f32>) -> bool {
    return dot(world_pos, uniforms.clip_plane.xyz) + uniforms.clip_plane.w > 0.0;
}

fn view_dir(world_pos: vec3<f32>) -> vec3<f32> {
    if (uniforms.camera_pos.w > 0.5) {
        let to_eye = uniforms.camera_pos.xyz - world_pos;
        let len_sq = dot(to_eye, to_eye);
        if (len_sq > 1.0e-8) {
            return to_eye * inverseSqrt(len_sq);
        }
    }
    return normalize(vec3<f32>(0.57735, 0.57735, 0.57735));
}

fn shade_studio(n: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let l_key = normalize(uniforms.light.xyz);
    let l_fill = normalize(vec3<f32>(-0.62, -0.28, -0.73));
    let l_rim = normalize(vec3<f32>(-0.48, 0.58, -0.66));

    // Wrapped studio key/fill/rim diffuse terms so curved fillets and spheres grade smoothly.
    let ndl_key = dot(n, l_key);
    let k_diff = clamp((ndl_key + 0.62) / 1.62, 0.0, 1.0);
    let k_soft = k_diff * k_diff * (3.0 - 2.0 * k_diff) * 0.30 + k_diff * 0.70;
    let f_diff = dot(n, l_fill) * 0.5 + 0.5;
    let r_diff = pow(max(dot(n, l_rim) * 0.5 + 0.5, 0.0), 1.35);

    // Two-tone hemisphere sky/ground irradiance ambient.
    let hemi = 0.5 + 0.5 * n.y;
    let sky_col = vec3<f32>(1.00, 1.02, 1.06);
    let ground_col = vec3<f32>(0.64, 0.66, 0.70);
    let hemi_irrad = mix(ground_col, sky_col, hemi);

    let key_col = vec3<f32>(1.03, 1.00, 0.96);
    let fill_col = vec3<f32>(0.86, 0.93, 1.04);
    let rim_col = vec3<f32>(0.93, 0.97, 1.05);

    let base = uniforms.material_albedo.rgb;
    let amb = uniforms.material_albedo.a;
    let spec_k = uniforms.material_params.x;
    let shininess = uniforms.material_params.y;
    let fres_k = uniforms.material_params.z;
    let key_w = uniforms.material_params.w;
    let metalness = uniforms.material_extra.x;
    let rim_w = uniforms.material_extra.y;
    let broad_spec_k = uniforms.material_extra.z;
    let broad_shininess = uniforms.material_extra.w;

    let rem = max(1.0 - amb - key_w - rim_w, 0.0);
    let fill_w = rem * 0.56;
    let hemi_w = rem * 0.44;

    let v = view_dir(world_pos);
    let ndv = max(dot(n, v), 0.0);
    let h_key = normalize(l_key + v);
    let h_rim = normalize(l_rim + v);

    // Material-tuned dual specular lobes (crisp primary + broad satin sheen) and rim highlight.
    let spec_primary = pow(max(dot(n, h_key), 0.0), shininess) * spec_k;
    let spec_broad = pow(max(dot(n, h_key), 0.0), broad_shininess) * broad_spec_k;
    let spec_rim = pow(max(dot(n, h_rim), 0.0), max(shininess * 0.45, 8.0)) * (spec_k * 0.22);

    let metal_tint = mix(vec3<f32>(1.0), clamp(base * 1.18, vec3<f32>(0.0), vec3<f32>(1.0)), metalness);
    let spec_total = (spec_primary + spec_broad) * key_col * metal_tint + spec_rim * rim_col * metal_tint;

    // Physically plausible Fresnel grazing rim gated by studio key + rim wrap.
    let fres_curve = pow(1.0 - ndv, 3.2);
    let fres_gate = 0.28 + 0.42 * k_soft + 0.30 * r_diff;
    let fres_tint = mix(fill_col, mix(fill_col, base * 1.25, 0.55), metalness);
    let fres = fres_curve * fres_k * fres_gate * fres_tint;

    let diffuse_scale = 1.0 - 0.34 * metalness;
    let diffuse = base * diffuse_scale
        * (vec3<f32>(amb)
            + key_w * k_soft * key_col
            + fill_w * f_diff * fill_col
            + rim_w * r_diff * rim_col
            + hemi_w * hemi_irrad);
    return diffuse + spec_total + fres;
}

struct In {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) id: u32,
    @location(3) other: vec3<f32>,
    @location(4) side: f32,
    @location(5) edge_id: u32,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
};

struct HOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
    @location(1) @interpolate(flat) edge_id: u32,
    @location(2) world_pos: vec3<f32>,
};

@vertex
fn vs_face_identity(in: In) -> HOut {
    var out: HOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.id = in.id;
    out.edge_id = in.edge_id;
    out.world_pos = in.position;
    return out;
}

@fragment
fn fs_highlight_face(in: HOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    var hit = false;
    var colour = vec4<f32>(0.0);
    let count = min(uniforms.highlight_count, 64u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let h = uniforms.highlights[i];
        let matches_face = h.kind == 1u && in.id == h.identity;
        let matches_entity = h.kind == 3u && (in.id >> 16u) == (h.identity >> 16u);
        if (matches_face || matches_entity) {
            hit = true;
            colour = vec4<f32>(h.colour.bgr, h.colour.a);
            break;
        }
    }
    if (!hit) {
        discard;
    }
    return colour;
}

@fragment
fn fs_highlight_line(in: HOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    var hit = false;
    var colour = vec4<f32>(0.0);
    let count = min(uniforms.highlight_count, 64u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let h = uniforms.highlights[i];
        let matches_face = h.kind == 1u && in.id == h.identity;
        let matches_edge = h.kind == 2u && in.edge_id == h.identity;
        let matches_entity = h.kind == 3u && (in.id >> 16u) == (h.identity >> 16u);
        if (matches_face || matches_edge || matches_entity) {
            hit = true;
            colour = vec4<f32>(h.colour.bgr, min(max(h.colour.a, h.colour.a * 2.2), 1.0));
            break;
        }
    }
    if (!hit) {
        discard;
    }
    return colour;
}

@vertex
fn vs_surface(in: In) -> Out {
    var out: Out;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_pos = in.position;
    return out;
}

fn expand(in: In, nudge: f32) -> HOut {
    var out: HOut;
    let clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    let other = uniforms.view_projection * vec4<f32>(in.other, 1.0);
    let size = uniforms.viewport.xy;
    let w_a = select(clip.w, 1.0e-5, abs(clip.w) < 1.0e-5);
    let w_b = select(other.w, 1.0e-5, abs(other.w) < 1.0e-5);
    let a = (clip.xy / w_a) * size * 0.5;
    let b = (other.xy / w_b) * size * 0.5;
    var along = b - a;
    let length_ = length(along);
    if (length_ < 1.0e-6) {
        along = vec2<f32>(1.0, 0.0);
    } else {
        along = along / length_;
    }
    let across = vec2<f32>(-along.y, along.x);
    let half_w = uniforms.viewport.z;
    // Slight cap extension seals polyline joints on curved arcs and fillets without widening lines.
    let offset = across * in.side * half_w - along * (0.28 * half_w);
    let shifted = clip.xy + (offset * 2.0 / size) * clip.w;
    var expanded = vec4<f32>(shifted.x, shifted.y, clip.z, clip.w);
    // A rim lies exactly on the face it bounds; a hair in front wins that tie, which is what
    // `LessEqual` alone could not do once the polygon's interpolated depth sat a hair nearer.
    expanded.z = clip.z - nudge * clip.w;
    out.clip = expanded;
    out.id = in.id;
    out.edge_id = in.edge_id;
    out.world_pos = in.position;
    return out;
}

@vertex
fn vs_edge(in: In) -> HOut {
    // No nudge: the face it bounds is offset away from the eye instead, so the edge wins its own
    // tie and still loses to a face that is genuinely in front of it. A constant nudge here was
    // larger than a body's whole depth span — the projection's near and far planes are the camera
    // distance times 0.01 and 100 — so every edge won against every face, and a far rim was drawn
    // across the wall that hides it.
    return expand(in, 0.0);
}

@vertex
fn vs_highlight_edge(in: In) -> HOut {
    // A highlight's outline is not the body's edge: it must lose to anything in front of it, so
    // it gets no nudge. Without this it painted 492 pixels over the nearer body.
    return expand(in, 0.0);
}

struct IdOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) id: u32,
    @location(1) world_pos: vec3<f32>,
};

@vertex
fn vs_id(in: In) -> IdOut {
    var out: IdOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.id = in.id;
    out.world_pos = in.position;
    return out;
}

@fragment
fn fs_id(in: IdOut) -> @location(0) u32 {
    if (clipped(in.world_pos)) {
        discard;
    }
    return in.id;
}

@fragment
fn fs_ghost(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let n = normalize(in.normal);
    let l = normalize(uniforms.light.xyz);
    let towards = dot(n, l) * 0.5 + 0.5;
    let base = vec3<f32>(0.62, 0.65, 0.70);
    let shade = base * (0.58 + 0.42 * towards);
    return vec4<f32>(shade.bgr, 0.35);
}

@fragment
fn fs_edge(in: HOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    // Blue, green, red: the atlas's order, which the face shader also writes.
    return vec4<f32>(uniforms.edge_colour.bgr, 1.0);
}

@fragment
fn fs_surface(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let n = normalize(in.normal);
    let shade = shade_studio(n, in.world_pos);
    // The atlas wants its channels as blue, green, red. Swizzling here costs nothing; doing it
    // on the way out cost 46 ms a frame, because a debug-build byte swap over five million
    // bytes is not free and the viewport pays it every paint.
    return vec4<f32>(shade.b, shade.g, shade.r, 1.0);
}

@fragment
fn fs_surface_section(in: Out, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    var n = normalize(in.normal);
    if (!front_facing) {
        n = -n;
    }
    if (front_facing) {
        let shade = shade_studio(n, in.world_pos);
        return vec4<f32>(shade.b, shade.g, shade.r, 1.0);
    } else {
        let l = normalize(uniforms.light.xyz);
        let towards = dot(n, l) * 0.5 + 0.5;
        let base = vec3<f32>(0.36, 0.43, 0.54);
        let shade = base * (0.50 + 0.35 * towards);
        return vec4<f32>(shade.b, shade.g, shade.r, 1.0);
    }
}

@fragment
fn fs_section_stencil(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    return vec4<f32>(0.0);
}

struct CapOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) pitch: f32,
};

@vertex
fn vs_section_cap(in: In) -> CapOut {
    var out: CapOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_pos = in.position;
    out.pitch = in.side;
    return out;
}

@fragment
fn fs_section_cap(in: CapOut) -> @location(0) vec4<f32> {
    let n = normalize(uniforms.clip_plane.xyz);
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.x) < 0.9);
    let u = normalize(cross(n, helper));
    let v = cross(n, u);
    let pitch = max(in.pitch, 0.05);
    let diag = (dot(in.world_pos, u) + dot(in.world_pos, v)) / pitch;
    let fw = max(fwidth(diag), 1.0e-4);
    let dist = abs(fract(diag + 0.5) - 0.5);
    let stripe_half = 0.085;
    let stripe = 1.0 - smoothstep(stripe_half - fw, stripe_half + fw, dist);
    let aa_fade = 1.0 - smoothstep(0.25, 0.45, fw);
    let hatch = stripe * aa_fade;

    let l_key = normalize(uniforms.light.xyz);
    let orient = 0.88 + 0.12 * (dot(n, l_key) * 0.5 + 0.5);
    let fill_tint = vec3<f32>(0.29, 0.35, 0.43) * orient;
    let stripe_tint = vec3<f32>(0.10, 0.13, 0.18) * orient;
    let colour = mix(fill_tint, stripe_tint, hatch);
    return vec4<f32>(colour.b, colour.g, colour.r, 1.0);
}

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) inner: vec2<f32>,
};

@vertex
fn vs_shadow(in: In) -> ShadowOut {
    var out: ShadowOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.uv = in.normal.xy;
    out.inner = in.other.xy;
    return out;
}

@fragment
fn fs_ground_shadow(in: ShadowOut) -> @location(0) vec4<f32> {
    let a = abs(in.uv);
    let d_contact = pow(pow(a.x, 2.4) + pow(a.y, 2.4), 1.0 / 2.4);
    let inner = clamp(min(in.inner.x, in.inner.y) * 0.35, 0.10, 0.45);
    let contact_fade = 1.0 - smoothstep(inner, 0.94, d_contact);
    // Subtle directional key-light penumbra shifted opposite the upper-right studio key (+X, +Z).
    let dir_uv = in.uv + vec2<f32>(0.14, 0.08);
    let d_dir = length(dir_uv * vec2<f32>(1.14, 1.16));
    let penumbra = 1.0 - smoothstep(0.14, 0.96, d_dir);
    let fade = clamp(contact_fade * contact_fade * 0.68 + penumbra * penumbra * 0.32, 0.0, 1.0);
    let alpha = 0.22 * fade;
    if (alpha <= 1.0e-4) {
        discard;
    }
    let shadow = vec3<f32>(0.002, 0.0025, 0.0035);
    return vec4<f32>(shadow.bgr, alpha);
}

struct GizmoIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

struct GizmoOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

@vertex
fn vs_gizmo(in: GizmoIn) -> GizmoOut {
    var out: GizmoOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_pos = in.position;
    out.colour = in.colour;
    return out;
}

fn shade_gizmo(n: vec3<f32>, world_pos: vec3<f32>, base: vec3<f32>) -> vec3<f32> {
    let l_key = normalize(uniforms.light.xyz);
    let l_fill = normalize(vec3<f32>(-0.60, -0.35, -0.72));
    let k_diff = dot(n, l_key) * 0.5 + 0.5;
    let f_diff = dot(n, l_fill) * 0.5 + 0.5;
    let v = view_dir(world_pos);
    let h = normalize(l_key + v);
    let spec = pow(max(dot(n, h), 0.0), 40.0) * 0.32;
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * 0.14;
    return base * (0.34 + 0.52 * k_diff + 0.14 * f_diff) + vec3<f32>(spec + rim * 0.45);
}

@fragment
fn fs_gizmo_xray(in: GizmoOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let lit = shade_gizmo(n, in.world_pos, in.colour.rgb);
    return vec4<f32>(lit.b, lit.g, lit.r, in.colour.a * 0.28);
}

@fragment
fn fs_gizmo_solid(in: GizmoOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let lit = shade_gizmo(n, in.world_pos, in.colour.rgb);
    return vec4<f32>(lit.b, lit.g, lit.r, in.colour.a);
}

@fragment
fn fs_gizmo_sweep(in: GizmoOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.colour.b, in.colour.g, in.colour.r, in.colour.a * 0.24);
}
"#;

/// One integer for an entity and a face inside it.
///
/// A body's faces are numbered from zero, so the entity has to be in the number too; sixteen bits
/// of each is more than any body this kernel builds has faces.
fn pack(entity: u32, face: usize) -> u32 {
    ((entity + 1) << 16) | ((face as u32) & 0xffff)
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

/// One polygon as triangles, with the polygon's own normal.
/// The outward normal of a point on a cylinder about `origin` along `axis`: radial, so a trimmed
/// patch of that cylinder shades as the curve it is rather than as one flat facet.
pub fn radial_normal(
    point: cadio_viewer::Vec3,
    origin: cadio_viewer::Vec3,
    axis: cadio_viewer::Vec3,
) -> Option<[f32; 3]> {
    let radial = point - origin;
    let along = axis * radial.dot(axis);
    let outward = radial - along;
    outward
        .normalize()
        .map(|normal| [normal.x, normal.y, normal.z])
}

fn push_entity_faces(vertices: &mut Vec<Vertex>, entity: &cadio_viewer::SceneEntity, visible: u32) {
    // Only build a per-face vertex normal table when an entity carries axis-free triangulated
    // surfaces (fillets/tori, spheres, revolutions, NURBS) so shared vertices interpolate smoothly
    // within each face without crossing sharp crease boundaries between distinct face owners.
    let mut has_tri_meshes = false;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for (piece, ring) in entity.faces.iter().enumerate() {
        let axis = entity.face_axes.get(piece).copied().flatten();
        if axis.is_none() && ring.len() == 3 && ring.iter().all(|point| point.is_finite()) {
            has_tri_meshes = true;
            for p in ring {
                min[0] = min[0].min(p.x);
                min[1] = min[1].min(p.y);
                min[2] = min[2].min(p.z);
                max[0] = max[0].max(p.x);
                max[1] = max[1].max(p.y);
                max[2] = max[2].max(p.z);
            }
        }
    }
    let smooth_normals = if has_tri_meshes {
        let diag =
            ((max[0] - min[0]).powi(2) + (max[1] - min[1]).powi(2) + (max[2] - min[2]).powi(2))
                .sqrt();
        let cell = (diag * 1.0e-5).max(1.0e-6);
        let mut accum: std::collections::BTreeMap<(usize, [i64; 3]), [f32; 3]> =
            std::collections::BTreeMap::new();
        for (piece, ring) in entity.faces.iter().enumerate() {
            let axis = entity.face_axes.get(piece).copied().flatten();
            if axis.is_some() || ring.len() != 3 || !ring.iter().all(|point| point.is_finite()) {
                continue;
            }
            let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
            let a = [ring[0].x, ring[0].y, ring[0].z];
            let b = [ring[1].x, ring[1].y, ring[1].z];
            let c = [ring[2].x, ring[2].y, ring[2].z];
            let area_n = cross(sub(b, a), sub(c, a));
            if dot(area_n, area_n) <= 1.0e-20 {
                continue;
            }
            for p in [a, b, c] {
                let key = (
                    owner,
                    [
                        (p[0] / cell).round() as i64,
                        (p[1] / cell).round() as i64,
                        (p[2] / cell).round() as i64,
                    ],
                );
                let entry = accum.entry(key).or_insert([0.0; 3]);
                entry[0] += area_n[0];
                entry[1] += area_n[1];
                entry[2] += area_n[2];
            }
        }
        Some((cell, accum))
    } else {
        None
    };

    for (piece, ring) in entity.faces.iter().enumerate() {
        let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
        let axis = entity.face_axes.get(piece).copied().flatten();
        let id = pack(visible, owner);
        if axis.is_none()
            && ring.len() == 3
            && ring.iter().all(|point| point.is_finite())
            && let Some((cell, ref accum)) = smooth_normals
        {
            let flat = newell(ring);
            for point in ring {
                let position = [point.x, point.y, point.z];
                let key = (
                    owner,
                    [
                        (position[0] / cell).round() as i64,
                        (position[1] / cell).round() as i64,
                        (position[2] / cell).round() as i64,
                    ],
                );
                let normal = accum
                    .get(&key)
                    .copied()
                    .filter(|n| dot(*n, *n) > 1.0e-18)
                    .map(normalize)
                    .filter(|n| dot(*n, flat) > 0.25)
                    .unwrap_or(flat);
                vertices.push(Vertex {
                    position,
                    normal,
                    id,
                    other: position,
                    side: 0.0,
                    edge_id: 0,
                });
            }
        } else {
            push_polygon(vertices, ring, id, axis);
        }
    }
}

fn push_polygon(
    vertices: &mut Vec<Vertex>,
    ring: &[cadio_viewer::Vec3],
    id: u32,
    axis: Option<(cadio_viewer::Vec3, cadio_viewer::Vec3)>,
) {
    // The CPU frame drops an outline it cannot project; the GPU has to drop it too, or one
    // point that is not finite rasterises as a triangle across the whole target.
    if ring.len() < 3 || !ring.iter().all(|point| point.is_finite()) {
        return;
    }
    let flat = newell(ring);
    for index in 1..ring.len() - 1 {
        for point in [ring[0], ring[index], ring[index + 1]] {
            let position = [point.x, point.y, point.z];
            // A trimmed piece of a cylinder is a ring of points but not a plane: its normal is
            // radial from the axis, so the patch shades as the curved surface it is instead of
            // as one flat facet.
            let normal = match axis {
                Some((origin, direction)) => {
                    radial_normal(point, origin, direction).unwrap_or(flat)
                }
                None => flat,
            };
            vertices.push(Vertex {
                position,
                normal,
                id,
                other: position,
                side: 0.0,
                edge_id: 0,
            });
        }
    }
}

/// One polyline as two triangles per segment: a line has no width in wgpu, so each corner
/// carries the segment's other end and its side, and the shader expands it.
fn push_line(vertices: &mut Vec<Vertex>, points: &[cadio_viewer::Vec3], id: u32, edge_id: u32) {
    if points.len() < 2 || !points.iter().all(|point| point.is_finite()) {
        return;
    }
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let line = |point: cadio_viewer::Vec3, other: cadio_viewer::Vec3, side: f32| Vertex {
            position: [point.x, point.y, point.z],
            normal: [0.0, 0.0, 1.0],
            id,
            other: [other.x, other.y, other.z],
            side,
            edge_id,
        };
        // The shader derives `across` from the segment's direction, and a vertex at the *far*
        // end sees that direction reversed — so its side has to be negated to name the same
        // physical side. Without that, both triangles landed on one side of the segment and the
        // drawn band was exactly half the width the uniform asked for.
        for (point, other, side) in [
            (start, end, -1.0),
            (start, end, 1.0),
            (end, start, -1.0),
            (start, end, -1.0),
            (end, start, -1.0),
            (end, start, 1.0),
        ] {
            vertices.push(line(point, other, side));
        }
    }
}

/// One curved band, as triangles whose normals are the surface's own radial directions.
///
/// The normals are evaluated from the surface, not from the triangle: that is the whole point
/// of moving this to the GPU. Each corner gets the normal the wall really has there, so the
/// fragment shader's interpolation shades the wall continuously even across a piece boundary.
/// A band's triangles, as position and normal, in the order they must be wound for the side the
/// material is on.
///
/// Split out from the vertex upload so the geometry can be asked which way its triangles face
/// without a GPU: the material's side is a fact about the model, and a triangle whose right-hand
/// normal points the other way is a face drawn inside out — the reason a back-face cull could not be
/// switched on before this existed. The winding is *measured* (the quad's own normal against the
/// radial the material lies on), not derived from a convention about handedness.
pub fn band_vertices(band: &cadio_viewer::SceneBand, segments: usize) -> Vec<([f32; 3], [f32; 3])> {
    let finite = |point: cadio_viewer::Vec3| point.is_finite();
    if !finite(band.low)
        || !finite(band.high)
        || !finite(band.normal)
        || !band.low_radius.is_finite()
        || !band.high_radius.is_finite()
        || !band.start.is_finite()
        || !band.span.is_finite()
    {
        return Vec::new();
    }
    let segments = segments.clamp(8, 512);
    let axis = normalize([band.normal.x, band.normal.y, band.normal.z]);
    let (u, v) = basis(axis);
    let at = |centre: cadio_viewer::Vec3, radius: f32, angle: f32| {
        let (sin, cos) = angle.sin_cos();
        [
            centre.x + radius * (cos * u[0] + sin * v[0]),
            centre.y + radius * (cos * u[1] + sin * v[1]),
            centre.z + radius * (cos * u[2] + sin * v[2]),
        ]
    };
    let low_centre = [band.low.x, band.low.y, band.low.z];
    let high_centre = [band.high.x, band.high.y, band.high.z];
    // Radial from the axis, pointed the way the material's outside is: out for a boss, in for a bore.
    let radial_at = |point: [f32; 3], centre: [f32; 3]| {
        let out = sub(point, centre);
        let across = sub(out, scale(axis, dot(out, axis)));
        let radial = normalize(across);
        if band.outward {
            radial
        } else {
            scale(radial, -1.0)
        }
    };
    let mut triangles: Vec<([f32; 3], [f32; 3])> = Vec::with_capacity(segments * 6);
    for index in 0..segments {
        let a0 = band.start + band.span * index as f32 / segments as f32;
        let a1 = band.start + band.span * (index + 1) as f32 / segments as f32;
        let low0 = at(band.low, band.low_radius, a0);
        let low1 = at(band.low, band.low_radius, a1);
        let high0 = at(band.high, band.high_radius, a0);
        let high1 = at(band.high, band.high_radius, a1);
        let want = radial_at(low0, low_centre);
        let turns = cross(sub(low1, low0), sub(high1, low0));
        let corners = if dot(turns, want) > 0.0 {
            [
                (low0, low_centre),
                (low1, low_centre),
                (high1, high_centre),
                (low0, low_centre),
                (high1, high_centre),
                (high0, high_centre),
            ]
        } else {
            [
                (low0, low_centre),
                (high1, high_centre),
                (low1, low_centre),
                (low0, low_centre),
                (high0, high_centre),
                (high1, high_centre),
            ]
        };
        for (point, centre) in corners {
            triangles.push((point, radial_at(point, centre)));
        }
    }
    triangles
}

fn push_band(vertices: &mut Vec<Vertex>, band: &cadio_viewer::SceneBand, id: u32, segments: usize) {
    for (position, normal) in band_vertices(band, segments) {
        vertices.push(Vertex {
            position,
            normal,
            id,
            other: position,
            side: 0.0,
            edge_id: 0,
        });
    }
}

/// Two unit vectors across an axis.
fn basis(axis: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let helper = if axis[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = normalize(cross(axis, helper));
    let v = cross(axis, u);
    (u, v)
}

fn mesh_bounds(vertices: &[Vertex]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in vertices {
        for i in 0..3 {
            min[i] = min[i].min(vertex.position[i]);
            max[i] = max[i].max(vertex.position[i]);
        }
    }
    if !min[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (min, max)
    }
}

fn shadow_quad_vertices(bounds_min: [f32; 3], bounds_max: [f32; 3]) -> [Vertex; 6] {
    let cx = (bounds_min[0] + bounds_max[0]) * 0.5;
    let cz = (bounds_min[2] + bounds_max[2]) * 0.5;
    let rx = ((bounds_max[0] - bounds_min[0]) * 0.5).max(0.25);
    let rz = ((bounds_max[2] - bounds_min[2]) * 0.5).max(0.25);
    let eps = (rx.max(rz) * 0.001).clamp(0.001, 0.02);
    let y = bounds_min[1].min(0.0) - eps;
    let pad = (rx.max(rz) * 0.60).max(0.45);
    let qx = rx + pad;
    let qz = rz + pad;
    let inner = [rx / qx, rz / qz, 0.0];
    let corner = |dx: f32, dz: f32, u: f32, v: f32| Vertex {
        position: [cx + dx, y, cz + dz],
        normal: [u, v, 0.0],
        id: 0,
        other: inner,
        side: 0.0,
        edge_id: 0,
    };
    let p0 = corner(-qx, -qz, -1.0, -1.0);
    let p1 = corner(-qx, qz, -1.0, 1.0);
    let p2 = corner(qx, qz, 1.0, 1.0);
    let p3 = corner(qx, -qz, 1.0, -1.0);
    [p0, p1, p2, p0, p2, p3]
}

fn section_cap_quad(plane: [f32; 4], bounds_min: [f32; 3], bounds_max: [f32; 3]) -> [Vertex; 6] {
    let len = (plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2])
        .sqrt()
        .max(1.0e-6);
    let n = [plane[0] / len, plane[1] / len, plane[2] / len];
    let w = plane[3] / len;
    let center = [
        (bounds_min[0] + bounds_max[0]) * 0.5,
        (bounds_min[1] + bounds_max[1]) * 0.5,
        (bounds_min[2] + bounds_max[2]) * 0.5,
    ];
    let diag = sub(bounds_max, bounds_min);
    let radius = (0.5 * dot(diag, diag).sqrt()).max(1.0);
    let signed = dot(center, n) + w;
    let origin = sub(center, scale(n, signed));
    let (u, v) = basis(n);
    let half = radius * 3.0;
    let pitch = (radius / 10.0).max(0.05);
    let corner = |su: f32, sv: f32| {
        let pos = add(origin, add(scale(u, su * half), scale(v, sv * half)));
        Vertex {
            position: pos,
            normal: n,
            id: 0,
            other: pos,
            side: pitch,
            edge_id: 0,
        }
    };
    let p0 = corner(-1.0, -1.0);
    let p1 = corner(1.0, -1.0);
    let p2 = corner(1.0, 1.0);
    let p3 = corner(-1.0, 1.0);
    [p0, p1, p2, p0, p2, p3]
}

fn gizmo_display_colour(primitive: &GizmoPrimitive) -> [f32; 4] {
    let [r, g, b, a] = primitive.colour;
    let lift = if primitive.active {
        0.28
    } else if primitive.hovered {
        0.14
    } else {
        0.0
    };
    [
        r + (1.0 - r) * lift,
        g + (1.0 - g) * lift,
        b + (1.0 - b) * lift,
        a,
    ]
}

fn push_oriented_tri(
    out: &mut Vec<GizmoVertex>,
    a: ([f32; 3], [f32; 3]),
    b: ([f32; 3], [f32; 3]),
    c: ([f32; 3], [f32; 3]),
    want_outward: [f32; 3],
    colour: [f32; 4],
) {
    let turns = cross(sub(b.0, a.0), sub(c.0, a.0));
    let tri = if dot(turns, want_outward) >= 0.0 {
        [a, b, c]
    } else {
        [a, c, b]
    };
    for (position, normal) in tri {
        out.push(GizmoVertex {
            position,
            normal,
            colour,
        });
    }
}

fn push_oriented_quad(
    out: &mut Vec<GizmoVertex>,
    a: ([f32; 3], [f32; 3]),
    b: ([f32; 3], [f32; 3]),
    c: ([f32; 3], [f32; 3]),
    d: ([f32; 3], [f32; 3]),
    want_outward: [f32; 3],
    colour: [f32; 4],
) {
    push_oriented_tri(out, a, b, c, want_outward, colour);
    push_oriented_tri(out, a, c, d, want_outward, colour);
}

fn tessellate_uv_sphere(
    out: &mut Vec<GizmoVertex>,
    center: [f32; 3],
    radius: f32,
    sectors: usize,
    rings: usize,
    colour: [f32; 4],
) {
    if !center.iter().all(|v| v.is_finite()) || !radius.is_finite() || radius <= 1.0e-5 {
        return;
    }
    let sectors = sectors.max(6);
    let rings = rings.max(4);
    let point_at = |phi: f32, theta: f32| -> ([f32; 3], [f32; 3]) {
        let (sin_p, cos_p) = phi.sin_cos();
        let (sin_t, cos_t) = theta.sin_cos();
        let n = [sin_p * cos_t, cos_p, sin_p * sin_t];
        (add(center, scale(n, radius)), n)
    };
    let north = (add(center, [0.0, radius, 0.0]), [0.0, 1.0, 0.0]);
    let south = (add(center, [0.0, -radius, 0.0]), [0.0, -1.0, 0.0]);

    for j in 0..rings {
        let phi0 = std::f32::consts::PI * (j as f32) / (rings as f32);
        let phi1 = std::f32::consts::PI * ((j + 1) as f32) / (rings as f32);
        for i in 0..sectors {
            let t0 = std::f32::consts::TAU * (i as f32) / (sectors as f32);
            let t1 = std::f32::consts::TAU * ((i + 1) as f32) / (sectors as f32);
            if j == 0 {
                let p1 = point_at(phi1, t0);
                let p2 = point_at(phi1, t1);
                let want = normalize(add(north.1, add(p1.1, p2.1)));
                push_oriented_tri(out, north, p1, p2, want, colour);
            } else if j + 1 == rings {
                let p0 = point_at(phi0, t0);
                let p1 = point_at(phi0, t1);
                let want = normalize(add(south.1, add(p0.1, p1.1)));
                push_oriented_tri(out, p0, south, p1, want, colour);
            } else {
                let a = point_at(phi0, t0);
                let b = point_at(phi0, t1);
                let c = point_at(phi1, t1);
                let d = point_at(phi1, t0);
                let want = normalize(add(add(a.1, b.1), add(c.1, d.1)));
                push_oriented_quad(out, a, b, c, d, want, colour);
            }
        }
    }
}

struct ArrowSpec {
    origin: [f32; 3],
    axis: [f32; 3],
    length: f32,
    shaft_radius: f32,
    head_length: f32,
    head_radius: f32,
    anchor_radius: f32,
}

fn tessellate_arrow(out: &mut Vec<GizmoVertex>, spec: &ArrowSpec, colour: [f32; 4]) {
    if !spec.origin.iter().all(|v| v.is_finite())
        || !spec.axis.iter().all(|v| v.is_finite())
        || !spec.length.is_finite()
        || !spec.shaft_radius.is_finite()
        || !spec.head_length.is_finite()
        || !spec.head_radius.is_finite()
        || !spec.anchor_radius.is_finite()
        || spec.length <= 1.0e-5
        || dot(spec.axis, spec.axis) <= 1.0e-10
    {
        return;
    }
    let axis = normalize(spec.axis);
    let (u, v) = basis(axis);
    let radial = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        add(scale(u, cos), scale(v, sin))
    };
    let head_len = spec.head_length.max(0.0).min(spec.length);
    let shaft_len = (spec.length - head_len).max(0.0);
    let s_rad = spec.shaft_radius.max(0.0);
    let h_rad = spec.head_radius.max(0.0);
    let a_rad = spec.anchor_radius.max(0.0);

    if a_rad > 1.0e-5 {
        tessellate_uv_sphere(out, spec.origin, a_rad, 14, 8, colour);
    }

    if shaft_len > 1.0e-5 && s_rad > 1.0e-5 {
        const SHAFT_SEGS: usize = 20;
        let p_start = spec.origin;
        let p_end = add(spec.origin, scale(axis, shaft_len));
        let neg_axis = scale(axis, -1.0);
        for i in 0..SHAFT_SEGS {
            let a0 = std::f32::consts::TAU * (i as f32) / (SHAFT_SEGS as f32);
            let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (SHAFT_SEGS as f32);
            let r0 = radial(a0);
            let r1 = radial(a1);
            let s0 = add(p_start, scale(r0, s_rad));
            let s1 = add(p_start, scale(r1, s_rad));
            let e0 = add(p_end, scale(r0, s_rad));
            let e1 = add(p_end, scale(r1, s_rad));
            let want = normalize(add(r0, r1));
            push_oriented_quad(out, (s0, r0), (s1, r1), (e1, r1), (e0, r0), want, colour);
            if a_rad <= 1.0e-5 {
                push_oriented_tri(
                    out,
                    (p_start, neg_axis),
                    (s1, neg_axis),
                    (s0, neg_axis),
                    neg_axis,
                    colour,
                );
            }
        }
    }

    if head_len > 1.0e-5 && h_rad > 1.0e-5 {
        const HEAD_SEGS: usize = 24;
        let base_center = add(spec.origin, scale(axis, shaft_len));
        let tip = add(spec.origin, scale(axis, spec.length));
        let neg_axis = scale(axis, -1.0);
        for i in 0..HEAD_SEGS {
            let a0 = std::f32::consts::TAU * (i as f32) / (HEAD_SEGS as f32);
            let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (HEAD_SEGS as f32);
            let am = 0.5 * (a0 + a1);
            let r0 = radial(a0);
            let r1 = radial(a1);
            let rm = radial(am);
            let b0 = add(base_center, scale(r0, h_rad));
            let b1 = add(base_center, scale(r1, h_rad));
            let n0 = normalize(add(scale(r0, head_len), scale(axis, h_rad)));
            let n1 = normalize(add(scale(r1, head_len), scale(axis, h_rad)));
            let nm = normalize(add(scale(rm, head_len), scale(axis, h_rad)));
            push_oriented_tri(out, (b0, n0), (b1, n1), (tip, nm), nm, colour);
            push_oriented_tri(
                out,
                (base_center, neg_axis),
                (b1, neg_axis),
                (b0, neg_axis),
                neg_axis,
                colour,
            );
        }
    }
}

struct RingSpec {
    center: [f32; 3],
    axis: [f32; 3],
    major_radius: f32,
    tube_radius: f32,
    sweep: Option<(f32, f32)>,
}

fn tessellate_ring(
    out: &mut Vec<GizmoVertex>,
    sweep_out: &mut Vec<GizmoVertex>,
    spec: &RingSpec,
    colour: [f32; 4],
) {
    if !spec.center.iter().all(|v| v.is_finite())
        || !spec.axis.iter().all(|v| v.is_finite())
        || !spec.major_radius.is_finite()
        || !spec.tube_radius.is_finite()
        || spec.major_radius <= 1.0e-5
        || spec.tube_radius <= 1.0e-5
        || dot(spec.axis, spec.axis) <= 1.0e-10
    {
        return;
    }
    let axis = normalize(spec.axis);
    let (u, v) = basis(axis);
    const MAJOR_SEGS: usize = 48;
    const MINOR_SEGS: usize = 14;
    let point_at = |phi: f32, psi: f32| -> ([f32; 3], [f32; 3]) {
        let (sin_phi, cos_phi) = phi.sin_cos();
        let rad = add(scale(u, cos_phi), scale(v, sin_phi));
        let ring_center = add(spec.center, scale(rad, spec.major_radius));
        let (sin_psi, cos_psi) = psi.sin_cos();
        let n = normalize(add(scale(rad, cos_psi), scale(axis, sin_psi)));
        (add(ring_center, scale(n, spec.tube_radius)), n)
    };
    for i in 0..MAJOR_SEGS {
        let phi0 = std::f32::consts::TAU * (i as f32) / (MAJOR_SEGS as f32);
        let phi1 = std::f32::consts::TAU * ((i + 1) as f32) / (MAJOR_SEGS as f32);
        for j in 0..MINOR_SEGS {
            let psi0 = std::f32::consts::TAU * (j as f32) / (MINOR_SEGS as f32);
            let psi1 = std::f32::consts::TAU * ((j + 1) as f32) / (MINOR_SEGS as f32);
            let a = point_at(phi0, psi0);
            let b = point_at(phi1, psi0);
            let c = point_at(phi1, psi1);
            let d = point_at(phi0, psi1);
            let want = normalize(add(add(a.1, b.1), add(c.1, d.1)));
            push_oriented_quad(out, a, b, c, d, want, colour);
        }
    }

    if let Some((start_rad, delta_rad)) = spec.sweep
        && start_rad.is_finite()
        && delta_rad.is_finite()
        && delta_rad.abs() > 1.0e-4
    {
        let steps = ((delta_rad.abs() / std::f32::consts::TAU) * 48.0)
            .ceil()
            .clamp(4.0, 96.0) as usize;
        for i in 0..steps {
            let a0 = start_rad + delta_rad * (i as f32 / steps as f32);
            let a1 = start_rad + delta_rad * ((i + 1) as f32 / steps as f32);
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let p0 = add(
                spec.center,
                scale(add(scale(u, c0), scale(v, s0)), spec.major_radius),
            );
            let p1 = add(
                spec.center,
                scale(add(scale(u, c1), scale(v, s1)), spec.major_radius),
            );
            for position in [spec.center, p0, p1] {
                sweep_out.push(GizmoVertex {
                    position,
                    normal: axis,
                    colour,
                });
            }
        }
    }
}

fn tessellate_gizmo(
    primitive: &GizmoPrimitive,
    solid_out: &mut Vec<GizmoVertex>,
    sweep_out: &mut Vec<GizmoVertex>,
) {
    let colour = gizmo_display_colour(primitive);
    match primitive.kind {
        GizmoMeshKind::Arrow {
            origin,
            axis,
            length,
            shaft_radius,
            head_length,
            head_radius,
            anchor_radius,
        } => tessellate_arrow(
            solid_out,
            &ArrowSpec {
                origin,
                axis,
                length,
                shaft_radius,
                head_length,
                head_radius,
                anchor_radius,
            },
            colour,
        ),
        GizmoMeshKind::Hub { center, radius } => {
            tessellate_uv_sphere(solid_out, center, radius, 16, 10, colour);
        }
        GizmoMeshKind::Ring {
            center,
            axis,
            major_radius,
            tube_radius,
            sweep,
        } => tessellate_ring(
            solid_out,
            sweep_out,
            &RingSpec {
                center,
                axis,
                major_radius,
                tube_radius,
                sweep,
            },
            colour,
        ),
    }
}

fn newell(ring: &[cadio_viewer::Vec3]) -> [f32; 3] {
    let mut normal = [0.0f32; 3];
    for index in 0..ring.len() {
        let current = ring[index];
        let next = ring[(index + 1) % ring.len()];
        normal[0] += (current.y - next.y) * (current.z + next.z);
        normal[1] += (current.z - next.z) * (current.x + next.x);
        normal[2] += (current.x - next.x) * (current.y + next.y);
    }
    normalize(normal)
}

/// Row-major into column-major: what a `mat4x4` uniform wants.
fn transpose(matrix: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for row in 0..4 {
        for column in 0..4 {
            out[column][row] = matrix[row][column];
        }
    }
    out
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length > 0.0 {
        [v[0] / length, v[1] / length, v[2] / length]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn scale(v: [f32; 3], by: f32) -> [f32; 3] {
    [v[0] * by, v[1] * by, v[2] * by]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_struct_sizes_match_wgsl_layout() {
        assert_eq!(std::mem::size_of::<Vertex>(), 48);
        assert_eq!(std::mem::size_of::<GizmoVertex>(), 40);
        assert_eq!(std::mem::size_of::<GpuHighlight>(), 32);
        assert_eq!(std::mem::size_of::<Uniforms>(), 2256);
    }

    #[test]
    fn material_preset_roundtrips_and_parses_case_insensitively() {
        for preset in [
            MaterialPreset::Clay,
            MaterialPreset::Aluminum,
            MaterialPreset::Slate,
            MaterialPreset::Acrylic,
        ] {
            assert_eq!(MaterialPreset::parse(preset.as_str()), Some(preset));
            assert_eq!(
                MaterialPreset::parse(&format!("  {}  ", preset.as_str().to_ascii_uppercase())),
                Some(preset)
            );
        }
        assert_eq!(MaterialPreset::parse("unknown"), None);
        assert_eq!(MaterialPreset::default(), MaterialPreset::Clay);
    }

    #[test]
    fn gizmo_triangles_wind_outward() {
        let primitives = [
            GizmoPrimitive {
                kind: GizmoMeshKind::Arrow {
                    origin: [0.0, 0.0, 0.0],
                    axis: [1.0, 0.0, 0.0],
                    length: 2.0,
                    shaft_radius: 0.08,
                    head_length: 0.4,
                    head_radius: 0.2,
                    anchor_radius: 0.14,
                },
                colour: [1.0, 0.0, 0.0, 1.0],
                active: false,
                hovered: false,
            },
            GizmoPrimitive {
                kind: GizmoMeshKind::Hub {
                    center: [0.0, 0.0, 0.0],
                    radius: 0.2,
                },
                colour: [0.9, 0.9, 0.9, 1.0],
                active: false,
                hovered: false,
            },
            GizmoPrimitive {
                kind: GizmoMeshKind::Ring {
                    center: [0.0, 0.0, 0.0],
                    axis: [0.0, 0.0, 1.0],
                    major_radius: 1.5,
                    tube_radius: 0.06,
                    sweep: Some((0.0, std::f32::consts::FRAC_PI_2)),
                },
                colour: [0.0, 0.0, 1.0, 1.0],
                active: true,
                hovered: false,
            },
        ];
        let mut solid = Vec::new();
        let mut sweep = Vec::new();
        for p in &primitives {
            tessellate_gizmo(p, &mut solid, &mut sweep);
        }
        assert!(!solid.is_empty());
        assert!(!sweep.is_empty());
        for tri in solid.as_chunks::<3>().0 {
            let geom_n = cross(
                sub(tri[1].position, tri[0].position),
                sub(tri[2].position, tri[0].position),
            );
            let avg_n = add(add(tri[0].normal, tri[1].normal), tri[2].normal);
            assert!(
                dot(geom_n, avg_n) > 0.0,
                "gizmo triangle wound inward: geom={geom_n:?} avg={avg_n:?}"
            );
        }
    }

    #[test]
    fn pack_and_unpack_roundtrip_and_mask_face_index() {
        for (entity, face) in [(0u32, 0usize), (0, 7), (3, 42), (1024, 0xffff)] {
            let packed = pack(entity, face);
            assert_eq!(unpack(packed), (entity, face as u32));
            assert_eq!(unpack_pick(packed), Some((entity, face as u32)));
        }
        // High bits in `face` are masked to 16 bits and must not overflow into `entity`.
        let masked = pack(2, 0x1_0005);
        assert_eq!(unpack(masked), (2, 5));
        assert_eq!(unpack_pick(0), None);
        assert_eq!(unpack_pick(1), None);
    }

    #[test]
    fn gpu_highlight_encodes_kind_and_identity() {
        let face = GpuHighlight::from(Highlight {
            kind: HighlightKind::Face,
            entity: 1,
            index: 4,
            rgba: [0.1, 0.2, 0.3, 0.4],
        });
        assert_eq!(face.kind, 1);
        assert_eq!(face.identity, pack(1, 4));

        let edge = GpuHighlight::from(Highlight {
            kind: HighlightKind::Edge,
            entity: 2,
            index: 9,
            rgba: [0.5, 0.6, 0.7, 0.8],
        });
        assert_eq!(edge.kind, 2);
        assert_eq!(edge.identity, pack(2, 9));

        let whole = GpuHighlight::from(Highlight {
            kind: HighlightKind::Entity,
            entity: 3,
            index: 99,
            rgba: [0.9, 0.8, 0.7, 0.6],
        });
        assert_eq!(whole.kind, 3);
        assert_eq!(whole.identity, 4 << 16);
    }
}
