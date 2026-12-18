@group(0) @binding(0) var source: texture_2d<f32>;

// Read Depth32Float as unfiltered floats. GLSL cannot translate a depth
// textureLoad, and a comparison sampler would discard the depth difference.
@group(0) @binding(1) var depth: texture_2d<f32>;

// Prefix of the scene uniforms.
struct Frame {
    matrix: mat4x4<f32>,
    light: vec4<f32>,
    edge_colour: vec4<f32>,
    viewport: vec4<f32>,
};
@group(0) @binding(2) var<uniform> frame: Frame;

fn shaded(p: vec2<i32>) -> vec4<f32> {
    let c = textureLoad(source, p, 0);
    let radius = frame.viewport.w;
    if radius <= 0. || c.a < 1. { return c; }
    let z = textureLoad(depth, p, 0).x;
    if z >= 1. { return c; }

    // Express a local depth difference in pixels. Dividing the projected
    // vertical scale by dz/distance cancels clip w for either projection.
    let rows = transpose(frame.matrix);
    let scale = 0.5 * frame.viewport.y * length(rows[1].xyz)
        / max(length(rows[2].xyz - z * rows[3].xyz), 1e-8);
    // Two-ring golden-angle opposed pairs (all radii >= 0.25 to avoid 1px triangle-seam noise)
    // capture both tight contact crevices and broader concave occlusion smoothly.
    let offsets = array(
        vec2(0.26, 0.00), vec2(-0.14, 0.24), vec2(-0.14, -0.24), vec2(0.22, 0.30),
        vec2(-0.34, 0.14), vec2(0.14, -0.36), vec2(0.40, -0.18), vec2(-0.30, -0.38),
        vec2(0.08, 0.50), vec2(0.52, 0.24), vec2(-0.54, 0.22), vec2(0.26, -0.56),
        vec2(-0.42, 0.58), vec2(0.68, -0.26), vec2(-0.70, -0.24), vec2(0.30, 0.76),
    );
    var blocked = 0.;
    for (var i = 0; i < 16; i++) {
        let d = vec2<i32>(round(radius * offsets[i]));
        let extent = vec2<i32>(frame.viewport.xy);
        if any(p < abs(d)) || any(p + abs(d) >= extent) { continue; }
        let pair = vec2(textureLoad(depth, p + d, 0).x, textureLoad(depth, p - d, 0).x);
        if any(pair >= vec2(1.)) { continue; }
        // Opposed samples cancel the slope of a flat face. Fade out
        // unrelated layers of the assembly at large depth discontinuities.
        let rise = (z - pair) * scale;
        let local = 1. - smoothstep(radius, 2.0 * radius, max(abs(rise.x), abs(rise.y)));
        let slope = (rise.x + rise.y) / max(length(vec2<f32>(d)), 1.);
        blocked += local * smoothstep(0.08, 0.95, slope);
    }
    let ao = 1. - 0.30 * (blocked / 16.0);
    return vec4(c.rgb * ao, c.a);
}

@vertex
fn triangle(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let xy = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
    return vec4(xy[i], 0., 1.);
}

// The capture texture applies the sRGB transfer function on store. The PNG exporter
// decodes these samples and composites the premultiplied light over its requested ground.
@fragment
fn capture(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return shaded(vec2<i32>(p.xy));
}

@fragment
fn display(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let c = shaded(vec2<i32>(p.xy));
    if c.a <= 0. { return vec4(0.); }
    let straight = clamp(c.rgb / c.a, vec3(0.), vec3(1.));
    let srgb = select(1.055 * pow(straight, vec3(1. / 2.4)) - 0.055,
                      straight * 12.92, straight <= vec3(0.0031308));
    return vec4(srgb * c.a, c.a);
}
