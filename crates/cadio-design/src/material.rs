//! Typed PBR material presets for parts and features.

use std::fmt;

/// Typed PBR material preset or custom loaded pack name.
///
/// Converts into the canonical snake_case string persisted in the document program,
/// so both `Material::BrushedAluminum` and `"brushed_aluminum"` are accepted wherever
/// a material name is expected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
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
    /// A custom material pack or preset identifier.
    Custom(&'static str),
}

impl Material {
    /// Canonical lowercase identifier stored in document programs.
    pub const fn as_str(self) -> &'static str {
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
            Self::Custom(name) => name,
        }
    }

    /// Resolve a variant name (e.g. `"BrushedAluminum"`) to its [`Material`] value.
    pub fn from_variant_name(variant: &str) -> Option<Self> {
        match variant {
            "Clay" => Some(Self::Clay),
            "Aluminum" => Some(Self::Aluminum),
            "Slate" => Some(Self::Slate),
            "Acrylic" => Some(Self::Acrylic),
            "BrushedAluminum" => Some(Self::BrushedAluminum),
            "AnodizedBlack" => Some(Self::AnodizedBlack),
            "AnodizedRed" => Some(Self::AnodizedRed),
            "AnodizedCobalt" => Some(Self::AnodizedCobalt),
            "PolishedBrass" => Some(Self::PolishedBrass),
            "Copper" => Some(Self::Copper),
            "ChromeSteel" => Some(Self::ChromeSteel),
            "CastIron" => Some(Self::CastIron),
            "ClearAcrylic" => Some(Self::ClearAcrylic),
            "CarbonFiber" => Some(Self::CarbonFiber),
            "MatteAbs" => Some(Self::MatteAbs),
            "KnurledSteel" => Some(Self::KnurledSteel),
            "RubberGrip" => Some(Self::RubberGrip),
            _ => None,
        }
    }
}

impl fmt::Display for Material {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<Material> for String {
    fn from(material: Material) -> Self {
        material.as_str().to_owned()
    }
}

impl AsRef<str> for Material {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}
