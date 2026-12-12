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
    camera_pos: vec4<f32>,
    material_albedo: vec4<f32>,
    material_params: vec4<f32>,
    material_extra: vec4<f32>,
    highlight_count: u32,
    studio_z: f32,
    pad1: u32,
    pad2: u32,
    highlights: array<Highlight, 64u>,
};
@group(0) @binding(0) var<uniform> uniforms: Uniforms;

fn clipped(world_pos: vec3<f32>) -> bool {
    return dot(world_pos, uniforms.clip_plane.xyz) + uniforms.clip_plane.w > 0.0;
}

fn view_dir(world_pos: vec3<f32>) -> vec3<f32> {
    if (uniforms.camera_pos.w > 0.5) {
        let to_eye = uniforms.camera_pos.xyz - world_pos;
        let len_sq = dot(to_eye, to_eye);
        if (len_sq > 1.0e-8) {
            return to_eye * inverseSqrt(len_sq);
        }
    }
    return normalize(vec3<f32>(0.57735, 0.57735, 0.57735));
}

fn shade_studio(n: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let l_key = normalize(uniforms.light.xyz);
    let l_fill = normalize(vec3<f32>(-0.62, -0.28, -0.73));
    let l_rim = normalize(vec3<f32>(-0.48, 0.58, -0.66));

    // Wrapped studio key/fill/rim diffuse terms so curved fillets and spheres grade smoothly.
    let ndl_key = dot(n, l_key);
    let k_diff = clamp((ndl_key + 0.62) / 1.62, 0.0, 1.0);
    let k_soft = k_diff * k_diff * (3.0 - 2.0 * k_diff) * 0.30 + k_diff * 0.70;
    let f_diff = dot(n, l_fill) * 0.5 + 0.5;
    let r_diff = pow(max(dot(n, l_rim) * 0.5 + 0.5, 0.0), 1.35);

    // Two-tone hemisphere sky/ground irradiance ambient.
    let hemi = 0.5 + 0.5 * n.y;
    let sky_col = vec3<f32>(1.00, 1.02, 1.06);
    let ground_col = vec3<f32>(0.64, 0.66, 0.70);
    let hemi_irrad = mix(ground_col, sky_col, hemi);

    let key_col = vec3<f32>(1.03, 1.00, 0.96);
    let fill_col = vec3<f32>(0.86, 0.93, 1.04);
    let rim_col = vec3<f32>(0.93, 0.97, 1.05);

    let base = uniforms.material_albedo.rgb;
    let amb = uniforms.material_albedo.a;
    let spec_k = uniforms.material_params.x;
    let shininess = uniforms.material_params.y;
    let fres_k = uniforms.material_params.z;
    let key_w = uniforms.material_params.w;
    let metalness = uniforms.material_extra.x;
    let rim_w = uniforms.material_extra.y;
    let broad_spec_k = uniforms.material_extra.z;
    let broad_shininess = uniforms.material_extra.w;

    let rem = max(1.0 - amb - key_w - rim_w, 0.0);
    let fill_w = rem * 0.56;
    let hemi_w = rem * 0.44;

    let v = view_dir(world_pos);
    let ndv = max(dot(n, v), 0.0);
    let h_key = normalize(l_key + v);
    let h_rim = normalize(l_rim + v);

    // Material-tuned dual specular lobes (crisp primary + broad satin sheen) and rim highlight.
    let spec_primary = pow(max(dot(n, h_key), 0.0), shininess) * spec_k;
    let spec_broad = pow(max(dot(n, h_key), 0.0), broad_shininess) * broad_spec_k;
    let spec_rim = pow(max(dot(n, h_rim), 0.0), max(shininess * 0.45, 8.0)) * (spec_k * 0.22);

    let metal_tint = mix(vec3<f32>(1.0), clamp(base * 1.18, vec3<f32>(0.0), vec3<f32>(1.0)), metalness);
    let spec_total = (spec_primary + spec_broad) * key_col * metal_tint + spec_rim * rim_col * metal_tint;

    // Physically plausible Fresnel grazing rim gated by studio key + rim wrap.
    let fres_curve = pow(1.0 - ndv, 3.2);
    let fres_gate = 0.28 + 0.42 * k_soft + 0.30 * r_diff;
    let fres_tint = mix(fill_col, mix(fill_col, base * 1.25, 0.55), metalness);
    let fres = fres_curve * fres_k * fres_gate * fres_tint;

    let diffuse_scale = 1.0 - 0.34 * metalness;
    let diffuse = base * diffuse_scale
        * (vec3<f32>(amb)
            + key_w * k_soft * key_col
            + fill_w * f_diff * fill_col
            + rim_w * r_diff * rim_col
            + hemi_w * hemi_irrad);
    return diffuse + spec_total + fres;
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
    if (colour.a > 0.95 && uniforms.material_extra.x > 0.6) {
        // The selected wall reflects the same strip as the body. Keep its warm
        // fill visible even where the cylindrical surface faces away from the key.
        let base = satin(normalize(in.normal), in.world_pos, colour.rgb * vec3<f32>(1., 0.68, 0.9));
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
    @location(0) id: u32,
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

// Satin finish shared with the workbench study. A broad reflected strip
// follows the surface under orbit. Grain remains attached to world space.
fn satin(n: vec3<f32>, p: vec3<f32>, tint: vec3<f32>) -> vec3<f32> {
    let eye = view_dir(p);
    let r = reflect(-eye,n);
    let band = dot(p + vec3<f32>(0., 0., uniforms.studio_z),vec3<f32>(0.035,0.024,0.008))+0.7*r.x+0.16*r.y;
    let strip = exp(-4.84*(band+0.17)*(band+0.17));
    let diffuse = 0.19+0.40*max(0.0,dot(n,normalize(vec3<f32>(-0.6,-0.3,1.0))))+0.14*n.z+0.09*n.x;
    let sheen = 0.13*sin(5.0*r.x)+0.05*cos(r.z*10.0)+0.42*strip+0.11*smoothstep(0.55,0.9,abs(band));
    let grain = fract(sin(dot(floor(vec2<f32>(p.x*0.46,(p.y+p.z)*42.0)),vec2<f32>(12.9898,78.233)))*43758.545);
    let rim = pow(max(0.0,1.0-abs(dot(eye,n))),5.0)*0.105;
    let glint = pow(max(0.0,dot(r,normalize(vec3<f32>(-0.5,-0.6,0.6)))),26.0)*0.24;
    return tint * max(0.095,diffuse+sheen+(grain-0.5)*0.008)*vec3<f32>(0.96,0.985,1.04)+vec3<f32>(rim+glint);
}

@fragment
fn fs_surface(in: Out) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    let n = normalize(in.normal);
    if (any(in.tint > vec3<f32>(0.0))) {
        return vec4<f32>(satin(n,in.world_pos,in.tint),1.0);
    }
    if (uniforms.material_extra.x > 0.6) {
        return vec4<f32>(satin(n,in.world_pos,uniforms.material_albedo.rgb),1.0);
    }
    let shade = shade_studio(n, in.world_pos);
    return vec4<f32>(shade, 1.0);
}

@fragment
fn fs_surface_section(in: Out, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (clipped(in.world_pos)) {
        discard;
    }
    var n = normalize(in.normal);
    if (!front_facing) {
        n = -n;
    }
    if (front_facing) {
        let shade = shade_studio(n, in.world_pos);
        return vec4<f32>(shade, 1.0);
    } else {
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
};

@vertex
fn vs_section_cap(in: In) -> CapOut {
    var out: CapOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_pos = in.position;
    out.pitch = in.side;
    return out;
}

@fragment
fn fs_section_cap(in: CapOut) -> @location(0) vec4<f32> {
    let n = normalize(uniforms.clip_plane.xyz);
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.x) < 0.9);
    let u = normalize(cross(n, helper));
    let v = cross(n, u);
    let pitch = max(in.pitch, 0.05);
    let diag = (dot(in.world_pos, u) + dot(in.world_pos, v)) / pitch;
    let fw = max(fwidth(diag), 1.0e-4);
    let dist = abs(fract(diag + 0.5) - 0.5);
    let stripe_half = 0.085;
    let stripe = 1.0 - smoothstep(stripe_half - fw, stripe_half + fw, dist);
    let aa_fade = 1.0 - smoothstep(0.25, 0.45, fw);
    let hatch = stripe * aa_fade;

    let l_key = normalize(uniforms.light.xyz);
    let orient = 0.88 + 0.12 * (dot(n, l_key) * 0.5 + 0.5);
    let fill_tint = vec3<f32>(0.29, 0.35, 0.43) * orient;
    let stripe_tint = vec3<f32>(0.10, 0.13, 0.18) * orient;
    let colour = mix(fill_tint, stripe_tint, hatch);
    return vec4<f32>(colour, 1.0);
}

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) inner: vec3<f32>,
};

@vertex
fn vs_shadow(in: In) -> ShadowOut {
    var out: ShadowOut;
    out.clip = uniforms.view_projection * vec4<f32>(in.position, 1.0);
    out.uv = in.normal.xy;
    out.inner = in.other;
    return out;
}

@fragment
fn fs_ground_shadow(in: ShadowOut) -> @location(0) vec4<f32> {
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
