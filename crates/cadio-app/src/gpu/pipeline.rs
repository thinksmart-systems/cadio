//! GPU renderer construction, pipeline creation, and swapchain/target resizing.

use super::*;

pub(super) const SHADER: &str = include_str!("scene.wgsl");

pub(super) const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
pub(super) const PICK_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// How a vertex is laid out, for both the shading pass and the identity pass.
pub(super) const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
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
pub(super) const GIZMO_VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> =
    wgpu::VertexBufferLayout {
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

pub(super) const SAMPLES: u32 = 4;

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
        let (device, queue) = shared_device()?;
        Some(Self::on_device(device, queue, width, height))
    }

    /// The same renderer with back faces culled, so a probe can measure what culling would do to the
    /// silhouette *before* the application is allowed to do it.
    #[doc(hidden)]
    pub fn new_culling(width: u32, height: u32) -> Option<Self> {
        Self::new(width, height)
    }

    /// Build this viewport's resources on its host's device. Meshes stay valid across resizes.
    pub fn on_device(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32) -> Self {
        let cull = Some(wgpu::Face::Back);
        let (width, height) = Self::target_size(device, width, height);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio surface"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_group_layout = environment::layout(device);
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_surface"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_surface_section"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
        let transmission = transmission::TransmissionPipeline::new(device);
        let transmissive_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio transmissive"),
            bind_group_layouts: &[Some(&bind_group_layout), Some(transmission.sample_layout())],
            immediate_size: 0,
        });
        let surface_transmissive = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio surface transmissive"),
            layout: Some(&transmissive_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_surface"),
                compilation_options: Default::default(),
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_transmissive"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: None,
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
        let surface_transmissive_section =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("cadio surface transmissive section"),
                layout: Some(&transmissive_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_surface"),
                    compilation_options: Default::default(),
                    buffers: &[Some(VERTEX_LAYOUT)],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_transmissive_section"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_edge"),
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_ghost"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_edge"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_highlight_face"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_highlight_line"),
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_section_stencil"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_section_cap"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
                        depth_fail_op: wgpu::StencilOperation::Zero,
                        pass_op: wgpu::StencilOperation::Zero,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Zero,
                        pass_op: wgpu::StencilOperation::Zero,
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
        let studio_backdrop = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio studio backdrop"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_backdrop"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_studio_backdrop"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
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
        let ground_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio ground shadow"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_ground_shadow"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
                buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo_xray"),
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
                buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo_solid"),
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
                buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo_sweep"),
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
                buffers: &[Some(VERTEX_LAYOUT)],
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
                buffers: &[Some(VERTEX_LAYOUT)],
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

        let shadow_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("cadio shadow uniforms"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cadio shadow map layout"),
                bind_group_layouts: &[Some(&shadow_bind_group_layout)],
                immediate_size: 0,
            });
        let shadow_map_size = 2048u32.min(device.limits().max_texture_dimension_2d);
        let shadow_depth = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("cadio shadow depth"),
                size: wgpu::Extent3d {
                    width: shadow_map_size,
                    height: shadow_map_size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: PICK_DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_map = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio shadow map"),
            layout: Some(&shadow_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow_depth"),
                compilation_options: Default::default(),
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: PICK_DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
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
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio shadow uniforms"),
            layout: &shadow_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let section_cap_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio section cap"),
            size: (MAX_SECTION_CAP_PARTS * 6 * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pbr = pbr::PbrLibrary::new(device, queue);
        let studio = environment::StudioResources::new(device, queue);
        let bind_group = environment::bind(
            device,
            &bind_group_layout,
            &uniforms,
            &pbr,
            &shadow_depth,
            &studio,
        );
        let ghost_preview = ghost_preview::create_pipeline(device, &layout, &shader);
        let stress_heatmap = stress_heatmap::create_pipeline(device, &layout, &shader);
        let curvature_comb = curvature_comb::create_pipeline(device, &layout);
        let sketch3d_overlay = sketch3d_overlay::create_pipeline(device, &layout);
        let zebra = zebra::ZebraPass::new(device, &bind_group_layout);
        let targets = Targets::new(device, width, height);
        Self {
            device: device.clone(),
            queue: queue.clone(),
            surface,
            surface_section,
            surface_transmissive,
            surface_transmissive_section,
            section_stencil,
            section_cap,
            studio_backdrop,
            ground_shadow,
            ghost_surface,
            ghost_edges,
            ghost_preview,
            stress_heatmap,
            curvature_comb,
            sketch3d_overlay,
            zebra,
            edges,
            highlight_faces,
            highlight_lines,
            gizmo_xray,
            gizmo_solid,
            gizmo_sweep,
            picking,
            picking_section,
            shadow_map,
            shadow_depth,
            shadow_bind_group,
            shadow_map_key: std::cell::Cell::new(None),
            edge_colour: std::cell::Cell::new(linear_edge(0x19, 0x1d, 0x24)),
            section_plane: std::cell::Cell::new([0.0; 4]),
            material: std::cell::Cell::new(MaterialPreset::Clay),
            camera_eye: std::cell::Cell::new([0.0; 4]),
            ground_shadow_on: std::cell::Cell::new(false),
            crevice_ao_override: std::cell::Cell::new(None),
            dark_theme: std::cell::Cell::new(true),
            studio_backdrop_enabled: std::cell::Cell::new(true),
            line_scale: std::cell::Cell::new(1.0),
            ghost: std::cell::Cell::new(false),
            faces: std::cell::Cell::new(true),
            edges_on: std::cell::Cell::new(true),
            highlights: std::cell::RefCell::new(Vec::new()),
            gizmos: std::cell::RefCell::new(GizmoBuffers::default()),
            ghost_preview_buf: std::cell::RefCell::new(
                ghost_preview::GhostPreviewBuffers::default(),
            ),
            stress_heatmap_buf: std::cell::RefCell::new(
                stress_heatmap::StressHeatmapBuffers::default(),
            ),
            curvature_comb_buf: std::cell::RefCell::new(
                curvature_comb::CurvatureCombBuffers::default(),
            ),
            sketch3d_overlay_buf: std::cell::RefCell::new(
                sketch3d_overlay::Sketch3DOverlayBuffers::default(),
            ),
            section_cap_buffer,
            pick_cache: std::cell::RefCell::new(None),
            pick_readback: std::cell::RefCell::new(None),
            frame_readback: std::cell::RefCell::new(None),
            presentation: Presentation::new(device, &targets, &uniforms),
            targets,
            transmission,
            transmission_targets: std::cell::RefCell::new(None),
            transmission_passes: std::cell::Cell::new(0),
            capture_target: std::cell::OnceCell::new(),
            pick_passes: std::cell::Cell::new(0),
            uniforms,
            pbr: std::cell::RefCell::new(pbr),
            bind_group_layout,
            studio,
            bind_group: std::cell::RefCell::new(bind_group),
            width,
            height,
        }
    }

    fn target_size(device: &wgpu::Device, width: u32, height: u32) -> (u32, u32) {
        let limit = device.limits().max_texture_dimension_2d;
        let longest = width.max(height).max(1);
        let scale = longest.min(limit) as f64 / longest as f64;
        (
            (width as f64 * scale).round().max(1.) as u32,
            (height as f64 * scale).round().max(1.) as u32,
        )
    }

    /// Resize attachments only. Cached identity pixels refer to the old projection and extent.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = Self::target_size(&self.device, width, height);
        if self.size() == (width, height) {
            return;
        }
        self.width = width;
        self.height = height;
        self.targets = Targets::new(&self.device, width, height);
        self.transmission_targets.get_mut().take();
        self.presentation
            .set_source(&self.device, &self.targets, &self.uniforms);
        self.capture_target.take();
        self.frame_readback.get_mut().take();
        self.pick_readback.get_mut().take();
        self.pick_cache.get_mut().take();
    }
}
