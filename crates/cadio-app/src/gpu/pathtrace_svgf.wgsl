// Spatiotemporal Variance-Guided Filtering (SVGF) for Real-Time Interactive Studio RT.
//
// Three `@workgroup_size(8, 8, 1)` compute passes staying strictly within
// `wgpu::Limits::downlevel_defaults()` (<= 4 storage textures, 0 storage buffers per stage):
// 1. `svgf_reproject_main`: 2x2 bilinear temporal reprojection with disocclusion validation
//    (normal alignment >= 0.90, relative depth against expected_prev_t, surface/body/material ID,
//    and viewport bounds), responsive EMA integration, and demodulated luminance moments.
// 2. `svgf_variance_main`: albedo demodulation and 3x3 edge-aware spatial variance bootstrapping
//    for newly disoccluded / short-history pixels (`history_len < 4`).
// 3. `svgf_atrous_main`: 3-pass variance-guided A-Trous wavelet filter (steps 1, 2, 4) with
//    3x3 Gaussian variance pre-filter, quadratic variance propagation, and albedo remodulation.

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
};

struct VarianceUniforms {
    width: u32,
    height: u32,
    _pad0: u32,
    _pad1: u32,
    phi_normal: f32,
    phi_depth: f32,
    history_threshold: f32,
    _pad2: f32,
};

struct AtrousUniforms {
    width: u32,
    height: u32,
    step_size: i32,
    remodulate_output: u32,
    phi_color: f32,
    phi_normal: f32,
    phi_depth: f32,
    _pad0: f32,
};

// --- Pass 1: Temporal Reprojection bindings (0..11) ---
@group(0) @binding(0) var<uniform> rp: ReprojectUniforms;
@group(0) @binding(1) var cur_radiance_in: texture_2d<f32>;
@group(0) @binding(2) var cur_guide_in: texture_2d<f32>;
@group(0) @binding(3) var cur_albedo_in: texture_2d<f32>;
@group(0) @binding(4) var cur_motion_in: texture_2d<f32>;
@group(0) @binding(5) var prev_radiance_in: texture_2d<f32>;
@group(0) @binding(6) var prev_moments_in: texture_2d<f32>;
@group(0) @binding(7) var prev_gbuffer_in: texture_2d<f32>;
@group(0) @binding(8) var hist_radiance_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(9) var hist_moments_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(10) var hist_gbuffer_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(11) var color_var_out: texture_storage_2d<rgba32float, write>;

// --- Pass 2: Spatial Variance Bootstrap + Albedo Demodulation bindings (20..25) ---
@group(0) @binding(20) var<uniform> vf: VarianceUniforms;
@group(0) @binding(21) var var_color_in: texture_2d<f32>;
@group(0) @binding(22) var var_moments_in: texture_2d<f32>;
@group(0) @binding(23) var var_guide_in: texture_2d<f32>;
@group(0) @binding(24) var var_albedo_in: texture_2d<f32>;
@group(0) @binding(25) var demod_var_out: texture_storage_2d<rgba32float, write>;

// --- Pass 3: Variance-Guided A-Trous Wavelet Denoiser bindings (30..34) ---
@group(0) @binding(30) var<uniform> at: AtrousUniforms;
@group(0) @binding(31) var atrous_in: texture_2d<f32>;
@group(0) @binding(32) var atrous_guide: texture_2d<f32>;
@group(0) @binding(33) var atrous_albedo: texture_2d<f32>;
@group(0) @binding(34) var atrous_out: texture_storage_2d<rgba32float, write>;

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn sanitize_f32(v: f32) -> f32 {
    return select(0.0, v, v >= 0.0 && v < 1.0e6);
}

fn sanitize_depth(v: f32) -> f32 {
    return select(0.0, v, v >= 0.0 && v < 1.0e12);
}

fn sanitize_rgb(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(sanitize_f32(c.r), sanitize_f32(c.g), sanitize_f32(c.b));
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

fn gauss3_weight(dx: i32, dy: i32) -> f32 {
    let wx = select(0.25, 0.5, dx == 0);
    let wy = select(0.25, 0.5, dy == 0);
    return wx * wy;
}

@compute @workgroup_size(8, 8, 1)
fn svgf_reproject_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= rp.width || gid.y >= rp.height {
        return;
    }

    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let cur_rad = sanitize_rgb(textureLoad(cur_radiance_in, coord, 0).rgb);
    let cur_guide = textureLoad(cur_guide_in, coord, 0);
    let cur_alb_id = textureLoad(cur_albedo_in, coord, 0);
    let cur_motion = textureLoad(cur_motion_in, coord, 0);

    let cur_n = cur_guide.xyz;
    let cur_guide_w = cur_guide.w;
    let cur_albedo = max(sanitize_rgb(cur_alb_id.rgb), vec3<f32>(0.05));
    let cur_surface_id = cur_alb_id.a;
    let mv = cur_motion.xy;
    let expected_prev_t = cur_motion.z;
    let cur_linear_t = sanitize_depth(cur_motion.w);

    // Pure background sky / far-ground pixels carry deterministic studio backdrop color and
    // must never temporally blend from previous geometry or sky history (zero ghost trails).
    if cur_guide_w == 0.0 || abs(cur_surface_id) < 0.5 {
        let sky_lum = luminance(cur_rad);
        textureStore(hist_radiance_out, coord, vec4<f32>(cur_rad, 0.0));
        textureStore(hist_moments_out, coord, vec4<f32>(sky_lum, sky_lum * sky_lum, 1.0, 0.0));
        textureStore(hist_gbuffer_out, coord, vec4<f32>(0.0, 0.0, 0.0, 0.0));
        textureStore(color_var_out, coord, vec4<f32>(cur_rad, 0.0));
        return;
    }

    let cur_demod_lum = luminance(cur_rad / cur_albedo);
    let cur_m1 = cur_demod_lum;
    let cur_m2 = cur_demod_lum * cur_demod_lum;

    var sum_rad = vec3<f32>(0.0);
    var sum_m1: f32 = 0.0;
    var sum_m2: f32 = 0.0;
    var sum_hlen: f32 = 0.0;
    var sum_w: f32 = 0.0;

    if rp.history_valid != 0u && expected_prev_t > 0.0 {
        let cur_uv = vec2<f32>(
            (f32(gid.x) + 0.5) / f32(rp.width),
            (f32(gid.y) + 0.5) / f32(rp.height),
        );
        let prev_uv = cur_uv + mv;
        let in_bounds = prev_uv.x >= 0.0
            && prev_uv.x <= 1.0
            && prev_uv.y >= 0.0
            && prev_uv.y <= 1.0;

        if in_bounds {
            let prev_px = prev_uv * vec2<f32>(f32(rp.width), f32(rp.height)) - vec2<f32>(0.5, 0.5);
            let base = vec2<i32>(floor(prev_px));
            let frac = prev_px - vec2<f32>(base);
            let is_ground = cur_surface_id < -0.5;
            let depth_rel_limit = select(rp.depth_threshold, rp.depth_threshold * 1.6, is_ground);
            let depth_tol = max(depth_rel_limit * expected_prev_t, 1.0e-3);

            let offsets = array<vec2<i32>, 4>(
                vec2<i32>(0, 0),
                vec2<i32>(1, 0),
                vec2<i32>(0, 1),
                vec2<i32>(1, 1),
            );
            let weights = array<f32, 4>(
                (1.0 - frac.x) * (1.0 - frac.y),
                frac.x * (1.0 - frac.y),
                (1.0 - frac.x) * frac.y,
                frac.x * frac.y,
            );

            for (var i: u32 = 0u; i < 4u; i = i + 1u) {
                let tc = base + offsets[i];
                if tc.x < 0 || tc.y < 0 || tc.x >= i32(rp.width) || tc.y >= i32(rp.height) {
                    continue;
                }
                let p_rad_id = textureLoad(prev_radiance_in, tc, 0);
                let p_id = p_rad_id.a;
                if abs(p_id - cur_surface_id) > 0.5 {
                    continue;
                }
                let p_gb = textureLoad(prev_gbuffer_in, tc, 0);
                let p_t = p_gb.w;
                if p_t <= 0.0 || abs(p_t - expected_prev_t) > depth_tol {
                    continue;
                }
                if dot(cur_n, p_gb.xyz) < rp.normal_threshold {
                    continue;
                }
                let p_mom = textureLoad(prev_moments_in, tc, 0);
                let p_hlen = sanitize_f32(p_mom.z);
                if p_hlen <= 0.0 {
                    continue;
                }
                let w = weights[i];
                sum_rad = sum_rad + sanitize_rgb(p_rad_id.rgb) * w;
                sum_m1 = sum_m1 + sanitize_f32(p_mom.x) * w;
                sum_m2 = sum_m2 + sanitize_f32(p_mom.y) * w;
                sum_hlen = sum_hlen + p_hlen * w;
                sum_w = sum_w + w;
            }
        }
    }

    var out_rad = cur_rad;
    var out_m1 = cur_m1;
    var out_m2 = cur_m2;
    var out_hlen: f32 = 1.0;
    var out_var: f32 = 0.0;

    if sum_w > 0.01 {
        let inv_w = 1.0 / sum_w;
        let prev_rad = sum_rad * inv_w;
        let prev_m1 = sum_m1 * inv_w;
        let prev_m2 = sum_m2 * inv_w;
        let prev_hlen = sum_hlen * inv_w;

        out_hlen = min(prev_hlen + 1.0, rp.max_history);
        let motion_px = length(mv * vec2<f32>(f32(rp.width), f32(rp.height)));
        let motion_boost = select(
            0.0,
            clamp(motion_px * rp.motion_boost_scale, 0.0, 0.14),
            rp.is_interactive != 0u,
        );
        let alpha_color = clamp(max(1.0 / out_hlen, rp.alpha_min) + motion_boost, 0.05, 1.0);
        let alpha_moments = clamp(max(1.0 / out_hlen, rp.moments_alpha_min), 0.05, 1.0);

        out_rad = sanitize_rgb(mix(prev_rad, cur_rad, alpha_color));
        out_m1 = sanitize_f32(mix(prev_m1, cur_m1, alpha_moments));
        out_m2 = sanitize_f32(mix(prev_m2, cur_m2, alpha_moments));
        out_var = max(out_m2 - out_m1 * out_m1, 0.0);
    }

    textureStore(hist_radiance_out, coord, vec4<f32>(out_rad, cur_surface_id));
    textureStore(hist_moments_out, coord, vec4<f32>(out_m1, out_m2, out_hlen, out_var));
    textureStore(hist_gbuffer_out, coord, vec4<f32>(cur_n, cur_linear_t));
    textureStore(color_var_out, coord, vec4<f32>(out_rad, out_var));
}

@compute @workgroup_size(8, 8, 1)
fn svgf_variance_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= vf.width || gid.y >= vf.height {
        return;
    }

    let center = vec2<i32>(i32(gid.x), i32(gid.y));
    let g0 = textureLoad(var_guide_in, center, 0);
    let c0_sample = textureLoad(var_color_in, center, 0);
    let c0_raw = sanitize_rgb(c0_sample.rgb);

    if g0.w == 0.0 {
        textureStore(demod_var_out, center, vec4<f32>(c0_raw, 0.0));
        return;
    }

    let alb0_sample = textureLoad(var_albedo_in, center, 0);
    let alb0 = max(sanitize_rgb(alb0_sample.rgb), vec3<f32>(0.05));
    let id0 = alb0_sample.a;
    let c0_demod = c0_raw / alb0;
    let mom0 = textureLoad(var_moments_in, center, 0);
    let history_len = max(sanitize_f32(mom0.z), 1.0);
    let temporal_var = max(sanitize_f32(mom0.w), 0.0);

    if history_len >= vf.history_threshold {
        textureStore(demod_var_out, center, vec4<f32>(c0_demod, temporal_var));
        return;
    }

    // Disoccluded or short-history pixel (`history_len < 4`): estimate variance spatially over
    // a 3x3 edge-aware neighborhood so pass 1 of A-Trous denoises frame-1 noise aggressively.
    let n0 = g0.xyz;
    let z0 = g0.w;
    let is_ground0 = z0 < 0.0;
    var sum_col = vec3<f32>(0.0);
    var sum_m1: f32 = 0.0;
    var sum_m2: f32 = 0.0;
    var sum_w: f32 = 0.0;

    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let sc = vec2<i32>(
                clamp(center.x + dx, 0, i32(vf.width) - 1),
                clamp(center.y + dy, 0, i32(vf.height) - 1),
            );
            let g1 = textureLoad(var_guide_in, sc, 0);
            if g1.w == 0.0 || ((g1.w < 0.0) != is_ground0) {
                continue;
            }
            let alb1_sample = textureLoad(var_albedo_in, sc, 0);
            if abs(alb1_sample.a - id0) > 0.5 {
                continue;
            }
            var w = 1.0;
            if !is_ground0 {
                let w_n = pow(max(0.0, dot(n0, g1.xyz)), vf.phi_normal);
                let w_z = exp(-abs(z0 - g1.w) / max(vf.phi_depth * max(z0, 0.1), 1.0e-3));
                w = w_n * w_z;
            }
            let c1_raw = sanitize_rgb(textureLoad(var_color_in, sc, 0).rgb);
            let alb1 = max(sanitize_rgb(alb1_sample.rgb), vec3<f32>(0.05));
            let c1_demod = c1_raw / alb1;
            let l1 = luminance(c1_demod);
            sum_col = sum_col + c1_demod * w;
            sum_m1 = sum_m1 + l1 * w;
            sum_m2 = sum_m2 + (l1 * l1) * w;
            sum_w = sum_w + w;
        }
    }

    var spatial_var = temporal_var;
    var out_col = c0_demod;
    if sum_w > 1.0e-4 {
        let inv_w = 1.0 / sum_w;
        let mean_l = sum_m1 * inv_w;
        spatial_var = max(sum_m2 * inv_w - mean_l * mean_l, 0.0);
        // On frame-1 disocclusions, gently pre-filter extreme single-sample fireflies before A-Trous.
        let prefilter_mix = clamp((2.0 - history_len) * 0.35, 0.0, 0.35);
        out_col = mix(c0_demod, sum_col * inv_w, prefilter_mix);
    }

    let boost = clamp(vf.history_threshold / history_len, 1.0, 4.0);
    let out_var = max(spatial_var, temporal_var) * boost;
    textureStore(demod_var_out, center, vec4<f32>(sanitize_rgb(out_col), sanitize_f32(out_var)));
}

@compute @workgroup_size(8, 8, 1)
fn svgf_atrous_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= at.width || gid.y >= at.height {
        return;
    }

    let center = vec2<i32>(i32(gid.x), i32(gid.y));
    let g0 = textureLoad(atrous_guide, center, 0);
    let c0_sample = textureLoad(atrous_in, center, 0);
    let c0 = sanitize_rgb(c0_sample.rgb);

    if g0.w == 0.0 {
        textureStore(atrous_out, center, vec4<f32>(c0, 0.0));
        return;
    }

    let alb0_sample = textureLoad(atrous_albedo, center, 0);
    let alb0 = max(sanitize_rgb(alb0_sample.rgb), vec3<f32>(0.05));
    let id0 = alb0_sample.a;
    let n0 = g0.xyz;
    let z0 = g0.w;
    let is_ground0 = z0 < 0.0;
    let lum0 = luminance(c0);

    // 3x3 Gaussian pre-filter on per-pixel variance (Schied et al. 2017, Sec. 4.3).
    var g_var_sum: f32 = 0.0;
    var g_w_sum: f32 = 0.0;
    for (var gy: i32 = -1; gy <= 1; gy = gy + 1) {
        for (var gx: i32 = -1; gx <= 1; gx = gx + 1) {
            let vc = vec2<i32>(
                clamp(center.x + gx, 0, i32(at.width) - 1),
                clamp(center.y + gy, 0, i32(at.height) - 1),
            );
            let vg = textureLoad(atrous_guide, vc, 0);
            if vg.w == 0.0 || ((vg.w < 0.0) != is_ground0) {
                continue;
            }
            let gw = gauss3_weight(gx, gy);
            g_var_sum = g_var_sum + max(sanitize_f32(textureLoad(atrous_in, vc, 0).a), 0.0) * gw;
            g_w_sum = g_w_sum + gw;
        }
    }
    let filtered_var_center = select(
        max(sanitize_f32(c0_sample.a), 0.0),
        g_var_sum / g_w_sum,
        g_w_sum > 1.0e-5,
    );
    let sigma_l = max(at.phi_color * sqrt(max(filtered_var_center, 0.0)), 0.012);

    var sum_col = vec3<f32>(0.0);
    var sum_var: f32 = 0.0;
    var sum_w: f32 = 0.0;

    for (var dy: i32 = -2; dy <= 2; dy = dy + 1) {
        for (var dx: i32 = -2; dx <= 2; dx = dx + 1) {
            let sx = clamp(center.x + dx * at.step_size, 0, i32(at.width) - 1);
            let sy = clamp(center.y + dy * at.step_size, 0, i32(at.height) - 1);
            let sc = vec2<i32>(sx, sy);

            let g1 = textureLoad(atrous_guide, sc, 0);
            if g1.w == 0.0 || ((g1.w < 0.0) != is_ground0) {
                continue;
            }
            let id1 = textureLoad(atrous_albedo, sc, 0).a;
            if abs(id1 - id0) > 0.5 {
                continue;
            }

            let c1_sample = textureLoad(atrous_in, sc, 0);
            let c1 = sanitize_rgb(c1_sample.rgb);
            let var1 = max(sanitize_f32(c1_sample.a), 0.0);
            let lum1 = luminance(c1);

            let kw = b3_weight(dx) * b3_weight(dy);
            let col_delta = max(abs(lum0 - lum1), length(c0 - c1) * 0.45);
            let w_col = exp(-col_delta / sigma_l);

            var w_geom = 1.0;
            if !is_ground0 {
                let w_n = pow(max(0.0, dot(n0, g1.xyz)), at.phi_normal);
                let w_z = exp(-abs(z0 - g1.w) / max(at.phi_depth * max(z0, 0.1), 1.0e-3));
                w_geom = w_n * w_z;
            }

            let w = kw * w_col * w_geom;
            sum_col = sum_col + c1 * w;
            sum_var = sum_var + (w * w) * var1;
            sum_w = sum_w + w;
        }
    }

    let out_col = select(c0, sum_col / sum_w, sum_w > 1.0e-5);
    let out_var = select(filtered_var_center, sum_var / (sum_w * sum_w), sum_w > 1.0e-5);
    let final_col = select(out_col, out_col * alb0, at.remodulate_output != 0u);
    textureStore(atrous_out, center, vec4<f32>(sanitize_rgb(final_col), sanitize_f32(out_var)));
}
