//! Hardware primary visibility. The candidate buffer belongs to one in-order trace.
//! DI writes the intersection plus a proposal, temporal reads the proposal, and
//! continuation reads the intersection and replaces the proposal with guides.
//! No CPU transfer or separate shading pass is needed. Consume before the next trace.
//!
//! Each 48-byte record is indexed by the internal sample grid, top left first:
//! - 0..20: u32 occurrence (bit 31 = back face, MAX = miss, MAX-1 = ground),
//!   u32 local primitive, f32 ray distance and two barycentrics. Occurrence IDs
//!   index the frozen visible list, one based. Resolve through RtInstance.entity_id
//!   and definition_id. Reject history when that mapping or geometry changes.
//! - 20..32: f32 positive view depth (zero for sky), pack2x16float motion
//!   (unjittered previous minus current, in drawable pixels, +Y down), u32
//!   camera queries. Secondary and shadow rays are excluded.
//! - 32..48: four pack2x16float pairs, linear diffuse RGB + linear roughness,
//!   specular F0 RGB + geometric confidence. Invalid motion, transmission and
//!   sharp mirrors have zero trust until secondary correspondences exist.
//!
//! Normals are face-forward smooth world normals in the paired guide texture.
//! The scene generation scopes geometry and resolved materials. The built-in
//! studio rig is fixed, with theme and world-up in the frame style. History
//! consumers must compare that style and material revision before reuse.
//! Exposure multiplies scene-linear radiance only at display. These samples
//! describe the encoded pose, never proof of presentation or a CAD pick.

use super::{PtUniforms, StudioPathTracer};

const STRIDE: u64 = 48;

#[derive(Default)]
pub(super) struct Visibility {
    buffer: Option<wgpu::Buffer>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    light: [u32; 6],
    drawable: Option<[u32; 2]>,
    pub(super) published: bool,
}

impl Visibility {
    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        self.buffer.as_ref().expect("hardware visibility prepared")
    }
    pub(super) fn release(&mut self) {
        self.buffer = None;
        self.published = false;
    }
}

/// Read-only input for the next reconstruction pass, before another trace is encoded.
pub struct PrimaryGuides<'a> {
    pub records: &'a wgpu::Buffer,
    pub normal: &'a wgpu::TextureView,
    pub internal: [u32; 2],
    pub drawable: [u32; 2],
    pub scene_generation: u64,
    pub material_key: u64,
    /// Exact background, theme, world-up and shadow-catcher state for the fixed rig.
    pub light_key: [u32; 6],
    pub exposure: f32,
}

impl StudioPathTracer {
    /// Output size can differ from the sampled grid. Picking stays at native resolution.
    pub fn set_primary_drawable(&mut self, width: u32, height: u32) {
        self.visibility.published &= self.output_grid() == [width, height];
        self.visibility.drawable = Some([width, height]);
    }

    /// Available for a fresh, single-sample hardware frame. Never return stale guides
    /// for software, multisample refinement, or an oversized storage binding.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn primary_guides(&self) -> Option<PrimaryGuides<'_>> {
        if !self.visibility.published {
            return None;
        }
        let internal = [self.width, self.height];
        Some(PrimaryGuides {
            records: self.visibility.buffer.as_ref()?,
            normal: &self.targets.guide_views[self.accum_index],
            internal,
            drawable: self.output_grid(),
            scene_generation: self.last_scene_generation?,
            material_key: self.hw_scene.as_ref()?.materials_sig,
            light_key: self.visibility.light,
            exposure: super::DEFAULT_EXPOSURE,
        })
    }

    fn output_grid(&self) -> [u32; 2] {
        self.visibility
            .drawable
            .unwrap_or([self.width, self.height])
    }

    pub(super) fn primary_fits(&self) -> bool {
        let limits = self.device.limits();
        let size = u64::from(self.width) * u64::from(self.height) * STRIDE;
        size <= limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
            && self
                .output_grid()
                .into_iter()
                .all(|n| (1..=65535).contains(&n))
    }

    pub(super) fn prepare_primary(&mut self, pt: &mut PtUniforms, use_hw: bool) {
        self.visibility.published = false;
        if !use_hw {
            return;
        }
        let fresh = pt.dims[2] == 0 || pt.batch_info[3] & 1 != 0;
        let mut bytes = STRIDE;
        if fresh && pt.batch_info[0] == 1 && self.primary_fits() {
            let [w, h] = self.output_grid();
            // HW-only lane. 0 and 1 retain their legacy meanings.
            pt.batch_info[1] = w | (h << 16);
            bytes *= u64::from(self.width) * u64::from(self.height);
            let [r, g, b, dark] = pt.background;
            self.visibility.light =
                [r, g, b, dark, pt.cam_up[3], pt.ground_info[1]].map(f32::to_bits);
            self.visibility.published = true;
        }
        let buf = &mut self.visibility.buffer;
        if buf.as_ref().is_none_or(|b| b.size() < bytes) {
            *buf = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cadio primary visibility"),
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }));
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
