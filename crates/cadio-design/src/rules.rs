//! What a design requires of its geometry, and the answer evaluation gives.
//!
//! A rule is a value in the source; its answer is a report. The report names the kernel, the
//! unit and the tolerance it was measured at, because those are what the numbers mean.

use std::collections::BTreeMap;

use cadio_kernel::dfm::{
    evaluate_overhang, max_pocket_aspect_ratio, min_internal_fillet, no_undercuts,
};
use cadio_kernel::mass::volume;
use cadio_kernel::wall::min_wall;
use cadio_model::{Body, SourceLocation, Tolerance, Vector3};

use crate::anchor::Axis;
use crate::design::{Finding, Outcome};
use crate::manifest::FailOn;
use crate::part::Part;
use crate::unit::{IntoDeg, Length, Millimetre};

/// Additive manufacturing process preset for DFM print-clearance checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Process {
    /// Fused Deposition Modeling (minimum clearance 0.30 mm).
    Fdm,
    /// Stereolithography (minimum clearance 0.15 mm).
    Sla,
    /// Selective Laser Sintering (minimum clearance 0.25 mm).
    Sls,
}

impl Process {
    /// Recommended minimum assembly clearance in millimetres for moving or mating printed parts.
    pub const fn min_clearance_mm(self) -> f64 {
        match self {
            Process::Fdm => 0.30,
            Process::Sla => 0.15,
            Process::Sls => 0.25,
        }
    }

    /// Lowercase canonical label for reports and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Process::Fdm => "fdm",
            Process::Sla => "sla",
            Process::Sls => "sls",
        }
    }
}

/// What a design requires.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    /// No material thinner than this.
    MinWall(Length<Millimetre>),
    /// No wall thinner than `bound`, and a wall within `allowance` of it is still the design's
    /// intent: the band is declared where the bound is, so a borderline wall reads as "short by
    /// 0.01, allowance 0.005" rather than as a bare number.
    MinWallWithin {
        bound: Length<Millimetre>,
        allowance: Length<Millimetre>,
    },
    /// No more than this many grams, at a stated density.
    Mass {
        max_grams: f64,
        /// Grams per cubic millimetre; a rule without one is refused rather than guessed.
        density: Option<f64>,
    },
    /// The gap between this part and `with`, which the design states must land here.
    ///
    /// The two parts have to sit somewhere, so the answer measures them where their placements
    /// put them; a part that sits at the origin is still placed, and a part that built no body
    /// is refused rather than passed.
    Fit {
        with: &'static str,
        declared: Length<Millimetre>,
        tolerance: Length<Millimetre>,
    },
    /// The size of the body, which must fit inside this box: a printer bed, a stock size, a
    /// shipping crate. Measured on the mesh the kernel builds, so a curved body's extent is its
    /// geometry and not the two seam vertices a cylinder happens to have.
    Envelope { within: [Length<Millimetre>; 3] },
    /// The least space this part and `with` must keep between them.
    Clearance {
        with: &'static str,
        least: Length<Millimetre>,
    },
    /// Maximum overhang angle from vertical relative to `build_axis` (in degrees, 0..=90).
    MaxOverhang { limit_deg: f64, build_axis: Axis },
    /// Minimum assembly clearance required for a 3D-printing process preset.
    PrintClearance { process: Process },
    /// Minimum internal vertical corner radius parallel to `tool_axis` for CNC milling.
    MinInternalFillet {
        min_radius: Length<Millimetre>,
        tool_axis: Axis,
    },
    /// No back-facing or occluded undercut faces relative to `tool_axes`.
    NoUndercuts { tool_axes: Vec<Axis> },
    /// Maximum pocket, hole, or slot depth-to-width/diameter ratio along `tool_axis`.
    MaxPocketAspectRatio { max_ratio: f64, tool_axis: Axis },
}

impl Rule {
    /// A minimum wall with a declared allowance: the bound, and how far below it a measured wall is
    /// still the design's intent. Spelled `Rule::min_wall(mm(1.05), mm(0.005))` in a source, which
    /// is Rust's spelling of `1.05 ± 0.005`; Rust has no `±` operator, and `a +- b` already means
    /// subtraction.
    pub fn min_wall(bound: Length<Millimetre>, allowance: Length<Millimetre>) -> Rule {
        Rule::MinWallWithin { bound, allowance }
    }

    /// A body that must fit inside a box, in x, y and z.
    pub fn envelope(x: Length<Millimetre>, y: Length<Millimetre>, z: Length<Millimetre>) -> Rule {
        Rule::Envelope { within: [x, y, z] }
    }

    /// Maximum 3D-printing overhang angle from vertical relative to `build_axis`.
    pub fn max_overhang(limit: impl IntoDeg, build_axis: Axis) -> Rule {
        Rule::MaxOverhang {
            limit_deg: limit.into_deg(),
            build_axis,
        }
    }

    /// Minimum 3D-printing clearance preset across mating bodies in the design/assembly.
    pub fn print_clearance(process: Process) -> Rule {
        Rule::PrintClearance { process }
    }

    /// Minimum internal vertical corner radius parallel to `tool_axis` for CNC milling.
    pub fn min_internal_fillet(min_radius: Length<Millimetre>, tool_axis: Axis) -> Rule {
        Rule::MinInternalFillet {
            min_radius,
            tool_axis,
        }
    }

    /// Require every non-datum face to be accessible without undercuts from `tool_axes`.
    pub fn no_undercuts(tool_axes: impl IntoIterator<Item = Axis>) -> Rule {
        Rule::NoUndercuts {
            tool_axes: tool_axes.into_iter().collect(),
        }
    }

    /// Maximum pocket/hole/slot depth-to-width/diameter aspect ratio along `tool_axis`.
    pub fn max_pocket_aspect_ratio(max_ratio: f64, tool_axis: Axis) -> Rule {
        Rule::MaxPocketAspectRatio {
            max_ratio,
            tool_axis,
        }
    }
}

/// What the check was measured at.
#[derive(Clone, Debug, PartialEq)]
pub struct Context {
    pub kernel: String,
    pub units: cadio_model::Unit,
    pub tolerance: Tolerance,
}

impl Context {
    /// The context a project states: the kernel it ran on, the unit every length is written
    /// in, and the tolerance its comparisons use.
    pub fn from_manifest(manifest: &crate::manifest::Manifest) -> Self {
        Self {
            kernel: manifest.kernel.clone(),
            units: manifest.units,
            tolerance: Tolerance::default()
                .with_linear(manifest.tolerance)
                .unwrap_or_default(),
        }
    }

    /// The header line: what the numbers below mean.
    pub fn header(&self) -> String {
        format!(
            "# kernel={}  units={}  tol={}",
            self.kernel,
            self.units.as_str(),
            self.tolerance.linear()
        )
    }
}

/// A capability the kernel refused, reported by whoever built the geometry.
///
/// The reason is the kernel's own words, so the check, the matrix and the ribbon quote one
/// sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub capability: String,
    pub entity: String,
    pub reason: String,
    pub at: Option<SourceLocation>,
}

/// Whether the whole run holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Every finding holds.
    Passed,
    /// A finding does not hold.
    Failed,
}

/// What a run's exit status says: distinct from a crash, which is the tool's own failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Passed,
    Findings,
    RunFailed,
}

impl Exit {
    pub fn code(self) -> i32 {
        match self {
            Exit::Passed => 0,
            Exit::Findings => 1,
            Exit::RunFailed => 2,
        }
    }
}

/// The answer: the context, then one finding per requirement.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub context: Context,
    pub findings: Vec<Finding>,
}

impl Report {
    /// The exit status a command line reports for this run, under every policy.
    pub fn exit(&self) -> Exit {
        self.exit_with(&[
            FailOn::RuleFail,
            FailOn::UnallowedRefusal,
            FailOn::FitOutOfBand,
        ])
    }

    /// The exit status under the policies a project declares.
    pub fn exit_with(&self, policy: &[FailOn]) -> Exit {
        match self.status_with(policy) {
            Status::Passed => Exit::Passed,
            Status::Failed => Exit::Findings,
        }
    }

    /// The whole run's status, under every policy.
    pub fn status(&self) -> Status {
        self.status_with(&[
            FailOn::RuleFail,
            FailOn::UnallowedRefusal,
            FailOn::FitOutOfBand,
        ])
    }

    /// The status under the policies a project declares.
    ///
    /// A finding is always reported; the policy decides which kinds stop the run, so a project
    /// can review a refused feature without failing its gate, and say so in one place.
    pub fn status_with(&self, policy: &[FailOn]) -> Status {
        let fails = |finding: &Finding| match finding.kind.as_str() {
            "rule" | "stale" => policy.contains(&FailOn::RuleFail),
            "refuse" => policy.contains(&FailOn::UnallowedRefusal),
            "fit" => policy.contains(&FailOn::FitOutOfBand),
            "hit" => policy.contains(&FailOn::Interference),
            _ => true,
        };
        if self
            .findings
            .iter()
            .all(|finding| finding.outcome == Outcome::Ok || !fails(finding))
        {
            Status::Passed
        } else {
            Status::Failed
        }
    }

    /// The report as text: a header, then one line per finding.
    pub fn text(&self) -> String {
        let mut out = self.context.header();
        out.push('\n');
        for finding in &self.findings {
            out.push_str(&finding.line());
            out.push('\n');
        }
        out
    }
}

/// Answer a design's rules against the bodies it built.
///
/// A part with no body is reported as refused by name, because a rule that was never measured
/// must not be reported as holding.
pub fn check(
    parts: &[Part],
    bodies: &BTreeMap<String, Body>,
    refusals: &[Refusal],
    context: &Context,
) -> Report {
    check_with_assembly(parts, bodies, refusals, context, &[])
}

/// The check, with an assembly's placements and fits measured beside the parts' own rules.
///
/// A fit belongs to the assembly rather than to one part, because it is a statement about two
/// parts; measuring it here keeps one declaration instead of one per side. The bodies are the
/// definitions the parts built, and each instance is that body where the assembly says.
pub fn check_with_assembly(
    parts: &[Part],
    bodies: &BTreeMap<String, Body>,
    refusals: &[Refusal],
    context: &Context,
    assemblies: &[crate::assembly::Assembly],
) -> Report {
    // The leaves of the assembly tree, each with every parent's placement composed: a nested
    // assembly is measured through the parts it actually holds, under the path that names them.
    let solved = match crate::assembly::Assembly::try_solve_leaves(assemblies) {
        Ok(solved) => solved,
        Err(error) => {
            return Report {
                context: context.clone(),
                findings: vec![Finding::new(
                    "assembly",
                    "placements",
                    "project",
                    error,
                    Outcome::Refused,
                )],
            };
        }
    };
    let instances: Vec<(String, String, crate::placement::Placement)> = solved
        .leaves
        .iter()
        .map(|leaf| (leaf.id.clone(), leaf.definition.clone(), leaf.placement))
        .collect();
    let mut report = findings(parts, bodies, refusals, context, &instances);
    let placed = |target: &str| -> Vec<(String, Body)> {
        instances
            .iter()
            .filter(|(id, named, _)| id == target || named == target)
            .filter_map(|(id, definition, placement)| {
                bodies
                    .get(definition)
                    .map(|body| (id.clone(), placement.apply(body)))
            })
            .collect()
    };
    for rules in &solved.rules {
        for (_, fit) in &rules.fits {
            let subject = format!("gap({:.2} ±{:.2})", fit.declared, fit.tolerance);
            let (one, other) = (placed(&fit.a), placed(&fit.b));
            if one.is_empty() || other.is_empty() {
                let missing = if one.is_empty() { &fit.a } else { &fit.b };
                report.findings.push(Finding::new(
                    "fit",
                    subject,
                    format!("{} ↔ {}", fit.a, fit.b),
                    format!("`{missing}` is not placed, so the gap has no two parts to measure"),
                    Outcome::Refused,
                ));
                continue;
            }
            for (one_id, a_body) in &one {
                for (other_id, b_body) in &other {
                    // The entity names the two definitions the fit is declared between; the value
                    // names the instances it was measured on, so a nested path stays readable
                    // without widening the report's columns.
                    let pair = format!("{} ↔ {}", fit.a, fit.b);
                    let measured_on = format!("{one_id} ↔ {other_id}");
                    match cadio_kernel::gap::bodies_gap(a_body, b_body, context.tolerance) {
                        Ok(gap) => {
                            let distance = gap.distance;
                            let outcome = if (distance - fit.declared).abs()
                                <= fit.tolerance + context.tolerance.linear()
                            {
                                Outcome::Ok
                            } else {
                                Outcome::Failed
                            };
                            report.findings.push(Finding::new(
                                "fit",
                                subject.clone(),
                                pair.clone(),
                                format!(
                                    "{measured_on} {}",
                                    measured_words(distance, gap.between, &fit.a, &fit.b)
                                ),
                                outcome,
                            ));
                        }
                        Err(error) => report.findings.push(Finding::new(
                            "fit",
                            subject.clone(),
                            pair,
                            error.to_string(),
                            Outcome::Refused,
                        )),
                    }
                }
            }
        }
    }
    sort_findings(&mut report);
    report
}

fn findings(
    parts: &[Part],
    bodies: &BTreeMap<String, Body>,
    refusals: &[Refusal],
    context: &Context,
    instances: &[(String, String, crate::placement::Placement)],
) -> Report {
    // A rule reads the body the way a person does: cells on one surface joined into one face, so
    // the face a finding names is a face a person can see. The join leaves every measurement
    // where it was — same surface, same integral — and a body with nothing to join costs one
    // walk over its coedges.
    let joined: BTreeMap<String, Body> = bodies
        .iter()
        .map(|(name, body)| {
            (
                name.clone(),
                cadio_kernel::solid_boolean::merge_faces(body, context.tolerance),
            )
        })
        .collect();
    let bodies = &joined;
    let mut findings: Vec<Finding> = Vec::new();

    // A refusal is an outcome: it names what was asked for, the entity, the kernel's reason
    // and the line that asked. A confirmation the source wrote turns it into a held finding;
    // a confirmation that matches nothing is stale, and stale is reported.
    for refusal in refusals {
        let confirmed = parts
            .iter()
            .flat_map(|part| part.confirmations())
            .find(|confirmation| confirmation.capability == refusal.capability);
        match confirmed {
            Some(confirmation) => findings.push(Finding::new(
                "refuse",
                refusal.capability.clone(),
                refusal.entity.clone(),
                format!("{} ({})", refusal.reason, confirmation.reason),
                Outcome::Ok,
            )),
            None => findings.push(Finding::new(
                "refuse",
                refusal.capability.clone(),
                refusal.entity.clone(),
                match &refusal.at {
                    // The line that asked, so a reader can go to the statement rather than the
                    // part.
                    Some(at) => format!("{} @ {at}", refusal.reason),
                    None => refusal.reason.clone(),
                },
                Outcome::Refused,
            )),
        }
    }
    for part in parts {
        for confirmation in part.confirmations() {
            let used = refusals
                .iter()
                .any(|refusal| refusal.capability == confirmation.capability);
            if !used {
                findings.push(Finding::new(
                    "stale",
                    confirmation.capability.clone(),
                    part.name().to_owned(),
                    format!(
                        "confirms a refusal that no longer happens: {}",
                        confirmation.reason
                    ),
                    Outcome::Failed,
                ));
            }
        }
    }
    // Build placed members before rule evaluation so assembly-aware rules (such as
    // `Rule::PrintClearance`) measure bodies at their placed poses.
    let mut members = Vec::new();
    let mut pairs = 0usize;
    let mut hits = 0usize;
    let mut refused = 0usize;
    let mut include =
        |id: &str, definition: &str, placement: Option<crate::placement::Placement>| {
            if let Some(body) = bodies.get(definition) {
                let placed = placement.map_or_else(|| body.clone(), |pose| pose.apply(body));
                members.push((id.to_owned(), placed));
            } else {
                refused += 1;
                findings.push(Finding::new(
                    "hit",
                    "interference",
                    id.to_owned(),
                    format!("`{definition}` built no body"),
                    Outcome::Refused,
                ));
            }
        };
    if instances.is_empty() {
        for part in parts {
            include(part.name(), part.name(), None);
        }
    } else {
        for (id, definition, placement) in instances {
            include(id, definition, Some(*placement));
        }
    }

    // Each part answers the rules it declares, against the body it builds.
    for part in parts {
        for rule in part.rules() {
            findings.push(answer(part, bodies, &members, refusals, rule, context));
        }
    }

    for (i, j, measurement) in cadio_kernel::interference::exact_interferences(
        members.iter().map(|(_, body)| body),
        context.tolerance,
    ) {
        let pair = format!("{} ↔ {}", members[i].0, members[j].0);
        pairs += 1;
        match measurement {
            Ok(Some(hit)) => {
                hits += 1;
                let detail = if hit.fallback_used {
                    format!(
                        "{:.1} mm³ at resolution {:.2} (fallback_used)",
                        hit.overlap_volume,
                        hit.resolution.unwrap_or(0.0)
                    )
                } else {
                    format!("{:.1} mm³ (exact)", hit.overlap_volume)
                };
                findings.push(Finding::new(
                    "hit",
                    "interference",
                    pair,
                    detail,
                    Outcome::Failed,
                ));
            }
            Ok(None) => {}
            Err(error) => {
                // The kernel already owns the fallback. Re-sampling can lose a refusal.
                refused += 1;
                findings.push(Finding::new(
                    "hit",
                    "interference",
                    pair,
                    error.to_string(),
                    Outcome::Refused,
                ));
            }
        }
    }
    if pairs > 0 && hits == 0 && refused == 0 {
        findings.push(Finding::new(
            "clear",
            "interference",
            "assembly",
            format!("{pairs} pairs"),
            Outcome::Ok,
        ));
    }
    Report {
        context: context.clone(),
        findings,
    }
}

/// A report in the order a person reads it: part, then rule, then entity.
fn sort_findings(report: &mut Report) {
    report.findings.sort_by(|a, b| {
        let key = |finding: &Finding| {
            let part = finding
                .entity
                .split_once('/')
                .map_or(finding.entity.as_str(), |(part, _)| part)
                .to_owned();
            (part, finding.subject.clone(), finding.entity.clone())
        };
        key(a).cmp(&key(b))
    });
}

fn answer(
    part: &Part,
    bodies: &BTreeMap<String, Body>,
    members: &[(String, Body)],
    refusals: &[Refusal],
    rule: &Rule,
    context: &Context,
) -> Finding {
    let entity = part.name().to_owned();
    let body = bodies.get(part.name());
    match rule {
        Rule::MinWall(least) => {
            let least = *least;
            let subject = format!("min_wall({})", least.value());
            match body {
                Some(body) => match min_wall(body, context.tolerance) {
                    Ok(wall) => {
                        let outcome =
                            if wall.thickness + context.tolerance.linear() >= least.value() {
                                Outcome::Ok
                            } else {
                                Outcome::Failed
                            };
                        // The faces the measurement lies between, so a reader can go and
                        // look at the region rather than the whole part.
                        Finding::new(
                            "rule",
                            subject,
                            entity,
                            format!(
                                "{:.2} at {}/{}",
                                wall.thickness,
                                wall.between[0].value(),
                                wall.between[1].value()
                            ),
                            outcome,
                        )
                    }
                    Err(error) => {
                        Finding::new("rule", subject, entity, error.to_string(), Outcome::Refused)
                    }
                },
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
        Rule::MinWallWithin { bound, allowance } => {
            // The report is fixed columns: subject 22 characters. `min_wall(999.99±0.005)` is 22,
            // which is why the separator has no spaces around it.
            let subject = format!("min_wall({:.2}±{:.3})", bound.value(), allowance.value());
            match body {
                Some(body) => match min_wall(body, context.tolerance) {
                    Ok(wall) => {
                        let (least, allowed) = (bound.value(), allowance.value());
                        let outcome = if wall.thickness + allowed >= least {
                            Outcome::Ok
                        } else {
                            Outcome::Failed
                        };
                        // A failure says how short it is and what the design allowed, so the number
                        // is actionable without opening the source.
                        let value = if outcome == Outcome::Ok {
                            format!(
                                "{:.2} at {}/{}",
                                wall.thickness,
                                wall.between[0].value(),
                                wall.between[1].value()
                            )
                        } else {
                            format!(
                                "{:.2} at {}/{}: {:.2} short of {:.2}, beyond the {:.3} allowance",
                                wall.thickness,
                                wall.between[0].value(),
                                wall.between[1].value(),
                                least - wall.thickness,
                                least,
                                allowed
                            )
                        };
                        Finding::new("rule", subject, entity, value, outcome)
                    }
                    Err(error) => {
                        Finding::new("rule", subject, entity, error.to_string(), Outcome::Refused)
                    }
                },
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
        Rule::Envelope { within } => {
            // The subject names the rule and nothing else: three dimensions do not fit the
            // report's 22-character subject column, and a row that overflows shifts the entity and
            // the value. The declared box is in the value, where a person reads the measurement.
            let subject = "envelope".to_owned();
            match body {
                Some(body) => {
                    match cadio_kernel::interference::Prepared::of(body, context.tolerance) {
                        Ok(prepared) => match prepared.bounds {
                            Some((low, high)) => {
                                let extent = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
                                let over: Vec<&str> = ["x", "y", "z"]
                                    .into_iter()
                                    .enumerate()
                                    .filter(|(axis, _)| extent[*axis] > within[*axis].value())
                                    .map(|(_, axis)| axis)
                                    .collect();
                                let outcome = if over.is_empty() {
                                    Outcome::Ok
                                } else {
                                    Outcome::Failed
                                };
                                let mut value = format!(
                                    "{:.2} × {:.2} × {:.2}",
                                    extent[0], extent[1], extent[2]
                                );
                                if over.is_empty() {
                                    value.push_str(&format!(
                                        ", inside {:.2} × {:.2} × {:.2}",
                                        within[0].value(),
                                        within[1].value(),
                                        within[2].value()
                                    ));
                                }
                                if !over.is_empty() {
                                    for axis in &over {
                                        let index = match *axis {
                                            "x" => 0,
                                            "y" => 1,
                                            _ => 2,
                                        };
                                        value.push_str(&format!(
                                            "; {:.2} beyond {:.2} on {axis}",
                                            extent[index] - within[index].value(),
                                            within[index].value()
                                        ));
                                    }
                                }
                                Finding::new("rule", subject, entity, value, outcome)
                            }
                            None => Finding::new(
                                "rule",
                                subject,
                                entity,
                                "the body has no triangles to measure".to_owned(),
                                Outcome::Refused,
                            ),
                        },
                        Err(error) => Finding::new(
                            "rule",
                            subject,
                            entity,
                            error.to_string(),
                            Outcome::Refused,
                        ),
                    }
                }
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
        Rule::Fit {
            with,
            declared,
            tolerance,
        } => {
            let (declared, tolerance) = (declared.value(), tolerance.value());
            let subject = format!("gap({declared:.2} ±{tolerance:.2})");
            let pair = format!("{entity} ↔ {with}");
            match gap(part, with, body, bodies, refusals, context) {
                Ok(gap) => {
                    let distance = gap.distance;
                    let outcome =
                        if (distance - declared).abs() <= tolerance + context.tolerance.linear() {
                            Outcome::Ok
                        } else {
                            Outcome::Failed
                        };
                    // The faces the gap lies between, so a reader can look at the region rather
                    // than the whole part.
                    Finding::new(
                        "fit",
                        subject,
                        pair,
                        measured(distance, gap.between, part.name(), with),
                        outcome,
                    )
                }
                Err(reason) => Finding::new("fit", subject, pair, reason, Outcome::Refused),
            }
        }
        Rule::Clearance { with, least } => {
            let least = least.value();
            let subject = format!("clearance(>= {least:.2})");
            let pair = format!("{entity} ↔ {with}");
            match gap(part, with, body, bodies, refusals, context) {
                Ok(gap) => {
                    let distance = gap.distance;
                    let outcome = if distance + context.tolerance.linear() >= least {
                        Outcome::Ok
                    } else {
                        Outcome::Failed
                    };
                    // A clearance is a gap that must not close, so it is reported as a fit: the
                    // kind fits the six-column report and `fit_out_of_band` is the policy that
                    // gates both.
                    Finding::new(
                        "fit",
                        subject,
                        pair,
                        measured(distance, gap.between, part.name(), with),
                        outcome,
                    )
                }
                Err(reason) => Finding::new("fit", subject, pair, reason, Outcome::Refused),
            }
        }
        Rule::Mass { max_grams, density } => {
            let subject = format!("mass(<= {max_grams} g)");
            match (body, density) {
                (Some(body), Some(density)) => {
                    let grams = volume(body) * density;
                    let outcome = if grams <= *max_grams {
                        Outcome::Ok
                    } else {
                        Outcome::Failed
                    };
                    Finding::new("rule", subject, entity, format!("{grams:.2} g"), outcome)
                }
                (_, None) => Finding::new(
                    "rule",
                    subject,
                    entity,
                    "no density declared".to_owned(),
                    Outcome::Refused,
                ),
                (None, _) => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
        Rule::MaxOverhang {
            limit_deg,
            build_axis,
        } => {
            let subject = format!("max_overhang({limit_deg:.1}°)");
            match body {
                Some(body) => {
                    let [bx, by, bz] = build_axis.unit_vector();
                    let dir = Vector3::new(bx, by, bz);
                    match evaluate_overhang(body, dir, *limit_deg, context.tolerance) {
                        Ok(report) => {
                            if report.offending_faces.is_empty() {
                                Finding::new(
                                    "rule",
                                    subject,
                                    entity,
                                    format!(
                                        "worst {:.1}° <= {:.1}°",
                                        report.worst_overhang_deg, limit_deg
                                    ),
                                    Outcome::Ok,
                                )
                            } else {
                                let ids: Vec<String> = report
                                    .offending_faces
                                    .iter()
                                    .map(|id| id.value().to_string())
                                    .collect();
                                Finding::new(
                                    "rule",
                                    subject,
                                    entity,
                                    format!(
                                        "worst {:.1}° > {:.1}° on faces [{}]",
                                        report.worst_overhang_deg,
                                        limit_deg,
                                        ids.join(", ")
                                    ),
                                    Outcome::Failed,
                                )
                            }
                        }
                        Err(error) => Finding::new(
                            "rule",
                            subject,
                            entity,
                            error.to_string(),
                            Outcome::Refused,
                        ),
                    }
                }
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
        Rule::PrintClearance { process } => {
            let least = process.min_clearance_mm();
            let subject = format!("print_clearance({}, >={least:.2})", process.as_str());
            let own_members: Vec<&(String, Body)> = members
                .iter()
                .filter(|(id, _)| {
                    id == part.name()
                        || id.ends_with(&format!("/{}", part.name()))
                        || id.starts_with(&format!("{}/", part.name()))
                })
                .collect();
            let other_members: Vec<&(String, Body)> = members
                .iter()
                .filter(|(id, _)| !own_members.iter().any(|(own_id, _)| own_id == id))
                .collect();
            if own_members.is_empty() {
                return Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                );
            }
            if other_members.is_empty() {
                return Finding::new(
                    "rule",
                    subject,
                    entity,
                    "single part; no mating clearance pairs".to_owned(),
                    Outcome::Ok,
                );
            }
            let mut worst: Option<(f64, String, [cadio_model::EntityId; 2])> = None;
            for (own_id, own_body) in &own_members {
                for (other_id, other_body) in &other_members {
                    match cadio_kernel::gap::bodies_gap(own_body, other_body, context.tolerance) {
                        Ok(gap) => {
                            if worst
                                .as_ref()
                                .is_none_or(|(best_d, _, _)| gap.distance < *best_d)
                            {
                                worst = Some((
                                    gap.distance,
                                    format!("{own_id} ↔ {other_id}"),
                                    gap.between,
                                ));
                            }
                        }
                        Err(error) => {
                            return Finding::new(
                                "rule",
                                subject,
                                entity,
                                error.to_string(),
                                Outcome::Refused,
                            );
                        }
                    }
                }
            }
            match worst {
                Some((dist, pair, between)) => {
                    let outcome = if dist + context.tolerance.linear() >= least {
                        Outcome::Ok
                    } else {
                        Outcome::Failed
                    };
                    Finding::new(
                        "rule",
                        subject,
                        entity,
                        format!(
                            "{dist:.2} mm ({pair}, faces {}/{})",
                            between[0].value(),
                            between[1].value()
                        ),
                        outcome,
                    )
                }
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    "no clearance pairs measured".to_owned(),
                    Outcome::Ok,
                ),
            }
        }
        Rule::MinInternalFillet {
            min_radius,
            tool_axis,
        } => {
            let min_r = min_radius.value();
            let subject = format!("min_internal_fillet(>={min_r:.2})");
            match body {
                Some(body) => {
                    let [ax, ay, az] = tool_axis.unit_vector();
                    let axis = Vector3::new(ax, ay, az);
                    match min_internal_fillet(body, min_r, axis, context.tolerance) {
                        Ok(violations) if violations.is_empty() => Finding::new(
                            "rule",
                            subject,
                            entity,
                            format!("all internal corners >= {min_r:.2} mm"),
                            Outcome::Ok,
                        ),
                        Ok(violations) => {
                            let sharp = violations.iter().filter(|v| v.edge.is_some()).count();
                            let small = violations.iter().filter(|v| v.face.is_some()).count();
                            let worst_r = violations
                                .iter()
                                .map(|v| v.measured_radius)
                                .fold(f64::INFINITY, f64::min);
                            Finding::new(
                                "rule",
                                subject,
                                entity,
                                format!(
                                    "{} violation(s) ({sharp} sharp edge(s), {small} small fillet(s), min R={worst_r:.2} mm < {min_r:.2} mm)",
                                    violations.len()
                                ),
                                Outcome::Failed,
                            )
                        }
                        Err(error) => Finding::new(
                            "rule",
                            subject,
                            entity,
                            error.to_string(),
                            Outcome::Refused,
                        ),
                    }
                }
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
        Rule::NoUndercuts { tool_axes } => {
            let subject = format!("no_undercuts({} axis)", tool_axes.len());
            match body {
                Some(body) => {
                    let axes: Vec<Vector3> = tool_axes
                        .iter()
                        .map(|a| {
                            let [x, y, z] = a.unit_vector();
                            Vector3::new(x, y, z)
                        })
                        .collect();
                    match no_undercuts(body, &axes, context.tolerance) {
                        Ok(violations) if violations.is_empty() => Finding::new(
                            "rule",
                            subject,
                            entity,
                            "all non-datum faces accessible".to_owned(),
                            Outcome::Ok,
                        ),
                        Ok(violations) => {
                            let ids: Vec<String> = violations
                                .iter()
                                .map(|v| v.face.value().to_string())
                                .collect();
                            Finding::new(
                                "rule",
                                subject,
                                entity,
                                format!(
                                    "{} undercut face(s): [{}]",
                                    violations.len(),
                                    ids.join(", ")
                                ),
                                Outcome::Failed,
                            )
                        }
                        Err(error) => Finding::new(
                            "rule",
                            subject,
                            entity,
                            error.to_string(),
                            Outcome::Refused,
                        ),
                    }
                }
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
        Rule::MaxPocketAspectRatio {
            max_ratio,
            tool_axis,
        } => {
            let subject = format!("max_pocket_aspect_ratio(<={max_ratio:.2})");
            match body {
                Some(body) => {
                    let [ax, ay, az] = tool_axis.unit_vector();
                    let axis = Vector3::new(ax, ay, az);
                    match max_pocket_aspect_ratio(body, *max_ratio, axis, context.tolerance) {
                        Ok(violations) if violations.is_empty() => Finding::new(
                            "rule",
                            subject,
                            entity,
                            format!("all pockets/slots <= {max_ratio:.2}:1"),
                            Outcome::Ok,
                        ),
                        Ok(violations) => {
                            let worst = violations
                                .iter()
                                .map(|v| v.aspect_ratio)
                                .fold(0.0_f64, f64::max);
                            Finding::new(
                                "rule",
                                subject,
                                entity,
                                format!(
                                    "{} violation(s), worst ratio {worst:.2}:1 > {max_ratio:.2}:1",
                                    violations.len()
                                ),
                                Outcome::Failed,
                            )
                        }
                        Err(error) => Finding::new(
                            "rule",
                            subject,
                            entity,
                            error.to_string(),
                            Outcome::Refused,
                        ),
                    }
                }
                None => Finding::new(
                    "rule",
                    subject,
                    entity,
                    no_body(part, refusals),
                    Outcome::Refused,
                ),
            }
        }
    }
}

/// The distance between a part's body and the body of `with`, or why it cannot be measured.
///
/// A body that was never built is not a gap of zero: the answer is refused and names the part
/// that is missing, so a fit cannot pass on geometry that is not there.
fn gap(
    part: &Part,
    with: &str,
    body: Option<&Body>,
    bodies: &BTreeMap<String, Body>,
    refusals: &[Refusal],
    context: &Context,
) -> Result<cadio_kernel::gap::Gap, String> {
    let Some(one) = body else {
        return Err(no_body(part, refusals));
    };
    let Some(other) = bodies.get(with) else {
        return Err(format!("`{with}` built no body"));
    };
    cadio_kernel::gap::bodies_gap(one, other, context.tolerance).map_err(|error| error.to_string())
}

/// What to say about a body that is not there: the kernel's own words when the part's build was
/// refused, and a plain statement when nothing was refused and nothing was built.
fn no_body(part: &Part, refusals: &[Refusal]) -> String {
    match refusals
        .iter()
        .find(|refusal| refusal.entity == part.name())
    {
        Some(refusal) => format!("refused: {}", refusal.reason),
        None => "no body built".to_owned(),
    }
}

/// A measured gap, and the two faces it lies between, each named with its own part: a face's id
/// is an id within one body, so a gap between parts needs to say which body each face is in.
fn measured_words(
    distance: f64,
    between: [cadio_model::EntityId; 2],
    one: &str,
    other: &str,
) -> String {
    measured(distance, between, one, other)
}

fn measured(distance: f64, between: [cadio_model::EntityId; 2], one: &str, other: &str) -> String {
    format!(
        "{distance:.2} at {one}:{}/{}:{other}",
        between[0].value(),
        between[1].value()
    )
}

/// The rule vocabulary, spelled the way a person reads it: `rules![min_wall(1.05, 0.005)]`.
///
/// A rule is already a value, so this is sugar and nothing else: every arm expands to the
/// constructor the long spelling calls, with the lengths wrapped in `mm` for the caller. The
/// generated `Vec` is what a design source passes to `Part::rules`.
#[macro_export]
macro_rules! rules {
    () => { ::std::vec::Vec::<$crate::rules::Rule>::new() };
    ($($name:ident($($argument:expr),* $(,)?)),* $(,)?) => {
        ::std::vec![$($crate::rule!($name($($argument),*))),*]
    };
}

/// One rule, spelled the way a person reads it: `rule![min_wall(1.05, 0.005)]`.
///
/// The arms are the vocabulary: `min_wall(bound, allowance)`, `min_wall(bound)`, `mass(grams)`,
/// `envelope(x, y, z)`, `clearance(with, least)` and `fit(with, declared, tolerance)`. A name
/// outside the vocabulary does not compile, which is the point of it being a macro and not a
/// string.
#[macro_export]
macro_rules! rule {
    (min_wall($bound:expr, $allowance:expr $(,)?)) => {
        $crate::rules::Rule::min_wall($crate::unit::mm($bound), $crate::unit::mm($allowance))
    };
    (min_wall($bound:expr $(,)?)) => {
        $crate::rules::Rule::MinWall($crate::unit::mm($bound))
    };
    (mass($grams:expr $(,)?)) => {
        $crate::rules::Rule::Mass {
            max_grams: $grams,
            density: None,
        }
    };
    (mass($grams:expr, $density:expr $(,)?)) => {
        $crate::rules::Rule::Mass {
            max_grams: $grams,
            density: Some($density),
        }
    };
    (envelope($x:expr, $y:expr, $z:expr $(,)?)) => {
        $crate::rules::Rule::envelope(
            $crate::unit::mm($x),
            $crate::unit::mm($y),
            $crate::unit::mm($z),
        )
    };
    (clearance($with:literal, $least:expr $(,)?)) => {
        $crate::rules::Rule::Clearance {
            with: $with,
            least: $crate::unit::mm($least),
        }
    };
    (fit($with:literal, $declared:expr, $tolerance:expr $(,)?)) => {
        $crate::rules::Rule::Fit {
            with: $with,
            declared: $crate::unit::mm($declared),
            tolerance: $crate::unit::mm($tolerance),
        }
    };
    (max_overhang($limit:expr, $build_axis:expr $(,)?)) => {
        $crate::rules::Rule::max_overhang($limit, $build_axis)
    };
    (print_clearance($process:expr $(,)?)) => {
        $crate::rules::Rule::print_clearance($process)
    };
    (min_internal_fillet($min_radius:expr, $tool_axis:expr $(,)?)) => {
        $crate::rules::Rule::min_internal_fillet($crate::unit::mm($min_radius), $tool_axis)
    };
    (no_undercuts($tool_axes:expr $(,)?)) => {
        $crate::rules::Rule::no_undercuts($tool_axes)
    };
    (max_pocket_aspect_ratio($max_ratio:expr, $tool_axis:expr $(,)?)) => {
        $crate::rules::Rule::max_pocket_aspect_ratio($max_ratio, $tool_axis)
    };
}
