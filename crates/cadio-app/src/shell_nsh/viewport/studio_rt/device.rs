//! Report what this frame encoded. Host target selection and GPU completion
//! do not establish when a compositor displayed the result.
use super::{GpuFrame, gpu, json, trace_rt_enabled};

pub(super) fn report(
    frame: &mut GpuFrame<'_>,
    tracer: &gpu::pathtrace::StudioPathTracer,
    new_trace: Option<(bool, u64)>,
) {
    if !trace_rt_enabled() {
        return;
    }
    let device = frame.device();
    let info = device.adapter_info();
    let record = json!({
        "adapter": info.name,
        "api": format!("{:?}", info.backend),
        "ray_query": device.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY),
        "trace": tracer.backend_name(),
        "same_device_queue": tracer.uses_device(frame.host_identity(), device, frame.queue()),
        "host_readback": frame.readback(),
        "interactive": new_trace.map(|(moving, _)| moving),
        "epoch": new_trace.map(|(_, epoch)| epoch),
        "output": [frame.width(), frame.height()],
    });
    frame.on_gpu_done(move || {
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr().lock(),
            format_args!("CADIO_RT_DEVICE {record}\n"),
        );
    });
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::shell_nsh::viewport::studio_rt_offload::should_use_hw_offload;

    #[test]
    fn device_identity_is_not_adapter_identity() {
        let instance = wgpu::Instance::default();
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            return;
        };
        let Ok((host, queue)) = pollster::block_on(adapter.request_device(&Default::default()))
        else {
            return;
        };
        let Some(tracer) = gpu::pathtrace::StudioPathTracer::new(8, 8) else {
            return;
        };
        assert!(!tracer.uses_device(Some(&std::sync::Arc::new(())), &host, &queue));
        if cfg!(target_os = "macos") && nsh_gpu::RAY_QUERY_REQUESTED {
            // A failed negotiation must not create a second-device transfer.
            assert!(!should_use_hw_offload(&host));
        }
    }
}
