// Rasterized primary G-buffer for Studio RT hybrid first-bounce tracing.
//
// Renders the exact same `GpuTri` storage triangles as `pathtrace.wgsl` using the exact same
// `PtUniforms` camera basis, so rasterized world positions/normals match primary ray hits
// pixel-for-pixel for both perspective and orthographic cameras.

struct PtUniforms {
    cam_eye: vec4<f32>,
    cam_forward: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    background: vec4<f32>,
    ground_info: vec4<f32>,
    scene_center: vec4<f32>,
    clip_plane: vec4<f32>,
    dims: vec4<u32>,
    batch_info: vec4<u32>,
    prev_view_proj: mat4x4<f32>,
    prev_cam_eye: vec4<f32>,
    prev_cam_forward: vec4<f32>,
};

struct GpuTriGeom {
    v0: vec3<f32>,
    _pad0: u32,
    e1: vec3<f32>,
    _pad1: u32,
    e2: vec3<f32>,
    _pad2: u32,
};

struct GpuTriShade {
    n0: vec3<f32>,
    material_index: u32,
    n1: vec3<f32>,
    body_id: u32,
    n2: vec3<f32>,
    _pad2: u32,
};

struct GpuInstance {
    tri_offset: u32,
    tri_count: u32,
    material_index: u32,
    body_id: u32,
    model_row0: vec4<f32>,
    model_row1: vec4<f32>,
    model_row2: vec4<f32>,
    cur_to_prev_row0: vec4<f32>,
    cur_to_prev_row1: vec4<f32>,
    cur_to_prev_row2: vec4<f32>,
};

@group(0) @binding(0) var<uniform> pt: PtUniforms;
@group(0) @binding(1) var<storage, read> tri_geom: array<GpuTriGeom>;
@group(0) @binding(2) var<storage, read> tri_shade: array<GpuTriShade>;
@group(0) @binding(3) var<storage, read> instances: array<GpuInstance>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) smooth_n: vec3<f32>,
    @location(2) @interpolate(flat) geom_n: vec3<f32>,
    @location(3) @interpolate(flat) material_index: u32,
    @location(4) @interpolate(flat) body_id: u32,
};

fn camera_clip(world_pos: vec3<f32>) -> vec4<f32> {
    let rel = world_pos - pt.cam_eye.xyz;
    let near = max(pt.ground_info.z * 1.0e-4, 1.0e-3);
    let far = max(pt.ground_info.z * 200.0, 1000.0);
    if pt.cam_eye.w < 0.5 {
        let z = dot(rel, pt.cam_forward.xyz);
        let x = dot(rel, pt.cam_right.xyz) / (pt.cam_forward.w * pt.cam_right.w);
        let y = dot(rel, pt.cam_up.xyz) / pt.cam_forward.w;
        // Standard affine perspective depth mapping z in [near, far] -> z_ndc in [0, 1].
        let z_clip = (far / (far - near)) * (z - near);
        return vec4<f32>(x, y, z_clip, z);
    }
    let z = dot(rel, pt.cam_forward.xyz);
    let x = dot(rel, pt.cam_right.xyz) / pt.cam_right.w;
    let y = dot(rel, pt.cam_up.xyz) / pt.cam_forward.w;
    let z_ndc = clamp((z - near) / (far - near), 0.0, 1.0);
    return vec4<f32>(x, y, z_ndc, 1.0);
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VsOut {
    let tri_index = vertex_index / 3u;
    var out: VsOut;
    if tri_index >= pt.dims.w {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.world_pos = vec3<f32>(0.0);
        out.smooth_n = vec3<f32>(0.0, 1.0, 0.0);
        out.geom_n = vec3<f32>(0.0, 1.0, 0.0);
        out.material_index = 0u;
        out.body_id = 0u;
        return out;
    }
    let geom = tri_geom[tri_index];
    let shade = tri_shade[tri_index];
    let corner = vertex_index % 3u;
    var world_pos = geom.v0;
    var smooth_n = shade.n0;
    if corner == 1u {
        world_pos = geom.v0 + geom.e1;
        smooth_n = shade.n1;
    } else if corner == 2u {
        world_pos = geom.v0 + geom.e2;
        smooth_n = shade.n2;
    }
    out.clip_pos = camera_clip(world_pos);
    out.world_pos = world_pos;
    out.smooth_n = smooth_n;
    out.geom_n = normalize(cross(geom.e1, geom.e2));
    out.material_index = shade.material_index;
    out.body_id = shade.body_id;
    return out;
}

@vertex
fn vs_main_instanced(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VsOut {
    var out: VsOut;
    if instance_index >= arrayLength(&instances) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.world_pos = vec3<f32>(0.0);
        out.smooth_n = vec3<f32>(0.0, 1.0, 0.0);
        out.geom_n = vec3<f32>(0.0, 1.0, 0.0);
        out.material_index = 0u;
        out.body_id = 0u;
        return out;
    }
    let inst = instances[instance_index];
    let local_tri = vertex_index / 3u;
    if local_tri >= inst.tri_count {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.world_pos = vec3<f32>(0.0);
        out.smooth_n = vec3<f32>(0.0, 1.0, 0.0);
        out.geom_n = vec3<f32>(0.0, 1.0, 0.0);
        out.material_index = 0u;
        out.body_id = 0u;
        return out;
    }
    let tri_index = inst.tri_offset + local_tri;
    let geom = tri_geom[tri_index];
    let shade = tri_shade[tri_index];
    let corner = vertex_index % 3u;
    var local_pos = geom.v0;
    var local_n = shade.n0;
    if corner == 1u {
        local_pos = geom.v0 + geom.e1;
        local_n = shade.n1;
    } else if corner == 2u {
        local_pos = geom.v0 + geom.e2;
        local_n = shade.n2;
    }
    let p4 = vec4<f32>(local_pos, 1.0);
    let world_pos = vec3<f32>(
        dot(inst.model_row0, p4),
        dot(inst.model_row1, p4),
        dot(inst.model_row2, p4),
    );
    let gn_local = normalize(cross(geom.e1, geom.e2));
    let smooth_n = vec3<f32>(
        dot(inst.model_row0.xyz, local_n),
        dot(inst.model_row1.xyz, local_n),
        dot(inst.model_row2.xyz, local_n),
    );
    let geom_n = vec3<f32>(
        dot(inst.model_row0.xyz, gn_local),
        dot(inst.model_row1.xyz, gn_local),
        dot(inst.model_row2.xyz, gn_local),
    );
    out.clip_pos = camera_clip(world_pos);
    out.world_pos = world_pos;
    out.smooth_n = smooth_n;
    out.geom_n = geom_n;
    out.material_index = inst.material_index;
    out.body_id = inst.body_id;
    return out;
}

fn is_clipped(p: vec3<f32>) -> bool {
    let cp = pt.clip_plane;
    let clip_active = dot(cp.xyz, cp.xyz) > 1.0e-8;
    return clip_active && (dot(cp.xyz, p) + cp.w < 0.0);
}

struct FsMainOut {
    @location(0) pos_t: vec4<f32>,
    @location(1) norm_mat: vec4<f32>,
};

struct FsGeomOut {
    @location(0) geom_n: vec4<f32>,
};

@fragment
fn fs_main(in: VsOut) -> FsMainOut {
    if is_clipped(in.world_pos) {
        discard;
    }
    let rel = in.world_pos - pt.cam_eye.xyz;
    // Match `trace_main` primary-ray path parameter: Euclidean for perspective, forward depth
    // (the orthographic ray parameter) for orthographic cameras.
    let ray_t = select(length(rel), dot(rel, pt.cam_forward.xyz), pt.cam_eye.w >= 0.5);
    let nl = length(in.smooth_n);
    let smooth_n = select(vec3<f32>(0.0, 1.0, 0.0), in.smooth_n / nl, nl > 1.0e-8);
    var out: FsMainOut;
    out.pos_t = vec4<f32>(in.world_pos, ray_t);
    out.norm_mat = vec4<f32>(smooth_n, f32(in.material_index));
    return out;
}

@fragment
fn fs_geom(in: VsOut) -> FsGeomOut {
    if is_clipped(in.world_pos) {
        discard;
    }
    let gl = length(in.geom_n);
    let geom_n = select(vec3<f32>(0.0, 1.0, 0.0), in.geom_n / gl, gl > 1.0e-8);
    var out: FsGeomOut;
    out.geom_n = vec4<f32>(geom_n, f32(in.body_id));
    return out;
}
