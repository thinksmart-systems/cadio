// Shared by hardware traversal, software traversal and raw reference integration.
// Hardware sRGB conversion applies only to the albedo array.
@group(0) @binding(24) var albedo_map: texture_2d_array<f32>;
@group(0) @binding(25) var normal_map: texture_2d_array<f32>;
@group(0) @binding(26) var channel_map: texture_2d_array<f32>;
@group(0) @binding(27) var finish_sampler: sampler;

struct Plane {
    color: vec3<f32>,
    roughness: f32,
    slope: vec2<f32>,
}

fn read_plane(uv: vec2<f32>, mat: GpuMaterial, lod: f32) -> Plane {
    let layer = i32(mat.maps.x);
    let c = textureSampleLevel(albedo_map, finish_sampler, uv, layer, lod).rgb;
    let r = textureSampleLevel(channel_map, finish_sampler, uv, layer, lod).r;
    let v = textureSampleLevel(normal_map, finish_sampler, uv, layer, lod).xyz * 2.0 - 1.0;
    let slope = v.xy * vec2<f32>(1.0, mat.maps.w) * mat.maps.z / max(v.z, 0.25);
    return Plane(c, r, slope);
}

fn mapped_finish(p: vec3<f32>, n: vec3<f32>, mat: GpuMaterial, footprint: f32) -> MicroSurface {
    let uv = p * mat.maps.y;
    let texels = footprint * mat.maps.y * f32(textureDimensions(albedo_map, 0).x);
    let lod = max(log2(max(texels, 1.0)), 0.0);
    let signs = select(vec3<f32>(-1.0), vec3<f32>(1.0), n >= vec3<f32>(0.0));
    let x = read_plane(vec2<f32>(uv.y * signs.x, uv.z), mat, lod);
    let y = read_plane(vec2<f32>(uv.z * signs.y, uv.x), mat, lod);
    let z = read_plane(vec2<f32>(uv.x * signs.z, uv.y), mat, lod);
    let weights = n * n * n * n;
    let w = weights / dot(weights, vec3<f32>(1.0));
    let delta = w.x * vec3<f32>(0.0, x.slope.x * signs.x, x.slope.y)
              + w.y * vec3<f32>(y.slope.y, 0.0, y.slope.x * signs.y)
              + w.z * vec3<f32>(z.slope.x * signs.z, z.slope.y, 0.0);
    let color = mat.base_color * (w.x * x.color + w.y * y.color + w.z * z.color);
    let rough = mat.roughness * dot(w, vec3<f32>(x.roughness, y.roughness, z.roughness));
    return MicroSurface(color, clamp(rough, 0.015, 1.0), normalize(n + delta - n * dot(n, delta)));
}

// On a Z-turned part the side grooves follow the same axial phase at every
// azimuth. End-face grooves follow radius. Blend only across rounded shoulders.
fn turned_finish(p: vec3f, n: vec3f, mat: GpuMaterial, footprint: f32) -> MicroSurface {
    let radius = length(p.xy);
    let side = sample_micro_plane(vec2f(0.0, p.z), 4, footprint);
    let cap = sample_micro_plane(vec2f(0.0, radius), 4, footprint);
    let w = n.z * n.z;
    let slope = vec3f(p.xy * cap.bump_v * w / max(radius, 1e-6), side.bump_v * (1.0 - w));
    return MicroSurface(clamp(mat.base_color * mix(side.albedo_mul, cap.albedo_mul, w), vec3f(0.005), vec3f(0.99)),
        clamp(mat.roughness + mix(side.rough_delta, cap.rough_delta, w), 0.04, 1.0), normalize(n + slope));
}

// The VNDF, masking term and MIS density all use the same ellipse. Private state
// belongs to this invocation only and is reset at every hit, including smooth hits.
var<private> grain: vec3<f32>;

fn evaluate_finish(world: vec3f, n: vec3f, geom: vec3f, wo: vec3f, mat: GpuMaterial,
                   path_len: f32, model: mat3x4<f32>) -> MicroSurface {
    grain = vec3<f32>(0.0);
    if mat.maps.x < 0.0 && mat.surface_kind == 0.0 { return MicroSurface(mat.base_color, mat.roughness, n); }
    // Rigid placement stores rows. These columns are the inverse rotation.
    let r = mat3x3<f32>(model[0].xyz, model[1].xyz, model[2].xyz);
    let p = r * (world - vec3<f32>(model[0].w, model[1].w, model[2].w));
    let local_n = r * n;
    let mm = mat.emission_mm.w;
    let footprint = pixel_footprint(path_len) / max(dot(n, wo), 0.1);
    var s: MicroSurface;
    if mat.maps.x >= 0.0 {
        s = mapped_finish(p, local_n, mat, footprint);
    } else if mat.surface_kind == 4.0 {
        s = turned_finish(p * mm, local_n, mat, footprint * mm);
    } else {
        s = eval_micro_surface(p * mm, local_n, r * geom, mat, footprint * mm);
    }
    s.normal = normalize(transpose(r) * s.normal);
    if dot(s.normal, geom) < 0.05 || dot(s.normal, wo) <= 0.0 { s.normal = n; }
    if mat.surface_kind == 1.0 || mat.surface_kind == 4.0 {
        var axis = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(local_n.x) > 0.8);
        if mat.surface_kind == 4.0 { axis = vec3<f32>(-p.y, p.x, 0.0); }
        let tangent = transpose(r) * axis;
        let along = tangent - s.normal * dot(tangent, s.normal);
        if dot(along, along) > 1e-10 { grain = normalize(along); }
    }
    return s;
}

fn slope_frame(n: vec3<f32>) -> mat3x3<f32> {
    if dot(grain, grain) < 0.5 { return build_onb(n); }
    return mat3x3<f32>(grain, cross(n, grain), n);
}

fn slope_width(alpha: f32) -> vec2<f32> {
    return select(vec2<f32>(alpha), vec2<f32>(0.5, 2.0) * alpha, dot(grain, grain) > 0.5);
}

fn finish_density(n: vec3<f32>, h: vec3<f32>, alpha: f32) -> f32 {
    if dot(grain, grain) < 0.5 { return ggx_d(dot(n, h), alpha); }
    let width = slope_width(alpha);
    let q = (transpose(slope_frame(n)) * h) / vec3<f32>(width, 1.0);
    let d = dot(q, q);
    return INV_PI / (width.x * width.y * d * d);
}

fn finish_masking(n: vec3<f32>, v: vec3<f32>, alpha: f32) -> f32 {
    let cos_v = max(dot(n, v), 0.0);
    if dot(grain, grain) < 0.5 { return g1_smith_ggx(cos_v, alpha); }
    let q = (transpose(slope_frame(n)) * v) * vec3<f32>(slope_width(alpha), 1.0);
    return (2.0 * cos_v) / max(cos_v + length(q), 1e-6);
}

// Only roundoff projected onto the offset direction can move a ray across a wall.
fn local_epsilon(p: vec3f, axis: vec3f) -> f32 {
    return max(2.0 * T_MIN, dot(abs(p), abs(axis)) * 4.768372e-7);
}
