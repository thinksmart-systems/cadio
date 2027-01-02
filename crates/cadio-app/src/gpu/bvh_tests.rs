use super::*;

fn unit_cube_triangles() -> Vec<GpuTri> {
    let verts = [
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        [-1.0, 1.0, 1.0],
    ];
    let faces = [
        ([4, 5, 6, 7], [0.0, 0.0, 1.0]),
        ([1, 0, 3, 2], [0.0, 0.0, -1.0]),
        ([5, 1, 2, 6], [1.0, 0.0, 0.0]),
        ([0, 4, 7, 3], [-1.0, 0.0, 0.0]),
        ([7, 6, 2, 3], [0.0, 1.0, 0.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
    ];
    let mut tris = Vec::new();
    for (q, n) in faces {
        if let Some(t0) = make_gpu_tri(verts[q[0]], verts[q[1]], verts[q[2]], n, n, n, 0) {
            tris.push(t0);
        }
        if let Some(t1) = make_gpu_tri(verts[q[0]], verts[q[2]], verts[q[3]], n, n, n, 0) {
            tris.push(t1);
        }
    }
    tris
}

#[test]
fn gpu_struct_sizes_match_wgsl_alignment() {
    assert_eq!(std::mem::size_of::<GpuBvhNode>(), 32);
    assert_eq!(std::mem::size_of::<GpuBvhNode2>(), 64);
    assert_eq!(std::mem::size_of::<GpuTri>(), 96);
    assert_eq!(std::mem::size_of::<GpuTriGeom>(), 48);
    assert_eq!(std::mem::size_of::<GpuTriShade>(), 48);
    assert_eq!(std::mem::size_of::<GpuMaterial>(), 144);
}

#[test]
fn gpu_material_surface_kind_packs_micro_surface_presets() {
    assert_eq!(
        GpuMaterial::from_preset(MaterialPreset::AnodizedRed).surface_kind,
        SURFACE_SMOOTH
    );
    assert_eq!(
        GpuMaterial::from_preset(MaterialPreset::BrushedAluminum).surface_kind,
        SURFACE_BRUSHED_METAL
    );
    assert_eq!(
        GpuMaterial::from_preset(MaterialPreset::CarbonFiber).surface_kind,
        SURFACE_CARBON_FIBER
    );
    assert_eq!(
        GpuMaterial::from_preset(MaterialPreset::CastIron).surface_kind,
        SURFACE_CAST_IRON
    );
    assert_eq!(
        GpuMaterial::from_preset(MaterialPreset::ChromeSteel).surface_kind,
        SURFACE_MACHINED_STEEL
    );
    assert_eq!(
        GpuMaterial::from_preset(MaterialPreset::KnurledSteel).surface_kind,
        SURFACE_MACHINED_STEEL
    );
}

#[test]
fn sah_bvh_matches_brute_force_ray_intersections() {
    // Build a grid of 64 cubes (768 triangles) to exercise multi-level SAH splits.
    let mut tris = Vec::new();
    let base = unit_cube_triangles();
    for gx in 0..4 {
        for gy in 0..4 {
            for gz in 0..4 {
                let offset = [gx as f32 * 3.0, gy as f32 * 3.0, gz as f32 * 3.0];
                for mut tri in base.iter().copied() {
                    tri.v0[0] += offset[0];
                    tri.v0[1] += offset[1];
                    tri.v0[2] += offset[2];
                    tris.push(tri);
                }
            }
        }
    }

    let bvh = BvhScene::from_triangles(tris.clone(), vec![]);
    assert_eq!(bvh.triangle_count, 768);
    assert!(
        bvh.nodes.len() > 1,
        "SAH-BVH should subdivide 768 triangles"
    );

    // Cast 128 deterministic rays across the grid and verify BVH matches brute-force hit distance.
    for i in 0..128 {
        let fi = i as f32;
        let origin = [
            -5.0,
            (fi * 0.37).sin() * 6.0 + 4.5,
            (fi * 0.53).cos() * 6.0 + 4.5,
        ];
        let target = [
            4.5,
            (fi * 0.19).cos() * 5.0 + 4.5,
            (fi * 0.29).sin() * 5.0 + 4.5,
        ];
        let dir = normalize(sub(target, origin));

        let bvh_hit = bvh.intersect_ray(origin, dir, 1.0e-4, 1.0e6);
        let occluded = bvh.intersect_occluded(origin, dir, 1.0e-4, 1.0e6);
        assert_eq!(
            occluded,
            bvh_hit.is_some(),
            "ray {i}: any-hit occlusion must match closest-hit presence"
        );

        let mut brute_t = f32::INFINITY;
        for tri in &tris {
            if let Some((t, _, _)) = intersect_triangle(origin, dir, tri, 1.0e-4, brute_t) {
                brute_t = t;
            }
        }
        let brute_hit = brute_t.is_finite().then_some(brute_t);

        match (bvh_hit, brute_hit) {
            (Some(hit), Some(bt)) => {
                assert!(
                    (hit.t - bt).abs() < 1.0e-4,
                    "ray {i}: BVH t={} != brute t={bt}",
                    hit.t
                );
            }
            (None, None) => {}
            (a, b) => panic!("ray {i}: mismatch BVH={a:?} vs brute={b:?}"),
        }
    }
}

#[test]
fn empty_bvh_returns_no_hit_and_non_empty_gpu_buffers() {
    let bvh = BvhScene::from_triangles(vec![], vec![]);
    assert_eq!(bvh.triangle_count, 0);
    assert!(!bvh.nodes.is_empty());
    assert!(!bvh.triangles.is_empty());
    assert!(!bvh.materials.is_empty());
    assert!(
        bvh.intersect_ray([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], 1.0e-4, 1.0e6)
            .is_none()
    );
    assert!(!bvh.intersect_occluded([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], 1.0e-4, 1.0e6));
}

#[test]
fn parallel_sah_bvh_matches_serial_tree_and_any_hit_on_large_mesh() {
    // 10×10×10 = 1,000 cubes = 12,000 triangles (> PARALLEL_SPLIT_THRESHOLD * 2).
    let base = unit_cube_triangles();
    let mut tris = Vec::with_capacity(12_000);
    for gx in 0..10 {
        for gy in 0..10 {
            for gz in 0..10 {
                let offset = [gx as f32 * 3.0, gy as f32 * 3.0, gz as f32 * 3.0];
                for mut tri in base.iter().copied() {
                    tri.v0[0] += offset[0];
                    tri.v0[1] += offset[1];
                    tri.v0[2] += offset[2];
                    tris.push(tri);
                }
            }
        }
    }
    let make_build_tris = || -> Vec<BuildTri> {
        tris.iter()
            .enumerate()
            .map(|(idx, tri)| {
                let v0 = tri.v0;
                let v1 = [v0[0] + tri.e1[0], v0[1] + tri.e1[1], v0[2] + tri.e1[2]];
                let v2 = [v0[0] + tri.e2[0], v0[1] + tri.e2[1], v0[2] + tri.e2[2]];
                let mut bounds = Aabb::empty();
                bounds.grow_point(v0);
                bounds.grow_point(v1);
                bounds.grow_point(v2);
                let centroid = [
                    (v0[0] + v1[0] + v2[0]) * (1.0 / 3.0),
                    (v0[1] + v1[1] + v2[1]) * (1.0 / 3.0),
                    (v0[2] + v1[2] + v2[2]) * (1.0 / 3.0),
                ];
                BuildTri {
                    tri_index: idx as u32,
                    bounds,
                    centroid,
                }
            })
            .collect()
    };

    let mut serial_bt = make_build_tris();
    let serial_nodes = build_bvh_nodes(&mut serial_bt, 0);
    let mut par_bt = make_build_tris();
    let par_nodes = build_bvh_nodes(&mut par_bt, PARALLEL_MAX_DEPTH);

    assert_eq!(
        serial_nodes, par_nodes,
        "parallel BVH must be bit-identical to serial"
    );
    assert_eq!(
        serial_bt.iter().map(|b| b.tri_index).collect::<Vec<_>>(),
        par_bt.iter().map(|b| b.tri_index).collect::<Vec<_>>(),
        "parallel BVH triangle ordering must be bit-identical to serial"
    );

    let bvh = BvhScene::from_triangles(tris, vec![]);
    for i in 0..64 {
        let fi = i as f32;
        let origin = [
            -6.0,
            (fi * 0.41).sin() * 14.0 + 13.5,
            (fi * 0.59).cos() * 14.0 + 13.5,
        ];
        let target = [
            13.5,
            (fi * 0.23).cos() * 12.0 + 13.5,
            (fi * 0.31).sin() * 12.0 + 13.5,
        ];
        let dir = normalize(sub(target, origin));
        let hit = bvh.intersect_ray(origin, dir, 1.0e-4, 1.0e6);
        assert_eq!(
            bvh.intersect_occluded(origin, dir, 1.0e-4, 1.0e6),
            hit.is_some()
        );
        if let Some(h) = hit {
            assert!(bvh.intersect_occluded(origin, dir, 1.0e-4, h.t + 1.0e-3));
            assert!(!bvh.intersect_occluded(origin, dir, 1.0e-4, (h.t - 1.0e-3).max(1.0e-4)));
        }
    }
}

#[test]
fn pack_bvh2_matches_closest_hit_and_handles_single_leaf_and_empty() {
    let trace_bvh2 = |wide: &[GpuBvhNode2], tris: &[GpuTri], origin: [f32; 3], dir: [f32; 3]| {
        let inv_dir = [safe_inv(dir[0]), safe_inv(dir[1]), safe_inv(dir[2])];
        let mut best_t = 1.0e6f32;
        let mut best_hit = false;
        let mut stack = [0u32; 32];
        let mut sp = 0usize;
        let mut cur = 0usize;
        loop {
            let n = wide[cur];
            let tl = if n.left_count > 0 || n.left_idx != BVH2_EMPTY {
                ray_aabb_hit(origin, inv_dir, n.left_min, n.left_max, 1.0e-4, best_t)
            } else {
                None
            };
            let tr = if n.right_count > 0 || n.right_idx != BVH2_EMPTY {
                ray_aabb_hit(origin, inv_dir, n.right_min, n.right_max, 1.0e-4, best_t)
            } else {
                None
            };
            let swap_lr = tr.is_some() && (tl.is_none() || tr < tl);
            let (near_t, near_idx, near_cnt, far_t, far_idx, far_cnt) = if swap_lr {
                (tr, n.right_idx, n.right_count, tl, n.left_idx, n.left_count)
            } else {
                (tl, n.left_idx, n.left_count, tr, n.right_idx, n.right_count)
            };
            let mut next_internal = BVH2_EMPTY;
            if near_t.is_some() {
                if near_cnt > 0 {
                    let start = near_idx as usize;
                    for tri in &tris[start..start + near_cnt as usize] {
                        if let Some((t, _, _)) =
                            intersect_triangle(origin, dir, tri, 1.0e-4, best_t)
                        {
                            best_t = t;
                            best_hit = true;
                        }
                    }
                } else {
                    next_internal = near_idx;
                }
            }
            if let Some(ft) = far_t
                && ft < best_t
            {
                if far_cnt > 0 {
                    let start = far_idx as usize;
                    for tri in &tris[start..start + far_cnt as usize] {
                        if let Some((t, _, _)) =
                            intersect_triangle(origin, dir, tri, 1.0e-4, best_t)
                        {
                            best_t = t;
                            best_hit = true;
                        }
                    }
                } else if next_internal != BVH2_EMPTY {
                    stack[sp] = far_idx;
                    sp += 1;
                } else {
                    next_internal = far_idx;
                }
            }
            if next_internal != BVH2_EMPTY {
                cur = next_internal as usize;
                continue;
            }
            if sp == 0 {
                break;
            }
            sp -= 1;
            cur = stack[sp] as usize;
        }
        best_hit.then_some(best_t)
    };

    // Empty scene
    let empty = BvhScene::from_triangles(vec![], vec![]);
    let empty_wide = empty.pack_bvh2();
    assert_eq!(empty_wide.len(), 1);
    assert_eq!(
        trace_bvh2(
            &empty_wide,
            &empty.triangles,
            [0.0, 0.0, 5.0],
            [0.0, 0.0, -1.0]
        ),
        None
    );

    // Single-leaf scene (2 triangles <= MAX_LEAF_TRIS)
    let two_tris = unit_cube_triangles().into_iter().take(2).collect();
    let tiny = BvhScene::from_triangles(two_tris, vec![]);
    let tiny_wide = tiny.pack_bvh2();
    assert_eq!(tiny_wide.len(), 1);
    let hit_tiny = tiny.intersect_ray([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], 1.0e-4, 1.0e6);
    let hit_wide = trace_bvh2(
        &tiny_wide,
        &tiny.triangles,
        [0.0, 0.0, 5.0],
        [0.0, 0.0, -1.0],
    );
    assert_eq!(hit_tiny.map(|h| h.t), hit_wide);

    // Multi-cube scene (768 triangles)
    let base = unit_cube_triangles();
    let mut tris = Vec::new();
    for gx in 0..4 {
        for gy in 0..4 {
            for gz in 0..4 {
                let offset = [gx as f32 * 3.0, gy as f32 * 3.0, gz as f32 * 3.0];
                for mut tri in base.iter().copied() {
                    tri.v0[0] += offset[0];
                    tri.v0[1] += offset[1];
                    tri.v0[2] += offset[2];
                    tris.push(tri);
                }
            }
        }
    }
    let bvh = BvhScene::from_triangles(tris, vec![]);
    let wide = bvh.pack_bvh2();
    assert!(wide.len() < bvh.nodes.len(), "BVH2 omits leaf nodes");
    for i in 0..64 {
        let fi = i as f32;
        let origin = [
            -5.0,
            (fi * 0.37).sin() * 6.0 + 4.5,
            (fi * 0.53).cos() * 6.0 + 4.5,
        ];
        let target = [
            4.5,
            (fi * 0.19).cos() * 5.0 + 4.5,
            (fi * 0.29).sin() * 5.0 + 4.5,
        ];
        let dir = normalize(sub(target, origin));
        let ref_t = bvh.intersect_ray(origin, dir, 1.0e-4, 1.0e6).map(|h| h.t);
        let wide_t = trace_bvh2(&wide, &bvh.triangles, origin, dir);
        match (ref_t, wide_t) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 1.0e-4, "ray {i}: {a} vs {b}"),
            (None, None) => {}
            (a, b) => panic!("ray {i}: mismatch {a:?} vs {b:?}"),
        }
    }
}
