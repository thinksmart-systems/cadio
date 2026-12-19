//! Camera placement, PNG capture transport, and filesystem helpers for `cadio eval`.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{CameraSpec, Host, call_host};

pub(super) fn apply_camera(host: &mut Host, camera: &CameraSpec) -> Result<(), String> {
    let info = call_host(host, "view.fit", json!({}), vec![])?;
    let current_yaw = info.get("yaw").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let current_pitch = info.get("pitch").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let target_yaw = camera.az_deg.to_radians();
    let target_pitch = camera.el_deg.to_radians();
    call_host(
        host,
        "view.orbit",
        json!({
            "yaw": target_yaw - current_yaw,
            "pitch": target_pitch - current_pitch,
        }),
        vec![],
    )?;
    call_host(host, "view.fit", json!({}), vec![])?;
    if (camera.dist_scale - 1.0).abs() > f64::EPSILON {
        call_host(
            host,
            "view.zoom",
            json!({ "factor": camera.dist_scale }),
            vec![],
        )?;
    }
    Ok(())
}

pub(super) fn capture_png(
    host: &mut Host,
    out_path: &Path,
    width: u32,
    height: u32,
    render_mode: &str,
    spp: Option<u32>,
) -> Result<(), String> {
    let bytes = capture_png_bytes(host, width, height, render_mode, spp)?;
    write_bytes(out_path, &bytes)
}

pub(super) fn capture_png_bytes(
    host: &mut Host,
    width: u32,
    height: u32,
    render_mode: &str,
    spp: Option<u32>,
) -> Result<Vec<u8>, String> {
    let base_params = json!({
        "width": width,
        "height": height,
        "backend": "auto",
        "background": [18, 20, 24],
    });
    let res = if render_mode == "rt" {
        let mut rt_params = base_params.clone();
        if let Some(obj) = rt_params.as_object_mut() {
            obj.insert("render_mode".to_owned(), json!("rt"));
            if let Some(samples) = spp {
                obj.insert("spp".to_owned(), json!(samples));
            }
        }
        match call_host(host, "view.capture", rt_params, vec![]) {
            Ok(res) => res,
            Err(err) if err.contains("unknown field") => {
                let _ = writeln!(
                    std::io::stderr(),
                    "warning: view.capture does not accept RT parameters yet; falling back to interactive capture"
                );
                call_host(host, "view.capture", base_params, vec![])?
            }
            Err(err) => return Err(err),
        }
    } else {
        call_host(host, "view.capture", base_params, vec![])?
    };
    let encoded = res
        .get("data")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "view.capture response missing base64 `data`".to_owned())?;
    decode_base64(encoded)
}

pub(super) fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err(format!("invalid base64 byte 0x{b:02x} from view.capture")),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

pub(super) fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create directory {}: {err}", parent.display()))?;
    }
    Ok(())
}

pub(super) fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_parent_dir(path)?;
    std::fs::write(path, bytes).map_err(|err| format!("cannot write {}: {err}", path.display()))
}

pub(super) fn resolve_abs_path(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        let cwd = std::env::current_dir()
            .map_err(|err| format!("cannot resolve working directory: {err}"))?;
        Ok(cwd.join(path))
    }
}

pub(super) fn allow_scope_for(path: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        dirs.push(parent.to_path_buf());
    } else {
        dirs.push(path.to_path_buf());
    }
    dirs
}
