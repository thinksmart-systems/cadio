//! Compare presentation conversions on one device, fixture, mesh, camera path and frame size.
//! This measures render submission and completion. Desktop compositing runs separately.
use cadio_app::{
    gpu::Renderer,
    session::{Registry, builtin, program},
};
use cadio_viewer::Viewport;
use serde_json::json;
use std::{hint::black_box, time::Instant};

fn quantiles(mut us: Vec<u128>) -> serde_json::Value {
    us.sort_unstable();
    json!({"p50_us":us[(us.len()-1)/2],"p95_us":us[(us.len()-1)*95/100]})
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("provide a saved Cadio fixture")?;
    let width: u32 = std::env::args()
        .nth(2)
        .as_deref()
        .unwrap_or("1440")
        .parse()?;
    let height: u32 = std::env::args()
        .nth(3)
        .as_deref()
        .unwrap_or("900")
        .parse()?;
    let text = std::fs::read_to_string(&path)?;
    let doc = cadio_model::Document::parse(&text)?;
    let session = program::replay(&Registry::new(builtin::builtin()), &doc)?;
    let vp = Viewport::new(width as f32, height as f32);
    let mut camera = *session.view().camera();
    camera.fit(
        session
            .scene_bounds()
            .ok_or("fixture has no visible geometry")?,
        vp,
    );
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let renderer = Renderer::on_device(&device, &queue, width, height);
    let mesh = renderer.upload(&session.scene(), &camera, vp);
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native frame benchmark"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target = tex.create_view(&Default::default());
    let (mut submit, mut complete, mut copied) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..65 {
        camera.orbit(0.008, 0.);
        let matrix = camera
            .view_projection(vp)
            .ok_or("invalid viewport projection")?;
        let eye = camera.eye();
        renderer.set_camera_eye([eye.x, eye.y, eye.z]);
        for native in [i % 2 == 0, i % 2 != 0] {
            let clock = Instant::now();
            if native {
                let mut encoder = device.create_command_encoder(&Default::default());
                renderer.encode_display(&mesh, matrix, &target, format, &mut encoder);
                queue.submit([encoder.finish()]);
                let cpu = clock.elapsed().as_micros();
                device.poll(wgpu::PollType::wait_indefinitely())?;
                if i >= 5 {
                    submit.push(cpu);
                    complete.push(clock.elapsed().as_micros());
                }
            } else {
                black_box(renderer.render(&mesh, matrix));
                if i >= 5 {
                    copied.push(clock.elapsed().as_micros());
                }
            }
        }
    }
    println!(
        "{}",
        json!({"fixture":path,"device":adapter.get_info().name,"pixels":[width,height],"samples_per_path":60,
        "native_encode_submit":quantiles(submit),"native_gpu_complete":quantiles(complete),
        "capture_with_readback":quantiles(copied),"colour_bytes_read_per_native_frame":0,
        "colour_bytes_returned_per_capture":width as u64*height as u64*4})
    );
    Ok(())
}
