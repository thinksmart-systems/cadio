//! Exercise the same encoder contract a native view gives the CAD renderer.
use cadio_app::gpu::Renderer;
use cadio_viewer::{CameraState, Emphasis, EntityId, SceneCurve, SceneEntity, Vec3, Viewport};
use wgpu::{TextureFormat, TextureUsages};

const SIDE: u32 = 64;

#[test]
fn a_native_view_receives_srgb_with_premultiplied_msaa_edges_in_either_format() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .expect("gpu_display requires a hardware or software adapter");
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let mut renderer = Renderer::on_device(&device, &queue, SIDE / 2, SIDE / 2);
    // Geometry belongs to the device and stays valid across a target resize.
    let scene = SceneEntity {
        id: EntityId::new("diagonal"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: false,
        faces: vec![],
        face_owners: vec![],
        face_normals: vec![],
        face_axes: vec![],
        bands: vec![],
        band_owners: vec![],
        edge_owners: vec![0],
        edges: vec![SceneCurve::line(
            Vec3::new(-0.83, -0.62, 0.5),
            Vec3::new(0.82, 0.71, 0.5),
        )],
    };
    let mesh = renderer.upload(
        &[scene],
        &CameraState::default(),
        Viewport::new(SIDE as f32, SIDE as f32),
    );
    renderer.resize(SIDE, SIDE);
    renderer.set_parts(false, true);
    renderer.set_line_scale(3.);
    let identity = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    for format in [TextureFormat::Rgba8Unorm, TextureFormat::Bgra8Unorm] {
        for rgb in [[193u8, 82, 27], [21, 74, 217]] {
            renderer.set_edge_colour((rgb[0], rgb[1], rgb[2]));
            let pixels = read_display(&device, &queue, &renderer, &mesh, identity, format);
            let mut opaque = 0;
            let mut partial = 0;
            let mut empty = 0;
            for pixel in pixels {
                let alpha = pixel[3];
                for i in 0..3 {
                    // Coverage scales the final sRGB values, including at a half-covered pixel.
                    let expected = ((u32::from(rgb[i]) * u32::from(alpha) + 127) / 255) as u8;
                    assert!(
                        expected.abs_diff(pixel[i]) <= 2,
                        "{format:?} pixel {pixel:?}, channel {i} expected {expected}"
                    );
                }
                match alpha {
                    0 => empty += 1,
                    255 => opaque += 1,
                    _ => partial += 1,
                }
            }
            assert!(
                empty > 100 && opaque > 20 && partial > 10,
                "{format:?}: {empty} clear, {opaque} opaque, {partial} AA"
            );
        }
    }
}

fn read_display(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &Renderer,
    mesh: &cadio_app::gpu::Mesh,
    matrix: [[f32; 4]; 4],
    format: TextureFormat,
) -> Vec<[u8; 4]> {
    let extent = wgpu::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native view"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let result = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("inspect final bytes"),
        size: u64::from(SIDE * SIDE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.encode_display(
        mesh,
        matrix,
        &target.create_view(&Default::default()),
        format,
        &mut encoder,
    );
    // Observing a submitted frame is the test's readback. The renderer only encodes.
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &result,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIDE * 4),
                rows_per_image: None,
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);
    let slice = result.slice(..);
    slice.map_async(wgpu::MapMode::Read, |status| status.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = slice.get_mapped_range().unwrap();
    mapped
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            if format == TextureFormat::Bgra8Unorm {
                [p[2], p[1], p[0], p[3]]
            } else {
                *p
            }
        })
        .collect()
}

#[test]
fn the_native_acrylic_face_and_soft_shadow_keep_their_colours_through_resolve() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&Default::default())).expect("GPU required");
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let renderer = Renderer::on_device(&device, &queue, SIDE, SIDE);
    let viewport = Viewport::new(SIDE as f32, SIDE as f32);
    let mut cam = CameraState::new(Vec3::new(0., 2., 0.), 26.);
    cam.set_named_view(cadio_viewer::NamedView::Iso);
    let matrix = cam.view_projection(viewport).unwrap();
    let body = super::gpu_wave9::box_entity(Vec3::new(-3., 0., -3.), Vec3::new(3., 5., 3.));
    let mesh = renderer.upload(&[body], &cam, viewport);
    renderer.set_parts(true, false);
    renderer.set_material(cadio_app::gpu::MaterialPreset::Acrylic);
    for format in [TextureFormat::Rgba8Unorm, TextureFormat::Bgra8Unorm] {
        renderer.set_ground_shadow(false);
        let bare = read_display(&device, &queue, &renderer, &mesh, matrix, format);
        assert!(
            bare.iter()
                .filter(|p| p[3] == 255 && p[2].saturating_sub(p[0]) > 12)
                .count()
                > 50
        );
        renderer.set_ground_shadow(true);
        let shaded = read_display(&device, &queue, &renderer, &mesh, matrix, format);
        let mut samples = Vec::new();
        for (before, p) in bare.iter().zip(&shaded) {
            if before[3] == 0 && p[3] > 3 && p[3] < 255 {
                samples.push(p[3]);
                // Source ground colour in linear RGB, encoded and premultiplied once.
                for (i, encoded) in [7u32, 8, 11].iter().enumerate() {
                    assert!(
                        p[i].abs_diff(((encoded * u32::from(p[3]) + 127) / 255) as u8) <= 2,
                        "{format:?} {p:?}"
                    );
                }
            }
        }
        assert!(
            samples.len() > 5 && samples.iter().max() > samples.iter().min(),
            "missing soft shadow on {format:?}"
        );
    }
}

#[test]
fn nearby_step_shades_the_lower_face_but_a_distant_silhouette_does_not() {
    use cadio_viewer::{NamedView, Projection};
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let mut renderer = Renderer::on_device(&device, &queue, SIDE / 2, SIDE / 2);
    renderer.resize(SIDE, SIDE);
    renderer.set_parts(true, false);
    renderer.set_ground_shadow(false);
    renderer.set_crevice_ao(Some(true));
    let viewport = Viewport::new(SIDE as f32, SIDE as f32);
    let mut camera = CameraState::new(Vec3::ZERO, 22.);
    camera.set_z_up(true);
    camera.set_named_view(NamedView::Top);
    for projection in [Projection::Orthographic, Projection::Perspective] {
        camera.set_projection(projection);
        renderer.set_camera(&camera);
        let matrix = camera.view_projection(viewport).unwrap();
        let sample = |height| {
            let base =
                super::gpu_wave9::box_entity(Vec3::new(-8., -8., -1.), Vec3::new(8., 8., 0.));
            let step = super::gpu_wave9::box_entity(
                Vec3::new(0., -8., height - 0.8),
                Vec3::new(8., 8., height),
            );
            let mesh = renderer.upload(&[base, step], &camera, viewport);
            let reads = renderer.pick_passes();
            let display = read_display(
                &device,
                &queue,
                &renderer,
                &mesh,
                matrix,
                TextureFormat::Rgba8Unorm,
            );
            let capture = renderer.render(&mesh, matrix);
            assert_eq!(renderer.pick_passes(), reads, "no implicit pick readback");
            assert_eq!(renderer.pick(&mesh, matrix, 30, 32), Some((0, 0)));
            assert_eq!(renderer.pick_passes(), reads + 1);
            [30, 16, 34].map(|x| {
                let i = 32 * SIDE as usize + x;
                assert_eq!(display[i][3], 255);
                assert!(capture[i * 4 + 2].abs_diff(display[i][0]) <= 1);
                display[i][0]
            })
        };
        let flat = sample(0.);
        let step = sample(0.8);
        let distant = sample(9.);
        assert!(flat[0] >= step[0] + 5, "{projection:?}: {flat:?} {step:?}");
        assert_eq!(step[1], flat[1], "open surface");
        assert_eq!(distant[0], flat[0], "no halo");
        renderer.set_crevice_ao(Some(false));
        assert_eq!(sample(0.8)[0], flat[0], "crevice AO disabled");
        renderer.set_crevice_ao(Some(true));
    }
}
