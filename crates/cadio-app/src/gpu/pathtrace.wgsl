// Studio RT Progressive Monte Carlo Path Tracer + Edge-Preserving A-Trous Denoiser + ACES Tonemap.
//
// All three compute entry points use `@workgroup_size(8, 8, 1)` and stay strictly within
// `wgpu::Limits::downlevel_defaults()` (<= 4 storage buffers and <= 4 storage textures per stage).

const PI: f32 = 3.14159265359;
const TWO_PI: f32 = 6.28318530718;
const INV_PI: f32 = 0.31830988618;
const MAX_BOUNCES: u32 = 4u;
const T_MIN: f32 = 1.0e-4;
const T_MAX: f32 = 1.0e9;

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
};

struct GpuBvhNode {
    aabb_min: vec3<f32>,
    left_or_first: u32,
    aabb_max: vec3<f32>,
    tri_count: u32,
};

struct GpuTri {
    v0: vec3<f32>,
    material_index: u32,
    e1: vec3<f32>,
    _pad1: u32,
    e2: vec3<f32>,
    _pad2: u32,
    n0: vec3<f32>,
    _pad3: u32,
    n1: vec3<f32>,
    _pad4: u32,
    n2: vec3<f32>,
    _pad5: u32,
};

struct GpuMaterial {
    base_color: vec3<f32>,
    metallic: f32,
    roughness: f32,
    ior: f32,
    transmission: f32,
    _pad: f32,
};

struct DenoiseUniforms {
    width: u32,
    height: u32,
    step_size: i32,
    _pad: u32,
    sigma_color: f32,
    sigma_normal: f32,
    sigma_depth: f32,
    _pad2: f32,
};

struct TonemapUniforms {
    width: u32,
    height: u32,
    _pad0: u32,
    _pad1: u32,
    exposure: f32,
    _pad2: f32,
    _pad3: f32,
    _pad4: f32,
};

// --- Path trace pass bindings (0..6) ---
@group(0) @binding(0) var<uniform> pt: PtUniforms;
@group(0) @binding(1) var<storage, read> bvh_nodes: array<GpuBvhNode>;
@group(0) @binding(2) var<storage, read> triangles: array<GpuTri>;
@group(0) @binding(3) var<storage, read> materials: array<GpuMaterial>;
@group(0) @binding(4) var accum_in: texture_2d<f32>;
@group(0) @binding(5) var accum_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(6) var guide_out: texture_storage_2d<rgba32float, write>;

// --- A-Trous denoiser pass bindings (10..13) ---
@group(0) @binding(10) var<uniform> dn: DenoiseUniforms;
@group(0) @binding(11) var denoise_in: texture_2d<f32>;
@group(0) @binding(12) var guide_in: texture_2d<f32>;
@group(0) @binding(13) var denoise_out: texture_storage_2d<rgba32float, write>;

// --- Tonemap pass bindings (20..22) ---
@group(0) @binding(20) var<uniform> tm: TonemapUniforms;
@group(0) @binding(21) var hdr_in: texture_2d<f32>;
@group(0) @binding(22) var ldr_out: texture_storage_2d<rgba8unorm, write>;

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

fn sample_ggx_half_vector(n: vec3<f32>, alpha: f32, u1: f32, u2: f32) -> vec3<f32> {
    let a2 = alpha * alpha;
    let phi = TWO_PI * u2;
    let cos_theta = sqrt(max((1.0 - u1) / max(1.0 + (a2 - 1.0) * u1, 1.0e-6), 0.0));
    let sin_theta = sqrt(max(1.0 - cos_theta * cos_theta, 0.0));
    let h_local = vec3<f32>(sin_theta * cos(phi), sin_theta * sin(phi), cos_theta);
    let basis = build_onb(n);
    return normalize(basis * h_local);
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let m = clamp(1.0 - cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (vec3<f32>(1.0) - f0) * (m2 * m2 * m);
}

fn g1_smith_ggx(ndotx: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let denom = ndotx + sqrt(a2 + (1.0 - a2) * ndotx * ndotx);
    return (2.0 * ndotx) / max(denom, 1.0e-6);
}

// --- Procedural Studio HDRI Environment ---
// Overhead softbox key light + cool fill softbox + warm/cool key-rim strips.
fn studio_env(dir: vec3<f32>) -> vec3<f32> {
    let z_up = pt.cam_up.w > 0.5;
    let d = select(dir, vec3<f32>(dir.x, dir.z, -dir.y), z_up);
    let up = clamp(d.y, -1.0, 1.0);

    // Smooth studio cyclorama base dome
    let is_dark = pt.background.w > 0.5;
    let floor_col = select(vec3<f32>(0.42, 0.43, 0.45), vec3<f32>(0.08, 0.09, 0.11), is_dark);
    let horizon_col = select(vec3<f32>(0.68, 0.70, 0.74), vec3<f32>(0.22, 0.24, 0.28), is_dark);
    let zenith_col = select(vec3<f32>(0.52, 0.56, 0.62), vec3<f32>(0.16, 0.19, 0.24), is_dark);

    var rad = select(
        mix(horizon_col, floor_col, clamp(-up * 1.4, 0.0, 1.0)),
        mix(horizon_col, zenith_col, clamp(up * 1.1, 0.0, 1.0)),
        up >= 0.0,
    );

    // 1. Primary overhead studio softbox (warm-neutral rectangular light panel)
    let key_dir = normalize(vec3<f32>(0.34, 0.86, 0.38));
    let key_align = max(dot(d, key_dir), 0.0);
    let key_box = smoothstep(0.76, 0.94, key_align);
    let key_halo = pow(key_align, 6.0) * 0.45;
    rad = rad + vec3<f32>(4.4, 4.25, 4.0) * (key_box + key_halo);

    // 2. Cool fill softbox (left-front)
    let fill_dir = normalize(vec3<f32>(-0.76, 0.42, 0.49));
    let fill_align = max(dot(d, fill_dir), 0.0);
    let fill_box = smoothstep(0.72, 0.92, fill_align);
    rad = rad + vec3<f32>(1.75, 1.98, 2.35) * (fill_box + pow(fill_align, 5.0) * 0.30);

    // 3. Cool rear rim strip (crisp specular silhouette highlight)
    let rim_cool_dir = normalize(vec3<f32>(-0.28, 0.52, -0.81));
    let rim_cool = smoothstep(0.84, 0.96, max(dot(d, rim_cool_dir), 0.0));
    rad = rad + vec3<f32>(2.8, 3.15, 3.7) * rim_cool;

    // 4. Warm right-rear rim strip
    let rim_warm_dir = normalize(vec3<f32>(0.80, 0.34, -0.49));
    let rim_warm = smoothstep(0.85, 0.96, max(dot(d, rim_warm_dir), 0.0));
    rad = rad + vec3<f32>(2.5, 2.05, 1.65) * rim_warm;

    return rad;
}

// --- Ray-AABB & BVH Traversal ---
fn safe_inv_dir(d: vec3<f32>) -> vec3<f32> {
    let eps = 1.0e-12;
    let ix = select(1.0 / d.x, select(1.0e12, -1.0e12, d.x < 0.0), abs(d.x) < eps);
    let iy = select(1.0 / d.y, select(1.0e12, -1.0e12, d.y < 0.0), abs(d.y) < eps);
    let iz = select(1.0 / d.z, select(1.0e12, -1.0e12, d.z < 0.0), abs(d.z) < eps);
    return vec3<f32>(ix, iy, iz);
}

fn ray_aabb_t(origin: vec3<f32>, inv_dir: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>, t_max: f32) -> f32 {
    let t0s = (bmin - origin) * inv_dir;
    let t1s = (bmax - origin) * inv_dir;
    let tsmaller = min(t0s, t1s);
    let tbigger = max(t0s, t1s);
    let tmin = max(T_MIN, max(tsmaller.x, max(tsmaller.y, tsmaller.z)));
    let tmax = min(t_max, min(tbigger.x, min(tbigger.y, tbigger.z)));
    return select(-1.0, tmin, tmax >= tmin);
}

struct HitInfo {
    hit: bool,
    t: f32,
    normal: vec3<f32>,
    geom_normal: vec3<f32>,
    material_index: u32,
};

fn is_clipped(p: vec3<f32>) -> bool {
    let cp = pt.clip_plane;
    let clip_active = dot(cp.xyz, cp.xyz) > 1.0e-8;
    return clip_active && (dot(cp.xyz, p) + cp.w < 0.0);
}

fn intersect_bvh(origin: vec3<f32>, dir: vec3<f32>, max_dist: f32) -> HitInfo {
    var result: HitInfo;
    result.hit = false;
    result.t = max_dist;
    result.normal = vec3<f32>(0.0, 1.0, 0.0);
    result.geom_normal = vec3<f32>(0.0, 1.0, 0.0);
    result.material_index = 0u;

    if pt.dims.w == 0u {
        return result;
    }

    let inv_dir = safe_inv_dir(dir);
    var stack: array<u32, 64>;
    var stack_ptr: u32 = 0u;

    let root = bvh_nodes[0u];
    if ray_aabb_t(origin, inv_dir, root.aabb_min, root.aabb_max, result.t) >= 0.0 {
        stack[0u] = 0u;
        stack_ptr = 1u;
    }

    while stack_ptr > 0u {
        stack_ptr = stack_ptr - 1u;
        let node = bvh_nodes[stack[stack_ptr]];

        if node.tri_count > 0u {
            let first = node.left_or_first;
            let end = first + node.tri_count;
            for (var i = first; i < end; i = i + 1u) {
                let tri = triangles[i];
                let pvec = cross(dir, tri.e2);
                let det = dot(tri.e1, pvec);
                if abs(det) < 1.0e-9 {
                    continue;
                }
                let inv_det = 1.0 / det;
                let tvec = origin - tri.v0;
                let u = dot(tvec, pvec) * inv_det;
                if u < 0.0 || u > 1.0 {
                    continue;
                }
                let qvec = cross(tvec, tri.e1);
                let v = dot(dir, qvec) * inv_det;
                if v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let t = dot(tri.e2, qvec) * inv_det;
                if t >= T_MIN && t < result.t {
                    let hit_p = origin + dir * t;
                    if is_clipped(hit_p) {
                        continue;
                    }
                    result.hit = true;
                    result.t = t;
                    let w = 1.0 - u - v;
                    result.normal = normalize(tri.n0 * w + tri.n1 * u + tri.n2 * v);
                    result.geom_normal = normalize(cross(tri.e1, tri.e2));
                    result.material_index = tri.material_index;
                }
            }
        } else {
            let left_idx = node.left_or_first;
            let right_idx = left_idx + 1u;
            let left_node = bvh_nodes[left_idx];
            let right_node = bvh_nodes[right_idx];
            let tl = ray_aabb_t(origin, inv_dir, left_node.aabb_min, left_node.aabb_max, result.t);
            let tr = ray_aabb_t(origin, inv_dir, right_node.aabb_min, right_node.aabb_max, result.t);

            if tl >= 0.0 && tr >= 0.0 {
                if tl <= tr {
                    if stack_ptr + 2u <= 64u {
                        stack[stack_ptr] = right_idx;
                        stack[stack_ptr + 1u] = left_idx;
                        stack_ptr = stack_ptr + 2u;
                    }
                } else {
                    if stack_ptr + 2u <= 64u {
                        stack[stack_ptr] = left_idx;
                        stack[stack_ptr + 1u] = right_idx;
                        stack_ptr = stack_ptr + 2u;
                    }
                }
            } else if tl >= 0.0 {
                if stack_ptr < 64u {
                    stack[stack_ptr] = left_idx;
                    stack_ptr = stack_ptr + 1u;
                }
            } else if tr >= 0.0 {
                if stack_ptr < 64u {
                    stack[stack_ptr] = right_idx;
                    stack_ptr = stack_ptr + 1u;
                }
            }
        }
    }

    return result;
}

fn intersect_shadow(origin: vec3<f32>, dir: vec3<f32>, max_dist: f32) -> bool {
    let hit = intersect_bvh(origin, dir, max_dist);
    return hit.hit;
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
    var rng = wang_hash(gid.x + gid.y * width + sample_idx * 1664525u + 1013904223u);

    // Subpixel jitter for anti-aliasing
    let jx = rand01(&rng);
    let jy = rand01(&rng);
    let ndc_x = ((f32(gid.x) + jx) / f32(width)) * 2.0 - 1.0;
    let ndc_y = 1.0 - ((f32(gid.y) + jy) / f32(height)) * 2.0;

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

    let z_up = pt.cam_up.w > 0.5;
    let world_up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), z_up);

    let screen_uv = vec2<f32>(
        (f32(gid.x) + 0.5) / f32(pt.dims.x),
        (f32(gid.y) + 0.5) / f32(pt.dims.y),
    );
    let backdrop_col = studio_backdrop(screen_uv, pt.background.w > 0.5);

    var radiance = vec3<f32>(0.0);
    var throughput = vec3<f32>(1.0);
    var guide = vec4<f32>(0.0, 0.0, 0.0, 0.0); // xyz = primary normal, w = depth (>0 geom, -1 ground, 0 sky)

    for (var bounce: u32 = 0u; bounce < MAX_BOUNCES; bounce = bounce + 1u) {
        let hit = intersect_bvh(ray_origin, ray_dir, T_MAX);
        let t_ground = intersect_ground(ray_origin, ray_dir, world_up);
        let hit_ground = t_ground > T_MIN && (!hit.hit || t_ground < hit.t);

        if hit_ground {
            let gp = ray_origin + ray_dir * t_ground;
            let delta = gp - pt.scene_center.xyz;
            let horiz = delta - world_up * dot(delta, world_up);
            let dist = length(horiz);
            let max_r = max(pt.ground_info.z * 4.5, 1.0);
            let fade = clamp(1.0 - smoothstep(max_r * 0.35, max_r, dist), 0.0, 1.0);

            if bounce == 0u {
                guide = vec4<f32>(world_up, -1.0);
                // Soft shadow-catcher: cast an area-light-biased shadow ray into the scene.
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
                let occluded = intersect_shadow(shadow_origin, shadow_dir, T_MAX);
                let shadow_alpha = select(0.0, 0.62 * fade, occluded);
                let shadow_tint = backdrop_col * (1.0 - shadow_alpha);
                radiance = radiance + throughput * shadow_tint;
                break;
            } else {
                // Secondary bounce hitting studio floor: soft neutral bounce
                let floor_bounce = mix(backdrop_col, vec3<f32>(0.24, 0.25, 0.27), 0.35) * fade
                    + studio_env(ray_dir) * (1.0 - fade);
                radiance = radiance + throughput * floor_bounce;
                break;
            }
        }

        if !hit.hit {
            if bounce == 0u {
                // Studio cyclorama gradient matching the 120fps Interactive Studio backdrop.
                radiance = backdrop_col;
                guide = vec4<f32>(0.0, 0.0, 0.0, 0.0);
            } else {
                let env_col = clamp(studio_env(ray_dir), vec3<f32>(0.0), vec3<f32>(12.0));
                radiance = radiance + throughput * env_col;
            }
            break;
        }

        let hit_pos = ray_origin + ray_dir * hit.t;
        let front_face = dot(hit.geom_normal, -ray_dir) >= 0.0;
        var n = select(-hit.normal, hit.normal, dot(hit.normal, -ray_dir) >= 0.0);
        let geom_n = select(-hit.geom_normal, hit.geom_normal, front_face);
        if dot(n, geom_n) < 0.0 {
            n = geom_n;
        }

        if bounce == 0u {
            guide = vec4<f32>(n, hit.t);
        }

        let mat = materials[hit.material_index];
        let wo = -ray_dir;
        let ndotv = max(dot(n, wo), 1.0e-4);
        let roughness = clamp(mat.roughness, 0.04, 1.0);
        let alpha = roughness * roughness;

        let f0 = mix(vec3<f32>(0.04), mat.base_color, mat.metallic);
        let fresnel = fresnel_schlick(ndotv, f0);
        let f_max = max(fresnel.x, max(fresnel.y, fresnel.z));
        let p_spec = clamp(f_max * (0.55 + 0.45 * mat.metallic) + 0.20 * mat.metallic, 0.08, 0.96);

        let ray_eps = max(pt.ground_info.z * 2.0e-4, 2.0e-4);
        let xi = rand01(&rng);

        if xi < p_spec {
            // GGX microfacet specular reflection (supports metal-on-metal & glossy CAD reflections)
            let h = sample_ggx_half_vector(n, alpha, rand01(&rng), rand01(&rng));
            let wi = reflect(-wo, h);
            let ndotl = dot(n, wi);
            if ndotl <= 1.0e-4 {
                break;
            }
            let ndoth = max(dot(n, h), 1.0e-4);
            let vdoth = max(dot(wo, h), 1.0e-4);
            let f_h = fresnel_schlick(vdoth, f0);
            let g = g1_smith_ggx(ndotv, alpha) * g1_smith_ggx(ndotl, alpha);
            let weight = (f_h * g * vdoth) / max(ndotv * ndoth * p_spec, 1.0e-4);
            throughput = throughput * clamp(weight, vec3<f32>(0.0), vec3<f32>(8.0));
            ray_origin = hit_pos + geom_n * ray_eps;
            ray_dir = normalize(wi);
        } else if mat.transmission > 0.01 && rand01(&rng) < mat.transmission * (1.0 - mat.metallic) {
            // Dielectric transmission / refraction (e.g. Acrylic)
            let eta = select(mat.ior, 1.0 / mat.ior, front_face);
            let cos_i = clamp(dot(wo, n), 0.0, 1.0);
            let sin2_t = eta * eta * max(1.0 - cos_i * cos_i, 0.0);
            if sin2_t > 1.0 {
                let wi = reflect(-wo, n);
                ray_origin = hit_pos + geom_n * ray_eps;
                ray_dir = normalize(wi);
            } else {
                let cos_t = sqrt(max(1.0 - sin2_t, 0.0));
                let wi = normalize(-eta * wo + (eta * cos_i - cos_t) * n);
                throughput = throughput * mix(vec3<f32>(1.0), mat.base_color, 0.45);
                ray_origin = hit_pos - geom_n * ray_eps;
                ray_dir = wi;
            }
        } else {
            // Lambertian diffuse GI bounce
            let wi = sample_cosine_hemisphere(n, rand01(&rng), rand01(&rng));
            let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - mat.metallic);
            throughput = throughput * (mat.base_color * kd / max(1.0 - p_spec, 0.05));
            ray_origin = hit_pos + geom_n * ray_eps;
            ray_dir = wi;
        }

        // Russian roulette termination for deeper bounces
        if bounce >= 2u {
            let survive = clamp(max(throughput.x, max(throughput.y, throughput.z)), 0.1, 0.95);
            if rand01(&rng) > survive {
                break;
            }
            throughput = throughput / survive;
        }
    }

    // Clamp extreme fireflies on primary radiance
    radiance = clamp(radiance, vec3<f32>(0.0), vec3<f32>(20.0));

    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    var accumulated = vec4<f32>(radiance, 1.0);
    if sample_idx > 0u {
        let prev = textureLoad(accum_in, coord, 0);
        let weight = 1.0 / f32(sample_idx + 1u);
        accumulated = vec4<f32>(mix(prev.rgb, radiance, weight), 1.0);
    }

    textureStore(accum_out, coord, accumulated);
    textureStore(guide_out, coord, guide);
}

// --- Pass 2: Edge-Preserving A-Trous Spatial Denoiser ---
fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn b3_weight(d: i32) -> f32 {
    let ad = abs(d);
    if ad == 0 {
        return 0.375;
    }
    if ad == 1 {
        return 0.25;
    }
    return 0.0625;
}

@compute @workgroup_size(8, 8, 1)
fn atrous_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= dn.width || gid.y >= dn.height {
        return;
    }

    let center = vec2<i32>(i32(gid.x), i32(gid.y));
    let c0 = textureLoad(denoise_in, center, 0).rgb;
    let g0 = textureLoad(guide_in, center, 0);

    // Pure background sky pixels need no spatial filtering.
    if g0.w == 0.0 {
        textureStore(denoise_out, center, vec4<f32>(c0, 1.0));
        return;
    }

    let l0 = luminance(c0);
    let n0 = g0.xyz;
    let z0 = g0.w;
    let is_ground0 = z0 < 0.0;

    var sum_col = vec3<f32>(0.0);
    var sum_w: f32 = 0.0;

    for (var dy: i32 = -2; dy <= 2; dy = dy + 1) {
        for (var dx: i32 = -2; dx <= 2; dx = dx + 1) {
            let sx = clamp(center.x + dx * dn.step_size, 0, i32(dn.width) - 1);
            let sy = clamp(center.y + dy * dn.step_size, 0, i32(dn.height) - 1);
            let sample_coord = vec2<i32>(sx, sy);

            let c1 = textureLoad(denoise_in, sample_coord, 0).rgb;
            let g1 = textureLoad(guide_in, sample_coord, 0);

            // Preserve crisp silhouette boundaries between geometry, ground, and sky.
            if g1.w == 0.0 || ((g1.w < 0.0) != is_ground0) {
                continue;
            }

            let kw = b3_weight(dx) * b3_weight(dy);
            let l1 = luminance(c1);
            let w_col = exp(-abs(l0 - l1) / max(dn.sigma_color, 1.0e-4));

            var w_geom = 1.0;
            if !is_ground0 {
                let w_norm = exp(-max(0.0, 1.0 - dot(n0, g1.xyz)) / max(dn.sigma_normal, 1.0e-4));
                let w_depth = exp(-abs(z0 - g1.w) / max(dn.sigma_depth * max(z0, 0.1), 1.0e-3));
                w_geom = w_norm * w_depth;
            }

            let w = kw * w_col * w_geom;
            sum_col = sum_col + c1 * w;
            sum_w = sum_w + w;
        }
    }

    let out_col = select(c0, sum_col / sum_w, sum_w > 1.0e-5);
    textureStore(denoise_out, center, vec4<f32>(out_col, 1.0));
}

// --- Pass 3: ACES Filmic Tonemapping + Linear-to-sRGB ---
fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb(v: f32) -> f32 {
    let c = clamp(v, 0.0, 1.0);
    return select(1.055 * pow(c, 1.0 / 2.4) - 0.055, c * 12.92, c <= 0.0031308);
}

@compute @workgroup_size(8, 8, 1)
fn tonemap_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= tm.width || gid.y >= tm.height {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let hdr = textureLoad(hdr_in, coord, 0).rgb * tm.exposure;
    let mapped = aces_filmic(max(hdr, vec3<f32>(0.0)));
    let srgb = vec3<f32>(
        linear_to_srgb(mapped.r),
        linear_to_srgb(mapped.g),
        linear_to_srgb(mapped.b),
    );
    textureStore(ldr_out, coord, vec4<f32>(srgb, 1.0));
}
