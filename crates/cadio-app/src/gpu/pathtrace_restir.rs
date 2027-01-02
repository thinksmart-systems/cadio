//! ReSTIR DI (Reservoir-Based Spatiotemporal Importance Resampling for Direct Illumination).
//!
//! Owns the lazy per-pixel ping-pong reservoir storage buffers, primary surface cache textures,
//! and 3-pass hardware ray-query compute pipeline (`restir_initial_main` -> `restir_temporal_main`
//! -> `restir_spatial_resolve_main`), staying strictly within `wgpu::Limits::downlevel_defaults()`
//! (`<= 4` storage buffers and `<= 4` storage textures per shader stage).

use super::pathtrace_hw::HardwareScene;
use super::pathtrace_svgf::{
    storage_ro_entry, storage_tex_entry, unfilterable_tex_entry, uniform_entry,
};
use wgpu::util::DeviceExt as _;

const WORKGROUP_SIZE: u32 = 8;
/// Temporal reservoir history cap (`M <= 20`) preventing boiling and stale-shadow lag.
pub const MAX_TEMPORAL_RESERVOIR_M: f32 = 20.0;
/// Spatial neighbor disk radius (pixels) for 4-tap Pairwise MIS reuse.
const SPATIAL_REUSE_RADIUS_PX: f32 = 10.0;
/// Spatial neighbor taps per pixel (3-4 taps balanced for 60 FPS interactive SVGF).
const SPATIAL_REUSE_TAPS: u32 = 4;
/// Size of one WGSL `Reservoir` (`dir_w: vec4<f32>`, `stats: vec4<f32>` = 32 bytes).
const RESERVOIR_BYTES: u64 = 32;

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct RestirUniforms {
    width: u32,
    height: u32,
    history_valid: u32,
    frame_seed: u32,
    max_temporal_m: f32,
    spatial_radius: f32,
    spatial_taps: u32,
    enable_spatial: u32,
}

struct RestirTargets {
    res_temporal: [wgpu::Buffer; 2],
    _surf_pos_t: [wgpu::Texture; 2],
    surf_pos_t_views: [wgpu::TextureView; 2],
    _surf_norm_mat: [wgpu::Texture; 2],
    surf_norm_mat_views: [wgpu::TextureView; 2],
    _surf_geom_body: [wgpu::Texture; 2],
    surf_geom_body_views: [wgpu::TextureView; 2],
    direct_tex: wgpu::Texture,
    direct_view: wgpu::TextureView,
}

impl RestirTargets {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let res_bytes = u64::from(w) * u64::from(h) * RESERVOIR_BYTES;
        let make_res_buf = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: res_bytes,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let make_tex = |label: &str| create_rgba32f_target(device, w, h, label);
        let (p0, pv0) = make_tex("cadio restir surf pos_t 0");
        let (p1, pv1) = make_tex("cadio restir surf pos_t 1");
        let (n0, nv0) = make_tex("cadio restir surf norm_mat 0");
        let (n1, nv1) = make_tex("cadio restir surf norm_mat 1");
        let (g0, gv0) = make_tex("cadio restir surf geom_body 0");
        let (g1, gv1) = make_tex("cadio restir surf geom_body 1");
        let (direct_tex, direct_view) = make_tex("cadio restir direct_out");
        Self {
            res_temporal: [
                make_res_buf("cadio restir res temporal 0"),
                make_res_buf("cadio restir res temporal 1"),
            ],
            _surf_pos_t: [p0, p1],
            surf_pos_t_views: [pv0, pv1],
            _surf_norm_mat: [n0, n1],
            surf_norm_mat_views: [nv0, nv1],
            _surf_geom_body: [g0, g1],
            surf_geom_body_views: [gv0, gv1],
            direct_tex,
            direct_view,
        }
    }
}

/// Hardware ray-query ReSTIR DI compute pipeline (compiled only when `EXPERIMENTAL_RAY_QUERY` is enabled).
pub(super) struct RestirDiPipeline {
    initial_bgl: wgpu::BindGroupLayout,
    temporal_bgl: wgpu::BindGroupLayout,
    spatial_bgl: wgpu::BindGroupLayout,
    initial_pipeline: wgpu::ComputePipeline,
    temporal_pipeline: wgpu::ComputePipeline,
    spatial_pipeline: wgpu::ComputePipeline,
    uniforms: wgpu::Buffer,
    targets: Option<RestirTargets>,
    history_index: usize,
    history_valid: bool,
    width: u32,
    height: u32,
}

impl RestirDiPipeline {
    /// Compile the ReSTIR DI pipeline on a hardware ray-query device. Returns `None` if validation
    /// fails so the tracer silently stays on single-sample NEE.
    pub(super) fn new(device: &wgpu::Device, width: u32, height: u32) -> Option<Self> {
        let width = width.max(1);
        let height = height.max(1);
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio studio pathtrace restir shader"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("pathtrace_restir.wgsl"),
                    "\n",
                    include_str!("pathtrace_primary.wgsl")
                )
                .into(),
            ),
        });

        let initial_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio restir initial bgl"),
            entries: &[
                uniform_entry(0),
                uniform_entry(1),
                storage_ro_entry(2),
                accel_entry(3),
                storage_ro_entry(4),
                storage_ro_entry(5),
                storage_rw_entry(6),
                storage_tex_entry(7, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(8, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(9, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(10, wgpu::TextureFormat::Rgba32Float),
            ],
        });

        let temporal_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio restir temporal bgl"),
            entries: &[
                uniform_entry(0),
                uniform_entry(1),
                storage_ro_entry(2),
                accel_entry(3),
                storage_ro_entry(11),
                storage_ro_entry(12),
                storage_rw_entry(13),
                unfilterable_tex_entry(14),
                unfilterable_tex_entry(15),
                unfilterable_tex_entry(16),
                unfilterable_tex_entry(17),
                unfilterable_tex_entry(18),
                unfilterable_tex_entry(19),
                unfilterable_tex_entry(20),
            ],
        });

        let spatial_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio restir spatial bgl"),
            entries: &[
                uniform_entry(0),
                uniform_entry(1),
                storage_ro_entry(2),
                accel_entry(3),
                storage_ro_entry(4),
                storage_ro_entry(5),
                unfilterable_tex_entry(14),
                unfilterable_tex_entry(15),
                unfilterable_tex_entry(16),
                storage_ro_entry(21),
                storage_tex_entry(22, wgpu::TextureFormat::Rgba32Float),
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

        let initial_pipeline =
            make_pipeline("cadio restir initial", &initial_bgl, "restir_initial_main");
        let temporal_pipeline = make_pipeline(
            "cadio restir temporal",
            &temporal_bgl,
            "restir_temporal_main",
        );
        let spatial_pipeline = make_pipeline(
            "cadio restir spatial resolve",
            &spatial_bgl,
            "restir_spatial_resolve_main",
        );

        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio restir uniforms"),
            contents: bytemuck::bytes_of(&RestirUniforms {
                width,
                height,
                history_valid: 0,
                frame_seed: 0,
                max_temporal_m: MAX_TEMPORAL_RESERVOIR_M,
                spatial_radius: SPATIAL_REUSE_RADIUS_PX,
                spatial_taps: SPATIAL_REUSE_TAPS,
                enable_spatial: 1,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        if let Some(error) = pollster::block_on(scope.pop()) {
            eprintln!(
                "cadio-gpu: ReSTIR DI pipeline validation failed, falling back to single-sample NEE: {error}"
            );
            return None;
        }

        Some(Self {
            initial_bgl,
            temporal_bgl,
            spatial_bgl,
            initial_pipeline,
            temporal_pipeline,
            spatial_pipeline,
            uniforms,
            targets: None,
            history_index: 0,
            history_valid: false,
            width,
            height,
        })
    }

    pub(super) fn resize(&mut self, _device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.targets = None;
        self.invalidate_history();
    }

    pub(super) fn invalidate_history(&mut self) {
        self.history_valid = false;
    }

    /// Encode Pass 1 (M=8 RIS + visibility) -> Pass 2 (motion-vector temporal reuse, M <= 20) ->
    /// Pass 3 (4-tap Pairwise MIS spatial reuse + direct radiance resolve), returning the resolved
    /// `Rgba32Float` direct-lighting texture view for consumption by `trace_main`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode(
        &mut self,
        timing: &super::pathtrace::timing::Timing,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pt_uniforms: &wgpu::Buffer,
        hw_scene: &HardwareScene,
        motion_view: &wgpu::TextureView,
        primary: &wgpu::Buffer,
        frame_seed: u32,
        allow_temporal: bool,
    ) -> &wgpu::TextureView {
        let targets = self
            .targets
            .get_or_insert_with(|| RestirTargets::new(device, self.width, self.height));
        let prev_idx = self.history_index;
        let cur_idx = 1 - self.history_index;
        let temporal_usable = allow_temporal && self.history_valid;
        let wg_x = self.width.div_ceil(WORKGROUP_SIZE);
        let wg_y = self.height.div_ceil(WORKGROUP_SIZE);

        let ru = RestirUniforms {
            width: self.width,
            height: self.height,
            history_valid: u32::from(temporal_usable),
            frame_seed,
            max_temporal_m: MAX_TEMPORAL_RESERVOIR_M,
            spatial_radius: SPATIAL_REUSE_RADIUS_PX,
            spatial_taps: SPATIAL_REUSE_TAPS,
            enable_spatial: 1,
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&ru));

        // Pass 1: Initial M=8 RIS candidates + 1 visibility ray + surface cache + motion vectors.
        let init_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio restir initial bg"),
            layout: &self.initial_bgl,
            entries: &[
                buf_entry(0, pt_uniforms),
                buf_entry(1, &self.uniforms),
                buf_entry(2, hw_scene.materials()),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::AccelerationStructure(hw_scene.tlas()),
                },
                buf_entry(4, hw_scene.tri_shade()),
                buf_entry(5, hw_scene.instances_buf()),
                buf_entry(6, primary),
                tex_entry(7, &targets.surf_pos_t_views[cur_idx]),
                tex_entry(8, &targets.surf_norm_mat_views[cur_idx]),
                tex_entry(9, &targets.surf_geom_body_views[cur_idx]),
                tex_entry(10, motion_view),
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cadio restir initial pass"),
                timestamp_writes: timing.pass("visibility_di"),
            });
            pass.set_pipeline(&self.initial_pipeline);
            pass.set_bind_group(0, &init_bg, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }

        // Pass 2: Temporal reservoir reuse via exact per-instance motion vectors (M <= 20) +
        // visibility validation of temporal winners on opaque scenes (preventing zombie occluded
        // samples during kinematic TLAS sweeps). Still strictly 4 SB, 0 ST.
        let temp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio restir temporal bg"),
            layout: &self.temporal_bgl,
            entries: &[
                buf_entry(0, pt_uniforms),
                buf_entry(1, &self.uniforms),
                buf_entry(2, hw_scene.materials()),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::AccelerationStructure(hw_scene.tlas()),
                },
                buf_entry(11, primary),
                buf_entry(12, &targets.res_temporal[prev_idx]),
                buf_entry(13, &targets.res_temporal[cur_idx]),
                tex_entry(14, &targets.surf_pos_t_views[cur_idx]),
                tex_entry(15, &targets.surf_norm_mat_views[cur_idx]),
                tex_entry(16, &targets.surf_geom_body_views[cur_idx]),
                tex_entry(17, motion_view),
                tex_entry(18, &targets.surf_pos_t_views[prev_idx]),
                tex_entry(19, &targets.surf_norm_mat_views[prev_idx]),
                tex_entry(20, &targets.surf_geom_body_views[prev_idx]),
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cadio restir temporal pass"),
                timestamp_writes: timing.pass("temporal_di"),
            });
            pass.set_pipeline(&self.temporal_pipeline);
            pass.set_bind_group(0, &temp_bg, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }

        // Pass 3: 4-tap Pairwise MIS spatial reuse + visibility validation + direct HDR output.
        let spat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio restir spatial resolve bg"),
            layout: &self.spatial_bgl,
            entries: &[
                buf_entry(0, pt_uniforms),
                buf_entry(1, &self.uniforms),
                buf_entry(2, hw_scene.materials()),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::AccelerationStructure(hw_scene.tlas()),
                },
                buf_entry(4, hw_scene.tri_shade()),
                buf_entry(5, hw_scene.instances_buf()),
                tex_entry(14, &targets.surf_pos_t_views[cur_idx]),
                tex_entry(15, &targets.surf_norm_mat_views[cur_idx]),
                tex_entry(16, &targets.surf_geom_body_views[cur_idx]),
                buf_entry(21, &targets.res_temporal[cur_idx]),
                tex_entry(22, &targets.direct_view),
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cadio restir spatial resolve pass"),
                timestamp_writes: timing.pass("spatial_di"),
            });
            pass.set_pipeline(&self.spatial_pipeline);
            pass.set_bind_group(0, &spat_bg, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
        }

        self.history_index = cur_idx;
        self.history_valid = allow_temporal;
        &targets.direct_view
    }

    #[allow(dead_code)]
    pub(super) fn direct_texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.direct_tex)
    }
}

/// Create a 1×1 zero `Rgba32Float` placeholder texture so `pathtrace_hw.wgsl` always binds a valid
/// `@binding(10) restir_direct_in` texture even when ReSTIR DI is disabled.
pub(super) fn create_fallback_direct_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let (tex, view) = create_rgba32f_target(device, 1, 1, "cadio restir fallback 1x1");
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
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn buf_entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn tex_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

pub(super) fn storage_rw_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: false },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn accel_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::AccelerationStructure {
            vertex_return: false,
        },
        count: None,
    }
}

/// CPU reference evaluator of Pairwise MIS spatial reuse weights (mirrors `restir_spatial_resolve_main`)
/// used to mathematically verify zero bias and energy conservation across arbitrary target PDFs.
pub fn pairwise_mis_weights(
    m_c: f64,
    p_c_at_c: f64,
    neighbors: &[(f64, f64, f64, f64)], // (m_q, p_q_at_q, p_c_at_q, p_q_at_c)
) -> (f64, Vec<f64>) {
    let k = neighbors.len();
    if k == 0 {
        return (1.0, Vec::new());
    }
    let inv_k = 1.0 / (k as f64);
    let m_c_share = m_c * inv_k;
    let mut mis_c_acc = 0.0;
    let mut mis_neighbors = Vec::with_capacity(k);
    for &(m_q, p_q_at_q, p_c_at_q, p_q_at_c) in neighbors {
        if p_c_at_c > 1.0e-12 {
            let m_c_pair =
                (m_c_share * p_c_at_c) / (m_c_share * p_c_at_c + m_q * p_q_at_c).max(1.0e-12);
            mis_c_acc += inv_k * m_c_pair;
        } else {
            mis_c_acc += inv_k;
        }
        let m_i = if p_q_at_q > 1.0e-12 && p_c_at_q > 1.0e-12 {
            inv_k * (m_q * p_q_at_q) / (m_c_share * p_c_at_q + m_q * p_q_at_q).max(1.0e-12)
        } else {
            0.0
        };
        mis_neighbors.push(m_i);
    }
    (mis_c_acc, mis_neighbors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restir_uniforms_alignment_and_pairwise_mis_partition_of_unity() {
        assert_eq!(std::mem::size_of::<RestirUniforms>(), 32);
        assert_eq!(std::mem::size_of::<RestirUniforms>() % 16, 0);

        // Identical PDFs & counts across center + 4 neighbors -> exact 1/5 partition of unity.
        let (mc, mn) = pairwise_mis_weights(
            8.0,
            2.5,
            &[
                (8.0, 2.5, 2.5, 2.5),
                (8.0, 2.5, 2.5, 2.5),
                (8.0, 2.5, 2.5, 2.5),
                (8.0, 2.5, 2.5, 2.5),
            ],
        );
        assert!((mc - 0.2).abs() < 1.0e-12, "mc={mc}");
        for w in &mn {
            assert!((w - 0.2).abs() < 1.0e-12, "w={w}");
        }
        let sum = mc + mn.iter().sum::<f64>();
        assert!((sum - 1.0).abs() < 1.0e-12, "sum={sum}");

        // Disjoint support (`p_q(y_c) == 0` and `p_c(y_q) == 0`) preserves canonical weight = 1.0
        // (zero darkening at shadow / crease boundaries!).
        let (mc_edge, mn_edge) =
            pairwise_mis_weights(8.0, 3.0, &[(20.0, 1.5, 0.0, 0.0), (20.0, 4.0, 0.0, 0.0)]);
        assert!((mc_edge - 1.0).abs() < 1.0e-12, "mc_edge={mc_edge}");
        assert!(mn_edge.iter().all(|&w| w == 0.0));
    }

    #[test]
    fn ris_m8_estimator_is_unbiased_and_reduces_variance_vs_single_sample() {
        // Discrete 4-light studio proxy matching 4 softbox selection probabilities where only 1
        // light faces the surface normal strongly (classic multi-light studio variance case).
        let q = [0.52_f64, 0.26, 0.12, 0.10];
        let g = [0.05_f64, 0.0, 3.8, 0.15]; // Warm rear accent faces this normal; overhead is grazing.
        let exact_integral: f64 = g.iter().sum();

        let sample_idx = |u: f64| -> usize {
            let mut acc = 0.0;
            for (i, &p) in q.iter().enumerate() {
                acc += p;
                if u <= acc {
                    return i;
                }
            }
            q.len() - 1
        };

        let mut rng_state: u64 = 0x1234_5678_9abc_def0;
        let mut next_u = || -> f64 {
            rng_state = rng_state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((rng_state >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
        };

        let trials = 40_000usize;
        let mut naive_sum = 0.0;
        let mut naive_sq = 0.0;
        let mut ris_sum = 0.0;
        let mut ris_sq = 0.0;

        for _ in 0..trials {
            let idx = sample_idx(next_u());
            let est_naive = g[idx] / q[idx];
            naive_sum += est_naive;
            naive_sq += est_naive * est_naive;

            let mut w_sum = 0.0;
            let mut chosen = 0usize;
            for _ in 0..8 {
                let c = sample_idx(next_u());
                let p_hat = g[c];
                let w = p_hat / q[c];
                w_sum += w;
                if w_sum > 0.0 && next_u() * w_sum < w {
                    chosen = c;
                }
            }
            let est_ris = if g[chosen] > 0.0 {
                let big_w = (w_sum / 8.0) / g[chosen];
                g[chosen] * big_w
            } else {
                0.0
            };
            ris_sum += est_ris;
            ris_sq += est_ris * est_ris;
        }

        let naive_mean = naive_sum / trials as f64;
        let ris_mean = ris_sum / trials as f64;
        let naive_var = naive_sq / trials as f64 - naive_mean * naive_mean;
        let ris_var = ris_sq / trials as f64 - ris_mean * ris_mean;

        assert!(
            (ris_mean - exact_integral).abs() / exact_integral < 0.02,
            "RIS estimator must remain unbiased: got {ris_mean:.4} vs exact {exact_integral:.4}"
        );
        assert!(
            (naive_mean - exact_integral).abs() / exact_integral < 0.03,
            "naive reference sanity check: got {naive_mean:.4} vs {exact_integral:.4}"
        );
        assert!(
            ris_var < naive_var * 0.25,
            "M=8 RIS must slash variance vs single-sample NEE: ris_var={ris_var:.4}, naive_var={naive_var:.4}"
        );
    }
}
