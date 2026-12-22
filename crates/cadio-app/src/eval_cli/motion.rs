//! Dynamic motion interference sweeps for `cadio eval --check-motion`.

use std::io::Write as _;

use serde_json::{Value, json};

use super::{Host, call_host, progress};

/// One parameter sweep to check for pairwise interference across motion phases.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct MotionCheckSpec {
    pub parameter: String,
    pub start: f64,
    pub end: f64,
    pub steps: usize,
}

impl MotionCheckSpec {
    /// Evenly-spaced phases: `start` inclusive, `end` exclusive.
    ///
    /// Phase `i` in `0..steps` is `start + i * (end - start) / steps`, so a periodic
    /// sweep such as `0..360` never duplicates its closing phase.
    pub(super) fn phase_values(&self) -> Vec<f64> {
        motion_phase_values(self.start, self.end, self.steps)
    }
}

pub(super) fn parse_motion_check_spec(raw: &str) -> Result<MotionCheckSpec, String> {
    let usage = format!("--check-motion expects <param>=<start>..<end>:<steps>, got `{raw}`");
    let (parameter, rest) = raw.split_once('=').ok_or_else(|| usage.clone())?;
    let parameter = parameter.trim();
    if parameter.is_empty() {
        return Err(usage);
    }
    let (range, steps_raw) = rest.split_once(':').ok_or_else(|| usage.clone())?;
    let (start_raw, end_raw) = range.split_once("..").ok_or_else(|| usage.clone())?;
    let start = start_raw
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid motion start `{start_raw}` in --check-motion"))?;
    let end = end_raw
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid motion end `{end_raw}` in --check-motion"))?;
    if !start.is_finite() || !end.is_finite() {
        return Err("motion bounds must be finite in --check-motion".to_owned());
    }
    let steps = steps_raw
        .trim()
        .parse::<usize>()
        .map_err(|_| format!("invalid phase count `{steps_raw}` in --check-motion"))?;
    if !(1..=360).contains(&steps) {
        return Err(format!(
            "motion phase count {steps} out of range 1..=360 in --check-motion"
        ));
    }
    Ok(MotionCheckSpec {
        parameter: parameter.to_owned(),
        start,
        end,
        steps,
    })
}

fn motion_phase_values(start: f64, end: f64, steps: usize) -> Vec<f64> {
    (0..steps)
        .map(|index| start + (end - start) * (index as f64) / (steps as f64))
        .collect()
}

/// Sweep every `--check-motion` parameter and evaluate parallel pairwise interference
/// at each phase. Returns the JSON `motion_checks` entries and the total phase clash count.
pub(super) fn run_motion_checks(
    host: &mut Host,
    checks: &[MotionCheckSpec],
) -> Result<(Vec<Value>, usize), String> {
    let mut reports = Vec::new();
    let mut total_clashes = 0usize;
    for spec in checks {
        if let Some(cfg_name) = host.session().active_configuration()
            && host
                .session()
                .configurations()
                .get(cfg_name)
                .is_some_and(|cfg| cfg.parameters.contains_key(&spec.parameter))
        {
            return Err(format!(
                "parameter `{}` is overridden by active configuration `{cfg_name}`; cannot sweep with --check-motion",
                spec.parameter
            ));
        }
        let original = host
            .session()
            .parameters()
            .get(&spec.parameter)
            .cloned()
            .ok_or_else(|| format!("unknown parameter `{}` in --check-motion", spec.parameter))?;
        let phases = spec.phase_values();
        let mut sweep_error: Option<String> = None;
        for (phase, value) in phases.into_iter().enumerate() {
            let set = call_host(
                host,
                "doc.set_parameter",
                json!({ "name": spec.parameter, "expr": value.to_string() }),
                vec![],
            );
            if let Err(err) = set {
                sweep_error = Some(err);
                break;
            }
            let clash_report =
                match call_host(host, "observe.clash", json!({ "highlight": false }), vec![]) {
                    Ok(report) => report,
                    Err(err) => {
                        sweep_error = Some(format!(
                            "motion check phase {}/{} ({}={value}): {err}",
                            phase + 1,
                            spec.steps,
                            spec.parameter
                        ));
                        break;
                    }
                };
            let clashes = clash_report
                .get("clashes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let clash_count = clashes.len();
            total_clashes += clash_count;
            progress(&format!(
                "motion check `{}` phase {}/{} ({}={value}): {clash_count} clash(es)",
                spec.parameter,
                phase + 1,
                spec.steps,
                spec.parameter
            ));
            if clash_count > 0 {
                let mut err = std::io::stderr().lock();
                for pair in &clashes {
                    let a = pair.get("a").and_then(Value::as_str).unwrap_or("<unknown>");
                    let b = pair.get("b").and_then(Value::as_str).unwrap_or("<unknown>");
                    let volume = pair
                        .get("overlap_volume")
                        .or_else(|| pair.get("overlap"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let _ = writeln!(err, "  - {a} <-> {b} (overlap volume: {volume:.4})");
                }
            }
            reports.push(json!({
                "parameter": spec.parameter,
                "phase": phase,
                "value": value,
                "clash_count": clash_count,
                "clashes": clashes,
            }));
        }
        let restore = call_host(
            host,
            "doc.set_parameter",
            json!({ "name": spec.parameter, "expr": original }),
            vec![],
        );
        if let Some(err) = sweep_error {
            return Err(err);
        }
        restore?;
    }
    Ok((reports, total_clashes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_phases_are_evenly_spaced_start_inclusive_end_exclusive() {
        let spec = parse_motion_check_spec("crank_deg=0..720:4").expect("valid motion check");
        assert_eq!(spec.parameter, "crank_deg");
        assert_eq!(spec.steps, 4);
        assert_eq!(spec.phase_values(), vec![0.0, 180.0, 360.0, 540.0]);
        assert_eq!(
            motion_phase_values(10.0, 20.0, 5),
            vec![10.0, 12.0, 14.0, 16.0, 18.0]
        );
    }

    #[test]
    fn motion_check_rejects_invalid_specs() {
        assert!(parse_motion_check_spec("angle=0..90:0").is_err());
        assert!(parse_motion_check_spec("angle=0..90:361").is_err());
        assert!(parse_motion_check_spec("angle=0..90").is_err());
        assert!(parse_motion_check_spec("=0..90:2").is_err());
        assert!(parse_motion_check_spec("angle=nan..90:2").is_err());
    }

    #[test]
    fn motion_sweep_reports_phase_clashes_and_restores_parameter() {
        let source = r#"
use cadio_design::{Part, Placement};
pub fn slider() -> Part {
    Part::new("slider")
        .param("travel", "0")
        .box_("fixed", 10.0, 10.0, 5.0, 5.0)
        .box_("raw", 10.0, 10.0, 5.0, 5.0)
        .place_feature("move", "raw", Placement::origin())
        .bind("move.x", "travel")
}
"#;
        let mut host = Host::new();
        call_host(
            &mut host,
            "doc.apply_rust_dsl",
            json!({ "source": source }),
            vec![],
        )
        .expect("apply test DSL");
        let spec = parse_motion_check_spec("travel=0..30:3").expect("valid motion spec");
        let (reports, total) = run_motion_checks(&mut host, &[spec]).expect("motion sweep");
        assert_eq!(reports.len(), 3);
        assert_eq!(reports[0]["phase"], json!(0));
        assert_eq!(reports[0]["value"], json!(0.0));
        assert_eq!(reports[0]["clash_count"], json!(1));
        assert_eq!(reports[1]["value"], json!(10.0));
        assert_eq!(reports[1]["clash_count"], json!(0));
        assert_eq!(reports[2]["value"], json!(20.0));
        assert_eq!(reports[2]["clash_count"], json!(0));
        assert_eq!(total, 1);
        assert_eq!(
            host.session().parameters().get("travel"),
            Some(&"0".to_owned())
        );
    }

    fn moving_rings(outer_radius: f64) -> Host {
        let source = r#"
pub fn rings() -> Part {
    Part::new("rings")
        .param("travel", "4")
        .torus("inner", 20.0, 2.0)
        .torus("outer", OUTER_RADIUS, 2.0)
        .place_feature("move", "outer", Placement::origin())
        .bind("move.z", "travel")
}
"#;
        let mut host = Host::new();
        call_host(
            &mut host,
            "doc.apply_rust_dsl",
            json!({ "source": source.replace("OUTER_RADIUS", &outer_radius.to_string()) }),
            vec![],
        )
        .expect("apply rings");
        host
    }

    #[test]
    fn a_thin_ring_intersection_reports_the_revolved_lens_volume() {
        let mut host = moving_rings(23.995);
        let spec = parse_motion_check_spec("travel=4..-4:2").expect("valid motion spec");
        let (reports, total) = run_motion_checks(&mut host, &[spec]).expect("motion sweep");
        assert_eq!(total, 1);
        assert_eq!(reports[0]["clash_count"], 0);
        let pair = &reports[1]["clashes"][0];
        assert_eq!(pair["fallback_used"], false);
        // Rotate the common lens of two radius-2 disks about the ring axis.
        let d = 3.995_f64;
        let lens = 8. * (d / 4.).acos() - 0.5 * d * (16. - d * d).sqrt();
        let expected = std::f64::consts::TAU * (20. + d / 2.) * lens;
        let volume = pair["overlap_volume"].as_f64().expect("measured volume");
        assert!((volume - expected).abs() < 2e-5, "{volume} vs {expected}");
        assert_eq!(host.session().parameters()["travel"], "4");
    }

    #[test]
    fn an_unverified_phase_stops_the_sweep_and_restores_the_parameter() {
        let mut host = moving_rings(23.99999);
        let spec = parse_motion_check_spec("travel=4..-4:2").expect("valid motion spec");
        let error = run_motion_checks(&mut host, &[spec]).expect_err("second phase is unverified");
        assert!(
            error.contains("phase 2/2 (travel=0)") && error.contains("interior overlap"),
            "{error}"
        );
        assert_eq!(host.session().parameters()["travel"], "4");
    }

    #[test]
    fn strict_interference_fails_on_motion_phase_clash_even_when_static_is_clear() {
        let source = r#"
use cadio_design::{Part, Placement};
pub fn slider() -> Part {
    Part::new("slider")
        .param("travel", "20")
        .box_("fixed", 10.0, 10.0, 5.0, 5.0)
        .box_("raw", 10.0, 10.0, 5.0, 5.0)
        .place_feature("move", "raw", Placement::origin())
        .bind("move.x", "travel")
}
"#;
        let tmp = std::env::temp_dir().join(format!(
            "cadio-eval-motion-check-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("create temp dir");
        let dsl_path = tmp.join("slider.rs");
        let report_out = tmp.join("report.json");
        std::fs::write(&dsl_path, source).expect("write test DSL");

        let exit = crate::eval_cli::run(vec![
            dsl_path.display().to_string(),
            "--check-motion".to_owned(),
            "travel=20..0:3".to_owned(),
            "--strict-interference".to_owned(),
            "--report-json".to_owned(),
            report_out.display().to_string(),
        ]);
        assert_eq!(exit, std::process::ExitCode::from(1));
        let report: Value =
            serde_json::from_str(&std::fs::read_to_string(&report_out).expect("read report"))
                .expect("report JSON");
        assert_eq!(report["interference_count"], json!(0));
        assert_eq!(report["motion_clash_count"], json!(1));
        let checks = report["motion_checks"].as_array().expect("motion_checks");
        assert_eq!(checks.len(), 3);
        assert_eq!(checks[0]["clash_count"], json!(0));
        assert_eq!(checks[2]["clash_count"], json!(1));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn motion_sweep_resolves_closed_loop_kinematic_mates_for_clash_check() {
        let mut host = Host::new();
        call_host(
            &mut host,
            "doc.set_parameter",
            json!({ "name": "crank_deg", "expr": "0" }),
            vec![],
        )
        .expect("declare crank_deg");

        // Create a 6x6x6 cube definition and place 5 occurrences for a planar slider-crank:
        // ground, crank (R=10), rod (L=30), piston (at y=40 TDC / y=20 BDC), and tdc_stop (y=40).
        // Separate ground/crank/rod in Z so only piston and tdc_stop share Z=0 and can clash.
        let part_id = call_host(
            &mut host,
            "doc.create_body",
            json!({ "width": 6.0, "height": 6.0, "below": 3.0, "above": 3.0 }),
            vec![],
        )
        .expect("create_body")["id"]
            .as_str()
            .expect("part id")
            .to_owned();

        let place = |host: &mut Host, x: f64, y: f64, z: f64| -> String {
            call_host(
                host,
                "doc.occurrence",
                json!({ "definition": part_id, "x": x, "y": y, "z": z }),
                vec![],
            )
            .expect("occurrence")["id"]
                .as_str()
                .expect("occ id")
                .to_owned()
        };

        let ground = place(&mut host, 0.0, -20.0, -40.0);
        let crank = place(&mut host, 0.0, 0.0, 20.0);
        let rod = place(&mut host, 0.0, 10.0, 40.0);
        let piston = place(&mut host, 0.0, 40.0, 0.0);
        let _tdc_stop = place(&mut host, 0.0, 40.0, 0.0);

        // 1. Driven crank revolute about +Z (anchor at ground (0,20,60) -> world (0,0,20)).
        call_host(
            &mut host,
            cadio_model::commands::MATE,
            json!({
                "id": "crank_drive",
                "parent": { "entity": ground, "origin": [0.0, 20.0, 60.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "main" },
                "child":  { "entity": crank,  "origin": [0.0, 0.0, 0.0],   "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "axis" },
                "kind": { "kind": "revolute", "angle": 0.0 }
            }),
            vec![],
        )
        .expect("crank_drive");

        // 2. Rod big end free revolute on crankpin at crank (0, 10, 20) -> world (0, 10, 40).
        call_host(
            &mut host,
            cadio_model::commands::MATE,
            json!({
                "id": "big_end",
                "parent": { "entity": crank, "origin": [0.0, 10.0, 20.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "pin" },
                "child":  { "entity": rod,   "origin": [0.0, 0.0, 0.0],   "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "big" },
                "kind": { "kind": "free_revolute" }
            }),
            vec![],
        )
        .expect("big_end");

        // 3. Piston free slider along +Y axis at world Z=0 (ground local (0, 20, 40)).
        call_host(
            &mut host,
            cadio_model::commands::MATE,
            json!({
                "id": "piston_slider",
                "parent": { "entity": ground, "origin": [0.0, 20.0, 40.0], "normal": [0.0, 1.0, 0.0], "ref_axis": [0.0, 0.0, 1.0], "label": "bore" },
                "child":  { "entity": piston, "origin": [0.0, 0.0, 0.0],   "normal": [0.0, 1.0, 0.0], "ref_axis": [0.0, 0.0, 1.0], "label": "skirt" },
                "kind": { "kind": "free_slider" }
            }),
            vec![],
        )
        .expect("piston_slider");

        // 4. Rod small end (L=30, z=-40 to meet piston at world Z=0) free revolute to piston wrist pin.
        call_host(
            &mut host,
            cadio_model::commands::MATE,
            json!({
                "id": "wrist_pin",
                "parent": { "entity": rod,    "origin": [0.0, 30.0, -40.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "small" },
                "child":  { "entity": piston, "origin": [0.0, 0.0, 0.0],    "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "wp" },
                "kind": { "kind": "free_revolute" }
            }),
            vec![],
        )
        .expect("wrist_pin");

        // Bind crank_drive record's kind.angle to `crank_deg`.
        let crank_record_id = host
            .session()
            .program()
            .iter()
            .find(|r| {
                r.command == cadio_model::commands::MATE
                    && r.params.get("id").and_then(Value::as_str) == Some("crank_drive")
            })
            .map(|r| r.id.clone())
            .expect("crank_drive record id");
        call_host(
            &mut host,
            "doc.bind_parameter",
            json!({ "target": format!("{crank_record_id}.kind.angle"), "expr": "crank_deg" }),
            vec![],
        )
        .expect("bind crank_drive angle");

        let spec = parse_motion_check_spec("crank_deg=0..360:2").expect("valid motion spec");
        let (reports, total) = run_motion_checks(&mut host, &[spec]).expect("kinematic sweep");
        assert_eq!(reports.len(), 2);
        // Phase 0 (0°): piston at y=40 overlaps tdc_stop at y=40.
        assert_eq!(reports[0]["value"], json!(0.0));
        assert_eq!(reports[0]["clash_count"], json!(1));
        // Phase 1 (180°): piston retracted to y=20, clear of tdc_stop at y=40.
        assert_eq!(reports[1]["value"], json!(180.0));
        assert_eq!(reports[1]["clash_count"], json!(0));
        assert_eq!(total, 1);
        assert_eq!(
            host.session().parameters().get("crank_deg"),
            Some(&"0".to_owned())
        );
    }
}
