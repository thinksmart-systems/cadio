//! Studio surface material presets and OpenPBR / Principled BSDF v2 dielectric parameters.

use super::pbr::{FLAG_TEXTURED, FLAG_THIN_WALLED, PbrMaterialGpu};

/// Physical OpenPBR / Principled BSDF v2 dielectric & clearcoat parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DielectricParams {
    /// Index of refraction (`1.52` soda-lime glass, `1.49` PMMA acrylic, `1.50` default).
    pub ior: f32,
    /// Dielectric transmission weight (`0.0` opaque, `1.0` fully transmissive).
    pub transmission: f32,
    /// Linear Beer-Lambert volumetric attenuation colour at [`Self::attenuation_distance`].
    pub attenuation_color: [f32; 3],
    /// Distance in scene units (mm) over which transmitted light attenuates to `attenuation_color`.
    pub attenuation_distance: f32,
    /// Thin-walled sheet mode: skips Snell refraction bending and volumetric absorption.
    pub thin_walled: bool,
    /// Clearcoat layer weight (`0.0..=1.0`, IOR 1.5 dielectric coat).
    pub coat: f32,
    /// Clearcoat perceptual roughness (`0.0..=1.0`).
    pub coat_roughness: f32,
}

impl Default for DielectricParams {
    fn default() -> Self {
        Self {
            ior: 1.50,
            transmission: 0.0,
            attenuation_color: [1.0, 1.0, 1.0],
            attenuation_distance: 1000.0,
            thin_walled: false,
            coat: 0.0,
            coat_roughness: 0.04,
        }
    }
}

/// Studio surface material preset used by the GPU viewport and Studio RT path tracer.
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
    FrostedAcrylic,
    Glass,
    FrostedGlass,
    TintedGlass,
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
        Self::FrostedAcrylic,
        Self::Glass,
        Self::FrostedGlass,
        Self::TintedGlass,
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
            Self::FrostedAcrylic => "frosted_acrylic",
            Self::Glass => "glass",
            Self::FrostedGlass => "frosted_glass",
            Self::TintedGlass => "tinted_glass",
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
            "frosted_acrylic" | "frosted-acrylic" => Some(Self::FrostedAcrylic),
            "glass" => Some(Self::Glass),
            "frosted_glass" | "frosted-glass" => Some(Self::FrostedGlass),
            "tinted_glass" | "tinted-glass" => Some(Self::TintedGlass),
            "carbon_fiber" | "carbon-fiber" => Some(Self::CarbonFiber),
            "matte_abs" | "matte-abs" => Some(Self::MatteAbs),
            "knurled_steel" | "knurled-steel" => Some(Self::KnurledSteel),
            "rubber_grip" | "rubber-grip" => Some(Self::RubberGrip),
            _ => None,
        }
    }

    /// Physical OpenPBR / Principled BSDF v2 dielectric parameters for this preset.
    pub fn dielectric_params(self) -> DielectricParams {
        match self {
            Self::Glass => DielectricParams {
                ior: 1.52,
                transmission: 0.98,
                attenuation_color: [0.94, 0.99, 0.96],
                attenuation_distance: 50.0,
                thin_walled: false,
                coat: 0.0,
                coat_roughness: 0.02,
            },
            Self::FrostedGlass => DielectricParams {
                ior: 1.52,
                transmission: 0.95,
                attenuation_color: [0.92, 0.98, 0.95],
                attenuation_distance: 40.0,
                thin_walled: false,
                coat: 0.0,
                coat_roughness: 0.04,
            },
            Self::TintedGlass => DielectricParams {
                ior: 1.52,
                transmission: 0.96,
                attenuation_color: [0.18, 0.62, 0.54],
                attenuation_distance: 12.0,
                thin_walled: false,
                coat: 0.0,
                coat_roughness: 0.02,
            },
            Self::ClearAcrylic => DielectricParams {
                ior: 1.49,
                transmission: 0.95,
                attenuation_color: [0.94, 0.97, 1.00],
                attenuation_distance: 60.0,
                thin_walled: false,
                coat: 0.25,
                coat_roughness: 0.02,
            },
            Self::FrostedAcrylic => DielectricParams {
                ior: 1.49,
                transmission: 0.92,
                attenuation_color: [0.90, 0.95, 0.99],
                attenuation_distance: 35.0,
                thin_walled: false,
                coat: 0.0,
                coat_roughness: 0.05,
            },
            Self::Acrylic => DielectricParams {
                ior: 1.49,
                transmission: 0.78,
                attenuation_color: [0.35, 0.62, 0.88],
                attenuation_distance: 18.0,
                thin_walled: false,
                coat: 0.35,
                coat_roughness: 0.04,
            },
            _ => DielectricParams::default(),
        }
    }

    /// Whether this preset transmits light through a dielectric interface.
    pub fn is_transmissive(self) -> bool {
        self.dielectric_params().transmission > 0.01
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
            Self::Clay
            | Self::Aluminum
            | Self::Slate
            | Self::Acrylic
            | Self::FrostedAcrylic
            | Self::Glass
            | Self::FrostedGlass
            | Self::TintedGlass => None,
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
            Self::FrostedAcrylic => ([0.84, 0.90, 0.96, 0.32], 0.0),
            Self::Glass => ([0.88, 0.94, 0.92, 0.02], 0.0),
            Self::FrostedGlass => ([0.86, 0.91, 0.90, 0.28], 0.0),
            Self::TintedGlass => ([0.22, 0.56, 0.50, 0.03], 0.0),
            Self::CarbonFiber => ([0.22, 0.23, 0.25, 0.38], 0.08),
            Self::MatteAbs => ([0.28, 0.30, 0.34, 0.64], 0.0),
            Self::KnurledSteel => ([0.72, 0.74, 0.77, 0.40], 0.95),
            Self::RubberGrip => ([0.12, 0.13, 0.14, 0.84], 0.0),
        }
    }

    /// Full GPU material descriptor for this preset.
    pub(crate) fn gpu_material(self) -> PbrMaterialGpu {
        let (base_color_roughness, metallic) = self.studio_uniforms();
        let diel = self.dielectric_params();
        let thin_flag = if diel.thin_walled {
            FLAG_THIN_WALLED
        } else {
            0
        };
        let transmission_params = [diel.transmission, diel.ior, diel.coat, diel.coat_roughness];
        let attenuation = [
            diel.attenuation_color[0],
            diel.attenuation_color[1],
            diel.attenuation_color[2],
            diel.attenuation_distance,
        ];
        match self.texture_layer() {
            None => PbrMaterialGpu {
                base_color_roughness,
                params: [metallic, 0.0, 0.0, 0.0],
                layer_flags: [0, thin_flag, 0, 0],
                transmission_params,
                attenuation,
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
                    layer_flags: [layer, FLAG_TEXTURED | thin_flag, 0, 0],
                    transmission_params,
                    attenuation,
                }
            }
        }
    }
}
