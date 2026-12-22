//! Growable CPU-side PBR material and per-entity slot tables uploaded as storage buffers.

use super::pbr::{MaterialPreset, PbrMaterialGpu};

/// Uniform scalars shared with the scene shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PbrGlobals {
    /// `[millimetres_per_unit, 0, 0, 0]` converting document world coordinates to millimetres.
    pub unit_scale_mm: [f32; 4],
}

impl Default for PbrGlobals {
    fn default() -> Self {
        Self {
            unit_scale_mm: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

/// Growable CPU mirror of the GPU materials and per-entity slot storage buffers.
#[derive(Clone, Debug)]
pub struct PbrTable {
    pub materials: Vec<PbrMaterialGpu>,
    /// Material slot override for each 0-based entity index; `0` inherits the global material.
    pub entity_slots: Vec<u32>,
}

impl Default for PbrTable {
    fn default() -> Self {
        let mut materials = vec![PbrMaterialGpu::default(); MaterialPreset::ALL.len() + 1];
        materials[0] = MaterialPreset::default().gpu_material();
        for (i, preset) in MaterialPreset::ALL.iter().enumerate() {
            materials[i + 1] = preset.gpu_material();
        }
        Self {
            materials,
            entity_slots: vec![0; 256],
        }
    }
}

impl PbrTable {
    pub(crate) fn ensure_material(&mut self, slot: usize) {
        if slot >= self.materials.len() {
            let len = (slot + 1).max(self.materials.len() * 2);
            self.materials.resize(len, PbrMaterialGpu::default());
        }
    }

    /// Store an entity override, growing the table on demand. Returns whether anything changed.
    pub(crate) fn set_entity_slot(&mut self, index: usize, slot: u32) -> bool {
        let grew = index >= self.entity_slots.len();
        if grew {
            let len = (index + 1).max(self.entity_slots.len() * 2);
            self.entity_slots.resize(len, 0);
        }
        let changed = self.entity_slots[index] != slot;
        self.entity_slots[index] = slot;
        grew || changed
    }

    /// Zero all entity slots past `drawn_count`. Returns whether any slot changed.
    pub(crate) fn clear_slots_after(&mut self, drawn_count: usize) -> bool {
        let mut changed = false;
        for slot in self.entity_slots.iter_mut().skip(drawn_count + 1) {
            if *slot != 0 {
                *slot = 0;
                changed = true;
            }
        }
        changed
    }

    /// Whether the 1-based entity index resolves to a transmissive material (`transmission > 0.01`).
    pub(crate) fn is_entity_transmissive(&self, entity_index: u32) -> bool {
        let slot = self
            .entity_slots
            .get(entity_index as usize)
            .copied()
            .unwrap_or(0) as usize;
        self.materials
            .get(slot)
            .or_else(|| self.materials.first())
            .is_some_and(PbrMaterialGpu::is_transmissive)
    }

    #[cfg(test)]
    pub(crate) fn entity_slot(&self, index: usize) -> Option<u32> {
        self.entity_slots.get(index).copied()
    }
}

pub(crate) fn storage_buffer(
    device: &wgpu::Device,
    label: &'static str,
    size: u64,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
