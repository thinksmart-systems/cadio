//! Build only the Rust sources from the exact published Apache-2.0 crate.
//! Never edit the Cargo registry or run an external patch command.
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{env, fs, io::Read, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let name = env!("CARGO_PKG_NAME");
    let package = format!("{name}-{}", env!("CARGO_PKG_VERSION"));
    let archive = format!("{package}.crate");
    for file in [
        &archive[..],
        "sha256",
        "host.patch",
        "../build.rs",
        "../lib.rs",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let bytes = fs::read(archive)?;
    if format!("{:x}", Sha256::digest(&bytes)) != fs::read_to_string("sha256")?.trim() {
        return Err("NSH upstream archive checksum mismatch".into());
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR")?);
    let change = fs::read_to_string("host.patch")?.replace("\r\n", "\n");
    let patch = diffy::Patch::from_str(&change)?;
    let target = match name {
        "nsh-gpu" => "src/lib.rs",
        "nsh-engine" => "src/gpu.rs",
        "nsh-platform-macos" => "src/gpu_view.rs",
        _ => return Err("unexpected host crate".into()),
    };
    let mut applied = false;
    for file in tar::Archive::new(GzDecoder::new(bytes.as_slice())).entries()? {
        let mut file = file?;
        let path = file.path()?.strip_prefix(&package)?.to_owned();
        if !path.starts_with("src") || !file.header().entry_type().is_file() {
            continue;
        }
        if !path
            .components()
            .all(|p| matches!(p, std::path::Component::Normal(_)))
        {
            return Err("unexpected source path".into());
        }
        let mut source = String::new();
        file.read_to_string(&mut source)?;
        if path == std::path::Path::new(target) {
            source = diffy::apply(&source, &patch)?;
            applied = true;
        }
        // include! cannot contain inner module docs. Only the root is included.
        if path == std::path::Path::new("src/lib.rs") {
            if name == "nsh-engine" {
                println!("cargo:rerun-if-changed=native-thread.patch");
                let native = fs::read_to_string("native-thread.patch")?.replace("\r\n", "\n");
                source = diffy::apply(&source, &diffy::Patch::from_str(&native)?)?;
            }
            source = source.replace("//!", "//");
            if name == "nsh-platform-macos" {
                // Crate attributes are mirrored by macos.rs.
                source = source.replace("#![", "//#![");
            }
        }
        let dest = out.join(path);
        fs::create_dir_all(dest.parent().ok_or("invalid source path")?)?;
        fs::write(dest, source)?;
    }
    if !applied {
        return Err("missing NSH patch target".into());
    }
    Ok(())
}
