//! Headless `cadio eval <file.rs|file.cadio>` pipeline: evaluate Rust DSL or `.cadio`
//! documents, load optional external PBR packs, save/export artifacts, and render GPU views.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use serde_json::json;

use crate::agent::{Host, Request};
use motion::{MotionCheckSpec, parse_motion_check_spec, run_motion_checks};

pub(crate) mod gif;
mod motion;
mod render;

use render::{
    allow_scope_for, apply_camera, capture_png, capture_png_bytes, ensure_parent_dir,
    resolve_abs_path, write_bytes,
};

pub const EVAL_USAGE: &str = "\
usage: cadio eval <file.rs|file.cadio> [OPTIONS]

Evaluate a Cadio Rust DSL (.rs) or document (.cadio), print its B-Rep topology/mass
report, and optionally save, export, or render GPU studio views in a single command.

OPTIONS:
  --pbr-pack <name>=<dir>          Register an external PBR texture folder (repeatable)
  --save <out.cadio>               Write canonical .cadio document
  --export-step <out.step>         Export B-Rep STEP AP214/AP242
  --export-stl <out.stl>           Export binary STL mesh
  --export-3mf <out.3mf>           Export 3MF Core 1.2.3 archive with materials & placements
  --render <out.png>               Render isometric PBR viewport PNG
  --section <axis>=<off>[:<out.png>]
                                   Render GPU section cutaway PNG (axis: x|y|z; repeatable).
                                   A bare <axis>=<off> sets the active section plane used by
                                   --render and animation frames.
  --animate-section <axis>=<off>   Apply a section cutaway plane during animation frames
                                   (axis: x|y|z)
  --explode <factor>:<out.png>     Render radial exploded assembly PNG (0..100; repeatable)
  --animate-param <name>=<start>..<end>:<frames>:<out_dir>
                                   Sweep a document parameter and render N PNG frames (repeatable)
  --animate-mate <id>=<start>..<end>:<frames>:<out_dir>
                                   Sweep a scalar assembly mate and render N PNG frames (repeatable)
  --animate-gif <out.gif>          Assemble animation frames into a looping animated GIF89a
  --fps <N>                        Frame rate for --animate-gif (1..=60, default: 12)
  --camera <az_deg>,<el_deg>[,<dist_scale>]
                                   Explicit orbit camera angles and optional fitted distance
                                   scale (1.0 = default fit; <1 closer, >1 farther)
  --check-motion <param>=<start>..<end>:<steps>
                                   Sweep a parameter across <steps> evenly-spaced phases and
                                   check pairwise interference at each phase (repeatable).
                                   Phases start at <start> inclusive and stop before <end>
                                   (phase i = start + i*(end-start)/steps for i in 0..steps),
                                   so periodic sweeps do not repeat the closing endpoint.
  --style <shaded|shaded_edges|wireframe>
                                   Display style for renders (default: shaded)
  --render-mode <interactive|rt>   Render mode for captures (default: interactive)
  --spp <N>                        Samples per pixel for RT captures (positive integer)
  --width <px>                     Render width in pixels (default: 1280)
  --height <px>                    Render height in pixels (default: 800)
  --strict-interference            Fail with non-zero exit if any body interference is found
                                   (including any --check-motion phase clash)
  --strict-connectivity            Fail with non-zero exit if a multi-body assembly has
                                   disconnected components, floating bodies, or mated pairs
                                   with a physical air gap
  --strict-dfm                     Fail with non-zero exit if any 3D-printing or CNC DFM
                                   rule violation is detected
  --report-json <path>             Write B-Rep JSON report to file instead of stdout
  -h, --help                       Show this help message";

#[derive(Debug)]
struct SectionSpec {
    axis: String,
    offset: f64,
    out: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
struct SectionPlaneSpec {
    axis: String,
    offset: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct CameraSpec {
    az_deg: f64,
    el_deg: f64,
    dist_scale: f64,
}

#[derive(Debug)]
struct ExplodeSpec {
    factor: f64,
    out: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnimateKind {
    Param,
    Mate,
}

#[derive(Debug)]
struct AnimateSpec {
    kind: AnimateKind,
    target: String,
    start: f64,
    end: f64,
    frames: usize,
    out_dir: PathBuf,
}

#[derive(Debug)]
struct EvalArgs {
    input: PathBuf,
    pbr_packs: Vec<(String, PathBuf)>,
    save: Option<PathBuf>,
    export_step: Option<PathBuf>,
    export_stl: Option<PathBuf>,
    export_3mf: Option<PathBuf>,
    render: Option<PathBuf>,
    sections: Vec<SectionSpec>,
    active_section: Option<SectionPlaneSpec>,
    explodes: Vec<ExplodeSpec>,
    animations: Vec<AnimateSpec>,
    animate_gif: Option<PathBuf>,
    fps: u16,
    camera: Option<CameraSpec>,
    motion_checks: Vec<MotionCheckSpec>,
    style: String,
    render_mode: String,
    spp: Option<u32>,
    width: u32,
    height: u32,
    strict_interference: bool,
    strict_connectivity: bool,
    strict_dfm: bool,
    report_json: Option<PathBuf>,
}

pub fn run(args: Vec<String>) -> ExitCode {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        let _ = writeln!(std::io::stdout(), "{EVAL_USAGE}");
        return ExitCode::SUCCESS;
    }
    let parsed = match parse_args(&args) {
        Ok(parsed) => parsed,
        Err(msg) => {
            let _ = writeln!(std::io::stderr(), "error: {msg}\n\n{EVAL_USAGE}");
            return ExitCode::from(2);
        }
    };
    match execute(&parsed) {
        Ok(report) => {
            let pretty = match serde_json::to_string_pretty(&report) {
                Ok(text) => text,
                Err(err) => {
                    let _ = writeln!(std::io::stderr(), "error: cannot serialize report: {err}");
                    return ExitCode::from(1);
                }
            };
            if let Some(ref out_path) = parsed.report_json {
                if let Err(err) = write_bytes(out_path, format!("{pretty}\n").as_bytes()) {
                    let _ = writeln!(std::io::stderr(), "error: {err}");
                    return ExitCode::from(1);
                }
            } else {
                let _ = writeln!(std::io::stdout(), "{pretty}");
            }
            let interference_count = report
                .get("interference_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let motion_clash_count = report
                .get("motion_clash_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if parsed.strict_interference && interference_count > 0 {
                let _ = writeln!(
                    std::io::stderr(),
                    "error: --strict-interference failed: {interference_count} colliding body pair(s) detected"
                );
                return ExitCode::from(1);
            }
            if parsed.strict_interference && motion_clash_count > 0 {
                let _ = writeln!(
                    std::io::stderr(),
                    "error: --strict-interference failed: {motion_clash_count} collision(s) detected across --check-motion phases"
                );
                return ExitCode::from(1);
            }
            if parsed.strict_connectivity {
                let component_count = report
                    .get("component_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let mated_air_gap_count = report
                    .get("mated_with_air_gap_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let mated_unverified_count = report
                    .get("mated_unverified_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if component_count > 1 || mated_air_gap_count > 0 || mated_unverified_count > 0 {
                    let floating_count = report
                        .get("floating_count")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let touching_body_count = report
                        .get("touching_body_count")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let _ = writeln!(
                        std::io::stderr(),
                        "error: --strict-connectivity failed: {component_count} physical component(s) ({touching_body_count} touching, {floating_count} floating body(s), {mated_air_gap_count} mated pair(s) with air gap, {mated_unverified_count} unverified mated pair(s))"
                    );
                    if let Some(floating) = report.get("floating_bodies").and_then(|v| v.as_array())
                        && !floating.is_empty()
                    {
                        let shown: Vec<&str> = floating
                            .iter()
                            .take(20)
                            .filter_map(|v| v.as_str())
                            .collect();
                        let suffix = if floating.len() > shown.len() {
                            format!(" ... (+{} more)", floating.len() - shown.len())
                        } else {
                            String::new()
                        };
                        let _ = writeln!(
                            std::io::stderr(),
                            "  floating bodies: {}{suffix}",
                            shown.join(", ")
                        );
                    }
                    if let Some(mated_gaps) =
                        report.get("mated_with_air_gap").and_then(|v| v.as_array())
                        && !mated_gaps.is_empty()
                    {
                        let shown: Vec<String> = mated_gaps
                            .iter()
                            .take(20)
                            .filter_map(|pair| {
                                let arr = pair.as_array()?;
                                Some(format!(
                                    "{} <-> {}",
                                    arr.first()?.as_str()?,
                                    arr.get(1)?.as_str()?
                                ))
                            })
                            .collect();
                        let suffix = if mated_gaps.len() > shown.len() {
                            format!(" ... (+{} more)", mated_gaps.len() - shown.len())
                        } else {
                            String::new()
                        };
                        let _ = writeln!(
                            std::io::stderr(),
                            "  mated with air gap: {}{suffix}",
                            shown.join(", ")
                        );
                    }
                    if let Some(mated_unverified) =
                        report.get("mated_unverified").and_then(|v| v.as_array())
                        && !mated_unverified.is_empty()
                    {
                        let shown: Vec<String> = mated_unverified
                            .iter()
                            .take(20)
                            .filter_map(|pair| {
                                let arr = pair.as_array()?;
                                Some(format!(
                                    "{} <-> {}",
                                    arr.first()?.as_str()?,
                                    arr.get(1)?.as_str()?
                                ))
                            })
                            .collect();
                        let suffix = if mated_unverified.len() > shown.len() {
                            format!(" ... (+{} more)", mated_unverified.len() - shown.len())
                        } else {
                            String::new()
                        };
                        let _ = writeln!(
                            std::io::stderr(),
                            "  mated unverified: {}{suffix}",
                            shown.join(", ")
                        );
                    }
                    if let Some(components) = report.get("components").and_then(|v| v.as_array()) {
                        let secondary: Vec<&Vec<serde_json::Value>> = components
                            .iter()
                            .skip(1)
                            .filter_map(|v| v.as_array())
                            .filter(|c| c.len() > 1)
                            .collect();
                        for (idx, comp) in secondary.iter().take(10).enumerate() {
                            let names: Vec<&str> =
                                comp.iter().take(10).filter_map(|v| v.as_str()).collect();
                            let suffix = if comp.len() > names.len() {
                                format!(" ... (+{} more)", comp.len() - names.len())
                            } else {
                                String::new()
                            };
                            let _ = writeln!(
                                std::io::stderr(),
                                "  disconnected sub-assembly #{} ({} bodies): {}{suffix}",
                                idx + 1,
                                comp.len(),
                                names.join(", ")
                            );
                        }
                        if secondary.len() > 10 {
                            let _ = writeln!(
                                std::io::stderr(),
                                "  ... (+{} more disconnected sub-assemblies)",
                                secondary.len() - 10
                            );
                        }
                    }
                    return ExitCode::from(1);
                }
            }
            if parsed.strict_dfm {
                let dfm_violation_count = report
                    .get("dfm_violation_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if dfm_violation_count > 0 {
                    let _ = writeln!(
                        std::io::stderr(),
                        "error: --strict-dfm failed: {dfm_violation_count} DFM violation(s) detected"
                    );
                    if let Some(dfm_findings) =
                        report.get("dfm_findings").and_then(|v| v.as_array())
                    {
                        for finding in dfm_findings.iter().take(20) {
                            let code = finding
                                .get("code")
                                .and_then(|v| v.as_str())
                                .unwrap_or("dfm");
                            let msg = finding
                                .get("message")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let _ = writeln!(std::io::stderr(), "  - [{code}] {msg}");
                        }
                    }
                    return ExitCode::from(1);
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            let _ = writeln!(std::io::stderr(), "error: {err}");
            ExitCode::from(1)
        }
    }
}

fn parse_args(args: &[String]) -> Result<EvalArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut pbr_packs = Vec::new();
    let mut save = None;
    let mut export_step = None;
    let mut export_stl = None;
    let mut export_3mf = None;
    let mut render = None;
    let mut sections = Vec::new();
    let mut active_section = None;
    let mut explodes = Vec::new();
    let mut animations = Vec::new();
    let mut animate_gif = None;
    let mut fps: u16 = 12;
    let mut camera = None;
    let mut motion_checks = Vec::new();
    let mut style = "shaded".to_owned();
    let mut render_mode = "interactive".to_owned();
    let mut spp: Option<u32> = None;
    let mut width: u32 = 1280;
    let mut height: u32 = 800;
    let mut strict_interference = false;
    let mut strict_connectivity = false;
    let mut strict_dfm = false;
    let mut report_json = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next_val = |idx: &mut usize, name: &str| -> Result<String, String> {
            *idx += 1;
            args.get(*idx)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}"))
        };
        match flag {
            "--pbr-pack" => {
                let raw = next_val(&mut i, "--pbr-pack")?;
                let (name, dir) = raw
                    .split_once('=')
                    .ok_or_else(|| format!("--pbr-pack expects <name>=<dir>, got `{raw}`"))?;
                if name.is_empty() || dir.is_empty() {
                    return Err(format!("--pbr-pack expects <name>=<dir>, got `{raw}`"));
                }
                pbr_packs.push((name.to_owned(), PathBuf::from(dir)));
            }
            "--save" => save = Some(PathBuf::from(next_val(&mut i, "--save")?)),
            "--export-step" => {
                export_step = Some(PathBuf::from(next_val(&mut i, "--export-step")?));
            }
            "--export-stl" => export_stl = Some(PathBuf::from(next_val(&mut i, "--export-stl")?)),
            "--export-3mf" => export_3mf = Some(PathBuf::from(next_val(&mut i, "--export-3mf")?)),
            "--render" => render = Some(PathBuf::from(next_val(&mut i, "--render")?)),
            "--section" => {
                let raw = next_val(&mut i, "--section")?;
                let spec = parse_section_spec(&raw)?;
                if spec.out.is_some() {
                    sections.push(spec);
                } else {
                    active_section = Some(SectionPlaneSpec {
                        axis: spec.axis,
                        offset: spec.offset,
                    });
                }
            }
            "--animate-section" => {
                let raw = next_val(&mut i, "--animate-section")?;
                active_section = Some(parse_section_plane(&raw)?);
            }
            "--explode" => {
                let raw = next_val(&mut i, "--explode")?;
                explodes.push(parse_explode_spec(&raw)?);
            }
            "--animate-param" => {
                let raw = next_val(&mut i, "--animate-param")?;
                animations.push(parse_animate_spec(AnimateKind::Param, &raw)?);
            }
            "--animate-mate" => {
                let raw = next_val(&mut i, "--animate-mate")?;
                animations.push(parse_animate_spec(AnimateKind::Mate, &raw)?);
            }
            "--animate-gif" => {
                animate_gif = Some(PathBuf::from(next_val(&mut i, "--animate-gif")?));
            }
            "--camera" => {
                let raw = next_val(&mut i, "--camera")?;
                camera = Some(parse_camera_spec(&raw)?);
            }
            "--check-motion" => {
                let raw = next_val(&mut i, "--check-motion")?;
                motion_checks.push(parse_motion_check_spec(&raw)?);
            }
            "--fps" => {
                let value = next_val(&mut i, "--fps")?;
                let parsed_fps = value
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --fps `{value}`"))?;
                if !(1..=60).contains(&parsed_fps) {
                    return Err(format!("--fps {parsed_fps} out of range 1..=60"));
                }
                fps = parsed_fps;
            }
            "--style" => {
                let value = next_val(&mut i, "--style")?;
                if !matches!(value.as_str(), "shaded" | "shaded_edges" | "wireframe") {
                    return Err(format!(
                        "unknown --style `{value}`; expected shaded, shaded_edges, or wireframe"
                    ));
                }
                style = value;
            }
            "--render-mode" => {
                let value = next_val(&mut i, "--render-mode")?;
                if !matches!(value.as_str(), "interactive" | "rt") {
                    return Err(format!(
                        "unknown --render-mode `{value}`; expected interactive or rt"
                    ));
                }
                render_mode = value;
            }
            "--spp" => {
                let value = next_val(&mut i, "--spp")?;
                let parsed_spp = value
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --spp `{value}`"))?;
                if parsed_spp == 0 {
                    return Err("--spp must be >= 1".to_owned());
                }
                spp = Some(parsed_spp);
            }
            "--width" => {
                let value = next_val(&mut i, "--width")?;
                width = value
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --width `{value}`"))?;
            }
            "--height" => {
                let value = next_val(&mut i, "--height")?;
                height = value
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --height `{value}`"))?;
            }
            "--strict-interference" => {
                strict_interference = true;
            }
            "--strict-connectivity" => {
                strict_connectivity = true;
            }
            "--strict-dfm" => {
                strict_dfm = true;
            }
            "--report-json" => {
                report_json = Some(PathBuf::from(next_val(&mut i, "--report-json")?));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}`"));
            }
            positional => {
                if input.replace(PathBuf::from(positional)).is_some() {
                    return Err(format!("unexpected extra input `{positional}`"));
                }
            }
        }
        i += 1;
    }

    let input = input.ok_or_else(|| "missing input file (<file.rs|file.cadio>)".to_owned())?;
    if animate_gif.is_some() && animations.is_empty() {
        return Err(
            "--animate-gif requires at least one --animate-param or --animate-mate".to_owned(),
        );
    }
    Ok(EvalArgs {
        input,
        pbr_packs,
        save,
        export_step,
        export_stl,
        export_3mf,
        render,
        sections,
        active_section,
        explodes,
        animations,
        animate_gif,
        fps,
        camera,
        motion_checks,
        style,
        render_mode,
        spp,
        width,
        height,
        strict_interference,
        strict_connectivity,
        strict_dfm,
        report_json,
    })
}

fn parse_section_spec(raw: &str) -> Result<SectionSpec, String> {
    let (plane, out) = match raw.split_once(':') {
        Some((plane, out)) => {
            if out.is_empty() {
                return Err(format!("missing output path in --section `{raw}`"));
            }
            (plane, Some(PathBuf::from(out)))
        }
        None => (raw, None),
    };
    let parsed = parse_section_plane_with_flag("--section", plane)?;
    Ok(SectionSpec {
        axis: parsed.axis,
        offset: parsed.offset,
        out,
    })
}

fn parse_section_plane(raw: &str) -> Result<SectionPlaneSpec, String> {
    parse_section_plane_with_flag("--animate-section", raw)
}

fn parse_section_plane_with_flag(flag: &str, raw: &str) -> Result<SectionPlaneSpec, String> {
    let usage = format!("{flag} expects <axis>=<offset>, got `{raw}`");
    let (axis_raw, offset_raw) = raw.split_once('=').ok_or_else(|| usage.clone())?;
    let axis = axis_raw.trim().to_ascii_lowercase();
    if !matches!(axis.as_str(), "x" | "y" | "z") {
        return Err(format!(
            "invalid section axis `{axis_raw}`; expected x, y, or z"
        ));
    }
    let offset = offset_raw
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid section offset `{offset_raw}` in {flag}"))?;
    if !offset.is_finite() {
        return Err(format!("section offset must be finite in {flag}"));
    }
    Ok(SectionPlaneSpec { axis, offset })
}

fn parse_camera_spec(raw: &str) -> Result<CameraSpec, String> {
    let usage = format!("--camera expects <az_deg>,<el_deg>[,<dist_scale>], got `{raw}`");
    let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
    if parts.len() != 2 && parts.len() != 3 {
        return Err(usage);
    }
    let az_deg = parts[0]
        .parse::<f64>()
        .map_err(|_| format!("invalid camera azimuth `{}` in --camera", parts[0]))?;
    let el_deg = parts[1]
        .parse::<f64>()
        .map_err(|_| format!("invalid camera elevation `{}` in --camera", parts[1]))?;
    let dist_scale = if let Some(scale) = parts.get(2) {
        scale
            .parse::<f64>()
            .map_err(|_| format!("invalid camera distance scale `{scale}` in --camera"))?
    } else {
        1.0
    };
    if !az_deg.is_finite() || !el_deg.is_finite() || !dist_scale.is_finite() {
        return Err("camera angles and distance scale must be finite".to_owned());
    }
    if dist_scale <= 0.0 {
        return Err("--camera distance scale must be > 0".to_owned());
    }
    Ok(CameraSpec {
        az_deg,
        el_deg,
        dist_scale,
    })
}

fn parse_explode_spec(raw: &str) -> Result<ExplodeSpec, String> {
    let (factor_raw, out) = raw
        .split_once(':')
        .ok_or_else(|| format!("--explode expects <factor>:<out.png>, got `{raw}`"))?;
    let factor = factor_raw
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid explode factor `{factor_raw}`"))?;
    if !(0.0..=100.0).contains(&factor) {
        return Err(format!("explode factor {factor} out of range 0..=100"));
    }
    if out.is_empty() {
        return Err(format!("missing output path in --explode `{raw}`"));
    }
    Ok(ExplodeSpec {
        factor,
        out: PathBuf::from(out),
    })
}

fn parse_animate_spec(kind: AnimateKind, raw: &str) -> Result<AnimateSpec, String> {
    let flag = match kind {
        AnimateKind::Param => "--animate-param",
        AnimateKind::Mate => "--animate-mate",
    };
    let usage = format!("{flag} expects <target>=<start>..<end>:<frames>:<out_dir>, got `{raw}`");
    let (target, rest) = raw.split_once('=').ok_or_else(|| usage.clone())?;
    let target = target.trim();
    if target.is_empty() {
        return Err(usage);
    }
    let (range_str, after_range) = rest.split_once(':').ok_or_else(|| usage.clone())?;
    let (frames_str, out_dir) = after_range.split_once(':').ok_or_else(|| usage.clone())?;
    let (start_str, end_str) = range_str.split_once("..").ok_or_else(|| usage.clone())?;
    let start = start_str
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid animation start `{start_str}` in {flag}"))?;
    let end = end_str
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid animation end `{end_str}` in {flag}"))?;
    if !start.is_finite() || !end.is_finite() {
        return Err(format!("animation bounds must be finite in {flag}"));
    }
    let frames = frames_str
        .trim()
        .parse::<usize>()
        .map_err(|_| format!("invalid frame count `{frames_str}` in {flag}"))?;
    if !(2..=360).contains(&frames) {
        return Err(format!(
            "animation frame count {frames} out of range 2..=360 in {flag}"
        ));
    }
    if out_dir.is_empty() {
        return Err(format!("missing output directory in {flag} `{raw}`"));
    }
    Ok(AnimateSpec {
        kind,
        target: target.to_owned(),
        start,
        end,
        frames,
        out_dir: PathBuf::from(out_dir),
    })
}

fn progress(msg: &str) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "[cadio eval] {msg}");
    let _ = err.flush();
}

fn execute(args: &EvalArgs) -> Result<serde_json::Value, String> {
    let total_start = Instant::now();
    let source = std::fs::read_to_string(&args.input)
        .map_err(|err| format!("cannot read {}: {err}", args.input.display()))?;
    let mut host = Host::new();

    // Load either a `.cadio` document or a `cadio-design` Rust DSL source file.
    let is_cadio = args
        .input
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cadio"))
        || source.trim_start().starts_with("# cadio-document");
    let load_start = Instant::now();
    progress(&format!("loading {} ...", args.input.display()));
    if is_cadio {
        call_host(
            &mut host,
            "doc.load_text",
            json!({ "text": source }),
            vec![],
        )?;
    } else {
        call_host(
            &mut host,
            "doc.apply_rust_dsl",
            json!({ "source": source }),
            vec![],
        )?;
    }
    let load_ms = load_start.elapsed().as_millis();
    let body_count = host
        .session()
        .computed_features()
        .iter()
        .filter(|f| !f.suppressed && !f.hidden && f.body.is_some())
        .count();
    progress(&format!("loaded {body_count} body(s) in {load_ms}ms"));

    // Register external PBR texture packs without altering the global default material
    // of unassigned bodies.
    if !args.pbr_packs.is_empty() {
        let prev_global = host.session().view().material_name().to_owned();
        for (name, dir) in &args.pbr_packs {
            let abs_dir = resolve_abs_path(dir)?;
            let allow = allow_scope_for(&abs_dir);
            call_host(
                &mut host,
                "view.material",
                json!({
                    "material": name,
                    "pack_dir": abs_dir.display().to_string(),
                }),
                allow,
            )?;
        }
        call_host(
            &mut host,
            "view.material",
            json!({ "material": prev_global }),
            vec![],
        )?;
    }

    if let Some(ref out_path) = args.save {
        let abs_out = resolve_abs_path(out_path)?;
        ensure_parent_dir(&abs_out)?;
        call_host(
            &mut host,
            "doc.save",
            json!({ "path": abs_out.display().to_string() }),
            allow_scope_for(&abs_out),
        )?;
    }
    if let Some(ref out_path) = args.export_step {
        let abs_out = resolve_abs_path(out_path)?;
        ensure_parent_dir(&abs_out)?;
        call_host(
            &mut host,
            "doc.export_step",
            json!({ "path": abs_out.display().to_string() }),
            allow_scope_for(&abs_out),
        )?;
    }
    if let Some(ref out_path) = args.export_stl {
        let abs_out = resolve_abs_path(out_path)?;
        ensure_parent_dir(&abs_out)?;
        call_host(
            &mut host,
            "doc.export_stl",
            json!({ "path": abs_out.display().to_string() }),
            allow_scope_for(&abs_out),
        )?;
    }
    if let Some(ref out_path) = args.export_3mf {
        let abs_out = resolve_abs_path(out_path)?;
        ensure_parent_dir(&abs_out)?;
        call_host(
            &mut host,
            "doc.export_3mf",
            json!({ "path": abs_out.display().to_string() }),
            allow_scope_for(&abs_out),
        )?;
    }

    let needs_render = args.render.is_some()
        || !args.sections.is_empty()
        || !args.explodes.is_empty()
        || !args.animations.is_empty();
    if args.render_mode == "rt" && needs_render {
        crate::gpu::pathtrace::clear_last_rt_backend();
    }
    if needs_render {
        host.session_mut()
            .view_mut()
            .set_viewport(args.width as f32, args.height as f32);
        call_host(
            &mut host,
            "view.style",
            json!({ "style": args.style }),
            vec![],
        )?;
        if let Some(ref camera) = args.camera {
            apply_camera(&mut host, camera)?;
        } else {
            call_host(&mut host, "view.fit", json!({}), vec![])?;
            call_host(&mut host, "view.zoom", json!({ "factor": 0.88 }), vec![])?;
        }
        if let Some(ref section) = args.active_section {
            call_host(
                &mut host,
                "view.section",
                json!({
                    "enabled": true,
                    "axis": section.axis,
                    "offset": section.offset,
                    "flip": false,
                }),
                vec![],
            )?;
        }
    }

    if let Some(ref out_path) = args.render {
        let render_start = Instant::now();
        progress(&format!(
            "rendering {} ({}, {}x{}{}) ...",
            out_path.display(),
            args.render_mode,
            args.width,
            args.height,
            args.spp.map(|s| format!(", {s}spp")).unwrap_or_default()
        ));
        capture_png(
            &mut host,
            out_path,
            args.width,
            args.height,
            &args.render_mode,
            args.spp,
        )?;
        progress(&format!(
            "rendered {} in {}ms",
            out_path.display(),
            render_start.elapsed().as_millis()
        ));
    }
    for sec in &args.sections {
        let Some(out) = &sec.out else {
            continue;
        };
        call_host(
            &mut host,
            "view.section",
            json!({ "enabled": true, "axis": sec.axis, "offset": sec.offset, "flip": false }),
            vec![],
        )?;
        capture_png(
            &mut host,
            out,
            args.width,
            args.height,
            &args.render_mode,
            args.spp,
        )?;
        if let Some(ref active) = args.active_section {
            call_host(
                &mut host,
                "view.section",
                json!({
                    "enabled": true,
                    "axis": active.axis,
                    "offset": active.offset,
                    "flip": false,
                }),
                vec![],
            )?;
        } else {
            call_host(
                &mut host,
                "view.section",
                json!({ "enabled": false }),
                vec![],
            )?;
        }
    }
    for exp in &args.explodes {
        call_host(
            &mut host,
            "view.explode",
            json!({ "factor": exp.factor, "open": false }),
            vec![],
        )?;
        call_host(&mut host, "view.fit", json!({}), vec![])?;
        capture_png(
            &mut host,
            &exp.out,
            args.width,
            args.height,
            &args.render_mode,
            args.spp,
        )?;
        call_host(
            &mut host,
            "view.explode",
            json!({ "factor": 0.0, "open": false }),
            vec![],
        )?;
    }

    let mut gif_frames: Vec<Vec<u8>> = Vec::new();
    for anim in &args.animations {
        let abs_dir = resolve_abs_path(&anim.out_dir)?;
        std::fs::create_dir_all(&abs_dir)
            .map_err(|err| format!("cannot create directory {}: {err}", abs_dir.display()))?;
        let prev_param = if anim.kind == AnimateKind::Param {
            if let Some(cfg_name) = host.session().active_configuration()
                && host
                    .session()
                    .configurations()
                    .get(cfg_name)
                    .is_some_and(|cfg| cfg.parameters.contains_key(&anim.target))
            {
                return Err(format!(
                    "parameter `{}` is overridden by active configuration `{cfg_name}`; cannot sweep with --animate-param",
                    anim.target
                ));
            }
            let existing = host
                .session()
                .parameters()
                .get(&anim.target)
                .cloned()
                .ok_or_else(|| format!("unknown parameter `{}` in --animate-param", anim.target))?;
            Some(existing)
        } else {
            None
        };
        let prev_mate = if anim.kind == AnimateKind::Mate {
            host.session()
                .mates()
                .iter()
                .find(|m| m.id == anim.target)
                .and_then(|m| match m.kind {
                    cadio_model::MateKind::Distance { value }
                    | cadio_model::MateKind::Angle { degrees: value }
                    | cadio_model::MateKind::Revolute { angle: value }
                    | cadio_model::MateKind::Slider { offset: value } => Some(value),
                    _ => None,
                })
        } else {
            None
        };
        let denom = (anim.frames - 1) as f64;
        for frame_idx in 0..anim.frames {
            let t = frame_idx as f64 / denom;
            let value = anim.start + (anim.end - anim.start) * t;
            match anim.kind {
                AnimateKind::Param => {
                    call_host(
                        &mut host,
                        "doc.set_parameter",
                        json!({ "name": anim.target, "expr": value.to_string() }),
                        vec![],
                    )?;
                }
                AnimateKind::Mate => {
                    call_host(
                        &mut host,
                        cadio_model::commands::SET_MATE_VALUE,
                        json!({ "id": anim.target, "value": value }),
                        vec![],
                    )?;
                }
            }
            let frame_path = abs_dir.join(format!("frame_{frame_idx:03}.png"));
            let png_bytes = capture_png_bytes(
                &mut host,
                args.width,
                args.height,
                &args.render_mode,
                args.spp,
            )?;
            write_bytes(&frame_path, &png_bytes)?;
            if args.animate_gif.is_some() {
                gif_frames.push(png_bytes);
            }
        }
        if let Some(orig_expr) = prev_param {
            call_host(
                &mut host,
                "doc.set_parameter",
                json!({ "name": anim.target, "expr": orig_expr }),
                vec![],
            )?;
        }
        if let Some(orig_val) = prev_mate {
            call_host(
                &mut host,
                cadio_model::commands::SET_MATE_VALUE,
                json!({ "id": anim.target, "value": orig_val }),
                vec![],
            )?;
        }
    }

    if let Some(ref gif_path) = args.animate_gif {
        let gif_start = Instant::now();
        let frame_count = gif_frames.len();
        progress(&format!(
            "encoding animated GIF {} ({frame_count} frames @ {} fps) ...",
            gif_path.display(),
            args.fps
        ));
        let gif_bytes = gif::encode_png_frames_to_gif(&gif_frames, args.fps)?;
        write_bytes(gif_path, &gif_bytes)?;
        progress(&format!(
            "wrote {} ({} bytes) in {}ms",
            gif_path.display(),
            gif_bytes.len(),
            gif_start.elapsed().as_millis()
        ));
    }

    let motion_start = Instant::now();
    let (motion_checks, motion_clash_count) = run_motion_checks(&mut host, &args.motion_checks)?;
    let motion_ms = motion_start.elapsed().as_millis();
    if !args.motion_checks.is_empty() {
        progress(&format!(
            "motion check done in {motion_ms}ms ({motion_clash_count} phase clash(es))"
        ));
    }

    let clash_start = Instant::now();
    let pair_count = body_count.saturating_mul(body_count.saturating_sub(1)) / 2;
    progress(&format!(
        "checking pairwise interference ({body_count} bodies, {pair_count} pairs) ..."
    ));
    let clash_report = call_host(
        &mut host,
        "observe.clash",
        json!({ "highlight": false }),
        vec![],
    )?;
    let clash_ms = clash_start.elapsed().as_millis();
    let interferences = clash_report
        .get("clashes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let interference_count = interferences.len();
    progress(&format!(
        "interference check done in {clash_ms}ms ({interference_count} clash(es))"
    ));
    if interference_count > 0 {
        let _ = writeln!(
            std::io::stderr(),
            "warning: {interference_count} pairwise body interference(s) detected:"
        );
        for pair in &interferences {
            let a = pair
                .get("a")
                .and_then(|v| v.as_str())
                .unwrap_or("<unknown>");
            let b = pair
                .get("b")
                .and_then(|v| v.as_str())
                .unwrap_or("<unknown>");
            let volume = pair
                .get("overlap_volume")
                .or_else(|| pair.get("overlap"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let _ = writeln!(
                std::io::stderr(),
                "  - {a} <-> {b} (overlap volume: {volume:.4})"
            );
        }
    }

    let (connectivity, connectivity_ms) = if args.strict_connectivity {
        let conn_start = Instant::now();
        progress(&format!(
            "checking assembly connectivity ({body_count} bodies) ..."
        ));
        let summary = run_connectivity_check(host.session())?;
        let ms = conn_start.elapsed().as_millis();
        progress(&format!(
            "connectivity check done in {ms}ms ({} component(s), {} touching, {} floating, {} mated with air gap)",
            summary.component_count,
            summary.touching_body_count,
            summary.floating_bodies.len(),
            summary.mated_with_air_gap.len()
        ));
        (Some(summary), Some(ms))
    } else {
        (None, None)
    };

    let (dfm_findings, dfm_ms) = if args.strict_dfm {
        let dfm_start = Instant::now();
        progress(&format!("checking DFM rules ({body_count} bodies) ..."));
        let lint = call_host(
            &mut host,
            "observe.lint",
            json!({ "check_declared_dfm": true }),
            vec![],
        )?;
        let findings: Vec<serde_json::Value> = lint
            .get("findings")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter(|f| {
                f.get("code")
                    .and_then(|c| c.as_str())
                    .is_some_and(crate::session::builtin::observe_dfm::is_dfm_finding_code)
            })
            .cloned()
            .collect();
        let ms = dfm_start.elapsed().as_millis();
        progress(&format!(
            "DFM check done in {ms}ms ({} violation(s))",
            findings.len()
        ));
        (Some(findings), Some(ms))
    } else {
        (None, None)
    };

    let rt_backend = (args.render_mode == "rt" && needs_render).then(|| {
        crate::gpu::pathtrace::last_rt_backend_name().unwrap_or_else(crate::gpu::rt_backend_name)
    });
    if let Some(backend) = rt_backend {
        progress(&format!(
            "rt backend: rt/{backend}, rt_denoiser: {}",
            crate::gpu::rt_denoiser_name()
        ));
    }

    let mut report = call_host(&mut host, "observe.report", json!({}), vec![])?;
    let total_ms = total_start.elapsed().as_millis();
    progress(&format!("total elapsed: {total_ms}ms"));
    if let Some(obj) = report.as_object_mut() {
        obj.insert("interference_count".to_owned(), json!(interference_count));
        obj.insert(
            "interferences".to_owned(),
            serde_json::Value::Array(interferences),
        );
        obj.insert("motion_clash_count".to_owned(), json!(motion_clash_count));
        obj.insert(
            "motion_checks".to_owned(),
            serde_json::Value::Array(motion_checks),
        );
        if let Some(conn) = connectivity {
            obj.insert("component_count".to_owned(), json!(conn.component_count));
            obj.insert(
                "floating_count".to_owned(),
                json!(conn.floating_bodies.len()),
            );
            obj.insert(
                "touching_body_count".to_owned(),
                json!(conn.touching_body_count),
            );
            obj.insert("floating_bodies".to_owned(), json!(conn.floating_bodies));
            obj.insert("components".to_owned(), json!(conn.components));
            obj.insert(
                "mated_with_air_gap_count".to_owned(),
                json!(conn.mated_with_air_gap.len()),
            );
            obj.insert(
                "mated_with_air_gap".to_owned(),
                json!(conn.mated_with_air_gap),
            );
            obj.insert(
                "mated_unverified_count".to_owned(),
                json!(conn.mated_unverified.len()),
            );
            obj.insert("mated_unverified".to_owned(), json!(conn.mated_unverified));
        }
        if let Some(dfm) = dfm_findings {
            obj.insert("dfm_violation_count".to_owned(), json!(dfm.len()));
            obj.insert("dfm_findings".to_owned(), serde_json::Value::Array(dfm));
        }
        let mut timings = json!({
            "load": load_ms,
            "interference": clash_ms,
            "motion": motion_ms,
            "total": total_ms,
        });
        if let (Some(ms), Some(map)) = (connectivity_ms, timings.as_object_mut()) {
            map.insert("connectivity".to_owned(), json!(ms));
        }
        if let (Some(ms), Some(map)) = (dfm_ms, timings.as_object_mut()) {
            map.insert("dfm".to_owned(), json!(ms));
        }
        obj.insert("timings_ms".to_owned(), timings);
        if let Some(backend) = rt_backend {
            obj.insert("rt_backend".to_owned(), json!(backend));
            obj.insert(
                "rt_denoiser".to_owned(),
                json!(crate::gpu::rt_denoiser_name()),
            );
        }
    }
    Ok(report)
}

fn run_connectivity_check(
    session: &crate::session::Session,
) -> Result<cadio_kernel::contact::ConnectivitySummary, String> {
    crate::session::builtin::evaluate_connectivity_fast(session)
}

pub(super) fn call_host(
    host: &mut Host,
    id: &str,
    params: serde_json::Value,
    allow_paths: Vec<PathBuf>,
) -> Result<serde_json::Value, String> {
    let resp = host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths,
    });
    if resp.ok {
        Ok(resp.result.unwrap_or(serde_json::Value::Null))
    } else {
        let msg = resp
            .error
            .and_then(|e| e.get("message").and_then(|m| m.as_str()).map(str::to_owned))
            .unwrap_or_else(|| "command failed".to_owned());
        Err(format!("{id}: {msg}"))
    }
}

#[cfg(test)]
mod tests;
