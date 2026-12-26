// Studio RT Hardware Ray-Query Path Tracer (trace_main only).
//
// Semantically identical to pathtrace.wgsl except intersect_bvh/intersect_shadow query the
// hardware acceleration structure bound at @group(0) @binding(1) instead of walking the
// software Compute BVH. StudioPathTracer dispatches this shader only on devices with
// Features::EXPERIMENTAL_RAY_QUERY and only for unclipped (section_plane == [0; 4]) scenes;
// section-plane (clipped) renders stay on pathtrace.wgsl.
enable wgpu_ray_query;

const PI: f32 = 3.14159265359;
const TWO_PI: f32 = 6.28318530718;
const INV_PI: f32 = 0.31830988618;
const MAX_DIFFUSE_BOUNCES: u32 = 3u;
const MAX_GLOSSY_BOUNCES: u32 = 4u;
const MAX_TRANSMISSION_BOUNCES: u32 = 12u;
const MAX_TOTAL_BOUNCES: u32 = 12u;
const MAX_SHADOW_TRANSMISSIONS: u32 = 8u;
const GROUND_FADE_RADIUS_MUL: f32 = 2.8;
const T_MIN: f32 = 1.0e-4;
const T_MAX: f32 = 1.0e9;
const INDIRECT_CLAMP: f32 = 12.0;

struct PtUniforms {
    // xyz = camera eye, w = 1.0 if orthographic else 0.0
    cam_eye: vec4<f32>,
    // xyz = camera forward, w = tan(fov_y/2) (persp) or half_h (ortho)
    cam_forward: vec4<f32>,
    // xyz = camera right, w = aspect (persp) or half_w (ortho)
    cam_right: vec4<f32>,
    // xyz = camera up, w = 1.0 if z_up else 0.0
    cam_up: vec4<f32>,
    // rgb = linear background colour, w = 1.0 if dark theme else 0.0
    background: vec4<f32>,
    // x = ground height along world_up, y = ground_shadow_on (1/0), z = scene_radius, w = exposure
    ground_info: vec4<f32>,
    // xyz = scene bounds center, w = 0.0
    scene_center: vec4<f32>,
    // Live section clipping plane [nx, ny, nz, w] ([0; 4] when disabled)
    clip_plane: vec4<f32>,
    // x = width, y = height, z = sample_index, w = tri_count
    dims: vec4<u32>,
    // x = samples_per_dispatch, y = use_gbuffer, z = has_transmissive, w = fresh_frame_flag
    batch_info: vec4<u32>,
    // Column-major previous-frame world-to-clip matrix for screen-space motion vectors.
    prev_view_proj: mat4x4<f32>,
    // xyz = previous camera eye, w = 1.0 if prev was orthographic else 0.0
    prev_cam_eye: vec4<f32>,
    // xyz = previous camera forward, w = 1.0 if temporal history is valid else 0.0
    prev_cam_forward: vec4<f32>,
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

// --- Path trace pass bindings (0..10, 15..19) ---
// Strictly 3 read-only storage buffers (instances, materials, tri_shade) and 4 storage textures.
@group(0) @binding(0) var<uniform> pt: PtUniforms;
@group(0) @binding(1) var acc_struct: acceleration_structure;
@group(0) @binding(2) var<storage, read> instances: array<GpuInstance>;
@group(0) @binding(3) var<storage, read> materials: array<GpuMaterial>;
@group(0) @binding(4) var accum_in: texture_2d<f32>;
@group(0) @binding(5) var accum_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(6) var guide_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(7) var prev_guide_in: texture_2d<f32>;
@group(0) @binding(8) var albedo_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(9) var prev_albedo_in: texture_2d<f32>;
@group(0) @binding(10) var restir_direct_in: texture_2d<f32>;
// Rasterized primary G-buffer (hybrid first-bounce path, bindings 15..17).
@group(0) @binding(15) var gbuf_pos_t: texture_2d<f32>;
@group(0) @binding(16) var gbuf_norm_mat_t: texture_2d<f32>;
@group(0) @binding(17) var gbuf_geom_n_t: texture_2d<f32>;
@group(0) @binding(18) var<storage, read> tri_shade: array<GpuTriShade>;
@group(0) @binding(19) var motion_out: texture_storage_2d<rgba32float, write>;

// --- PCG / Wang hash RNG ---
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

// --- Orthonormal basis (Duff et al. 2017) ---
fn build_onb(n: vec3<f32>) -> mat3x3<f32> {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    let t = vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    let bt = vec3<f32>(b, s + n.y * n.y * a, -n.y);
    return mat3x3<f32>(t, bt, n);
}

fn sample_cosine_hemisphere(n: vec3<f32>, u1: f32, u2: f32) -> vec3<f32> {
    let r = sqrt(max(u1, 0.0));
    let phi = TWO_PI * u2;
    let local_dir = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(1.0 - u1, 0.0)));
    let basis = build_onb(n);
    return normalize(basis * local_dir);
}

// Heitz 2018 GGX visible-normal (VNDF) sampling eliminates grazing-angle weight spikes.
fn sample_ggx_vndf(n: vec3<f32>, v: vec3<f32>, alpha: f32, u1: f32, u2: f32) -> vec3<f32> {
    let basis = build_onb(n);
    let ve = vec3<f32>(dot(basis[0], v), dot(basis[1], v), dot(basis[2], v));
    let vh = normalize(vec3<f32>(alpha * ve.x, alpha * ve.y, max(ve.z, 1.0e-4)));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(
        vec3<f32>(1.0, 0.0, 0.0),
        vec3<f32>(-vh.y, vh.x, 0.0) * inverseSqrt(max(lensq, 1.0e-12)),
        lensq > 1.0e-12,
    );
    let t2 = cross(vh, t1);
    let r = sqrt(clamp(u1, 0.0, 1.0));
    let phi = TWO_PI * u2;
    let p1 = r * cos(phi);
    let p2 = r * sin(phi);
    let s = 0.5 * (1.0 + vh.z);
    let q2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * p2;
    let nh = p1 * t1 + q2 * t2 + sqrt(max(1.0 - p1 * p1 - q2 * q2, 0.0)) * vh;
    let h_local = normalize(vec3<f32>(alpha * nh.x, alpha * nh.y, max(nh.z, 0.0)));
    return normalize(basis * h_local);
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let m = clamp(1.0 - cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (vec3<f32>(1.0) - f0) * (m2 * m2 * m);
}

// Exact unpolarized Snell-Fresnel dielectric reflectance (including total internal reflection).
// `eta` is `eta_i / eta_t` (incident IOR / transmitted IOR).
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

// Beer-Lambert volumetric absorption coefficient `sigma_a = -log(attenuation_color) / distance`.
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

// --- Procedural KeyShot-Style High-Contrast Studio Softbox Rig ---
// Crisp rectangular overhead key softbox + sharp cool rim strip + warm rear accent strip
// separated by dark negative-fill studio void so metallic surfaces show razor-sharp reflections.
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

fn studio_dome(dir: vec3<f32>) -> vec3<f32> {
    let d = world_to_studio_dir(dir);
    let up = clamp(d.y, -1.0, 1.0);

    // Dark negative-fill studio dome between softboxes for crisp dark/bright metallic contrast.
    let is_dark = pt.background.w > 0.5;
    let floor_col = select(vec3<f32>(0.13, 0.14, 0.16), vec3<f32>(0.015, 0.017, 0.022), is_dark);
    let horizon_col = select(vec3<f32>(0.25, 0.27, 0.31), vec3<f32>(0.048, 0.053, 0.066), is_dark);
    let zenith_col = select(vec3<f32>(0.15, 0.17, 0.21), vec3<f32>(0.022, 0.026, 0.036), is_dark);

    return select(
        mix(horizon_col, floor_col, clamp(-up * 1.6, 0.0, 1.0)),
        mix(horizon_col, zenith_col, clamp(up * 1.25, 0.0, 1.0)),
        up >= 0.0,
    );
}

fn studio_softboxes(dir: vec3<f32>) -> vec3<f32> {
    let d = world_to_studio_dir(dir);
    return SB0.radiance * rect_softbox_mask(d, SB0)
        + SB1.radiance * rect_softbox_mask(d, SB1)
        + SB2.radiance * rect_softbox_mask(d, SB2)
        + SB3.radiance * rect_softbox_mask(d, SB3);
}

fn studio_env(dir: vec3<f32>) -> vec3<f32> {
    return studio_dome(dir) + studio_softboxes(dir);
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

// --- Procedural Triplanar Micro-Surface Textures ---
// surface_kind: 0=smooth/anodized, 1=brushed metal, 2=carbon fiber 2x2 twill,
//               3=cast iron micro-grain, 4=machined steel lathe/mill lines.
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

// Band-limit procedural micro detail against the hit pixel footprint: features whose
// cycles-per-pixel exceed ~0.35 fade out before Nyquist so RT never point-samples them.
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
        // Brushed aluminum / metal: fine anisotropic directional streaks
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
        // Carbon fiber 2x2 twill weave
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
        // Cast iron micro-grain: multi-octave isotropic sand-cast pitting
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
        // Machined steel: fine CNC lathe / mill toolpath ridges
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
        // Orthographic: cam_forward.w stores half_h, so pixel size is constant.
        return max(2.0 * pt.cam_forward.w / pixels_y, 1.0e-5);
    }
    // Perspective: angular pixel size times path distance from the camera.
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

    // World-space normal perturbation blended from each triplanar projection axis.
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


// --- Hardware Ray-Query Traversal (Two-Level TLAS/BLAS Instancing) ---
struct HitInfo {
    hit: bool,
    t: f32,
    normal: vec3<f32>,
    geom_normal: vec3<f32>,
    material_index: u32,
    body_id: u32,
    instance_index: u32,
};

fn miss_hit() -> HitInfo {
    return HitInfo(false, T_MAX, vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), 0u, 0u, 0u);
}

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

fn pack_surface_id(body_id: u32, material_index: u32) -> f32 {
    return f32(((body_id & 0xffffu) * 256u) + (material_index & 0xffu) + 1u);
}

fn compute_motion(world_pos: vec3<f32>, sample_uv: vec2<f32>, cur_linear_t: f32) -> vec4<f32> {
    if pt.prev_cam_forward.w < 0.5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    let clip = pt.prev_view_proj * vec4<f32>(world_pos, 1.0);
    let prev_is_ortho = pt.prev_cam_eye.w >= 0.5;
    if !prev_is_ortho && clip.w <= 1.0e-5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    let inv_w = select(1.0 / clip.w, 1.0, prev_is_ortho);
    let ndc = clip.xy * inv_w;
    let prev_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let prev_rel = world_pos - pt.prev_cam_eye.xyz;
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

struct GbufQuery {
    // 0 = fall back to exact jittered primary ray, 1 = all-miss sky/ground, 2 = interior hit.
    kind: u32,
    hit: HitInfo,
    pos: vec3<f32>,
};

fn query_gbuffer(center: vec2<i32>) -> GbufQuery {
    var q: GbufQuery;
    q.kind = 0u;
    q.hit = miss_hit();
    q.pos = vec3<f32>(0.0);
    let min_c = vec2<i32>(0, 0);
    let max_c = vec2<i32>(i32(pt.dims.x) - 1, i32(pt.dims.y) - 1);
    let c = textureLoad(gbuf_pos_t, center, 0);
    let pl_xy = clamp(center + vec2<i32>(-1, 0), min_c, max_c);
    let pr_xy = clamp(center + vec2<i32>(1, 0), min_c, max_c);
    let pu_xy = clamp(center + vec2<i32>(0, -1), min_c, max_c);
    let pd_xy = clamp(center + vec2<i32>(0, 1), min_c, max_c);
    let pl = textureLoad(gbuf_pos_t, pl_xy, 0);
    let pr = textureLoad(gbuf_pos_t, pr_xy, 0);
    let pu = textureLoad(gbuf_pos_t, pu_xy, 0);
    let pd = textureLoad(gbuf_pos_t, pd_xy, 0);
    if c.w <= 0.0 {
        if pl.w <= 0.0 && pr.w <= 0.0 && pu.w <= 0.0 && pd.w <= 0.0 {
            let p_ul = textureLoad(gbuf_pos_t, clamp(center + vec2<i32>(-1, -1), min_c, max_c), 0).w;
            let p_ur = textureLoad(gbuf_pos_t, clamp(center + vec2<i32>(1, -1), min_c, max_c), 0).w;
            let p_dl = textureLoad(gbuf_pos_t, clamp(center + vec2<i32>(-1, 1), min_c, max_c), 0).w;
            let p_dr = textureLoad(gbuf_pos_t, clamp(center + vec2<i32>(1, 1), min_c, max_c), 0).w;
            if p_ul <= 0.0 && p_ur <= 0.0 && p_dl <= 0.0 && p_dr <= 0.0 {
                q.kind = 1u;
            }
        }
        return q;
    }
    let all_hit = pl.w > 0.0 && pr.w > 0.0 && pu.w > 0.0 && pd.w > 0.0;
    if all_hit {
        let cn = textureLoad(gbuf_norm_mat_t, center, 0);
        let nl = textureLoad(gbuf_norm_mat_t, pl_xy, 0);
        let nr = textureLoad(gbuf_norm_mat_t, pr_xy, 0);
        let nu = textureLoad(gbuf_norm_mat_t, pu_xy, 0);
        let nd = textureLoad(gbuf_norm_mat_t, pd_xy, 0);
        let depth_ok = abs(pl.w - c.w) < 0.05 * c.w
            && abs(pr.w - c.w) < 0.05 * c.w
            && abs(pu.w - c.w) < 0.05 * c.w
            && abs(pd.w - c.w) < 0.05 * c.w;
        let normal_ok = dot(nl.xyz, cn.xyz) > 0.92
            && dot(nr.xyz, cn.xyz) > 0.92
            && dot(nu.xyz, cn.xyz) > 0.92
            && dot(nd.xyz, cn.xyz) > 0.92;
        let mat_ok = abs(nl.w - cn.w) < 0.5
            && abs(nr.w - cn.w) < 0.5
            && abs(nu.w - cn.w) < 0.5
            && abs(nd.w - cn.w) < 0.5;
        if depth_ok && normal_ok && mat_ok {
            let cg = textureLoad(gbuf_geom_n_t, center, 0);
            q.kind = 2u;
            q.pos = c.xyz;
            q.hit.hit = true;
            q.hit.t = c.w;
            q.hit.normal = normalize(cn.xyz);
            q.hit.geom_normal = normalize(cg.xyz);
            q.hit.material_index = u32(round(cn.w));
            let body_id = u32(round(max(cg.w, 0.0)));
            q.hit.body_id = body_id;
            q.hit.instance_index = select(0u, body_id - 1u, body_id > 0u);
        }
    }
    return q;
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

// Hardware any-hit early-exit occlusion query for 100%-opaque scenes.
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

// Fresnel- and Beer-Lambert-attenuated transparent shadow transmittance.
// Opaque scenes short-circuit directly to hardware terminate-on-first-hit ray queries.
fn trace_shadow_transmittance(
    origin: vec3<f32>,
    dir: vec3<f32>,
    max_dist: f32,
    ray_eps: f32,
    start_in_med: bool,
    start_sigma_a: vec3<f32>,
) -> vec3<f32> {
    if pt.dims.w == 0u {
        return vec3<f32>(1.0);
    }
    if pt.batch_info.z == 0u {
        return select(
            vec3<f32>(1.0),
            vec3<f32>(0.0),
            intersect_bvh_occluded(origin, dir, max_dist),
        );
    }

    var transmittance = vec3<f32>(1.0);
    var cur_origin = origin;
    var remaining = max_dist;
    var med_stack: array<vec3<f32>, 4>;
    var med_depth: u32 = 0u;
    if start_in_med {
        med_stack[0u] = start_sigma_a;
        med_depth = 1u;
    }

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
        // Straight-through shadow rays keep the external incidence angle; by Snell reciprocity,
        // evaluating with `1.0 / mat.ior` on both faces gives the physical exit Fresnel without
        // spurious TIR above the critical angle.
        let f_s = fresnel_dielectric(cos_i, 1.0 / mat.ior);
        // Match BSDF boundary transport: apply `t_frac` only at entry or thin-walled sheets,
        // not squared on solid internal exit faces where `p_dielectric == 1.0`.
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

    // Budget exhausted without clearing the remaining shadow segment: conservatively occlude
    // so opaque geometry behind >= MAX_SHADOW_TRANSMISSIONS dielectric layers never leaks light.
    return vec3<f32>(0.0);
}

fn studio_backdrop(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let u = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let center_d = length((u - vec2<f32>(0.50, 0.44)) * vec2<f32>(1.25, 1.0));
    let spot = exp(-center_d * center_d * 2.6);
    let vignette = clamp(1.0 - 0.30 * dot(u - vec2<f32>(0.5), u - vec2<f32>(0.5)) * 2.4, 0.68, 1.0);
    if !is_dark {
        let top = vec3<f32>(0.78, 0.81, 0.86);
        let horizon = vec3<f32>(0.90, 0.92, 0.95);
        let floor_col = vec3<f32>(0.74, 0.77, 0.82);
        let vertical = select(
            mix(top, horizon, smoothstep(0.0, 0.62, u.y)),
            mix(horizon, floor_col, smoothstep(0.62, 1.0, u.y)),
            u.y > 0.62,
        );
        return (vertical + vec3<f32>(0.04, 0.04, 0.045) * spot) * mix(0.92, 1.0, vignette);
    }
    let top = vec3<f32>(0.018, 0.022, 0.030);
    let horizon = vec3<f32>(0.052, 0.059, 0.074);
    let floor_col = vec3<f32>(0.020, 0.024, 0.032);
    let vertical = select(
        mix(top, horizon, smoothstep(0.0, 0.64, u.y)),
        mix(horizon, floor_col, smoothstep(0.64, 1.0, u.y)),
        u.y > 0.64,
    );
    return (vertical + vec3<f32>(0.018, 0.020, 0.026) * spot) * vignette;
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

// --- Primary Pass: Progressive Monte Carlo Path Tracer ---
@compute @workgroup_size(8, 8, 1)
fn trace_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let width = pt.dims.x;
    let height = pt.dims.y;
    if gid.x >= width || gid.y >= height {
        return;
    }

    let sample_idx = pt.dims.z;
    let batch_spp = max(pt.batch_info.x, 1u);
    let z_up = pt.cam_up.w > 0.5;
    let world_up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), z_up);
    let screen_uv = vec2<f32>(
        (f32(gid.x) + 0.5) / f32(pt.dims.x),
        (f32(gid.y) + 0.5) / f32(pt.dims.y),
    );
    let backdrop_col = studio_backdrop(screen_uv, pt.background.w > 0.5);
    let ray_eps = max(pt.ground_info.z * 2.0e-4, 2.0e-4);

    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let use_gbuf = pt.batch_info.y != 0u;
    var primary_q: GbufQuery;
    primary_q.kind = 0u;
    primary_q.hit = miss_hit();
    primary_q.pos = vec3<f32>(0.0);
    if use_gbuf {
        primary_q = query_gbuffer(coord);
        if primary_q.kind == 1u {
            let c_ndc_x = screen_uv.x * 2.0 - 1.0;
            let c_ndc_y = 1.0 - screen_uv.y * 2.0;
            var c_origin: vec3<f32>;
            var c_dir: vec3<f32>;
            if pt.cam_eye.w < 0.5 {
                c_origin = pt.cam_eye.xyz;
                c_dir = normalize(
                    pt.cam_forward.xyz
                        + pt.cam_right.xyz * (c_ndc_x * pt.cam_forward.w * pt.cam_right.w)
                        + pt.cam_up.xyz * (c_ndc_y * pt.cam_forward.w),
                );
            } else {
                c_origin = pt.cam_eye.xyz
                    + pt.cam_right.xyz * (c_ndc_x * pt.cam_right.w)
                    + pt.cam_up.xyz * (c_ndc_y * pt.cam_forward.w);
                c_dir = normalize(pt.cam_forward.xyz);
            }
            let t_g = intersect_ground(c_origin, c_dir, world_up);
            var pure_backdrop = t_g <= T_MIN;
            if !pure_backdrop {
                let gp = c_origin + c_dir * t_g;
                let delta = gp - pt.scene_center.xyz;
                let horiz = delta - world_up * dot(delta, world_up);
                let max_r = max(pt.ground_info.z * GROUND_FADE_RADIUS_MUL, 1.0);
                pure_backdrop = length(horiz) > max_r * 1.05;
            }
            if pure_backdrop {
                let bg = clamp(backdrop_col, vec3<f32>(0.0), vec3<f32>(20.0));
                let bg_lum = dot(bg, vec3<f32>(0.2126, 0.7152, 0.0722));
                textureStore(accum_out, coord, vec4<f32>(bg, bg_lum * bg_lum));
                textureStore(guide_out, coord, vec4<f32>(0.0, 0.0, 0.0, 0.0));
                textureStore(albedo_out, coord, vec4<f32>(1.0, 1.0, 1.0, 0.0));
                textureStore(motion_out, coord, vec4<f32>(0.0, 0.0, 0.0, 0.0));
                return;
            }
        }
    }

    var radiance_sum = vec3<f32>(0.0);
    var lum_sq_sum: f32 = 0.0;
    var batch_guide = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    var batch_albedo = vec3<f32>(1.0);
    var batch_surface_id: f32 = 0.0;
    var batch_motion = vec4<f32>(0.0, 0.0, 0.0, 0.0);

    for (var s: u32 = 0u; s < batch_spp; s = s + 1u) {
        let cur_sample = sample_idx + s;
        var rng = wang_hash(gid.x + gid.y * width + cur_sample * 1664525u + 1013904223u);

        // Subpixel jitter for anti-aliasing
        let jx = rand01(&rng);
        let jy = rand01(&rng);
        let ray_uv = vec2<f32>(
            (f32(gid.x) + jx) / f32(width),
            (f32(gid.y) + jy) / f32(height),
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

        var radiance = vec3<f32>(0.0);
        var throughput = vec3<f32>(1.0);
        var guide = vec4<f32>(0.0, 0.0, 0.0, 0.0);
        var primary_albedo = vec3<f32>(1.0);
        var surface_id: f32 = 0.0;
        var motion = vec4<f32>(0.0, 0.0, 0.0, 0.0);
        var path_len: f32 = 0.0;
        var prev_bsdf_pdf: f32 = 0.0;
        var prev_is_delta: bool = false;
        var med_stack: array<vec3<f32>, 4>;
        var med_depth: u32 = 0u;
        var diffuse_bounces: u32 = 0u;
        var glossy_bounces: u32 = 0u;
        var transmission_bounces: u32 = 0u;

        for (var bounce: u32 = 0u; bounce < MAX_TOTAL_BOUNCES; bounce = bounce + 1u) {
            var hit = miss_hit();
            var gbuf_hit_pos = vec3<f32>(0.0);
            var use_gbuf_hit_pos = false;
            if bounce == 0u && use_gbuf {
                if primary_q.kind == 2u {
                    hit = primary_q.hit;
                    gbuf_hit_pos = primary_q.pos;
                    use_gbuf_hit_pos = true;
                } else if primary_q.kind == 0u {
                    hit = intersect_bvh(ray_origin, ray_dir, T_MAX);
                }
            } else {
                hit = intersect_bvh(ray_origin, ray_dir, T_MAX);
            }
            let t_ground = intersect_ground(ray_origin, ray_dir, world_up);
            let hit_ground = t_ground > T_MIN && (!hit.hit || t_ground < hit.t);

            if hit_ground {
                if med_depth > 0u {
                    throughput = throughput * exp(-med_stack[med_depth - 1u] * t_ground);
                }
                let gp = ray_origin + ray_dir * t_ground;
                let delta = gp - pt.scene_center.xyz;
                let horiz = delta - world_up * dot(delta, world_up);
                let dist = length(horiz);
                let max_r = max(pt.ground_info.z * GROUND_FADE_RADIUS_MUL, 1.0);
                let fade = clamp(1.0 - smoothstep(max_r * 0.35, max_r, dist), 0.0, 1.0);

                if bounce == 0u {
                    if fade <= 1.0e-4 {
                        guide = vec4<f32>(0.0, 0.0, 0.0, 0.0);
                        surface_id = 0.0;
                        motion = vec4<f32>(0.0, 0.0, 0.0, 0.0);
                        radiance = radiance + throughput * backdrop_col;
                        break;
                    }
                    guide = vec4<f32>(world_up, -1.0);
                    surface_id = -1.0;
                    motion = compute_motion(gp, ray_uv, t_ground);
                    // Soft shadow-catcher: cast an area-light-biased transparent shadow ray.
                    let shadow_origin = gp + world_up * max(pt.ground_info.z * 1.0e-4, 1.0e-4);
                    let key_world = select(
                        normalize(vec3<f32>(0.34, 0.86, 0.38)),
                        normalize(vec3<f32>(0.34, -0.38, 0.86)),
                        z_up,
                    );
                    let jitter_dir = sample_cosine_hemisphere(world_up, rand01(&rng), rand01(&rng));
                    let shadow_dir = select(
                        jitter_dir,
                        normalize(mix(key_world, jitter_dir, 0.42)),
                        rand01(&rng) < 0.65,
                    );
                    let shadow_tr = trace_shadow_transmittance(
                        shadow_origin,
                        shadow_dir,
                        T_MAX,
                        ray_eps,
                        false,
                        vec3<f32>(0.0),
                    );
                    let shadow_tint = backdrop_col
                        * (vec3<f32>(1.0) - (vec3<f32>(1.0) - shadow_tr) * (0.62 * fade));
                    radiance = radiance + throughput * shadow_tint;
                    break;
                } else {
                    // Secondary bounce hitting studio floor: soft neutral bounce plus MIS-weighted
                    // far-horizon environment where the floor fades out (matching NEE visibility).
                    let pdf_nee = softbox_nee_pdf(ray_dir);
                    let p2 = prev_bsdf_pdf * prev_bsdf_pdf;
                    let q2 = pdf_nee * pdf_nee;
                    let w_bsdf = select(
                        p2 / max(p2 + q2, 1.0e-12),
                        1.0,
                        prev_is_delta || prev_bsdf_pdf <= 0.0,
                    );
                    let env_col = studio_dome(ray_dir) + studio_softboxes(ray_dir) * w_bsdf;
                    let floor_bounce = mix(backdrop_col, vec3<f32>(0.24, 0.25, 0.27), 0.35) * fade
                        + env_col * (1.0 - fade);
                    let contribution = throughput * floor_bounce;
                    radiance = radiance + clamp(contribution, vec3<f32>(0.0), vec3<f32>(INDIRECT_CLAMP));
                    break;
                }
            }

            if !hit.hit {
                if bounce == 0u {
                    // Studio cyclorama gradient matching the 120fps Interactive Studio backdrop.
                    radiance = backdrop_col;
                    guide = vec4<f32>(0.0, 0.0, 0.0, 0.0);
                    surface_id = 0.0;
                    motion = vec4<f32>(0.0, 0.0, 0.0, 0.0);
                } else {
                    let pdf_nee = softbox_nee_pdf(ray_dir);
                    let p2 = prev_bsdf_pdf * prev_bsdf_pdf;
                    let q2 = pdf_nee * pdf_nee;
                    let w_bsdf = select(
                        p2 / max(p2 + q2, 1.0e-12),
                        1.0,
                        prev_is_delta || prev_bsdf_pdf <= 0.0,
                    );
                    let env_col = clamp(
                        studio_dome(ray_dir) + studio_softboxes(ray_dir) * w_bsdf,
                        vec3<f32>(0.0),
                        vec3<f32>(INDIRECT_CLAMP),
                    );
                    let contribution = throughput * env_col;
                    radiance = radiance + clamp(contribution, vec3<f32>(0.0), vec3<f32>(INDIRECT_CLAMP));
                }
                break;
            }

            // Apply Beer-Lambert volumetric absorption while traveling inside a dielectric solid.
            if med_depth > 0u {
                throughput = throughput * exp(-med_stack[med_depth - 1u] * hit.t);
            }

            let hit_pos = select(ray_origin + ray_dir * hit.t, gbuf_hit_pos, use_gbuf_hit_pos);
            let front_face = dot(hit.geom_normal, -ray_dir) >= 0.0;
            var n = select(-hit.normal, hit.normal, dot(hit.normal, -ray_dir) >= 0.0);
            let geom_n = select(-hit.geom_normal, hit.geom_normal, front_face);
            if dot(n, geom_n) < 0.0 {
                n = geom_n;
            }

            // Denoiser guide uses the smooth unperturbed (pre-micro) shading normal and primary
            // depth; high-frequency micro-normal detail stays shading-only so brushed faces denoise.
            // Reproject primary hits through `cur_to_prev` for exact per-instance kinematic motion.
            if bounce == 0u {
                guide = vec4<f32>(n, hit.t);
                surface_id = pack_surface_id(hit.body_id, hit.material_index);
                let motion_uv = select(ray_uv, screen_uv, use_gbuf_hit_pos);
                var prev_world_pos = hit_pos;
                if hit.instance_index < arrayLength(&instances) {
                    let inst = instances[hit.instance_index];
                    if inst.body_id == hit.body_id {
                        prev_world_pos = transform_point_3x4(
                            inst.cur_to_prev_row0,
                            inst.cur_to_prev_row1,
                            inst.cur_to_prev_row2,
                            hit_pos,
                        );
                    }
                }
                motion = compute_motion(prev_world_pos, motion_uv, hit.t);
            }

            path_len = path_len + hit.t;
            let mat = materials[hit.material_index];
            var micro = MicroSurface(mat.base_color, clamp(mat.roughness, 0.015, 1.0), n);
            if bounce <= 1u {
                let footprint = pixel_footprint(path_len);
                micro = eval_micro_surface(hit_pos, n, geom_n, mat, footprint);
            }
            n = micro.normal;
            let base_color = micro.base_color;
            if bounce == 0u {
                primary_albedo = select(
                    base_color,
                    vec3<f32>(1.0),
                    mat.transmission > 0.5 && mat.metallic < 0.5,
                );
            }
            let wo = -ray_dir;
            let ndotv = max(dot(n, wo), 1.0e-4);
            let roughness = micro.roughness;
            let alpha = roughness * roughness;

            let t_weight = select(
                0.0,
                clamp(mat.transmission * (1.0 - mat.metallic), 0.0, 1.0),
                mat.transmission > 0.01,
            );
            let coat_weight = select(0.0, clamp(mat.coat, 0.0, 1.0), front_face && mat.coat > 0.01);
            let coat_r = clamp(mat.coat_roughness, 0.015, 1.0);
            let coat_alpha = coat_r * coat_r;
            let f_coat_v = select(
                0.0,
                fresnel_dielectric(ndotv, 1.0 / 1.5) * coat_weight,
                coat_weight > 0.0,
            );

            // Internal back-face hits on transmissive solids interact exclusively with the
            // dielectric boundary (Snell refraction exit or total internal reflection).
            let p_dielectric = select(t_weight, 1.0, !front_face && t_weight > 0.0);
            let opaque_weight = 1.0 - p_dielectric;

            let f0 = mix(vec3<f32>(0.04), base_color, mat.metallic);
            let fresnel = fresnel_schlick(ndotv, f0);
            let f_max = max(fresnel.x, max(fresnel.y, fresnel.z));
            let p_spec_opaque = clamp(
                f_max * (0.55 + 0.45 * mat.metallic) + 0.20 * mat.metallic,
                0.08,
                0.96,
            );
            let eta_diel = select(mat.ior, 1.0 / mat.ior, front_face || mat.thin_walled >= 0.5);
            let f_diel_v = fresnel_dielectric(ndotv, eta_diel);

            let base_prob = 1.0 - f_coat_v;
            let p_spec_eff = base_prob * (p_dielectric * f_diel_v + opaque_weight * p_spec_opaque);
            let p_diff_eff = base_prob * opaque_weight * (1.0 - p_spec_opaque);

            // Next Event Estimation: on bounce 0 when ReSTIR DI ran for this dispatch, consume
            // its spatiotemporal reservoir direct lighting directly (preserving exact MIS energy
            // conservation with bounce-1+ BSDF continuation). Otherwise run single-sample NEE.
            let use_restir_di = bounce == 0u && ((pt.batch_info.w & 2u) != 0u);
            var restir_consumed = false;
            if use_restir_di && (front_face || t_weight <= 0.0) {
                let rd = textureLoad(restir_direct_in, coord, 0);
                if rd.a > 0.5 {
                    radiance = radiance + clamp(
                        throughput * rd.rgb,
                        vec3<f32>(0.0),
                        vec3<f32>(INDIRECT_CLAMP),
                    );
                    restir_consumed = true;
                }
            }
            if !restir_consumed && (front_face || t_weight <= 0.0) {
                let wi_nee = sample_softbox_dir(&rng);
                let ndotl_nee = dot(n, wi_nee);
                if ndotl_nee > 1.0e-4 && dot(geom_n, wi_nee) > 0.0 {
                    let shadow_origin = hit_pos + geom_n * ray_eps;
                    var ground_transmittance = 1.0;
                    let t_ground_nee = intersect_ground(shadow_origin, wi_nee, world_up);
                    if t_ground_nee > T_MIN {
                        let gp_nee = shadow_origin + wi_nee * t_ground_nee;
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
                    if ground_transmittance > 1.0e-4 {
                        let l_soft_raw = studio_softboxes(wi_nee) * ground_transmittance;
                        if max(l_soft_raw.x, max(l_soft_raw.y, l_soft_raw.z)) > 1.0e-4 {
                            let h = normalize(wo + wi_nee);
                            let ndoth = max(dot(n, h), 0.0);
                            let vdoth = max(dot(wo, h), 1.0e-4);
                            let f_h_opaque = fresnel_schlick(vdoth, f0);
                            let f_h_diel = vec3<f32>(fresnel_dielectric(vdoth, eta_diel));
                            let f_h_mix = opaque_weight * f_h_opaque + p_dielectric * f_h_diel;
                            let d_term = ggx_d(ndoth, alpha);
                            let g2 = g1_smith_ggx(ndotv, alpha) * g1_smith_ggx(ndotl_nee, alpha);
                            let f_spec = (d_term * g2 * f_h_mix) / max(4.0 * ndotv * ndotl_nee, 1.0e-6);
                            let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - mat.metallic) * opaque_weight;
                            let f_diff = kd * base_color / PI;
                            var f_total = f_spec + f_diff;
                            let can_glossy = bounce + 1u < MAX_TOTAL_BOUNCES
                                && glossy_bounces < MAX_GLOSSY_BOUNCES;
                            let can_diffuse = bounce + 1u < MAX_TOTAL_BOUNCES
                                && diffuse_bounces < MAX_DIFFUSE_BOUNCES;
                            var pdf_bsdf = bsdf_mix_pdf(
                                wo,
                                wi_nee,
                                n,
                                alpha,
                                select(0.0, p_spec_eff, can_glossy),
                                select(0.0, p_diff_eff, can_diffuse),
                            );
                            if coat_weight > 0.0 {
                                let f_coat_h = fresnel_dielectric(vdoth, 1.0 / 1.5) * coat_weight;
                                let d_coat = ggx_d(ndoth, coat_alpha);
                                let g2_coat = g1_smith_ggx(ndotv, coat_alpha)
                                    * g1_smith_ggx(ndotl_nee, coat_alpha);
                                let f_coat_spec = vec3<f32>(
                                    (d_coat * g2_coat * f_coat_h) / max(4.0 * ndotv * ndotl_nee, 1.0e-6),
                                );
                                f_total = f_coat_spec + (1.0 - f_coat_v) * f_total;
                                if can_glossy {
                                    let pdf_coat = (g1_smith_ggx(ndotv, coat_alpha) * d_coat)
                                        / (4.0 * ndotv);
                                    pdf_bsdf = pdf_bsdf + f_coat_v * pdf_coat;
                                }
                            }
                            let f_cos = f_total * ndotl_nee;
                            let pdf_nee = softbox_nee_pdf(wi_nee);
                            let w_nee = (pdf_nee * pdf_nee)
                                / max(pdf_nee * pdf_nee + pdf_bsdf * pdf_bsdf, 1.0e-12);
                            let unoccluded = throughput * l_soft_raw * f_cos * w_nee / max(pdf_nee, 1.0e-6);
                            if max(unoccluded.x, max(unoccluded.y, unoccluded.z)) > 1.0e-3 {
                                let cur_in_med = med_depth > 0u;
                                let cur_med_idx = select(0u, min(med_depth, 4u) - 1u, cur_in_med);
                                let cur_sigma_a = select(
                                    vec3<f32>(0.0),
                                    med_stack[cur_med_idx],
                                    cur_in_med,
                                );
                                let shadow_tr = trace_shadow_transmittance(
                                    shadow_origin,
                                    wi_nee,
                                    T_MAX,
                                    ray_eps,
                                    cur_in_med,
                                    cur_sigma_a,
                                );
                                if max(shadow_tr.x, max(shadow_tr.y, shadow_tr.z)) > 1.0e-4 {
                                    let contribution = unoccluded * shadow_tr;
                                    radiance = radiance + clamp(
                                        contribution,
                                        vec3<f32>(0.0),
                                        vec3<f32>(INDIRECT_CLAMP),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // BSDF continuation sampling: Clearcoat -> Unified Walter 2007 Dielectric -> Opaque.
            if coat_weight > 0.0 && rand01(&rng) < f_coat_v {
                if glossy_bounces >= MAX_GLOSSY_BOUNCES {
                    break;
                }
                glossy_bounces = glossy_bounces + 1u;
                let h = sample_ggx_vndf(n, wo, coat_alpha, rand01(&rng), rand01(&rng));
                let wi = reflect(-wo, h);
                let ndotl = dot(n, wi);
                if ndotl <= 1.0e-4 {
                    break;
                }
                let vdoth = max(dot(wo, h), 1.0e-4);
                let f_coat_h = fresnel_dielectric(vdoth, 1.0 / 1.5) * coat_weight;
                let weight = (f_coat_h * g1_smith_ggx(ndotl, coat_alpha)) / max(f_coat_v, 1.0e-4);
                throughput = throughput * clamp(weight, 0.0, 8.0);
                ray_origin = hit_pos + geom_n * ray_eps;
                let wi_dir = normalize(wi);
                ray_dir = wi_dir;
                prev_is_delta = false;
                let h_c = normalize(wo + wi_dir);
                let pdf_coat = (g1_smith_ggx(ndotv, coat_alpha) * ggx_d(max(dot(n, h_c), 0.0), coat_alpha))
                    / (4.0 * ndotv);
                prev_bsdf_pdf = bsdf_mix_pdf(wo, wi_dir, n, alpha, p_spec_eff, p_diff_eff)
                    + f_coat_v * pdf_coat;
            } else if p_dielectric > 0.0 && (p_dielectric >= 0.9999 || rand01(&rng) < p_dielectric) {
                // Unified Walter 2007 GGX Microfacet Reflection + Transmission (BTDF).
                let h = sample_ggx_vndf(n, wo, alpha, rand01(&rng), rand01(&rng));
                let h_oriented = select(-h, h, dot(wo, h) >= 0.0);
                let cos_oh = clamp(dot(wo, h_oriented), 0.0, 1.0);
                let f_diel = fresnel_dielectric(cos_oh, eta_diel);

                if rand01(&rng) < f_diel {
                    if !front_face {
                        if transmission_bounces >= MAX_TRANSMISSION_BOUNCES {
                            break;
                        }
                        transmission_bounces = transmission_bounces + 1u;
                    } else {
                        if glossy_bounces >= MAX_GLOSSY_BOUNCES {
                            break;
                        }
                        glossy_bounces = glossy_bounces + 1u;
                    }
                    let wi = reflect(-wo, h_oriented);
                    let ndotl = dot(n, wi);
                    if ndotl <= 1.0e-4 {
                        break;
                    }
                    let weight = g1_smith_ggx(ndotl, alpha);
                    throughput = throughput * clamp(weight, 0.0, 1.0);
                    ray_origin = hit_pos + geom_n * ray_eps;
                    let wi_dir = normalize(wi);
                    ray_dir = wi_dir;
                    if !front_face {
                        prev_is_delta = true;
                        prev_bsdf_pdf = 0.0;
                    } else {
                        prev_is_delta = false;
                        var pdf_r = bsdf_mix_pdf(wo, wi_dir, n, alpha, p_spec_eff, p_diff_eff);
                        if coat_weight > 0.0 {
                            let h_c = normalize(wo + wi_dir);
                            let pdf_coat = (g1_smith_ggx(ndotv, coat_alpha)
                                * ggx_d(max(dot(n, h_c), 0.0), coat_alpha))
                                / (4.0 * ndotv);
                            pdf_r = pdf_r + f_coat_v * pdf_coat;
                        }
                        prev_bsdf_pdf = pdf_r;
                    }
                } else {
                    if transmission_bounces >= MAX_TRANSMISSION_BOUNCES {
                        break;
                    }
                    transmission_bounces = transmission_bounces + 1u;
                    // Preserve non-delta BSDF PDF across transparent interfaces so continuation
                    // paths through glass onto softboxes receive complementary MIS weight (1 - w_nee)
                    // rather than double-counting transparent-shadow NEE.
                    if bounce == 0u || prev_is_delta || prev_bsdf_pdf <= 0.0 {
                        prev_is_delta = true;
                        prev_bsdf_pdf = 0.0;
                    }

                    if mat.thin_walled >= 0.5 {
                        let wi = select(
                            ray_dir,
                            normalize(ray_dir + (h_oriented - n) * roughness),
                            roughness >= 0.05,
                        );
                        throughput = throughput
                            * clamp(mat.attenuation_color, vec3<f32>(0.05), vec3<f32>(1.0));
                        ray_origin = hit_pos - geom_n * ray_eps;
                        ray_dir = wi;
                    } else {
                        let sin2_t = eta_diel * eta_diel * max(1.0 - cos_oh * cos_oh, 0.0);
                        if sin2_t >= 1.0 {
                            let wi = reflect(-wo, h_oriented);
                            ray_origin = hit_pos + geom_n * ray_eps;
                            ray_dir = normalize(wi);
                        } else {
                            let cos_t = sqrt(max(1.0 - sin2_t, 0.0));
                            let wi = normalize(
                                -eta_diel * wo + (eta_diel * cos_oh - cos_t) * h_oriented,
                            );
                            let ndotl_t = -dot(n, wi);
                            if ndotl_t <= 1.0e-4 {
                                break;
                            }
                            let weight = g1_smith_ggx(ndotl_t, alpha);
                            throughput = throughput * clamp(weight, 0.0, 1.0);
                            if front_face {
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
                            ray_origin = hit_pos - geom_n * ray_eps;
                            ray_dir = wi;
                        }
                    }
                }
            } else {
                let xi = rand01(&rng);
                if xi < p_spec_opaque {
                    if glossy_bounces >= MAX_GLOSSY_BOUNCES {
                        break;
                    }
                    glossy_bounces = glossy_bounces + 1u;
                    // GGX VNDF specular reflection (supports metal-on-metal & glossy CAD reflections)
                    let h = sample_ggx_vndf(n, wo, alpha, rand01(&rng), rand01(&rng));
                    let wi = reflect(-wo, h);
                    let ndotl = dot(n, wi);
                    if ndotl <= 1.0e-4 {
                        break;
                    }
                    let vdoth = max(dot(wo, h), 1.0e-4);
                    let f_h = fresnel_schlick(vdoth, f0);
                    // VNDF pdf cancels D and G1(view); only Fresnel and Smith G1(light) remain.
                    let weight = (f_h * g1_smith_ggx(ndotl, alpha)) / max(p_spec_opaque, 1.0e-4);
                    throughput = throughput * clamp(weight, vec3<f32>(0.0), vec3<f32>(8.0));
                    ray_origin = hit_pos + geom_n * ray_eps;
                    let wi_dir = normalize(wi);
                    ray_dir = wi_dir;
                    prev_is_delta = false;
                    var pdf_r = bsdf_mix_pdf(wo, wi_dir, n, alpha, p_spec_eff, p_diff_eff);
                    if coat_weight > 0.0 {
                        let h_c = normalize(wo + wi_dir);
                        let pdf_coat = (g1_smith_ggx(ndotv, coat_alpha)
                            * ggx_d(max(dot(n, h_c), 0.0), coat_alpha))
                            / (4.0 * ndotv);
                        pdf_r = pdf_r + f_coat_v * pdf_coat;
                    }
                    prev_bsdf_pdf = pdf_r;
                } else {
                    if diffuse_bounces >= MAX_DIFFUSE_BOUNCES {
                        break;
                    }
                    diffuse_bounces = diffuse_bounces + 1u;
                    // Lambertian diffuse GI bounce
                    let wi = sample_cosine_hemisphere(n, rand01(&rng), rand01(&rng));
                    let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - mat.metallic);
                    throughput = throughput * (base_color * kd / max(1.0 - p_spec_opaque, 0.05));
                    ray_origin = hit_pos + geom_n * ray_eps;
                    ray_dir = wi;
                    prev_is_delta = false;
                    var pdf_d = bsdf_mix_pdf(wo, wi, n, alpha, p_spec_eff, p_diff_eff);
                    if coat_weight > 0.0 {
                        let h_c = normalize(wo + wi);
                        let pdf_coat = (g1_smith_ggx(ndotv, coat_alpha)
                            * ggx_d(max(dot(n, h_c), 0.0), coat_alpha))
                            / (4.0 * ndotv);
                        pdf_d = pdf_d + f_coat_v * pdf_coat;
                    }
                    prev_bsdf_pdf = pdf_d;
                }
            }

            // Unbiased Russian roulette termination once past the first opaque scatter.
            if bounce >= 3u || (diffuse_bounces + glossy_bounces) >= 1u {
                let survive = clamp(max(throughput.x, max(throughput.y, throughput.z)), 0.08, 0.90);
                if rand01(&rng) > survive {
                    break;
                }
                throughput = throughput / survive;
            }
        }

        // Clamp extreme fireflies on primary radiance
        radiance = clamp(radiance, vec3<f32>(0.0), vec3<f32>(20.0));
        let sample_lum = dot(radiance, vec3<f32>(0.2126, 0.7152, 0.0722));
        lum_sq_sum = lum_sq_sum + sample_lum * sample_lum;
        radiance_sum = radiance_sum + radiance;

        if s == 0u {
            batch_guide = guide;
            batch_albedo = primary_albedo;
            batch_surface_id = surface_id;
            batch_motion = motion;
        }
        if guide.w > 0.0 && batch_guide.w <= 0.0 {
            batch_guide = guide;
            batch_albedo = primary_albedo;
            batch_surface_id = surface_id;
            batch_motion = motion;
        }
    }

    let fresh_frame = ((pt.batch_info.w & 1u) != 0u) || sample_idx == 0u;
    var accumulated: vec4<f32>;
    if fresh_frame {
        accumulated = vec4<f32>(
            radiance_sum / f32(batch_spp),
            lum_sq_sum / f32(batch_spp),
        );
    } else {
        let prev = textureLoad(accum_in, coord, 0);
        let total = f32(sample_idx + batch_spp);
        let prev_n = f32(sample_idx);
        accumulated = vec4<f32>(
            (prev.rgb * prev_n + radiance_sum) / total,
            (prev.a * prev_n + lum_sq_sum) / total,
        );
    }

    var out_guide = batch_guide;
    var out_albedo = batch_albedo;
    var out_surface_id = batch_surface_id;
    if !fresh_frame {
        // Keep valid geometry guides stable across jittered silhouette subpixels so sky misses
        // never erase geometry boundaries in the denoiser guide buffer.
        let prev_guide = textureLoad(prev_guide_in, coord, 0);
        let prev_albedo = textureLoad(prev_albedo_in, coord, 0);
        if prev_guide.w > 0.0 {
            out_guide = prev_guide;
            out_albedo = prev_albedo.rgb;
            out_surface_id = prev_albedo.a;
        } else if prev_guide.w < 0.0 && batch_guide.w == 0.0 {
            out_guide = prev_guide;
            out_albedo = prev_albedo.rgb;
            out_surface_id = prev_albedo.a;
        }
    }

    textureStore(accum_out, coord, accumulated);
    textureStore(guide_out, coord, out_guide);
    textureStore(albedo_out, coord, vec4<f32>(out_albedo, out_surface_id));
    textureStore(motion_out, coord, batch_motion);
}
