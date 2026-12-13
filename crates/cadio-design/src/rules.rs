//! What a design requires of its geometry, and the answer evaluation gives.
//!
//! A rule is a value in the source; its answer is a report. The report names the kernel, the
//! unit and the tolerance it was measured at, because those are what the numbers mean.

use std::collections::BTreeMap;

use cadio_kernel::mass::volume;
use cadio_kernel::wall::min_wall;
use cadio_model::{Body, SourceLocation, Tolerance};

use crate::design::{Finding, Outcome};
use crate::manifest::FailOn;
use crate::part::Part;
use crate::unit::{Length, Millimetre};

/// What a design requires.
#[derive(Clone, Copy, Debug, PartialEq)]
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
            tolerance: Tolerance {
                linear: manifest.tolerance,
                ..Tolerance::default()
            },
        }
    }

    /// The header line: what the numbers below mean.
    pub fn header(&self) -> String {
        format!(
            "# kernel={}  units={}  tol={}",
            self.kernel,
            self.units.as_str(),
            self.tolerance.linear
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
    let leaves = match crate::assembly::Assembly::try_leaves(assemblies) {
        Ok(leaves) => leaves,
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
    let instances: Vec<(String, String, crate::placement::Placement)> = leaves
        .iter()
        .map(|leaf| (leaf.id.clone(), leaf.definition.clone(), leaf.placement))
        .collect();
    let mut report = findings(parts, bodies, refusals, context, &instances);
    let placed = |definition: &str| -> Vec<(String, Body)> {
        instances
            .iter()
            .filter(|(_, named, _)| named == definition)
            .filter_map(|(id, definition, placement)| {
                bodies
                    .get(definition)
                    .map(|body| (id.clone(), placement.apply(body)))
            })
            .collect()
    };
    for assembly in assemblies {
        for fit in assembly.fits() {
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
                                <= fit.tolerance + context.tolerance.linear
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
    // Each part answers the rules it declares, against the body it builds.
    for part in parts {
        for rule in part.rules() {
            findings.push(answer(part, bodies, refusals, *rule, context));
        }
    }

    // Any two parts must keep their own space. The check is pairwise, so a hit names the pair
    // and a run with no hit says how many pairs were measured rather than saying nothing.
    // Each body is tessellated once for the whole pass: a check of forty parts measures 780
    // pairs, and tessellating both bodies per pair would make the mesh the cost rather than the
    // measurement.
    // What the pass measures: the parts where they sit. An assembly states its instances, so a
    // pair is measured between instances; a project with no assembly measures its parts where
    // their own placement says.
    let members: Vec<(String, Body)> = if instances.is_empty() {
        parts
            .iter()
            .filter_map(|part| {
                bodies
                    .get(part.name())
                    .map(|body| (part.name().to_owned(), body.clone()))
            })
            .collect()
    } else {
        instances
            .iter()
            .filter_map(|(id, definition, placement)| {
                bodies
                    .get(definition)
                    .map(|body| (id.clone(), placement.apply(body)))
            })
            .collect()
    };
    let mut pairs = 0usize;
    let mut hits = 0usize;
    let mut refused = 0usize;
    // A part that built no body cannot be measured, and an unmeasured part is not a clear one:
    // it is reported by name so a run cannot pass on it silently.
    if instances.is_empty() {
        for part in parts {
            if !bodies.contains_key(part.name()) {
                refused += 1;
                findings.push(Finding::new(
                    "hit",
                    "interference",
                    part.name().to_owned(),
                    format!("`{}` built no body", part.name()),
                    Outcome::Refused,
                ));
            }
        }
    }
    let mut prepared_cache: BTreeMap<String, Result<cadio_kernel::interference::Prepared, String>> =
        BTreeMap::new();
    let mut refused_members: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for i in 0..members.len() {
        for j in (i + 1)..members.len() {
            let (name_a, body_a) = &members[i];
            let (name_b, body_b) = &members[j];
            let pair = format!("{name_a} ↔ {name_b}");
            pairs += 1;
            match cadio_kernel::interference::exact_interference(body_a, body_b, context.tolerance)
            {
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
                Err(_) => {
                    let prep_a = prepared_cache
                        .entry(name_a.clone())
                        .or_insert_with(|| {
                            cadio_kernel::interference::Prepared::of(body_a, context.tolerance)
                                .map_err(|e| e.to_string())
                        })
                        .clone();
                    let prep_b = prepared_cache
                        .entry(name_b.clone())
                        .or_insert_with(|| {
                            cadio_kernel::interference::Prepared::of(body_b, context.tolerance)
                                .map_err(|e| e.to_string())
                        })
                        .clone();
                    match (prep_a, prep_b) {
                        (Ok(one), Ok(other)) => {
                            if let Some(hit) = cadio_kernel::interference::interference_between(
                                &one,
                                &other,
                                context.tolerance,
                            ) {
                                hits += 1;
                                findings.push(Finding::new(
                                    "hit",
                                    "interference",
                                    pair,
                                    format!(
                                        "{:.1} mm³ at resolution {:.2} (fallback_used)",
                                        hit.overlap, hit.resolution
                                    ),
                                    Outcome::Failed,
                                ));
                            }
                        }
                        (res_a, res_b) => {
                            if let Err(err) = res_a
                                && refused_members.insert(name_a.clone())
                            {
                                findings.push(Finding::new(
                                    "hit",
                                    "interference",
                                    name_a.clone(),
                                    err,
                                    Outcome::Refused,
                                ));
                            }
                            if let Err(err) = res_b
                                && refused_members.insert(name_b.clone())
                            {
                                findings.push(Finding::new(
                                    "hit",
                                    "interference",
                                    name_b.clone(),
                                    err,
                                    Outcome::Refused,
                                ));
                            }
                            refused += 1;
                        }
                    }
                }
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
    refusals: &[Refusal],
    rule: Rule,
    context: &Context,
) -> Finding {
    let entity = part.name().to_owned();
    let body = bodies.get(part.name());
    match rule {
        Rule::MinWall(least) => {
            let subject = format!("min_wall({})", least.value());
            match body {
                Some(body) => match min_wall(body, context.tolerance) {
                    Ok(wall) => {
                        let outcome = if wall.thickness + context.tolerance.linear >= least.value()
                        {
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
                        if (distance - declared).abs() <= tolerance + context.tolerance.linear {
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
                    let outcome = if distance + context.tolerance.linear >= least {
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
                    let outcome = if grams <= max_grams {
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
}
