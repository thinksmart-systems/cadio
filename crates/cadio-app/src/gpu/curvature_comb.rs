//! 3D exact `SurfaceEval` Curvature Comb GPU line-list overlay pass.
//!
//! Renders curvature comb quills and envelope curves from [`CurvatureCombOverlay`] as a
//! depth-tested `LineList` pass sharing the scene depth buffer and section-plane clip uniform,
//! coloured strictly from [`crate::theme::curvature_comb_colors`].

use wgpu::util::DeviceExt as _;

use super::{DEPTH, GIZMO_VERTEX_LAYOUT, GizmoVertex, Renderer, SAMPLES, SCENE_FORMAT, linear};
use crate::session::CurvatureCombOverlay;

const COMB_SHADER: &str = r#"
struct SceneUniforms {
    view_projection: mat4x4<f32>,
    light: vec4<f32>,
    edge_colour: vec4<f32>,
    viewport: vec4<f32>,
    clip_plane: vec4<f32>,
    camera_eye: vec4<f32>,
};
@group(0) @binding(0) var<uniform> uniforms: SceneUniforms;

struct CombIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

struct CombOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) colour: vec4<f32>,
};

@vertex
fn vs_comb(in: CombIn) -> CombOut {
    var out: CombOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.colour = in.colour;
    return out;
}

@fragment
fn fs_comb(in: CombOut) -> @location(0) vec4<f32> {
    if (dot(in.world_pos, uniforms.clip_plane.xyz) + uniforms.clip_plane.w > 0.0) {
        discard;
    }
    return in.colour;
}
"#;

#[derive(Default)]
pub(super) struct CurvatureCombBuffers {
    pub(super) key: Option<(u64, u64, bool)>,
    pub(super) vertex_buffer: Option<wgpu::Buffer>,
    pub(super) vertex_count: u32,
}

/// Build the depth-tested `LineList` render pipeline for 3D curvature combs.
pub(super) fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cadio curvature comb shader"),
        source: wgpu::ShaderSource::Wgsl(COMB_SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cadio curvature comb"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_comb"),
            compilation_options: Default::default(),
            buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_comb"),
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

impl Renderer {
    /// Upload or clear the active 3D Curvature Comb line/envelope overlay.
    pub fn set_curvature_comb(&self, overlay: Option<&CurvatureCombOverlay>) {
        let mut state = self.curvature_comb_buf.borrow_mut();
        let Some(overlay) = overlay else {
            state.key = None;
            state.vertex_buffer = None;
            state.vertex_count = 0;
            return;
        };
        let dark = self.dark_theme.get();
        let key = (overlay.generation, overlay.document_revision, dark);
        if state.key == Some(key) {
            return;
        }
        state.key = Some(key);

        let (pos_c, neg_c, env_c, _) = crate::theme::curvature_comb_colors(dark);
        let pos_lin = linear(pos_c.r, pos_c.g, pos_c.b, 0.95);
        let neg_lin = linear(neg_c.r, neg_c.g, neg_c.b, 0.95);
        let env_lin = linear(env_c.r, env_c.g, env_c.b, 0.98);

        let mut vertices = Vec::with_capacity(overlay.quill_count * 4);
        for strand in &overlay.strands {
            // 1. Quills from exact surface/edge point to curvature-scaled tip.
            for sample in &strand.samples {
                if sample.length() <= 1e-6 {
                    continue;
                }
                let col = if sample.curvature >= 0.0 {
                    pos_lin
                } else {
                    neg_lin
                };
                vertices.push(GizmoVertex {
                    position: sample.base,
                    normal: [0.0, 0.0, 1.0],
                    colour: col,
                });
                vertices.push(GizmoVertex {
                    position: sample.tip,
                    normal: [0.0, 0.0, 1.0],
                    colour: col,
                });
            }
            // 2. Smooth envelope polyline connecting adjacent non-zero quill tips.
            for pair in strand.samples.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if a.length() <= 1e-6 && b.length() <= 1e-6 {
                    continue;
                }
                vertices.push(GizmoVertex {
                    position: a.tip,
                    normal: [0.0, 0.0, 1.0],
                    colour: env_lin,
                });
                vertices.push(GizmoVertex {
                    position: b.tip,
                    normal: [0.0, 0.0, 1.0],
                    colour: env_lin,
                });
            }
        }

        state.vertex_count = vertices.len() as u32;
        state.vertex_buffer = if vertices.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio curvature comb vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Number of curvature comb line vertices currently uploaded to the GPU.
    pub fn curvature_comb_vertex_count(&self) -> u32 {
        self.curvature_comb_buf.borrow().vertex_count
    }

    /// Uploaded `(generation, document_revision)` key for the active curvature comb buffer.
    pub fn curvature_comb_key(&self) -> Option<(u64, u64)> {
        self.curvature_comb_buf
            .borrow()
            .key
            .map(|(generation, rev, _)| (generation, rev))
    }

    /// Encode the curvature comb line-list draw call into an active scene render pass.
    pub(super) fn draw_curvature_comb(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bg: &wgpu::BindGroup,
    ) {
        let comb = self.curvature_comb_buf.borrow();
        if comb.vertex_count > 0
            && let Some(ref buffer) = comb.vertex_buffer
        {
            pass.set_pipeline(self.curvature_comb_pipeline());
            pass.set_bind_group(0, bg, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..comb.vertex_count, 0..1);
        }
    }
}
