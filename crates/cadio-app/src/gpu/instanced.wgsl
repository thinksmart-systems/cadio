// Shared-definition hardware instancing shaders for interactive CAD faces, edges,
// and exact per-occurrence `(occurrence_id, local_face_owner)` R32Uint GPU picking.

struct Highlight {
    identity: u32,
    kind: u32,
    pad0: u32,
    pad1: u32,
    colour: vec4<f32>,
};

struct Uniforms {
    view_projection: mat4x4<f32>,
    light: vec4<f32>,
    edge_colour: vec4<f32>,
    viewport: vec4<f32>,
    clip_plane: vec4<f32>,
    camera_eye: vec4<f32>,
    material: vec4<f32>,
    metallic: f32,
    highlight_count: u32,
    shadow_enabled: u32,
    studio_flags: u32,
    light_view_projection: mat4x4<f32>,
    highlights: array<Highlight, 64u>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var studio: texture_cube<f32>;
@group(0) @binding(2) var studio_filter: sampler;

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

fn radiance(direction: vec3<f32>, roughness: f32) -> vec3<f32> {
    let lod = roughness * f32(textureNumLevels(studio) - 1u);
    let raw = textureSampleLevel(studio, studio_filter, direction, lod).rgb;
    return 8.0 * raw * raw;
}

fn key_specular(n: vec3<f32>, v: vec3<f32>, roughness: f32, f0: vec3<f32>) -> vec3<f32> {
    let l = normalize(uniforms.light.xyz);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 0.0);
    let h = (v + l) * inverseSqrt(max(dot(v + l, v + l), 1e-6));
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let a2 = max(pow(roughness, 4.0), 0.04);
    let denom = nh * nh * (a2 - 1.0) + 1.0;
    let distribution = a2 / (3.141593 * denom * denom);
    let masking = nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let fresnel = mix(f0, vec3<f32>(1.0), pow(1.0 - clamp(dot(v, h), 0.0, 1.0), 5.0));
    return fresnel * distribution * (0.5 * nl / max(masking, 1e-5));
}

fn shade_studio(n: vec3<f32>, v: vec3<f32>, base: vec3<f32>, roughness: f32, metal: f32) -> vec3<f32> {
    let f0 = mix(vec3<f32>(0.04), base, metal);
    let grazing = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 5.0);
    let fresnel = mix(f0, max(f0, vec3<f32>(1.0 - roughness)), grazing);
    let reflected = radiance(reflect(-v, n), roughness);
    let bounce = mix(vec3<f32>(0.76), radiance(n, 1.0), 0.55);
    let lit = 1.25 * key_specular(n, v, roughness, f0) + fresnel * reflected
            + (1.0 - fresnel) * (1.0 - metal) * base * bounce;
    let high = max(lit - 0.65, vec3<f32>(0.0));
    return min(lit, vec3<f32>(0.65)) + high / (1.0 + high / 0.35);
}

struct FaceVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) local_face_owner: u32,
};

struct EdgeVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) other: vec3<f32>,
    @location(2) side: f32,
    @location(3) local_face_owner: u32,
    @location(4) local_edge_owner: u32,
};

struct InstanceIn {
    @location(5) model_col0: vec4<f32>,
    @location(6) model_col1: vec4<f32>,
    @location(7) model_col2: vec4<f32>,
    @location(8) model_col3: vec4<f32>,
    @location(9) normal_col0: vec4<f32>,
    @location(10) normal_col1: vec4<f32>,
    @location(11) normal_col2: vec4<f32>,
    @location(12) occ_meta: vec2<u32>,
    @location(13) color_tint: vec4<f32>,
};

struct SurfaceOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) color_tint: vec4<f32>,
    @location(3) @interpolate(flat) packed_id: u32,
    @location(4) @interpolate(flat) emphasis_flags: u32,
};

struct IdOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
    @location(1) world_pos: vec3<f32>,
};

struct EdgeOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

fn build_model(inst: InstanceIn) -> mat4x4<f32> {
    return mat4x4<f32>(inst.model_col0, inst.model_col1, inst.model_col2, inst.model_col3);
}

fn build_normal_mat(inst: InstanceIn) -> mat3x3<f32> {
    return mat3x3<f32>(inst.normal_col0.xyz, inst.normal_col1.xyz, inst.normal_col2.xyz);
}

fn pack_occurrence_face(occurrence_id: u32, local_face_owner: u32) -> u32 {
    let clamped = min(occurrence_id, 65533u);
    return ((clamped + 1u) << 16u) | (local_face_owner & 0xffffu);
}

@vertex
fn vs_instanced_surface(v: FaceVertexIn, inst: InstanceIn) -> SurfaceOut {
    let model = build_model(inst);
    let nmat = build_normal_mat(inst);
    let world_pos = (model * vec4<f32>(v.position, 1.0)).xyz;
    var out: SurfaceOut;
    out.clip = uniforms.view_projection * vec4<f32>(world_pos, 1.0);
    out.normal = normalize(nmat * v.normal);
    out.world_pos = world_pos;
    out.color_tint = inst.color_tint;
    out.packed_id = pack_occurrence_face(inst.occ_meta.x, v.local_face_owner);
    out.emphasis_flags = inst.occ_meta.y;
    return out;
}

@fragment
fn fs_instanced_surface(in: SurfaceOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let n = normalize(in.normal);
    let v = view_dir(in.world_pos);
    let base = uniforms.material.rgb * in.color_tint.rgb;
    let shaded = shade_studio(n, v, base, uniforms.material.a, uniforms.metallic);
    return vec4<f32>(shaded, 1.0);
}

@fragment
fn fs_instanced_surface_section(in: SurfaceOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let n = select(-normalize(in.normal), normalize(in.normal), front);
    let v = view_dir(in.world_pos);
    let base = uniforms.material.rgb * in.color_tint.rgb;
    let shaded = shade_studio(n, v, base, uniforms.material.a, uniforms.metallic);
    return vec4<f32>(shaded, 1.0);
}

@vertex
fn vs_instanced_id(v: FaceVertexIn, inst: InstanceIn) -> IdOut {
    let model = build_model(inst);
    let world_pos = (model * vec4<f32>(v.position, 1.0)).xyz;
    var out: IdOut;
    out.clip = uniforms.view_projection * vec4<f32>(world_pos, 1.0);
    out.id = pack_occurrence_face(inst.occ_meta.x, v.local_face_owner);
    out.world_pos = world_pos;
    return out;
}

@fragment
fn fs_instanced_id(in: IdOut) -> @location(0) u32 {
    if (clipped(in.world_pos)) {
        discard;
    }
    return in.id;
}

@vertex
fn vs_instanced_edge(v: EdgeVertexIn, inst: InstanceIn) -> EdgeOut {
    let model = build_model(inst);
    let world_pos = (model * vec4<f32>(v.position, 1.0)).xyz;
    let world_other = (model * vec4<f32>(v.other, 1.0)).xyz;
    let clip = uniforms.view_projection * vec4<f32>(world_pos, 1.0);
    let other = uniforms.view_projection * vec4<f32>(world_other, 1.0);
    let size = uniforms.viewport.xy;
    let w_a = select(clip.w, 1.0e-5, abs(clip.w) < 1.0e-5);
    let w_b = select(other.w, 1.0e-5, abs(other.w) < 1.0e-5);
    let a = (clip.xy / w_a) * size * 0.5;
    let b = (other.xy / w_b) * size * 0.5;
    var along = b - a;
    let length_ = length(along);
    if (length_ < 1.0e-6) {
        along = vec2<f32>(1.0, 0.0);
    } else {
        along = along / length_;
    }
    let across = vec2<f32>(-along.y, along.x);
    let half_w = uniforms.viewport.z;
    let offset = across * v.side * half_w - along * (0.28 * half_w);
    let shifted = clip.xy + (offset * 2.0 / size) * clip.w;
    var out: EdgeOut;
    out.clip = vec4<f32>(shifted.x, shifted.y, clip.z, clip.w);
    out.world_pos = world_pos;
    return out;
}

@fragment
fn fs_instanced_edge(in: EdgeOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    return uniforms.edge_colour;
}
