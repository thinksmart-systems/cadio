//! Spatiotemporal Variance-Guided Filtering (SVGF) and motion-vector projection for Studio RT.
//!
//! Owns the temporal history ping-pong buffers (`prev_radiance`, `prev_moments`, `prev_gbuffer`),
//! the primary-hit motion vector texture, camera projection math (`prev_view_proj`), and the
//! 3-stage SVGF compute pipeline (`svgf_reproject_main` -> `svgf_variance_main` -> 3-pass
//! `svgf_atrous_main`). Kept modular so `pathtrace.rs` stays compact and below the 1,500-LOC cap.

use wgpu::util::DeviceExt as _;

const WORKGROUP_SIZE: u32 = 8;
/// Default interactive EMA floor: blends smoothly while keeping moving glossy reflections crisp.
const INTERACTIVE_ALPHA_MIN: f32 = 0.18;
/// Moments EMA floor so variance tracks specular/disocclusion spikes rapidly.
const INTERACTIVE_MOMENTS_ALPHA_MIN: f32 = 0.20;
/// Cap interactive history length so specular reflections on curved CAD metals never smear.
const INTERACTIVE_MAX_HISTORY: f32 = 12.0;
/// Relative depth tolerance against `expected_prev_t` for disocclusion rejection.
const DISOCCLUSION_DEPTH_THRESHOLD: f32 = 0.05;
/// Minimum normal dot product (`cos(~25.8 deg)`) for valid temporal tap reprojection.
const DISOCCLUSION_NORMAL_THRESHOLD: f32 = 0.90;
/// Extra EMA responsiveness per pixel of screen motion during fast camera whips.
const INTERACTIVE_MOTION_BOOST_SCALE: f32 = 0.008;

/// Snapshot of a frame's path-tracer camera basis used to compute screen-space motion vectors on
/// the following frame (`prev_uv - cur_uv` and `expected_prev_t`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraProjectionBasis {
    /// Column-major world-to-clip matrix matching `PtUniforms` ray generation (`mat4x4<f32>`).
    pub view_proj: [[f32; 4]; 4],
    /// `xyz = camera eye`, `w = 1.0` if orthographic else `0.0`.
    pub cam_eye: [f32; 4],
    /// `xyz = camera forward`, `w = 0.0` (overwritten with `history_valid` when packed).
    pub cam_forward: [f32; 4],
    pub width: u32,
    pub height: u32,
    pub is_ortho: bool,
}

impl CameraProjectionBasis {
    /// Construct the exact world-to-clip matrix matching `trace_main` / `pathtrace_gbuffer.wgsl`
    /// for either perspective (`fwd_w = tan(fov_y/2)`, `right_w = aspect`) or orthographic
    /// (`fwd_w = half_h`, `right_w = half_w`) cameras.
    #[allow(clippy::too_many_arguments)]
    pub fn from_basis(
        eye: [f32; 3],
        forward: [f32; 3],
        right: [f32; 3],
        up: [f32; 3],
        fwd_w: f32,
        right_w: f32,
        is_ortho: bool,
        width: u32,
        height: u32,
    ) -> Self {
        let dot3 = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let (sx, sy) = if is_ortho {
            (1.0 / right_w.max(1.0e-6), 1.0 / fwd_w.max(1.0e-6))
        } else {
            (1.0 / (fwd_w * right_w).max(1.0e-6), 1.0 / fwd_w.max(1.0e-6))
        };
        let row0 = [
            right[0] * sx,
            right[1] * sx,
            right[2] * sx,
            -dot3(right, eye) * sx,
        ];
        let row1 = [up[0] * sy, up[1] * sy, up[2] * sy, -dot3(up, eye) * sy];
        let row2 = [forward[0], forward[1], forward[2], -dot3(forward, eye)];
        let row3 = if is_ortho { [0.0, 0.0, 0.0, 1.0] } else { row2 };
        // Pack column-major for WGSL `mat4x4<f32>`.
        let view_proj = [
            [row0[0], row1[0], row2[0], row3[0]],
            [row0[1], row1[1], row2[1], row3[1]],
            [row0[2], row1[2], row2[2], row3[2]],
            [row0[3], row1[3], row2[3], row3[3]],
        ];
        Self {
            view_proj,
            cam_eye: [eye[0], eye[1], eye[2], if is_ortho { 1.0 } else { 0.0 }],
            cam_forward: [forward[0], forward[1], forward[2], 0.0],
            width,
            height,
            is_ortho,
        }
    }

    /// Project a world-space point into `[0, 1]^2` UV space and expected ray distance/depth `t`,
    /// mirroring `compute_motion` in `pathtrace_hw.wgsl` and `pathtrace.wgsl`.
    pub fn project_world_point(&self, world_pos: [f32; 3]) -> Option<([f32; 2], f32)> {
        let m = self.view_proj;
        let p = [world_pos[0], world_pos[1], world_pos[2], 1.0];
        let mut clip = [0.0f32; 4];
        for row in 0..4 {
            clip[row] = m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row] * p[3];
        }
        if !self.is_ortho && clip[3] <= 1.0e-5 {
            return None;
        }
        let inv_w = if self.is_ortho { 1.0 } else { 1.0 / clip[3] };
        let ndc_x = clip[0] * inv_w;
        let ndc_y = clip[1] * inv_w;
        let uv = [ndc_x * 0.5 + 0.5, 0.5 - ndc_y * 0.5];
        let dx = world_pos[0] - self.cam_eye[0];
        let dy = world_pos[1] - self.cam_eye[1];
        let dz = world_pos[2] - self.cam_eye[2];
        let expected_t = if self.is_ortho {
            dx * self.cam_forward[0] + dy * self.cam_forward[1] + dz * self.cam_forward[2]
        } else {
            (dx * dx + dy * dy + dz * dz).sqrt()
        };
        if !expected_t.is_finite()
            || expected_t <= 1.0e-5
            || !uv[0].is_finite()
            || !uv[1].is_finite()
        {
            return None;
        }
        Some((uv, expected_t))
    }
}

/// Evaluate whether a previous-frame SVGF tap is consistent with the current primary surface.
/// Matches the WGSL disocclusion gate in `svgf_reproject_main`.
pub fn is_temporal_tap_consistent(
    cur_surface_id: f32,
    prev_surface_id: f32,
    cur_normal: [f32; 3],
    prev_normal: [f32; 3],
    expected_prev_t: f32,
    prev_t: f32,
) -> bool {
    if cur_surface_id.abs() < 0.5 || expected_prev_t <= 0.0 || prev_t <= 0.0 {
        return false;
    }
    if (prev_surface_id - cur_surface_id).abs() > 0.5 {
        return false;
    }
    let is_ground = cur_surface_id < -0.5;
    let rel_limit = if is_ground {
        DISOCCLUSION_DEPTH_THRESHOLD * 1.6
    } else {
        DISOCCLUSION_DEPTH_THRESHOLD
    };
    let depth_tol = (rel_limit * expected_prev_t).max(1.0e-3);
    if (prev_t - expected_prev_t).abs() > depth_tol {
        return false;
    }
    let ndot = cur_normal[0] * prev_normal[0]
        + cur_normal[1] * prev_normal[1]
        + cur_normal[2] * prev_normal[2];
    ndot >= DISOCCLUSION_NORMAL_THRESHOLD
}

/// Pack 1-based `body_id` and `material_index` into an exact IEEE-754 `f32` geometry surface ID.
pub fn pack_surface_id(body_id: u32, material_index: u32) -> f32 {
    (((body_id & 0xffff) * 256) + (material_index & 0xff) + 1) as f32
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct ReprojectUniforms {
    width: u32,
    height: u32,
    history_valid: u32,
    is_interactive: u32,
    alpha_min: f32,
    moments_alpha_min: f32,
    max_history: f32,
    depth_threshold: f32,
    normal_threshold: f32,
    motion_boost_scale: f32,
    _pad0: f32,
    _pad1: f32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct VarianceUniforms {
    width: u32,
    height: u32,
    _pad0: u32,
    _pad1: u32,
    phi_normal: f32,
    phi_depth: f32,
    history_threshold: f32,
    _pad2: f32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct AtrousUniforms {
    width: u32,
    height: u32,
    step_size: i32,
    remodulate_output: u32,
    phi_color: f32,
    phi_normal: f32,
    phi_depth: f32,
    _pad0: f32,
}

struct HistoryTargets {
    _radiance: [wgpu::Texture; 2],
    radiance_views: [wgpu::TextureView; 2],
    _moments: [wgpu::Texture; 2],
    moments_views: [wgpu::TextureView; 2],
    _gbuffer: [wgpu::Texture; 2],
    gbuffer_views: [wgpu::TextureView; 2],
}

impl HistoryTargets {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let make = |label: &str| create_rgba32f_target(device, width, height, label);
        let (r0, rv0) = make("cadio svgf history rad 0");
        let (r1, rv1) = make("cadio svgf history rad 1");
        let (m0, mv0) = make("cadio svgf history moments 0");
        let (m1, mv1) = make("cadio svgf history moments 1");
        let (g0, gv0) = make("cadio svgf history gbuf 0");
        let (g1, gv1) = make("cadio svgf history gbuf 1");
        Self {
            _radiance: [r0, r1],
            radiance_views: [rv0, rv1],
            _moments: [m0, m1],
            moments_views: [mv0, mv1],
            _gbuffer: [g0, g1],
            gbuffer_views: [gv0, gv1],
        }
    }
}

/// GPU SVGF temporal reprojection and variance-guided A-Trous denoising pipeline.
pub(super) struct SvgfPipeline {
    reproject_bgl: wgpu::BindGroupLayout,
    variance_bgl: wgpu::BindGroupLayout,
    atrous_bgl: wgpu::BindGroupLayout,
    reproject_pipeline: wgpu::ComputePipeline,
    variance_pipeline: wgpu::ComputePipeline,
    atrous_pipeline: wgpu::ComputePipeline,
    reproject_uniforms: wgpu::Buffer,
    variance_uniforms: wgpu::Buffer,
    atrous_uniforms: [wgpu::Buffer; 3],
    motion_tex: wgpu::Texture,
    motion_view: wgpu::TextureView,
    history: Option<HistoryTargets>,
    history_index: usize,
    history_valid: bool,
    discard_radiance: bool,
    history_frames: u32,
    pub(super) radiance_frames: u32,
    interactive_frame_seed: u32,
    prev_camera: Option<CameraProjectionBasis>,
    width: u32,
    height: u32,
}

impl SvgfPipeline {
    pub(super) fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio studio pathtrace svgf shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace_svgf.wgsl").into()),
        });

        let reproject_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio svgf reproject bgl"),
            entries: &[
                uniform_entry(0),
                unfilterable_tex_entry(1),
                unfilterable_tex_entry(2),
                unfilterable_tex_entry(3),
                unfilterable_tex_entry(4),
                unfilterable_tex_entry(5),
                unfilterable_tex_entry(6),
                unfilterable_tex_entry(7),
                storage_tex_entry(8, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(9, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(10, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(11, wgpu::TextureFormat::Rgba32Float),
            ],
        });

        let variance_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio svgf variance bgl"),
            entries: &[
                uniform_entry(20),
                unfilterable_tex_entry(21),
                unfilterable_tex_entry(22),
                unfilterable_tex_entry(23),
                unfilterable_tex_entry(24),
                storage_tex_entry(25, wgpu::TextureFormat::Rgba32Float),
            ],
        });

        let atrous_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio svgf atrous bgl"),
            entries: &[
                uniform_entry(30),
                unfilterable_tex_entry(31),
                unfilterable_tex_entry(32),
                unfilterable_tex_entry(33),
                storage_tex_entry(34, wgpu::TextureFormat::Rgba32Float),
            ],
        });

        let make_pipeline = |label: &str, bgl: &wgpu::BindGroupLayout, entry: &str| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };

        let reproject_pipeline = make_pipeline(
            "cadio svgf reproject",
            &reproject_bgl,
            "svgf_reproject_main",
        );
        let variance_pipeline =
            make_pipeline("cadio svgf variance", &variance_bgl, "svgf_variance_main");
        let atrous_pipeline = make_pipeline("cadio svgf atrous", &atrous_bgl, "svgf_atrous_main");

        let reproject_uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio svgf reproject uniforms"),
            contents: bytemuck::bytes_of(&ReprojectUniforms {
                width,
                height,
                history_valid: 0,
                is_interactive: 1,
                alpha_min: INTERACTIVE_ALPHA_MIN,
                moments_alpha_min: INTERACTIVE_MOMENTS_ALPHA_MIN,
                max_history: INTERACTIVE_MAX_HISTORY,
                depth_threshold: DISOCCLUSION_DEPTH_THRESHOLD,
                normal_threshold: DISOCCLUSION_NORMAL_THRESHOLD,
                motion_boost_scale: INTERACTIVE_MOTION_BOOST_SCALE,
                _pad0: 0.0,
                _pad1: 0.0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let variance_uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio svgf variance uniforms"),
            contents: bytemuck::bytes_of(&VarianceUniforms {
                width,
                height,
                _pad0: 0,
                _pad1: 0,
                phi_normal: 64.0,
                phi_depth: 0.04,
                history_threshold: 4.0,
                _pad2: 0.0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let make_at_buf = |step: i32, phi_color: f32, remod: u32| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio svgf atrous uniforms"),
                contents: bytemuck::bytes_of(&AtrousUniforms {
                    width,
                    height,
                    step_size: step,
                    remodulate_output: remod,
                    phi_color,
                    phi_normal: 128.0,
                    phi_depth: 0.03,
                    _pad0: 0.0,
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };
        let atrous_uniforms = [
            make_at_buf(1, 3.2, 0),
            make_at_buf(2, 2.8, 0),
            make_at_buf(4, 2.4, 1),
        ];

        let (motion_tex, motion_view) =
            create_rgba32f_target(device, width, height, "cadio rt motion");

        Self {
            reproject_bgl,
            variance_bgl,
            atrous_bgl,
            reproject_pipeline,
            variance_pipeline,
            atrous_pipeline,
            reproject_uniforms,
            variance_uniforms,
            atrous_uniforms,
            motion_tex,
            motion_view,
            history: None,
            history_index: 0,
            history_valid: false,
            discard_radiance: false,
            history_frames: 0,
            radiance_frames: 0,
            interactive_frame_seed: 0,
            prev_camera: None,
            width,
            height,
        }
    }

    pub(super) fn motion_view(&self) -> &wgpu::TextureView {
        &self.motion_view
    }

    pub(super) fn motion_texture(&self) -> &wgpu::Texture {
        &self.motion_tex
    }

    pub(super) fn history_frames(&self) -> u32 {
        self.history_frames
    }

    pub(super) fn next_interactive_seed(&mut self) -> u32 {
        let seed = self.interactive_frame_seed;
        self.interactive_frame_seed = self.interactive_frame_seed.wrapping_add(1);
        seed
    }

    pub(super) fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let (motion_tex, motion_view) =
            create_rgba32f_target(device, width, height, "cadio rt motion");
        self.motion_tex = motion_tex;
        self.motion_view = motion_view;
        if self.history.is_some() {
            self.history = Some(HistoryTargets::new(device, width, height));
        }
        self.invalidate_history();
    }

    /// Retain previous-camera coordinates for temporal proposals without recycling mixed colour.
    pub(super) fn discard_radiance(&mut self) {
        self.discard_radiance = true;
        self.radiance_frames = 0;
    }

    pub(super) fn invalidate_history(&mut self) {
        self.history_valid = false;
        self.history_frames = 0;
        self.radiance_frames = 0;
        self.prev_camera = None;
    }

    /// Return `(prev_view_proj, prev_cam_eye, prev_cam_forward)` for packing into `PtUniforms`.
    /// `prev_cam_forward[3]` is `1.0` when temporal history matches the current dimensions and
    /// projection mode, otherwise `0.0`.
    pub(super) fn prev_camera_uniforms(
        &self,
        cur_is_ortho: bool,
    ) -> ([[f32; 4]; 4], [f32; 4], [f32; 4]) {
        if self.history_valid
            && let Some(prev) = self.prev_camera
            && prev.width == self.width
            && prev.height == self.height
            && prev.is_ortho == cur_is_ortho
        {
            let mut fwd = prev.cam_forward;
            fwd[3] = 1.0;
            return (prev.view_proj, prev.cam_eye, fwd);
        }
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        (identity, [0.0; 4], [0.0; 4])
    }

    /// Encode temporal reprojection, 3x3 spatial variance bootstrapping, and 3-pass variance-guided
    /// A-Trous denoising, leaving the remodulated HDR result in `denoise_views[0]`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_svgf(
        &mut self,
        timing: &super::pathtrace::timing::Timing,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        cur_radiance: &wgpu::TextureView,
        cur_guide: &wgpu::TextureView,
        cur_albedo: &wgpu::TextureView,
        denoise_views: &[wgpu::TextureView; 2],
        cur_camera: CameraProjectionBasis,
        is_interactive: bool,
    ) {
        let history = self
            .history
            .get_or_insert_with(|| HistoryTargets::new(device, self.width, self.height));
        let history_usable = self.history_valid
            && self.prev_camera.is_some_and(|p| {
                p.width == self.width
                    && p.height == self.height
                    && p.is_ortho == cur_camera.is_ortho
            });
        let read_idx = self.history_index;
        let write_idx = 1 - self.history_index;
        let wg_x = self.width.div_ceil(WORKGROUP_SIZE);
        let wg_y = self.height.div_ceil(WORKGROUP_SIZE);

        let rp = ReprojectUniforms {
            width: self.width,
            height: self.height,
            history_valid: u32::from(history_usable && !self.discard_radiance),
            is_interactive: u32::from(is_interactive),
            alpha_min: INTERACTIVE_ALPHA_MIN,
            moments_alpha_min: INTERACTIVE_MOMENTS_ALPHA_MIN,
            max_history: INTERACTIVE_MAX_HISTORY,
            depth_threshold: DISOCCLUSION_DEPTH_THRESHOLD,
            normal_threshold: DISOCCLUSION_NORMAL_THRESHOLD,
            motion_boost_scale: INTERACTIVE_MOTION_BOOST_SCALE,
            _pad0: 0.0,
            _pad1: 0.0,
        };
        queue.write_buffer(&self.reproject_uniforms, 0, bytemuck::bytes_of(&rp));

        // Pass 1: Temporal reprojection + moments -> history[write_idx] + denoise_views[0].
        let rp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio svgf reproject bg"),
            layout: &self.reproject_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.reproject_uniforms.as_entire_binding(),
                },
                tex_entry(1, cur_radiance),
                tex_entry(2, cur_guide),
                tex_entry(3, cur_albedo),
                tex_entry(4, &self.motion_view),
                tex_entry(5, &history.radiance_views[read_idx]),
                tex_entry(6, &history.moments_views[read_idx]),
                tex_entry(7, &history.gbuffer_views[read_idx]),
                tex_entry(8, &history.radiance_views[write_idx]),
                tex_entry(9, &history.moments_views[write_idx]),
                tex_entry(10, &history.gbuffer_views[write_idx]),
                tex_entry(11, &denoise_views[0]),
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cadio svgf reproject pass"),
                timestamp_writes: timing.pass("reprojection"),
            });
            pass.set_pipeline(&self.reproject_pipeline);
            pass.set_bind_group(0, &rp_bg, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }

        // Pass 2: Albedo demodulation + 3x3 spatial variance for history_len < 4 -> denoise_views[1].
        let vf = VarianceUniforms {
            width: self.width,
            height: self.height,
            _pad0: 0,
            _pad1: 0,
            phi_normal: 64.0,
            phi_depth: 0.04,
            history_threshold: 4.0,
            _pad2: 0.0,
        };
        queue.write_buffer(&self.variance_uniforms, 0, bytemuck::bytes_of(&vf));
        let vf_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio svgf variance bg"),
            layout: &self.variance_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 20,
                    resource: self.variance_uniforms.as_entire_binding(),
                },
                tex_entry(21, &denoise_views[0]),
                tex_entry(22, &history.moments_views[write_idx]),
                tex_entry(23, cur_guide),
                tex_entry(24, cur_albedo),
                tex_entry(25, &denoise_views[1]),
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cadio svgf variance pass"),
                timestamp_writes: timing.pass("variance"),
            });
            pass.set_pipeline(&self.variance_pipeline);
            pass.set_bind_group(0, &vf_bg, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }

        // Pass 3: 3-pass variance-guided A-Trous wavelet filter (steps 1, 2, 4):
        // denoise[1] -> denoise[0] -> denoise[1] -> denoise[0] (remodulated HDR).
        let configs = [(1i32, 3.2f32, 0u32), (2, 2.8, 0), (4, 2.4, 1)];
        let src_views = [&denoise_views[1], &denoise_views[0], &denoise_views[1]];
        let dst_views = [&denoise_views[0], &denoise_views[1], &denoise_views[0]];
        for (i, &(step_size, phi_color, remodulate_output)) in configs.iter().enumerate() {
            let at = AtrousUniforms {
                width: self.width,
                height: self.height,
                step_size,
                remodulate_output,
                phi_color,
                phi_normal: 128.0,
                phi_depth: 0.03,
                _pad0: 0.0,
            };
            queue.write_buffer(&self.atrous_uniforms[i], 0, bytemuck::bytes_of(&at));
            let at_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadio svgf atrous bg"),
                layout: &self.atrous_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 30,
                        resource: self.atrous_uniforms[i].as_entire_binding(),
                    },
                    tex_entry(31, src_views[i]),
                    tex_entry(32, cur_guide),
                    tex_entry(33, cur_albedo),
                    tex_entry(34, dst_views[i]),
                ],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cadio svgf atrous pass"),
                timestamp_writes: timing.pass("filter"),
            });
            pass.set_pipeline(&self.atrous_pipeline);
            pass.set_bind_group(0, &at_bg, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }

        self.radiance_frames = if rp.history_valid != 0 {
            self.radiance_frames.saturating_add(1)
        } else {
            1
        };
        self.discard_radiance = false;
        self.history_index = write_idx;
        self.history_valid = true;
        self.history_frames = if history_usable {
            self.history_frames.saturating_add(1)
        } else {
            1
        };
        self.prev_camera = Some(cur_camera);
    }
}

fn create_rgba32f_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn tex_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

pub(super) fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn storage_ro_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn unfilterable_tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn storage_tex_entry(
    binding: u32,
    format: wgpu::TextureFormat,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_viewer::{CameraState, NamedView, Point2, Projection, Vec3, Viewport};

    fn basis_from_camera(camera: &CameraState, width: u32, height: u32) -> CameraProjectionBasis {
        let viewport = Viewport::new(width as f32, height as f32);
        let center_ray = camera
            .ray(
                Point2::new(viewport.width * 0.5, viewport.height * 0.5),
                viewport,
            )
            .expect("center ray");
        let right_ray = camera
            .ray(Point2::new(viewport.width, viewport.height * 0.5), viewport)
            .expect("right ray");
        let top_ray = camera
            .ray(Point2::new(viewport.width * 0.5, 0.0), viewport)
            .expect("top ray");
        let eye = center_ray.0;
        let forward = center_ray.1.normalize().expect("forward");
        let is_ortho = camera.projection() == Projection::Orthographic;
        let (right, up, fwd_w, right_w) = if is_ortho {
            let r_off = right_ray.0 - eye;
            let u_off = top_ray.0 - eye;
            (
                r_off.normalize().expect("ortho right"),
                u_off.normalize().expect("ortho up"),
                u_off.length(),
                r_off.length(),
            )
        } else {
            let r_raw = right_ray.1 - forward * right_ray.1.dot(forward);
            let u_raw = top_ray.1 - forward * top_ray.1.dot(forward);
            (
                r_raw.normalize().expect("persp right"),
                u_raw.normalize().expect("persp up"),
                (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan(),
                viewport.width / viewport.height,
            )
        };
        CameraProjectionBasis::from_basis(
            [eye.x, eye.y, eye.z],
            [forward.x, forward.y, forward.z],
            [right.x, right.y, right.z],
            [up.x, up.y, up.z],
            fwd_w,
            right_w,
            is_ortho,
            width,
            height,
        )
    }

    #[test]
    fn motion_projection_matches_camera_rays_for_perspective_and_orthographic() {
        for projection in [Projection::Perspective, Projection::Orthographic] {
            let mut cam = CameraState::new(Vec3::new(3.0, -2.0, 1.5), 45.0);
            cam.set_named_view(NamedView::Iso);
            cam.set_projection(projection);
            let (w, h) = (320u32, 200u32);
            let vp = Viewport::new(w as f32, h as f32);
            let basis = basis_from_camera(&cam, w, h);

            for (px, py) in [(16, 20), (160, 100), (290, 175)] {
                let expected_uv = [(px as f32 + 0.5) / w as f32, (py as f32 + 0.5) / h as f32];
                let (origin, dir) = cam
                    .ray(Point2::new(px as f32 + 0.5, py as f32 + 0.5), vp)
                    .expect("pixel ray");
                let dir = dir.normalize().expect("unit dir");
                let t = 38.0f32;
                let world_p = origin + dir * t;
                let (uv, proj_t) = basis
                    .project_world_point([world_p.x, world_p.y, world_p.z])
                    .expect("point in front of camera projects");
                assert!(
                    (uv[0] - expected_uv[0]).abs() < 1.0e-5
                        && (uv[1] - expected_uv[1]).abs() < 1.0e-5,
                    "{projection:?}: projected uv {uv:?} != expected {expected_uv:?}"
                );
                assert!(
                    (proj_t - t).abs() < 1.0e-3,
                    "{projection:?}: projected t {proj_t} != {t}"
                );
            }

            // Orbiting shifts an off-pivot surface point cleanly without NaN/Inf.
            let mut orbited = cam;
            orbited.orbit(0.08, 0.03);
            let prev_basis = basis_from_camera(&cam, w, h);
            let sample_px = Point2::new(96.5, 72.5);
            let cur_ray = orbited.ray(sample_px, vp).expect("orbited ray");
            let world_p = cur_ray.0 + cur_ray.1.normalize().expect("dir") * 32.0;
            let (prev_uv, prev_t) = prev_basis
                .project_world_point([world_p.x, world_p.y, world_p.z])
                .expect("orbited world point projects into previous frame");
            let mv = [
                prev_uv[0] - sample_px.x / w as f32,
                prev_uv[1] - sample_px.y / h as f32,
            ];
            assert!(
                mv[0].abs() + mv[1].abs() > 0.005,
                "expected non-zero motion vector {mv:?}"
            );
            assert!(prev_t > 0.0 && prev_t.is_finite());
        }
    }

    #[test]
    fn disocclusion_validation_rejects_normal_depth_surface_id_and_sky_mismatches() {
        let body_a_mat0 = pack_surface_id(1, 0);
        let body_b_mat0 = pack_surface_id(2, 0);
        let body_a_mat1 = pack_surface_id(1, 1);
        assert_ne!(body_a_mat0, body_b_mat0);
        assert_ne!(body_a_mat0, body_a_mat1);

        // Matching surface, aligned normal (cos ~ 10 deg > 0.90), and depth within 5% passes.
        assert!(is_temporal_tap_consistent(
            body_a_mat0,
            body_a_mat0,
            [0.0, 0.0, 1.0],
            [0.17, 0.0, 0.985],
            50.0,
            51.0,
        ));

        // Normal rotated ~35 deg (dot = 0.82 < 0.90) is rejected.
        assert!(!is_temporal_tap_consistent(
            body_a_mat0,
            body_a_mat0,
            [0.0, 0.0, 1.0],
            [0.57, 0.0, 0.82],
            50.0,
            50.0,
        ));

        // Relative depth jump > 5% (e.g. foreground disocclusion) is rejected.
        assert!(!is_temporal_tap_consistent(
            body_a_mat0,
            body_a_mat0,
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            50.0,
            44.0,
        ));

        // Adjacent body with identical material is rejected via body_id in surface_id.
        assert!(!is_temporal_tap_consistent(
            body_a_mat0,
            body_b_mat0,
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            50.0,
            50.0,
        ));

        // Sky (0.0) and ground (-1.0) never cross-blend with geometry.
        assert!(!is_temporal_tap_consistent(
            0.0,
            0.0,
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            50.0,
            50.0,
        ));
        assert!(!is_temporal_tap_consistent(
            -1.0,
            body_a_mat0,
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            50.0,
            50.0,
        ));
        assert!(is_temporal_tap_consistent(
            -1.0,
            -1.0,
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            50.0,
            51.5,
        ));
    }

    #[test]
    fn uniform_structs_stay_16_byte_aligned() {
        assert_eq!(std::mem::size_of::<ReprojectUniforms>() % 16, 0);
        assert_eq!(std::mem::size_of::<VarianceUniforms>() % 16, 0);
        assert_eq!(std::mem::size_of::<AtrousUniforms>() % 16, 0);
    }
}
