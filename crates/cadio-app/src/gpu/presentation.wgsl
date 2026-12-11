@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn triangle(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let xy = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
    return vec4(xy[i], 0., 1.);
}

// The capture texture applies the sRGB transfer function on store. The PNG exporter
// decodes these samples and composites the premultiplied light over its requested ground.
@fragment
fn capture(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(source, vec2<i32>(p.xy), 0);
}

@fragment
fn display(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(source, vec2<i32>(p.xy), 0);
    if c.a <= 0. { return vec4(0.); }
    let straight = clamp(c.rgb / c.a, vec3(0.), vec3(1.));
    let srgb = select(1.055 * pow(straight, vec3(1. / 2.4)) - 0.055,
                      straight * 12.92, straight <= vec3(0.0031308));
    return vec4(srgb * c.a, c.a);
}
