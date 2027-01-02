//! Full-screen Studio RT swapchain presenter.
//!
//! Shared between same-device zero-copy [`super::pathtrace::StudioPathTracer::encode_present`]
//! and cross-device hardware ray-query offload presentation onto the NSH swapchain target.

use super::bvh::{BvhScene, GpuTriGeom, GpuTriShade};
use super::pathtrace_gbuffer::PtUniforms;
use super::pathtrace_svgf::CameraProjectionBasis;
use super::srgb_byte_to_linear;
use crate::session::CaptureStyle;
#[cfg(not(target_arch = "wasm32"))]
use crate::time::{Duration, Instant};
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use wgpu::util::DeviceExt as _;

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
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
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
            timestamp_writes,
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
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))] mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
        dst_rgba: &mut Vec<u8>,
    ) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (device, queue, encoder, texture, width, height, dst_rgba);
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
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
            // Software adapters (Windows WARP / Linux lavapipe) run the full trace + GPU U-Net
            // denoiser on CPU and can legitimately take >10s on loaded CI runners.
            let readback_timeout = if super::is_software_adapter() {
                Duration::from_secs(60)
            } else {
                Duration::from_secs(10)
            };
            let deadline = Instant::now() + readback_timeout;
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
}

/// Synchronously read back an `Rgba32Float` GPU texture into tightly packed `f32` RGBA samples.
pub(super) fn read_rgba32f_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Option<Vec<f32>> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (device, queue, texture, width, height);
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let unpadded = width.checked_mul(16)?;
        let bytes_per_row = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SvgfStyleSignature {
    ortho: bool,
    z_up: bool,
    clip_plane: [u32; 4],
    ground_shadow: bool,
    dark_theme: Option<bool>,
    background: [u8; 3],
}

impl SvgfStyleSignature {
    pub(super) fn from_state(
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
    ) -> Self {
        Self {
            ortho: camera.projection() == cadio_viewer::Projection::Orthographic,
            z_up: camera.z_up(),
            clip_plane: style.section_plane.map(f32::to_bits),
            ground_shadow: style.ground_shadow,
            dark_theme: style.dark_theme,
            background,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CameraSignature {
    target: [u32; 3],
    distance: u32,
    yaw: u32,
    pitch: u32,
    ortho: bool,
    z_up: bool,
    clip_plane: [u32; 4],
    ground_shadow: bool,
    dark_theme: Option<bool>,
    background: [u8; 3],
}

impl CameraSignature {
    pub(super) fn from_state(
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
    ) -> Self {
        let t = camera.target();
        Self {
            target: [t.x.to_bits(), t.y.to_bits(), t.z.to_bits()],
            distance: camera.distance().to_bits(),
            yaw: camera.yaw().to_bits(),
            pitch: camera.pitch().to_bits(),
            ortho: camera.projection() == cadio_viewer::Projection::Orthographic,
            z_up: camera.z_up(),
            clip_plane: style.section_plane.map(f32::to_bits),
            ground_shadow: style.ground_shadow,
            dark_theme: style.dark_theme,
            background,
        }
    }
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct DenoiseUniforms {
    pub width: u32,
    pub height: u32,
    pub step_size: i32,
    pub demodulate_input: u32,
    pub sigma_color: f32,
    pub sigma_normal: f32,
    pub sigma_depth: f32,
    pub remodulate_output: u32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct TonemapUniforms {
    pub width: u32,
    pub height: u32,
    pub _pad0: u32,
    pub _pad1: u32,
    pub exposure: f32,
    pub _pad2: f32,
    pub _pad3: f32,
    pub _pad4: f32,
}

pub(super) struct GpuBvhBuffers {
    pub nodes: wgpu::Buffer,
    pub tri_geom: wgpu::Buffer,
    pub tri_shade: wgpu::Buffer,
    pub materials: wgpu::Buffer,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub triangle_count: u32,
    pub has_transmissive: bool,
}

impl GpuBvhBuffers {
    pub(super) fn upload(device: &wgpu::Device, cpu_bvh: &BvhScene) -> Self {
        let mut geom_data: Vec<GpuTriGeom> = Vec::with_capacity(cpu_bvh.triangles.len());
        let mut shade_data: Vec<GpuTriShade> = Vec::with_capacity(cpu_bvh.triangles.len());
        for tri in &cpu_bvh.triangles {
            let (g, s) = tri.split();
            geom_data.push(g);
            shade_data.push(s);
        }
        let wide_nodes = cpu_bvh.pack_bvh2();
        let nodes = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt bvh2 nodes"),
            contents: bytemuck::cast_slice(&wide_nodes),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let tri_geom = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt tri geom"),
            contents: bytemuck::cast_slice(&geom_data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let tri_shade = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt tri shade"),
            contents: bytemuck::cast_slice(&shade_data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let materials = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt materials"),
            contents: bytemuck::cast_slice(&cpu_bvh.materials),
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self {
            nodes,
            tri_geom,
            tri_shade,
            materials,
            bounds_min: cpu_bvh.bounds_min,
            bounds_max: cpu_bvh.bounds_max,
            triangle_count: cpu_bvh.triangle_count,
            has_transmissive: cpu_bvh.has_transmissive_materials(),
        }
    }
}

/// Build the 256-byte [`PtUniforms`] camera/scene/motion block and current [`CameraProjectionBasis`].
#[allow(clippy::too_many_arguments)]
pub(super) fn build_pt_uniforms(
    width: u32,
    height: u32,
    camera: &cadio_viewer::CameraState,
    background: [u8; 3],
    style: &CaptureStyle,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    tri_count: u32,
    has_transmissive: bool,
    sample_index: u32,
    samples_per_dispatch: u32,
    use_gbuffer: bool,
    fresh_frame: bool,
    use_restir: bool,
    exposure: f32,
    prev_cam: ([[f32; 4]; 4], [f32; 4], [f32; 4]),
) -> Option<(PtUniforms, CameraProjectionBasis)> {
    let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);
    let center_ray = camera.ray(
        cadio_viewer::Point2::new(viewport.width * 0.5, viewport.height * 0.5),
        viewport,
    )?;
    let right_ray = camera.ray(
        cadio_viewer::Point2::new(viewport.width, viewport.height * 0.5),
        viewport,
    )?;
    let top_ray = camera.ray(
        cadio_viewer::Point2::new(viewport.width * 0.5, 0.0),
        viewport,
    )?;

    let eye = center_ray.0;
    let forward = center_ray.1.normalize()?;
    let is_ortho = camera.projection() == cadio_viewer::Projection::Orthographic;

    let (right, up, fwd_w, right_w) = if is_ortho {
        let r_off = right_ray.0 - eye;
        let u_off = top_ray.0 - eye;
        let half_w = r_off.length().max(1.0e-5);
        let half_h = u_off.length().max(1.0e-5);
        (r_off.normalize()?, u_off.normalize()?, half_h, half_w)
    } else {
        let r_raw = right_ray.1 - forward * right_ray.1.dot(forward);
        let u_raw = top_ray.1 - forward * top_ray.1.dot(forward);
        let tan_half_fov = (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan();
        let aspect = viewport.width / viewport.height;
        (r_raw.normalize()?, u_raw.normalize()?, tan_half_fov, aspect)
    };

    let bg_lin = [
        srgb_byte_to_linear(background[0]),
        srgb_byte_to_linear(background[1]),
        srgb_byte_to_linear(background[2]),
    ];
    // Only the requested photographic background selects the cyclorama.
    let dark_backdrop = background.map(u16::from).into_iter().sum::<u16>() < 3 * 128;

    let center = [
        (bounds_min[0] + bounds_max[0]) * 0.5,
        (bounds_min[1] + bounds_max[1]) * 0.5,
        (bounds_min[2] + bounds_max[2]) * 0.5,
    ];
    let dx = bounds_max[0] - bounds_min[0];
    let dy = bounds_max[1] - bounds_min[1];
    let dz = bounds_max[2] - bounds_min[2];
    let scene_radius = ((dx * dx + dy * dy + dz * dz).sqrt() * 0.5).max(0.5);
    let ground_eps = (scene_radius * 0.002).clamp(1.0e-4, 0.05);
    let ground_height = if camera.z_up() {
        bounds_min[2] - ground_eps
    } else {
        bounds_min[1] - ground_eps
    };

    let cur_basis = CameraProjectionBasis::from_basis(
        [eye.x, eye.y, eye.z],
        [forward.x, forward.y, forward.z],
        [right.x, right.y, right.z],
        [up.x, up.y, up.z],
        fwd_w,
        right_w,
        is_ortho,
        width,
        height,
    );
    let (prev_view_proj, prev_cam_eye, prev_cam_forward) = prev_cam;

    Some((
        PtUniforms {
            cam_eye: [eye.x, eye.y, eye.z, if is_ortho { 1.0 } else { 0.0 }],
            cam_forward: [forward.x, forward.y, forward.z, fwd_w],
            cam_right: [right.x, right.y, right.z, right_w],
            cam_up: [up.x, up.y, up.z, if camera.z_up() { 1.0 } else { 0.0 }],
            background: [
                bg_lin[0],
                bg_lin[1],
                bg_lin[2],
                if dark_backdrop { 1.0 } else { 0.0 },
            ],
            ground_info: [
                ground_height,
                if style.ground_shadow { 1.0 } else { 0.0 },
                scene_radius,
                exposure,
            ],
            scene_center: [center[0], center[1], center[2], 0.0],
            clip_plane: style.section_plane,
            dims: [width, height, sample_index, tri_count],
            batch_info: [
                samples_per_dispatch,
                u32::from(use_gbuffer && !use_restir),
                u32::from(has_transmissive),
                u32::from(fresh_frame) | (u32::from(use_restir) << 1),
            ],
            prev_view_proj,
            prev_cam_eye,
            prev_cam_forward,
        },
        cur_basis,
    ))
}

/// Encode the adaptive 3-pass edge-preserving A-Trous wavelet denoiser (steps 1, 2, 4).
#[allow(clippy::too_many_arguments)]
pub(super) fn encode_atrous_denoise_passes(
    timing: &super::pathtrace::timing::Timing,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    atrous_bgl: &wgpu::BindGroupLayout,
    atrous_pipeline: &wgpu::ComputePipeline,
    denoise_uniforms: &[wgpu::Buffer; 3],
    targets: &RtTargets,
    accum_index: usize,
    width: u32,
    height: u32,
    sample_count: u32,
) {
    let wg_x = width.div_ceil(8);
    let wg_y = height.div_ceil(8);
    let spp = sample_count.max(1);
    let sigma_color = (0.34 / (1.0 + (spp as f32).sqrt() * 0.10)).clamp(0.14, 0.28);
    let configs = [
        (1i32, sigma_color, 0.10f32, 0.025f32, 1u32, 0u32),
        (2i32, sigma_color * 0.88, 0.10f32, 0.025f32, 0u32, 0u32),
        (4i32, sigma_color * 0.76, 0.10f32, 0.025f32, 0u32, 1u32),
    ];
    let src_views = [
        &targets.accum_views[accum_index],
        &targets.denoise_views[0],
        &targets.denoise_views[1],
    ];
    let dst_views = [
        &targets.denoise_views[0],
        &targets.denoise_views[1],
        &targets.denoise_views[0],
    ];
    for (i, &(step, sig_col, sigma_normal, sigma_depth, demod, remod)) in configs.iter().enumerate()
    {
        let dn = DenoiseUniforms {
            width,
            height,
            step_size: step,
            demodulate_input: demod,
            sigma_color: sig_col,
            sigma_normal,
            sigma_depth,
            remodulate_output: remod,
        };
        queue.write_buffer(&denoise_uniforms[i], 0, bytemuck::bytes_of(&dn));
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt atrous bg"),
            layout: atrous_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: denoise_uniforms[i].as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(src_views[i]),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: wgpu::BindingResource::TextureView(&targets.guide_views[accum_index]),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(dst_views[i]),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: wgpu::BindingResource::TextureView(
                        &targets.albedo_views[accum_index],
                    ),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cadio rt atrous pass"),
            timestamp_writes: timing.pass("filter"),
        });
        pass.set_pipeline(atrous_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(wg_x, wg_y, 1);
    }
}

/// Encode ACES Filmic tonemap + sRGB encoding from `denoise_views[0]` to `output_view`.
#[allow(clippy::too_many_arguments)]
pub(super) fn encode_tonemap_pass(
    timing: &super::pathtrace::timing::Timing,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    tonemap_bgl: &wgpu::BindGroupLayout,
    tonemap_pipeline: &wgpu::ComputePipeline,
    tonemap_uniforms: &wgpu::Buffer,
    targets: &RtTargets,
    width: u32,
    height: u32,
    exposure: f32,
) {
    let wg_x = width.div_ceil(8);
    let wg_y = height.div_ceil(8);
    let tm = TonemapUniforms {
        width,
        height,
        _pad0: 0,
        _pad1: 0,
        exposure,
        _pad2: 0.0,
        _pad3: 0.0,
        _pad4: 0.0,
    };
    queue.write_buffer(tonemap_uniforms, 0, bytemuck::bytes_of(&tm));
    let tm_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cadio rt tonemap bg"),
        layout: tonemap_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 20,
                resource: tonemap_uniforms.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 21,
                resource: wgpu::BindingResource::TextureView(&targets.denoise_views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 22,
                resource: wgpu::BindingResource::TextureView(&targets.output_view),
            },
        ],
    });
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("cadio rt tonemap pass"),
        timestamp_writes: timing.pass("tonemap"),
    });
    pass.set_pipeline(tonemap_pipeline);
    pass.set_bind_group(0, &tm_bg, &[]);
    pass.dispatch_workgroups(wg_x, wg_y, 1);
}
