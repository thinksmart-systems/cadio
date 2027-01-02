use super::*;
use crate::gpu::{
    pathtrace::{ProgressiveStep, read_rgba32f_texture},
    pathtrace_instancing::RtScene,
    pathtrace_unet::f16_to_f32,
};
use crate::session::CaptureStyle;
use cadio_viewer::{
    CameraState, Emphasis, EntityId, Point2, Projection, SceneEntity, Vec3, Viewport,
};
use std::sync::Arc;

const W: u32 = 96;
const H: u32 = 64;
const MISS: u32 = u32::MAX;
const FLOOR: u32 = MISS - 1;

fn triangle(id: &str, points: [Vec3; 3]) -> SceneEntity {
    SceneEntity {
        id: EntityId::new(id),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![points.to_vec()],
        face_normals: vec![],
        face_owners: vec![],
        face_axes: vec![],
        bands: vec![],
        band_owners: vec![],
        edges: vec![],
        edge_owners: vec![],
    }
}

fn read(tr: &StudioPathTracer) -> Option<Vec<[u32; 12]>> {
    let guides = tr.primary_guides()?;
    assert_eq!(guides.drawable, [2 * W, 2 * H]);
    assert_eq!(guides.internal, [W, H]);
    let size = u64::from(W * H) * STRIDE;
    let buf = tr.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test primary"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = tr.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(guides.records, 0, &buf, 0, size);
    tr.queue.submit(Some(enc.finish()));
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| assert!(r.is_ok()));
    tr.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    Some(bytemuck::cast_slice(&slice.get_mapped_range().ok()?).to_vec())
}

// Reproduce only sample placement. Rays and intersections use the viewer and
// analytic triangles, independent of the GPU camera, TLAS and shading code.
fn sample(i: u32, frame: u32) -> Point2 {
    let s = i
        .wrapping_add(frame.wrapping_mul(1664525))
        .wrapping_add(1013904223);
    let s = ((s ^ 61) ^ (s >> 16)).wrapping_mul(9);
    let s = (s ^ (s >> 4)).wrapping_mul(0x27d4eb2d);
    let mut s = s ^ (s >> 15);
    let mut jitter = || {
        let v = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277803737);
        s = s.wrapping_mul(747796405).wrapping_add(2891336453);
        (v ^ (v >> 22)) as f32 / 4294967296.0
    };
    Point2::new((i % W) as f32 + jitter(), (i / W) as f32 + jitter())
}

fn closest(scene: &RtScene, origin: Vec3, dir: Vec3) -> Option<(u32, f32, f32, f32)> {
    scene
        .instances
        .iter()
        .filter_map(|inst| {
            let def = &scene.definitions[inst.definition_index];
            let p = def.local.faces.last()?;
            let a = p[0] + Vec3::new(inst.transform[3], 0., 0.);
            let (e, f) = (p[1] - p[0], p[2] - p[0]);
            let t = (a.z - origin.z) / dir.z;
            let d = origin + dir * t - a;
            let area = e.cross(f).z;
            let u = d.cross(f).z / area;
            let v = e.cross(d).z / area;
            let back = u32::from(area < 0.) << 31;
            (t > 0. && u >= 0. && v >= 0. && u + v <= 1.).then_some((inst.body_id | back, t, u, v))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

fn pair(bits: u32) -> [f32; 2] {
    [f16_to_f32(bits as u16), f16_to_f32((bits >> 16) as u16)]
}

#[test]
fn primary_visibility_matches_independent_rays_and_tracks_output_motion() {
    if !crate::gpu::pathtrace::shared_device_has_hw_ray_query() {
        eprintln!("Skipping primary visibility test: no hardware ray queries");
        return;
    }
    let mut tr = StudioPathTracer::new(W, H).unwrap();
    assert!(tr.restir_pipeline_ready());
    tr.set_primary_drawable(65536, 1);
    assert!(!tr.restir_di_enabled());
    tr.set_primary_drawable(W * 2, H * 2);
    assert!(tr.restir_di_enabled());
    let v = Vec3::new;
    let front = [v(-3., -1.5, 0.), v(-0.2, -1.5, 0.), v(-1.6, 1.5, 0.)];
    let mut plate = triangle("plate", front);
    // A hidden primitive precedes the visible one in both occurrences.
    plate
        .faces
        .insert(0, front.map(|p| p * 0.5 - v(0.8, 0.2, 1.)).to_vec());
    let mut scene = RtScene::from_flat(&[
        plate,
        // Back-facing subpixel acrylic occluder in front of the plate.
        triangle(
            "glass",
            [v(-1.51, -0.95, 1.), v(-1.5, 0.9, 1.), v(-1.44, -0.95, 1.)],
        ),
    ]);
    let mut mirror = scene.instances[0].clone();
    mirror.entity_id = "mirror".into();
    mirror.body_id = 3;
    mirror.transform[3] = 3.2;
    scene.instances.push(mirror);
    let style = CaptureStyle {
        entity_materials: [
            ("glass".into(), "clear_acrylic".into()),
            ("mirror".into(), "chrome_steel".into()),
        ]
        .into(),
        ..Default::default()
    };
    let vp = Viewport::new(W as f32, H as f32);
    let mut cam = CameraState::default();
    tr.update_scene_instanced(Arc::new(scene.clone()), &cam, vp, &style, 1);
    let mut coverage = [0usize; 5];
    for frame in 0..5 {
        let previous = cam;
        if frame == 2 {
            cam.pan(2., -1., vp);
            scene.instances[2].transform[3] += 0.25;
            tr.update_scene_instanced(Arc::new(scene.clone()), &cam, vp, &style, 2);
        }
        if frame == 4 {
            cam.set_projection(Projection::Orthographic);
            tr.set_restir_di(false);
        }
        assert!(matches!(
            tr.step_interactive_svgf_rgba(&cam, [23; 3], &style, 1, &mut vec![]),
            ProgressiveStep::InteractiveSvgf { .. }
        ));
        let pixels = read(&tr).unwrap();
        let normals = read_rgba32f_texture(
            &tr.device,
            &tr.queue,
            &tr.targets.guide[tr.accum_index],
            W,
            H,
        )
        .unwrap();
        for (index, p) in pixels.iter().enumerate() {
            assert_eq!(p[7], 1, "camera query count");
            let velocity = pair(p[6]);
            assert!(p[6..].iter().flat_map(|&v| pair(v)).all(f32::is_finite));
            let uv = sample(index as u32, frame);
            let (o, d) = cam.ray(uv, vp).unwrap();
            let depth = f32::from_bits(p[5]);
            let Some((id, t, u, v)) = closest(&scene, o, d) else {
                match p[0] {
                    MISS => {
                        coverage[0] += 1;
                        assert_eq!(depth, 0.);
                    }
                    FLOOR => {
                        coverage[4] += 1;
                        assert_eq!(pair(p[11])[1], 0.);
                        assert!(d.y < 0. && depth > 0. && depth.is_finite());
                        let width = scene.instances[2].transform[3] + 2.8;
                        let floor = -1.5 - Vec3::new(width, 3., 2.).length() * 0.001;
                        assert!((o.y + d.y * f32::from_bits(p[2]) - floor).abs() < 1e-4);
                    }
                    _ => panic!("unexpected geometry at {uv:?}"),
                }
                continue;
            };
            let body = (id & 0x7fffffff) as usize;
            coverage[body] += 1;
            assert_eq!(p[0], id, "frame {frame} pixel {uv:?}");
            assert_eq!(p[1], u32::from(body != 2));
            assert!(normals[4 * index + 2] > 0.999);
            for (a, b) in p[2..5].iter().zip([t, u, v]) {
                assert!((f32::from_bits(*a) - b).abs() < 1e-4);
            }
            assert!((depth - t * (-d.z)).abs() < 1e-4);
            if body == 1 {
                let alpha = 0.88_f32.powi(2); // Clay preset, in GGX units.
                assert!((pair(p[9])[1] - alpha).abs() < 1e-3);
            } else if body == 2 {
                assert_eq!(pair(p[11])[1], 0., "glass history must be rejected");
                assert!(pair(p[8])[0] < 0.06);
            } else if body == 3 {
                assert!(pair(p[10])[0] > 0.5);
            }
            if frame == 1 || frame == 3 {
                assert!(velocity.iter().all(|v| v.abs() < 0.001));
            }
            if frame == 2 {
                let dx = if body == 3 { 0.25 } else { 0. };
                let prev = previous
                    .project(o + d * t - Vec3::new(dx, 0., 0.), vp)
                    .unwrap()
                    .screen;
                assert!((velocity[0] - 2. * (prev.x - uv.x)).abs() < 0.01);
                assert!((velocity[1] - 2. * (prev.y - uv.y)).abs() < 0.01);
            }
        }
    }
    assert!(coverage.iter().all(|&n| n > 0), "{coverage:?}");
    tr.reset_accumulation();
    assert!(tr.primary_guides().is_none());
}
