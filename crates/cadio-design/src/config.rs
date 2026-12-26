//! Multi-SKU project configurations, batch evaluation, and rule-gated atomic export.
//!
//! A `Cadio.toml` file may declare `[configurations.<name>]` sections, each providing
//! named scalar overrides for a product variant (SKU). Evaluation applies each SKU's
//! overrides cleanly without mutating the Rust design source, measures per-SKU BOM,
//! volume, and mass summaries alongside rule findings, and `export_configurations`
//! refuses atomically—writing zero files anywhere in `out_dir`—if any SKU fails any
//! blocking rule or produces an unclosed solid mesh.

use std::collections::BTreeMap;
use std::fmt;
#[cfg(feature = "std-fs")]
use std::path::{Path, PathBuf};

use cadio_kernel::mass::{area, volume};
use cadio_model::Body;

use crate::assembly::Assembly;
use crate::design::{Finding, Outcome};
use crate::eval::{EvaluatedDesign, eval_rust_dsl_with_overrides};
#[cfg(feature = "std-fs")]
use crate::export::{Checked, ExportError};
use crate::manifest::Manifest;
use crate::part::Part;
use crate::rules::{Context, Report, Rule, Status, check_with_assembly};

pub use cadio_model::Configuration;

/// Why multi-SKU configuration evaluation failed before producing per-SKU findings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigurationError {
    /// Name of the configuration that failed.
    pub configuration: String,
    /// Human-readable diagnostic describing the failure.
    pub reason: String,
}

impl fmt::Display for ConfigurationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "configuration `{}`: {}", self.configuration, self.reason)
    }
}

impl std::error::Error for ConfigurationError {}

/// Measured geometric and mass metrics for a single part inside a configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct PartMetrics {
    /// Part name.
    pub part: String,
    /// Enclosed body volume in `units^3` (0.0 if the part failed to build).
    pub volume: f64,
    /// Surface area in `units^2` (0.0 if the part failed to build).
    pub area: f64,
    /// Computed mass in grams when a `Rule::Mass` with density is declared.
    pub mass_grams: Option<f64>,
}

/// One row in a configuration's bill of materials summary.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ConfigurationBomRow {
    /// Part definition name.
    pub definition: String,
    /// Total placed instance count across the design's assemblies (1 if no assembly).
    pub quantity: u32,
    /// Single-instance volume in `units^3`.
    pub unit_volume: f64,
    /// Total volume across all `quantity` instances in `units^3`.
    pub total_volume: f64,
    /// Single-instance surface area in `units^2`.
    pub unit_area: f64,
    /// Total surface area across all `quantity` instances in `units^2`.
    pub total_area: f64,
    /// Total mass across all `quantity` instances in grams when density is declared.
    pub mass_grams: Option<f64>,
}

/// Full evaluation summary for one configured SKU.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigurationOutcome {
    /// SKU identifier.
    pub name: String,
    /// Optional SKU description from `Cadio.toml`.
    pub description: Option<String>,
    /// Overrides applied for this SKU.
    pub parameters: BTreeMap<String, f64>,
    /// Evaluated design program, parts, assemblies, and AST ownership map.
    pub design: EvaluatedDesign,
    /// Built B-Rep bodies keyed by part name.
    pub bodies: BTreeMap<String, Body>,
    /// Deterministic BOM summary sorted by definition name.
    pub bom: Vec<ConfigurationBomRow>,
    /// Per-part geometric and mass metrics keyed by part name.
    pub part_metrics: BTreeMap<String, PartMetrics>,
    /// Total enclosed volume across BOM instances (or parts if no assemblies exist).
    pub total_volume: f64,
    /// Total mass in grams when every part with a body declares a density.
    pub total_mass_grams: Option<f64>,
    /// Full rule check report for this SKU.
    pub report: Report,
    /// Rule findings produced for this SKU.
    pub findings: Vec<Finding>,
    /// Whether this SKU passes under `manifest.fail_on`.
    pub passed: bool,
    /// Overall outcome (`Ok`, `Failed`, or `Refused`) under `manifest.fail_on`.
    pub outcome: Outcome,
}

/// Exported output files and evaluation summary for one passing SKU.
#[cfg(feature = "std-fs")]
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigurationExport {
    /// SKU identifier.
    pub name: String,
    /// Per-SKU output directory (`<out_dir>/<sku>`).
    pub dir: PathBuf,
    /// Paths written for this SKU across `manifest.exports.formats`.
    pub files: Vec<PathBuf>,
    /// Evaluation summary for this SKU.
    pub outcome: ConfigurationOutcome,
}

/// Evaluate a generated Rust project with its original input expressions intact.
/// The selected dimensions drive both the emitted program and the checked parts.
pub fn configured_project(source: &str, manifest: &Manifest) -> Result<EvaluatedDesign, String> {
    let id = cadio_model::DocumentId::new(&manifest.name).map_err(|error| error.to_string())?;
    let mut doc = cadio_model::Document::new(id, &manifest.name, manifest.units);
    doc.configurations.clone_from(&manifest.configurations);
    doc.active_configuration
        .clone_from(&manifest.active_configuration);
    let design = match &manifest.active_configuration {
        Some(name) => {
            let row = manifest
                .configurations
                .get(name)
                .ok_or_else(|| format!("unknown configuration `{name}`"))?;
            crate::eval::evaluate_source(source, &row.parameters, Some(doc))
                .map_err(|error| format!("configuration `{name}`: {error}"))
        }
        None => crate::eval::evaluate_source(source, &BTreeMap::new(), Some(doc))
            .map_err(|error| error.to_string()),
    }?;
    manifest.validate_entries(&design.parts, &design.assemblies)?;
    Ok(design)
}

/// Run a configured project's generated builder. The selected row drives the viewport,
/// but every row must pass the project's policy before the family is ready.
#[cfg(feature = "std-fs")]
pub fn run_configurations(
    verb: &str,
    source: &str,
    manifest: &Manifest,
) -> Result<crate::Exit, String> {
    use std::io::Write as _;

    if manifest.configurations.is_empty() {
        return Err("the project has no configurations".into());
    }
    match verb {
        "emit" => {
            let _ = write!(
                std::io::stdout(),
                "{}",
                configured_project(source, manifest)?.document.to_text()
            );
            Ok(crate::Exit::Passed)
        }
        "check" | "export" => {
            let outcomes =
                evaluate_configurations(source, manifest, &[]).map_err(|err| err.to_string())?;
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{}", Context::from_manifest(manifest).header());
            let mut exit = crate::Exit::Passed;
            for row in &outcomes {
                if !row.passed {
                    exit = crate::Exit::Findings;
                }
                let _ = writeln!(
                    out,
                    "{}",
                    Finding::new("sku", "configuration", "", &row.name, row.outcome).line()
                );
                for original in &row.findings {
                    let mut finding = original.clone();
                    finding.value = format!("[{}] {}", row.name, finding.value);
                    let _ = writeln!(out, "{}", finding.line());
                }
            }
            drop(out);
            if verb == "export" && exit == crate::Exit::Passed {
                let dir = manifest
                    .exports
                    .dir
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("set [export].dir to deliver configurations")?;
                let exports = export_evaluated(outcomes, manifest, &[], Path::new(dir))
                    .map_err(|e| e.to_string())?;
                let mut err = std::io::stderr().lock();
                for file in exports.into_iter().flat_map(|sku| sku.files) {
                    let _ = writeln!(err, "wrote {}", file.display());
                }
            }
            Ok(exit)
        }
        _ => Err(format!(
            "unknown project command `{verb}`; use emit, check or export"
        )),
    }
}

/// Evaluate every `[configurations.<name>]` SKU declared in `manifest` against `source` and `rules`.
///
/// Results are returned sorted deterministically by configuration name.
pub fn evaluate_configurations(
    source: &str,
    manifest: &Manifest,
    rules: &[Rule],
) -> Result<Vec<ConfigurationOutcome>, ConfigurationError> {
    let context = Context::from_manifest(manifest);
    let mut outcomes = Vec::with_capacity(manifest.configurations.len());

    for (name, config) in &manifest.configurations {
        if !cadio_model::document::is_valid_config_name(name) {
            return Err(ConfigurationError {
                configuration: name.clone(),
                reason: "invalid configuration name".to_owned(),
            });
        }
        let outcome =
            evaluate_single_configuration(source, manifest, name, config, rules, &context)
                .map_err(|reason| ConfigurationError {
                    configuration: name.clone(),
                    reason,
                })?;
        outcomes.push(outcome);
    }

    Ok(outcomes)
}

/// Evaluate, rule-check, verify mesh closure, and atomically export every SKU declared in `manifest`.
///
/// Every SKU is evaluated and rule-checked first, and every output across `manifest.exports.formats`
/// is tessellated, verified closed, and serialized in memory before any directory or file is
/// created under `out_dir`. If any SKU fails a blocking rule (under `manifest.fail_on`) or fails
/// mesh closure / serialization, zero files are written anywhere in `out_dir`.
#[cfg(feature = "std-fs")]
pub fn export_configurations(
    source: &str,
    manifest: &Manifest,
    rules: &[Rule],
    out_dir: &Path,
) -> Result<Vec<ConfigurationExport>, ExportError> {
    let outcomes = evaluate_configurations(source, manifest, rules).map_err(|err| ExportError {
        part: err.configuration,
        reason: err.reason,
    })?;

    export_evaluated(outcomes, manifest, rules, out_dir)
}

#[cfg(feature = "std-fs")]
fn export_evaluated(
    outcomes: Vec<ConfigurationOutcome>,
    manifest: &Manifest,
    rules: &[Rule],
    out_dir: &Path,
) -> Result<Vec<ConfigurationExport>, ExportError> {
    if let Some(failing) = outcomes.iter().find(|outcome| !outcome.passed) {
        let summary = failing
            .findings
            .iter()
            .filter(|finding| finding.outcome != Outcome::Ok)
            .map(|finding| format!("{} {}: {}", finding.subject, finding.entity, finding.value))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(ExportError {
            part: failing.name.clone(),
            reason: if summary.is_empty() {
                format!("configuration `{}` failed rule gate", failing.name)
            } else {
                format!(
                    "configuration `{}` failed rule gate: {summary}",
                    failing.name
                )
            },
        });
    }

    struct PreparedSku {
        outcome: ConfigurationOutcome,
        sku_dir: PathBuf,
        files: Vec<(String, PathBuf, Vec<u8>)>,
    }

    let mut prepared_skus = Vec::with_capacity(outcomes.len());
    let mut destinations = std::collections::BTreeSet::new();
    for outcome in outcomes {
        if !destinations.insert(outcome.name.to_ascii_lowercase()) {
            return Err(ExportError {
                part: outcome.name,
                reason: "configuration directories differ only in case".into(),
            });
        }
        for part in &outcome.design.parts {
            if !outcome.bodies.contains_key(part.name()) {
                return Err(ExportError {
                    part: format!("{}/{}", outcome.name, part.name()),
                    reason: "cannot deliver an unbuilt part".into(),
                });
            }
            if part.name().is_empty() || part.name().contains(['/', '\\']) {
                return Err(ExportError {
                    part: part.name().to_owned(),
                    reason: "a part export needs a file name without path separators".into(),
                });
            }
        }
        let parts_with_rules = attach_rules(&outcome.design.parts, rules);
        let checked = Checked::new(
            &parts_with_rules,
            &outcome.bodies,
            &outcome.report,
            &manifest.fail_on,
            manifest.units,
        )
        .map_err(|findings| {
            let summary = findings
                .iter()
                .map(|finding| format!("{} {}: {}", finding.subject, finding.entity, finding.value))
                .collect::<Vec<_>>()
                .join("; ");
            ExportError {
                part: outcome.name.clone(),
                reason: summary,
            }
        })?
        .with_project(&manifest.name)
        .with_configuration(&outcome.name);
        let sku_dir = out_dir.join(&outcome.name);
        let mut files = checked
            .prepare_formats(&sku_dir, &manifest.exports.formats)
            .map_err(|err| ExportError {
                part: format!("{}/{}", outcome.name, err.part),
                reason: err.reason,
            })?;
        if !outcome.design.assemblies.is_empty()
            && manifest
                .exports
                .formats
                .contains(&crate::ExportFormat::Step)
        {
            let path = sku_dir.join("assembly.step");
            let text = assembly_step(&outcome, manifest).map_err(|reason| ExportError {
                part: outcome.name.clone(),
                reason,
            })?;
            files.push(("assembly".into(), path, text.into_bytes()));
        }
        let bill = serde_json::json!({
            "project":manifest.name,"configuration":outcome.name,"description":outcome.description,
            "parameters":outcome.parameters,"units":manifest.units.as_str(),
            "rows":outcome.bom,"total_volume":outcome.total_volume,"total_mass_grams":outcome.total_mass_grams,
        });
        files.push((
            "bom".into(),
            sku_dir.join("bom.json"),
            bill.to_string().into_bytes(),
        ));
        let mut names = std::collections::BTreeSet::new();
        for (_, path, _) in &files {
            if !names.insert(path.to_string_lossy().to_ascii_lowercase()) {
                return Err(ExportError {
                    part: outcome.name.clone(),
                    reason: format!("duplicate delivery path {}", path.display()),
                });
            }
        }
        prepared_skus.push(PreparedSku {
            outcome,
            sku_dir,
            files,
        });
    }

    let mut exports = Vec::with_capacity(prepared_skus.len());
    for sku in prepared_skus {
        std::fs::create_dir_all(&sku.sku_dir).map_err(|err| ExportError {
            part: sku.outcome.name.clone(),
            reason: format!("{}: {err}", sku.sku_dir.display()),
        })?;
        let mut written = Vec::with_capacity(sku.files.len());
        for (part, path, bytes) in sku.files {
            std::fs::write(&path, bytes).map_err(|err| ExportError {
                part: format!("{}/{part}", sku.outcome.name),
                reason: format!("{}: {err}", path.display()),
            })?;
            written.push(path);
        }
        exports.push(ConfigurationExport {
            name: sku.outcome.name.clone(),
            dir: sku.sku_dir,
            files: written,
            outcome: sku.outcome,
        });
    }

    Ok(exports)
}

#[cfg(feature = "std-fs")]
fn assembly_step(outcome: &ConfigurationOutcome, manifest: &Manifest) -> Result<String, String> {
    use cadio_exchange::step::{StepOccurrence, step_nested_assembly_text, step_products};
    let assemblies = &outcome.design.assemblies;
    let part_placements = crate::part_placements(&outcome.design.parts);
    let placements: Vec<_> =
        Assembly::try_leaves_with_part_placements(assemblies, &part_placements)?
            .into_iter()
            .map(|leaf| StepOccurrence {
                parents: leaf.frames(assemblies),
                definition: leaf.definition,
                placement: leaf.placement.to_occurrence_placement(),
                quantity: i64::from(leaf.quantity),
            })
            .collect();
    let definitions = outcome
        .bodies
        .iter()
        .map(|(id, body)| (id.clone(), id.clone(), std::sync::Arc::new(body.clone())));
    let products = step_products(
        manifest.name.clone(),
        manifest.units,
        &placements,
        definitions,
    )
    .map_err(|e| e.to_string())?;
    step_nested_assembly_text(&products.assembly).map_err(|e| e.to_string())
}

fn evaluate_single_configuration(
    source: &str,
    manifest: &Manifest,
    name: &str,
    config: &Configuration,
    extra_rules: &[Rule],
    context: &Context,
) -> Result<ConfigurationOutcome, String> {
    let design =
        eval_rust_dsl_with_overrides(source, &config.parameters).map_err(|err| err.to_string())?;
    manifest.validate_entries(&design.parts, &design.assemblies)?;
    let parts = attach_rules(&design.parts, extra_rules);

    let mut bodies = BTreeMap::new();
    let mut refusals = Vec::new();
    for part in &parts {
        match part.body() {
            Ok(body) => {
                bodies.insert(part.name().to_owned(), body);
            }
            Err(refusal) => refusals.push(refusal),
        }
    }

    let report = check_with_assembly(&parts, &bodies, &refusals, context, &design.assemblies);
    let status = report.status_with(&manifest.fail_on);
    let passed = status == Status::Passed;
    let outcome = overall_outcome(&report, &manifest.fail_on, passed);

    let mut part_metrics = BTreeMap::new();
    for part in &parts {
        let density = part_density(part);
        let (vol, surf_area) = match bodies.get(part.name()) {
            Some(body) => (volume(body), area(body)),
            None => (0.0, 0.0),
        };
        let mass_grams = density.map(|d| vol * d);
        part_metrics.insert(
            part.name().to_owned(),
            PartMetrics {
                part: part.name().to_owned(),
                volume: vol,
                area: surf_area,
                mass_grams,
            },
        );
    }

    let bom = build_configuration_bom(&parts, &design.assemblies, &part_metrics)?;
    let total_volume = bom.iter().map(|row| row.total_volume).sum();
    let total_mass_grams = if bom.is_empty() {
        Some(0.0)
    } else if bom.iter().all(|row| row.mass_grams.is_some()) {
        Some(bom.iter().filter_map(|row| row.mass_grams).sum())
    } else {
        None
    };

    let findings = report.findings.clone();
    Ok(ConfigurationOutcome {
        name: name.to_owned(),
        description: config.description.clone(),
        parameters: config.parameters.clone(),
        design,
        bodies,
        bom,
        part_metrics,
        total_volume,
        total_mass_grams,
        report,
        findings,
        passed,
        outcome,
    })
}

fn attach_rules(parts: &[Part], extra_rules: &[Rule]) -> Vec<Part> {
    parts
        .iter()
        .map(|part| {
            let mut next = part.clone();
            for rule in extra_rules {
                if !next.rules().contains(rule) {
                    next = next.rule(rule.clone());
                }
            }
            next
        })
        .collect()
}

fn part_density(part: &Part) -> Option<f64> {
    part.rules().iter().find_map(|rule| match rule {
        Rule::Mass { density, .. } => *density,
        _ => None,
    })
}

fn build_configuration_bom(
    parts: &[Part],
    assemblies: &[Assembly],
    part_metrics: &BTreeMap<String, PartMetrics>,
) -> Result<Vec<ConfigurationBomRow>, String> {
    let rows = if assemblies.is_empty() {
        parts
            .iter()
            .map(|part| crate::BomRow {
                definition: part.name().to_owned(),
                quantity: 1,
            })
            .collect()
    } else {
        Assembly::bom_all(assemblies)?
    };
    rows.into_iter()
        .map(|row| {
            let metrics = part_metrics
                .get(&row.definition)
                .ok_or_else(|| format!("unknown assembly part `{}`", row.definition))?;
            let qty = f64::from(row.quantity);
            Ok(ConfigurationBomRow {
                definition: row.definition,
                quantity: row.quantity,
                unit_volume: metrics.volume,
                total_volume: metrics.volume * qty,
                unit_area: metrics.area,
                total_area: metrics.area * qty,
                mass_grams: metrics.mass_grams.map(|m| m * qty),
            })
        })
        .collect()
}

fn overall_outcome(report: &Report, policy: &[crate::manifest::FailOn], passed: bool) -> Outcome {
    if passed {
        return Outcome::Ok;
    }
    let blocks = |finding: &Finding| match finding.kind.as_str() {
        "rule" | "stale" => policy.contains(&crate::manifest::FailOn::RuleFail),
        "refuse" => policy.contains(&crate::manifest::FailOn::UnallowedRefusal),
        "fit" => policy.contains(&crate::manifest::FailOn::FitOutOfBand),
        "hit" => policy.contains(&crate::manifest::FailOn::Interference),
        _ => true,
    };
    if report
        .findings
        .iter()
        .any(|finding| blocks(finding) && finding.outcome == Outcome::Refused)
    {
        Outcome::Refused
    } else {
        Outcome::Failed
    }
}
