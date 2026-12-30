//! Reference deterministic zero-import Wasm custom feature plugin for Cadio:
//! `cadio.wasm/finned_heatsink` (ABI `cadio_cf_v1`).
//!
//! Independently authored in pure safe Rust (`unsafe_code = "forbid"`, zero external
//! dependencies, zero ambient I/O / Wasm imports). Compiles cleanly to `wasm32-unknown-unknown`
//! with `RUSTFLAGS="-C link-arg=--export-all -C link-arg=--max-memory=4194304"`.

use std::cell::RefCell;
use std::fmt::Write as _;

/// Supported custom-feature Wasm ABI version.
pub const ABI_VERSION: i32 = 1;

/// Maximum input payload length accepted by `cadio_cf_alloc`.
const MAX_INPUT_BYTES: usize = 64 * 1024;

/// Clearance radius for M3 flange mounting holes (3.2 mm diameter).
const MOUNTING_HOLE_RADIUS_MM: f64 = 1.6;
/// End flange width reserved on each X end when `mounting_holes` is enabled.
const FLANGE_MARGIN_MM: f64 = 7.0;
/// Hole center inset from the outer X end edge of the heatsink base.
const HOLE_EDGE_INSET_MM: f64 = 3.5;

thread_local! {
    static INPUT_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Static JSON schema advertised by `cadio_cf_schema` under ABI `cadio_cf_v1`.
pub const SCHEMA_JSON: &str = r#"{
  "abi_version": 1,
  "type_id": "cadio.wasm/finned_heatsink",
  "version": "1.0.0",
  "display_name": "Finned Heatsink",
  "category": "thermal",
  "summary": "Parametric extruded finned heatsink with drafted fins and optional M3 flange mounting holes.",
  "params": [
    {
      "id": "base_length",
      "label": "Base Length",
      "kind": "length",
      "min": 20.0,
      "max": 300.0,
      "default": 60.0,
      "unit": "mm",
      "description": "Overall heatsink length along X"
    },
    {
      "id": "base_width",
      "label": "Base Width",
      "kind": "length",
      "min": 15.0,
      "max": 200.0,
      "default": 40.0,
      "unit": "mm",
      "description": "Extrusion width along Y"
    },
    {
      "id": "base_thickness",
      "label": "Base Thickness",
      "kind": "length",
      "min": 2.0,
      "max": 30.0,
      "default": 6.0,
      "unit": "mm",
      "description": "Solid mounting base plate thickness along Z"
    },
    {
      "id": "fin_height",
      "label": "Fin Height",
      "kind": "length",
      "min": 4.0,
      "max": 120.0,
      "default": 18.0,
      "unit": "mm",
      "description": "Height of each cooling fin above the base plate"
    },
    {
      "id": "fin_thickness",
      "label": "Fin Thickness",
      "kind": "length",
      "min": 1.0,
      "max": 15.0,
      "default": 2.5,
      "unit": "mm",
      "description": "Base thickness of each cooling fin"
    },
    {
      "id": "fin_count",
      "label": "Fin Count",
      "kind": "count",
      "min": 2,
      "max": 16,
      "default": 5,
      "unit": "ea",
      "description": "Number of evenly spaced cooling fins"
    },
    {
      "id": "fin_taper_angle",
      "label": "Fin Taper Angle",
      "kind": "angle",
      "min": 0.0,
      "max": 15.0,
      "default": 2.0,
      "unit": "deg",
      "description": "Draft angle per side on each cooling fin"
    },
    {
      "id": "mounting_holes",
      "label": "Mounting Holes",
      "kind": "bool",
      "default": true,
      "unit": "",
      "description": "Include two M3 through mounting holes on the end flanges"
    }
  ]
}"#;

/// Parsed parameter payload for `cadio.wasm/finned_heatsink`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeatsinkParams {
    pub base_length: f64,
    pub base_width: f64,
    pub base_thickness: f64,
    pub fin_height: f64,
    pub fin_thickness: f64,
    pub fin_count: i64,
    pub fin_taper_angle: f64,
    pub mounting_holes: bool,
}

impl Default for HeatsinkParams {
    fn default() -> Self {
        Self {
            base_length: 60.0,
            base_width: 40.0,
            base_thickness: 6.0,
            fin_height: 18.0,
            fin_thickness: 2.5,
            fin_count: 5,
            fin_taper_angle: 2.0,
            mounting_holes: true,
        }
    }
}

/// Build the closed CCW 2D comb cross-section on `Plane::XZ` (`point_at(u, v, y) = (u, y, -v)`),
/// so `z = 0` sits at `v = 0` and fins rise along `+Z` (`v = -(base_thickness + fin_height)`).
pub fn build_comb_profile(p: &HeatsinkParams) -> Result<Vec<[f64; 2]>, String> {
    for (name, val) in [
        ("base_length", p.base_length),
        ("base_width", p.base_width),
        ("base_thickness", p.base_thickness),
        ("fin_height", p.fin_height),
        ("fin_thickness", p.fin_thickness),
        ("fin_taper_angle", p.fin_taper_angle),
    ] {
        if !val.is_finite() {
            return Err(format!("parameter `{name}` must be finite"));
        }
    }
    if !(20.0..=300.0).contains(&p.base_length) {
        return Err("base_length must be in 20..=300 mm".to_owned());
    }
    if !(15.0..=200.0).contains(&p.base_width) {
        return Err("base_width must be in 15..=200 mm".to_owned());
    }
    if !(2.0..=30.0).contains(&p.base_thickness) {
        return Err("base_thickness must be in 2..=30 mm".to_owned());
    }
    if !(4.0..=120.0).contains(&p.fin_height) {
        return Err("fin_height must be in 4..=120 mm".to_owned());
    }
    if !(1.0..=15.0).contains(&p.fin_thickness) {
        return Err("fin_thickness must be in 1..=15 mm".to_owned());
    }
    if !(2..=16).contains(&p.fin_count) {
        return Err("fin_count must be an integer in 2..=16".to_owned());
    }
    if !(0.0..=15.0).contains(&p.fin_taper_angle) {
        return Err("fin_taper_angle must be in 0..=15 deg".to_owned());
    }

    let n = p.fin_count as usize;
    let taper_inset = p.fin_height * p.fin_taper_angle.to_radians().tan();
    let tip_thickness = p.fin_thickness - 2.0 * taper_inset;
    if tip_thickness < 0.4 {
        return Err(
            "fin_taper_angle makes fin tip thinner than 0.4 mm for the current fin_height and fin_thickness"
                .to_owned(),
        );
    }

    let half_l = 0.5 * p.base_length;
    let margin = if p.mounting_holes {
        FLANGE_MARGIN_MM
    } else {
        0.0
    };
    let fin_span = p.base_length - 2.0 * margin;
    let min_gap = 0.5;
    let required_span = (n as f64) * p.fin_thickness + ((n - 1) as f64) * min_gap;
    if fin_span < required_span {
        return Err(
            "fin_count and fin_thickness exceed available base_length span (minimum 0.5 mm channel gap)"
                .to_owned(),
        );
    }

    let gap = (fin_span - (n as f64) * p.fin_thickness) / ((n - 1) as f64);
    let pitch = p.fin_thickness + gap;
    let start_x = -half_l + margin;
    let v_base_top = -p.base_thickness;
    let v_fin_top = -(p.base_thickness + p.fin_height);

    let mut pts: Vec<[f64; 2]> = Vec::with_capacity(4 * n + 6);
    if margin > 0.0 {
        pts.push([-half_l, v_base_top]);
    }
    for i in 0..n {
        let x0 = start_x + (i as f64) * pitch;
        let x1 = x0 + p.fin_thickness;
        pts.push([x0, v_base_top]);
        pts.push([x0 + taper_inset, v_fin_top]);
        pts.push([x1 - taper_inset, v_fin_top]);
        pts.push([x1, v_base_top]);
    }
    if margin > 0.0 {
        pts.push([half_l, v_base_top]);
    }
    pts.push([half_l, 0.0]);
    pts.push([-half_l, 0.0]);

    Ok(pts)
}

/// Exact analytical volume of the finned heatsink (including mounting hole subtraction when enabled).
pub fn expected_volume_mm3(p: &HeatsinkParams) -> f64 {
    let taper_inset = p.fin_height * p.fin_taper_angle.to_radians().tan();
    let tip_thickness = p.fin_thickness - 2.0 * taper_inset;
    let fin_area = 0.5 * (p.fin_thickness + tip_thickness) * p.fin_height;
    let cross_section = p.base_length * p.base_thickness + (p.fin_count as f64) * fin_area;
    let solid = cross_section * p.base_width;
    if p.mounting_holes {
        let holes = 2.0
            * std::f64::consts::PI
            * MOUNTING_HOLE_RADIUS_MM
            * MOUNTING_HOLE_RADIUS_MM
            * p.base_thickness;
        solid - holes
    } else {
        solid
    }
}

/// Build the canonical `cadio_cf_v1` JSON build response for `request_json`.
pub fn build_response_json(request_json: &str) -> String {
    let params = match parse_request(request_json) {
        Ok(p) => p,
        Err(reason) => return encode_refused(&reason),
    };
    let points = match build_comb_profile(&params) {
        Ok(pts) => pts,
        Err(reason) => return encode_refused(&reason),
    };

    let half_w = 0.5 * params.base_width;
    let base_op_id = if params.mounting_holes {
        "body"
    } else {
        "heatsink"
    };
    let mut out = String::with_capacity(2048);
    let _ = write!(
        out,
        r#"{{"abi_version":1,"status":"ok","ops":[{{"op":"profile_extrude","id":"{base_op_id}","name":"Finned Heatsink","plane":"xz","points":["#
    );
    for (idx, [u, v]) in points.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "[{},{}]", fmt_f64(*u), fmt_f64(*v));
    }
    let _ = write!(
        out,
        r#"],"below":{},"above":{},"at":0.0}}"#,
        fmt_f64(half_w),
        fmt_f64(half_w),
    );

    if params.mounting_holes {
        let hole_x = 0.5 * params.base_length - HOLE_EDGE_INSET_MM;
        let hole_h = params.base_thickness + 4.0;
        let hole_z = 0.5 * params.base_thickness;
        let _ = write!(
            out,
            r#",{{"op":"cylinder","id":"hole_l","radius":{r},"height":{h}}},{{"op":"place","id":"hole_l_place","target":"hole_l","x":{nx},"y":0.0,"z":{z}}},{{"op":"cut","id":"after_hole_l","target":"body","tool":"hole_l"}},{{"op":"cylinder","id":"hole_r","radius":{r},"height":{h}}},{{"op":"place","id":"hole_r_place","target":"hole_r","x":{px},"y":0.0,"z":{z}}},{{"op":"cut","id":"heatsink","target":"after_hole_l","tool":"hole_r"}}"#,
            r = fmt_f64(MOUNTING_HOLE_RADIUS_MM),
            h = fmt_f64(hole_h),
            nx = fmt_f64(-hole_x),
            px = fmt_f64(hole_x),
            z = fmt_f64(hole_z),
        );
    }

    out.push_str("]}");
    out
}

fn encode_refused(reason: &str) -> String {
    let mut escaped = String::with_capacity(reason.len());
    for ch in reason.chars() {
        match ch {
            '"' => escaped.push_str(r#"\""#),
            '\\' => escaped.push_str(r#"\\"#),
            '\n' => escaped.push_str(r#"\n"#),
            '\r' => escaped.push_str(r#"\r"#),
            '\t' => escaped.push_str(r#"\t"#),
            c if (c as u32) < 0x20 => {}
            c => escaped.push(c),
        }
    }
    format!(r#"{{"abi_version":1,"status":"refused","reason":"{escaped}","ops":[]}}"#)
}

fn fmt_f64(v: f64) -> String {
    let clean = if v == 0.0 { 0.0 } else { v };
    format!("{clean:.6}")
}

fn parse_request(input: &str) -> Result<HeatsinkParams, String> {
    let mut p = HeatsinkParams::default();
    if let Some(abi) = find_json_number(input, "abi_version")
        && (abi - 1.0).abs() > 1e-9
    {
        return Err(format!("unsupported abi_version {abi}"));
    }
    let params_slice = extract_object_after_key(input, "params").unwrap_or(input);
    if let Some(v) = find_json_number(params_slice, "base_length") {
        p.base_length = v;
    }
    if let Some(v) = find_json_number(params_slice, "base_width") {
        p.base_width = v;
    }
    if let Some(v) = find_json_number(params_slice, "base_thickness") {
        p.base_thickness = v;
    }
    if let Some(v) = find_json_number(params_slice, "fin_height") {
        p.fin_height = v;
    }
    if let Some(v) = find_json_number(params_slice, "fin_thickness") {
        p.fin_thickness = v;
    }
    if let Some(v) = find_json_number(params_slice, "fin_count") {
        if !v.is_finite() || (v - v.round()).abs() > 1e-9 {
            return Err("fin_count must be an integer".to_owned());
        }
        p.fin_count = v.round() as i64;
    }
    if let Some(v) = find_json_number(params_slice, "fin_taper_angle") {
        p.fin_taper_angle = v;
    }
    if let Some(b) = find_json_bool(params_slice, "mounting_holes") {
        p.mounting_holes = b;
    }
    Ok(p)
}

fn find_key_value_start<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let bytes = json.as_bytes();
    let needle = format!("\"{key}\"");
    let nbytes = needle.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if !in_str && bytes[i..].starts_with(nbytes) {
                let mut j = i + nbytes.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b':' {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    return Some(&json[j..]);
                }
            }
            in_str = !in_str;
            i += 1;
        } else if in_str && bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
        } else {
            i += 1;
        }
    }
    None
}

fn extract_object_after_key<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let rest = find_key_value_start(json, key)?;
    if !rest.starts_with('{') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                in_str = !in_str;
                i += 1;
            }
            b'\\' if in_str => {
                i = (i + 2).min(bytes.len());
            }
            b'{' if !in_str => {
                depth += 1;
                i += 1;
            }
            b'}' if !in_str => {
                depth = depth.saturating_sub(1);
                i += 1;
                if depth == 0 {
                    return Some(&rest[..i]);
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

fn find_json_number(json: &str, key: &str) -> Option<f64> {
    let rest = find_key_value_start(json, key)?;
    let end = rest
        .find(|c: char| !matches!(c, '0'..='9' | '-' | '+' | '.' | 'e' | 'E'))
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    rest[..end].parse::<f64>().ok()
}

fn find_json_bool(json: &str, key: &str) -> Option<bool> {
    let rest = find_key_value_start(json, key)?;
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn write_output(payload: &str) -> i32 {
    OUTPUT_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.clear();
        buf.extend_from_slice(payload.as_bytes());
        buf.len() as i32
    })
}

/// Exported ABI version check (`cadio_cf_v1` returns `1`).
#[inline(never)]
pub extern "C" fn cadio_cf_abi_version() -> i32 {
    ABI_VERSION
}

/// Reserve guest input buffer of `len` bytes and return its linear-memory offset.
#[inline(never)]
pub extern "C" fn cadio_cf_alloc(len: i32) -> i32 {
    if len < 0 || (len as usize) > MAX_INPUT_BYTES {
        return -1;
    }
    INPUT_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.resize(len as usize, 0);
        buf.as_mut_ptr() as usize as i32
    })
}

/// Write UTF-8 JSON parameter schema to guest output buffer and return byte length.
#[inline(never)]
pub extern "C" fn cadio_cf_schema() -> i32 {
    write_output(SCHEMA_JSON)
}

/// Build validated geometry recipe JSON for the JSON request written into `INPUT_BUF`.
#[inline(never)]
pub extern "C" fn cadio_cf_build(input_ptr: i32, input_len: i32) -> i32 {
    if input_ptr < 0 || input_len < 0 {
        return write_output(&encode_refused("negative input pointer or length"));
    }
    let response = INPUT_BUF.with(|cell| {
        let buf = cell.borrow();
        let expected_ptr = buf.as_ptr() as usize as i32;
        let len = input_len as usize;
        if input_ptr != expected_ptr || len > buf.len() {
            return encode_refused("input buffer slice out of bounds");
        }
        match std::str::from_utf8(&buf[..len]) {
            Ok(req) => build_response_json(req),
            Err(_) => encode_refused("request payload is not valid UTF-8"),
        }
    });
    write_output(&response)
}

/// Return linear-memory byte offset of the latest guest output buffer.
#[inline(never)]
pub extern "C" fn cadio_cf_output_ptr() -> i32 {
    OUTPUT_BUF.with(|cell| cell.borrow().as_ptr() as usize as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_area(pts: &[[f64; 2]]) -> f64 {
        let mut sum = 0.0;
        for i in 0..pts.len() {
            let [x0, y0] = pts[i];
            let [x1, y1] = pts[(i + 1) % pts.len()];
            sum += x0 * y1 - x1 * y0;
        }
        0.5 * sum
    }

    #[test]
    fn default_comb_profile_is_ccw_and_matches_closed_form_area() {
        let p = HeatsinkParams::default();
        let pts = build_comb_profile(&p).expect("default profile must succeed");
        let area = signed_area(&pts);
        let taper_inset = p.fin_height * p.fin_taper_angle.to_radians().tan();
        let expected_area = p.base_length * p.base_thickness
            + (p.fin_count as f64) * 0.5 * (p.fin_thickness + (p.fin_thickness - 2.0 * taper_inset))
                * p.fin_height;
        assert!(area > 0.0, "profile must be CCW, got area={area}");
        assert!(
            (area - expected_area).abs() < 1e-6,
            "area {area} != expected {expected_area}"
        );
    }

    #[test]
    fn excessive_taper_or_fin_crowding_refuses_explicitly() {
        let sharp = HeatsinkParams {
            fin_height: 60.0,
            fin_thickness: 2.0,
            fin_taper_angle: 10.0,
            ..HeatsinkParams::default()
        };
        assert!(build_comb_profile(&sharp).is_err());

        let crowded = HeatsinkParams {
            base_length: 25.0,
            fin_count: 12,
            fin_thickness: 3.0,
            ..HeatsinkParams::default()
        };
        assert!(build_comb_profile(&crowded).is_err());
    }

    #[test]
    fn build_response_toggles_mounting_hole_ops() {
        let with_holes = build_response_json(r#"{"abi_version":1,"params":{"mounting_holes":true}}"#);
        assert!(with_holes.contains(r#""status":"ok""#));
        assert!(with_holes.contains(r#""op":"cut""#));
        assert!(with_holes.contains(r#""id":"heatsink""#));

        let no_holes = build_response_json(r#"{"abi_version":1,"params":{"mounting_holes":false}}"#);
        assert!(no_holes.contains(r#""status":"ok""#));
        assert!(!no_holes.contains(r#""op":"cut""#));
        assert!(no_holes.contains(r#""id":"heatsink""#));
    }
}
