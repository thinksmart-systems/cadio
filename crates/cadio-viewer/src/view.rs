//! Viewport rendering mode selection.

/// Viewport rendering mode: real-time interactive rasterizer vs progressive Studio RT path tracer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RenderMode {
    /// Default 120fps interactive GPU rasterizer.
    #[default]
    Interactive,
    /// Progressive Monte Carlo GPU path tracer with studio lighting and denoising.
    StudioRt,
}

impl RenderMode {
    /// Canonical lowercase identifier used in commands and serialization.
    pub fn label(self) -> &'static str {
        match self {
            Self::Interactive => "interactive",
            Self::StudioRt => "studio_rt",
        }
    }

    /// Parse a user or command-supplied rendering mode name.
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "interactive" | "raster" | "realtime" => Some(Self::Interactive),
            "studio_rt" | "studio-rt" | "rt" | "pathtrace" | "path_trace" => Some(Self::StudioRt),
            _ => None,
        }
    }
}
