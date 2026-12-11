/// Static metadata for a Start Surface gallery example under `examples/gallery/`.
pub(crate) struct GalleryExample {
    pub slug: &'static str,
    pub title: &'static str,
    pub file: &'static str,
}

pub(crate) const GALLERY_EXAMPLES: &[GalleryExample] = &[
    GalleryExample {
        slug: "l_bracket",
        title: "L-Bracket",
        file: "l_bracket.cadio",
    },
    GalleryExample {
        slug: "bolted_flange",
        title: "Bolted Flange",
        file: "bolted_flange.cadio",
    },
    GalleryExample {
        slug: "heatsink_housing",
        title: "Heatsink Housing",
        file: "heatsink_housing.cadio",
    },
    GalleryExample {
        slug: "stepped_shaft",
        title: "Stepped Shaft",
        file: "stepped_shaft.cadio",
    },
    GalleryExample {
        slug: "hinge_assembly",
        title: "Hinge Assembly",
        file: "hinge_assembly.cadio",
    },
    GalleryExample {
        slug: "nema17_mount",
        title: "NEMA-17 Mount",
        file: "nema17_mount.cadio",
    },
];

/// Resolve a bundled `examples/gallery/<file>` path across workspace runs, tests, and packaged bundles.
pub(crate) fn resolve_gallery_path(file: &str) -> String {
    let relative = std::path::Path::new("examples").join("gallery").join(file);
    if let Some(path) = crate::distribution::resources().map(|dir| dir.join(&relative))
        && path.is_file()
    {
        return path.to_string_lossy().into_owned();
    }
    if relative.is_file() {
        return std::fs::canonicalize(&relative)
            .unwrap_or(relative)
            .to_string_lossy()
            .into_owned();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for base in [
            exe_dir.join("../Resources"),
            exe_dir.to_path_buf(),
            exe_dir.join(".."),
            exe_dir.join("../.."),
        ] {
            let candidate = base.join("examples").join("gallery").join(file);
            if candidate.is_file() {
                return std::fs::canonicalize(&candidate)
                    .unwrap_or(candidate)
                    .to_string_lossy()
                    .into_owned();
            }
        }
    }
    let manifest_candidate = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("gallery")
        .join(file);
    if manifest_candidate.is_file() {
        return std::fs::canonicalize(&manifest_candidate)
            .unwrap_or(manifest_candidate)
            .to_string_lossy()
            .into_owned();
    }
    relative.to_string_lossy().into_owned()
}
