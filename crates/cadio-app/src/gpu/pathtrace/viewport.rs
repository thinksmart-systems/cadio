use super::StudioPathTracer;
use nsh_gpu::GpuFrame;
use std::sync::Arc;

impl StudioPathTracer {
    pub(crate) fn for_viewport(frame: &GpuFrame<'_>, width: u32, height: u32) -> Self {
        let rays = std::env::var("CADIO_RT_FORCE_SW").as_deref() != Ok("1");
        let mut tracer = Self::create(
            frame.device().clone(),
            frame.queue().clone(),
            width,
            height,
            false,
            rays,
        );
        tracer.host = frame.host_identity().cloned();
        tracer
    }

    // Device and queue IDs alone can alias across wgpu instances.
    pub(crate) fn uses_device(
        &self,
        host: Option<&Arc<()>>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> bool {
        self.host
            .as_ref()
            .zip(host)
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
            && &self.device == device
            && &self.queue == queue
    }
}
