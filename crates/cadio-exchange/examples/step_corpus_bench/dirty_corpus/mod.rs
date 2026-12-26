//! Deterministic generator for the 110-case clean-provenance dirty AP214/AP242 STEP regression
//! corpus across all 10 industrial interop categories (`>= 105` cases total, `11` per category:
//! 9 recoverable + 2 intentionally unrecoverable negative controls per category).
//!
//! All STEP payloads are synthesized programmatically from Cadio's own geometry and clean Part 21
//! templates per `docs/provenance.md`. Files are written strictly to caller-supplied temporary
//! directories outside the repository and are never committed to Git.

#![allow(dead_code)]
#![allow(
    clippy::expect_used,
    reason = "deterministic benchmark corpus generator"
)]

mod assembly_cases;
mod curve_cases;
#[allow(
    clippy::duplicate_mod,
    reason = "shared between step_corpus_bench example and step_interop_corpus integration test"
)]
#[path = "../synth_geom.rs"]
mod synth_geom;
mod topo_cases;

use std::f64::consts::{FRAC_PI_2, PI};
use std::fs;
use std::path::{Path, PathBuf};

use cadio_exchange::step::{
    StepAssemblyChild, StepAssemblyNode, StepNestedAssembly, step_nested_assembly_text, step_text,
};
use cadio_kernel::revolve::plane_for;
use cadio_kernel::{Limit, extrude, mass, revolve};
use cadio_model::{
    Axis, Body, Domain, NurbsSurface, OccurrencePlacement, Point2, Point3, Profile, Sense,
    SurfaceDef, SurfaceRef, Tolerance, Unit, Vector3,
};

/// The 10 required dirty-STEP interop regression categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DirtyCategory {
    SliverMicro,
    OpenGaps,
    InvertedOrient,
    PCurves,
    DegeneratePoles,
    PeriodicSeams,
    Units,
    BasisCurves,
    RationalNurbs,
    NestedAssemblies,
}

impl DirtyCategory {
    pub(crate) const ALL: [DirtyCategory; 10] = [
        Self::SliverMicro,
        Self::OpenGaps,
        Self::InvertedOrient,
        Self::PCurves,
        Self::DegeneratePoles,
        Self::PeriodicSeams,
        Self::Units,
        Self::BasisCurves,
        Self::RationalNurbs,
        Self::NestedAssemblies,
    ];

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::SliverMicro => "cat01_sliver_micro",
            Self::OpenGaps => "cat02_open_gaps",
            Self::InvertedOrient => "cat03_inverted_orient",
            Self::PCurves => "cat04_pcurves",
            Self::DegeneratePoles => "cat05_degenerate_poles",
            Self::PeriodicSeams => "cat06_periodic_seams",
            Self::Units => "cat07_units",
            Self::BasisCurves => "cat08_basis_curves",
            Self::RationalNurbs => "cat09_rational_nurbs",
            Self::NestedAssemblies => "cat10_nested_assemblies",
        }
    }
}

/// Expected evaluation outcome for a dirty-STEP regression case.
#[derive(Clone, Debug)]
pub(crate) enum DirtyExpectation {
    /// Imports and heals to a valid, watertight solid that round-trips cleanly through STEP.
    RecoverableSolid {
        expected_vol: Option<f64>,
        vol_tol_rel: f64,
        expect_pre_open: bool,
        expect_pre_inverted: bool,
        expect_pre_sliver: bool,
        expect_pre_missing_pcurves: bool,
        expect_pre_degenerate: bool,
    },
    /// Imports with an explicit `SURFACE_CURVE` PCurve fallback warning in `StepImportReport`,
    /// then heals to a valid, watertight solid with restored PCurves and round-trips through STEP.
    RecoverableSurfaceCurveFallback { expected_vol: f64 },
    /// Imports as a valid `BodyKind::Wire` containing at least `min_edges` edges.
    RecoverableWire { min_edges: usize },
    /// Imports via `read_assembly_with_report` with exact occurrence count, total volume, and
    /// optional per-instance world translation expectations (`(name, [x, y, z])` in mm).
    RecoverableAssembly {
        expected_instances: usize,
        expected_total_vol: f64,
        expected_placements: Vec<(String, [f64; 3])>,
    },
    /// Intentionally malformed / out-of-subset STEP that must refuse cleanly without panicking.
    UnrecoverableRefusal,
    /// Intentionally macroscopic open / missing-face shell that must never panic and must
    /// honestly report remaining `open_edges > 0` after healing without dropping valid faces.
    UnrecoverableOpenShell { min_surviving_faces: usize },
}

impl DirtyExpectation {
    pub(crate) fn solid(expected_vol: f64, vol_tol_rel: f64) -> Self {
        Self::RecoverableSolid {
            expected_vol: Some(expected_vol),
            vol_tol_rel,
            expect_pre_open: false,
            expect_pre_inverted: false,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: false,
            expect_pre_degenerate: false,
        }
    }
}

/// One generated dirty-STEP case on disk.
#[derive(Clone, Debug)]
pub(crate) struct DirtyCase {
    pub(crate) id: String,
    pub(crate) category: DirtyCategory,
    pub(crate) path: PathBuf,
    pub(crate) expectation: DirtyExpectation,
}

/// Generate all 110 dirty AP214/AP242 STEP cases (11 per category) into `out_dir`.
pub(crate) fn generate_dirty_corpus(out_dir: &Path) -> Result<Vec<DirtyCase>, String> {
    fs::create_dir_all(out_dir).map_err(|e| {
        format!(
            "failed to create dirty corpus dir {}: {e}",
            out_dir.display()
        )
    })?;
    let mut cases = Vec::with_capacity(110);
    topo_cases::gen_cat01_sliver_micro(out_dir, &mut cases)?;
    topo_cases::gen_cat02_open_gaps(out_dir, &mut cases)?;
    topo_cases::gen_cat03_inverted_orient(out_dir, &mut cases)?;
    topo_cases::gen_cat04_pcurves(out_dir, &mut cases)?;
    topo_cases::gen_cat05_degenerate_poles(out_dir, &mut cases)?;
    curve_cases::gen_cat06_periodic_seams(out_dir, &mut cases)?;
    curve_cases::gen_cat07_units(out_dir, &mut cases)?;
    curve_cases::gen_cat08_basis_curves(out_dir, &mut cases)?;
    assembly_cases::gen_cat09_rational_nurbs(out_dir, &mut cases)?;
    assembly_cases::gen_cat10_nested_assemblies(out_dir, &mut cases)?;
    Ok(cases)
}

pub(super) fn emit_case(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
    category: DirtyCategory,
    name: &str,
    step: String,
    expectation: DirtyExpectation,
) -> Result<(), String> {
    let dir = out_dir.join(category.slug());
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let id = format!("{}/{name}", category.slug());
    let path = dir.join(format!("{name}.step"));
    fs::write(&path, step).map_err(|e| format!("write {}: {e}", path.display()))?;
    cases.push(DirtyCase {
        id,
        category,
        path,
        expectation,
    });
    Ok(())
}

pub(super) fn step_header_mm(name: &str) -> String {
    format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Cadio clean-provenance dirty STEP case {name}'),'2;1');\n\
         FILE_NAME('{name}.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','dirty_corpus','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n"
    )
}

pub(super) fn box_body(w: f64, h: f64, d: f64) -> Body {
    extrude(
        &Profile::rectangle(w, h),
        Limit::offset(d * 0.5),
        Limit::offset(d * 0.5),
        Tolerance::default(),
    )
    .expect("box")
}

pub(super) fn cyl_body(r: f64, h: f64) -> Body {
    extrude(
        &Profile::circle(r),
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .expect("cylinder")
}

pub(super) fn regular_polygon_body(sides: usize, radius: f64, h: f64) -> Body {
    let pts: Vec<Point2> = (0..sides)
        .map(|i| {
            let a = 2.0 * PI * (i as f64) / (sides as f64);
            Point2::new(radius * a.cos(), radius * a.sin())
        })
        .collect();
    extrude(
        &Profile::polyline(&pts).expect("polygon profile"),
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .expect("polygon prism")
}

pub(super) fn sphere_body(r: f64) -> Body {
    synth_geom::synth_sphere_ball(r)
}

pub(super) fn cone_body(r_bot: f64, r_top: f64, h: f64) -> Body {
    let mut pts = vec![Point2::new(0.0, 0.0), Point2::new(r_bot, 0.0)];
    if r_top > 1e-6 {
        pts.push(Point2::new(r_top, h));
    }
    pts.push(Point2::new(0.0, h));
    let profile = Profile::polyline(&pts).expect("cone profile");
    revolve(&profile, plane_for(Axis::Z), Axis::Z, Tolerance::default()).expect("cone")
}

pub(super) fn torus_body(major: f64, minor: f64) -> Body {
    synth_geom::synth_torus(major, minor)
}

pub(super) fn to_step_mm(body: &Body) -> Result<String, String> {
    step_text(body, Unit::Millimetre).map_err(|e| format!("step_text failed: {e}"))
}

/// Parse the `#id=BODY;` lines from a Part 21 `DATA;` section into an ordered map and max ID.
fn parse_step_entities(step: &str) -> (std::collections::BTreeMap<u64, String>, u64) {
    let mut map = std::collections::BTreeMap::new();
    let mut max_id = 1000u64;
    let mut in_data = false;
    for line in step.lines() {
        let t = line.trim();
        if t == "DATA;" {
            in_data = true;
            continue;
        }
        if t == "ENDSEC;" && in_data {
            break;
        }
        if !in_data || !t.starts_with('#') {
            continue;
        }
        if let Some(eq) = t.find('=')
            && let Ok(id) = t[1..eq].trim().parse::<u64>()
        {
            max_id = max_id.max(id);
            map.insert(id, t[eq + 1..].trim().to_owned());
        }
    }
    (map, max_id)
}

/// Extract all `#<id>` numeric references appearing in a STEP entity RHS string.
fn extract_step_refs(rhs: &str) -> Vec<u64> {
    let bytes = rhs.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start
                && let Ok(id) = rhs[start..end].parse::<u64>()
            {
                out.push(id);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Replace `#<old>` token occurrences in `rhs` according to `remap`.
fn remap_step_refs(rhs: &str, remap: &std::collections::BTreeMap<u64, u64>) -> String {
    let bytes = rhs.as_bytes();
    let mut out = String::with_capacity(rhs.len() + 16);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start
                && let Ok(id) = rhs[start..end].parse::<u64>()
            {
                let mapped = remap.get(&id).copied().unwrap_or(id);
                out.push('#');
                out.push_str(&mapped.to_string());
                i = end;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

/// Insert extra STEP entity lines right before `ENDSEC;` of the `DATA;` section.
fn insert_before_data_endsec(step: &str, extra_lines: &[String]) -> String {
    let mut in_data = false;
    let mut out = String::with_capacity(step.len() + extra_lines.len() * 64);
    for line in step.lines() {
        if line.trim() == "DATA;" {
            in_data = true;
        }
        if in_data && line.trim() == "ENDSEC;" {
            for e in extra_lines {
                out.push_str(e);
                out.push('\n');
            }
            in_data = false;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Drop the last `#face` reference from `CLOSED_SHELL('',(...))` in STEP text to create an open shell.
pub(super) fn drop_last_face_from_step_shell(step: &str) -> String {
    let mut out = String::with_capacity(step.len());
    for line in step.lines() {
        if line.contains("=CLOSED_SHELL('',(")
            && let (Some(open), Some(close)) = (line.find("'',("), line.rfind("));"))
        {
            let inside = &line[open + 4..close];
            let mut refs: Vec<&str> = inside.split(',').collect();
            if refs.len() > 1 {
                refs.pop();
                out.push_str(&line[..open + 4]);
                out.push_str(&refs.join(","));
                out.push_str("));\n");
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Append a 4-edge planar sliver `ADVANCED_FACE` into the `CLOSED_SHELL` of a valid STEP solid.
pub(super) fn append_sliver_face_to_step(
    step: &str,
    x0: f64,
    y0: f64,
    z0: f64,
    z1: f64,
    sliver_w: f64,
) -> String {
    let (_, max_id) = parse_step_entities(step);
    let base = max_id + 100;
    let dz = (z1 - z0).abs();
    let extra = vec![
        format!("#{}=CARTESIAN_POINT('',({x0},{y0},{z0}));", base),
        format!(
            "#{}=CARTESIAN_POINT('',({},{y0},{z0}));",
            base + 1,
            x0 + sliver_w
        ),
        format!(
            "#{}=CARTESIAN_POINT('',({},{y0},{z1}));",
            base + 2,
            x0 + sliver_w
        ),
        format!("#{}=CARTESIAN_POINT('',({x0},{y0},{z1}));", base + 3),
        format!("#{}=VERTEX_POINT('',#{});", base + 4, base),
        format!("#{}=VERTEX_POINT('',#{});", base + 5, base + 1),
        format!("#{}=VERTEX_POINT('',#{});", base + 6, base + 2),
        format!("#{}=VERTEX_POINT('',#{});", base + 7, base + 3),
        format!("#{}=DIRECTION('',(1.,0.,0.));", base + 8),
        format!("#{}=DIRECTION('',(0.,0.,1.));", base + 9),
        format!("#{}=DIRECTION('',(-1.,0.,0.));", base + 10),
        format!("#{}=DIRECTION('',(0.,0.,-1.));", base + 11),
        format!("#{}=VECTOR('',#{},{sliver_w});", base + 12, base + 8),
        format!("#{}=VECTOR('',#{},{dz});", base + 13, base + 9),
        format!("#{}=VECTOR('',#{},{sliver_w});", base + 14, base + 10),
        format!("#{}=VECTOR('',#{},{dz});", base + 15, base + 11),
        format!("#{}=LINE('',#{},#{});", base + 16, base, base + 12),
        format!("#{}=LINE('',#{},#{});", base + 17, base + 1, base + 13),
        format!("#{}=LINE('',#{},#{});", base + 18, base + 2, base + 14),
        format!("#{}=LINE('',#{},#{});", base + 19, base + 3, base + 15),
        format!(
            "#{}=EDGE_CURVE('',#{},#{},#{},.T.);",
            base + 20,
            base + 4,
            base + 5,
            base + 16
        ),
        format!(
            "#{}=EDGE_CURVE('',#{},#{},#{},.T.);",
            base + 21,
            base + 5,
            base + 6,
            base + 17
        ),
        format!(
            "#{}=EDGE_CURVE('',#{},#{},#{},.T.);",
            base + 22,
            base + 6,
            base + 7,
            base + 18
        ),
        format!(
            "#{}=EDGE_CURVE('',#{},#{},#{},.T.);",
            base + 23,
            base + 7,
            base + 4,
            base + 19
        ),
        format!("#{}=ORIENTED_EDGE('',*,*,#{},.T.);", base + 24, base + 20),
        format!("#{}=ORIENTED_EDGE('',*,*,#{},.T.);", base + 25, base + 21),
        format!("#{}=ORIENTED_EDGE('',*,*,#{},.T.);", base + 26, base + 22),
        format!("#{}=ORIENTED_EDGE('',*,*,#{},.T.);", base + 27, base + 23),
        format!(
            "#{}=EDGE_LOOP('',(#{},#{},#{},#{}));",
            base + 28,
            base + 24,
            base + 25,
            base + 26,
            base + 27
        ),
        format!("#{}=FACE_OUTER_BOUND('',#{},.T.);", base + 29, base + 28),
        format!("#{}=DIRECTION('',(0.,1.,0.));", base + 30),
        format!(
            "#{}=AXIS2_PLACEMENT_3D('',#{},#{},#{});",
            base + 31,
            base,
            base + 30,
            base + 8
        ),
        format!("#{}=PLANE('',#{});", base + 32, base + 31),
        format!(
            "#{}=ADVANCED_FACE('',(#{}),#{},.T.);",
            base + 33,
            base + 29,
            base + 32
        ),
    ];
    let sliver_face = base + 33;
    let mut patched = String::with_capacity(step.len() + 32);
    for line in step.lines() {
        if line.contains("=CLOSED_SHELL('',(")
            && let Some(close) = line.rfind("));")
        {
            patched.push_str(&line[..close]);
            patched.push_str(&format!(",#{sliver_face}));\n"));
            continue;
        }
        patched.push_str(line);
        patched.push('\n');
    }
    insert_before_data_endsec(&patched, &extra)
}

/// Split the first straight `LINE` `EDGE_CURVE` in STEP text into a micro-edge of length `micro_len`
/// plus the shortened remainder edge, updating all referencing `EDGE_LOOP`s cleanly.
pub(super) fn inject_step_micro_edge(step: &str, micro_len: f64) -> String {
    let (entities, max_id) = parse_step_entities(step);
    let parse_triple = |rhs: &str| -> Option<[f64; 3]> {
        let open = rhs.find("'',(")?;
        let close = rhs[open + 4..].find(')')?;
        let vals: Vec<f64> = rhs[open + 4..open + 4 + close]
            .split(',')
            .filter_map(|s| s.trim().parse::<f64>().ok())
            .collect();
        (vals.len() == 3).then(|| [vals[0], vals[1], vals[2]])
    };
    // Find first EDGE_CURVE whose direct geometry is a LINE of length > 1.0.
    let mut target = None;
    for (&ec_id, rhs) in &entities {
        if !rhs.starts_with("EDGE_CURVE(") {
            continue;
        }
        let refs = extract_step_refs(rhs);
        if refs.len() != 3 || refs[0] == refs[1] {
            continue;
        }
        let geom_rhs = match entities.get(&refs[2]) {
            Some(g) => g,
            None => continue,
        };
        let line_id = if geom_rhs.starts_with("LINE(") {
            refs[2]
        } else if geom_rhs.starts_with("SURFACE_CURVE(") {
            let sc_refs = extract_step_refs(geom_rhs);
            match sc_refs.first().copied() {
                Some(cid) if entities.get(&cid).is_some_and(|s| s.starts_with("LINE(")) => cid,
                _ => continue,
            }
        } else {
            continue;
        };
        let line_refs = extract_step_refs(&entities[&line_id]);
        if line_refs.len() != 2 {
            continue;
        }
        let Some(p0) = entities.get(&line_refs[0]).and_then(|s| parse_triple(s)) else {
            continue;
        };
        let vec_rhs = match entities.get(&line_refs[1]) {
            Some(v) if v.starts_with("VECTOR(") => v,
            _ => continue,
        };
        let vec_refs = extract_step_refs(vec_rhs);
        let Some(&dir_id) = vec_refs.first() else {
            continue;
        };
        let Some(dir) = entities.get(&dir_id).and_then(|s| parse_triple(s)) else {
            continue;
        };
        let len_str = vec_rhs
            .rsplit(',')
            .next()
            .unwrap_or("")
            .trim_end_matches(");")
            .trim();
        let Ok(len) = len_str.parse::<f64>() else {
            continue;
        };
        if len > 1.0 {
            target = Some((ec_id, refs[0], refs[1], line_refs[0], dir_id, p0, dir, len));
            break;
        }
    }
    let Some((ec_id, v0, v1, p0_id, dir_id, p0, dir, len)) = target else {
        return step.to_owned();
    };
    let dlen = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
        .sqrt()
        .max(1e-12);
    let u = [dir[0] / dlen, dir[1] / dlen, dir[2] / dlen];
    let pm = [
        p0[0] + u[0] * micro_len,
        p0[1] + u[1] * micro_len,
        p0[2] + u[2] * micro_len,
    ];
    let base = max_id + 100;
    let p_mid_id = base;
    let v_mid_id = base + 1;
    let vec_short_id = base + 2;
    let line_short_id = base + 3;
    let ec_short_id = base + 4;
    let vec_long_id = base + 5;
    let line_long_id = base + 6;

    let mut extra = vec![
        format!(
            "#{p_mid_id}=CARTESIAN_POINT('',({},{},{}));",
            pm[0], pm[1], pm[2]
        ),
        format!("#{v_mid_id}=VERTEX_POINT('',#{p_mid_id});"),
        format!("#{vec_short_id}=VECTOR('',#{dir_id},{micro_len});"),
        format!("#{line_short_id}=LINE('',#{p0_id},#{vec_short_id});"),
        format!("#{ec_short_id}=EDGE_CURVE('',#{v0},#{v_mid_id},#{line_short_id},.T.);"),
        format!("#{vec_long_id}=VECTOR('',#{dir_id},{});", len - micro_len),
        format!("#{line_long_id}=LINE('',#{p_mid_id},#{vec_long_id});"),
    ];
    // Find ORIENTED_EDGEs referencing ec_id and create paired micro oriented edges.
    let mut oe_pairs: std::collections::BTreeMap<u64, (u64, bool)> =
        std::collections::BTreeMap::new();
    let mut next_oe = base + 10;
    for (&oe_id, rhs) in &entities {
        if rhs.starts_with("ORIENTED_EDGE(") && extract_step_refs(rhs).contains(&ec_id) {
            let fwd = rhs.ends_with(",.T.);");
            let flag_s = if fwd { ".T." } else { ".F." };
            extra.push(format!(
                "#{next_oe}=ORIENTED_EDGE('',*,*,#{ec_short_id},{flag_s});"
            ));
            oe_pairs.insert(oe_id, (next_oe, fwd));
            next_oe += 1;
        }
    }
    let mut patched = String::with_capacity(step.len() + 256);
    for line in step.lines() {
        let t = line.trim();
        if t.starts_with(&format!("#{ec_id}=")) {
            patched.push_str(&format!(
                "#{ec_id}=EDGE_CURVE('',#{v_mid_id},#{v1},#{line_long_id},.T.);\n"
            ));
            continue;
        }
        if t.contains("=EDGE_LOOP('',(") {
            let mut updated = line.to_owned();
            for (&orig_oe, &(micro_oe, fwd)) in &oe_pairs {
                let needle = format!("#{orig_oe}");
                if let Some(pos) = updated.find(&needle) {
                    let after = pos + needle.len();
                    let next_ch = updated.as_bytes().get(after).copied();
                    if matches!(next_ch, Some(b',') | Some(b')')) {
                        let repl = if fwd {
                            format!("#{micro_oe},#{orig_oe}")
                        } else {
                            format!("#{orig_oe},#{micro_oe}")
                        };
                        updated.replace_range(pos..after, &repl);
                    }
                }
            }
            patched.push_str(&updated);
            patched.push('\n');
            continue;
        }
        patched.push_str(line);
        patched.push('\n');
    }
    insert_before_data_endsec(&patched, &extra)
}

/// Detach the first `ADVANCED_FACE` of `CLOSED_SHELL` in STEP text by cloning its reachable
/// topology & geometry subgraph and shifting every 3D `CARTESIAN_POINT` in the clone by `shift`.
pub(super) fn shift_first_face_in_step(step: &str, shift: Vector3) -> String {
    let (entities, max_id) = parse_step_entities(step);
    let Some(first_face) = entities
        .iter()
        .find(|(_, rhs)| rhs.starts_with("ADVANCED_FACE("))
        .map(|(&id, _)| id)
    else {
        return step.to_owned();
    };
    // BFS over all referenced entities of first_face, excluding 2D context / unit records.
    let mut visited = std::collections::BTreeSet::new();
    let mut stack = vec![first_face];
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        if let Some(rhs) = entities.get(&id) {
            // Do not clone shared 2D representation context / unit entities.
            if rhs.starts_with("GEOMETRIC_REPRESENTATION_CONTEXT(")
                || rhs.contains("REPRESENTATION_CONTEXT")
                || rhs.starts_with("(")
            {
                visited.remove(&id);
                continue;
            }
            for child in extract_step_refs(rhs) {
                if !visited.contains(&child) {
                    stack.push(child);
                }
            }
        }
    }
    let mut remap = std::collections::BTreeMap::new();
    for (next_id, &id) in (max_id + 100..).zip(visited.iter()) {
        remap.insert(id, next_id);
    }
    let mut extra = Vec::with_capacity(visited.len());
    for &orig_id in &visited {
        let new_id = remap[&orig_id];
        let rhs = &entities[&orig_id];
        if rhs.starts_with("CARTESIAN_POINT(")
            && let (Some(open), Some(close)) = (rhs.find("'',("), rhs.rfind("));"))
        {
            let coords: Vec<f64> = rhs[open + 4..close]
                .split(',')
                .filter_map(|s| s.trim().parse::<f64>().ok())
                .collect();
            if coords.len() == 3 {
                extra.push(format!(
                    "#{new_id}=CARTESIAN_POINT('',({},{},{}));",
                    coords[0] + shift.x,
                    coords[1] + shift.y,
                    coords[2] + shift.z
                ));
                continue;
            }
        }
        extra.push(format!("#{new_id}={}", remap_step_refs(rhs, &remap)));
    }
    let new_face = remap[&first_face];
    let mut patched = String::with_capacity(step.len() + 64);
    for line in step.lines() {
        if line.contains("=CLOSED_SHELL('',(") {
            let needle = format!("#{first_face}");
            if let Some(pos) = line.find(&needle) {
                let after = pos + needle.len();
                if matches!(line.as_bytes().get(after), Some(b',') | Some(b')')) {
                    let mut u = line.to_owned();
                    u.replace_range(pos..after, &format!("#{new_face}"));
                    patched.push_str(&u);
                    patched.push('\n');
                    continue;
                }
            }
        }
        patched.push_str(line);
        patched.push('\n');
    }
    insert_before_data_endsec(&patched, &extra)
}

/// Flip the `ADVANCED_FACE` `same_sense` boolean on the specified 0-based face occurrences in STEP text.
pub(super) fn flip_step_advanced_faces(step: &str, indices: &[usize]) -> String {
    let mut out = String::with_capacity(step.len());
    let mut seen = 0usize;
    for line in step.lines() {
        if line.contains("=ADVANCED_FACE(") {
            let should_flip = indices.contains(&seen);
            seen += 1;
            if should_flip
                && let Some(flipped) = line
                    .strip_suffix(",.T.);")
                    .map(|p| format!("{p},.F.);"))
                    .or_else(|| line.strip_suffix(",.F.);").map(|p| format!("{p},.T.);")))
            {
                out.push_str(&flipped);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Flip `FACE_OUTER_BOUND` orientation flag on specified 0-based occurrences in STEP text.
pub(super) fn flip_step_face_bounds(step: &str, indices: &[usize]) -> String {
    let mut out = String::with_capacity(step.len());
    let mut seen = 0usize;
    for line in step.lines() {
        if line.contains("=FACE_OUTER_BOUND(") {
            let should_flip = indices.contains(&seen);
            seen += 1;
            if should_flip
                && let Some(flipped) = line
                    .strip_suffix(",.T.);")
                    .map(|p| format!("{p},.F.);"))
                    .or_else(|| line.strip_suffix(",.F.);").map(|p| format!("{p},.T.);")))
            {
                out.push_str(&flipped);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Replace `SI_UNIT(.MILLI.,.METRE.)` and rebind `GLOBAL_UNIT_ASSIGNED_CONTEXT` to the custom
/// unit entities in `unit_entities` so the reader tests pure external unit scaling.
fn rewrite_step_with_unit(step: &str, unit_entities: &str, unit_scale_mm: f64) -> String {
    let mut old_len_id: Option<u64> = None;
    for line in step.lines() {
        if line.contains("SI_UNIT(.MILLI.,.METRE.)")
            && let Some(rest) = line.trim().strip_prefix('#')
            && let Some((num, _)) = rest.split_once('=')
        {
            old_len_id = num.trim().parse::<u64>().ok();
        }
    }
    let mut new_len_id: Option<u64> = None;
    let mut new_angle_id: Option<u64> = None;
    for line in unit_entities.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('#')
            && let Some((num, rhs)) = rest.split_once('=')
            && let Ok(id) = num.trim().parse::<u64>()
        {
            if rhs.contains("PLANE_ANGLE_UNIT") {
                new_angle_id = Some(id);
            } else if rhs.contains("LENGTH_UNIT") || rhs.contains("SI_UNIT(") {
                new_len_id = Some(id);
            }
        }
    }

    let mut lines = Vec::new();
    for line in step.lines() {
        if line.starts_with("FILE_DESCRIPTION(") {
            lines.push("FILE_DESCRIPTION(('external unit test'),'2;1');".to_owned());
            continue;
        }
        if line.contains("SI_UNIT(.MILLI.,.METRE.)") {
            continue;
        }
        if line.contains("GLOBAL_UNIT_ASSIGNED_CONTEXT((") {
            let mut updated = line.to_owned();
            if let (Some(old_id), Some(new_id)) = (old_len_id, new_len_id) {
                let old_tok = format!("#{old_id}");
                let new_tok = format!("#{new_id}");
                updated = updated.replacen(&old_tok, &new_tok, 1);
            }
            if let Some(ang_id) = new_angle_id
                && let Some(pos) = updated.find("))REPRESENTATION_CONTEXT")
            {
                updated.insert_str(pos, &format!(",#{ang_id}"));
            }
            lines.push(updated);
            continue;
        }
        if line == "ENDSEC;" && lines.iter().any(|l| l == "DATA;") {
            for u in unit_entities.lines() {
                lines.push(u.to_owned());
            }
            lines.push(line.to_owned());
            continue;
        }
        lines.push(line.to_owned());
    }
    let _ = unit_scale_mm;
    lines.join("\n") + "\n"
}

pub(super) fn scaled_box_step_with_unit(
    w: f64,
    h: f64,
    d: f64,
    unit_scale_mm: f64,
    unit_block: &str,
) -> Result<String, String> {
    let body = box_body(w / unit_scale_mm, h / unit_scale_mm, d / unit_scale_mm);
    let raw = to_step_mm(&body)?;
    Ok(rewrite_step_with_unit(&raw, unit_block, unit_scale_mm))
}

/// Remove all `PCURVE` / `SURFACE_CURVE` wrappers by clearing `pcurve` before emitting STEP.
pub(super) fn strip_all_pcurves(mut body: Body) -> Body {
    for face in body.shells.iter_mut().flat_map(|s| &mut s.faces) {
        for c in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
            c.pcurve = None;
        }
    }
    body
}

/// Inject a divergent `PCURVE` offset into `SURFACE_CURVE` `PCURVE` 2D points in STEP text.
pub(super) fn corrupt_first_pcurve_points(step: &str) -> String {
    let mut out = String::with_capacity(step.len());
    let mut corrupted = 0usize;
    for line in step.lines() {
        // 2D CARTESIAN_POINTs used by PCURVEs have exactly 2 coordinates: `('',(x,y))`.
        if corrupted < 4
            && line.contains("=CARTESIAN_POINT('',(")
            && let Some(open) = line.find("'',(")
        {
            let coords = &line[open + 4..];
            if let Some(close) = coords.find(')') {
                let inside = &coords[..close];
                if inside.split(',').count() == 2 {
                    corrupted += 1;
                    let prefix = &line[..open + 4];
                    let suffix = &coords[close..];
                    out.push_str(&format!("{prefix}77.0,88.0{suffix}\n"));
                    continue;
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

// =================================================================================================
// Category 1: Sliver faces & micro-edges (11 cases: 9 recoverable, 2 negative)
// =================================================================================================
