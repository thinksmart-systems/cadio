//! `wasm32-unknown-unknown` stubs for native-only Studio RT subsystems.
//!
//! Hardware ray-query (`wgpu::Features::EXPERIMENTAL_RAY_QUERY`), hardware ReSTIR DI, and the
//! external `oidnDenoise` CLI subprocess are strictly native capabilities and are explicitly
//! excluded from WebAssembly builds.

#![cfg(target_arch = "wasm32")]

use super::pathtrace_instancing::{
    DefinitionMeshRange, GpuInstance, HwInstancingStats, InstancedSceneData, InstancedUpdateKind,
    RtDefinition,
};
use std::path::{Path, PathBuf};

pub(super) mod pathtrace_hw {
    use super::*;

    pub(crate) struct HwTrace;

    impl HwTrace {
        pub(crate) fn new(_device: &wgpu::Device) -> Option<Self> {
            None
        }
    }

    pub(crate) struct HardwareScene;

    impl HardwareScene {
        pub(crate) fn build(
            _device: &wgpu::Device,
            _queue: &wgpu::Queue,
            _data: &InstancedSceneData,
            _prior_blas_builds: u64,
            _prior_tlas_updates: u64,
            _previous: Option<&Self>,
        ) -> Option<Self> {
            None
        }

        pub(crate) fn resident_range(
            &self,
            _def: &RtDefinition,
            _density: f32,
        ) -> Option<DefinitionMeshRange> {
            None
        }
        pub(crate) fn materials_changed(&self) -> bool {
            false
        }
        pub(crate) fn try_update_resident(
            &mut self,
            _device: &wgpu::Device,
            _queue: &wgpu::Queue,
            _data: &InstancedSceneData,
        ) -> Option<InstancedUpdateKind> {
            None
        }

        pub(crate) fn blas_build_count(&self) -> u64 {
            0
        }

        pub(crate) fn tlas_update_count(&self) -> u64 {
            0
        }

        pub(crate) fn stats(&self) -> HwInstancingStats {
            HwInstancingStats {
                resident: Default::default(),
                unique_blas_count: 0,
                instance_count: 0,
                blas_build_count: 0,
                tlas_update_count: 0,
                unique_triangle_count: 0,
                total_instanced_triangle_count: 0,
                unique_buffer_bytes: 0,
                flat_equivalent_buffer_bytes: 0,
            }
        }

        pub(crate) fn has_nonzero_motion(&self) -> bool {
            false
        }

        pub(crate) fn bounds_min(&self) -> [f32; 3] {
            [0.0; 3]
        }

        pub(crate) fn bounds_max(&self) -> [f32; 3] {
            [0.0; 3]
        }

        pub(crate) fn unique_triangle_count(&self) -> u32 {
            0
        }

        pub(crate) fn has_transmissive(&self) -> bool {
            false
        }

        pub(crate) fn prepare_motion_for_trace(&mut self, _queue: &wgpu::Queue) {}

        pub(crate) fn tri_geom(&self) -> &wgpu::Buffer {
            unreachable!("HardwareScene is never constructed on wasm32")
        }

        pub(crate) fn tri_shade(&self) -> &wgpu::Buffer {
            unreachable!("HardwareScene is never constructed on wasm32")
        }

        pub(crate) fn instances_buf(&self) -> &wgpu::Buffer {
            unreachable!("HardwareScene is never constructed on wasm32")
        }

        pub(crate) fn cpu_instances(&self) -> &[GpuInstance] {
            &[]
        }
    }
}

pub mod pathtrace_restir {
    use super::pathtrace_hw::HardwareScene;

    pub(crate) struct RestirDiPipeline;

    impl RestirDiPipeline {
        pub(crate) fn new(_device: &wgpu::Device, _width: u32, _height: u32) -> Option<Self> {
            None
        }

        pub(crate) fn resize(&mut self, _device: &wgpu::Device, _width: u32, _height: u32) {}

        pub(crate) fn invalidate_history(&mut self) {}

        #[allow(clippy::too_many_arguments)]
        pub(in crate::gpu) fn encode(
            &mut self,
            _timing: &crate::gpu::pathtrace::timing::Timing,
            _device: &wgpu::Device,
            _queue: &wgpu::Queue,
            _encoder: &mut wgpu::CommandEncoder,
            _pt_uniforms: &wgpu::Buffer,
            _hw_scene: &HardwareScene,
            _motion_view: &wgpu::TextureView,
            _primary: &wgpu::Buffer,
            _frame_seed: u32,
            _allow_temporal: bool,
        ) -> &wgpu::TextureView {
            unreachable!("RestirDiPipeline is never constructed on wasm32")
        }
    }

    pub(crate) fn create_fallback_direct_view(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cadio restir fallback 1x1"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let zero = [0.0f32; 4];
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&zero),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(16),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        (tex, view)
    }
}

pub mod pathtrace_oidn {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DenoiserPreference {
        OidnGpu,
        AtrousSvgf,
        OidnCli,
    }

    pub fn denoiser_preference() -> DenoiserPreference {
        DenoiserPreference::AtrousSvgf
    }

    pub fn oidn_requested() -> bool {
        false
    }

    pub fn find_oidn_binary() -> Option<PathBuf> {
        None
    }

    pub fn pack_rgb(_rgba: &[f32]) -> Vec<f32> {
        Vec::new()
    }

    pub fn denoise_oidn(
        _binary: &Path,
        _width: u32,
        _height: u32,
        _color: &[f32],
        _albedo: &[f32],
        _guide: &[f32],
    ) -> Option<Vec<u8>> {
        None
    }

    pub fn record_denoiser_used(_name: &str) {}

    pub fn rt_denoiser_name() -> &'static str {
        "atrous_svgf"
    }

    pub fn requested_denoiser_name() -> &'static str {
        "atrous_svgf"
    }
}
