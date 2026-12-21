// Built-in pure-WGSL Intel Open Image Denoise UNetSmall denoiser for Studio RT.
//
// All five compute entry points use `@workgroup_size(8, 8, 1)`, stay within
// `wgpu::Limits::downlevel_defaults()`, and use at most 3 storage buffers per stage.
// Tensors are HWC (`index = ((y * w + x) * c) + ch`). Conv weights are packed OHWI so the
// inner channel loop reads both input activations and weights contiguously.

// --- OIDN HDR transfer function `PU` (core/color.h, Apache-2.0) ---
const PU_A: f32 = 1.41283765e+03;
const PU_B: f32 = 1.64593172;
const PU_C: f32 = 4.31384981e-01;
const PU_D: f32 = -2.94139609e-03;
const PU_E: f32 = 1.92653254e-01;
const PU_F: f32 = 6.26026094e-03;
const PU_G: f32 = 9.98620152e-01;
const PU_Y0: f32 = 1.57945760e-06;
const PU_Y1: f32 = 3.22087631e-02;
const PU_X0: f32 = 2.23151711e-03;
const PU_X1: f32 = 3.70974749e-01;
const PU_Y_MAX: f32 = 65504.0;

fn pu_forward_raw(y: f32) -> f32 {
    if y <= PU_Y0 {
        return PU_A * y;
    }
    if y <= PU_Y1 {
        return PU_B * pow(max(y, 0.0), PU_C) + PU_D;
    }
    return PU_E * log(max(y, 0.0) + PU_F) + PU_G;
}

fn pu_inverse_raw(x: f32) -> f32 {
    if x <= PU_X0 {
        return x / PU_A;
    }
    if x <= PU_X1 {
        return pow(max((x - PU_D) / PU_B, 0.0), 1.0 / PU_C);
    }
    return exp((x - PU_G) / PU_E) - PU_F;
}

struct UnetInputParams {
    tile_w: u32,
    tile_h: u32,
    img_w: u32,
    img_h: u32,
    tile_x: u32,
    tile_y: u32,
    input_scale: f32,
    norm_scale: f32,
};

struct UnetConvParams {
    tile_w: u32,
    tile_h: u32,
    in_c: u32,
    out_c: u32,
    weight_off: u32,
    bias_off: u32,
    _pad0: u32,
    _pad1: u32,
};

struct UnetPoolParams {
    in_w: u32,
    in_h: u32,
    out_w: u32,
    out_h: u32,
    channels: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

struct UnetUpsampleParams {
    low_w: u32,
    low_h: u32,
    out_w: u32,
    out_h: u32,
    c_low: u32,
    c_skip: u32,
    _pad0: u32,
    _pad1: u32,
};

struct UnetOutputParams {
    tile_w: u32,
    tile_h: u32,
    tile_x: u32,
    tile_y: u32,
    write_lx0: u32,
    write_lx1: u32,
    write_ly0: u32,
    write_ly1: u32,
    img_w: u32,
    img_h: u32,
    output_scale: f32,
    rcp_norm_scale: f32,
};

// --- Input encoder (bindings 0..4) ---
@group(0) @binding(0) var<uniform> inp: UnetInputParams;
@group(0) @binding(1) var accum_in: texture_2d<f32>;
@group(0) @binding(2) var albedo_in: texture_2d<f32>;
@group(0) @binding(3) var guide_in: texture_2d<f32>;
@group(0) @binding(4) var<storage, read_write> input_buf: array<f32>;

// --- Conv3x3 (bindings 10..13) ---
@group(0) @binding(10) var<uniform> conv_p: UnetConvParams;
@group(0) @binding(11) var<storage, read> weights: array<f32>;
@group(0) @binding(12) var<storage, read> conv_src: array<f32>;
@group(0) @binding(13) var<storage, read_write> conv_dst: array<f32>;

// --- MaxPool2x2 (bindings 20..22) ---
@group(0) @binding(20) var<uniform> pool_p: UnetPoolParams;
@group(0) @binding(21) var<storage, read> pool_src: array<f32>;
@group(0) @binding(22) var<storage, read_write> pool_dst: array<f32>;

// --- Upsample2x2 + Concat (bindings 30..33) ---
@group(0) @binding(30) var<uniform> up_p: UnetUpsampleParams;
@group(0) @binding(31) var<storage, read> up_low: array<f32>;
@group(0) @binding(32) var<storage, read> up_skip: array<f32>;
@group(0) @binding(33) var<storage, read_write> up_dst: array<f32>;

// --- Output decoder (bindings 40..44) ---
@group(0) @binding(40) var<uniform> out_p: UnetOutputParams;
@group(0) @binding(41) var<storage, read> out_buf: array<f32>;
@group(0) @binding(42) var out_accum_in: texture_2d<f32>;
@group(0) @binding(43) var out_guide_in: texture_2d<f32>;
@group(0) @binding(44) var denoise_out: texture_storage_2d<rgba32float, write>;

fn finite_nonneg(v: f32) -> f32 {
    if !(v >= 0.0) {
        return 0.0;
    }
    return min(v, 65504.0);
}

@compute @workgroup_size(8, 8, 1)
fn unet_input(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= inp.tile_w || gid.y >= inp.tile_h {
        return;
    }
    let base = ((gid.y * inp.tile_w + gid.x) * 9u);
    let px = inp.tile_x + gid.x;
    let py = inp.tile_y + gid.y;
    if px >= inp.img_w || py >= inp.img_h {
        for (var c: u32 = 0u; c < 9u; c = c + 1u) {
            input_buf[base + c] = 0.0;
        }
        return;
    }
    let coord = vec2<i32>(i32(px), i32(py));
    let color = textureLoad(accum_in, coord, 0).rgb;
    let albedo = textureLoad(albedo_in, coord, 0).rgb;
    let guide = textureLoad(guide_in, coord, 0);

    let r = clamp(finite_nonneg(color.r) * inp.input_scale, 0.0, PU_Y_MAX);
    let g = clamp(finite_nonneg(color.g) * inp.input_scale, 0.0, PU_Y_MAX);
    let b = clamp(finite_nonneg(color.b) * inp.input_scale, 0.0, PU_Y_MAX);
    input_buf[base + 0u] = pu_forward_raw(r) * inp.norm_scale;
    input_buf[base + 1u] = pu_forward_raw(g) * inp.norm_scale;
    input_buf[base + 2u] = pu_forward_raw(b) * inp.norm_scale;

    let ar = select(clamp(albedo.r, 0.0, 1.0), 0.0, !(albedo.r >= 0.0));
    let ag = select(clamp(albedo.g, 0.0, 1.0), 0.0, !(albedo.g >= 0.0));
    let ab = select(clamp(albedo.b, 0.0, 1.0), 0.0, !(albedo.b >= 0.0));
    input_buf[base + 3u] = min(ar, 1.0);
    input_buf[base + 4u] = min(ag, 1.0);
    input_buf[base + 5u] = min(ab, 1.0);

    let n = clamp(guide.xyz, vec3<f32>(-1.0), vec3<f32>(1.0));
    let nr = select(n.x, 0.0, !(n.x == n.x));
    let ng = select(n.y, 0.0, !(n.y == n.y));
    let nb = select(n.z, 0.0, !(n.z == n.z));
    input_buf[base + 6u] = clamp(nr, -1.0, 1.0) * 0.5 + 0.5;
    input_buf[base + 7u] = clamp(ng, -1.0, 1.0) * 0.5 + 0.5;
    input_buf[base + 8u] = clamp(nb, -1.0, 1.0) * 0.5 + 0.5;
}

@compute @workgroup_size(8, 8, 1)
fn unet_conv3x3(@builtin(global_invocation_id) gid: vec3<u32>) {
    let oc0 = gid.z * 8u;
    if gid.x >= conv_p.tile_w || gid.y >= conv_p.tile_h || oc0 >= conv_p.out_c {
        return;
    }
    let w = conv_p.tile_w;
    let h = conv_p.tile_h;
    let in_c = conv_p.in_c;
    let out_c = conv_p.out_c;
    let oc_stride = 9u * in_c;
    let out_base = (gid.y * w + gid.x) * out_c + oc0;

    // Fast 8-output-channel-per-thread path (covers all 15 hidden layers: out_c = 32 or 64),
    // reducing global activation reads and workgroup dispatches by 8x.
    if oc0 + 8u <= out_c {
        var s0 = weights[conv_p.bias_off + oc0 + 0u];
        var s1 = weights[conv_p.bias_off + oc0 + 1u];
        var s2 = weights[conv_p.bias_off + oc0 + 2u];
        var s3 = weights[conv_p.bias_off + oc0 + 3u];
        var s4 = weights[conv_p.bias_off + oc0 + 4u];
        var s5 = weights[conv_p.bias_off + oc0 + 5u];
        var s6 = weights[conv_p.bias_off + oc0 + 6u];
        var s7 = weights[conv_p.bias_off + oc0 + 7u];

        for (var ky: u32 = 0u; ky < 3u; ky = ky + 1u) {
            let sy = i32(gid.y) + i32(ky) - 1;
            if sy < 0 || sy >= i32(h) {
                continue;
            }
            for (var kx: u32 = 0u; kx < 3u; kx = kx + 1u) {
                let sx = i32(gid.x) + i32(kx) - 1;
                if sx < 0 || sx >= i32(w) {
                    continue;
                }
                let w0 = conv_p.weight_off + ((oc0 * 3u + ky) * 3u + kx) * in_c;
                let in_base = (u32(sy) * w + u32(sx)) * in_c;
                for (var ic: u32 = 0u; ic < in_c; ic = ic + 1u) {
                    let v = conv_src[in_base + ic];
                    let wb = w0 + ic;
                    s0 = fma(v, weights[wb], s0);
                    s1 = fma(v, weights[wb + oc_stride], s1);
                    s2 = fma(v, weights[wb + 2u * oc_stride], s2);
                    s3 = fma(v, weights[wb + 3u * oc_stride], s3);
                    s4 = fma(v, weights[wb + 4u * oc_stride], s4);
                    s5 = fma(v, weights[wb + 5u * oc_stride], s5);
                    s6 = fma(v, weights[wb + 6u * oc_stride], s6);
                    s7 = fma(v, weights[wb + 7u * oc_stride], s7);
                }
            }
        }
        conv_dst[out_base + 0u] = max(s0, 0.0);
        conv_dst[out_base + 1u] = max(s1, 0.0);
        conv_dst[out_base + 2u] = max(s2, 0.0);
        conv_dst[out_base + 3u] = max(s3, 0.0);
        conv_dst[out_base + 4u] = max(s4, 0.0);
        conv_dst[out_base + 5u] = max(s5, 0.0);
        conv_dst[out_base + 6u] = max(s6, 0.0);
        conv_dst[out_base + 7u] = max(s7, 0.0);
        return;
    }

    // Tail path (e.g. dec_conv0 with out_c = 3).
    let rem = min(8u, out_c - oc0);
    for (var k: u32 = 0u; k < rem; k = k + 1u) {
        let oc = oc0 + k;
        var sum = weights[conv_p.bias_off + oc];
        for (var ky: u32 = 0u; ky < 3u; ky = ky + 1u) {
            let sy = i32(gid.y) + i32(ky) - 1;
            if sy < 0 || sy >= i32(h) {
                continue;
            }
            for (var kx: u32 = 0u; kx < 3u; kx = kx + 1u) {
                let sx = i32(gid.x) + i32(kx) - 1;
                if sx < 0 || sx >= i32(w) {
                    continue;
                }
                let w_base = conv_p.weight_off + ((oc * 3u + ky) * 3u + kx) * in_c;
                let in_base = (u32(sy) * w + u32(sx)) * in_c;
                for (var ic: u32 = 0u; ic < in_c; ic = ic + 1u) {
                    sum = fma(conv_src[in_base + ic], weights[w_base + ic], sum);
                }
            }
        }
        conv_dst[out_base + k] = max(sum, 0.0);
    }
}

@compute @workgroup_size(8, 8, 1)
fn unet_pool2x2(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= pool_p.out_w || gid.y >= pool_p.out_h || gid.z >= pool_p.channels {
        return;
    }
    let ch = gid.z;
    let x0 = gid.x * 2u;
    let y0 = gid.y * 2u;
    let c = pool_p.channels;
    let idx00 = ((y0 * pool_p.in_w + x0) * c) + ch;
    let idx01 = idx00 + c;
    let idx10 = idx00 + pool_p.in_w * c;
    let idx11 = idx10 + c;
    var m = max(pool_src[idx00], pool_src[idx01]);
    m = max(m, max(pool_src[idx10], pool_src[idx11]));
    pool_dst[(gid.y * pool_p.out_w + gid.x) * c + ch] = m;
}

@compute @workgroup_size(8, 8, 1)
fn unet_upsample_concat(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= up_p.out_w || gid.y >= up_p.out_h {
        return;
    }
    let total_c = up_p.c_low + up_p.c_skip;
    if gid.z >= total_c {
        return;
    }
    let ch = gid.z;
    var value: f32;
    if ch < up_p.c_low {
        let lx = gid.x / 2u;
        let ly = gid.y / 2u;
        let lx_c = min(lx, up_p.low_w - 1u);
        let ly_c = min(ly, up_p.low_h - 1u);
        value = up_low[(ly_c * up_p.low_w + lx_c) * up_p.c_low + ch];
    } else {
        let sc = ch - up_p.c_low;
        value = up_skip[(gid.y * up_p.out_w + gid.x) * up_p.c_skip + sc];
    }
    up_dst[(gid.y * up_p.out_w + gid.x) * total_c + ch] = value;
}

@compute @workgroup_size(8, 8, 1)
fn unet_output(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= out_p.tile_w || gid.y >= out_p.tile_h {
        return;
    }
    if gid.x < out_p.write_lx0 || gid.x >= out_p.write_lx1 {
        return;
    }
    if gid.y < out_p.write_ly0 || gid.y >= out_p.write_ly1 {
        return;
    }
    let px = out_p.tile_x + gid.x;
    let py = out_p.tile_y + gid.y;
    if px >= out_p.img_w || py >= out_p.img_h {
        return;
    }
    let coord = vec2<i32>(i32(px), i32(py));
    let guide = textureLoad(out_guide_in, coord, 0);
    var result = vec3<f32>(0.0);

    if guide.w == 0.0 {
        // Preserve the clean studio cyclorama gradient on background sky pixels.
        result = textureLoad(out_accum_in, coord, 0).rgb;
    } else {
        let base = ((gid.y * out_p.tile_w + gid.x) * 3u);
        for (var c: u32 = 0u; c < 3u; c = c + 1u) {
            let raw = out_buf[base + c];
            var v = select(raw, 0.0, !(raw >= 0.0));
            v = min(v, 1.0);
            let hdr = pu_inverse_raw(v * out_p.rcp_norm_scale) * out_p.output_scale;
            result[c] = finite_nonneg(hdr);
        }
    }
    textureStore(denoise_out, coord, vec4<f32>(result, 1.0));
}
