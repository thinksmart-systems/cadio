//! Independent GPU marker for a separate, untimed window capture.
use nsh_gpu::GpuFrame;
use std::cell::RefCell;

const SHADER: &str = r#"
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) bits: u32,
}
@vertex fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) frame: u32) -> Vertex {
    let p = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return Vertex(vec4f(p[i],0,1), frame | 0xA5D00000u);
}
@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    let column = (u32(v.position.x) / 8u) % 32u;
    let row = (u32(v.position.y) / 8u) % 2u;
    let on = ((v.bits >> (31u-column)) & 1u) ^ row;
    return vec4f(vec3f(f32(on)),1.);
}
"#;

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Glint visible marker"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Glint visible marker"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

pub(super) fn draw(frame: &mut GpuFrame<'_>, id: u64) {
    if id >= 1 << 20
        || frame.width() < 512
        || frame.height() < 64
        || std::env::var("CADIO_GLINT_MARKER").as_deref() != Ok("1")
    {
        return;
    }
    let Some(host) = frame.host_identity().cloned() else {
        return;
    };
    type Cache = (
        std::sync::Arc<()>,
        wgpu::TextureFormat,
        wgpu::RenderPipeline,
    );
    thread_local! { static CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) }; }
    CACHE.with_borrow_mut(|slot| {
        let device = frame.device();
        let format = frame.format();
        if slot
            .as_ref()
            .is_some_and(|(d, f, _)| !std::sync::Arc::ptr_eq(d, &host) || *f != format)
        {
            *slot = None;
        }
        let (_, _, p) = slot.get_or_insert_with(|| (host, format, pipeline(device, format)));
        let view = frame.target().clone();
        let (x, y) = (
            (frame.width() / 2 - 128) / 256 * 256,
            frame.height() / 32 * 16,
        );
        let mut pass = frame
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Glint visible marker"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        pass.set_pipeline(p);
        pass.set_scissor_rect(x, y, 256, 16);
        pass.draw(0..3, id as u32..id as u32 + 1);
    });
}
