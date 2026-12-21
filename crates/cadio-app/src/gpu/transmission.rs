//! Lazy 5-level blurred opaque mip chain for interactive 2-pass screen-space transmission.
//!
//! Uses pure `RENDER_ATTACHMENT | TEXTURE_BINDING` fullscreen-triangle downsample passes
//! on `Rgba16Float` so it stays 100% within `wgpu::Limits::downlevel_defaults()` and incurs
//! zero VRAM or GPU pass overhead when a scene has no transmissive entities.

use super::presentation::SCENE_FORMAT;

/// Target mip count for the screen-space opaque blur chain (`0..5`, clamped for tiny viewports).
pub(super) const TRANSMISSION_MIP_LEVELS: u32 = 5;

const DOWNSAMPLE_SHADER: &str = include_str!("downsample.wgsl");

/// Shared pipelines, layouts, and sampler for the transmission blur mip chain and Pass 2 sampling.
pub(super) struct TransmissionPipeline {
    downsample_layout: wgpu::BindGroupLayout,
    downsample_pipeline: wgpu::RenderPipeline,
    sample_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// Lazily allocated viewport-sized opaque mip chain and per-level bind groups.
pub(super) struct TransmissionTargets {
    width: u32,
    height: u32,
    mip_levels: u32,
    texture: wgpu::Texture,
    mip_views: Vec<wgpu::TextureView>,
    downsample_bind_groups: Vec<wgpu::BindGroup>,
    sample_bind_group: wgpu::BindGroup,
}

impl TransmissionPipeline {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio transmission downsample"),
            source: wgpu::ShaderSource::Wgsl(DOWNSAMPLE_SHADER.into()),
        });
        let single_sampled_entries = [
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        let downsample_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio transmission downsample layout"),
            entries: &single_sampled_entries,
        });
        let sample_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio transmission sample layout"),
            entries: &single_sampled_entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio transmission downsample pipeline layout"),
            bind_group_layouts: &[Some(&downsample_layout)],
            immediate_size: 0,
        });
        let downsample_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio transmission downsample"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_downsample"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_downsample"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cadio transmission sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            downsample_layout,
            downsample_pipeline,
            sample_layout,
            sampler,
        }
    }

    pub(super) fn sample_layout(&self) -> &wgpu::BindGroupLayout {
        &self.sample_layout
    }

    pub(super) fn create_targets(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> TransmissionTargets {
        let max_dim = width.max(height).max(1);
        let mip_levels = TRANSMISSION_MIP_LEVELS.min(max_dim.ilog2() + 1).max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cadio opaque transmission mips"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let full_view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("cadio opaque transmission mips full"),
            base_mip_level: 0,
            mip_level_count: Some(mip_levels),
            ..Default::default()
        });
        let mut mip_views = Vec::with_capacity(mip_levels as usize);
        for level in 0..mip_levels {
            mip_views.push(texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("cadio opaque transmission mip"),
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            }));
        }
        let mut downsample_bind_groups = Vec::with_capacity(mip_levels.saturating_sub(1) as usize);
        for level in 1..mip_levels as usize {
            downsample_bind_groups.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadio transmission downsample bg"),
                layout: &self.downsample_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&mip_views[level - 1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            }));
        }
        let sample_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio transmission sample bg"),
            layout: &self.sample_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        TransmissionTargets {
            width,
            height,
            mip_levels,
            texture,
            mip_views,
            downsample_bind_groups,
            sample_bind_group,
        }
    }

    /// Copy resolved opaque scene to mip 0 and generate the blurred mip chain (`1..mip_levels`).
    pub(super) fn encode_blur_chain(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        resolved_texture: &wgpu::Texture,
        targets: &TransmissionTargets,
    ) {
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: resolved_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &targets.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: targets.width,
                height: targets.height,
                depth_or_array_layers: 1,
            },
        );
        for level in 1..targets.mip_levels as usize {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio transmission downsample"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.mip_views[level],
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.downsample_pipeline);
            pass.set_bind_group(0, &targets.downsample_bind_groups[level - 1], &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

impl TransmissionTargets {
    pub(super) fn sample_bind_group(&self) -> &wgpu::BindGroup {
        &self.sample_bind_group
    }

    pub(super) fn matches(&self, width: u32, height: u32) -> bool {
        self.width == width && self.height == height
    }
}
