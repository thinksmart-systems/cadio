//! Linear channels for the trace pass. Only allocate the layers actually present in the
//! snapshot. The BTreeMap order is also the layer order in `resolve_material_slot`.
use super::{CaptureStyle, StudioPathTracer};
use crate::gpu::pbr::{PBR_MIP_LEVELS, PBR_TEX_SIZE, upload_layer_mips};
use crate::session::LoadedPbrPack;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};

pub(super) const SOFTWARE_SHADER: &str = concat!(
    include_str!("../pathtrace.wgsl"),
    "\n",
    include_str!("../pathtrace_finish.wgsl")
);

pub(crate) fn layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        count: None,
        ty: if binding == 27 {
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
        } else {
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            }
        },
    }
}

pub(super) struct FinishMaps {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(super) texture_revision: u64,
    packs: BTreeMap<String, LoadedPbrPack>,
    views: [wgpu::TextureView; 3],
    sampler: wgpu::Sampler,
}

impl FinishMaps {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        packs: BTreeMap<String, LoadedPbrPack>,
    ) -> Self {
        let dim = if packs.is_empty() { 1 } else { PBR_TEX_SIZE };
        let mut revision = DefaultHasher::new();
        let views = std::array::from_fn(|channel| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Glint finish"),
                size: wgpu::Extent3d {
                    width: dim,
                    height: dim,
                    depth_or_array_layers: packs.len().max(1) as u32,
                },
                mip_level_count: if packs.is_empty() { 1 } else { PBR_MIP_LEVELS },
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if channel == 0 {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            for (layer, loaded) in packs.values().enumerate() {
                let p = &loaded.pack;
                let mips = [&p.albedo_mips, &p.normal_mips, &p.mra_mips][channel];
                revision.write(mips);
                upload_layer_mips(queue, &texture, layer as u32, mips);
            }
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            texture_revision: revision.finish(),
            packs,
            views,
            sampler,
        }
    }

    pub(super) fn bind<'a>(&'a self, entries: &mut Vec<wgpu::BindGroupEntry<'a>>) {
        for (i, view) in self.views.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 24 + i as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: 27,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        });
    }
}

impl StudioPathTracer {
    // Compare the retained pack Arcs, not just their names. A reload can leave all scalar
    // material parameters unchanged, even in the same scene generation.
    pub(super) fn sync_finishes(&mut self, style: &CaptureStyle) -> bool {
        if self.finishes.packs != style.pbr_packs {
            self.last_scene_generation = None;
            self.reset_accumulation();
            // CaptureStyle can also be supplied directly by callers, bypassing the loader.
            let bytes = (0..PBR_MIP_LEVELS)
                .map(|l| 4 * (PBR_TEX_SIZE >> l).pow(2))
                .sum::<u32>() as usize;
            if style.pbr_packs.len() > crate::gpu::pbr::PBR_MAX_DYNAMIC_PACKS
                || style.pbr_packs.values().any(|entry| {
                    let p = &entry.pack;
                    [&p.albedo_mips, &p.normal_mips, &p.mra_mips]
                        .iter()
                        .any(|m| m.len() != bytes)
                })
            {
                self.hw_scene = None;
                self.bvh = None;
                self.pending_sw_source = None;
                return false;
            }
            self.finishes = FinishMaps::new(&self.device, &self.queue, style.pbr_packs.clone());
        }
        true
    }
}
