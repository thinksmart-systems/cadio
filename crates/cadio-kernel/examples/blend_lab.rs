//! Offline Blend Lab diagnostics (`blend-sections-v1` and `blend-lab-v2`).
//! See `docs/product/blend-lab.md` for the scope of each measurement.

use cadio_kernel::{
    KernelError, Limit,
    blend::{BlendResult, OverflowMode, fillet_edges, fillet_edges_with_overflow},
    blend_lab::{
        AttemptExecOutcome, AttemptWorkerRequest, AttemptWorkerResponse, BlendStrategy,
        CandidateRecipe, EvalBudget, EvalTolerances,
        housing::GearboxHousingSpec,
        solvers::{SolveInput, execute_worker_request},
        suite::{build_frozen_v2_cases_filtered, evaluate_case, evaluate_case_with_executor},
    },
    extrude, is_closed, mass, pcurve, tessellate, validate,
};
use cadio_model::{Body, EntityId, Point2, Point3, Profile, SurfaceDef, Tolerance};
use serde_json::{Value, json};
use std::env;
use std::f64::consts::FRAC_PI_4;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const RADIUS_TOL_MM: f64 = 1e-6;
const VOLUME_TOL_MM3: f64 = 1e-5;
const LENGTH: f64 = 10.0;

fn prism(profile: Profile) -> Body {
    let half = Limit::offset(LENGTH / 2.0);
    let mut body = extrude(&profile, half, half, Tolerance::default())
        .unwrap_or_else(|e| panic!("lab fixture failed: {e}"));
    body.sweep = None;
    body
}

// Re-select on the intermediate body, never by a stale edge index.
fn longitudinal(body: &Body, x: f64, y: f64) -> Result<EntityId, String> {
    let mut edges = body.edges.iter().filter(|edge| {
        [-LENGTH / 2., LENGTH / 2.].into_iter().all(|z| {
            edge.vertices.iter().any(|&id| {
                body.vertex(id).is_some_and(|v| {
                    v.point.distance(Point3::new(x, y, z)) <= body.tolerance.linear()
                })
            })
        })
    });
    match (edges.next(), edges.next()) {
        (Some(edge), None) => Ok(edge.id),
        _ => Err(format!("expected one longitudinal edge at ({x}, {y})")),
    }
}

fn circumradius(a: Point3, b: Point3, c: Point3) -> f64 {
    let (x, y, z) = (a.distance(b), b.distance(c), c.distance(a));
    let h = (x + y + z) * 0.5;
    x * y * z / (4.0 * (h * (h - x) * (h - y) * (h - z)).sqrt())
}

// Both stocks have only plane faces. Measure the new faces, excluding unused surfaces.
fn radii(body: &Body) -> Option<(usize, f64, f64, bool)> {
    let mut sampled = false;
    let mut samples = Vec::new();
    let mut count = 0;
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let surface = body.surface(face.surface)?;
        match surface {
            SurfaceDef::Plane { .. } => continue,
            SurfaceDef::Cylinder { radius, .. } => samples.push(*radius),
            SurfaceDef::Nurbs(_) => {
                sampled = true;
                for u in [0.1, 0.3, 0.5, 0.7, 0.9] {
                    let at = |v| pcurve::point_at(surface, (u, v));
                    for mid in [0.25, 0.5, 0.75] {
                        samples.push(circumradius(at(mid - 0.15)?, at(mid)?, at(mid + 0.15)?));
                    }
                }
            }
            _ => return None,
        }
        count += 1;
    }
    if samples.is_empty() || samples.iter().any(|r| !r.is_finite()) {
        return None;
    }
    let min = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let max = samples.into_iter().fold(0., f64::max);
    Some((count, min, max, sampled))
}

fn signed_land(body: &Body) -> Option<f64> {
    let mut contacts = [None; 2];
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if !matches!(body.surface(face.surface)?, SurfaceDef::Cylinder { .. }) {
            continue;
        }
        let mut side = None;
        let mut contact = None;
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            for v in body.edge(coedge.edge)?.vertices {
                let p = body.vertex(v)?.point;
                if p.y.abs() <= body.tolerance.linear() {
                    contact = Some(p.x);
                } else if (p.x.abs() - 3.).abs() <= body.tolerance.linear() {
                    side = Some(usize::from(p.x > 0.));
                }
            }
        }
        if contacts[side?].replace(contact?).is_some() {
            return None;
        }
    }
    Some(contacts[1]? - contacts[0]?)
}

fn observe(result: Result<Body, Failure>, r: f64, ribs: bool) -> Value {
    let body = match result {
        Err(Failure(kind, reason)) => {
            return json!({"built": false, "failure": kind, "reason": reason});
        }
        Ok(body) => body,
    };
    if let Err(error) = validate::validate(&body) {
        return json!({"built": true, "valid": false, "reason": format!("{error:?}")});
    }
    let mesh = tessellate(&body, body.tolerance);
    let mut row = json!({"built": true, "valid": true,
        "mesh_closed": mesh.as_deref().ok().map(is_closed),
        "mesh_error": mesh.err().map(|e| e.to_string())});
    if let Some((count, min, max, sampled)) = radii(&body) {
        row["radius_sampled"] = json!(sampled);
        row["curved_faces"] = json!(count);
        row["radius_mm"] = json!([min, max]);
        row["radius_matches"] = json!((min - r).abs().max((max - r).abs()) <= RADIUS_TOL_MM);
    }
    if ribs {
        let land = signed_land(&body);
        row["land_mm"] = json!(land);
        row["ordered_contacts"] = json!(land.map(|d| d >= -body.tolerance.linear()));
    }
    if ribs && 2. * r <= 6. {
        let expected = LENGTH * (24. * 4. + 2. * 4. * 8. + 2. * r * r * (1. - FRAC_PI_4));
        match mass::try_volume(&body) {
            Ok(actual) if actual.is_finite() => {
                row["volume_mm3"] = json!(actual);
                row["volume_error_mm3"] = json!(actual - expected);
                row["volume_matches"] = json!((actual - expected).abs() <= VOLUME_TOL_MM3);
            }
            _ => row["volume_matches"] = Value::Null,
        }
    }
    row
}

fn report(case: &str, strategy: &str, r: f64, result: Result<Body, Failure>) {
    let mut row = observe(result, r, case == "rib_roots");
    row["case"] = json!(case);
    row["strategy"] = json!(strategy);
    row["requested_mm"] = json!(r);
    println!("{row}");
}

struct Failure(&'static str, String);

fn solve_error(error: KernelError) -> Failure {
    let kind = match error {
        KernelError::Unsupported { .. } => "refused",
        KernelError::Degenerate { .. } => "degenerate",
        KernelError::Ambiguous { .. } => "ambiguous",
        KernelError::InvalidTopology { .. } => "invalid_topology",
    };
    Failure(kind, error.to_string())
}

fn narrow_face() -> Result<(), String> {
    let tol = Tolerance::default();
    let bar = prism(Profile::rectangle(2., 10.));
    let edge = longitudinal(&bar, 1., 5.)?;
    let keep = longitudinal(&bar, -1., 5.)?;
    for r in [1., 1.5, 1.9, 1.99, 2., 2.01, 2.1, 2.5, 3., 5.] {
        let result = fillet_edges_with_overflow(
            &bar,
            &[edge],
            &[keep],
            r,
            OverflowMode::RollOverKeepEdge,
            tol,
        );
        report(
            "narrow_face",
            "rollover",
            r,
            result.map(|s| s.body).map_err(solve_error),
        );
    }
    Ok(())
}

fn rib_roots() -> Result<(), String> {
    let tol = Tolerance::default();
    let points = [
        (-12., -4.),
        (12., -4.),
        (12., 0.),
        (7., 0.),
        (7., 8.),
        (3., 8.),
        (3., 0.),
        (-3., 0.),
        (-3., 8.),
        (-7., 8.),
        (-7., 0.),
        (-12., 0.),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let stock =
        prism(Profile::polyline(&points).unwrap_or_else(|e| panic!("rib section failed: {e:?}")));
    let left = longitudinal(&stock, -3., 0.)?;
    let right = longitudinal(&stock, 3., 0.)?;
    for r in [1., 2.9, 2.99, 3., 3.01, 3.1, 4.] {
        let together = fillet_edges(&stock, &[left, right], r, tol);
        report(
            "rib_roots",
            "together",
            r,
            together.map(|s| s.body).map_err(solve_error),
        );
        for (order, first, x) in [("left_first", left, 3.), ("right_first", right, -3.)] {
            let result = fillet_edges(&stock, &[first], r, tol)
                .map_err(solve_error)
                .and_then(|step| {
                    let second = longitudinal(&step.body, x, 0.)
                        .map_err(|reason| Failure("selection", reason))?;
                    fillet_edges(&step.body, &[second], r, tol)
                        .map(|s| s.body)
                        .map_err(solve_error)
                });
            report("rib_roots", order, r, result);
        }
    }
    Ok(())
}

fn run_attempt_worker() -> Result<(), String> {
    let mut raw = Vec::new();
    io::stdin()
        .read_to_end(&mut raw)
        .map_err(|e| format!("worker stdin read failed: {e}"))?;
    let req: AttemptWorkerRequest =
        serde_json::from_slice(&raw).map_err(|e| format!("worker request decode failed: {e}"))?;
    let resp = execute_worker_request(&req);
    let out =
        serde_json::to_vec(&resp).map_err(|e| format!("worker response encode failed: {e}"))?;
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&out)
        .map_err(|e| format!("worker stdout write failed: {e}"))?;
    stdout
        .flush()
        .map_err(|e| format!("worker stdout flush failed: {e}"))
}

fn spawn_isolated_attempt(
    exe: &Path,
    input: &SolveInput<'_>,
    recipe: &CandidateRecipe,
    timeout_ms: u64,
) -> AttemptExecOutcome {
    let t0 = Instant::now();
    let req = AttemptWorkerRequest {
        stock: input.stock.clone(),
        selectors: input.selectors.to_vec(),
        keep_selectors: input.keep_selectors.to_vec(),
        recipe: recipe.clone(),
        body_tol: input.body_tol,
    };
    let payload = match serde_json::to_vec(&req) {
        Ok(bytes) => bytes,
        Err(err) => {
            return AttemptExecOutcome::Crashed {
                duration_us: t0.elapsed().as_micros() as u64,
                exit_code: None,
                reason: format!("failed to serialize attempt request: {err}"),
            };
        }
    };

    let mut child = match Command::new(exe)
        .arg("--attempt-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(err) => {
            return AttemptExecOutcome::Crashed {
                duration_us: t0.elapsed().as_micros() as u64,
                exit_code: None,
                reason: format!("failed to spawn isolated attempt worker: {err}"),
            };
        }
    };

    let stdin_handle = child.stdin.take().map(|mut stdin| {
        thread::spawn(move || {
            let _ = stdin.write_all(&payload);
        })
    });
    let stdout_handle = child.stdout.take().map(|mut stdout| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout.read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|mut stderr| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            buf
        })
    });

    let deadline = Duration::from_millis(timeout_ms.max(1));
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if t0.elapsed() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let duration_us = t0.elapsed().as_micros() as u64;
    if let Some(h) = stdin_handle {
        let _ = h.join();
    }
    let stdout_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    let Some(exit_status) = status else {
        return AttemptExecOutcome::TimedOut {
            duration_us,
            reason: format!("isolated attempt exceeded {timeout_ms} ms budget"),
        };
    };

    if !exit_status.success() {
        let stderr_text = String::from_utf8_lossy(&stderr_bytes);
        let snippet: String = stderr_text.trim().chars().take(240).collect();
        return AttemptExecOutcome::Crashed {
            duration_us,
            exit_code: exit_status.code(),
            reason: if snippet.is_empty() {
                format!("isolated attempt worker exited with status {exit_status}")
            } else {
                format!("isolated attempt worker exited with status {exit_status}: {snippet}")
            },
        };
    }

    match serde_json::from_slice::<AttemptWorkerResponse>(&stdout_bytes) {
        Ok(AttemptWorkerResponse::Ok { body, journal }) => AttemptExecOutcome::Built {
            result: Box::new(BlendResult {
                body: *body,
                journal,
            }),
            duration_us,
        },
        Ok(AttemptWorkerResponse::Err { kind, reason }) => AttemptExecOutcome::Failed {
            kind,
            reason,
            duration_us,
            exit_code: Some(0),
        },
        Err(err) => AttemptExecOutcome::Crashed {
            duration_us,
            exit_code: exit_status.code(),
            reason: format!("isolated attempt worker returned invalid JSON: {err}"),
        },
    }
}

fn run_v2(
    case_filter: Option<&str>,
    strategy_filter: Option<&str>,
    budget: EvalBudget,
    isolate_attempts: bool,
) -> Result<(), String> {
    let cases = build_frozen_v2_cases_filtered(case_filter)?;
    let tolerances = EvalTolerances::default();
    let strategies = [
        BlendStrategy::OneShot,
        BlendStrategy::BoundedSearch,
        BlendStrategy::JointOverlap,
    ];
    let current_exe = if isolate_attempts {
        Some(env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?)
    } else {
        None
    };

    for case in &cases {
        for strategy in strategies {
            if let Some(sf) = strategy_filter
                && strategy.as_str() != sf
            {
                continue;
            }
            let row = if let Some(exe) = current_exe.as_deref() {
                evaluate_case_with_executor(case, strategy, budget, tolerances, |input, recipe| {
                    spawn_isolated_attempt(exe, input, recipe, budget.timeout_ms_per_attempt)
                })
            } else {
                evaluate_case(case, strategy, budget, tolerances)
            };
            println!("{row}");
        }
    }
    Ok(())
}

fn inspect_housing() -> Result<(), String> {
    let spec = GearboxHousingSpec::default();
    let body = spec
        .build(Tolerance::default())
        .map_err(|e| format!("build housing: {e}"))?;
    eprintln!(
        "Housing faces={} edges={} verts={} vol={:.6} expected={:.6}",
        body.face_count(),
        body.edges.len(),
        body.vertices.len(),
        mass::try_volume(&body).unwrap_or(f64::NAN),
        spec.analytical_stock_volume_mm3()
    );
    for e in &body.edges {
        let Some(c) = body.curve(e.curve) else {
            continue;
        };
        if matches!(c, cadio_model::CurveDef::Circle { .. }) {
            eprintln!("  circle edge {:?}: {:?} verts={:?}", e.id, c, e.vertices);
        } else {
            let p0 = body.vertex(e.vertices[0]).map(|v| v.point);
            let p1 = body.vertex(e.vertices[1]).map(|v| v.point);
            if let (Some(a), Some(b)) = (p0, p1)
                && a.x > -2.0
                && a.x < 1.0
                && (a.z - b.z).abs() > 1.0
            {
                eprintln!(
                    "  rib-boss vert edge {:?}: ({:.4},{:.4},{:.4})->({:.4},{:.4},{:.4}) curve={:?}",
                    e.id, a.x, a.y, a.z, b.x, b.y, b.z, c
                );
            }
        }
    }
    Ok(())
}

fn parse_flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--attempt-worker") {
        return run_attempt_worker();
    }
    if args.iter().any(|a| a == "--inspect-housing") {
        return inspect_housing();
    }
    if args.iter().any(|a| a == "--v1") {
        rib_roots()?;
        return narrow_face();
    }
    let case_filter = parse_flag(&args, "--case");
    let strategy_filter = parse_flag(&args, "--strategy");
    let mut budget = EvalBudget::default();
    if let Some(v) = parse_flag(&args, "--max-attempts") {
        budget.max_attempts = v
            .parse::<usize>()
            .map_err(|e| format!("invalid --max-attempts `{v}`: {e}"))?;
    }
    if let Some(v) = parse_flag(&args, "--timeout-ms") {
        budget.timeout_ms_per_attempt = v
            .parse::<u64>()
            .map_err(|e| format!("invalid --timeout-ms `{v}`: {e}"))?;
    }
    let isolate_attempts = !args.iter().any(|a| a == "--in-process");
    run_v2(case_filter, strategy_filter, budget, isolate_attempts)
}
