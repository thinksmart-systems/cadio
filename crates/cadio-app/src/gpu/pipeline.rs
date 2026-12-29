//! GPU renderer construction, lazy pipeline compilation, and swapchain/target resizing.

use std::cell::OnceCell;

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

const SURFACE_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 5,
    slope_scale: 2.5,
    clamp: 0.0,
};

impl Renderer {
    /// Open a renderer for a frame of this size, or `None` when the machine has no adapter.
    ///
    /// A renderer that cannot open is not an error: the caller keeps its CPU path, and a test
    /// machine without a GPU still runs.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let (device, queue) = shared_device()?;
        Some(Self::on_device(device, queue, width, height))
    }

    /// The same renderer with back faces culled, so a probe can measure what culling would do to the
    /// silhouette *before* the application is allowed to do it.
    #[doc(hidden)]
    pub fn new_culling(width: u32, height: u32) -> Option<Self> {
        Self::new(width, height)
    }

    /// Build this viewport's core resources on its host's device. Meshes stay valid across resizes.
    ///
    /// Only `surface` and `edges` (the two pipelines needed for the initial shaded-edges frame)
    /// compile eagerly; all optional passes compile on first use to keep cold start sub-second.
    pub fn on_device(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32) -> Self {
        let (width, height) = Self::target_size(device, width, height);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio surface"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_group_layout = environment::layout(device);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let surface = Self::create_surface_pipeline(
            device,
            &pipeline_layout,
            &shader,
            "cadio surface",
            "fs_surface",
            Some(wgpu::Face::Back),
        );
        let edges = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio edges"),
            layout: Some(&pipeline_layout),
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
        let targets = Targets::new(device, width, height);
        Self {
            device: device.clone(),
            queue: queue.clone(),
            shader,
            pipeline_layout,
            shadow_pipeline_layout,
            surface,
            edges,
            surface_section: OnceCell::new(),
            surface_transmissive: OnceCell::new(),
            surface_transmissive_section: OnceCell::new(),
            section_stencil: OnceCell::new(),
            section_cap: OnceCell::new(),
            studio_backdrop: OnceCell::new(),
            ground_shadow: OnceCell::new(),
            ghost_surface: OnceCell::new(),
            ghost_edges: OnceCell::new(),
            ghost_preview: OnceCell::new(),
            stress_heatmap: OnceCell::new(),
            curvature_comb: OnceCell::new(),
            sketch3d_overlay: OnceCell::new(),
            viewport_overlay: OnceCell::new(),
            zebra: zebra::ZebraPass::new(),
            highlight_faces: OnceCell::new(),
            highlight_lines: OnceCell::new(),
            gizmo_xray: OnceCell::new(),
            gizmo_solid: OnceCell::new(),
            gizmo_sweep: OnceCell::new(),
            picking: OnceCell::new(),
            picking_section: OnceCell::new(),
            shadow_map: OnceCell::new(),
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
            pmi_overlay_buf: std::cell::RefCell::new(
                viewport_overlays::OverlayLineBuffers::default(),
            ),
            cam_overlay_buf: std::cell::RefCell::new(
                viewport_overlays::OverlayLineBuffers::default(),
            ),
            section_cap_buffer,
            pick_cache: std::cell::RefCell::new(None),
            pick_readback: std::cell::RefCell::new(None),
            frame_readback: std::cell::RefCell::new(None),
            presentation: Presentation::new(device, &targets, &uniforms),
            targets,
            transmission: OnceCell::new(),
            transmissive_layout: OnceCell::new(),
            transmission_targets: std::cell::RefCell::new(None),
            transmission_passes: std::cell::Cell::new(0),
            capture_target: OnceCell::new(),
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

    fn create_surface_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        label: &'static str,
        fragment_entry: &'static str,
        cull_mode: Option<wgpu::Face>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_surface"),
                compilation_options: Default::default(),
                buffers: &[Some(VERTEX_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fragment_entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: SURFACE_BIAS,
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        })
    }

    pub(super) fn transmission_pipeline(&self) -> &transmission::TransmissionPipeline {
        self.transmission
            .get_or_init(|| transmission::TransmissionPipeline::new(&self.device))
    }

    fn transmissive_pipeline_layout(&self) -> &wgpu::PipelineLayout {
        self.transmissive_layout.get_or_init(|| {
            let transmission = self.transmission_pipeline();
            self.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("cadio transmissive"),
                    bind_group_layouts: &[
                        Some(&self.bind_group_layout),
                        Some(transmission.sample_layout()),
                    ],
                    immediate_size: 0,
                })
        })
    }

    pub(super) fn surface_section_pipeline(&self) -> &wgpu::RenderPipeline {
        self.surface_section.get_or_init(|| {
            Self::create_surface_pipeline(
                &self.device,
                &self.pipeline_layout,
                &self.shader,
                "cadio surface section",
                "fs_surface_section",
                None,
            )
        })
    }

    pub(super) fn surface_transmissive_pipeline(&self) -> &wgpu::RenderPipeline {
        self.surface_transmissive.get_or_init(|| {
            Self::create_surface_pipeline(
                &self.device,
                self.transmissive_pipeline_layout(),
                &self.shader,
                "cadio surface transmissive",
                "fs_transmissive",
                Some(wgpu::Face::Back),
            )
        })
    }

    pub(super) fn surface_transmissive_section_pipeline(&self) -> &wgpu::RenderPipeline {
        self.surface_transmissive_section.get_or_init(|| {
            Self::create_surface_pipeline(
                &self.device,
                self.transmissive_pipeline_layout(),
                &self.shader,
                "cadio surface transmissive section",
                "fs_transmissive_section",
                None,
            )
        })
    }

    pub(super) fn ghost_surface_pipeline(&self) -> &wgpu::RenderPipeline {
        self.ghost_surface.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio ghost faces"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_surface"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
                        cull_mode: Some(wgpu::Face::Back),
                        front_face: wgpu::FrontFace::Ccw,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: Default::default(),
                        bias: SURFACE_BIAS,
                    }),
                    multisample: wgpu::MultisampleState {
                        count: SAMPLES,
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                })
        })
    }

    pub(super) fn ghost_edges_pipeline(&self) -> &wgpu::RenderPipeline {
        self.ghost_edges.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio ghost edges"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_edge"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
        })
    }

    pub(super) fn highlight_faces_pipeline(&self) -> &wgpu::RenderPipeline {
        self.highlight_faces.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio highlight faces"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_face_identity"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
                        cull_mode: Some(wgpu::Face::Back),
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
        })
    }

    pub(super) fn highlight_lines_pipeline(&self) -> &wgpu::RenderPipeline {
        self.highlight_lines.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio highlight lines"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_highlight_edge"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
        })
    }

    pub(super) fn section_stencil_pipeline(&self) -> &wgpu::RenderPipeline {
        self.section_stencil.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio section stencil"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_surface"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
                })
        })
    }

    pub(super) fn section_cap_pipeline(&self) -> &wgpu::RenderPipeline {
        self.section_cap.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio section cap"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_section_cap"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
                })
        })
    }

    pub(super) fn studio_backdrop_pipeline(&self) -> &wgpu::RenderPipeline {
        self.studio_backdrop.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio studio backdrop"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_backdrop"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
                })
        })
    }

    pub(super) fn ground_shadow_pipeline(&self) -> &wgpu::RenderPipeline {
        self.ground_shadow.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio ground shadow"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_shadow"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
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
                        cull_mode: Some(wgpu::Face::Back),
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
                })
        })
    }

    fn create_gizmo_pipeline(
        &self,
        label: &'static str,
        fragment_entry: &'static str,
        cull_mode: Option<wgpu::Face>,
        depth_write_enabled: bool,
        depth_compare: wgpu::CompareFunction,
    ) -> wgpu::RenderPipeline {
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_gizmo"),
                    compilation_options: Default::default(),
                    buffers: &[Some(GIZMO_VERTEX_LAYOUT)],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(fragment_entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode,
                    front_face: wgpu::FrontFace::Ccw,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(depth_write_enabled),
                    depth_compare: Some(depth_compare),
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

    pub(super) fn gizmo_xray_pipeline(&self) -> &wgpu::RenderPipeline {
        self.gizmo_xray.get_or_init(|| {
            self.create_gizmo_pipeline(
                "cadio gizmo xray",
                "fs_gizmo_xray",
                Some(wgpu::Face::Back),
                false,
                wgpu::CompareFunction::Greater,
            )
        })
    }

    pub(super) fn gizmo_solid_pipeline(&self) -> &wgpu::RenderPipeline {
        self.gizmo_solid.get_or_init(|| {
            self.create_gizmo_pipeline(
                "cadio gizmo solid",
                "fs_gizmo_solid",
                Some(wgpu::Face::Back),
                true,
                wgpu::CompareFunction::LessEqual,
            )
        })
    }

    pub(super) fn gizmo_sweep_pipeline(&self) -> &wgpu::RenderPipeline {
        self.gizmo_sweep.get_or_init(|| {
            self.create_gizmo_pipeline(
                "cadio gizmo sweep",
                "fs_gizmo_sweep",
                None,
                false,
                wgpu::CompareFunction::LessEqual,
            )
        })
    }

    fn create_picking_pipeline(
        &self,
        label: &'static str,
        cull_mode: Option<wgpu::Face>,
    ) -> wgpu::RenderPipeline {
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_id"),
                    compilation_options: Default::default(),
                    buffers: &[Some(VERTEX_LAYOUT)],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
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
                    cull_mode,
                    front_face: wgpu::FrontFace::Ccw,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: PICK_DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: SURFACE_BIAS,
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
    }

    pub(super) fn picking_pipeline(&self) -> &wgpu::RenderPipeline {
        self.picking
            .get_or_init(|| self.create_picking_pipeline("cadio ids", Some(wgpu::Face::Back)))
    }

    pub(super) fn picking_section_pipeline(&self) -> &wgpu::RenderPipeline {
        self.picking_section
            .get_or_init(|| self.create_picking_pipeline("cadio ids section", None))
    }

    pub(super) fn shadow_map_pipeline(&self) -> &wgpu::RenderPipeline {
        self.shadow_map.get_or_init(|| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio shadow map"),
                    layout: Some(&self.shadow_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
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
                })
        })
    }

    pub(super) fn ghost_preview_pipeline(&self) -> &wgpu::RenderPipeline {
        self.ghost_preview.get_or_init(|| {
            ghost_preview::create_pipeline(&self.device, &self.pipeline_layout, &self.shader)
        })
    }

    pub(super) fn stress_heatmap_pipeline(&self) -> &wgpu::RenderPipeline {
        self.stress_heatmap.get_or_init(|| {
            stress_heatmap::create_pipeline(&self.device, &self.pipeline_layout, &self.shader)
        })
    }

    pub(super) fn curvature_comb_pipeline(&self) -> &wgpu::RenderPipeline {
        self.curvature_comb
            .get_or_init(|| curvature_comb::create_pipeline(&self.device, &self.pipeline_layout))
    }

    pub(super) fn sketch3d_overlay_pipeline(&self) -> &wgpu::RenderPipeline {
        self.sketch3d_overlay
            .get_or_init(|| sketch3d_overlay::create_pipeline(&self.device, &self.pipeline_layout))
    }

    pub(super) fn viewport_overlay_pipeline(&self) -> &wgpu::RenderPipeline {
        self.viewport_overlay
            .get_or_init(|| viewport_overlays::create_pipeline(&self.device, &self.pipeline_layout))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_device_defers_all_optional_pipelines_until_first_use() {
        let Some(renderer) = Renderer::new(64, 64) else {
            return;
        };
        assert!(renderer.surface_section.get().is_none());
        assert!(renderer.surface_transmissive.get().is_none());
        assert!(renderer.surface_transmissive_section.get().is_none());
        assert!(renderer.section_stencil.get().is_none());
        assert!(renderer.section_cap.get().is_none());
        assert!(renderer.studio_backdrop.get().is_none());
        assert!(renderer.ground_shadow.get().is_none());
        assert!(renderer.ghost_surface.get().is_none());
        assert!(renderer.ghost_edges.get().is_none());
        assert!(renderer.ghost_preview.get().is_none());
        assert!(renderer.stress_heatmap.get().is_none());
        assert!(renderer.curvature_comb.get().is_none());
        assert!(renderer.sketch3d_overlay.get().is_none());
        assert!(renderer.viewport_overlay.get().is_none());
        assert!(!renderer.zebra.is_initialized());
        assert!(renderer.highlight_faces.get().is_none());
        assert!(renderer.highlight_lines.get().is_none());
        assert!(renderer.gizmo_xray.get().is_none());
        assert!(renderer.gizmo_solid.get().is_none());
        assert!(renderer.gizmo_sweep.get().is_none());
        assert!(renderer.picking.get().is_none());
        assert!(renderer.picking_section.get().is_none());
        assert!(renderer.shadow_map.get().is_none());
        assert!(renderer.transmission.get().is_none());

        // Compiling one optional pipeline initializes only that pipeline.
        let _ = renderer.picking_pipeline();
        assert!(renderer.picking.get().is_some());
        assert!(renderer.picking_section.get().is_none());
        assert!(renderer.surface_section.get().is_none());
        assert!(renderer.transmission.get().is_none());
    }
}
