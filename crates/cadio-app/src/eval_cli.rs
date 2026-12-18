//! Headless `cadio eval <file.rs|file.cadio>` pipeline: evaluate Rust DSL or `.cadio`
//! documents, load optional external PBR packs, save/export artifacts, and render GPU views.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use serde_json::json;

use crate::agent::{Host, Request};

pub const EVAL_USAGE: &str = "\
usage: cadio eval <file.rs|file.cadio> [OPTIONS]

Evaluate a Cadio Rust DSL (.rs) or document (.cadio), print its B-Rep topology/mass
report, and optionally save, export, or render GPU studio views in a single command.

OPTIONS:
  --pbr-pack <name>=<dir>          Register an external PBR texture folder (repeatable)
  --save <out.cadio>               Write canonical .cadio document
  --export-step <out.step>         Export B-Rep STEP AP214/AP242
  --export-stl <out.stl>           Export binary STL mesh
  --render <out.png>               Render isometric PBR viewport PNG
  --section <axis>=<off>:<out.png> Render GPU section cutaway PNG (axis: x|y|z; repeatable)
  --explode <factor>:<out.png>     Render radial exploded assembly PNG (0..100; repeatable)
  --animate-param <name>=<start>..<end>:<frames>:<out_dir>
                                   Sweep a document parameter and render N PNG frames (repeatable)
  --animate-mate <id>=<start>..<end>:<frames>:<out_dir>
                                   Sweep a scalar assembly mate and render N PNG frames (repeatable)
  --style <shaded|shaded_edges|wireframe>
                                   Display style for renders (default: shaded)
  --render-mode <interactive|rt>   Render mode for captures (default: interactive)
  --spp <N>                        Samples per pixel for RT captures (positive integer)
  --width <px>                     Render width in pixels (default: 1280)
  --height <px>                    Render height in pixels (default: 800)
  --strict-interference            Fail with non-zero exit if any body interference is found
  --report-json <path>             Write B-Rep JSON report to file instead of stdout
  -h, --help                       Show this help message";

#[derive(Debug)]
struct SectionSpec {
    axis: String,
    offset: f64,
    out: PathBuf,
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
    render: Option<PathBuf>,
    sections: Vec<SectionSpec>,
    explodes: Vec<ExplodeSpec>,
    animations: Vec<AnimateSpec>,
    style: String,
    render_mode: String,
    spp: Option<u32>,
    width: u32,
    height: u32,
    strict_interference: bool,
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
            if parsed.strict_interference && interference_count > 0 {
                let _ = writeln!(
                    std::io::stderr(),
                    "error: --strict-interference failed: {interference_count} colliding body pair(s) detected"
                );
                return ExitCode::from(1);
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
    let mut render = None;
    let mut sections = Vec::new();
    let mut explodes = Vec::new();
    let mut animations = Vec::new();
    let mut style = "shaded".to_owned();
    let mut render_mode = "interactive".to_owned();
    let mut spp: Option<u32> = None;
    let mut width: u32 = 1280;
    let mut height: u32 = 800;
    let mut strict_interference = false;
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
            "--render" => render = Some(PathBuf::from(next_val(&mut i, "--render")?)),
            "--section" => {
                let raw = next_val(&mut i, "--section")?;
                sections.push(parse_section_spec(&raw)?);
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
    Ok(EvalArgs {
        input,
        pbr_packs,
        save,
        export_step,
        export_stl,
        render,
        sections,
        explodes,
        animations,
        style,
        render_mode,
        spp,
        width,
        height,
        strict_interference,
        report_json,
    })
}

fn parse_section_spec(raw: &str) -> Result<SectionSpec, String> {
    let (plane, out) = raw
        .split_once(':')
        .ok_or_else(|| format!("--section expects <axis>=<offset>:<out.png>, got `{raw}`"))?;
    let (axis_raw, offset_raw) = plane
        .split_once('=')
        .ok_or_else(|| format!("--section expects <axis>=<offset>:<out.png>, got `{raw}`"))?;
    let axis = axis_raw.trim().to_ascii_lowercase();
    if !matches!(axis.as_str(), "x" | "y" | "z") {
        return Err(format!(
            "invalid section axis `{axis_raw}`; expected x, y, or z"
        ));
    }
    let offset = offset_raw
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid section offset `{offset_raw}`"))?;
    if out.is_empty() {
        return Err(format!("missing output path in --section `{raw}`"));
    }
    Ok(SectionSpec {
        axis,
        offset,
        out: PathBuf::from(out),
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

    let needs_render = args.render.is_some()
        || !args.sections.is_empty()
        || !args.explodes.is_empty()
        || !args.animations.is_empty();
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
        call_host(&mut host, "view.fit", json!({}), vec![])?;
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
        call_host(
            &mut host,
            "view.section",
            json!({ "enabled": true, "axis": sec.axis, "offset": sec.offset, "flip": false }),
            vec![],
        )?;
        capture_png(
            &mut host,
            &sec.out,
            args.width,
            args.height,
            &args.render_mode,
            args.spp,
        )?;
        call_host(
            &mut host,
            "view.section",
            json!({ "enabled": false }),
            vec![],
        )?;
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
            capture_png(
                &mut host,
                &frame_path,
                args.width,
                args.height,
                &args.render_mode,
                args.spp,
            )?;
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

    let mut report = call_host(&mut host, "observe.report", json!({}), vec![])?;
    let total_ms = total_start.elapsed().as_millis();
    progress(&format!("total elapsed: {total_ms}ms"));
    if let Some(obj) = report.as_object_mut() {
        obj.insert("interference_count".to_owned(), json!(interference_count));
        obj.insert(
            "interferences".to_owned(),
            serde_json::Value::Array(interferences),
        );
        obj.insert(
            "timings_ms".to_owned(),
            json!({
                "load": load_ms,
                "interference": clash_ms,
                "total": total_ms,
            }),
        );
    }
    Ok(report)
}

fn call_host(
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

fn capture_png(
    host: &mut Host,
    out_path: &Path,
    width: u32,
    height: u32,
    render_mode: &str,
    spp: Option<u32>,
) -> Result<(), String> {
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
    let bytes = decode_base64(encoded)?;
    write_bytes(out_path, &bytes)
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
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

fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create directory {}: {err}", parent.display()))?;
    }
    Ok(())
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_parent_dir(path)?;
    std::fs::write(path, bytes).map_err(|err| format!("cannot write {}: {err}", path.display()))
}

fn resolve_abs_path(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        let cwd = std::env::current_dir()
            .map_err(|err| format!("cannot resolve working directory: {err}"))?;
        Ok(cwd.join(path))
    }
}

fn allow_scope_for(path: &Path) -> Vec<PathBuf> {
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
