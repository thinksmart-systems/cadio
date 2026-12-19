//! Physical-scale triplanar PBR material library and external texture pack loader.
//!
//! Built-in presets cover both the four classic untextured studio finishes (`clay`, `aluminum`,
//! `slate`, `acrylic`) and six seamless procedural engineering finishes (`brushed_aluminum`,
//! `anodized_black`, `carbon_fiber`, `matte_abs`, `knurled_steel`, `rubber_grip`).
//!
//! External open-source or AI-generated PBR texture folders (such as Comfy Tatami, AmbientCG, or
//! Poly Haven packs) can be loaded at runtime into pre-allocated 2D texture array layers without
//! rebuilding GPU bind groups or adding external runtime dependencies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use serde::{Deserialize, Serialize};

use super::pbr_table::storage_buffer;
pub use super::pbr_table::{PbrGlobals, PbrTable};

/// Texture resolution (width = height) for every layer in the GPU PBR texture arrays.
pub const PBR_TEX_SIZE: u32 = 256;
/// Mipmap count (`256 -> 128 -> 64 -> 32 -> 16`).
pub const PBR_MIP_LEVELS: u32 = 5;
/// Number of built-in procedural PBR texture layers.
const BUILTIN_TEXTURE_LAYERS: usize = 9;
/// Pre-allocated texture array layer capacity (9 built-in procedural layers + 10 dynamic packs).
pub const PBR_MAX_LAYERS: u32 = (BUILTIN_TEXTURE_LAYERS + 10) as u32;
/// Maximum number of simultaneously registered external PBR texture packs.
pub const PBR_MAX_DYNAMIC_PACKS: usize = (PBR_MAX_LAYERS as usize) - BUILTIN_TEXTURE_LAYERS;

/// Flag bit: material samples triplanar PBR texture maps (`albedo`, `normal`, `roughness`, `ao`).
pub const FLAG_TEXTURED: u32 = 1 << 0;
/// Flag bit: normal map uses DirectX Y-down convention (e.g. Comfy Tatami, AmbientCG NormalDX).
pub const FLAG_FLIP_NORMAL_Y: u32 = 1 << 1;

/// Studio surface material preset used by the GPU viewport shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MaterialPreset {
    #[default]
    Clay,
    Aluminum,
    Slate,
    Acrylic,
    BrushedAluminum,
    AnodizedBlack,
    AnodizedRed,
    AnodizedCobalt,
    PolishedBrass,
    Copper,
    ChromeSteel,
    CastIron,
    ClearAcrylic,
    CarbonFiber,
    MatteAbs,
    KnurledSteel,
    RubberGrip,
}

impl MaterialPreset {
    pub const ALL: &'static [Self] = &[
        Self::Clay,
        Self::Aluminum,
        Self::Slate,
        Self::Acrylic,
        Self::BrushedAluminum,
        Self::AnodizedBlack,
        Self::AnodizedRed,
        Self::AnodizedCobalt,
        Self::PolishedBrass,
        Self::Copper,
        Self::ChromeSteel,
        Self::CastIron,
        Self::ClearAcrylic,
        Self::CarbonFiber,
        Self::MatteAbs,
        Self::KnurledSteel,
        Self::RubberGrip,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clay => "clay",
            Self::Aluminum => "aluminum",
            Self::Slate => "slate",
            Self::Acrylic => "acrylic",
            Self::BrushedAluminum => "brushed_aluminum",
            Self::AnodizedBlack => "anodized_black",
            Self::AnodizedRed => "anodized_red",
            Self::AnodizedCobalt => "anodized_cobalt",
            Self::PolishedBrass => "polished_brass",
            Self::Copper => "copper",
            Self::ChromeSteel => "chrome_steel",
            Self::CastIron => "cast_iron",
            Self::ClearAcrylic => "clear_acrylic",
            Self::CarbonFiber => "carbon_fiber",
            Self::MatteAbs => "matte_abs",
            Self::KnurledSteel => "knurled_steel",
            Self::RubberGrip => "rubber_grip",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "clay" => Some(Self::Clay),
            "aluminum" => Some(Self::Aluminum),
            "slate" => Some(Self::Slate),
            "acrylic" => Some(Self::Acrylic),
            "brushed_aluminum" | "brushed-aluminum" => Some(Self::BrushedAluminum),
            "anodized_black" | "anodized-black" => Some(Self::AnodizedBlack),
            "anodized_red" | "anodized-red" => Some(Self::AnodizedRed),
            "anodized_cobalt" | "anodized-cobalt" => Some(Self::AnodizedCobalt),
            "polished_brass" | "polished-brass" => Some(Self::PolishedBrass),
            "copper" => Some(Self::Copper),
            "chrome_steel" | "chrome-steel" => Some(Self::ChromeSteel),
            "cast_iron" | "cast-iron" => Some(Self::CastIron),
            "clear_acrylic" | "clear-acrylic" => Some(Self::ClearAcrylic),
            "carbon_fiber" | "carbon-fiber" => Some(Self::CarbonFiber),
            "matte_abs" | "matte-abs" => Some(Self::MatteAbs),
            "knurled_steel" | "knurled-steel" => Some(Self::KnurledSteel),
            "rubber_grip" | "rubber-grip" => Some(Self::RubberGrip),
            _ => None,
        }
    }

    /// Whether this preset uses triplanar PBR textures rather than scalar studio shading.
    pub fn is_textured(self) -> bool {
        self.texture_layer().is_some()
    }

    /// Texture array layer index for built-in textured presets (`0..9`).
    pub(crate) fn texture_layer(self) -> Option<u32> {
        match self {
            Self::BrushedAluminum => Some(0),
            Self::AnodizedBlack => Some(1),
            Self::CarbonFiber => Some(2),
            Self::MatteAbs => Some(3),
            Self::KnurledSteel => Some(4),
            Self::RubberGrip => Some(5),
            Self::CastIron => Some(6),
            Self::AnodizedRed | Self::AnodizedCobalt => Some(7),
            Self::PolishedBrass | Self::Copper | Self::ChromeSteel | Self::ClearAcrylic => Some(8),
            Self::Clay | Self::Aluminum | Self::Slate | Self::Acrylic => None,
        }
    }

    /// Linear base colour and perceptual roughness, then metallic fraction.
    pub(crate) fn studio_uniforms(self) -> ([f32; 4], f32) {
        match self {
            Self::Clay => ([0.65, 0.66, 0.69, 0.88], 0.0),
            Self::Aluminum => ([0.7305, 0.7529, 0.7758, 0.38], 1.0),
            Self::Slate => ([0.16, 0.19, 0.24, 0.49], 0.0),
            Self::Acrylic => ([0.28, 0.50, 0.76, 0.22], 0.0),
            Self::BrushedAluminum => ([0.86, 0.88, 0.90, 0.36], 0.96),
            Self::AnodizedBlack => ([0.20, 0.21, 0.23, 0.52], 0.85),
            Self::AnodizedRed => ([0.74, 0.06, 0.08, 0.34], 0.86),
            Self::AnodizedCobalt => ([0.07, 0.24, 0.78, 0.34], 0.86),
            Self::PolishedBrass => ([0.94, 0.74, 0.30, 0.16], 0.98),
            Self::Copper => ([0.95, 0.52, 0.36, 0.20], 0.98),
            Self::ChromeSteel => ([0.88, 0.90, 0.93, 0.10], 1.0),
            Self::CastIron => ([0.22, 0.23, 0.25, 0.68], 0.82),
            Self::ClearAcrylic => ([0.82, 0.91, 0.97, 0.08], 0.0),
            Self::CarbonFiber => ([0.22, 0.23, 0.25, 0.38], 0.08),
            Self::MatteAbs => ([0.28, 0.30, 0.34, 0.64], 0.0),
            Self::KnurledSteel => ([0.72, 0.74, 0.77, 0.40], 0.95),
            Self::RubberGrip => ([0.12, 0.13, 0.14, 0.84], 0.0),
        }
    }

    /// Full GPU material descriptor for this preset.
    pub(crate) fn gpu_material(self) -> PbrMaterialGpu {
        let (base_color_roughness, metallic) = self.studio_uniforms();
        match self.texture_layer() {
            None => PbrMaterialGpu {
                base_color_roughness,
                params: [metallic, 0.0, 0.0, 0.0],
                layer_flags: [0, 0, 0, 0],
            },
            Some(layer) => {
                // Fine physical triplanar tile scales (mm) keep weave/knurl crisp at real CAD dimensions.
                let (tint_rough, tile_mm, normal_strength, ao_strength) = match self {
                    Self::BrushedAluminum => ([1.0, 1.0, 1.0, 1.0], 24.0, 0.55, 0.45),
                    Self::AnodizedBlack => ([1.0, 1.0, 1.0, 1.0], 12.0, 0.45, 0.55),
                    Self::AnodizedRed => ([0.74, 0.06, 0.08, 0.78], 12.0, 0.38, 0.45),
                    Self::AnodizedCobalt => ([0.07, 0.24, 0.78, 0.78], 12.0, 0.38, 0.45),
                    Self::PolishedBrass => ([0.94, 0.74, 0.30, 0.90], 18.0, 0.22, 0.30),
                    Self::Copper => ([0.95, 0.52, 0.36, 1.05], 18.0, 0.26, 0.35),
                    Self::ChromeSteel => ([0.88, 0.90, 0.93, 0.55], 20.0, 0.12, 0.20),
                    Self::CastIron => ([1.0, 1.0, 1.0, 1.0], 14.0, 0.85, 0.80),
                    Self::ClearAcrylic => ([0.82, 0.91, 0.97, 0.45], 24.0, 0.06, 0.15),
                    Self::CarbonFiber => ([1.0, 1.0, 1.0, 1.0], 8.0, 0.80, 0.70),
                    Self::MatteAbs => ([1.0, 1.0, 1.0, 1.0], 10.0, 0.45, 0.50),
                    Self::KnurledSteel => ([1.0, 1.0, 1.0, 1.0], 10.0, 0.95, 0.85),
                    Self::RubberGrip => ([1.0, 1.0, 1.0, 1.0], 9.0, 0.65, 0.70),
                    _ => ([1.0, 1.0, 1.0, 1.0], 20.0, 0.60, 0.60),
                };
                PbrMaterialGpu {
                    base_color_roughness: tint_rough,
                    params: [metallic, tile_mm, normal_strength, ao_strength],
                    layer_flags: [layer, FLAG_TEXTURED, 0, 0],
                }
            }
        }
    }
}

/// Optional `material.json` manifest placed alongside external PBR texture maps.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PbrPackManifest {
    pub name: Option<String>,
    pub metallic: Option<f32>,
    pub roughness_scale: Option<f32>,
    pub tile_mm: Option<f32>,
    pub normal_strength: Option<f32>,
    pub ao_strength: Option<f32>,
    /// `"dx"` (DirectX Y-down, e.g. Comfy Tatami / AmbientCG NormalDX) or `"gl"` (OpenGL Y-up).
    pub normal_convention: Option<String>,
    pub base_tint: Option<[f32; 3]>,
    pub license: Option<String>,
    pub source: Option<String>,
}

/// CPU-side decoded PBR texture pack ready to upload into one GPU texture array layer.
#[derive(Clone, Debug)]
pub struct PbrTexturePack {
    pub name: String,
    pub source_dir: Option<PathBuf>,
    /// sRGB RGBA8 mip chain (`PBR_MIP_LEVELS` levels, base `PBR_TEX_SIZE × PBR_TEX_SIZE`).
    pub albedo_mips: Vec<u8>,
    /// Linear RGBA8 tangent-space normal mip chain.
    pub normal_mips: Vec<u8>,
    /// Linear RGBA8 packed mip chain: `R = roughness`, `G = ao`, `B = height`, `A = 255`.
    pub mra_mips: Vec<u8>,
    pub base_tint: [f32; 3],
    pub roughness_scale: f32,
    pub metallic: f32,
    pub tile_mm: f32,
    pub normal_strength: f32,
    pub ao_strength: f32,
    pub flip_normal_y: bool,
}

impl PbrTexturePack {
    pub(crate) fn gpu_material(&self, layer: u32) -> PbrMaterialGpu {
        let mut flags = FLAG_TEXTURED;
        if self.flip_normal_y {
            flags |= FLAG_FLIP_NORMAL_Y;
        }
        PbrMaterialGpu {
            base_color_roughness: [
                self.base_tint[0],
                self.base_tint[1],
                self.base_tint[2],
                self.roughness_scale.clamp(0.05, 2.0),
            ],
            params: [
                self.metallic.clamp(0.0, 1.0),
                self.tile_mm.max(1.0),
                self.normal_strength.clamp(0.0, 2.0),
                self.ao_strength.clamp(0.0, 1.0),
            ],
            layer_flags: [layer, flags, 0, 0],
        }
    }
}

/// GPU-side uniform descriptor for one material slot (48 bytes, std140-aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PbrMaterialGpu {
    /// Linear base tint RGB (`[1,1,1]` when textured) + roughness / roughness scale in A.
    pub base_color_roughness: [f32; 4],
    /// `[metallic, tile_mm, normal_strength, ao_strength]`.
    pub params: [f32; 4],
    /// `[texture_layer, flags, 0, 0]`.
    pub layer_flags: [u32; 4],
}

/// Manages the GPU PBR texture arrays, sampler, storage tables, and dynamic external packs.
pub(crate) struct PbrLibrary {
    albedo_tex: wgpu::Texture,
    normal_tex: wgpu::Texture,
    mra_tex: wgpu::Texture,
    albedo_view: wgpu::TextureView,
    normal_view: wgpu::TextureView,
    mra_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    globals_buffer: wgpu::Buffer,
    materials_buffer: wgpu::Buffer,
    entity_slots_buffer: wgpu::Buffer,
    globals: PbrGlobals,
    table: PbrTable,
    /// Map from canonical material name (lowercase) -> material slot index.
    slots_by_name: BTreeMap<String, u32>,
    /// Currently uploaded dynamic packs (canonical name -> cached `Arc` identity).
    loaded_packs: BTreeMap<String, std::sync::Arc<PbrTexturePack>>,
    next_dynamic_layer: u32,
    next_dynamic_slot: u32,
    dirty: bool,
    bind_group_dirty: bool,
}

impl PbrLibrary {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let make_array = |label: &'static str, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: PBR_TEX_SIZE,
                    height: PBR_TEX_SIZE,
                    depth_or_array_layers: PBR_MAX_LAYERS,
                },
                mip_level_count: PBR_MIP_LEVELS,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };

        let albedo_tex = make_array("cadio pbr albedo", wgpu::TextureFormat::Rgba8UnormSrgb);
        let normal_tex = make_array("cadio pbr normal", wgpu::TextureFormat::Rgba8Unorm);
        let mra_tex = make_array("cadio pbr mra", wgpu::TextureFormat::Rgba8Unorm);

        static BUILTINS: std::sync::LazyLock<Vec<PbrTexturePack>> =
            std::sync::LazyLock::new(build_builtin_packs);
        for (layer, pack) in BUILTINS.iter().enumerate() {
            upload_layer_mips(queue, &albedo_tex, layer as u32, &pack.albedo_mips);
            upload_layer_mips(queue, &normal_tex, layer as u32, &pack.normal_mips);
            upload_layer_mips(queue, &mra_tex, layer as u32, &pack.mra_mips);
        }

        let array_view_desc = wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        };
        let albedo_view = albedo_tex.create_view(&array_view_desc);
        let normal_view = normal_tex.create_view(&array_view_desc);
        let mra_view = mra_tex.create_view(&array_view_desc);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cadio pbr sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let table = PbrTable::default();
        let globals = PbrGlobals::default();
        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio pbr globals"),
            size: std::mem::size_of::<PbrGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&globals_buffer, 0, bytemuck::bytes_of(&globals));
        let materials_buffer = storage_buffer(
            device,
            "cadio pbr materials",
            (table.materials.len() * std::mem::size_of::<PbrMaterialGpu>()) as u64,
        );
        queue.write_buffer(&materials_buffer, 0, bytemuck::cast_slice(&table.materials));
        let entity_slots_buffer = storage_buffer(
            device,
            "cadio pbr entity slots",
            (table.entity_slots.len() * std::mem::size_of::<u32>()) as u64,
        );
        queue.write_buffer(
            &entity_slots_buffer,
            0,
            bytemuck::cast_slice(&table.entity_slots),
        );

        let mut slots_by_name = BTreeMap::new();
        for (i, preset) in MaterialPreset::ALL.iter().enumerate() {
            slots_by_name.insert(preset.as_str().to_owned(), (i + 1) as u32);
        }

        Self {
            albedo_tex,
            normal_tex,
            mra_tex,
            albedo_view,
            normal_view,
            mra_view,
            sampler,
            globals_buffer,
            materials_buffer,
            entity_slots_buffer,
            globals,
            table,
            slots_by_name,
            loaded_packs: BTreeMap::new(),
            next_dynamic_layer: BUILTINS.len() as u32,
            next_dynamic_slot: (MaterialPreset::ALL.len() + 1) as u32,
            dirty: false,
            bind_group_dirty: false,
        }
    }

    pub(crate) fn albedo_view(&self) -> &wgpu::TextureView {
        &self.albedo_view
    }

    pub(crate) fn normal_view(&self) -> &wgpu::TextureView {
        &self.normal_view
    }

    pub(crate) fn mra_view(&self) -> &wgpu::TextureView {
        &self.mra_view
    }

    pub(crate) fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    pub(crate) fn globals_buffer(&self) -> &wgpu::Buffer {
        &self.globals_buffer
    }

    pub(crate) fn materials_buffer(&self) -> &wgpu::Buffer {
        &self.materials_buffer
    }

    pub(crate) fn entity_slots_buffer(&self) -> &wgpu::Buffer {
        &self.entity_slots_buffer
    }

    pub(crate) fn take_bind_group_dirty(&mut self) -> bool {
        std::mem::take(&mut self.bind_group_dirty)
    }

    /// Update global material slot 0 from a built-in preset.
    pub(crate) fn set_global_preset(&mut self, preset: MaterialPreset) {
        let gpu = preset.gpu_material();
        if self.table.materials[0].base_color_roughness != gpu.base_color_roughness
            || self.table.materials[0].params != gpu.params
            || self.table.materials[0].layer_flags != gpu.layer_flags
        {
            self.table.materials[0] = gpu;
            self.dirty = true;
        }
    }

    /// Update global material slot 0 by canonical material name (built-in or loaded pack).
    pub(crate) fn set_global_by_name(&mut self, name: &str) -> bool {
        let key = name.trim().to_ascii_lowercase();
        let Some(&slot) = self.slots_by_name.get(&key) else {
            return false;
        };
        let gpu = self.table.materials[slot as usize];
        self.table.materials[0] = gpu;
        self.dirty = true;
        true
    }

    /// Assign a material by name (built-in or loaded pack) to a 1-based entity index.
    /// Pass `None` to clear the override and inherit the global material.
    pub(crate) fn set_entity_material(&mut self, entity_index: u32, name: Option<&str>) -> bool {
        let idx = entity_index as usize;
        let slot = match name {
            None => 0u32,
            Some(name) => {
                let key = name.trim().to_ascii_lowercase();
                let Some(&s) = self.slots_by_name.get(&key) else {
                    return false;
                };
                s
            }
        };
        if self.table.set_entity_slot(idx, slot) {
            self.dirty = true;
        }
        true
    }

    /// Clear all per-entity material overrides.
    pub(crate) fn clear_entity_materials(&mut self) {
        if self.table.entity_slots.iter().any(|&slot| slot != 0) {
            self.table.entity_slots.fill(0);
            self.dirty = true;
        }
    }

    pub(crate) fn apply_entity_materials(
        &mut self,
        scene: &[cadio_viewer::SceneEntity],
        overrides: &BTreeMap<String, String>,
    ) {
        self.clear_entity_materials();
        for (i, entity) in scene.iter().filter(|e| super::drawn(e)).enumerate() {
            if let Some(name) = overrides.get(&entity.id.to_string()) {
                self.set_entity_material((i + 1) as u32, Some(name));
            }
        }
    }

    /// Reconcile the dynamic GPU texture array layers with the active session's `packs`.
    ///
    /// When every key and `Arc` pointer already matches, this is an O(N) no-op with zero uploads.
    /// Switching tabs or replacing any pack resets dynamic slots and uploads only the active
    /// session's packs, preventing cross-tab texture reuse or capacity exhaustion.
    pub(crate) fn sync_packs(
        &mut self,
        queue: &wgpu::Queue,
        packs: &BTreeMap<String, crate::session::LoadedPbrPack>,
        unit_scale_mm: f32,
    ) {
        let scale = if unit_scale_mm.is_finite() && unit_scale_mm > 0.0 {
            unit_scale_mm
        } else {
            1.0
        };
        if (self.globals.unit_scale_mm[0] - scale).abs() > 1e-6 {
            self.globals.unit_scale_mm[0] = scale;
            self.dirty = true;
        }
        let up_to_date = self.loaded_packs.len() == packs.len()
            && packs.iter().all(|(name, loaded)| {
                self.loaded_packs
                    .get(name)
                    .is_some_and(|cached| std::sync::Arc::ptr_eq(cached, &loaded.pack))
            });
        if up_to_date {
            return;
        }
        let builtin_count = MaterialPreset::ALL.len();
        self.slots_by_name
            .retain(|_, slot| (*slot as usize) <= builtin_count);
        for material in &mut self.table.materials[(builtin_count + 1)..] {
            *material = PbrMaterialGpu::default();
        }
        self.loaded_packs.clear();
        self.next_dynamic_layer = (PBR_MAX_LAYERS as usize - PBR_MAX_DYNAMIC_PACKS) as u32;
        self.next_dynamic_slot = (builtin_count + 1) as u32;
        self.dirty = true;

        for loaded in packs.values() {
            let _ = self.register_pack(queue, &loaded.pack);
        }
    }

    /// Upload an external [`PbrTexturePack`] into the next available GPU layer and slot.
    /// Re-uploading a pack with an existing dynamic name replaces its layer in place.
    pub(crate) fn register_pack(
        &mut self,
        queue: &wgpu::Queue,
        pack: &std::sync::Arc<PbrTexturePack>,
    ) -> Result<u32, String> {
        let key = pack.name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Err("PBR material pack name must not be empty".to_owned());
        }
        if let Some(&existing_slot) = self.slots_by_name.get(&key) {
            let existing_layer = self.table.materials[existing_slot as usize].layer_flags[0];
            let is_builtin = (existing_slot as usize) <= MaterialPreset::ALL.len();
            if is_builtin {
                return Err(format!("cannot overwrite built-in material `{key}`"));
            }
            upload_layer_mips(queue, &self.albedo_tex, existing_layer, &pack.albedo_mips);
            upload_layer_mips(queue, &self.normal_tex, existing_layer, &pack.normal_mips);
            upload_layer_mips(queue, &self.mra_tex, existing_layer, &pack.mra_mips);
            self.table.materials[existing_slot as usize] = pack.gpu_material(existing_layer);
            self.loaded_packs.insert(key, std::sync::Arc::clone(pack));
            self.dirty = true;
            return Ok(existing_slot);
        }
        if self.next_dynamic_layer >= PBR_MAX_LAYERS {
            return Err(format!(
                "PBR texture array capacity ({PBR_MAX_LAYERS} layers) reached"
            ));
        }
        let layer = self.next_dynamic_layer;
        let slot = self.next_dynamic_slot;
        self.next_dynamic_layer += 1;
        self.next_dynamic_slot += 1;

        upload_layer_mips(queue, &self.albedo_tex, layer, &pack.albedo_mips);
        upload_layer_mips(queue, &self.normal_tex, layer, &pack.normal_mips);
        upload_layer_mips(queue, &self.mra_tex, layer, &pack.mra_mips);
        self.table.ensure_material(slot as usize);
        self.table.materials[slot as usize] = pack.gpu_material(layer);
        self.loaded_packs
            .insert(key.clone(), std::sync::Arc::clone(pack));
        self.slots_by_name.insert(key, slot);
        self.dirty = true;
        Ok(slot)
    }

    /// Whether the active global material or any entity override uses a textured PBR material.
    pub(crate) fn has_textured_material(&self) -> bool {
        if (self.table.materials[0].layer_flags[1] & FLAG_TEXTURED) != 0 {
            return true;
        }
        self.table.entity_slots.iter().any(|&slot| {
            slot != 0
                && self
                    .table
                    .materials
                    .get(slot as usize)
                    .is_some_and(|m| (m.layer_flags[1] & FLAG_TEXTURED) != 0)
        })
    }

    pub(crate) fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let materials_size =
            (self.table.materials.len() * std::mem::size_of::<PbrMaterialGpu>()) as u64;
        let slots_size = (self.table.entity_slots.len() * std::mem::size_of::<u32>()) as u64;
        let mut reallocated = false;
        if self.materials_buffer.size() != materials_size {
            self.materials_buffer = storage_buffer(device, "cadio pbr materials", materials_size);
            reallocated = true;
            self.dirty = true;
        }
        if self.entity_slots_buffer.size() != slots_size {
            self.entity_slots_buffer = storage_buffer(device, "cadio pbr entity slots", slots_size);
            reallocated = true;
            self.dirty = true;
        }
        if self.dirty {
            queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&self.globals));
            queue.write_buffer(
                &self.materials_buffer,
                0,
                bytemuck::cast_slice(&self.table.materials),
            );
            queue.write_buffer(
                &self.entity_slots_buffer,
                0,
                bytemuck::cast_slice(&self.table.entity_slots),
            );
            self.dirty = false;
        }
        if reallocated {
            self.bind_group_dirty = true;
        }
    }
}

fn upload_layer_mips(queue: &wgpu::Queue, texture: &wgpu::Texture, layer: u32, mips: &[u8]) {
    let mut offset = 0usize;
    for level in 0..PBR_MIP_LEVELS {
        let dim = PBR_TEX_SIZE >> level;
        let byte_len = (dim * dim * 4) as usize;
        let slice = &mips[offset..offset + byte_len];
        offset += byte_len;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            slice,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(dim * 4),
                rows_per_image: Some(dim),
            },
            wgpu::Extent3d {
                width: dim,
                height: dim,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// Load an external PBR texture pack from a directory on disk.
///
/// Compatible with Comfy Tatami (`albedo`/`base_color`, `normal`, `roughness`, `ao`, `height`),
/// AmbientCG (`*_Color`, `*_NormalDX`/`*_NormalGL`, `*_Roughness`, `*_AmbientOcclusion`), and
/// Poly Haven (`*_diff_*`, `*_nor_dx_*`/`*_nor_gl_*`, `*_rough_*`, `*_ao_*`).
pub fn load_pbr_pack_from_dir(
    dir: &Path,
    override_name: Option<&str>,
) -> Result<PbrTexturePack, String> {
    if !dir.is_dir() {
        return Err(format!(
            "PBR texture pack path is not a directory: {}",
            dir.display()
        ));
    }
    let root = std::fs::canonicalize(dir)
        .map_err(|e| format!("failed to resolve {}: {e}", dir.display()))?;
    let confine = |path: &Path| -> Result<PathBuf, String> {
        let resolved = std::fs::canonicalize(path)
            .map_err(|e| format!("failed to resolve {}: {e}", path.display()))?;
        if !resolved.starts_with(&root) {
            return Err(format!(
                "PBR pack entry {} resolves outside pack directory {}",
                path.display(),
                root.display()
            ));
        }
        Ok(resolved)
    };

    let manifest_path = root.join("material.json");
    let manifest: PbrPackManifest = if manifest_path.symlink_metadata().is_ok() {
        let resolved_manifest = confine(&manifest_path)?;
        let text = std::fs::read_to_string(&resolved_manifest)
            .map_err(|e| format!("failed to read {}: {e}", resolved_manifest.display()))?;
        serde_json::from_str(&text)
            .map_err(|e| format!("invalid {}: {e}", resolved_manifest.display()))?
    } else {
        PbrPackManifest::default()
    };

    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let entries =
        std::fs::read_dir(&root).map_err(|e| format!("failed to list {}: {e}", root.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg")
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            let resolved = confine(&path)?;
            if resolved.is_file() {
                files.push((stem.to_ascii_lowercase(), resolved));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let matches_role = |stem: &str, pat: &str| -> bool {
        let tokens: Vec<&str> = stem
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let pat_tokens: Vec<&str> = pat
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        if pat_tokens.is_empty() || tokens.len() < pat_tokens.len() {
            return false;
        }
        tokens
            .windows(pat_tokens.len())
            .any(|w| w == pat_tokens.as_slice())
    };

    let find_map = |patterns: &[&str]| -> Option<PathBuf> {
        for pat in patterns {
            if let Some((_, p)) = files.iter().find(|(stem, _)| stem == pat) {
                return Some(p.clone());
            }
        }
        for pat in patterns {
            if let Some((_, p)) = files.iter().find(|(stem, _)| matches_role(stem, pat)) {
                return Some(p.clone());
            }
        }
        None
    };

    let albedo_path = find_map(&["albedo", "base_color", "basecolor", "color", "diff"]);
    let normal_dx_path = find_map(&["normal_dx", "normaldx", "nor_dx"]);
    let normal_gl_path = find_map(&["normal_gl", "normalgl", "nor_gl"]);
    let normal_generic_path = find_map(&["normal", "nor"]);
    let roughness_path = find_map(&["roughness", "rough"]);
    let ao_path = find_map(&["ao", "ambient_occlusion", "ambientocclusion", "occ"]);
    let height_path = find_map(&["height", "disp", "displacement"]);

    if albedo_path.is_none()
        && normal_dx_path.is_none()
        && normal_gl_path.is_none()
        && normal_generic_path.is_none()
        && roughness_path.is_none()
    {
        return Err(format!(
            "no recognizable PBR maps (albedo/normal/roughness) found in {}",
            dir.display()
        ));
    }

    let (normal_path, inferred_dx) = if let Some(p) = normal_dx_path {
        (Some(p), true)
    } else if let Some(p) = normal_gl_path {
        (Some(p), false)
    } else if let Some(p) = normal_generic_path {
        // Comfy Tatami and DirectX toolchains emit `normal.png` in DirectX Y-down convention.
        (Some(p), true)
    } else {
        (None, false)
    };

    let flip_normal_y = match manifest
        .normal_convention
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("dx" | "directx") => true,
        Some("gl" | "opengl") => false,
        _ => inferred_dx,
    };

    let albedo_base = match albedo_path {
        Some(ref p) => load_rgba_resized(p)?,
        None => fill_texels(200, 200, 200, 255),
    };
    let normal_base = match normal_path {
        Some(ref p) => load_rgba_resized(p)?,
        None => fill_texels(128, 128, 255, 255),
    };
    let rough_base = match roughness_path {
        Some(ref p) => load_gray_resized(p)?,
        None => vec![140u8; (PBR_TEX_SIZE * PBR_TEX_SIZE) as usize],
    };
    let ao_base = match ao_path {
        Some(ref p) => load_gray_resized(p)?,
        None => vec![255u8; (PBR_TEX_SIZE * PBR_TEX_SIZE) as usize],
    };
    let height_base = match height_path {
        Some(ref p) => load_gray_resized(p)?,
        None => vec![128u8; (PBR_TEX_SIZE * PBR_TEX_SIZE) as usize],
    };

    let mut mra_base = Vec::with_capacity((PBR_TEX_SIZE * PBR_TEX_SIZE * 4) as usize);
    for i in 0..(PBR_TEX_SIZE * PBR_TEX_SIZE) as usize {
        mra_base.push(rough_base[i]);
        mra_base.push(ao_base[i]);
        mra_base.push(height_base[i]);
        mra_base.push(255);
    }

    let default_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("custom_pbr")
        .to_ascii_lowercase();
    let name = override_name
        .map(|s| s.trim().to_ascii_lowercase())
        .or_else(|| manifest.name.map(|s| s.trim().to_ascii_lowercase()))
        .unwrap_or(default_name);

    Ok(PbrTexturePack {
        name,
        source_dir: Some(dir.to_path_buf()),
        albedo_mips: build_mip_chain(&albedo_base, MipFilter::Srgb),
        normal_mips: build_mip_chain(&normal_base, MipFilter::Normal),
        mra_mips: build_mip_chain(&mra_base, MipFilter::Linear),
        base_tint: manifest.base_tint.unwrap_or([1.0, 1.0, 1.0]),
        roughness_scale: manifest.roughness_scale.unwrap_or(1.0),
        metallic: manifest.metallic.unwrap_or(0.0),
        tile_mm: manifest.tile_mm.unwrap_or(40.0),
        normal_strength: manifest.normal_strength.unwrap_or(0.8),
        ao_strength: manifest.ao_strength.unwrap_or(0.75),
        flip_normal_y,
    })
}

fn load_rgba_resized(path: &Path) -> Result<Vec<u8>, String> {
    let img = image::open(path)
        .map_err(|e| format!("failed to decode {}: {e}", path.display()))?
        .resize_exact(PBR_TEX_SIZE, PBR_TEX_SIZE, FilterType::Triangle)
        .to_rgba8();
    Ok(img.into_raw())
}

fn load_gray_resized(path: &Path) -> Result<Vec<u8>, String> {
    let img = image::open(path)
        .map_err(|e| format!("failed to decode {}: {e}", path.display()))?
        .resize_exact(PBR_TEX_SIZE, PBR_TEX_SIZE, FilterType::Triangle)
        .to_luma8();
    Ok(img.into_raw())
}

fn fill_texels(r: u8, g: u8, b: u8, a: u8) -> Vec<u8> {
    let n = (PBR_TEX_SIZE * PBR_TEX_SIZE) as usize;
    let mut out = Vec::with_capacity(n * 4);
    for _ in 0..n {
        out.extend_from_slice(&[r, g, b, a]);
    }
    out
}

#[derive(Clone, Copy)]
enum MipFilter {
    Linear,
    Srgb,
    Normal,
}

fn srgb_u8_to_linear(byte: u8) -> f32 {
    let s = byte as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_u8(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Generate a 5-level mipmap chain from a `PBR_TEX_SIZE × PBR_TEX_SIZE` RGBA8 base image.
fn build_mip_chain(base: &[u8], filter: MipFilter) -> Vec<u8> {
    let mut total_bytes = 0usize;
    for level in 0..PBR_MIP_LEVELS {
        let d = (PBR_TEX_SIZE >> level) as usize;
        total_bytes += d * d * 4;
    }
    let mut out = Vec::with_capacity(total_bytes);
    out.extend_from_slice(base);

    let mut prev = base.to_vec();
    let mut prev_dim = PBR_TEX_SIZE as usize;
    for _level in 1..PBR_MIP_LEVELS {
        let next_dim = prev_dim / 2;
        let mut next = vec![0u8; next_dim * next_dim * 4];
        for y in 0..next_dim {
            for x in 0..next_dim {
                let mut acc = [0.0f32; 4];
                for dy in 0..2 {
                    for dx in 0..2 {
                        let idx = ((y * 2 + dy) * prev_dim + (x * 2 + dx)) * 4;
                        match filter {
                            MipFilter::Srgb => {
                                for c in 0..3 {
                                    acc[c] += srgb_u8_to_linear(prev[idx + c]);
                                }
                                acc[3] += prev[idx + 3] as f32;
                            }
                            MipFilter::Linear | MipFilter::Normal => {
                                for c in 0..4 {
                                    acc[c] += prev[idx + c] as f32;
                                }
                            }
                        }
                    }
                }
                let dst = (y * next_dim + x) * 4;
                match filter {
                    MipFilter::Normal => {
                        let nx = acc[0] * 0.25 / 255.0 * 2.0 - 1.0;
                        let ny = acc[1] * 0.25 / 255.0 * 2.0 - 1.0;
                        let nz = acc[2] * 0.25 / 255.0 * 2.0 - 1.0;
                        let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
                        next[dst] =
                            ((nx / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                        next[dst + 1] =
                            ((ny / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                        next[dst + 2] =
                            ((nz / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                        next[dst + 3] = 255;
                    }
                    MipFilter::Srgb => {
                        for c in 0..3 {
                            next[dst + c] = linear_to_srgb_u8(acc[c] * 0.25);
                        }
                        next[dst + 3] = (acc[3] * 0.25).round().clamp(0.0, 255.0) as u8;
                    }
                    MipFilter::Linear => {
                        for c in 0..4 {
                            next[dst + c] = (acc[c] * 0.25).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
        }
        out.extend_from_slice(&next);
        prev = next;
        prev_dim = next_dim;
    }
    out
}

// --- Deterministic Seamless Procedural Engineering PBR Generators ---

fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// Seamless tileable value noise over `[0, period_x) × [0, period_y)`.
fn tile_noise(u: f32, v: f32, period_x: i32, period_y: i32, seed: u32) -> f32 {
    let fx = u.rem_euclid(1.0) * period_x as f32;
    let fy = v.rem_euclid(1.0) * period_y as f32;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let x1 = (x0 + 1).rem_euclid(period_x);
    let y1 = (y0 + 1).rem_euclid(period_y);
    let x0 = x0.rem_euclid(period_x);
    let y0 = y0.rem_euclid(period_y);
    let a = hash2(x0, y0, seed);
    let b = hash2(x1, y0, seed);
    let c = hash2(x0, y1, seed);
    let d = hash2(x1, y1, seed);
    let ab = a + (b - a) * sx;
    let cd = c + (d - c) * sx;
    ab + (cd - ab) * sy
}

fn height_to_normal_and_ao(height: &[f32], dim: usize, strength: f32) -> (Vec<u8>, Vec<u8>) {
    let mut normals = Vec::with_capacity(dim * dim * 4);
    let mut ao = Vec::with_capacity(dim * dim);
    for y in 0..dim {
        let ym = (y + dim - 1) % dim;
        let yp = (y + 1) % dim;
        for x in 0..dim {
            let xm = (x + dim - 1) % dim;
            let xp = (x + 1) % dim;
            let h_c = height[y * dim + x];
            let dx = (height[y * dim + xp] - height[y * dim + xm]) * strength;
            let dy = (height[yp * dim + x] - height[ym * dim + x]) * strength;
            let nx = -dx;
            let ny = -dy;
            let nz = 1.0f32;
            let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
            normals.push(((nx / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
            normals.push(((ny / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
            normals.push(((nz / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
            normals.push(255);

            let avg = 0.25
                * (height[ym * dim + x]
                    + height[yp * dim + x]
                    + height[y * dim + xm]
                    + height[y * dim + xp]);
            let cavity = (avg - h_c).max(0.0) * 2.4;
            let ao_val = (1.0 - cavity).clamp(0.35, 1.0);
            ao.push((ao_val * 255.0).round() as u8);
        }
    }
    (normals, ao)
}

fn pack_procedural(
    preset: MaterialPreset,
    albedo: Vec<u8>,
    height: &[f32],
    roughness: &[f32],
    normal_slope: f32,
) -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let (normals, ao) = height_to_normal_and_ao(height, dim, normal_slope);
    let mut mra = Vec::with_capacity(dim * dim * 4);
    for i in 0..dim * dim {
        mra.push((roughness[i].clamp(0.04, 1.0) * 255.0).round() as u8);
        mra.push(ao[i]);
        mra.push((height[i].clamp(0.0, 1.0) * 255.0).round() as u8);
        mra.push(255);
    }
    let gpu = preset.gpu_material();
    PbrTexturePack {
        name: preset.as_str().to_owned(),
        source_dir: None,
        albedo_mips: build_mip_chain(&albedo, MipFilter::Srgb),
        normal_mips: build_mip_chain(&normals, MipFilter::Normal),
        mra_mips: build_mip_chain(&mra, MipFilter::Linear),
        base_tint: [1.0, 1.0, 1.0],
        roughness_scale: 1.0,
        metallic: gpu.params[0],
        tile_mm: gpu.params[1],
        normal_strength: gpu.params[2],
        ao_strength: gpu.params[3],
        flip_normal_y: false,
    }
}

fn build_builtin_packs() -> Vec<PbrTexturePack> {
    vec![
        gen_brushed_aluminum(),
        gen_anodized_black(),
        gen_carbon_fiber(),
        gen_matte_abs(),
        gen_knurled_steel(),
        gen_rubber_grip(),
        gen_cast_iron(),
        gen_neutral_anodized(),
        gen_polished_metal(),
    ]
}

fn gen_brushed_aluminum() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let streak = 0.55 * tile_noise(u, v, 4, 128, 11)
                + 0.30 * tile_noise(u, v, 8, 256, 23)
                + 0.15 * tile_noise(u, v, 2, 64, 37);
            let i = y * dim + x;
            height[i] = streak;
            rough[i] = 0.26 + 0.18 * streak;
            let lum = (204.0 + 26.0 * (streak - 0.5)).clamp(175.0, 235.0) as u8;
            albedo.extend_from_slice(&[lum, lum.saturating_add(2), lum.saturating_add(5), 255]);
        }
    }
    pack_procedural(
        MaterialPreset::BrushedAluminum,
        albedo,
        &height,
        &rough,
        2.2,
    )
}

fn gen_anodized_black() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let grain = 0.6 * tile_noise(u, v, 64, 64, 41) + 0.4 * tile_noise(u, v, 128, 128, 53);
            let i = y * dim + x;
            height[i] = grain;
            rough[i] = 0.46 + 0.14 * grain;
            let c = (36.0 + 12.0 * (grain - 0.5)).clamp(24.0, 56.0) as u8;
            albedo.extend_from_slice(&[c, c + 1, c + 3, 255]);
        }
    }
    pack_procedural(MaterialPreset::AnodizedBlack, albedo, &height, &rough, 1.8)
}

fn gen_carbon_fiber() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    let cells = 16.0f32;
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let gx = u * cells;
            let gy = v * cells;
            let ix = gx.floor() as i32;
            let iy = gy.floor() as i32;
            let fx = gx - gx.floor();
            let fy = gy - gy.floor();
            // 2x2 twill weave phase
            let warp = ((ix + iy).rem_euclid(4)) < 2;
            let (along, across) = if warp { (fx, fy) } else { (fy, fx) };
            let arch = (along * std::f32::consts::PI).sin().powf(0.65);
            let edge_gap = (across * std::f32::consts::PI).sin().powf(0.45);
            let fiber_striation =
                0.08 * ((across * 10.0 * std::f32::consts::TAU).sin() * 0.5 + 0.5);
            let h = (0.15 + 0.85 * arch * edge_gap + fiber_striation).clamp(0.0, 1.0);
            let i = y * dim + x;
            height[i] = h;
            rough[i] = if warp {
                0.24 + 0.18 * (1.0 - h)
            } else {
                0.34 + 0.20 * (1.0 - h)
            };
            let base = if warp { 44.0 } else { 32.0 };
            let c = (base + 22.0 * h).clamp(18.0, 76.0) as u8;
            albedo.extend_from_slice(&[c, c + 1, c + 2, 255]);
        }
    }
    pack_procedural(MaterialPreset::CarbonFiber, albedo, &height, &rough, 4.0)
}

fn gen_matte_abs() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let mold = 0.50 * tile_noise(u, v, 32, 32, 71)
                + 0.35 * tile_noise(u, v, 96, 96, 83)
                + 0.15 * tile_noise(u, v, 16, 16, 97);
            let i = y * dim + x;
            height[i] = mold;
            rough[i] = 0.56 + 0.16 * mold;
            let c = (74.0 + 14.0 * (mold - 0.5)).clamp(58.0, 92.0) as u8;
            albedo.extend_from_slice(&[c, c + 3, c + 8, 255]);
        }
    }
    pack_procedural(MaterialPreset::MatteAbs, albedo, &height, &rough, 2.0)
}

fn gen_knurled_steel() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    let pitch = 16.0f32;
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let d1 = ((u + v) * pitch).rem_euclid(1.0);
            let d2 = ((u - v) * pitch).rem_euclid(1.0);
            let p1 = 1.0 - (2.0 * d1 - 1.0).abs();
            let p2 = 1.0 - (2.0 * d2 - 1.0).abs();
            let pyramid = p1.min(p2);
            let micro = 0.05 * tile_noise(u, v, 64, 64, 109);
            let h = (pyramid + micro).clamp(0.0, 1.0);
            let i = y * dim + x;
            height[i] = h;
            rough[i] = 0.28 + 0.32 * (1.0 - pyramid);
            let c = (140.0 + 75.0 * h).clamp(110.0, 224.0) as u8;
            albedo.extend_from_slice(&[c, c + 2, c + 5, 255]);
        }
    }
    pack_procedural(MaterialPreset::KnurledSteel, albedo, &height, &rough, 6.0)
}

fn gen_rubber_grip() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let stipple =
                0.65 * tile_noise(u, v, 48, 48, 131) + 0.35 * tile_noise(u, v, 128, 128, 149);
            let i = y * dim + x;
            height[i] = stipple;
            rough[i] = 0.78 + 0.14 * stipple;
            let c = (30.0 + 10.0 * (stipple - 0.5)).clamp(20.0, 44.0) as u8;
            albedo.extend_from_slice(&[c, c, c + 2, 255]);
        }
    }
    pack_procedural(MaterialPreset::RubberGrip, albedo, &height, &rough, 2.8)
}

fn gen_cast_iron() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let pit = 0.50 * tile_noise(u, v, 32, 32, 163)
                + 0.35 * tile_noise(u, v, 96, 96, 179)
                + 0.15 * tile_noise(u, v, 16, 16, 191);
            let i = y * dim + x;
            height[i] = pit;
            rough[i] = 0.56 + 0.22 * (1.0 - pit);
            let c = (50.0 + 22.0 * pit).clamp(36.0, 80.0) as u8;
            albedo.extend_from_slice(&[c, c + 1, c + 3, 255]);
        }
    }
    pack_procedural(MaterialPreset::CastIron, albedo, &height, &rough, 4.2)
}

fn gen_neutral_anodized() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let bead = 0.6 * tile_noise(u, v, 80, 80, 211) + 0.4 * tile_noise(u, v, 160, 160, 223);
            let i = y * dim + x;
            height[i] = bead;
            rough[i] = 0.38 + 0.10 * bead;
            let c = (242.0 + 12.0 * (bead - 0.5)).clamp(228.0, 255.0) as u8;
            albedo.extend_from_slice(&[c, c, c, 255]);
        }
    }
    pack_procedural(MaterialPreset::AnodizedRed, albedo, &height, &rough, 1.5)
}

fn gen_polished_metal() -> PbrTexturePack {
    let dim = PBR_TEX_SIZE as usize;
    let mut albedo = Vec::with_capacity(dim * dim * 4);
    let mut height = vec![0.0f32; dim * dim];
    let mut rough = vec![0.0f32; dim * dim];
    for y in 0..dim {
        let v = y as f32 / dim as f32;
        for x in 0..dim {
            let u = x as f32 / dim as f32;
            let lap = 0.65 * tile_noise(u, v, 8, 96, 239) + 0.35 * tile_noise(u, v, 32, 32, 251);
            let i = y * dim + x;
            height[i] = lap;
            rough[i] = 0.14 + 0.08 * lap;
            let c = (246.0 + 8.0 * (lap - 0.5)).clamp(235.0, 255.0) as u8;
            albedo.extend_from_slice(&[c, c, c, 255]);
        }
    }
    pack_procedural(MaterialPreset::PolishedBrass, albedo, &height, &rough, 0.9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_preset_roundtrips_and_wgsl_layout_matches() {
        assert_eq!(std::mem::size_of::<PbrMaterialGpu>(), 48);
        assert_eq!(std::mem::size_of::<PbrGlobals>(), 16);
        for &preset in MaterialPreset::ALL {
            assert_eq!(MaterialPreset::parse(preset.as_str()), Some(preset));
            assert_eq!(
                MaterialPreset::parse(&format!("  {}  ", preset.as_str().to_ascii_uppercase())),
                Some(preset)
            );
        }
        assert_eq!(MaterialPreset::parse("unknown"), None);
        assert_eq!(MaterialPreset::default(), MaterialPreset::Clay);
    }

    #[test]
    fn entity_slots_grow_with_no_fixed_cap() {
        let mut table = PbrTable::default();
        let entries = [
            (0usize, 7u32),
            (255, 19),
            (530, 2),
            (50_000, 23),
            (1_000_000, 17),
        ];
        for &(index, slot) in &entries {
            assert!(table.set_entity_slot(index, slot));
            assert_eq!(table.entity_slot(index), Some(slot), "entity {index}");
        }
        for &(index, slot) in &entries {
            assert_eq!(
                table.entity_slot(index),
                Some(slot),
                "entity {index} stayed intact"
            );
        }
        table.ensure_material(10_000);
        table.materials[10_000] = MaterialPreset::KnurledSteel.gpu_material();
        assert_eq!(
            table.materials[10_000],
            MaterialPreset::KnurledSteel.gpu_material()
        );
    }

    #[test]
    fn builtin_procedural_packs_have_exact_mip_sizes_and_valid_normals() {
        let packs = build_builtin_packs();
        assert_eq!(packs.len(), BUILTIN_TEXTURE_LAYERS);
        let expected_bytes: usize = (0..PBR_MIP_LEVELS)
            .map(|l| {
                let d = (PBR_TEX_SIZE >> l) as usize;
                d * d * 4
            })
            .sum();
        for pack in &packs {
            assert_eq!(pack.albedo_mips.len(), expected_bytes);
            assert_eq!(pack.normal_mips.len(), expected_bytes);
            assert_eq!(pack.mra_mips.len(), expected_bytes);
            // Every tangent-space normal Z component must point outward (> 0.5 => > 128).
            for px in pack.normal_mips[..(PBR_TEX_SIZE * PBR_TEX_SIZE * 4) as usize]
                .as_chunks::<4>()
                .0
            {
                assert!(px[2] >= 128, "normal z < 0.5 in {}", pack.name);
            }
        }
    }

    #[test]
    fn external_pbr_pack_loader_handles_comfy_tatami_layout_and_manifest() {
        let dir = std::env::temp_dir().join(format!("cadio-pbr-pack-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let img = image::RgbaImage::from_pixel(32, 32, image::Rgba([180, 120, 90, 255]));
        img.save(dir.join("albedo.png")).unwrap();
        let norm = image::RgbaImage::from_pixel(32, 32, image::Rgba([128, 128, 255, 255]));
        norm.save(dir.join("normal.png")).unwrap();
        let rough = image::GrayImage::from_pixel(32, 32, image::Luma([96]));
        rough.save(dir.join("roughness.png")).unwrap();
        let ao = image::GrayImage::from_pixel(32, 32, image::Luma([220]));
        ao.save(dir.join("ao.png")).unwrap();
        std::fs::write(
            dir.join("material.json"),
            r#"{"name":"copper_brushed","metallic":0.94,"tile_mm":30.0,"normal_convention":"dx"}"#,
        )
        .unwrap();

        let pack = load_pbr_pack_from_dir(&dir, None).expect("pack loads cleanly");
        assert_eq!(pack.name, "copper_brushed");
        assert!((pack.metallic - 0.94).abs() < 1e-6);
        assert!((pack.tile_mm - 30.0).abs() < 1e-6);
        assert!(pack.flip_normal_y);
        assert_eq!(pack.mra_mips[0], 96);
        assert_eq!(pack.mra_mips[1], 220);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn external_pbr_pack_loader_refuses_symlinks_escaping_pack_dir() {
        let base = std::env::temp_dir().join(format!("cadio-pbr-sym-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let outside = base.join("outside");
        let pack_dir = base.join("pack");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&pack_dir).unwrap();

        let secret_img = outside.join("secret.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255]))
            .save(&secret_img)
            .unwrap();
        std::os::unix::fs::symlink(&secret_img, pack_dir.join("albedo.png")).unwrap();

        let err = load_pbr_pack_from_dir(&pack_dir, None)
            .expect_err("symlink pointing outside pack_dir must be rejected");
        assert!(
            err.contains("resolves outside pack directory"),
            "unexpected error: {err}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn role_matching_respects_token_boundaries_and_srgb_mips_filter_in_linear_space() {
        let dir = std::env::temp_dir().join(format!("cadio-pbr-token-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Prefix `nordic` contains substring `nor`; diffuse must not be picked as normal map.
        image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 100, 50, 255]))
            .save(dir.join("nordic_wood_diff_1k.png"))
            .unwrap();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([128, 128, 255, 255]))
            .save(dir.join("nordic_wood_nor_1k.png"))
            .unwrap();
        image::GrayImage::from_pixel(16, 16, image::Luma([150]))
            .save(dir.join("nordic_wood_rough_1k.png"))
            .unwrap();

        let pack = load_pbr_pack_from_dir(&dir, Some("nordic_wood")).expect("pack loads");
        assert_eq!(&pack.albedo_mips[0..3], &[200, 100, 50]);
        assert_eq!(&pack.normal_mips[0..3], &[128, 128, 255]);
        let _ = std::fs::remove_dir_all(&dir);

        // Black/white checker averaged in linear space produces sRGB ~188 (0.5 linear), not 128.
        let dim = PBR_TEX_SIZE as usize;
        let mut checker = Vec::with_capacity(dim * dim * 4);
        for y in 0..dim {
            for x in 0..dim {
                let v = if (x + y) % 2 == 0 { 255 } else { 0 };
                checker.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let mips = build_mip_chain(&checker, MipFilter::Srgb);
        let mip1_first = mips[dim * dim * 4];
        assert!(
            (185..=190).contains(&mip1_first),
            "expected sRGB linear-averaged mip1 ~188, got {mip1_first}"
        );
    }
}
