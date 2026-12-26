//! Native Windows installation, verification, ZIP extraction, and CLI shim management.
//!
//! Uses pure safe Rust (`unsafe_code = "forbid"`): validates PE headers (`MZ` + `PE\0\0` +
//! machine architecture), unpacks `.zip` archives with strict path-traversal and symlink refusal,
//! copies bundle trees without spawning external interpreters, and writes an owned `cadio.cmd`
//! shim without requiring symlink elevation.

use super::*;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{FileTypeExt, MetadataExt};
use tempfile::NamedTempFile;

pub const APP: &str = "Cadio";
pub const EXE: &str = r"bin\cadio.exe";
pub const HELPER_NAME: &str = "cadio-installer.exe";
pub const CLI_NAME: &str = "cadio.cmd";
pub const TRIPLE: &str = "pc-windows-msvc";

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
const PE_MACHINE_X86_64: u16 = 0x8664;
const PE_MACHINE_AARCH64: u16 = 0xAA64;

pub fn is_symlink_or_reparse(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| {
        meta.file_type().is_symlink()
            || meta.file_type().is_symlink_dir()
            || meta.file_type().is_symlink_file()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    })
}

pub fn local_app_data(home: &Path) -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("AppData").join("Local"))
}

pub fn default_dir(home: &Path) -> PathBuf {
    local_app_data(home).join("Programs")
}

pub fn default_bin_dir(home: &Path) -> PathBuf {
    local_app_data(home).join("Cadio").join("bin")
}

pub fn cache(home: &Path) -> PathBuf {
    local_app_data(home).join("Cadio").join("Cache")
}

/// Strip Windows `\\?\` extended-length prefix so `.cmd` shims execute cleanly in `cmd.exe`.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Deterministic content of Cadio's managed Windows CLI shim (`cadio.cmd`).
pub fn cli_shim_contents(exe: &Path) -> Result<String> {
    let clean = strip_verbatim_prefix(exe);
    let rendered = clean.to_str().context("non UTF-8 executable path")?;
    ensure!(
        !rendered.chars().any(char::is_control)
            && !rendered.contains(['"', '%', '&', '|', '<', '>', '^']),
        "invalid characters in Windows executable path"
    );
    Ok(format!(
        "@echo off\r\nREM cadio-managed-cli\r\n\"{rendered}\" %*\r\n"
    ))
}

/// Verify that an executable is a valid PE binary matching this host's CPU architecture.
pub fn verify_pe_executable(path: &Path) -> Result<()> {
    let mut file = File::open(path).with_context(|| path.display().to_string())?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos)
        .context("executable too small for DOS header")?;
    ensure!(&dos[..2] == b"MZ", "executable is missing MZ header");
    let pe_offset = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
    file.seek(SeekFrom::Start(pe_offset))
        .context("invalid PE header offset")?;
    let mut pe = [0u8; 6];
    file.read_exact(&mut pe)
        .context("executable truncated before PE signature")?;
    ensure!(&pe[..4] == b"PE\0\0", "executable is missing PE signature");
    let expected_machine = match env::consts::ARCH {
        "x86_64" => PE_MACHINE_X86_64,
        "aarch64" => PE_MACHINE_AARCH64,
        _ => anyhow::bail!("unsupported Windows architecture"),
    };
    let actual_machine = u16::from_le_bytes([pe[4], pe[5]]);
    ensure!(
        actual_machine == expected_machine,
        "incorrect PE architecture (expected 0x{expected_machine:04x}, got 0x{actual_machine:04x})"
    );
    Ok(())
}

pub fn identity(bundle: &Path) -> Result<BundleIdentity> {
    let info = read(&bundle.join("share").join("cadio").join("release.json"))?;
    ensure!(info["product"] == "cadio", "incorrect product identity");
    verify_pe_executable(&bundle.join(EXE))?;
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
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    ensure!(!zip.is_empty(), "empty release archive");
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let raw_name = entry.name().to_owned();
        ensure!(
            !raw_name.contains('\0') && !raw_name.starts_with('/') && !raw_name.starts_with('\\'),
            "unexpected archive entry"
        );
        let normalized = raw_name.replace('\\', "/");
        let rel = Path::new(&normalized);
        let mut out = dest.to_path_buf();
        let mut valid_components = false;
        let mut first_is_app = false;
        for (idx, component) in rel.components().enumerate() {
            match component {
                std::path::Component::Normal(part) => {
                    if idx == 0 {
                        first_is_app = part == APP;
                    }
                    valid_components = true;
                    out.push(part);
                }
                std::path::Component::CurDir => continue,
                std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_) => {
                    anyhow::bail!("unexpected archive entry");
                }
            }
        }
        ensure!(
            valid_components
                && first_is_app
                && matches!(
                    entry.unix_mode().unwrap_or(0) & 0o170000,
                    0 | 0o040000 | 0o100000
                ),
            "unexpected archive entry"
        );
        if entry.is_dir() || normalized.ends_with('/') {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = File::create_new(&out)?;
        io::copy(&mut entry, &mut file)?;
    }
    Ok(())
}

pub fn copy(source: &Path, dest: &Path) -> Result<()> {
    copy_dir_recursive(source, dest)
}

fn copy_dir_recursive(source: &Path, dest: &Path) -> Result<()> {
    ensure!(
        !is_symlink_or_reparse(source),
        "refusing to copy symlink or reparse point"
    );
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let src_path = entry.path();
        ensure!(
            !is_symlink_or_reparse(&src_path),
            "refusing to copy symlink or reparse point inside bundle"
        );
        let dst_path = dest.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)?;
        } else {
            anyhow::bail!("unexpected non-regular entry in bundle");
        }
    }
    Ok(())
}

pub fn verify_cli(cli: &Path, expected_exe: &Path, managed: bool, prior: &Value) -> Result<()> {
    if !is_symlink_or_reparse(cli) && !cli.try_exists()? {
        return Ok(());
    }
    ensure!(
        managed && regular(cli) && !is_symlink_or_reparse(cli),
        "refusing to replace an unowned CLI"
    );
    let expected = cli_shim_contents(expected_exe)?;
    let actual_bytes = fs::read(cli)?;
    let expected_sha = format!("{:x}", Sha256::digest(expected.as_bytes()));
    let actual_sha = format!("{:x}", Sha256::digest(&actual_bytes));
    let matches_receipt = prior["cli_sha256"].as_str() == Some(actual_sha.as_str());
    ensure!(
        actual_sha == expected_sha || matches_receipt,
        "refusing to replace an unowned CLI"
    );
    Ok(())
}

pub fn write_cli_shim(cli: &Path, exe: &Path) -> Result<String> {
    let contents = cli_shim_contents(exe)?;
    let parent = cli.parent().context("missing CLI bin directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(contents.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(cli).context("CLI shim write failed")?;
    Ok(format!("{:x}", Sha256::digest(contents.as_bytes())))
}

/// Pure helper that returns an updated user `PATH` string when `bin_dir` is not already listed.
#[allow(dead_code)]
pub fn user_path_add_entry(current_path: &str, bin_dir: &Path) -> Option<String> {
    let target = strip_verbatim_prefix(bin_dir);
    let target_norm = target
        .to_string_lossy()
        .trim()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    if target_norm.is_empty() {
        return None;
    }
    let already_present = current_path.split(';').any(|entry| {
        entry
            .trim()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(&target_norm)
    });
    if already_present {
        return None;
    }
    let trimmed = current_path.trim().trim_end_matches(';');
    let clean = target.to_string_lossy();
    if trimmed.is_empty() {
        Some(clean.into_owned())
    } else {
        Some(format!("{trimmed};{clean}"))
    }
}

pub fn register(
    _: &Path,
    _: &Value,
    record: &mut Value,
    finish: impl FnOnce(&Value) -> Result<()>,
) -> Result<()> {
    finish(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_verbatim_prefix_and_cli_shim_are_cmd_safe() {
        let verbatim = Path::new(r"\\?\C:\Users\alice\AppData\Local\Programs\Cadio\bin\cadio.exe");
        assert_eq!(
            strip_verbatim_prefix(verbatim),
            PathBuf::from(r"C:\Users\alice\AppData\Local\Programs\Cadio\bin\cadio.exe")
        );
        let shim = cli_shim_contents(verbatim).expect("valid shim");
        assert!(shim.contains("@echo off\r\n"));
        assert!(shim.contains("REM cadio-managed-cli\r\n"));
        assert!(shim.contains(r#""C:\Users\alice\AppData\Local\Programs\Cadio\bin\cadio.exe" %*"#));
        assert!(!shim.contains(r"\\?\"));
    }

    #[test]
    fn user_path_add_entry_deduplicates_case_insensitively() {
        let bin = Path::new(r"C:\Users\alice\AppData\Local\Cadio\bin");
        assert_eq!(
            user_path_add_entry(r"C:\Windows\System32;C:\Tools", bin).as_deref(),
            Some(r"C:\Windows\System32;C:\Tools;C:\Users\alice\AppData\Local\Cadio\bin")
        );
        assert_eq!(
            user_path_add_entry(
                r"C:\Windows\System32;c:\users\alice\appdata\local\cadio\bin\",
                bin
            ),
            None
        );
    }
}
