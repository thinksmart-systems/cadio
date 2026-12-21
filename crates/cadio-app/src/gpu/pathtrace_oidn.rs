//! Optional Intel Open Image Denoise (`oidnDenoise`) hook for Studio RT.
//!
//! Zero external crate dependencies: reads back the accumulated HDR radiance plus albedo/normal
//! guides, writes binary PFM files, invokes the external `oidnDenoise` CLI if present, and applies
//! the same ACES filmic + sRGB tonemap as the GPU pass. Any absence or failure returns `None` so
//! callers fall back to the GPU variance-guided A-Trous denoiser.

use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

const DEFAULT_EXPOSURE: f32 = 1.05;

static LAST_DENOISER: AtomicU8 = AtomicU8::new(0);
static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(1);

/// Studio RT denoiser preference selected by `CADIO_RT_DENOISER`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenoiserPreference {
    /// Built-in pure-WGSL UNetSmall denoiser (default).
    OidnGpu,
    /// Fast 3-pass variance-guided A-Trous spatial denoiser.
    AtrousSvgf,
    /// External `oidnDenoise` CLI when installed, otherwise fall back to `OidnGpu`.
    OidnCli,
}

fn env_preference() -> DenoiserPreference {
    let name = std::env::var("CADIO_RT_DENOISER").unwrap_or_default();
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case("atrous_svgf") {
        DenoiserPreference::AtrousSvgf
    } else if trimmed.eq_ignore_ascii_case("oidn") || trimmed.eq_ignore_ascii_case("oidn_cli") {
        DenoiserPreference::OidnCli
    } else if trimmed.eq_ignore_ascii_case("oidn_gpu") {
        DenoiserPreference::OidnGpu
    } else if std::env::var("CADIO_OIDN_BIN").is_ok_and(|path| !path.trim().is_empty()) {
        DenoiserPreference::OidnCli
    } else {
        DenoiserPreference::OidnGpu
    }
}

/// Denoiser selected for the next headless `render_spp` capture.
pub fn denoiser_preference() -> DenoiserPreference {
    env_preference()
}

/// Whether the external `oidnDenoise` CLI should be attempted for this render.
pub fn oidn_requested() -> bool {
    env_preference() == DenoiserPreference::OidnCli && find_oidn_binary().is_some()
}

/// Locate the `oidnDenoise` binary: `CADIO_OIDN_BIN` first, then `oidnDenoise` on `PATH`.
pub fn find_oidn_binary() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("CADIO_OIDN_BIN") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join("oidnDenoise");
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join("oidnDenoise.exe");
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

/// Denoiser requested by the current environment before knowing whether it succeeds.
pub fn requested_denoiser_name() -> &'static str {
    match env_preference() {
        DenoiserPreference::AtrousSvgf => "atrous_svgf",
        DenoiserPreference::OidnCli => {
            if find_oidn_binary().is_some() {
                "oidn"
            } else {
                "oidn_gpu"
            }
        }
        DenoiserPreference::OidnGpu => "oidn_gpu",
    }
}

/// Record which denoiser actually produced the most recent headless RT capture.
pub fn record_denoiser_used(name: &str) {
    let code = match name {
        "oidn_gpu" => 2,
        "oidn" => 1,
        _ => 0,
    };
    LAST_DENOISER.store(code, Ordering::Relaxed);
}

/// Denoiser that actually produced the most recent headless RT capture.
pub fn rt_denoiser_name() -> &'static str {
    match LAST_DENOISER.load(Ordering::Relaxed) {
        1 => "oidn",
        2 => "oidn_gpu",
        _ => "atrous_svgf",
    }
}

/// Write an `Rgb` top-to-bottom float array as a little-endian binary PFM (`PF`) file.
pub fn write_pfm(path: &Path, width: u32, height: u32, rgb: &[f32]) -> io::Result<()> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(3))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "PFM dimensions overflow"))?;
    if rgb.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("PFM data length {} != expected {expected}", rgb.len()),
        ));
    }
    let file = std::fs::File::create(path)?;
    let mut writer = BufWriter::new(file);
    writeln!(writer, "PF")?;
    writeln!(writer, "{width} {height}")?;
    writeln!(writer, "-1.0")?;
    let row_bytes = width as usize * 3 * 4;
    let mut row = Vec::with_capacity(row_bytes);
    for y in (0..height as usize).rev() {
        row.clear();
        let start = y * width as usize * 3;
        for value in &rgb[start..start + width as usize * 3] {
            row.extend_from_slice(&value.to_le_bytes());
        }
        writer.write_all(&row)?;
    }
    writer.flush()
}

fn next_token(bytes: &[u8], cursor: &mut usize) -> io::Result<String> {
    loop {
        while *cursor < bytes.len() && bytes[*cursor].is_ascii_whitespace() {
            *cursor += 1;
        }
        if *cursor >= bytes.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated PFM header",
            ));
        }
        if bytes[*cursor] == b'#' {
            while *cursor < bytes.len() && bytes[*cursor] != b'\n' {
                *cursor += 1;
            }
            continue;
        }
        break;
    }
    let start = *cursor;
    while *cursor < bytes.len() && !bytes[*cursor].is_ascii_whitespace() {
        *cursor += 1;
    }
    std::str::from_utf8(&bytes[start..*cursor])
        .map(str::to_owned)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF8 PFM header"))
}

fn consume_line_end(bytes: &[u8], cursor: &mut usize) {
    if *cursor < bytes.len() && bytes[*cursor] == b'\r' {
        *cursor += 1;
        if *cursor < bytes.len() && bytes[*cursor] == b'\n' {
            *cursor += 1;
        }
    } else if *cursor < bytes.len() && bytes[*cursor].is_ascii_whitespace() {
        *cursor += 1;
    }
}

/// Read a binary PFM (`PF`) file into a top-to-bottom `Rgb` float array.
pub fn read_pfm(path: &Path) -> io::Result<(u32, u32, Vec<f32>)> {
    let bytes = std::fs::read(path)?;
    let mut cursor = 0usize;
    let magic = next_token(&bytes, &mut cursor)?;
    if magic != "PF" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported PFM magic `{magic}`"),
        ));
    }
    let width: u32 = next_token(&bytes, &mut cursor)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid PFM width"))?;
    let height: u32 = next_token(&bytes, &mut cursor)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid PFM height"))?;
    let scale: f32 = next_token(&bytes, &mut cursor)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid PFM scale"))?;
    consume_line_end(&bytes, &mut cursor);
    if width == 0 || height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty PFM dimensions",
        ));
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "PFM dimensions overflow"))?;
    let expected_bytes = pixels
        .checked_mul(3)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "PFM data size overflow"))?;
    let data = bytes
        .get(cursor..)
        .filter(|rest| rest.len() >= expected_bytes)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "truncated PFM pixels"))?;
    let little_endian = scale < 0.0;
    let mut out = vec![0.0f32; pixels * 3];
    let row_values = width as usize * 3;
    let mut src = 0usize;
    for y in (0..height as usize).rev() {
        let dst_start = y * row_values;
        for dst in &mut out[dst_start..dst_start + row_values] {
            let chunk = &data[src..src + 4];
            let raw = if little_endian {
                u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
            } else {
                u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
            };
            *dst = f32::from_bits(raw);
            src += 4;
        }
    }
    Ok((width, height, out))
}

fn aces_filmic_channel(x: f32) -> f32 {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    ((x * (a * x + b)) / (x * (c * x + d) + e)).clamp(0.0, 1.0)
}

fn linear_to_srgb(v: f32) -> f32 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Apply the same ACES filmic + sRGB tonemap as `pathtrace.wgsl` to an HDR RGB buffer.
pub fn tonemap_hdr_rgb_to_rgba8(
    width: u32,
    height: u32,
    hdr_rgb: &[f32],
    exposure: f32,
) -> Vec<u8> {
    let pixels = width as usize * height as usize;
    if hdr_rgb.len() < pixels * 3 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(pixels * 4);
    for i in 0..pixels {
        for c in 0..3 {
            let hdr = hdr_rgb[i * 3 + c];
            let scaled = if hdr.is_finite() {
                (hdr * exposure).max(0.0)
            } else {
                0.0
            };
            let mapped = aces_filmic_channel(scaled);
            let srgb = linear_to_srgb(mapped);
            out.push((srgb * 255.0).round().clamp(0.0, 255.0) as u8);
        }
        out.push(255);
    }
    out
}

/// Pack RGBA float texels into RGB triples.
pub fn pack_rgb(rgba: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(rgba.len() / 4 * 3);
    for pixel in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&pixel[..3]);
    }
    out
}

fn run_oidn_process(
    binary: &Path,
    dir: &Path,
    width: u32,
    height: u32,
    color: &[f32],
    albedo: &[f32],
    normal: &[f32],
) -> Option<Vec<u8>> {
    let color_path = dir.join("color.pfm");
    let albedo_path = dir.join("albedo.pfm");
    let normal_path = dir.join("normal.pfm");
    let out_path = dir.join("out.pfm");
    write_pfm(&color_path, width, height, color).ok()?;
    write_pfm(&albedo_path, width, height, albedo).ok()?;
    write_pfm(&normal_path, width, height, normal).ok()?;
    let status = Command::new(binary)
        .arg("--hdr")
        .arg(&color_path)
        .arg("--alb")
        .arg(&albedo_path)
        .arg("--nrm")
        .arg(&normal_path)
        .arg("-o")
        .arg(&out_path)
        .output()
        .ok()?;
    if !status.status.success() || !out_path.is_file() {
        return None;
    }
    let (out_w, out_h, hdr) = read_pfm(&out_path).ok()?;
    if out_w != width || out_h != height {
        return None;
    }
    Some(tonemap_hdr_rgb_to_rgba8(
        width,
        height,
        &hdr,
        DEFAULT_EXPOSURE,
    ))
}

/// Run `oidnDenoise` on RGB HDR color + albedo + normal buffers and return tonemapped RGBA8.
///
/// Returns `None` on any I/O, process, or format failure so the caller can fall back cleanly.
pub fn denoise_oidn(
    binary: &Path,
    width: u32,
    height: u32,
    color_rgb: &[f32],
    albedo_rgb: &[f32],
    normal_rgb: &[f32],
) -> Option<Vec<u8>> {
    let id = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("cadio-oidn-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let result = run_oidn_process(
        binary, &dir, width, height, color_rgb, albedo_rgb, normal_rgb,
    );
    let _ = std::fs::remove_dir_all(&dir);
    result
}
