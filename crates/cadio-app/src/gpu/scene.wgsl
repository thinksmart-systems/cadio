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

@group(0) @binding(1) var studio: texture_cube<f32>;
@group(0) @binding(2) var studio_filter: sampler;

struct PbrMaterial {
    base_color_roughness: vec4<f32>,
    params: vec4<f32>,              // x: metallic, y: tile_mm, z: normal_strength, w: ao_strength
    layer_flags: vec4<u32>,         // x: texture_layer, y: flags (bit0=textured, bit1=flip_normal_y, bit2=thin_walled)
    transmission_params: vec4<f32>, // x: transmission, y: ior, z: coat, w: coat_roughness
    attenuation: vec4<f32>,         // rgb: attenuation_color, w: attenuation_distance
};

struct PbrGlobals {
    unit_scale_mm: vec4<f32>,
};

@group(0) @binding(3) var pbr_albedo: texture_2d_array<f32>;
@group(0) @binding(4) var pbr_normal: texture_2d_array<f32>;
@group(0) @binding(5) var pbr_mra: texture_2d_array<f32>;
@group(0) @binding(6) var pbr_sampler: sampler;
@group(0) @binding(7) var<uniform> pbr_globals: PbrGlobals;
@group(0) @binding(8) var shadow_map: texture_depth_2d;
@group(0) @binding(9) var shadow_sampler: sampler_comparison;
@group(0) @binding(10) var<storage, read> pbr_materials: array<PbrMaterial>;
@group(0) @binding(11) var<storage, read> entity_slots: array<u32>;
@group(1) @binding(0) var opaque_mips: texture_2d<f32>;
@group(1) @binding(1) var opaque_sampler: sampler;

fn entity_material_slot(entity_index: u32) -> u32 {
    if (entity_index >= arrayLength(&entity_slots)) {
        return 0u;
    }
    return entity_slots[entity_index];
}

fn material_for_slot(slot: u32) -> PbrMaterial {
    if (slot >= arrayLength(&pbr_materials)) {
        return pbr_materials[0];
    }
    return pbr_materials[slot];
}

fn unpack_normal(sample: vec3<f32>, flip_y: bool, strength: f32) -> vec3<f32> {
    var n = sample * 2.0 - vec3<f32>(1.0);
    if (flip_y) {
        n.y = -n.y;
    }
    n.x = n.x * strength;
    n.y = n.y * strength;
    return normalize(n);
}

fn radiance(direction: vec3<f32>, roughness: f32) -> vec3<f32> {
    let lod = roughness * f32(textureNumLevels(studio) - 1u);
    let raw = textureSampleLevel(studio, studio_filter, direction, lod).rgb;
    return 8.0 * raw * raw;
}

// ACES Filmic tone mapping (Narkowicz 2015 fit) for textured PBR materials:
// rolls bright HDR metallic highlights smoothly into [0, 1] with rich shadow contrast.
fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// A direct key supplements the broad studio. GGX distribution and
// height-correlated Smith masking, with configurable specular floor (`min_a2`).
fn key_specular(n: vec3<f32>, v: vec3<f32>, roughness: f32, f0: vec3<f32>, min_a2: f32) -> vec3<f32> {
    let l = normalize(uniforms.light.xyz);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 0.0);
    let h = (v + l) * inverseSqrt(max(dot(v + l, v + l), 1e-6));
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let a2 = max(pow(roughness, 4.0), min_a2);
    let denom = nh * nh * (a2 - 1.0) + 1.0;
    let distribution = a2 / (3.141593 * denom * denom);
    let masking = nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let fresnel = mix(f0, vec3<f32>(1.0), pow(1.0 - clamp(dot(v, h), 0.0, 1.0), 5.0));
    return fresnel * distribution * (0.5 * nl / max(masking, 1e-5));
}

// 3x3 hardware PCF directional shadow visibility in [0, 1] (1 = fully lit).
fn shadow_visibility(world_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    if (uniforms.shadow_enabled == 0u) {
        return 1.0;
    }
    let l = normalize(uniforms.light.xyz);
    let nl = max(dot(n, l), 0.0);
    if (nl <= 0.001) {
        return 1.0;
    }
    // Project surface point into light clip space; WebGPU NDC z is [0, 1].
    let clip = uniforms.light_view_projection * vec4<f32>(world_pos, 1.0);
    let ndc = clip.xyz / max(clip.w, 1e-5);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    let dims = vec2<f32>(textureDimensions(shadow_map));
    let texel = 1.0 / max(dims, vec2<f32>(1.0));
    let bias = max(0.0022 * (1.0 - nl), 0.0008);
    let cmp_z = clamp(ndc.z - bias, 0.0, 1.0);
    var vis = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let off = vec2<f32>(f32(dx), f32(dy)) * texel * 1.25;
            vis += textureSampleCompare(shadow_map, shadow_sampler, uv + off, cmp_z);
        }
    }
    return mix(1.0, vis / 9.0, smoothstep(0.0, 0.16, nl));
}

// High-dynamic industrial PBR shading for textured materials (engineering presets and
// external PBR packs): unclamped metallic specular lobe, directional key + IBL contrast
// shaping (no flat 0.76 washout), real-time PCF shadows, and ACES Filmic tone mapping.
fn shade_studio_ao(n: vec3<f32>, v: vec3<f32>, base: vec3<f32>, roughness: f32, metal: f32, ao: f32, shadow: f32) -> vec3<f32> {
    let l = normalize(uniforms.light.xyz);
    let nl = max(dot(n, l), 0.0);
    let f0 = mix(vec3<f32>(0.04), base, metal);
    let grazing = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 5.0);
    let fresnel = mix(f0, max(f0, vec3<f32>(1.0 - roughness)), grazing);
    // Contrast-shape the studio IBL reflection for textured PBR so metals reflect deep
    // studio shadows alternating with bright softbox ribbons.
    let raw_refl = radiance(reflect(-v, n), roughness);
    let reflected = pow(max(raw_refl * 0.78, vec3<f32>(0.0)), vec3<f32>(1.65)) * 1.95;
    let ibl_shadow = mix(0.38, 1.0, shadow);
    let irradiance = radiance(n, 1.0) * 0.42 * ibl_shadow + vec3<f32>(0.78) * nl * shadow;
    let diffuse = (1.0 - fresnel) * (1.0 - metal) * base * irradiance * ao;
    let spec_ao = mix(0.28, 1.0, ao);
    let spec = (1.65 * key_specular(n, v, roughness, f0, 0.004) * shadow + fresnel * reflected * ibl_shadow) * spec_ao;
    return aces_filmic((diffuse + spec) * 0.72);
}

// Calibrated smooth Studio shading for untextured CAD viewport presets (Clay, Aluminum, Slate, Acrylic).
fn shade_studio(n: vec3<f32>, v: vec3<f32>, base: vec3<f32>, roughness: f32, metal: f32) -> vec3<f32> {
    let f0 = mix(vec3<f32>(0.04), base, metal);
    let grazing = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 5.0);
    let fresnel = mix(f0, max(f0, vec3<f32>(1.0 - roughness)), grazing);
    let reflected = radiance(reflect(-v, n), roughness);
    let bounce = mix(vec3<f32>(0.76), radiance(n, 1.0), 0.55);
    let lit = 1.25 * key_specular(n, v, roughness, f0, 0.04) + fresnel * reflected
            + (1.0 - fresnel) * (1.0 - metal) * base * bounce;
    let high = max(lit - 0.65, vec3<f32>(0.0));
    return min(lit, vec3<f32>(0.65)) + high / (1.0 + high / 0.35);
}

@vertex
fn vs_shadow_depth(in: In) -> @builtin(position) vec4<f32> {
    return uniforms.light_view_projection * vec4<f32>(in.position, 1.0);
}

struct In {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) id: u32,
    @location(3) other: vec3<f32>,
    @location(4) side: f32,
    @location(5) edge_id: u32,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) tint: vec3<f32>,
    @location(3) @interpolate(flat) entity_index: u32,
};

struct HOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
    @location(1) @interpolate(flat) edge_id: u32,
    @location(2) world_pos: vec3<f32>,
    @location(3) normal: vec3<f32>,
};

@vertex
fn vs_face_identity(in: In) -> HOut {
    var out: HOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.id = in.id;
    out.edge_id = in.edge_id;
    out.normal = in.normal;
    out.world_pos = in.position;
    return out;
}

@fragment
fn fs_highlight_face(in: HOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    var hit = false;
    var colour = vec4<f32>(0.0);
    let count = min(uniforms.highlight_count, 64u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let h = uniforms.highlights[i];
        let matches_face = h.kind == 1u && in.id == h.identity;
        let matches_entity = h.kind == 3u && (in.id >> 16u) == (h.identity >> 16u);
        if (matches_face || matches_entity) {
            hit = true;
            colour = h.colour;
            break;
        }
    }
    if (!hit) {
        discard;
    }
    if (colour.a > 0.95 && uniforms.metallic > 0.6) {
        // The selected wall reflects the same studio as the body. Keep its warm
        // fill visible even where the cylindrical surface faces away from the key.
        let base = shade_studio(normalize(in.normal), view_dir(in.world_pos), colour.rgb * vec3<f32>(1., 0.68, 0.9), uniforms.material.a, uniforms.metallic);
        return vec4<f32>(base + vec3<f32>(0.94, 0.17, 0.002) * 0.32, 1.0);
    }
    return colour;
}

@fragment
fn fs_highlight_line(in: HOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    var hit = false;
    var colour = vec4<f32>(0.0);
    let count = min(uniforms.highlight_count, 64u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let h = uniforms.highlights[i];
        let matches_face = h.kind == 1u && in.id == h.identity;
        let matches_edge = h.kind == 2u && in.edge_id == h.identity;
        let matches_entity = h.kind == 3u && (in.id >> 16u) == (h.identity >> 16u);
        if (matches_face || matches_edge || matches_entity) {
            hit = true;
            colour = vec4<f32>(h.colour.rgb, min(max(h.colour.a, h.colour.a * 2.2), 1.0));
            break;
        }
    }
    if (!hit) {
        discard;
    }
    return colour;
}

@vertex
fn vs_surface(in: In) -> Out {
    var out: Out;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.tint = select(vec3<f32>(0.0), in.other, in.id == 0u);
    out.world_pos = in.position;
    out.entity_index = in.id >> 16u;
    return out;
}

fn expand(in: In, nudge: f32) -> HOut {
    var out: HOut;
    let clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    let other = uniforms.view_projection * vec4<f32>(in.other, 1.0);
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
    // Slight cap extension seals polyline joints on curved arcs and fillets without widening lines.
    let offset = across * in.side * half_w - along * (0.28 * half_w);
    let shifted = clip.xy + (offset * 2.0 / size) * clip.w;
    var expanded = vec4<f32>(shifted.x, shifted.y, clip.z, clip.w);
    // A rim lies exactly on the face it bounds; a hair in front wins that tie, which is what
    // `LessEqual` alone could not do once the polygon's interpolated depth sat a hair nearer.
    expanded.z = clip.z - nudge * clip.w;
    out.clip = expanded;
    out.id = in.id;
    out.edge_id = in.edge_id;
    out.normal = in.normal;
    out.world_pos = in.position;
    return out;
}

@vertex
fn vs_edge(in: In) -> HOut {
    // No nudge: the face it bounds is offset away from the eye instead, so the edge wins its own
    // tie and still loses to a face that is genuinely in front of it. A constant nudge here was
    // larger than a body's whole depth span — the projection's near and far planes are the camera
    // distance times 0.01 and 100 — so every edge won against every face, and a far rim was drawn
    // across the wall that hides it.
    return expand(in, 0.0);
}

@vertex
fn vs_highlight_edge(in: In) -> HOut {
    // A highlight's outline is not the body's edge: it must lose to anything in front of it, so
    // it gets no nudge. Without this it painted 492 pixels over the nearer body.
    return expand(in, 0.0);
}

struct IdOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
    @location(1) world_pos: vec3<f32>,
};

@vertex
fn vs_id(in: In) -> IdOut {
    var out: IdOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.id = in.id;
    out.world_pos = in.position;
    return out;
}

@fragment
fn fs_id(in: IdOut) -> @location(0) u32 {
    if (clipped(in.world_pos)) {
        discard;
    }
    return in.id;
}

@fragment
fn fs_ghost(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let n = normalize(in.normal);
    let l = normalize(uniforms.light.xyz);
    let towards = dot(n, l) * 0.5 + 0.5;
    let base = vec3<f32>(0.62, 0.65, 0.70);
    let shade = base * (0.58 + 0.42 * towards);
    return vec4<f32>(shade, 0.35);
}

@fragment
fn fs_edge(in: HOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    return uniforms.edge_colour;
}

fn exterior(in: Out) -> vec4<f32> {
    let n = normalize(in.normal);
    let v = view_dir(in.world_pos);
    let reference = any(in.tint > vec3<f32>(0.0));
    if (reference) {
        return vec4<f32>(shade_studio(n, v, in.tint, 0.38, 1.0), 1.0);
    }
    let slot = entity_material_slot(in.entity_index);
    let pbr = material_for_slot(slot);
    let flags = pbr.layer_flags.y;
    let is_textured = (flags & 1u) != 0u;
    let shadow = shadow_visibility(in.world_pos, n);
    if (!is_textured) {
        let studio_shadow = mix(0.76, 1.0, shadow);
        if (slot == 0u) {
            return vec4<f32>(shade_studio(n, v, uniforms.material.rgb, uniforms.material.a, uniforms.metallic) * studio_shadow, 1.0);
        }
        return vec4<f32>(shade_studio(n, v, pbr.base_color_roughness.rgb, pbr.base_color_roughness.a, pbr.params.x) * studio_shadow, 1.0);
    }

    // Physical-scale triplanar projection (document coordinates converted to millimetres / tile_mm).
    let world_mm = in.world_pos * max(pbr_globals.unit_scale_mm.x, 1.0e-4);
    let inv_tile = 1.0 / max(pbr.params.y, 1.0);
    let uv_x = world_mm.yz * inv_tile;
    let uv_y = world_mm.xz * inv_tile;
    let uv_z = world_mm.xy * inv_tile;

    var blend = pow(abs(n), vec3<f32>(4.0));
    blend = blend / max(blend.x + blend.y + blend.z, 1.0e-5);

    let layer = i32(pbr.layer_flags.x);
    let alb_x = textureSample(pbr_albedo, pbr_sampler, uv_x, layer).rgb;
    let alb_y = textureSample(pbr_albedo, pbr_sampler, uv_y, layer).rgb;
    let alb_z = textureSample(pbr_albedo, pbr_sampler, uv_z, layer).rgb;
    let albedo = (alb_x * blend.x + alb_y * blend.y + alb_z * blend.z) * pbr.base_color_roughness.rgb;

    let mra_x = textureSample(pbr_mra, pbr_sampler, uv_x, layer).rg;
    let mra_y = textureSample(pbr_mra, pbr_sampler, uv_y, layer).rg;
    let mra_z = textureSample(pbr_mra, pbr_sampler, uv_z, layer).rg;
    let mra = mra_x * blend.x + mra_y * blend.y + mra_z * blend.z;

    let roughness = clamp(mra.x * pbr.base_color_roughness.a, 0.04, 1.0);
    let ao = mix(1.0, mra.y, pbr.params.w);

    // Whiteout triplanar normal perturbation (no UV tangents needed on B-Rep surfaces).
    let flip_y = (flags & 2u) != 0u;
    let n_str = pbr.params.z;
    let tn_x = unpack_normal(textureSample(pbr_normal, pbr_sampler, uv_x, layer).rgb, flip_y, n_str);
    let tn_y = unpack_normal(textureSample(pbr_normal, pbr_sampler, uv_y, layer).rgb, flip_y, n_str);
    let tn_z = unpack_normal(textureSample(pbr_normal, pbr_sampler, uv_z, layer).rgb, flip_y, n_str);

    let wn_x = vec3<f32>(tn_x.z * n.x, tn_x.x + n.y, tn_x.y + n.z);
    let wn_y = vec3<f32>(tn_y.x + n.x, tn_y.z * n.y, tn_y.y + n.z);
    let wn_z = vec3<f32>(tn_z.x + n.x, tn_z.y + n.y, tn_z.z * n.z);
    let perturbed_n = normalize(wn_x * blend.x + wn_y * blend.y + wn_z * blend.z);

    return vec4<f32>(shade_studio_ao(perturbed_n, v, albedo, roughness, pbr.params.x, ao, shadow), 1.0);
}

// Exact unpolarized dielectric Snell-Fresnel reflectance with total internal reflection.
fn fresnel_dielectric(cos_theta_i_in: f32, eta: f32) -> f32 {
    let cos_theta_i = clamp(abs(cos_theta_i_in), 0.0, 1.0);
    let sin2_theta_i = max(0.0, 1.0 - cos_theta_i * cos_theta_i);
    let sin2_theta_t = eta * eta * sin2_theta_i;
    if (sin2_theta_t >= 1.0) {
        return 1.0;
    }
    let cos_theta_t = sqrt(max(0.0, 1.0 - sin2_theta_t));
    let r_parl = (cos_theta_i - eta * cos_theta_t) / max(cos_theta_i + eta * cos_theta_t, 1e-6);
    let r_perp = (eta * cos_theta_i - cos_theta_t) / max(eta * cos_theta_i + cos_theta_t, 1e-6);
    return clamp(0.5 * (r_parl * r_parl + r_perp * r_perp), 0.0, 1.0);
}

fn shade_transmissive(in: Out, n_in: vec3<f32>) -> vec4<f32> {
    let n_geom = normalize(n_in);
    let v = view_dir(in.world_pos);
    let slot = entity_material_slot(in.entity_index);
    let pbr = material_for_slot(slot);
    let flags = pbr.layer_flags.y;
    let is_textured = (flags & 1u) != 0u;
    let thin_walled = (flags & 4u) != 0u;

    var base = pbr.base_color_roughness.rgb;
    var roughness = clamp(pbr.base_color_roughness.a, 0.02, 1.0);
    var n = n_geom;

    if (is_textured) {
        let world_mm = in.world_pos * max(pbr_globals.unit_scale_mm.x, 1.0e-4);
        let inv_tile = 1.0 / max(pbr.params.y, 1.0);
        let uv_x = world_mm.yz * inv_tile;
        let uv_y = world_mm.xz * inv_tile;
        let uv_z = world_mm.xy * inv_tile;
        var blend = pow(abs(n_geom), vec3<f32>(4.0));
        blend = blend / max(blend.x + blend.y + blend.z, 1.0e-5);
        let layer = i32(pbr.layer_flags.x);
        let mra_x = textureSample(pbr_mra, pbr_sampler, uv_x, layer).r;
        let mra_y = textureSample(pbr_mra, pbr_sampler, uv_y, layer).r;
        let mra_z = textureSample(pbr_mra, pbr_sampler, uv_z, layer).r;
        let mra_r = mra_x * blend.x + mra_y * blend.y + mra_z * blend.z;
        roughness = clamp(mra_r * pbr.base_color_roughness.a, 0.02, 1.0);
        let flip_y = (flags & 2u) != 0u;
        let n_str = pbr.params.z;
        let tn_x = unpack_normal(textureSample(pbr_normal, pbr_sampler, uv_x, layer).rgb, flip_y, n_str);
        let tn_y = unpack_normal(textureSample(pbr_normal, pbr_sampler, uv_y, layer).rgb, flip_y, n_str);
        let tn_z = unpack_normal(textureSample(pbr_normal, pbr_sampler, uv_z, layer).rgb, flip_y, n_str);
        let wn_x = vec3<f32>(tn_x.z * n_geom.x, tn_x.x + n_geom.y, tn_x.y + n_geom.z);
        let wn_y = vec3<f32>(tn_y.x + n_geom.x, tn_y.z * n_geom.y, tn_y.y + n_geom.z);
        let wn_z = vec3<f32>(tn_z.x + n_geom.x, tn_z.y + n_geom.y, tn_z.z * n_geom.z);
        n = normalize(wn_x * blend.x + wn_y * blend.y + wn_z * blend.z);
    }

    let ndotv = clamp(dot(n, v), 0.0, 1.0);
    let transmission = clamp(pbr.transmission_params.x, 0.0, 1.0);
    let ior = max(pbr.transmission_params.y, 1.001);
    let coat = clamp(pbr.transmission_params.z, 0.0, 1.0);
    let coat_roughness = clamp(pbr.transmission_params.w, 0.02, 1.0);
    let fresnel = fresnel_dielectric(ndotv, 1.0 / ior);
    let f0_scalar = ((ior - 1.0) / (ior + 1.0)) * ((ior - 1.0) / (ior + 1.0));

    // Screen-space normal/IOR refraction offset (scaled down for thin-walled panes).
    let screen_uv = in.clip.xy / max(uniforms.viewport.xy, vec2<f32>(1.0));
    let clip_n = (uniforms.view_projection * vec4<f32>(n, 0.0)).xy;
    let cn_len = length(clip_n);
    let screen_n = select(vec2<f32>(0.0), clip_n / cn_len, cn_len > 1.0e-5);
    let refract_strength = (ior - 1.0) * select(0.055, 0.012, thin_walled) * sqrt(max(1.0 - ndotv * ndotv, 0.0));
    let refract_uv = clamp(
        screen_uv + vec2<f32>(-screen_n.x, screen_n.y) * refract_strength,
        vec2<f32>(0.002),
        vec2<f32>(0.998),
    );

    // Roughness-driven mip LOD blur: smooth Glass stays crystal-clear (LOD 0), FrostedGlass/Acrylic blur smoothly.
    let max_lod = f32(max(textureNumLevels(opaque_mips), 1u) - 1u);
    let lod = clamp((roughness - 0.02) / 0.34, 0.0, 1.0) * max_lod;
    let bg = textureSampleLevel(opaque_mips, opaque_sampler, refract_uv, lod);

    // Beer-Lambert edge/volumetric absorption tinting.
    let atten_col = clamp(pbr.attenuation.rgb, vec3<f32>(1.0e-4), vec3<f32>(1.0));
    let atten_dist = max(pbr.attenuation.w, 1.0);
    let sigma_a = -log(atten_col) / atten_dist;
    let edge_factor = mix(1.0, 2.8, pow(1.0 - ndotv, 1.8));
    let optical_mm = select(10.0, 1.5, thin_walled) * edge_factor;
    let beer = exp(-sigma_a * optical_mm);

    // Dielectric Fresnel reflection + HDRI specular + optional clearcoat.
    let shadow = shadow_visibility(in.world_pos, n);
    let env_refl = radiance(reflect(-v, n), roughness);
    let key_spec = 2.20 * key_specular(n, v, roughness, vec3<f32>(max(f0_scalar, 0.05)), 0.035) * shadow;
    let coat_f = fresnel_dielectric(ndotv, 1.0 / 1.5);
    let coat_refl = coat * (
        coat_f * radiance(reflect(-v, n), coat_roughness) * 1.85
        + 3.20 * key_specular(n, v, coat_roughness, vec3<f32>(0.10), 0.04) * shadow
    );
    let bounce = mix(vec3<f32>(0.76), radiance(n, 1.0), 0.55);
    let diffuse_part = (1.0 - transmission) * (1.0 - fresnel) * base * bounce;

    // Refracted background: sample blurred opaque scene where present (bg.a), and fall back to
    // the refracted studio HDRI environment where the background is empty canvas (bg.a < 1.0).
    let env_refract_dir = refract(-v, n, 1.0 / ior);
    let safe_refract_dir = select(
        reflect(-v, n),
        normalize(env_refract_dir),
        dot(env_refract_dir, env_refract_dir) > 1.0e-5,
    );
    let env_trans_hdr = radiance(safe_refract_dir, roughness) * 0.58;
    let e_high = max(env_trans_hdr - 0.65, vec3<f32>(0.0));
    let env_trans = min(env_trans_hdr, vec3<f32>(0.65)) + e_high / (1.0 + e_high / 0.35);
    let bg_cov = clamp(bg.a, 0.0, 1.0);
    let bg_straight = select(vec3<f32>(0.0), bg.rgb / max(bg_cov, 1.0e-4), bg_cov > 1.0e-4);
    let bg_rgb = mix(env_trans, bg_straight, bg_cov);

    let surface_hdr = diffuse_part + fresnel * env_refl + key_spec + coat_refl;
    let s_high = max(surface_hdr - 0.65, vec3<f32>(0.0));
    let surface_ld = min(surface_hdr, vec3<f32>(0.65)) + s_high / (1.0 + s_high / 0.35);

    let trans_weight = transmission * (1.0 - fresnel);
    let transmitted = bg_rgb * beer * trans_weight;
    let out_rgb = clamp(transmitted + surface_ld, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(out_rgb, 1.0);
}

@fragment
fn fs_transmissive(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    return shade_transmissive(in, in.normal);
}

@fragment
fn fs_transmissive_section(in: Out, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let n = select(-in.normal, in.normal, front_facing);
    return shade_transmissive(in, n);
}

@fragment
fn fs_surface(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    return exterior(in);
}

@fragment
fn fs_surface_section(in: Out, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    if (front_facing) {
        return exterior(in);
    } else {
        let n = -normalize(in.normal);
        let l = normalize(uniforms.light.xyz);
        let towards = dot(n, l) * 0.5 + 0.5;
        let base = vec3<f32>(0.36, 0.43, 0.54);
        let shade = base * (0.50 + 0.35 * towards);
        return vec4<f32>(shade, 1.0);
    }
}

@fragment
fn fs_section_stencil(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    return vec4<f32>(0.0);
}

struct CapOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) pitch: f32,
    @location(3) @interpolate(flat) entity_index: u32,
};

@vertex
fn vs_section_cap(in: In) -> CapOut {
    var out: CapOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_pos = in.position;
    out.pitch = in.side;
    out.entity_index = in.id;
    return out;
}

@fragment
fn fs_section_cap(in: CapOut) -> @location(0) vec4<f32> {
    let n = normalize(uniforms.clip_plane.xyz);
    // Exact pixel-space drafting hairline (~5.5 px pitch, ~1.1 px FWHM anti-aliased line)
    // alternating +/-45 deg per part so thin walls and multi-part assemblies read cleanly.
    let pitch_px = 5.5;
    let dir_sign = select(-1.0, 1.0, (in.entity_index & 1u) == 0u);
    let phase_px = f32((in.entity_index >> 1u) & 7u) * (pitch_px * 0.27);
    let coord_px = (in.clip.x + dir_sign * in.clip.y) * 0.70710678 + phase_px;
    let dist_px = abs(fract(coord_px / pitch_px + 0.5) - 0.5) * pitch_px;
    let hatch = 1.0 - smoothstep(0.15, 0.95, dist_px);

    let l_key = normalize(uniforms.light.xyz);
    let orient = 0.93 + 0.07 * (dot(n, l_key) * 0.5 + 0.5);

    // Unified material-matched cut cap: inherit `uniforms.material.rgb` for default unassigned
    // Clay parts (`slot == 0u`) and read per-entity PBR albedo when assigned (`slot > 0u`).
    let slot = entity_material_slot(in.entity_index);
    var base = uniforms.material.rgb;
    if (slot != 0u) {
        let mat = material_for_slot(slot);
        base = mat.base_color_roughness.rgb;
        if ((mat.layer_flags.y & 1u) != 0u) {
            let tex_rgb = textureSampleLevel(
                pbr_albedo,
                pbr_sampler,
                vec2<f32>(0.5, 0.5),
                i32(mat.layer_flags.x),
                0.0,
            ).rgb;
            base = base * tex_rgb;
        }
    }
    // Subtle per-part tonal separation (+/-6%) so adjacent parts with the same material stay distinct.
    let part_var = select(0.94, 1.06, (in.entity_index & 2u) == 0u);
    let fill_tint = clamp(base * 0.78 * part_var * orient, vec3<f32>(0.025), vec3<f32>(0.88));
    let lum = dot(fill_tint, vec3<f32>(0.2126, 0.7152, 0.0722));
    let stripe_tint = select(
        fill_tint * 0.68,
        fill_tint + vec3<f32>(0.09, 0.095, 0.105),
        lum < 0.16,
    );
    let colour = mix(fill_tint, stripe_tint, hatch);
    return vec4<f32>(colour, 1.0);
}

struct BackdropOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_backdrop(@builtin(vertex_index) i: u32) -> BackdropOut {
    let xy = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let pos = xy[i];
    var out: BackdropOut;
    out.clip = vec4<f32>(pos, 1.0, 1.0);
    out.uv = vec2<f32>(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return out;
}

@fragment
fn fs_studio_backdrop(in: BackdropOut) -> @location(0) vec4<f32> {
    let uv = clamp(in.uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let light_theme = (uniforms.studio_flags & 2u) != 0u;
    let center_d = length((uv - vec2<f32>(0.50, 0.44)) * vec2<f32>(1.25, 1.0));
    let spot = exp(-center_d * center_d * 2.6);
    let vignette = clamp(1.0 - 0.30 * dot(uv - vec2<f32>(0.5), uv - vec2<f32>(0.5)) * 2.4, 0.68, 1.0);
    if (light_theme) {
        let top = vec3<f32>(0.78, 0.81, 0.86);
        let horizon = vec3<f32>(0.90, 0.92, 0.95);
        let floor = vec3<f32>(0.74, 0.77, 0.82);
        let vertical = select(
            mix(top, horizon, smoothstep(0.0, 0.62, uv.y)),
            mix(horizon, floor, smoothstep(0.62, 1.0, uv.y)),
            uv.y > 0.62,
        );
        let col = (vertical + vec3<f32>(0.04, 0.04, 0.045) * spot) * mix(0.92, 1.0, vignette);
        return vec4<f32>(col, 1.0);
    }
    let top = vec3<f32>(0.015, 0.018, 0.025);
    let horizon = vec3<f32>(0.044, 0.050, 0.064);
    let floor = vec3<f32>(0.018, 0.021, 0.028);
    let vertical = select(
        mix(top, horizon, smoothstep(0.0, 0.64, uv.y)),
        mix(horizon, floor, smoothstep(0.64, 1.0, uv.y)),
        uv.y > 0.64,
    );
    let col = (vertical + vec3<f32>(0.024, 0.027, 0.035) * spot) * vignette;
    return vec4<f32>(col, 1.0);
}

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) inner: vec3<f32>,
    @location(2) world_pos: vec3<f32>,
};

@vertex
fn vs_shadow(in: In) -> ShadowOut {
    var out: ShadowOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.uv = in.normal.xy;
    out.inner = in.other;
    out.world_pos = in.position;
    return out;
}

// Fast 3x3 Gaussian-weighted PCF kernel tuned for silky studio penumbras on the ground catcher.
fn ground_shadow_pcf(world_pos: vec3<f32>, ground_n: vec3<f32>) -> f32 {
    if (uniforms.shadow_enabled == 0u) {
        return 1.0;
    }
    let l = normalize(uniforms.light.xyz);
    let nl = max(dot(ground_n, l), 0.0);
    if (nl <= 0.001) {
        return 1.0;
    }
    let clip = uniforms.light_view_projection * vec4<f32>(world_pos, 1.0);
    let ndc = clip.xyz / max(clip.w, 1e-5);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    let dims = vec2<f32>(textureDimensions(shadow_map));
    let texel = 1.0 / max(dims, vec2<f32>(1.0));
    let bias = max(0.0022 * (1.0 - nl), 0.0008);
    let cmp_z = clamp(ndc.z - bias, 0.0, 1.0);
    var vis = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        let wy = select(1.0, 2.0, dy == 0);
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let wx = select(1.0, 2.0, dx == 0);
            let off = vec2<f32>(f32(dx), f32(dy)) * texel * 3.0;
            vis += (wx * wy) * textureSampleCompare(shadow_map, shadow_sampler, uv + off, cmp_z);
        }
    }
    return vis / 16.0;
}

@fragment
fn fs_ground_shadow(in: ShadowOut) -> @location(0) vec4<f32> {
    if ((uniforms.studio_flags & 1u) != 0u) {
        let radius = length(in.uv);
        if (radius >= 1.0) {
            discard;
        }
        let is_light = (uniforms.studio_flags & 2u) != 0u;
        let edge_fade = 1.0 - smoothstep(0.32, 0.92, radius);
        let ground_n = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), in.inner.z > 0.5);
        let pcf_occ = 1.0 - ground_shadow_pcf(in.world_pos, ground_n);
        let contact_r = length(in.uv / max(in.inner.xy, vec2<f32>(0.22)));
        let contact_ao = 1.0 - smoothstep(0.15, 1.25, contact_r);
        let contact_soft = contact_ao * contact_ao;
        let alpha = select(
            clamp((0.15 * pcf_occ + 0.18 * contact_soft) * edge_fade, 0.0, 0.28),
            clamp((0.08 * pcf_occ + 0.11 * contact_soft) * edge_fade, 0.0, 0.14),
            is_light,
        );
        if (alpha <= 1.0e-4) {
            discard;
        }
        let tint = select(vec3<f32>(0.008, 0.009, 0.011), vec3<f32>(0.03, 0.03, 0.035), is_light);
        return vec4<f32>(tint, alpha);
    }
    if (in.inner.z > 0.5) {
        // The transparent viewport is composited over the shell's dot grid.
        // Leave the grid visible through the penumbra, including through holes.
        let radius = length(in.uv);
        if (radius >= 1.0) { discard; }
        let alpha = 0.29 * (1.0 - radius);
        return vec4<f32>(0.004, 0.005, 0.006, alpha);
    }
    let a = abs(in.uv);
    let d_contact = pow(pow(a.x, 2.4) + pow(a.y, 2.4), 1.0 / 2.4);
    let inner = clamp(min(in.inner.x, in.inner.y) * 0.35, 0.10, 0.45);
    let contact_fade = 1.0 - smoothstep(inner, 0.94, d_contact);
    // Subtle directional key-light penumbra shifted opposite the upper-right studio key (+X, +Z).
    let dir_uv = in.uv + vec2<f32>(0.14, 0.08);
    let d_dir = length(dir_uv * vec2<f32>(1.14, 1.16));
    let penumbra = 1.0 - smoothstep(0.14, 0.96, d_dir);
    let fade = clamp(contact_fade * contact_fade * 0.68 + penumbra * penumbra * 0.32, 0.0, 1.0);
    let alpha = 0.22 * fade;
    if (alpha <= 1.0e-4) {
        discard;
    }
    let shadow = vec3<f32>(0.002, 0.0025, 0.0035);
    return vec4<f32>(shadow, alpha);
}

struct GizmoIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

struct GizmoOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

@vertex
fn vs_gizmo(in: GizmoIn) -> GizmoOut {
    var out: GizmoOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_pos = in.position;
    out.colour = in.colour;
    return out;
}

fn shade_gizmo(n: vec3<f32>, world_pos: vec3<f32>, base: vec3<f32>) -> vec3<f32> {
    let l_key = normalize(uniforms.light.xyz);
    let l_fill = normalize(vec3<f32>(-0.60, -0.35, -0.72));
    let k_diff = dot(n, l_key) * 0.5 + 0.5;
    let f_diff = dot(n, l_fill) * 0.5 + 0.5;
    let v = view_dir(world_pos);
    let h = normalize(l_key + v);
    let spec = pow(max(dot(n, h), 0.0), 40.0) * 0.32;
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * 0.14;
    return base * (0.34 + 0.52 * k_diff + 0.14 * f_diff) + vec3<f32>(spec + rim * 0.45);
}

@fragment
fn fs_gizmo_xray(in: GizmoOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let lit = shade_gizmo(n, in.world_pos, in.colour.rgb);
    return vec4<f32>(lit, in.colour.a * 0.28);
}

@fragment
fn fs_gizmo_solid(in: GizmoOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let lit = shade_gizmo(n, in.world_pos, in.colour.rgb);
    return vec4<f32>(lit, in.colour.a);
}

@fragment
fn fs_gizmo_sweep(in: GizmoOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.colour.rgb, in.colour.a * 0.24);
}

@fragment
fn fs_ghost_preview(in: GizmoOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let v = view_dir(in.world_pos);
    var n = normalize(in.normal);
    if (dot(n, v) < 0.0) {
        n = -n;
    }
    let l_key = normalize(uniforms.light.xyz);
    let diff = dot(n, l_key) * 0.5 + 0.5;
    let fresnel = pow(1.0 - max(dot(n, v), 0.0), 2.2);
    let lit = in.colour.rgb * (0.52 + 0.48 * diff) + in.colour.rgb * (0.28 * fresnel);
    let alpha = clamp(in.colour.a + 0.16 * fresnel, 0.0, 0.85);
    return vec4<f32>(lit, alpha);
}

@fragment
fn fs_stress_heatmap(in: GizmoOut) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let v = view_dir(in.world_pos);
    var n = normalize(in.normal);
    if (dot(n, v) < 0.0) {
        n = -n;
    }
    let l_key = normalize(uniforms.light.xyz);
    let diff = dot(n, l_key) * 0.45 + 0.55;
    let lit = in.colour.rgb * (0.38 + 0.62 * diff);
    return vec4<f32>(lit, in.colour.a);
}
