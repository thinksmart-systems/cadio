//! 3D FEA von Mises stress heatmap GPU overlay pass.
//!
//! Renders per-vertex linear-interpolated stress contours from [`StressHeatmapOverlay`] over the
//! evaluated solid using a small negative depth bias so contours stay crisp without z-fighting
//! while remaining depth-occluded by foreground geometry and clipped by active section planes.

use super::{DEPTH, GIZMO_VERTEX_LAYOUT, GizmoVertex, Renderer, SAMPLES, SCENE_FORMAT, linear};
use crate::session::StressHeatmapOverlay;
use wgpu::util::DeviceExt as _;

#[derive(Default)]
pub(super) struct StressHeatmapBuffers {
    pub(super) key: Option<(u64, u64)>,
    pub(super) vertex_buffer: Option<wgpu::Buffer>,
    pub(super) vertex_count: u32,
}

/// Build the stress heatmap render pipeline sharing [`GIZMO_VERTEX_LAYOUT`] and `vs_gizmo`.
pub(super) fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cadio fea stress heatmap"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_gizmo"),
            compilation_options: Default::default(),
            buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_stress_heatmap"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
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
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: -4,
                slope_scale: -1.5,
                clamp: 0.0,
            },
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
    /// Upload or clear the active FEA stress heatmap overlay mesh.
    pub fn set_stress_heatmap(&self, overlay: Option<&StressHeatmapOverlay>) {
        let mut state = self.stress_heatmap_buf.borrow_mut();
        let Some(overlay) = overlay else {
            state.key = None;
            state.vertex_buffer = None;
            state.vertex_count = 0;
            return;
        };
        let key = (overlay.generation, overlay.document_revision);
        if state.key == Some(key) {
            return;
        }
        state.key = Some(key);

        let peak = overlay.peak_von_mises_mpa.max(1e-12);
        let mut vertices = Vec::with_capacity(overlay.triangles.len() * 3);
        for &[i0, i1, i2] in &overlay.triangles {
            let (Some(v0), Some(v1), Some(v2)) = (
                overlay.vertices.get(i0),
                overlay.vertices.get(i1),
                overlay.vertices.get(i2),
            ) else {
                continue;
            };
            for v in [v0, v1, v2] {
                let ratio = (v.von_mises_mpa / peak).clamp(0.0, 1.0) as f32;
                let c = crate::theme::stress_heatmap_color(ratio);
                vertices.push(GizmoVertex {
                    position: v.position,
                    normal: v.normal,
                    colour: linear(c.r, c.g, c.b, c.a),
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
                        label: Some("cadio fea stress heatmap vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Number of heatmap vertices currently uploaded to the GPU.
    pub fn stress_heatmap_vertex_count(&self) -> u32 {
        self.stress_heatmap_buf.borrow().vertex_count
    }

    /// Encode the stress heatmap draw call into an active scene render pass.
    pub(super) fn draw_stress_heatmap(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bg: &wgpu::BindGroup,
    ) {
        let heatmap = self.stress_heatmap_buf.borrow();
        if heatmap.vertex_count > 0
            && let Some(ref buffer) = heatmap.vertex_buffer
        {
            pass.set_pipeline(self.stress_heatmap_pipeline());
            pass.set_bind_group(0, bg, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..heatmap.vertex_count, 0..1);
        }
    }
}
