//! 3D Ghost Preview GPU pass for proposed agent patches.
//!
//! Renders added/modified positive delta volumes in translucent emerald (`theme::tokens().ok`)
//! and removed delta volumes in translucent Signal Vermilion/coral (`theme::tokens().accent`)
//! over unchanged opaque geometry without mutating the live document.

use super::upload::tessellate_entity_faces;
use super::{DEPTH, GIZMO_VERTEX_LAYOUT, GizmoVertex, Renderer, SAMPLES, SCENE_FORMAT, Vertex};
use std::sync::Arc;
use wgpu::util::DeviceExt as _;

/// Semantic classification of a 3D Ghost Preview volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GhostDeltaKind {
    /// Positive delta: newly added or modified volume (emerald green tint).
    Added,
    /// Negative delta: removed volume (Signal Vermilion / coral tint).
    Removed,
}

/// One 3D scene entity rendered in the translucent Ghost Preview overlay pass.
#[derive(Clone, Debug)]
pub struct GhostPreviewEntry {
    pub entity: Arc<cadio_viewer::SceneEntity>,
    pub kind: GhostDeltaKind,
    /// Linear-space RGBA tint (`[r, g, b, a]`).
    pub rgba: [f32; 4],
}

#[derive(Default)]
pub(super) struct GhostPreviewBuffers {
    pub(super) vertex_buffer: Option<wgpu::Buffer>,
    pub(super) vertex_count: u32,
    pub(super) added_vertices: u32,
    pub(super) removed_vertices: u32,
}

/// Build the translucent 3D Ghost Preview render pipeline.
///
/// Uses alpha blending with `depth_write_enabled: false`, `depth_compare: LessEqual`, and
/// `cull_mode: None` so both front and interior faces of added/removed ghost volumes composite
/// cleanly over unchanged opaque geometry.
pub(super) fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cadio ghost preview delta"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_gizmo"),
            compilation_options: Default::default(),
            buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_ghost_preview"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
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
    })
}

impl Renderer {
    /// Upload 3D Ghost Preview delta volumes (added emerald + removed vermilion/coral).
    ///
    /// Pass an empty slice to clear the Ghost Preview pass.
    pub fn set_ghost_preview(
        &self,
        entries: &[GhostPreviewEntry],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
    ) {
        let mut state = self.ghost_preview_buf.borrow_mut();
        if entries.is_empty() {
            state.vertex_buffer = None;
            state.vertex_count = 0;
            state.added_vertices = 0;
            state.removed_vertices = 0;
            return;
        }
        let mut vertices: Vec<GizmoVertex> = Vec::new();
        let mut scratch: Vec<Vertex> = Vec::new();
        let mut added_vertices: u32 = 0;
        let mut removed_vertices: u32 = 0;

        for (index, entry) in entries.iter().enumerate() {
            scratch.clear();
            let _ = tessellate_entity_faces(
                &mut scratch,
                &entry.entity,
                index as u32,
                camera,
                viewport,
            );
            let count = scratch.len() as u32;
            match entry.kind {
                GhostDeltaKind::Added => added_vertices = added_vertices.saturating_add(count),
                GhostDeltaKind::Removed => {
                    removed_vertices = removed_vertices.saturating_add(count)
                }
            }
            for v in &scratch {
                vertices.push(GizmoVertex {
                    position: v.position,
                    normal: v.normal,
                    colour: entry.rgba,
                });
            }
        }

        state.vertex_count = vertices.len() as u32;
        state.added_vertices = added_vertices;
        state.removed_vertices = removed_vertices;
        state.vertex_buffer = if vertices.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio ghost preview vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Number of vertices currently uploaded in the 3D Ghost Preview pass `(total, added, removed)`.
    pub fn ghost_preview_counts(&self) -> (u32, u32, u32) {
        let state = self.ghost_preview_buf.borrow();
        (
            state.vertex_count,
            state.added_vertices,
            state.removed_vertices,
        )
    }

    /// Encode the translucent 3D Ghost Preview delta draw call into an active scene render pass
    /// (shared by both standard raster and two-pass transmission paths).
    pub(super) fn draw_ghost_preview(&self, pass: &mut wgpu::RenderPass<'_>, bg: &wgpu::BindGroup) {
        let ghost_preview = self.ghost_preview_buf.borrow();
        if ghost_preview.vertex_count > 0
            && let Some(ref preview_buffer) = ghost_preview.vertex_buffer
        {
            pass.set_pipeline(self.ghost_preview_pipeline());
            pass.set_bind_group(0, bg, &[]);
            pass.set_vertex_buffer(0, preview_buffer.slice(..));
            pass.draw(0..ghost_preview.vertex_count, 0..1);
        }
    }
}
