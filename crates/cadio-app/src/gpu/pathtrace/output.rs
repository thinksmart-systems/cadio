//! Timed reconstruction, display transform and composition passes.
use super::{DEFAULT_EXPOSURE, StudioPathTracer};
use crate::gpu::pathtrace_present::{encode_atrous_denoise_passes, encode_tonemap_pass};
impl StudioPathTracer {
    /// Blit the tonemapped Studio RT output texture onto a desktop viewport swapchain target.
    pub fn encode_present(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) {
        self.presenter.encode_present(
            self.timing.composition(),
            &self.device,
            encoder,
            &self.targets.output_view,
            target,
            format,
        );
    }

    pub(super) fn encode_atrous_denoise(&self, encoder: &mut wgpu::CommandEncoder) {
        encode_atrous_denoise_passes(
            &self.timing,
            &self.device,
            &self.queue,
            encoder,
            &self.atrous_bgl,
            &self.atrous_pipeline,
            &self.denoise_uniforms,
            &self.targets,
            self.accum_index,
            self.width,
            self.height,
            self.sample_count,
        );
    }

    pub(super) fn encode_tonemap(&self, encoder: &mut wgpu::CommandEncoder) {
        encode_tonemap_pass(
            &self.timing,
            &self.device,
            &self.queue,
            encoder,
            &self.tonemap_bgl,
            &self.tonemap_pipeline,
            &self.tonemap_uniforms,
            &self.targets,
            self.width,
            self.height,
            DEFAULT_EXPOSURE,
        );
    }
}
