// 13-tap Jimenez energy-preserving downsample blur filter for the 5-level opaque
// screen-space transmission mip chain (`Rgba16Float`, `downlevel_defaults()` compliant).

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;

struct DownsampleOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_downsample(@builtin(vertex_index) i: u32) -> DownsampleOut {
    let xy = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let pos = xy[i];
    var out: DownsampleOut;
    out.clip = vec4<f32>(pos, 0.0, 1.0);
    out.uv = vec2<f32>(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return out;
}

@fragment
fn fs_downsample(in: DownsampleOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(src_tex));
    let t = 1.0 / max(dims, vec2<f32>(1.0));
    let uv = in.uv;

    // 4 inner diagonal taps (total weight 0.500)
    let a = textureSample(src_tex, src_sampler, uv + vec2<f32>(-0.5, -0.5) * t);
    let b = textureSample(src_tex, src_sampler, uv + vec2<f32>( 0.5, -0.5) * t);
    let c = textureSample(src_tex, src_sampler, uv + vec2<f32>(-0.5,  0.5) * t);
    let d = textureSample(src_tex, src_sampler, uv + vec2<f32>( 0.5,  0.5) * t);

    // Center tap (weight 0.125)
    let e = textureSample(src_tex, src_sampler, uv);

    // 4 cardinal taps (total weight 0.250)
    let f = textureSample(src_tex, src_sampler, uv + vec2<f32>(-1.0,  0.0) * t);
    let g = textureSample(src_tex, src_sampler, uv + vec2<f32>( 1.0,  0.0) * t);
    let h = textureSample(src_tex, src_sampler, uv + vec2<f32>( 0.0, -1.0) * t);
    let j = textureSample(src_tex, src_sampler, uv + vec2<f32>( 0.0,  1.0) * t);

    // 4 outer corner taps (total weight 0.125)
    let k = textureSample(src_tex, src_sampler, uv + vec2<f32>(-1.0, -1.0) * t);
    let l = textureSample(src_tex, src_sampler, uv + vec2<f32>( 1.0, -1.0) * t);
    let m = textureSample(src_tex, src_sampler, uv + vec2<f32>(-1.0,  1.0) * t);
    let n = textureSample(src_tex, src_sampler, uv + vec2<f32>( 1.0,  1.0) * t);

    return (a + b + c + d) * 0.125
         + e * 0.125
         + (f + g + h + j) * 0.0625
         + (k + l + m + n) * 0.03125;
}
