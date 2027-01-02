use super::{Arc, Capture, CaptureStyle, RtScene, StudioPathTracer};

/// Render a deterministic headless Studio RT path-traced capture at `spp` samples per pixel.
pub fn render_studio_rt(
    scene: &[cadio_viewer::SceneEntity],
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    style: &CaptureStyle,
    spp: u32,
) -> Option<Capture> {
    let rt = Arc::new(RtScene::from_flat(scene));
    render_instanced_still(rt, camera, width, height, background, style, spp)
}

pub(crate) fn render_instanced_still(
    scene: Arc<RtScene>,
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    style: &CaptureStyle,
    spp: u32,
) -> Option<Capture> {
    let mut tracer = StudioPathTracer::new(width, height)?;
    let rgba = tracer.render_spp_instanced(scene, camera, background, style, spp)?;
    let image = image::RgbaImage::from_raw(width, height, rgba)?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(Capture { png, width, height })
}
