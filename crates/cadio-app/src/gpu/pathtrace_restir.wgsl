// ReSTIR DI (Reservoir-Based Spatiotemporal Importance Resampling for Direct Illumination).
//
// Three `@workgroup_size(8, 8, 1)` hardware ray-query compute passes staying strictly within
// `wgpu::Limits::downlevel_defaults()` (<= 4 storage buffers & <= 4 storage textures per stage):
// 1. `restir_initial_main`: Primary HW ray hit + M=8 initial RIS candidates across the studio
//    softbox rig weighted by `p_hat = luminance(L_soft * ground_tr * f_bsdf * cos * w_nee)` +
//    single visibility ray on the winner + exact per-instance kinematic motion vectors.
// 2. `restir_temporal_main`: Motion-vector temporal reservoir reuse with disocclusion gating
//    (`body_id`, `material_index`, normal dot >= 0.90, relative depth <= 5%), `M <= 20` clamp,
//    and Generalized Balance Heuristic MIS (100% unbiased, zero darkening).
// 3. `restir_spatial_resolve_main`: 4-tap spatial neighbor reuse with exact Pairwise MIS
//    (Lin et al. 2022), visibility validation for reused winners, and direct HDR radiance output.
enable wgpu_ray_query;

const PI: f32 = 3.14159265359;
const TWO_PI: f32 = 6.28318530718;
const INV_PI: f32 = 0.31830988618;
const GROUND_FADE_RADIUS_MUL: f32 = 2.8;
const T_MIN: f32 = 1.0e-4;
const T_MAX: f32 = 1.0e9;
const INDIRECT_CLAMP: f32 = 12.0;
const MAX_SHADOW_TRANSMISSIONS: u32 = 8u;
const INITIAL_RIS_CANDIDATES: u32 = 8u;
const MAX_RESERVOIR_W: f32 = 25.0;

struct PtUniforms {
    cam_eye: vec4<f32>,
    cam_forward: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    background: vec4<f32>,
    ground_info: vec4<f32>,
    scene_center: vec4<f32>,
    clip_plane: vec4<f32>,
    dims: vec4<u32>,
    batch_info: vec4<u32>,
    prev_view_proj: mat4x4<f32>,
    prev_cam_eye: vec4<f32>,
    prev_cam_forward: vec4<f32>,
};

struct RestirUniforms {
    width: u32,
    height: u32,
    history_valid: u32,
    frame_seed: u32,
    max_temporal_m: f32,
    spatial_radius: f32,
    spatial_taps: u32,
    enable_spatial: u32,
};

struct GpuInstance {
    tri_offset: u32,
    tri_count: u32,
    material_index: u32,
    body_id: u32,
    model_row0: vec4<f32>,
    model_row1: vec4<f32>,
    model_row2: vec4<f32>,
    cur_to_prev_row0: vec4<f32>,
    cur_to_prev_row1: vec4<f32>,
    cur_to_prev_row2: vec4<f32>,
};

struct GpuTriShade {
    n0: vec3<f32>,
    material_index: u32,
    n1: vec3<f32>,
    body_id: u32,
    n2: vec3<f32>,
    geom_n_oct: u32,
};

struct GpuMaterial {
    base_color: vec3<f32>,
    metallic: f32,
    roughness: f32,
    ior: f32,
    transmission: f32,
    surface_kind: f32,
    attenuation_color: vec3<f32>,
    attenuation_distance: f32,
    coat: f32,
    coat_roughness: f32,
    thin_walled: f32,
    _pad: f32,
};

struct Reservoir {
    // xyz = selected world-space light direction `wi`, w = unbiased contribution weight `W`.
    dir_w: vec4<f32>,
    // x = w_sum, y = M (effective candidate count), z = p_hat at owning pixel,
    // w = source flag (0 = invalid, 1 = canonical verified, 2 = temporal reused).
    stats: vec4<f32>,
};

// --- Shared bindings across passes ---
@group(0) @binding(0) var<uniform> pt: PtUniforms;
@group(0) @binding(1) var<uniform> ru: RestirUniforms;
@group(0) @binding(2) var<storage, read> materials: array<GpuMaterial>;
@group(0) @binding(3) var acc_struct: acceleration_structure;
@group(0) @binding(4) var<storage, read> tri_shade: array<GpuTriShade>;
@group(0) @binding(5) var<storage, read> instances: array<GpuInstance>;

// --- Pass 1 (`restir_initial_main`) outputs: 4 SB total (2,4,5,6), 4 ST total (7,8,9,10) ---
@group(0) @binding(6) var<storage, read_write> res_initial_out: array<Reservoir>;
@group(0) @binding(7) var surf_pos_t_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(8) var surf_norm_mat_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(9) var surf_geom_body_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(10) var motion_out: texture_storage_2d<rgba32float, write>;

// --- Pass 2 (`restir_temporal_main`) bindings: 4 SB total (2,11,12,13), 0 ST ---
@group(0) @binding(11) var<storage, read> res_init_in: array<Reservoir>;
@group(0) @binding(12) var<storage, read> res_prev_in: array<Reservoir>;
@group(0) @binding(13) var<storage, read_write> res_temp_out: array<Reservoir>;
@group(0) @binding(14) var cur_pos_t: texture_2d<f32>;
@group(0) @binding(15) var cur_norm_mat: texture_2d<f32>;
@group(0) @binding(16) var cur_geom_body: texture_2d<f32>;
@group(0) @binding(17) var motion_in: texture_2d<f32>;
@group(0) @binding(18) var prev_pos_t: texture_2d<f32>;
@group(0) @binding(19) var prev_norm_mat: texture_2d<f32>;
@group(0) @binding(20) var prev_geom_body: texture_2d<f32>;

// --- Pass 3 (`restir_spatial_resolve_main`) bindings: 4 SB total (2,4,5,21), 1 ST (22) ---
@group(0) @binding(21) var<storage, read> res_temp_in: array<Reservoir>;
@group(0) @binding(22) var direct_out: texture_storage_2d<rgba32float, write>;

// --- Deterministic RNG ---
fn wang_hash(seed_in: u32) -> u32 {
    var s = (seed_in ^ 61u) ^ (seed_in >> 16u);
    s = s * 9u;
    s = s ^ (s >> 4u);
    s = s * 0x27d4eb2du;
    s = s ^ (s >> 15u);
    return s;
}

fn pcg_next(state: ptr<function, u32>) -> u32 {
    let old = *state;
    *state = old * 747796405u + 2891336453u;
    let word = ((old >> ((old >> 28u) + 4u)) ^ old) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand01(state: ptr<function, u32>) -> f32 {
    return f32(pcg_next(state)) * (1.0 / 4294967296.0);
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn sanitize_f32(v: f32) -> f32 {
    return select(0.0, v, v >= 0.0 && v < 1.0e6);
}

fn sanitize_rgb(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(sanitize_f32(c.r), sanitize_f32(c.g), sanitize_f32(c.b));
}

fn empty_reservoir() -> Reservoir {
    return Reservoir(vec4<f32>(0.0, 1.0, 0.0, 0.0), vec4<f32>(0.0, 0.0, 0.0, 0.0));
}

// --- Studio Softbox Rig (identical constants to pathtrace_hw.wgsl) ---
struct Softbox {
    center_dir: vec3<f32>,
    right_dir: vec3<f32>,
    up_dir: vec3<f32>,
    half_w: f32,
    half_h: f32,
    feather: f32,
    inv_area: f32,
    select_prob: f32,
    radiance: vec3<f32>,
};

const SB0 = Softbox(
    vec3<f32>(0.26088853, 0.90307569, 0.34116193),
    vec3<f32>(-0.96071418, 0.27753965, 0.00000000),
    vec3<f32>(-0.09468596, -0.32775910, 0.94000454),
    0.44,
    0.24,
    0.035,
    2.36742424,
    0.51799472,
    vec3<f32>(6.6, 6.45, 6.15),
);
const SB1 = Softbox(
    vec3<f32>(-0.34006802, 0.46009203, -0.82016405),
    vec3<f32>(-0.92374211, 0.00000000, 0.38301502),
    vec3<f32>(0.17622216, 0.88787123, 0.42500638),
    0.14,
    0.52,
    0.028,
    3.43406593,
    0.25871868,
    vec3<f32>(4.1, 4.75, 5.7),
);
const SB2 = Softbox(
    vec3<f32>(0.81787628, 0.31917123, -0.47875685),
    vec3<f32>(-0.50517920, 0.00000000, -0.86301447),
    vec3<f32>(-0.27544939, 0.94769706, 0.16123867),
    0.12,
    0.44,
    0.028,
    4.73484848,
    0.11806291,
    vec3<f32>(3.5, 2.85, 2.25),
);
const SB3 = Softbox(
    vec3<f32>(-0.78074206, 0.36034249, 0.51048519),
    vec3<f32>(0.54724936, 0.00000000, 0.83696961),
    vec3<f32>(0.30159571, 0.93282007, -0.19719720),
    0.38,
    0.26,
    0.085,
    2.53036437,
    0.10522368,
    vec3<f32>(1.25, 1.42, 1.68),
);

fn world_to_studio_dir(dir: vec3<f32>) -> vec3<f32> {
    let z_up = pt.cam_up.w > 0.5;
    return select(dir, vec3<f32>(dir.x, dir.z, -dir.y), z_up);
}

fn studio_to_world_dir(d: vec3<f32>) -> vec3<f32> {
    let z_up = pt.cam_up.w > 0.5;
    return select(d, vec3<f32>(d.x, -d.z, d.y), z_up);
}

fn rect_softbox_mask(d: vec3<f32>, sb: Softbox) -> f32 {
    let ndot = dot(d, sb.center_dir);
    if ndot <= 0.05 {
        return 0.0;
    }
    let inv_z = 1.0 / ndot;
    let u = abs(dot(d, sb.right_dir) * inv_z);
    let v = abs(dot(d, sb.up_dir) * inv_z);
    let mx = 1.0 - smoothstep(sb.half_w - sb.feather, sb.half_w + sb.feather, u);
    let my = 1.0 - smoothstep(sb.half_h - sb.feather, sb.half_h + sb.feather, v);
    return mx * my;
}

fn studio_softboxes(dir: vec3<f32>) -> vec3<f32> {
    let d = world_to_studio_dir(dir);
    return SB0.radiance * rect_softbox_mask(d, SB0)
        + SB1.radiance * rect_softbox_mask(d, SB1)
        + SB2.radiance * rect_softbox_mask(d, SB2)
        + SB3.radiance * rect_softbox_mask(d, SB3);
}

fn softbox_pdf_one(d: vec3<f32>, sb: Softbox) -> f32 {
    let ndot = dot(d, sb.center_dir);
    if ndot <= 0.05 {
        return 0.0;
    }
    let inv_z = 1.0 / ndot;
    let u = abs(dot(d, sb.right_dir) * inv_z);
    let v = abs(dot(d, sb.up_dir) * inv_z);
    if u > sb.half_w || v > sb.half_h {
        return 0.0;
    }
    return sb.inv_area * inv_z * inv_z * inv_z;
}

fn softbox_nee_pdf(dir: vec3<f32>) -> f32 {
    let d = world_to_studio_dir(dir);
    return SB0.select_prob * softbox_pdf_one(d, SB0)
        + SB1.select_prob * softbox_pdf_one(d, SB1)
        + SB2.select_prob * softbox_pdf_one(d, SB2)
        + SB3.select_prob * softbox_pdf_one(d, SB3);
}

fn sample_softbox_dir(rng: ptr<function, u32>) -> vec3<f32> {
    let r = rand01(rng);
    var sb = SB3;
    if r <= 0.51799472 {
        sb = SB0;
    } else if r <= 0.77671340 {
        sb = SB1;
    } else if r <= 0.89477632 {
        sb = SB2;
    }
    let u = (rand01(rng) * 2.0 - 1.0) * sb.half_w;
    let v = (rand01(rng) * 2.0 - 1.0) * sb.half_h;
    let d = normalize(sb.center_dir + sb.right_dir * u + sb.up_dir * v);
    return studio_to_world_dir(d);
}

// --- BSDF & Triplanar Micro-Surface Helpers (exact match with pathtrace_hw.wgsl) ---
fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let m = clamp(1.0 - cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (vec3<f32>(1.0) - f0) * (m2 * m2 * m);
}

fn fresnel_dielectric(cos_theta_i: f32, eta: f32) -> f32 {
    let cos_i = clamp(cos_theta_i, 0.0, 1.0);
    let sin2_t = eta * eta * max(1.0 - cos_i * cos_i, 0.0);
    if sin2_t >= 1.0 {
        return 1.0;
    }
    let cos_t = sqrt(max(1.0 - sin2_t, 0.0));
    let rs = (eta * cos_i - cos_t) / max(eta * cos_i + cos_t, 1.0e-6);
    let rp = (cos_i - eta * cos_t) / max(cos_i + eta * cos_t, 1.0e-6);
    return clamp(0.5 * (rs * rs + rp * rp), 0.0, 1.0);
}

fn medium_absorption_coeff(att_color: vec3<f32>, att_dist: f32) -> vec3<f32> {
    let c = clamp(att_color, vec3<f32>(1.0e-4), vec3<f32>(1.0));
    return -log(c) / max(att_dist, 1.0e-5);
}

fn g1_smith_ggx(ndotx: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let denom = ndotx + sqrt(a2 + (1.0 - a2) * ndotx * ndotx);
    return (2.0 * ndotx) / max(denom, 1.0e-6);
}

fn ggx_d(ndoth: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let c = max(ndoth, 0.0);
    let denom = c * c * (a2 - 1.0) + 1.0;
    let ratio = alpha / max(denom, 1.0e-10);
    return (ratio * ratio) * INV_PI;
}

fn bsdf_mix_pdf(
    wo: vec3<f32>,
    wi: vec3<f32>,
    n: vec3<f32>,
    alpha: f32,
    p_spec: f32,
    p_diff: f32,
) -> f32 {
    let ndotv = max(dot(n, wo), 1.0e-4);
    let ndotl = max(dot(n, wi), 0.0);
    let h = normalize(wo + wi);
    let ndoth = max(dot(n, h), 0.0);
    let pdf_vndf = (g1_smith_ggx(ndotv, alpha) * ggx_d(ndoth, alpha)) / (4.0 * ndotv);
    return p_spec * pdf_vndf + p_diff * (ndotl / PI);
}

fn hash21(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn value_noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

struct MicroPlaneSample {
    albedo_mul: f32,
    rough_delta: f32,
    bump_u: f32,
    bump_v: f32,
};

fn footprint_gain(uv_freq: vec2<f32>, footprint_p: f32) -> f32 {
    let cycles = length(uv_freq) * footprint_p;
    return 1.0 - smoothstep(0.35, 0.85, cycles);
}

fn sample_micro_plane(uv: vec2<f32>, kind: i32, footprint_p: f32) -> MicroPlaneSample {
    var out: MicroPlaneSample;
    out.albedo_mul = 1.0;
    out.rough_delta = 0.0;
    out.bump_u = 0.0;
    out.bump_v = 0.0;
    if kind == 1 {
        let f1 = vec2<f32>(0.8, 26.0);
        let f2 = vec2<f32>(2.4, 68.0);
        let gain1 = footprint_gain(f1, footprint_p);
        let gain2 = footprint_gain(f2, footprint_p);
        let n1 = value_noise2(uv * f1);
        let n2 = value_noise2(uv * f2 + vec2<f32>(13.7, 5.3));
        let streak = (n1 - 0.5) * 0.65 * gain1 + (n2 - 0.5) * 0.35 * gain2;
        let eps = 0.012;
        let dv = (value_noise2((uv + vec2<f32>(0.0, eps)) * f1) - n1) * gain1;
        out.albedo_mul = 1.0 + streak * 0.12;
        out.rough_delta = streak * 0.11;
        out.bump_v = clamp(dv * 1.4, -0.07, 0.07);
    } else if kind == 2 {
        let weave_gain = footprint_gain(vec2<f32>(2.4, 2.4), footprint_p);
        let fiber_gain = footprint_gain(vec2<f32>(9.6, 9.6), footprint_p);
        let wuv = uv * 2.4;
        let cell = floor(wuv);
        let f = fract(wuv);
        let phase = ((i32(cell.x) + i32(cell.y)) % 4 + 4) % 4;
        let is_warp = phase < 2;
        let strand_u = sin(f.x * PI);
        let strand_v = sin(f.y * PI);
        let profile = select(strand_v, strand_u, is_warp);
        let micro_fibers = sin(select(f.x, f.y, is_warp) * TWO_PI * 4.0) * 0.06 * fiber_gain;
        let sheen = select(-0.22, 0.24, is_warp);
        let weave_detail = clamp(0.76 + profile * 0.34 + sheen, 0.55, 1.42) - 1.0;
        out.albedo_mul = clamp(1.0 + weave_detail * weave_gain + micro_fibers, 0.55, 1.42);
        let rough = select(0.07, -0.05, is_warp) + (1.0 - profile) * 0.06;
        out.rough_delta = rough * weave_gain;
        let slope_u = cos(f.x * PI) * 0.14 * weave_gain;
        let slope_v = cos(f.y * PI) * 0.14 * weave_gain;
        out.bump_u = select(slope_u * 0.25, slope_u, is_warp);
        out.bump_v = select(slope_v, slope_v * 0.25, is_warp);
    } else if kind == 3 {
        let grain_gain1 = footprint_gain(vec2<f32>(9.0, 9.0), footprint_p);
        let grain_gain2 = footprint_gain(vec2<f32>(24.0, 24.0), footprint_p);
        let g1 = value_noise2(uv * 9.0);
        let g2 = value_noise2(uv * 24.0 + vec2<f32>(7.1, 19.3));
        let grain = (g1 - 0.5) * 0.55 * grain_gain1 + (g2 - 0.5) * 0.45 * grain_gain2;
        let eps = 0.018;
        let gx = (value_noise2((uv + vec2<f32>(eps, 0.0)) * 24.0 + vec2<f32>(7.1, 19.3)) - g2) * grain_gain2;
        let gy = (value_noise2((uv + vec2<f32>(0.0, eps)) * 24.0 + vec2<f32>(7.1, 19.3)) - g2) * grain_gain2;
        out.albedo_mul = 1.0 + grain * 0.22;
        out.rough_delta = grain * 0.18;
        out.bump_u = clamp(gx * 0.32, -0.12, 0.12);
        out.bump_v = clamp(gy * 0.32, -0.12, 0.12);
    } else if kind == 4 {
        let gain44 = footprint_gain(vec2<f32>(44.0, 44.0), footprint_p);
        let gain88 = footprint_gain(vec2<f32>(88.0, 88.0), footprint_p);
        let feed_gain = footprint_gain(vec2<f32>(3.0, 14.0), footprint_p);
        let ridge = sin(uv.y * 44.0) * 0.7 * gain44 + sin(uv.y * 88.0 + 0.8) * 0.3 * gain88;
        let feed = (value_noise2(uv * vec2<f32>(3.0, 14.0)) - 0.5) * feed_gain;
        let slope = cos(uv.y * 44.0) * 0.065 * gain44;
        out.albedo_mul = 1.0 + ridge * 0.065 + feed * 0.04;
        out.rough_delta = ridge * 0.045 + feed * 0.03;
        out.bump_v = slope;
    }
    return out;
}

fn pixel_footprint(path_len: f32) -> f32 {
    let pixels_y = max(f32(pt.dims.y), 1.0);
    if pt.cam_eye.w > 0.5 {
        return max(2.0 * pt.cam_forward.w / pixels_y, 1.0e-5);
    }
    return max(2.0 * pt.cam_forward.w * max(path_len, T_MIN) / pixels_y, 1.0e-5);
}

struct MicroSurface {
    base_color: vec3<f32>,
    roughness: f32,
    normal: vec3<f32>,
};

fn eval_micro_surface(
    hit_pos: vec3<f32>,
    n: vec3<f32>,
    geom_n: vec3<f32>,
    mat: GpuMaterial,
    pixel_size: f32,
) -> MicroSurface {
    let kind = i32(round(mat.surface_kind));
    if kind <= 0 {
        return MicroSurface(mat.base_color, clamp(mat.roughness, 0.015, 1.0), n);
    }
    let aw = pow(abs(n), vec3<f32>(4.0));
    let tw = aw / max(aw.x + aw.y + aw.z, 1.0e-5);
    let freq = 24.0 / max(pt.ground_info.z, 1.0);
    let p = hit_pos * freq;
    let footprint_p = pixel_size * freq;

    let sx = sample_micro_plane(p.zy, kind, footprint_p);
    let sy = sample_micro_plane(p.xz, kind, footprint_p);
    let sz = sample_micro_plane(p.xy, kind, footprint_p);

    let albedo_mul = sx.albedo_mul * tw.x + sy.albedo_mul * tw.y + sz.albedo_mul * tw.z;
    let rough_delta = sx.rough_delta * tw.x + sy.rough_delta * tw.y + sz.rough_delta * tw.z;

    let perturb_x = vec3<f32>(0.0, sx.bump_v, sx.bump_u);
    let perturb_y = vec3<f32>(sy.bump_u, 0.0, sy.bump_v);
    let perturb_z = vec3<f32>(sz.bump_u, sz.bump_v, 0.0);
    let perturb = perturb_x * tw.x + perturb_y * tw.y + perturb_z * tw.z;

    var perturbed_n = normalize(n + perturb);
    if dot(perturbed_n, geom_n) < 0.05 {
        perturbed_n = normalize(mix(perturbed_n, geom_n, 0.35));
    }
    return MicroSurface(
        clamp(mat.base_color * albedo_mul, vec3<f32>(0.005), vec3<f32>(0.99)),
        clamp(mat.roughness + rough_delta, 0.04, 1.0),
        perturbed_n,
    );
}

fn intersect_ground(origin: vec3<f32>, dir: vec3<f32>, world_up: vec3<f32>) -> f32 {
    if pt.ground_info.y < 0.5 || pt.dims.w == 0u {
        return -1.0;
    }
    let denom = dot(dir, world_up);
    if abs(denom) < 1.0e-6 {
        return -1.0;
    }
    let t = (pt.ground_info.x - dot(origin, world_up)) / denom;
    return select(-1.0, t, t > T_MIN);
}

// Evaluate exact unoccluded bounce-0 direct NEE integrand:
// `g(wi) = L_soft(wi) * ground_tr(x, wi) * f_bsdf(wo, wi) * cos(n, wi) * w_nee(wi)`.
fn eval_direct_nee_integrand(
    hit_pos: vec3<f32>,
    n: vec3<f32>,
    geom_n: vec3<f32>,
    wo: vec3<f32>,
    mat: GpuMaterial,
    base_color: vec3<f32>,
    roughness: f32,
    wi: vec3<f32>,
    world_up: vec3<f32>,
) -> vec3<f32> {
    let ndotl = dot(n, wi);
    if ndotl <= 1.0e-4 || dot(geom_n, wi) <= 0.0 {
        return vec3<f32>(0.0);
    }
    let ray_eps = max(pt.ground_info.z * 2.0e-4, 2.0e-4);
    let shadow_origin = hit_pos + geom_n * ray_eps;
    var ground_transmittance = 1.0;
    let t_ground_nee = intersect_ground(shadow_origin, wi, world_up);
    if t_ground_nee > T_MIN {
        let gp_nee = shadow_origin + wi * t_ground_nee;
        let delta_nee = gp_nee - pt.scene_center.xyz;
        let horiz_nee = delta_nee - world_up * dot(delta_nee, world_up);
        let max_r_nee = max(pt.ground_info.z * GROUND_FADE_RADIUS_MUL, 1.0);
        let fade_nee = clamp(
            1.0 - smoothstep(max_r_nee * 0.35, max_r_nee, length(horiz_nee)),
            0.0,
            1.0,
        );
        ground_transmittance = 1.0 - fade_nee;
    }
    if ground_transmittance <= 1.0e-4 {
        return vec3<f32>(0.0);
    }
    let l_soft_raw = studio_softboxes(wi) * ground_transmittance;
    if max(l_soft_raw.x, max(l_soft_raw.y, l_soft_raw.z)) <= 1.0e-4 {
        return vec3<f32>(0.0);
    }

    let ndotv = max(dot(n, wo), 1.0e-4);
    let alpha = roughness * roughness;
    let t_weight = select(
        0.0,
        clamp(mat.transmission * (1.0 - mat.metallic), 0.0, 1.0),
        mat.transmission > 0.01,
    );
    let coat_weight = select(0.0, clamp(mat.coat, 0.0, 1.0), mat.coat > 0.01);
    let coat_r = clamp(mat.coat_roughness, 0.015, 1.0);
    let coat_alpha = coat_r * coat_r;
    let f_coat_v = select(
        0.0,
        fresnel_dielectric(ndotv, 1.0 / 1.5) * coat_weight,
        coat_weight > 0.0,
    );
    let p_dielectric = t_weight;
    let opaque_weight = 1.0 - p_dielectric;

    let f0 = mix(vec3<f32>(0.04), base_color, mat.metallic);
    let fresnel = fresnel_schlick(ndotv, f0);
    let f_max = max(fresnel.x, max(fresnel.y, fresnel.z));
    let p_spec_opaque = clamp(
        f_max * (0.55 + 0.45 * mat.metallic) + 0.20 * mat.metallic,
        0.08,
        0.96,
    );
    let eta_diel = 1.0 / mat.ior;
    let f_diel_v = fresnel_dielectric(ndotv, eta_diel);
    let base_prob = 1.0 - f_coat_v;
    let p_spec_eff = base_prob * (p_dielectric * f_diel_v + opaque_weight * p_spec_opaque);
    let p_diff_eff = base_prob * opaque_weight * (1.0 - p_spec_opaque);

    let h = normalize(wo + wi);
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(wo, h), 1.0e-4);
    let f_h_opaque = fresnel_schlick(vdoth, f0);
    let f_h_diel = vec3<f32>(fresnel_dielectric(vdoth, eta_diel));
    let f_h_mix = opaque_weight * f_h_opaque + p_dielectric * f_h_diel;
    let d_term = ggx_d(ndoth, alpha);
    let g2 = g1_smith_ggx(ndotv, alpha) * g1_smith_ggx(ndotl, alpha);
    let f_spec = (d_term * g2 * f_h_mix) / max(4.0 * ndotv * ndotl, 1.0e-6);
    let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - mat.metallic) * opaque_weight;
    let f_diff = kd * base_color / PI;
    var f_total = f_spec + f_diff;
    var pdf_bsdf = bsdf_mix_pdf(wo, wi, n, alpha, p_spec_eff, p_diff_eff);
    if coat_weight > 0.0 {
        let f_coat_h = fresnel_dielectric(vdoth, 1.0 / 1.5) * coat_weight;
        let d_coat = ggx_d(ndoth, coat_alpha);
        let g2_coat = g1_smith_ggx(ndotv, coat_alpha) * g1_smith_ggx(ndotl, coat_alpha);
        let f_coat_spec = vec3<f32>(
            (d_coat * g2_coat * f_coat_h) / max(4.0 * ndotv * ndotl, 1.0e-6),
        );
        f_total = f_coat_spec + (1.0 - f_coat_v) * f_total;
        let pdf_coat = (g1_smith_ggx(ndotv, coat_alpha) * d_coat) / (4.0 * ndotv);
        pdf_bsdf = pdf_bsdf + f_coat_v * pdf_coat;
    }

    let pdf_nee = softbox_nee_pdf(wi);
    if pdf_nee <= 1.0e-7 {
        return vec3<f32>(0.0);
    }
    let w_nee = (pdf_nee * pdf_nee) / max(pdf_nee * pdf_nee + pdf_bsdf * pdf_bsdf, 1.0e-12);
    return sanitize_rgb(l_soft_raw * (f_total * ndotl) * w_nee);
}

// --- Hardware Ray-Query Instanced Traversal & Shadow Transmittance ---
struct HitInfo {
    hit: bool,
    t: f32,
    normal: vec3<f32>,
    geom_normal: vec3<f32>,
    material_index: u32,
    body_id: u32,
    instance_index: u32,
};

fn oct_decode_normal(packed: u32) -> vec3<f32> {
    let fx = f32(packed & 0xffffu) * (2.0 / 65535.0) - 1.0;
    let fy = f32((packed >> 16u) & 0xffffu) * (2.0 / 65535.0) - 1.0;
    var n = vec3<f32>(fx, fy, 1.0 - abs(fx) - abs(fy));
    let t = max(-n.z, 0.0);
    n.x = n.x + select(t, -t, n.x >= 0.0);
    n.y = n.y + select(t, -t, n.y >= 0.0);
    return normalize(n);
}

fn transform_dir_3x4(r0: vec4<f32>, r1: vec4<f32>, r2: vec4<f32>, d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(r0.xyz, d), dot(r1.xyz, d), dot(r2.xyz, d));
}

fn transform_point_3x4(r0: vec4<f32>, r1: vec4<f32>, r2: vec4<f32>, p: vec3<f32>) -> vec3<f32> {
    let p4 = vec4<f32>(p, 1.0);
    return vec3<f32>(dot(r0, p4), dot(r1, p4), dot(r2, p4));
}

fn intersect_bvh(origin: vec3<f32>, dir: vec3<f32>, max_dist: f32) -> HitInfo {
    var result: HitInfo;
    result.hit = false;
    result.t = max_dist;
    result.normal = vec3<f32>(0.0, 1.0, 0.0);
    result.geom_normal = vec3<f32>(0.0, 1.0, 0.0);
    result.material_index = 0u;
    result.body_id = 0u;
    result.instance_index = 0u;

    if pt.dims.w == 0u {
        return result;
    }
    var rq: ray_query;
    rayQueryInitialize(
        &rq,
        acc_struct,
        RayDesc(RAY_FLAG_FORCE_OPAQUE, 0xffu, T_MIN, max_dist, origin, dir),
    );
    while rayQueryProceed(&rq) {}
    let intersection = rayQueryGetCommittedIntersection(&rq);
    if intersection.kind != RAY_QUERY_INTERSECTION_TRIANGLE {
        return result;
    }
    let inst_idx = intersection.instance_custom_data;
    if inst_idx >= arrayLength(&instances) {
        return result;
    }
    let inst = instances[inst_idx];
    let local_tri = intersection.primitive_index;
    if local_tri >= inst.tri_count {
        return result;
    }
    let tri_index = inst.tri_offset + local_tri;
    if tri_index >= pt.dims.w {
        return result;
    }
    let shade = tri_shade[tri_index];
    let bary = intersection.barycentrics;
    let u = bary.x;
    let v = bary.y;
    let w = 1.0 - u - v;
    let n_local = shade.n0 * w + shade.n1 * u + shade.n2 * v;
    let gn_local = oct_decode_normal(shade.geom_n_oct);
    let n_world = transform_dir_3x4(inst.model_row0, inst.model_row1, inst.model_row2, n_local);
    let gn_world = transform_dir_3x4(inst.model_row0, inst.model_row1, inst.model_row2, gn_local);
    let n_len = length(n_world);
    let gn_len = length(gn_world);
    result.hit = true;
    result.t = intersection.t;
    result.normal = select(vec3<f32>(0.0, 1.0, 0.0), n_world / n_len, n_len > 1.0e-8);
    result.geom_normal = select(result.normal, gn_world / gn_len, gn_len > 1.0e-8);
    result.material_index = inst.material_index;
    result.body_id = inst.body_id;
    result.instance_index = inst_idx;
    return result;
}

fn intersect_bvh_occluded(origin: vec3<f32>, dir: vec3<f32>, max_dist: f32) -> bool {
    if pt.dims.w == 0u {
        return false;
    }
    var rq: ray_query;
    rayQueryInitialize(
        &rq,
        acc_struct,
        RayDesc(
            RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT,
            0xffu,
            T_MIN,
            max_dist,
            origin,
            dir,
        ),
    );
    while rayQueryProceed(&rq) {}
    let intersection = rayQueryGetCommittedIntersection(&rq);
    return intersection.kind == RAY_QUERY_INTERSECTION_TRIANGLE;
}

fn trace_shadow_transmittance(origin: vec3<f32>, dir: vec3<f32>, ray_eps: f32) -> vec3<f32> {
    if pt.dims.w == 0u {
        return vec3<f32>(1.0);
    }
    if pt.batch_info.z == 0u {
        return select(
            vec3<f32>(1.0),
            vec3<f32>(0.0),
            intersect_bvh_occluded(origin, dir, T_MAX),
        );
    }
    var transmittance = vec3<f32>(1.0);
    var cur_origin = origin;
    var remaining = T_MAX;
    var med_stack: array<vec3<f32>, 4>;
    var med_depth: u32 = 0u;

    for (var step: u32 = 0u; step < MAX_SHADOW_TRANSMISSIONS; step = step + 1u) {
        let hit = intersect_bvh(cur_origin, dir, remaining);
        if !hit.hit {
            return transmittance;
        }
        if med_depth > 0u {
            transmittance = transmittance * exp(-med_stack[med_depth - 1u] * hit.t);
        }
        let mat = materials[hit.material_index];
        let t_frac = clamp(mat.transmission * (1.0 - mat.metallic), 0.0, 1.0);
        if t_frac <= 0.01 {
            return vec3<f32>(0.0);
        }
        let front_face = dot(hit.geom_normal, -dir) >= 0.0;
        let n_s = select(-hit.geom_normal, hit.geom_normal, front_face);
        let cos_i = clamp(dot(n_s, -dir), 0.0, 1.0);
        let f_s = fresnel_dielectric(cos_i, 1.0 / mat.ior);
        let boundary_t = select(1.0, t_frac, front_face || mat.thin_walled >= 0.5);
        transmittance = transmittance * ((1.0 - f_s) * boundary_t);
        if mat.thin_walled >= 0.5 {
            transmittance = transmittance
                * clamp(mat.attenuation_color, vec3<f32>(0.05), vec3<f32>(1.0));
        } else if front_face {
            if med_depth < 4u {
                med_stack[med_depth] = medium_absorption_coeff(
                    mat.attenuation_color,
                    mat.attenuation_distance,
                );
                med_depth = med_depth + 1u;
            }
        } else if med_depth > 0u {
            med_depth = med_depth - 1u;
        }
        if max(transmittance.x, max(transmittance.y, transmittance.z)) < 1.0e-3 {
            return vec3<f32>(0.0);
        }
        let advance = hit.t + ray_eps;
        if advance >= remaining {
            return transmittance;
        }
        cur_origin = cur_origin + dir * advance;
        remaining = remaining - advance;
    }
    return vec3<f32>(0.0);
}

fn compute_motion(prev_world_pos: vec3<f32>, sample_uv: vec2<f32>, cur_linear_t: f32) -> vec4<f32> {
    if pt.prev_cam_forward.w < 0.5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    let clip = pt.prev_view_proj * vec4<f32>(prev_world_pos, 1.0);
    let prev_is_ortho = pt.prev_cam_eye.w >= 0.5;
    if !prev_is_ortho && clip.w <= 1.0e-5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    let inv_w = select(1.0 / clip.w, 1.0, prev_is_ortho);
    let ndc = clip.xy * inv_w;
    let prev_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let prev_rel = prev_world_pos - pt.prev_cam_eye.xyz;
    let expected_prev_t = select(
        length(prev_rel),
        dot(prev_rel, pt.prev_cam_forward.xyz),
        prev_is_ortho,
    );
    if expected_prev_t <= 1.0e-5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    return vec4<f32>(prev_uv - sample_uv, expected_prev_t, cur_linear_t);
}

fn view_dir_at(hit_pos: vec3<f32>, cam_eye: vec4<f32>, cam_fwd: vec4<f32>) -> vec3<f32> {
    if cam_eye.w >= 0.5 {
        return normalize(-cam_fwd.xyz);
    }
    return normalize(cam_eye.xyz - hit_pos);
}

// ============================================================================
// Pass 1: Initial M=8 RIS Candidate Sampling + Single Visibility Ray
// ============================================================================
@compute @workgroup_size(8, 8, 1)
fn restir_initial_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= ru.width || gid.y >= ru.height {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let pixel_idx = gid.y * ru.width + gid.x;
    let sample_idx = pt.dims.z;
    let z_up = pt.cam_up.w > 0.5;
    let world_up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), z_up);

    // Exact same primary-ray RNG & jitter as `trace_main` so primary hits align pixel-for-pixel.
    var primary_rng = wang_hash(gid.x + gid.y * ru.width + sample_idx * 1664525u + 1013904223u);
    let jx = rand01(&primary_rng);
    let jy = rand01(&primary_rng);
    let ray_uv = vec2<f32>(
        (f32(gid.x) + jx) / f32(ru.width),
        (f32(gid.y) + jy) / f32(ru.height),
    );
    let ndc_x = ray_uv.x * 2.0 - 1.0;
    let ndc_y = 1.0 - ray_uv.y * 2.0;

    var ray_origin: vec3<f32>;
    var ray_dir: vec3<f32>;
    if pt.cam_eye.w < 0.5 {
        ray_origin = pt.cam_eye.xyz;
        ray_dir = normalize(
            pt.cam_forward.xyz
                + pt.cam_right.xyz * (ndc_x * pt.cam_forward.w * pt.cam_right.w)
                + pt.cam_up.xyz * (ndc_y * pt.cam_forward.w),
        );
    } else {
        ray_origin = pt.cam_eye.xyz
            + pt.cam_right.xyz * (ndc_x * pt.cam_right.w)
            + pt.cam_up.xyz * (ndc_y * pt.cam_forward.w);
        ray_dir = normalize(pt.cam_forward.xyz);
    }

    let hit = intersect_bvh(ray_origin, ray_dir, T_MAX);
    let t_ground = intersect_ground(ray_origin, ray_dir, world_up);
    let hit_ground = t_ground > T_MIN && (!hit.hit || t_ground < hit.t);

    if !hit.hit || hit_ground {
        res_initial_out[pixel_idx] = empty_reservoir();
        textureStore(surf_pos_t_out, coord, vec4<f32>(0.0));
        textureStore(surf_norm_mat_out, coord, vec4<f32>(0.0));
        textureStore(surf_geom_body_out, coord, vec4<f32>(0.0));
        textureStore(motion_out, coord, vec4<f32>(0.0));
        return;
    }

    let hit_pos = ray_origin + ray_dir * hit.t;
    let front_face = dot(hit.geom_normal, -ray_dir) >= 0.0;
    var smooth_n = select(-hit.normal, hit.normal, dot(hit.normal, -ray_dir) >= 0.0);
    let geom_n = select(-hit.geom_normal, hit.geom_normal, front_face);
    if dot(smooth_n, geom_n) < 0.0 {
        smooth_n = geom_n;
    }

    let mat = materials[hit.material_index];
    let t_weight = select(
        0.0,
        clamp(mat.transmission * (1.0 - mat.metallic), 0.0, 1.0),
        mat.transmission > 0.01,
    );
    if !front_face && t_weight > 0.0 {
        res_initial_out[pixel_idx] = empty_reservoir();
        textureStore(surf_pos_t_out, coord, vec4<f32>(0.0));
        textureStore(surf_norm_mat_out, coord, vec4<f32>(0.0));
        textureStore(surf_geom_body_out, coord, vec4<f32>(0.0));
        textureStore(motion_out, coord, vec4<f32>(0.0));
        return;
    }

    var prev_world_pos = hit_pos;
    if hit.instance_index < arrayLength(&instances) {
        let inst = instances[hit.instance_index];
        prev_world_pos = transform_point_3x4(
            inst.cur_to_prev_row0,
            inst.cur_to_prev_row1,
            inst.cur_to_prev_row2,
            hit_pos,
        );
    }
    let center_uv = vec2<f32>(
        (f32(gid.x) + 0.5) / f32(ru.width),
        (f32(gid.y) + 0.5) / f32(ru.height),
    );
    let motion = compute_motion(prev_world_pos, center_uv, hit.t);
    textureStore(surf_pos_t_out, coord, vec4<f32>(hit_pos, hit.t));
    textureStore(surf_norm_mat_out, coord, vec4<f32>(smooth_n, f32(hit.material_index)));
    textureStore(surf_geom_body_out, coord, vec4<f32>(geom_n, f32(hit.body_id)));
    textureStore(motion_out, coord, motion);

    let micro = eval_micro_surface(hit_pos, smooth_n, geom_n, mat, pixel_footprint(hit.t));
    let wo = -ray_dir;

    // Independent RNG stream for initial M=8 RIS candidate sampling.
    var ris_rng = wang_hash(
        (gid.x * 73856093u) ^ (gid.y * 19349663u) ^ ((ru.frame_seed + 1u) * 83492791u) ^ 0x9e3779b9u,
    );

    var w_sum: f32 = 0.0;
    var best_wi = vec3<f32>(0.0, 1.0, 0.0);
    var best_phat: f32 = 0.0;

    for (var c: u32 = 0u; c < INITIAL_RIS_CANDIDATES; c = c + 1u) {
        let wi = sample_softbox_dir(&ris_rng);
        let q_pdf = softbox_nee_pdf(wi);
        if q_pdf <= 1.0e-7 {
            continue;
        }
        let g = eval_direct_nee_integrand(
            hit_pos,
            micro.normal,
            geom_n,
            wo,
            mat,
            micro.base_color,
            micro.roughness,
            wi,
            world_up,
        );
        let p_hat = luminance(g);
        if p_hat <= 1.0e-7 {
            continue;
        }
        let w_i = p_hat / q_pdf;
        w_sum = w_sum + w_i;
        if rand01(&ris_rng) * w_sum < w_i {
            best_wi = wi;
            best_phat = p_hat;
        }
    }

    var big_w: f32 = 0.0;
    if w_sum > 0.0 && best_phat > 1.0e-7 {
        big_w = min((w_sum / f32(INITIAL_RIS_CANDIDATES)) / best_phat, MAX_RESERVOIR_W);
        let ray_eps = max(pt.ground_info.z * 2.0e-4, 2.0e-4);
        let shadow_origin = hit_pos + geom_n * ray_eps;
        let shadow_tr = trace_shadow_transmittance(shadow_origin, best_wi, ray_eps);
        if max(shadow_tr.x, max(shadow_tr.y, shadow_tr.z)) <= 1.0e-4 {
            big_w = 0.0;
        }
    }

    res_initial_out[pixel_idx] = Reservoir(
        vec4<f32>(best_wi, sanitize_f32(big_w)),
        vec4<f32>(
            sanitize_f32(w_sum),
            f32(INITIAL_RIS_CANDIDATES),
            sanitize_f32(best_phat),
            1.0,
        ),
    );
}

// ============================================================================
// Pass 2: Temporal Reservoir Reuse via Exact Per-Instance Motion Vectors
// ============================================================================
@compute @workgroup_size(8, 8, 1)
fn restir_temporal_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= ru.width || gid.y >= ru.height {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let pixel_idx = gid.y * ru.width + gid.x;
    let cur_gb = textureLoad(cur_geom_body, coord, 0);
    let cur_body = cur_gb.w;
    if cur_body < 0.5 {
        res_temp_out[pixel_idx] = empty_reservoir();
        return;
    }

    let r_cur = res_init_in[pixel_idx];
    if ru.history_valid == 0u {
        res_temp_out[pixel_idx] = r_cur;
        return;
    }

    let mv_sample = textureLoad(motion_in, coord, 0);
    let expected_prev_t = mv_sample.z;
    if expected_prev_t <= 0.0 {
        res_temp_out[pixel_idx] = r_cur;
        return;
    }
    let cur_uv = vec2<f32>(
        (f32(gid.x) + 0.5) / f32(ru.width),
        (f32(gid.y) + 0.5) / f32(ru.height),
    );
    let prev_uv = cur_uv + mv_sample.xy;
    if prev_uv.x < 0.0 || prev_uv.x > 1.0 || prev_uv.y < 0.0 || prev_uv.y > 1.0 {
        res_temp_out[pixel_idx] = r_cur;
        return;
    }
    let prev_coord = vec2<i32>(
        clamp(i32(floor(prev_uv.x * f32(ru.width))), 0, i32(ru.width) - 1),
        clamp(i32(floor(prev_uv.y * f32(ru.height))), 0, i32(ru.height) - 1),
    );

    // Disocclusion validation: body ID, material ID, smooth normal alignment, and expected depth.
    let prev_gb = textureLoad(prev_geom_body, prev_coord, 0);
    if abs(prev_gb.w - cur_body) > 0.5 {
        res_temp_out[pixel_idx] = r_cur;
        return;
    }
    let cur_nm = textureLoad(cur_norm_mat, coord, 0);
    let prev_nm = textureLoad(prev_norm_mat, prev_coord, 0);
    if abs(prev_nm.w - cur_nm.w) > 0.5 || dot(cur_nm.xyz, prev_nm.xyz) < 0.90 {
        res_temp_out[pixel_idx] = r_cur;
        return;
    }
    let prev_pt = textureLoad(prev_pos_t, prev_coord, 0);
    let depth_tol = max(0.05 * expected_prev_t, 1.0e-3);
    if prev_pt.w <= 0.0 || abs(prev_pt.w - expected_prev_t) > depth_tol {
        res_temp_out[pixel_idx] = r_cur;
        return;
    }

    let prev_idx = u32(prev_coord.y) * ru.width + u32(prev_coord.x);
    let r_prev = res_prev_in[prev_idx];
    if r_prev.stats.w < 0.5 || r_prev.stats.y <= 0.0 {
        res_temp_out[pixel_idx] = r_cur;
        return;
    }

    let cur_pt = textureLoad(cur_pos_t, coord, 0);
    let mat_idx = u32(round(max(cur_nm.w, 0.0)));
    let mat = materials[mat_idx];
    let z_up = pt.cam_up.w > 0.5;
    let world_up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), z_up);

    let cur_micro = eval_micro_surface(
        cur_pt.xyz,
        cur_nm.xyz,
        cur_gb.xyz,
        mat,
        pixel_footprint(cur_pt.w),
    );
    let cur_wo = view_dir_at(cur_pt.xyz, pt.cam_eye, pt.cam_forward);

    let prev_micro = eval_micro_surface(
        prev_pt.xyz,
        prev_nm.xyz,
        prev_gb.xyz,
        mat,
        pixel_footprint(prev_pt.w),
    );
    let prev_wo = view_dir_at(prev_pt.xyz, pt.prev_cam_eye, pt.prev_cam_forward);

    let m_cur = max(r_cur.stats.y, 1.0);
    let m_prev = min(r_prev.stats.y, ru.max_temporal_m);

    // Generalized Balance Heuristic MIS between current canonical reservoir and temporal reservoir.
    let p_cur_at_cur = r_cur.stats.z;
    var p_prev_at_cur: f32 = 0.0;
    if p_cur_at_cur > 1.0e-7 {
        let g_pc = eval_direct_nee_integrand(
            prev_pt.xyz,
            prev_micro.normal,
            prev_gb.xyz,
            prev_wo,
            mat,
            prev_micro.base_color,
            prev_micro.roughness,
            r_cur.dir_w.xyz,
            world_up,
        );
        p_prev_at_cur = luminance(g_pc);
    }
    let mis_cur = select(
        0.0,
        (m_cur * p_cur_at_cur) / max(m_cur * p_cur_at_cur + m_prev * p_prev_at_cur, 1.0e-12),
        p_cur_at_cur > 1.0e-7,
    );
    let w_cur = mis_cur * p_cur_at_cur * r_cur.dir_w.w;

    let p_prev_at_prev = r_prev.stats.z;
    var p_cur_at_prev: f32 = 0.0;
    if p_prev_at_prev > 1.0e-7 && r_prev.dir_w.w > 0.0 {
        let g_cp = eval_direct_nee_integrand(
            cur_pt.xyz,
            cur_micro.normal,
            cur_gb.xyz,
            cur_wo,
            mat,
            cur_micro.base_color,
            cur_micro.roughness,
            r_prev.dir_w.xyz,
            world_up,
        );
        p_cur_at_prev = luminance(g_cp);
    }
    let mis_prev = select(
        0.0,
        (m_prev * p_prev_at_prev) / max(m_cur * p_cur_at_prev + m_prev * p_prev_at_prev, 1.0e-12),
        p_prev_at_prev > 1.0e-7,
    );
    let w_prev = mis_prev * p_cur_at_prev * r_prev.dir_w.w;

    var rng = wang_hash(
        (gid.x * 2654435761u) ^ (gid.y * 2246822519u) ^ ((ru.frame_seed + 17u) * 3266489917u),
    );
    let w_total = w_cur + w_prev;
    var out_wi = r_cur.dir_w.xyz;
    var out_phat = p_cur_at_cur;
    var out_flag: f32 = 1.0;
    if w_total > 0.0 {
        if rand01(&rng) * w_total < w_prev {
            out_wi = r_prev.dir_w.xyz;
            out_phat = p_cur_at_prev;
            out_flag = 2.0;
        }
    }
    var out_w = select(
        0.0,
        min(w_total / out_phat, MAX_RESERVOIR_W),
        w_total > 0.0 && out_phat > 1.0e-7,
    );
    // Validate visibility when a temporal sample wins on an opaque scene so newly occluded
    // light directions (e.g. kinematic TLAS motion or shadow-edge orbits) never persist as
    // zombie high-M samples in `res_temporal`. Setting `out_flag = 1.0` lets Pass 3 skip the
    // duplicate shadow ray when the canonical reservoir wins (net 0 extra shadow rays).
    if out_flag > 1.5 && out_w > 0.0 && pt.batch_info.z == 0u {
        let ray_eps = max(pt.ground_info.z * 2.0e-4, 2.0e-4);
        if intersect_bvh_occluded(cur_pt.xyz + cur_gb.xyz * ray_eps, out_wi, T_MAX) {
            out_w = 0.0;
        }
        out_flag = 1.0;
    }
    let out_m = min(m_cur + m_prev, ru.max_temporal_m);
    res_temp_out[pixel_idx] = Reservoir(
        vec4<f32>(out_wi, sanitize_f32(out_w)),
        vec4<f32>(sanitize_f32(w_total), out_m, sanitize_f32(out_phat), out_flag),
    );
}

// ============================================================================
// Pass 3: 4-Tap Pairwise MIS Spatial Reuse + Final Visibility & Direct Resolve
// ============================================================================
@compute @workgroup_size(8, 8, 1)
fn restir_spatial_resolve_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= ru.width || gid.y >= ru.height {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let pixel_idx = gid.y * ru.width + gid.x;
    let cur_gb = textureLoad(cur_geom_body, coord, 0);
    let cur_body = cur_gb.w;
    if cur_body < 0.5 {
        textureStore(direct_out, coord, vec4<f32>(0.0, 0.0, 0.0, 0.0));
        return;
    }

    let cur_pt = textureLoad(cur_pos_t, coord, 0);
    let cur_nm = textureLoad(cur_norm_mat, coord, 0);
    let mat_idx = u32(round(max(cur_nm.w, 0.0)));
    let mat = materials[mat_idx];
    let z_up = pt.cam_up.w > 0.5;
    let world_up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), z_up);
    let cur_micro = eval_micro_surface(
        cur_pt.xyz,
        cur_nm.xyz,
        cur_gb.xyz,
        mat,
        pixel_footprint(cur_pt.w),
    );
    let cur_wo = view_dir_at(cur_pt.xyz, pt.cam_eye, pt.cam_forward);

    let r_c = res_temp_in[pixel_idx];
    var best_wi = r_c.dir_w.xyz;
    var best_phat = r_c.stats.z;
    var final_w = r_c.dir_w.w;
    var winner_source: u32 = select(2u, 1u, r_c.stats.w < 1.5);

    if ru.enable_spatial != 0u && ru.spatial_taps > 0u {
        var rng = wang_hash(
            (gid.x * 1597334677u) ^ (gid.y * 3812015801u) ^ ((ru.frame_seed + 41u) * 29791u),
        );
        let tap_count = min(ru.spatial_taps, 4u);
        let depth_tol = max(0.05 * cur_pt.w, 1.0e-3);

        var neighbor_coords: array<vec2<i32>, 4>;
        var valid_k: u32 = 0u;
        for (var t: u32 = 0u; t < tap_count; t = t + 1u) {
            let angle = TWO_PI * (f32(t) + rand01(&rng)) / f32(tap_count);
            let rad = ru.spatial_radius * sqrt(max(rand01(&rng), 0.05));
            let off = vec2<i32>(i32(round(cos(angle) * rad)), i32(round(sin(angle) * rad)));
            let nc = coord + off;
            if nc.x < 0 || nc.y < 0 || nc.x >= i32(ru.width) || nc.y >= i32(ru.height) {
                continue;
            }
            if nc.x == coord.x && nc.y == coord.y {
                continue;
            }
            let n_gb = textureLoad(cur_geom_body, nc, 0);
            if abs(n_gb.w - cur_body) > 0.5 {
                continue;
            }
            let n_nm = textureLoad(cur_norm_mat, nc, 0);
            if abs(n_nm.w - cur_nm.w) > 0.5 || dot(cur_nm.xyz, n_nm.xyz) < 0.90 {
                continue;
            }
            let n_pt = textureLoad(cur_pos_t, nc, 0);
            if n_pt.w <= 0.0 || abs(n_pt.w - cur_pt.w) > depth_tol {
                continue;
            }
            neighbor_coords[valid_k] = nc;
            valid_k = valid_k + 1u;
        }

        if valid_k > 0u {
            let inv_k = 1.0 / f32(valid_k);
            let m_c = max(r_c.stats.y, 1.0);
            let m_c_share = m_c * inv_k;
            let p_c_at_c = r_c.stats.z;

            var w_sum: f32 = 0.0;
            var mis_c_acc: f32 = 0.0;
            var sel_wi = r_c.dir_w.xyz;
            var sel_phat = p_c_at_c;
            var sel_src: u32 = winner_source;

            for (var i: u32 = 0u; i < valid_k; i = i + 1u) {
                let nc = neighbor_coords[i];
                let n_idx = u32(nc.y) * ru.width + u32(nc.x);
                let r_q = res_temp_in[n_idx];
                if r_q.stats.w < 0.5 || r_q.stats.y <= 0.0 {
                    mis_c_acc = mis_c_acc + inv_k;
                    continue;
                }
                let n_pt = textureLoad(cur_pos_t, nc, 0);
                let n_nm = textureLoad(cur_norm_mat, nc, 0);
                let n_gb = textureLoad(cur_geom_body, nc, 0);
                let n_micro = eval_micro_surface(
                    n_pt.xyz,
                    n_nm.xyz,
                    n_gb.xyz,
                    mat,
                    pixel_footprint(n_pt.w),
                );
                let n_wo = view_dir_at(n_pt.xyz, pt.cam_eye, pt.cam_forward);
                let m_q = min(r_q.stats.y, ru.max_temporal_m);

                // Canonical pairwise MIS term for neighbor `i`.
                if p_c_at_c > 1.0e-7 {
                    let g_qc = eval_direct_nee_integrand(
                        n_pt.xyz,
                        n_micro.normal,
                        n_gb.xyz,
                        n_wo,
                        mat,
                        n_micro.base_color,
                        n_micro.roughness,
                        r_c.dir_w.xyz,
                        world_up,
                    );
                    let p_q_at_c = luminance(g_qc);
                    let m_c_pair = (m_c_share * p_c_at_c)
                        / max(m_c_share * p_c_at_c + m_q * p_q_at_c, 1.0e-12);
                    mis_c_acc = mis_c_acc + inv_k * m_c_pair;
                } else {
                    mis_c_acc = mis_c_acc + inv_k;
                }

                // Neighbor `i` pairwise MIS contribution.
                let p_q_at_q = r_q.stats.z;
                if p_q_at_q > 1.0e-7 && r_q.dir_w.w > 0.0 {
                    let g_cq = eval_direct_nee_integrand(
                        cur_pt.xyz,
                        cur_micro.normal,
                        cur_gb.xyz,
                        cur_wo,
                        mat,
                        cur_micro.base_color,
                        cur_micro.roughness,
                        r_q.dir_w.xyz,
                        world_up,
                    );
                    let p_c_at_q = luminance(g_cq);
                    if p_c_at_q > 1.0e-7 {
                        let m_i = (m_q * p_q_at_q)
                            / max(m_c_share * p_c_at_q + m_q * p_q_at_q, 1.0e-12);
                        let w_i = inv_k * m_i * p_c_at_q * r_q.dir_w.w;
                        w_sum = w_sum + w_i;
                        if rand01(&rng) * w_sum < w_i {
                            sel_wi = r_q.dir_w.xyz;
                            sel_phat = p_c_at_q;
                            sel_src = 3u;
                        }
                    }
                }
            }

            // Stream canonical reservoir with accumulated exact pairwise MIS weight.
            let w_c = mis_c_acc * p_c_at_c * r_c.dir_w.w;
            if w_c > 0.0 {
                w_sum = w_sum + w_c;
                if rand01(&rng) * w_sum < w_c {
                    sel_wi = r_c.dir_w.xyz;
                    sel_phat = p_c_at_c;
                    sel_src = winner_source;
                }
            }

            best_wi = sel_wi;
            best_phat = sel_phat;
            winner_source = sel_src;
            final_w = select(
                0.0,
                min(w_sum / sel_phat, MAX_RESERVOIR_W),
                w_sum > 0.0 && sel_phat > 1.0e-7,
            );
        }
    }

    var direct_rgb = vec3<f32>(0.0);
    if final_w > 0.0 && best_phat > 1.0e-7 {
        let g_final = eval_direct_nee_integrand(
            cur_pt.xyz,
            cur_micro.normal,
            cur_gb.xyz,
            cur_wo,
            mat,
            cur_micro.base_color,
            cur_micro.roughness,
            best_wi,
            world_up,
        );
        if max(g_final.x, max(g_final.y, g_final.z)) > 1.0e-6 {
            let ray_eps = max(pt.ground_info.z * 2.0e-4, 2.0e-4);
            let need_shadow = (pt.batch_info.z != 0u) || (winner_source != 1u);
            var shadow_tr = vec3<f32>(1.0);
            if need_shadow {
                shadow_tr = trace_shadow_transmittance(cur_pt.xyz + cur_gb.xyz * ray_eps, best_wi, ray_eps);
            }
            direct_rgb = clamp(
                g_final * shadow_tr * final_w,
                vec3<f32>(0.0),
                vec3<f32>(INDIRECT_CLAMP),
            );
        }
    }

    textureStore(direct_out, coord, vec4<f32>(sanitize_rgb(direct_rgb), 1.0));
}
