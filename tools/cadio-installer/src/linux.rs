use super::*;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use tempfile::NamedTempFile;

pub const APP: &str = "Cadio";
pub const EXE: &str = "bin/cadio";
pub const TRIPLE: &str = "unknown-linux-gnu";
const ID: &str = "systems.thinksmart.cadio";
pub fn default_dir(home: &Path) -> PathBuf {
    home.join(".local/opt/cadio")
}
pub fn cache(home: &Path) -> PathBuf {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".cache"))
        .join("cadio")
}
pub fn identity(bundle: &Path) -> Result<BundleIdentity> {
    let info = read(&bundle.join("share/cadio/release.json"))?;
    let mut header = [0; 20];
    File::open(bundle.join(EXE))?.read_exact(&mut header)?;
    let machine = match env::consts::ARCH {
        "aarch64" => 183,
        "x86_64" => 62,
        _ => anyhow::bail!("unsupported architecture"),
    };
    ensure!(
        info["product"] == "cadio"
            && &header[..6] == b"\x7fELF\x02\x01"
            && u16::from_le_bytes([header[18], header[19]]) == machine,
        "incorrect product or ELF architecture"
    );
    let version = info["version"]
        .as_str()
        .context("missing release version")?
        .to_owned();
    let commit = info["commit"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok(BundleIdentity { version, commit })
}
pub fn signature(_: &Path) -> Result<Option<String>> {
    Ok(None)
}
pub fn unpack(archive: &Path, dest: &Path) -> Result<()> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
    for item in tar.entries()? {
        let mut entry = item?;
        let name = entry.path()?;
        ensure!(
            name.starts_with(APP)
                && !name
                    .components()
                    .any(|c| c == std::path::Component::ParentDir),
            "unexpected archive entry"
        );
        let out = dest.join(name);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(out)?;
            continue;
        }
        ensure!(kind.is_file(), "unexpected link or device in archive");
        fs::create_dir_all(out.parent().context("invalid archive path")?)?;
        let mode = if entry.header().mode()? & 0o111 == 0 {
            0o644
        } else {
            0o755
        };
        let mut file = File::create_new(out)?;
        io::copy(&mut entry, &mut file)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}
pub fn copy(source: &Path, dest: &Path) -> Result<()> {
    run(Command::new("cp").args(["-a", "--"]).arg(source).arg(dest))
}

fn refresh(root: &Path) -> Result<()> {
    for (tool, dir) in [
        ("update-mime-database", "mime"),
        ("update-desktop-database", "applications"),
    ] {
        // Some emulators report a missing subprocess as an exit status.
        let path = env::var_os("PATH").unwrap_or_default();
        if !env::split_paths(&path).any(|dir| dir.join(tool).is_file()) {
            eprintln!(
                "Cadio install: {tool} unavailable; refresh {} manually",
                root.join(dir).display()
            );
            continue;
        }
        run(Command::new(tool)
            .arg(root.join(dir))
            .stdout(std::process::Stdio::null()))
        .with_context(|| format!("{tool} could not refresh desktop index"))?;
    }
    Ok(())
}

fn entries(exe: &Path) -> Result<[(String, String); 2]> {
    let path = exe.to_str().context("non UTF-8 path")?;
    ensure!(!path.chars().any(char::is_control), "invalid desktop path");
    let mut escaped = String::new();
    for ch in path.chars() {
        if matches!(ch, '"' | '\\' | '$' | '`') {
            escaped.push('\\')
        }
        if ch == '%' {
            escaped.push('%')
        }
        escaped.push(ch);
    }
    let arg = escaped.replace('\\', "\\\\");
    let icon = path
        .strip_suffix(EXE)
        .context("invalid executable path")?
        .replace('\\', "\\\\");
    let launcher = format!(
        "[Desktop Entry]\nType=Application\nName=Cadio\nComment=Open a Cadio CAD document\nExec=/usr/bin/env \"{arg}\" --nsh %f\nIcon={icon}share/cadio/cadio-icon.svg\nTerminal=false\nStartupWMClass={ID}\nCategories=Graphics;Engineering;3DGraphics;\nMimeType=application/x-cadio;\n"
    );
    let mime = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n  <mime-type type=\"application/x-cadio\"><comment>Cadio CAD document</comment><sub-class-of type=\"text/plain\"/><glob pattern=\"*.cadio\"/></mime-type>\n</mime-info>\n";
    Ok([
        (format!("applications/{ID}.desktop"), launcher),
        (format!("mime/packages/{ID}.xml"), mime.to_owned()),
    ])
}

pub fn register(
    exe: &Path,
    prior: &Value,
    record: &mut Value,
    finish: impl FnOnce(&Value) -> Result<()>,
) -> Result<()> {
    let old = &prior["desktop"];
    let root = old["data_home"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        .filter(|p| p.is_absolute())
        .unwrap_or(
            PathBuf::from(env::var_os("HOME").context("HOME missing")?).join(".local/share"),
        );
    let mut changes: Vec<(PathBuf, NamedTempFile, bool)> = Vec::new();
    let result = (|| {
        let mut hashes = json!({});
        for (name, data) in entries(exe)? {
            let path = root.join(&name);
            let previous = &old["entries"][&name];
            let replacing = path.try_exists()? || path.is_symlink();
            hashes[&name] = json!(format!("{:x}", Sha256::digest(data.as_bytes())));
            if replacing {
                ensure!(
                    regular(&path) && *previous == digest(&path)?,
                    "refusing to replace an unowned or modified desktop file"
                );
                if hashes[&name] == *previous {
                    continue;
                }
            }
            let parent = path.parent().context("missing desktop directory")?;
            fs::create_dir_all(parent)?;
            let mut tmp = NamedTempFile::new_in(parent)?;
            tmp.write_all(data.as_bytes())?;
            tmp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o644))?;
            tmp.as_file().sync_all()?;
            transaction::swap(tmp.path(), &path, replacing)?;
            changes.push((path, tmp, replacing));
            if let Some((_, saved, true)) = changes.last() {
                ensure!(
                    regular(saved.path()) && *previous == digest(saved.path())?,
                    "desktop entry changed during installation"
                );
            }
        }
        if !changes.is_empty() {
            refresh(&root)?
        }
        record["desktop"] = json!({"data_home":root,"entries":hashes});
        finish(record)
    })();
    if result.is_err() && !changes.is_empty() {
        for (path, saved, replacing) in changes.into_iter().rev() {
            if replacing {
                saved.persist(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
        let _ = refresh(&root);
    }
    result
}
