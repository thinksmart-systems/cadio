//! Full-screen Studio RT swapchain presenter.
//!
//! Shared between same-device zero-copy [`super::pathtrace::StudioPathTracer::encode_present`]
//! and cross-device hardware ray-query offload presentation onto the NSH swapchain target.

use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use std::time::{Duration, Instant};

const RT_BLIT_WGSL: &str = r#"
@group(0) @binding(0) var rt_tex: texture_2d<f32>;
@group(0) @binding(1) var rt_sampler: sampler;

struct BlitVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> BlitVsOut {
    let xy = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    let uv = array(vec2(0.0, 1.0), vec2(2.0, 1.0), vec2(0.0, -1.0));
    return BlitVsOut(vec4<f32>(xy[i], 0.0, 1.0), uv[i]);
}

fn srgb_to_linear(v: f32) -> f32 {
    let c = clamp(v, 0.0, 1.0);
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}

@fragment
fn fs_direct(in: BlitVsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(rt_tex, rt_sampler, in.uv, 0.0).rgb;
    return vec4<f32>(c, 1.0);
}

@fragment
fn fs_to_linear(in: BlitVsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(rt_tex, rt_sampler, in.uv, 0.0).rgb;
    return vec4<f32>(srgb_to_linear(c.r), srgb_to_linear(c.g), srgb_to_linear(c.b), 1.0);
}
"#;

/// Cached full-screen linear-filtered blit pipeline for presenting `Rgba8Unorm` Studio RT output
/// onto any swapchain `TextureFormat` (converting sRGB -> linear when targeting an sRGB surface).
pub(crate) struct RtPresenter {
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: RefCell<Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>>,
}

impl RtPresenter {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt blit bgl"),
            entries: &[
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
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cadio rt blit sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            bgl,
            sampler,
            pipelines: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn encode_present(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        src_view: &wgpu::TextureView,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) {
        let mut pipelines = self.pipelines.borrow_mut();
        let pipeline = match pipelines.iter().position(|(f, _)| *f == format) {
            Some(idx) => &pipelines[idx].1,
            None => {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("cadio rt blit shader"),
                    source: wgpu::ShaderSource::Wgsl(RT_BLIT_WGSL.into()),
                });
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("cadio rt blit layout"),
                    bind_group_layouts: &[Some(&self.bgl)],
                    immediate_size: 0,
                });
                let fs_entry = if format.is_srgb() {
                    "fs_to_linear"
                } else {
                    "fs_direct"
                };
                let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio rt blit pipeline"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_main"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fs_entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    cache: None,
                    multiview_mask: None,
                });
                pipelines.push((format, pipeline));
                &pipelines[pipelines.len() - 1].1
            }
        };

        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt blit bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadio rt present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Ping-pong HDR accumulation, denoiser, and LDR tonemapped output targets for [`super::pathtrace::StudioPathTracer`].
pub(super) struct RtTargets {
    pub accum: [wgpu::Texture; 2],
    pub accum_views: [wgpu::TextureView; 2],
    pub guide: [wgpu::Texture; 2],
    pub guide_views: [wgpu::TextureView; 2],
    pub albedo: [wgpu::Texture; 2],
    pub albedo_views: [wgpu::TextureView; 2],
    pub _denoise: [wgpu::Texture; 2],
    pub denoise_views: [wgpu::TextureView; 2],
    pub output: wgpu::Texture,
    pub output_view: wgpu::TextureView,
}

impl RtTargets {
    pub(super) fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        let hdr_usage = wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let make_hdr = |label: &str| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: hdr_usage,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };
        let (a0, av0) = make_hdr("cadio rt accum 0");
        let (a1, av1) = make_hdr("cadio rt accum 1");
        let (g0, gv0) = make_hdr("cadio rt guide 0");
        let (g1, gv1) = make_hdr("cadio rt guide 1");
        let (al0, alv0) = make_hdr("cadio rt albedo 0");
        let (al1, alv1) = make_hdr("cadio rt albedo 1");
        let (d0, dv0) = make_hdr("cadio rt denoise 0");
        let (d1, dv1) = make_hdr("cadio rt denoise 1");

        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cadio rt output"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());

        Self {
            accum: [a0, a1],
            accum_views: [av0, av1],
            guide: [g0, g1],
            guide_views: [gv0, gv1],
            albedo: [al0, al1],
            albedo_views: [alv0, alv1],
            _denoise: [d0, d1],
            denoise_views: [dv0, dv1],
            output,
            output_view,
        }
    }
}

/// Reusable staging buffer for copying `Rgba8Unorm` Studio RT output frames to CPU memory.
#[derive(Default)]
pub(super) struct Rgba8Readback {
    buf: Option<(u32, u32, u32, wgpu::Buffer)>,
}

impl Rgba8Readback {
    pub(super) fn clear(&mut self) {
        self.buf = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn submit_and_read(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
        dst_rgba: &mut Vec<u8>,
    ) -> bool {
        let unpadded = width * 4;
        let bytes_per_row = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let needs_alloc = !matches!(
            self.buf,
            Some((w, h, bpr, _)) if w == width && h == height && bpr == bytes_per_row
        );
        if needs_alloc {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cadio rt progressive readback"),
                size: u64::from(bytes_per_row) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.buf = Some((width, height, bytes_per_row, buf));
        }
        let Some((_, _, bpr, readback)) = self.buf.as_ref() else {
            return false;
        };
        let bpr = *bpr;
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let _submission = queue.submit(Some(encoder.finish()));

        // 0 = pending, 1 = mapped ok, 2 = map error.
        let mapped_state = Arc::new(AtomicU8::new(0));
        let state_cb = Arc::clone(&mapped_state);
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |res| {
            state_cb.store(if res.is_ok() { 1 } else { 2 }, Ordering::Release);
        });
        // Wait with `submission_index: None` so `map_async` callbacks attached after a concurrent
        // thread's queue submission on the shared device are always pumped before returning.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut empty_polls: u32 = 0;
        while mapped_state.load(Ordering::Acquire) == 0 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            match device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(remaining),
            }) {
                Ok(status) => {
                    if mapped_state.load(Ordering::Acquire) == 0 {
                        let _ = device.poll(wgpu::PollType::Poll);
                    }
                    if mapped_state.load(Ordering::Acquire) == 0
                        && matches!(status, wgpu::PollStatus::QueueEmpty)
                    {
                        empty_polls += 1;
                        if empty_polls >= 2 {
                            break;
                        }
                        std::thread::yield_now();
                    }
                }
                Err(_) => break,
            }
        }
        if mapped_state.load(Ordering::Acquire) != 1 {
            self.buf = None;
            return false;
        }

        let total_bytes = (unpadded as usize) * (height as usize);
        dst_rgba.clear();
        dst_rgba.reserve(total_bytes);
        if let Ok(mapped) = slice.get_mapped_range() {
            if bpr == unpadded {
                dst_rgba.extend_from_slice(&mapped[..total_bytes]);
            } else {
                for row in 0..height as usize {
                    let start = row * (bpr as usize);
                    dst_rgba.extend_from_slice(&mapped[start..start + unpadded as usize]);
                }
            }
        }
        readback.unmap();
        dst_rgba.len() == total_bytes
    }
}

/// Synchronously read back an `Rgba32Float` GPU texture into tightly packed `f32` RGBA samples.
pub(super) fn read_rgba32f_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Option<Vec<f32>> {
    let unpadded = width.checked_mul(16)?;
    let bytes_per_row =
        unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cadio rt hdr readback"),
        size: u64::from(bytes_per_row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cadio rt hdr readback"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let mut rgba = Vec::with_capacity((width as usize * height as usize) * 4);
    if let Ok(mapped) = slice.get_mapped_range() {
        for row in 0..height as usize {
            let start = row * bytes_per_row as usize;
            let row_bytes = &mapped[start..start + unpadded as usize];
            for chunk in row_bytes.as_chunks::<4>().0 {
                rgba.push(f32::from_le_bytes(*chunk));
            }
        }
    }
    readback.unmap();
    (rgba.len() == (width as usize * height as usize) * 4).then_some(rgba)
}
