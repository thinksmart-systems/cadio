struct SceneUniforms {
    view_projection: mat4x4<f32>,
    light: vec4<f32>,
    edge_colour: vec4<f32>,
    viewport: vec4<f32>,
    clip_plane: vec4<f32>,
    camera_eye: vec4<f32>,
};
@group(0) @binding(0) var<uniform> uniforms: SceneUniforms;

struct ZebraUniforms {
    // Unit stripe reference axis in world space (already rotated by `orientation_deg`).
    stripe_dir: vec4<f32>,
    // x = stripe_count, y = orientation_rad, z/w = reserved.
    params: vec4<f32>,
};
@group(1) @binding(0) var<uniform> zebra: ZebraUniforms;

struct ZebraIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct ZebraOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
};

fn clipped(world_pos: vec3<f32>) -> bool {
    return dot(world_pos, uniforms.clip_plane.xyz) + uniforms.clip_plane.w > 0.0;
}

fn view_dir(world_pos: vec3<f32>) -> vec3<f32> {
    let to_eye = uniforms.camera_eye.xyz - uniforms.camera_eye.w * world_pos;
    let len_sq = dot(to_eye, to_eye);
    if (len_sq > 1.0e-8) {
        return to_eye * inverseSqrt(len_sq);
    }
    return normalize(vec3<f32>(0.57735, 0.57735, 0.57735));
}

fn shade_zebra(n_in: vec3<f32>, world_pos: vec3<f32>) -> vec4<f32> {
    let n_len_sq = dot(n_in, n_in);
    let n = select(vec3<f32>(0.0, 0.0, 1.0), n_in * inverseSqrt(n_len_sq), n_len_sq > 1.0e-12);
    let v = view_dir(world_pos);
    let r_raw = reflect(-v, n);
    let r_len_sq = dot(r_raw, r_raw);
    let r = select(n, r_raw * inverseSqrt(r_len_sq), r_len_sq > 1.0e-12);

    let dir_len_sq = dot(zebra.stripe_dir.xyz, zebra.stripe_dir.xyz);
    let dir = select(
        vec3<f32>(1.0, 0.0, 0.0),
        zebra.stripe_dir.xyz * inverseSqrt(dir_len_sq),
        dir_len_sq > 1.0e-12,
    );
    let proj = clamp(dot(r, dir), -1.0, 1.0);
    let perp = length(r - dir * proj);
    // Polar angle in [0, pi] from `dir`: cos(count * theta) = T_count(proj),
    // which stays C-infinity smooth across both poles for every integer stripe count.
    let theta = atan2(perp, proj);

    let count = max(zebra.params.x, 1.0);
    let phase = theta * count;
    let wave = cos(phase);
    let fw = clamp(fwidth(wave), 0.002, 0.80);
    let band = smoothstep(-fw, fw, wave);

    // High-contrast glossy reflection stripes with subtle grazing readability so
    // G0 breaks jump, G1 joins kink, and G2 joins flow continuously.
    let dark_band = vec3<f32>(0.015, 0.018, 0.022);
    let light_band = vec3<f32>(0.90, 0.91, 0.93);
    let ndotv = clamp(dot(n, v), 0.0, 1.0);
    let readability = 0.88 + 0.12 * ndotv;
    return vec4<f32>(mix(dark_band, light_band, band) * readability, 1.0);
}

@vertex
fn vs_zebra(in: ZebraIn) -> ZebraOut {
    var out: ZebraOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_pos = in.position;
    return out;
}

@fragment
fn fs_zebra(in: ZebraOut) -> @location(0) vec4<f32> {
    // Evaluate derivatives in uniform control flow before conditional section discard.
    let colour = shade_zebra(in.normal, in.world_pos);
    if (clipped(in.world_pos)) {
        discard;
    }
    return colour;
}

@fragment
fn fs_zebra_section(in: ZebraOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let n = select(-in.normal, in.normal, front_facing);
    let colour = shade_zebra(n, in.world_pos);
    if (clipped(in.world_pos)) {
        discard;
    }
    return colour;
}
