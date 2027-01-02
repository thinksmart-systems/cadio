use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLDrawable, MTLTexture, MTLTextureType};
use objc2_quartz_core::{
    CAAutoresizingMask as Mask, CALayer, CAMetalDrawable, CAMetalLayer, CATransaction,
};
use std::{ptr::NonNull, sync::Mutex};

/// The layer belongs to the native view, including across renderer replacements.
#[derive(Clone)]
pub struct MetalLayer(u64, Retained<CAMetalLayer>);

// SAFETY: Only the main thread mounts and lays out the child. The render
// thread configures drawables in its own Core Animation transactions.
unsafe impl Send for MetalLayer {}

fn transaction(f: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    f();
    CATransaction::commit();
}

impl MetalLayer {
    /// Mount one premultiplied sRGB backing layer below the view's decorations.
    pub fn attach(window: u64, parent: &CALayer) -> Self {
        let layer = CAMetalLayer::new();
        layer.setOpaque(false);
        layer.setHidden(true);
        layer.setFrame(parent.bounds());
        layer.setAutoresizingMask(Mask::LayerWidthSizable | Mask::LayerHeightSizable);
        // SAFETY: immutable system color space name.
        let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
        layer.setColorspace(srgb.as_deref());
        parent.addSublayer(&layer);
        Self(window, layer)
    }

    pub(super) fn hide(&self) {
        autoreleasepool(|_| transaction(|| self.1.setHidden(true)));
    }

    pub(super) fn acquire(&self, device: &wgpu::Device, width: u32, height: u32) -> Option<Frame> {
        autoreleasepool(|_| self.acquire_inner(device, width, height))
    }

    fn acquire_inner(&self, device: &wgpu::Device, width: u32, height: u32) -> Option<Frame> {
        let layer = &self.1;
        let size = CGSize::new(width.into(), height.into());
        // SAFETY: only reading the device to configure this layer.
        let hal = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }?;
        let raw = hal.raw_device();
        if layer.drawableSize() != size || layer.device().as_deref() != Some(raw) {
            transaction(|| {
                layer.setDevice(Some(raw));
                layer.setDrawableSize(size);
            });
        }
        drop(hal);
        let drawable = layer.nextDrawable()?;
        let texture = drawable.texture();
        if texture.width() != width as usize || texture.height() != height as usize {
            return None;
        }
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        // SAFETY: a drawable of this exact device, default BGRA8Unorm, 2D,
        // one sample and mip. Frame owns it until submission on that queue.
        let texture = unsafe {
            let hal = wgpu::hal::metal::Device::texture_from_raw(
                texture,
                format,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                None,
            );
            device.create_texture_from_hal::<wgpu::hal::api::Metal>(
                hal,
                &wgpu::TextureDescriptor {
                    label: Some("nsh native drawable"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                },
                wgpu::TextureUses::UNINITIALIZED,
            )
        };
        Some(Frame {
            texture,
            drawable,
            host: self.clone(),
        })
    }
}

pub(super) struct Frame {
    pub(super) texture: wgpu::Texture,
    drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    host: MetalLayer,
}

impl Frame {
    pub(super) fn present(self, queue: &wgpu::Queue, callback: Option<nsh_gpu::Presentation>) {
        autoreleasepool(|_| self.submit(queue, callback));
    }

    fn submit(self, queue: &wgpu::Queue, callback: Option<nsh_gpu::Presentation>) {
        // SAFETY: enqueue only the presentation, after wgpu submitted the draw.
        let Some(hal) = (unsafe { queue.as_hal::<wgpu::hal::api::Metal>() }) else {
            return;
        };
        let Some(buffer) = hal.as_raw().commandBuffer() else {
            return;
        };
        let drawable: Retained<ProtocolObject<dyn MTLDrawable>> =
            ProtocolObject::from_retained(self.drawable);
        if let Some(callback) = callback {
            let window = self.host.0;
            let pending = Mutex::new(Some(callback));
            let block =
                block2::RcBlock::new(move |ptr: NonNull<ProtocolObject<dyn MTLDrawable>>| {
                    // SAFETY: Metal supplies this drawable for the duration of the call.
                    let d = unsafe { ptr.as_ref() };
                    if let Some(cb) = pending.lock().ok().and_then(|mut f| f.take()) {
                        let ns = (d.presentedTime() * 1e9).round() as u64;
                        let _ = super::caught(|| cb(window, d.drawableID(), ns));
                    }
                });
            // SAFETY: Metal copies the matching block before returning.
            unsafe { drawable.addPresentedHandler(block2::RcBlock::as_ptr(&block)) };
        }
        if self.host.1.isHidden() {
            transaction(|| self.host.1.setHidden(false));
        }
        buffer.presentDrawable(&drawable);
        buffer.commit();
    }
}
