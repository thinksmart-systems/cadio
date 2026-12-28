//! 3D Constrained Sketch wireframe & constraint-glyph GPU line-list overlay pass.
//!
//! Renders solved 3D sketch curves (`Line3D`, `Arc3D`, `Spline3D`), vertex nodes, and
//! constraint glyphs from [`Sketch3DOverlay`] as a depth-tested `LineList` pass sharing the
//! scene depth buffer and section-plane clip uniform, coloured strictly from theme tokens
//! ([`crate::theme::sketch3d_overlay_colors`]).

use wgpu::util::DeviceExt as _;

use super::{DEPTH, GIZMO_VERTEX_LAYOUT, GizmoVertex, Renderer, SAMPLES, SCENE_FORMAT, linear};
use crate::session::sketch3d::{Sketch3DGlyphKind, Sketch3DOverlay};

const SKETCH3D_SHADER: &str = r#"
struct SceneUniforms {
    view_projection: mat4x4<f32>,
    light: vec4<f32>,
    edge_colour: vec4<f32>,
    viewport: vec4<f32>,
    clip_plane: vec4<f32>,
    camera_eye: vec4<f32>,
};
@group(0) @binding(0) var<uniform> uniforms: SceneUniforms;

struct SketchIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

struct SketchOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) colour: vec4<f32>,
};

@vertex
fn vs_sketch3d(in: SketchIn) -> SketchOut {
    var out: SketchOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.colour = in.colour;
    return out;
}

@fragment
fn fs_sketch3d(in: SketchOut) -> @location(0) vec4<f32> {
    if (dot(in.world_pos, uniforms.clip_plane.xyz) + uniforms.clip_plane.w > 0.0) {
        discard;
    }
    return in.colour;
}
"#;

#[derive(Default)]
pub(super) struct Sketch3DOverlayBuffers {
    pub(super) key: Option<(u64, bool)>,
    pub(super) vertex_buffer: Option<wgpu::Buffer>,
    pub(super) vertex_count: u32,
}

/// Build the depth-tested `LineList` render pipeline for 3D sketch wireframes and glyphs.
pub(super) fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cadio sketch3d overlay shader"),
        source: wgpu::ShaderSource::Wgsl(SKETCH3D_SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cadio sketch3d overlay"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_sketch3d"),
            compilation_options: Default::default(),
            buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_sketch3d"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            cull_mode: None,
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
    })
}

/// Build finite `GizmoVertex` line-list vertices for a [`Sketch3DOverlay`] using theme tokens.
pub(super) fn build_overlay_vertices(
    overlay: &Sketch3DOverlay,
    dark_theme: bool,
) -> Vec<GizmoVertex> {
    let (line_c, arc_c, spline_c, glyph_c) = crate::theme::sketch3d_overlay_colors(dark_theme);
    let line_lin = linear(line_c.r, line_c.g, line_c.b, 0.98);
    let arc_lin = linear(arc_c.r, arc_c.g, arc_c.b, 0.98);
    let spline_lin = linear(spline_c.r, spline_c.g, spline_c.b, 0.98);
    let glyph_lin = linear(glyph_c.r, glyph_c.g, glyph_c.b, 0.95);

    let mut vertices = Vec::new();
    let push_seg = |verts: &mut Vec<GizmoVertex>, a: [f32; 3], b: [f32; 3], col: [f32; 4]| {
        if a.iter().all(|v| v.is_finite()) && b.iter().all(|v| v.is_finite()) {
            verts.push(GizmoVertex {
                position: a,
                normal: [0.0, 0.0, 1.0],
                colour: col,
            });
            verts.push(GizmoVertex {
                position: b,
                normal: [0.0, 0.0, 1.0],
                colour: col,
            });
        }
    };

    for curve in &overlay.curves {
        let col = match curve.kind.as_str() {
            "arc3d" => arc_lin,
            "spline3d" => spline_lin,
            _ => line_lin,
        };
        for pair in curve.points.windows(2) {
            push_seg(&mut vertices, pair[0], pair[1], col);
        }
    }

    // Small 3D vertex crosshairs at solved nodes.
    let node_r = 0.8_f32;
    for &[x, y, z] in &overlay.nodes {
        push_seg(
            &mut vertices,
            [x - node_r, y, z],
            [x + node_r, y, z],
            glyph_lin,
        );
        push_seg(
            &mut vertices,
            [x, y - node_r, z],
            [x, y + node_r, z],
            glyph_lin,
        );
        push_seg(
            &mut vertices,
            [x, y, z - node_r],
            [x, y, z + node_r],
            glyph_lin,
        );
    }

    // 3D constraint glyph ticks.
    let g = 1.5_f32;
    for glyph in &overlay.glyphs {
        let [x, y, z] = glyph.position;
        let [dx, dy, dz] = glyph.direction;
        match glyph.kind {
            Sketch3DGlyphKind::Fixed => {
                // Octahedral diamond cue around pinned point.
                push_seg(&mut vertices, [x - g, y, z], [x, y + g, z], glyph_lin);
                push_seg(&mut vertices, [x, y + g, z], [x + g, y, z], glyph_lin);
                push_seg(&mut vertices, [x + g, y, z], [x, y - g, z], glyph_lin);
                push_seg(&mut vertices, [x, y - g, z], [x - g, y, z], glyph_lin);
            }
            Sketch3DGlyphKind::Axis | Sketch3DGlyphKind::Distance => {
                push_seg(
                    &mut vertices,
                    [x - dx * g, y - dy * g, z - dz * g],
                    [x + dx * g, y + dy * g, z + dz * g],
                    glyph_lin,
                );
            }
            Sketch3DGlyphKind::Tangent | Sketch3DGlyphKind::Plane => {
                push_seg(
                    &mut vertices,
                    [x, y, z],
                    [x + dx * g, y + dy * g, z + dz * g],
                    glyph_lin,
                );
            }
        }
    }

    vertices
}

impl Renderer {
    /// Upload or clear the active 3D Sketch wireframe & constraint-glyph overlay.
    pub fn set_sketch3d_overlay(&self, overlay: Option<&Sketch3DOverlay>) {
        let mut state = self.sketch3d_overlay_buf.borrow_mut();
        let Some(overlay) = overlay else {
            state.key = None;
            state.vertex_buffer = None;
            state.vertex_count = 0;
            return;
        };
        let dark = self.dark_theme.get();
        let key = (overlay.document_revision, dark);
        if state.key == Some(key) {
            return;
        }
        state.key = Some(key);

        let vertices = build_overlay_vertices(overlay, dark);
        state.vertex_count = vertices.len() as u32;
        state.vertex_buffer = if vertices.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio sketch3d overlay vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Number of 3D sketch overlay line vertices currently uploaded to the GPU.
    pub fn sketch3d_overlay_vertex_count(&self) -> u32 {
        self.sketch3d_overlay_buf.borrow().vertex_count
    }

    /// Encode the 3D sketch overlay draw call into an active scene render pass.
    pub(super) fn draw_sketch3d_overlay(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bg: &wgpu::BindGroup,
    ) {
        let buf = self.sketch3d_overlay_buf.borrow();
        if buf.vertex_count > 0
            && let Some(ref buffer) = buf.vertex_buffer
        {
            pass.set_pipeline(self.sketch3d_overlay_pipeline());
            pass.set_bind_group(0, bg, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..buf.vertex_count, 0..1);
        }
    }
}
