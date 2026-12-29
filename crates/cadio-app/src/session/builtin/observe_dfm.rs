//! 3D-printing and CNC machinability DFM checks for `observe.lint` and `cadio eval --strict-dfm`.

use std::borrow::Cow;
use std::collections::BTreeMap;

use cadio_design::rules::{Process, Rule};
use cadio_model::{Body, Tolerance, Vector3};

use super::observe::{LintFinding, LintParams};
use crate::session::Session;
use crate::session::command::CommandError;

/// Canonical `LintFinding::code` values produced by DFM checks.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) const DFM_FINDING_CODES: &[&str] = &[
    "overhang_violation",
    "print_clearance_violation",
    "internal_fillet_violation",
    "undercut_violation",
    "pocket_aspect_violation",
    "dfm_check_unsupported",
];

/// Return `true` if `code` is a DFM finding emitted by `observe.lint`.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn is_dfm_finding_code(code: &str) -> bool {
    DFM_FINDING_CODES.contains(&code)
}

/// Validated explicit DFM parameters parsed from `LintParams`.
#[derive(Clone, Debug, Default)]
pub(crate) struct ParsedDfmParams {
    pub max_overhang_deg: Option<f64>,
    pub build_axis: Vector3,
    pub min_internal_fillet: Option<f64>,
    pub tool_axis: Vector3,
    pub check_undercuts: bool,
    pub tool_axes: Vec<Vector3>,
    pub max_pocket_aspect_ratio: Option<f64>,
    pub print_process: Option<Process>,
}

/// Validate and parse optional DFM parameters from `LintParams`.
pub(crate) fn parse_dfm_params(params: &LintParams) -> Result<ParsedDfmParams, CommandError> {
    if let Some(deg) = params.max_overhang_deg
        && (!deg.is_finite() || !(0.0..=90.0).contains(&deg))
    {
        return Err(CommandError::InvalidParams(
            "`max_overhang_deg` must be finite and within 0..=90".to_owned(),
        ));
    }
    if let Some(r) = params.min_internal_fillet
        && (!r.is_finite() || r <= 0.0)
    {
        return Err(CommandError::InvalidParams(
            "`min_internal_fillet` must be a positive finite number".to_owned(),
        ));
    }
    if let Some(ratio) = params.max_pocket_aspect_ratio
        && (!ratio.is_finite() || ratio <= 0.0)
    {
        return Err(CommandError::InvalidParams(
            "`max_pocket_aspect_ratio` must be a positive finite number".to_owned(),
        ));
    }

    let build_axis = match params.build_axis.as_deref() {
        Some(raw) => parse_axis_str(raw, "build_axis")?,
        None => Vector3::new(0.0, 0.0, 1.0),
    };
    let tool_axis = match params.tool_axis.as_deref() {
        Some(raw) => parse_axis_str(raw, "tool_axis")?,
        None => Vector3::new(0.0, 0.0, 1.0),
    };
    let tool_axes = match params.tool_axes.as_ref() {
        Some(list) if !list.is_empty() => {
            let mut parsed = Vec::with_capacity(list.len());
            for raw in list {
                parsed.push(parse_axis_str(raw, "tool_axes")?);
            }
            parsed
        }
        Some(_) => {
            return Err(CommandError::InvalidParams(
                "`tool_axes` must not be empty".to_owned(),
            ));
        }
        None => vec![tool_axis],
    };
    let print_process = match params.print_process.as_deref() {
        Some(raw) => Some(parse_process_str(raw)?),
        None => None,
    };

    Ok(ParsedDfmParams {
        max_overhang_deg: params.max_overhang_deg,
        build_axis,
        min_internal_fillet: params.min_internal_fillet,
        tool_axis,
        check_undercuts: params.check_undercuts == Some(true),
        tool_axes,
        max_pocket_aspect_ratio: params.max_pocket_aspect_ratio,
        print_process,
    })
}

/// Run explicit per-body DFM checks requested via `LintParams`.
pub(crate) fn lint_body_dfm(
    id: &str,
    body: &Body,
    dfm: &ParsedDfmParams,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    if let Some(limit_deg) = dfm.max_overhang_deg {
        check_overhang_finding(id, body, dfm.build_axis, limit_deg, tolerance, findings);
    }
    if let Some(min_r) = dfm.min_internal_fillet {
        check_internal_fillet_finding(id, body, min_r, dfm.tool_axis, tolerance, findings);
    }
    if dfm.check_undercuts {
        check_undercuts_finding(id, body, &dfm.tool_axes, tolerance, findings);
    }
    if let Some(max_ratio) = dfm.max_pocket_aspect_ratio {
        check_pocket_aspect_finding(id, body, max_ratio, dfm.tool_axis, tolerance, findings);
    }
}

/// Run assembly-level `print_process` clearance check and any DFM rules declared in the session's
/// authored Rust DSL source.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lint_session_dfm(
    session: &Session,
    placed: &[crate::session::links::PlacedBody<'_>],
    placed_bodies: &[(String, Cow<'_, Body>)],
    params: &LintParams,
    dfm: &ParsedDfmParams,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    let mm_scale = session.unit().millimetres_per_unit();
    if let Some(process) = dfm.print_process {
        check_assembly_print_clearance(placed_bodies, process, mm_scale, tolerance, findings);
    }

    if params.check_declared_dfm == Some(false) {
        return;
    }
    let Some(source) = session.authored_rust_source() else {
        return;
    };
    let Ok(evaluated) = cadio_design::eval_rust_dsl(source) else {
        return;
    };

    // Map declared part names to their visible placed occurrences using each `PlacedBody`'s
    // resolved `definition` (so assembly occurrences like `asm/bracket#1` resolve back to the
    // hidden source part `bracket` / `bracket/body`).
    let mut part_bodies: BTreeMap<String, Vec<(String, &Body)>> = BTreeMap::new();
    for (pb, (occ_id, body)) in placed.iter().zip(placed_bodies.iter()) {
        let mut keys = std::collections::BTreeSet::new();
        keys.insert(pb.definition.to_owned());
        if let Some((def_prefix, _)) = pb.definition.split_once('/') {
            keys.insert(def_prefix.to_owned());
        }
        keys.insert(occ_id.clone());
        if let Some((occ_prefix, _)) = occ_id.split_once('/') {
            keys.insert(occ_prefix.to_owned());
        }
        for key in keys {
            let entry = part_bodies.entry(key).or_default();
            if !entry.iter().any(|(existing_id, _)| existing_id == occ_id) {
                entry.push((occ_id.clone(), body.as_ref()));
            }
        }
    }

    for part in &evaluated.parts {
        let targets = part_bodies
            .get(part.name())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for rule in part.rules() {
            match rule {
                Rule::MaxOverhang {
                    limit_deg,
                    build_axis,
                } => {
                    let [x, y, z] = build_axis.unit_vector();
                    let dir = Vector3::new(x, y, z);
                    for (id, body) in targets {
                        check_overhang_finding(id, body, dir, *limit_deg, tolerance, findings);
                    }
                }
                Rule::PrintClearance { process } => {
                    check_part_print_clearance(
                        targets,
                        placed_bodies,
                        *process,
                        mm_scale,
                        tolerance,
                        findings,
                    );
                }
                Rule::MinInternalFillet {
                    min_radius,
                    tool_axis,
                } => {
                    let [x, y, z] = tool_axis.unit_vector();
                    let axis = Vector3::new(x, y, z);
                    for (id, body) in targets {
                        check_internal_fillet_finding(
                            id,
                            body,
                            min_radius.value(),
                            axis,
                            tolerance,
                            findings,
                        );
                    }
                }
                Rule::NoUndercuts { tool_axes } => {
                    let axes: Vec<Vector3> = tool_axes
                        .iter()
                        .map(|a| {
                            let [x, y, z] = a.unit_vector();
                            Vector3::new(x, y, z)
                        })
                        .collect();
                    for (id, body) in targets {
                        check_undercuts_finding(id, body, &axes, tolerance, findings);
                    }
                }
                Rule::MaxPocketAspectRatio {
                    max_ratio,
                    tool_axis,
                } => {
                    let [x, y, z] = tool_axis.unit_vector();
                    let axis = Vector3::new(x, y, z);
                    for (id, body) in targets {
                        check_pocket_aspect_finding(
                            id, body, *max_ratio, axis, tolerance, findings,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

fn check_overhang_finding(
    id: &str,
    body: &Body,
    build_dir: Vector3,
    limit_deg: f64,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    match cadio_kernel::dfm::evaluate_overhang(body, build_dir, limit_deg, tolerance) {
        Ok(report) if !report.offending_faces.is_empty() => {
            let face_ids: Vec<String> = report
                .offending_faces
                .iter()
                .map(|f| f.value().to_string())
                .collect();
            findings.push(LintFinding {
                code: "overhang_violation".to_owned(),
                severity: "error".to_owned(),
                message: format!(
                    "body `{id}` overhang {:.1}° exceeds limit {:.1}° on face(s) [{}]",
                    report.worst_overhang_deg,
                    limit_deg,
                    face_ids.join(", ")
                ),
                bodies: vec![id.to_owned()],
                value: Some(report.worst_overhang_deg),
            });
        }
        Ok(_) => {}
        Err(err) => {
            findings.push(LintFinding {
                code: "dfm_check_unsupported".to_owned(),
                severity: "warning".to_owned(),
                message: format!("body `{id}` overhang check refused: {err}"),
                bodies: vec![id.to_owned()],
                value: None,
            });
        }
    }
}

fn check_internal_fillet_finding(
    id: &str,
    body: &Body,
    min_radius: f64,
    tool_axis: Vector3,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    match cadio_kernel::dfm::min_internal_fillet(body, min_radius, tool_axis, tolerance) {
        Ok(violations) if !violations.is_empty() => {
            let worst_r = violations
                .iter()
                .map(|v| v.measured_radius)
                .fold(f64::INFINITY, f64::min);
            findings.push(LintFinding {
                code: "internal_fillet_violation".to_owned(),
                severity: "error".to_owned(),
                message: format!(
                    "body `{id}` has {} internal corner/fillet violation(s) below {:.2} mm (min R={:.2} mm)",
                    violations.len(),
                    min_radius,
                    worst_r
                ),
                bodies: vec![id.to_owned()],
                value: Some(worst_r),
            });
        }
        Ok(_) => {}
        Err(err) => {
            findings.push(LintFinding {
                code: "dfm_check_unsupported".to_owned(),
                severity: "warning".to_owned(),
                message: format!("body `{id}` internal fillet check refused: {err}"),
                bodies: vec![id.to_owned()],
                value: None,
            });
        }
    }
}

fn check_undercuts_finding(
    id: &str,
    body: &Body,
    tool_axes: &[Vector3],
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    match cadio_kernel::dfm::no_undercuts(body, tool_axes, tolerance) {
        Ok(violations) if !violations.is_empty() => {
            let face_ids: Vec<String> = violations
                .iter()
                .map(|v| v.face.value().to_string())
                .collect();
            findings.push(LintFinding {
                code: "undercut_violation".to_owned(),
                severity: "error".to_owned(),
                message: format!(
                    "body `{id}` has {} undercut face(s) inaccessible from configured tool axis/axes: [{}]",
                    violations.len(),
                    face_ids.join(", ")
                ),
                bodies: vec![id.to_owned()],
                value: Some(violations.len() as f64),
            });
        }
        Ok(_) => {}
        Err(err) => {
            findings.push(LintFinding {
                code: "dfm_check_unsupported".to_owned(),
                severity: "warning".to_owned(),
                message: format!("body `{id}` undercut check refused: {err}"),
                bodies: vec![id.to_owned()],
                value: None,
            });
        }
    }
}

fn check_pocket_aspect_finding(
    id: &str,
    body: &Body,
    max_ratio: f64,
    tool_axis: Vector3,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    match cadio_kernel::dfm::max_pocket_aspect_ratio(body, max_ratio, tool_axis, tolerance) {
        Ok(violations) if !violations.is_empty() => {
            let worst = violations
                .iter()
                .map(|v| v.aspect_ratio)
                .fold(0.0_f64, f64::max);
            findings.push(LintFinding {
                code: "pocket_aspect_violation".to_owned(),
                severity: "error".to_owned(),
                message: format!(
                    "body `{id}` has {} pocket/slot aspect-ratio violation(s) (worst {:.2}:1 > {:.2}:1)",
                    violations.len(),
                    worst,
                    max_ratio
                ),
                bodies: vec![id.to_owned()],
                value: Some(worst),
            });
        }
        Ok(_) => {}
        Err(err) => {
            findings.push(LintFinding {
                code: "dfm_check_unsupported".to_owned(),
                severity: "warning".to_owned(),
                message: format!("body `{id}` pocket aspect-ratio check refused: {err}"),
                bodies: vec![id.to_owned()],
                value: None,
            });
        }
    }
}

fn check_assembly_print_clearance(
    placed_bodies: &[(String, Cow<'_, Body>)],
    process: Process,
    mm_scale: f64,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    for i in 0..placed_bodies.len() {
        for j in (i + 1)..placed_bodies.len() {
            let (id_a, body_a) = &placed_bodies[i];
            let (id_b, body_b) = &placed_bodies[j];
            check_pair_print_clearance(
                id_a,
                body_a.as_ref(),
                id_b,
                body_b.as_ref(),
                process,
                mm_scale,
                tolerance,
                findings,
            );
        }
    }
}

fn check_part_print_clearance(
    targets: &[(String, &Body)],
    all_bodies: &[(String, Cow<'_, Body>)],
    process: Process,
    mm_scale: f64,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    for (own_id, own_body) in targets {
        for (other_id, other_body) in all_bodies {
            if other_id == own_id {
                continue;
            }
            check_pair_print_clearance(
                own_id,
                own_body,
                other_id,
                other_body.as_ref(),
                process,
                mm_scale,
                tolerance,
                findings,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_pair_print_clearance(
    id_a: &str,
    body_a: &Body,
    id_b: &str,
    body_b: &Body,
    process: Process,
    mm_scale: f64,
    tolerance: Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    let min_clearance = process.min_clearance_mm();
    match cadio_kernel::gap::bodies_gap(body_a, body_b, tolerance) {
        Ok(gap) => {
            let gap_mm = gap.distance * mm_scale;
            let tol_mm = tolerance.linear() * mm_scale;
            if gap_mm + tol_mm < min_clearance {
                findings.push(LintFinding {
                    code: "print_clearance_violation".to_owned(),
                    severity: "error".to_owned(),
                    message: format!(
                        "bodies `{id_a}` and `{id_b}` clearance {gap_mm:.3} mm is below {} minimum {min_clearance:.2} mm",
                        process.as_str(),
                    ),
                    bodies: vec![id_a.to_owned(), id_b.to_owned()],
                    value: Some(gap_mm),
                });
            }
        }
        Err(err) => {
            findings.push(LintFinding {
                code: "dfm_check_unsupported".to_owned(),
                severity: "warning".to_owned(),
                message: format!(
                    "bodies `{id_a}` and `{id_b}` print clearance check refused: {err}"
                ),
                bodies: vec![id_a.to_owned(), id_b.to_owned()],
                value: None,
            });
        }
    }
}

fn parse_axis_str(raw: &str, field: &str) -> Result<Vector3, CommandError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "x" | "+x" => Ok(Vector3::new(1.0, 0.0, 0.0)),
        "y" | "+y" => Ok(Vector3::new(0.0, 1.0, 0.0)),
        "z" | "+z" => Ok(Vector3::new(0.0, 0.0, 1.0)),
        "-x" | "negx" | "neg_x" => Ok(Vector3::new(-1.0, 0.0, 0.0)),
        "-y" | "negy" | "neg_y" => Ok(Vector3::new(0.0, -1.0, 0.0)),
        "-z" | "negz" | "neg_z" => Ok(Vector3::new(0.0, 0.0, -1.0)),
        _ => Err(CommandError::InvalidParams(format!(
            "`{field}` expects one of x, y, z, -x, -y, -z; got `{raw}`"
        ))),
    }
}

fn parse_process_str(raw: &str) -> Result<Process, CommandError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fdm" => Ok(Process::Fdm),
        "sla" => Ok(Process::Sla),
        "sls" => Ok(Process::Sls),
        _ => Err(CommandError::InvalidParams(format!(
            "`print_process` expects one of fdm, sla, sls; got `{raw}`"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_kernel::Limit;
    use cadio_kernel::extrude::extrude;
    use cadio_model::{BodyKind, Point2, Profile, Unit};

    #[test]
    fn refused_print_clearance_emits_dfm_check_unsupported_finding() {
        let tol = Tolerance::default();
        let solid = extrude(
            &Profile::rectangle(10.0, 10.0),
            Limit::offset(5.0),
            Limit::offset(5.0),
            tol,
        )
        .expect("solid box");
        let mut empty = solid.clone();
        empty.kind = BodyKind::Wire;
        empty.shells.clear();

        let placed = vec![
            ("solid".to_owned(), Cow::Borrowed(&solid)),
            ("wire".to_owned(), Cow::Borrowed(&empty)),
        ];

        let mut asm_findings = Vec::new();
        check_assembly_print_clearance(&placed, Process::Fdm, 1.0, tol, &mut asm_findings);
        assert_eq!(asm_findings.len(), 1);
        assert_eq!(asm_findings[0].code, "dfm_check_unsupported");
        assert!(is_dfm_finding_code(&asm_findings[0].code));

        let mut part_findings = Vec::new();
        check_part_print_clearance(
            &[("solid".to_owned(), &solid)],
            &placed,
            Process::Fdm,
            1.0,
            tol,
            &mut part_findings,
        );
        assert_eq!(part_findings.len(), 1);
        assert_eq!(part_findings[0].code, "dfm_check_unsupported");
        assert!(is_dfm_finding_code(&part_findings[0].code));
    }

    #[test]
    fn print_clearance_converts_inch_document_coordinates_to_millimetres() {
        let tol = Tolerance::default();
        let rect = |x0: f64, x1: f64| {
            Profile::polyline(&[
                Point2::new(x0, 0.0),
                Point2::new(x1, 0.0),
                Point2::new(x1, 1.0),
                Point2::new(x0, 1.0),
            ])
            .expect("rect")
        };
        let a =
            extrude(&rect(0.0, 1.0), Limit::offset(0.5), Limit::offset(0.5), tol).expect("cube a");
        // 0.02 in = 0.508 mm > 0.30 mm FDM clearance -> must pass.
        let b_ok = extrude(
            &rect(1.02, 2.02),
            Limit::offset(0.5),
            Limit::offset(0.5),
            tol,
        )
        .expect("cube b_ok");
        let mm_scale = Unit::Inch.millimetres_per_unit();
        let mut pass_findings = Vec::new();
        check_assembly_print_clearance(
            &[
                ("a".to_owned(), Cow::Borrowed(&a)),
                ("b".to_owned(), Cow::Borrowed(&b_ok)),
            ],
            Process::Fdm,
            mm_scale,
            tol,
            &mut pass_findings,
        );
        assert!(
            pass_findings.is_empty(),
            "0.02 in (0.508 mm) gap must pass FDM 0.30 mm clearance, got {pass_findings:?}"
        );

        // 0.005 in = 0.127 mm < 0.30 mm FDM clearance -> must fail and report mm value.
        let b_tight = extrude(
            &rect(1.005, 2.005),
            Limit::offset(0.5),
            Limit::offset(0.5),
            tol,
        )
        .expect("cube b_tight");
        let mut fail_findings = Vec::new();
        check_assembly_print_clearance(
            &[
                ("a".to_owned(), Cow::Borrowed(&a)),
                ("b".to_owned(), Cow::Borrowed(&b_tight)),
            ],
            Process::Fdm,
            mm_scale,
            tol,
            &mut fail_findings,
        );
        assert_eq!(fail_findings.len(), 1);
        assert_eq!(fail_findings[0].code, "print_clearance_violation");
        let reported_mm = fail_findings[0].value.expect("reported mm value");
        assert!(
            (reported_mm - 0.127).abs() < 1e-3,
            "expected ~0.127 mm, got {reported_mm}"
        );
    }
}
