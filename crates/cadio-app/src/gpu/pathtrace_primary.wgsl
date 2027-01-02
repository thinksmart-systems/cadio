// Common camera, traversal and reconstruction geometry. A camera record contains
// no material or lighting: resolve it against the same immutable TLAS snapshot.
const NO_HIT: u32 = 0xffffffffu;
const FLOOR_HIT: u32 = 0xfffffffeu;
struct PrimaryHit {
    slot: u32, primitive: u32, t: f32, u: f32, v: f32,
};

struct CameraRay {
    origin: vec3f, dir: vec3f, uv: vec2f, rng: u32,
};

fn camera_ray(pixel: vec2u, sample_idx: u32) -> CameraRay {
    var rng = wang_hash(pixel.x + pixel.y * pt.dims.x + sample_idx * 1664525u + 1013904223u);
    let jx = rand01(&rng);
    let jy = rand01(&rng);
    let uv = (vec2f(pixel) + vec2f(jx, jy)) / vec2f(pt.dims.xy);
    let ndc = uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    let dx = pt.cam_right.xyz * (ndc.x * pt.cam_right.w);
    let dy = pt.cam_up.xyz * (ndc.y * pt.cam_forward.w);
    if pt.cam_eye.w >= 0.5 {
        return CameraRay(pt.cam_eye.xyz + dx + dy, normalize(pt.cam_forward.xyz), uv, rng);
    }
    let dir = normalize(pt.cam_forward.xyz + dx * pt.cam_forward.w + dy);
    return CameraRay(pt.cam_eye.xyz, dir, uv, rng);
}

struct HitInfo {
    hit: bool,
    t: f32,
    normal: vec3<f32>,
    geom_normal: vec3<f32>,
    material_index: u32,
    body_id: u32,
    instance_index: u32,
};

fn miss_hit() -> HitInfo {
    return HitInfo(false, T_MAX, vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), 0u, 0u, 0u);
}

fn oct_decode_normal(packed: u32) -> vec3<f32> {
    let fx = f32(packed & 0xffffu) * (2.0 / 65535.0) - 1.0;
    let fy = f32((packed >> 16u) & 0xffffu) * (2.0 / 65535.0) - 1.0;
    var n = vec3<f32>(fx, fy, 1.0 - abs(fx) - abs(fy));
    let t = max(-n.z, 0.0);
    n.x = n.x + select(t, -t, n.x >= 0.0);
    n.y = n.y + select(t, -t, n.y >= 0.0);
    return normalize(n);
}

fn transform_dir_3x4(r0: vec4<f32>, r1: vec4<f32>, r2: vec4<f32>, d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(r0.xyz, d), dot(r1.xyz, d), dot(r2.xyz, d));
}

fn transform_point_3x4(r0: vec4<f32>, r1: vec4<f32>, r2: vec4<f32>, p: vec3<f32>) -> vec3<f32> {
    let p4 = vec4<f32>(p, 1.0);
    return vec3<f32>(dot(r0, p4), dot(r1, p4), dot(r2, p4));
}

fn compute_motion(world_pos: vec3<f32>, sample_uv: vec2<f32>, cur_linear_t: f32) -> vec4<f32> {
    if pt.prev_cam_forward.w < 0.5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    let clip = pt.prev_view_proj * vec4<f32>(world_pos, 1.0);
    let prev_is_ortho = pt.prev_cam_eye.w >= 0.5;
    if !prev_is_ortho && clip.w <= 1.0e-5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    let inv_w = select(1.0 / clip.w, 1.0, prev_is_ortho);
    let ndc = clip.xy * inv_w;
    let prev_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let prev_rel = world_pos - pt.prev_cam_eye.xyz;
    let expected_prev_t = select(
        length(prev_rel),
        dot(prev_rel, pt.prev_cam_forward.xyz),
        prev_is_ortho,
    );
    if expected_prev_t <= 1.0e-5 {
        return vec4<f32>(0.0, 0.0, -1.0, cur_linear_t);
    }
    return vec4<f32>(prev_uv - sample_uv, expected_prev_t, cur_linear_t);
}

fn surface_motion(hit: HitInfo, p: vec3f, uv: vec2f) -> vec4f {
    let inst = instances[hit.instance_index];
    if inst.body_id != hit.body_id || all(inst.cur_to_prev_row0.xyz == vec3f(0.0)) {
        // Topology changed. No rigid correspondence exists.
        return vec4f(0.0, 0.0, -1.0, hit.t);
    }
    let prev = transform_point_3x4(inst.cur_to_prev_row0, inst.cur_to_prev_row1, inst.cur_to_prev_row2, p);
    return compute_motion(prev, uv, hit.t);
}

var<private> primary_queries: u32;

fn query_hit(origin: vec3f, dir: vec3f, max_dist: f32, camera: bool) -> PrimaryHit {
    let miss = PrimaryHit(NO_HIT, 0u, max_dist, 0.0, 0.0);
    if pt.dims.w == 0u { return miss; }
    if camera { primary_queries += 1u; }
    var rq: ray_query;
    rayQueryInitialize(
        &rq,
        acc_struct,
        RayDesc(RAY_FLAG_FORCE_OPAQUE, 0xffu, T_MIN, max_dist, origin, dir),
    );
    while rayQueryProceed(&rq) {}
    let intersection = rayQueryGetCommittedIntersection(&rq);
    if intersection.kind != RAY_QUERY_INTERSECTION_TRIANGLE {
        return miss;
    }
    let inst_idx = intersection.instance_custom_data;
    if inst_idx >= arrayLength(&instances) {
        return miss;
    }
    let inst = instances[inst_idx];
    let local_tri = intersection.primitive_index;
    if local_tri >= inst.tri_count {
        return miss;
    }
    if inst.tri_offset + local_tri >= pt.dims.w { return miss; }
    return PrimaryHit(inst_idx, local_tri, intersection.t, intersection.barycentrics.x, intersection.barycentrics.y);
}

fn query_primary(ray: CameraRay, up: vec3f) -> PrimaryHit {
    let hit = query_hit(ray.origin, ray.dir, T_MAX, true);
    let floor_t = intersect_ground(ray.origin, ray.dir, up);
    if floor_t > T_MIN && (hit.slot == NO_HIT || floor_t < hit.t) {
        return PrimaryHit(FLOOR_HIT, 0u, floor_t, 0.0, 0.0);
    }
    return hit;
}

fn resolve_hit(record: PrimaryHit) -> HitInfo {
    if record.slot >= FLOOR_HIT { return miss_hit(); }
    let inst = instances[record.slot];
    let shade = tri_shade[inst.tri_offset + record.primitive];
    let u = record.u;
    let v = record.v;
    var result: HitInfo;
    let w = 1.0 - u - v;
    let n_local = shade.n0 * w + shade.n1 * u + shade.n2 * v;
    let gn_local = oct_decode_normal(shade.geom_n_oct);
    let n_world = transform_dir_3x4(inst.model_row0, inst.model_row1, inst.model_row2, n_local);
    let gn_world = transform_dir_3x4(inst.model_row0, inst.model_row1, inst.model_row2, gn_local);
    let n_len = length(n_world);
    let gn_len = length(gn_world);
    result.hit = true;
    result.t = record.t;
    result.normal = select(vec3<f32>(0.0, 1.0, 0.0), n_world / n_len, n_len > 1.0e-8);
    result.geom_normal = select(result.normal, gn_world / gn_len, gn_len > 1.0e-8);
    result.material_index = inst.material_index;
    result.body_id = inst.body_id;
    result.instance_index = record.slot;
    return result;
}

fn intersect_bvh(origin: vec3f, dir: vec3f, max_dist: f32) -> HitInfo {
    return resolve_hit(query_hit(origin, dir, max_dist, false));
}
