//! The project file: what to read, what policy answers mean, and where the exports go.
//!
//! `Cadio.toml` names the unit every length is recorded in, the kernel version the answers
//! belong to, the entry points to emit, the tolerance a comparison uses and what counts as
//! failure. Geometry lives in the source and identity lives in the program, so this file
//! carries neither.

use std::collections::BTreeMap;

use cadio_model::Unit;

pub use crate::config::Configuration;

/// What makes a check fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailOn {
    /// A rule's finding does not hold.
    RuleFail,
    /// A feature was refused and the source does not confirm it.
    UnallowedRefusal,
    /// A fit's measured gap left the declared band.
    FitOutOfBand,
    /// Two parts occupy the same space.
    Interference,
}

impl FailOn {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "rule_fail" => Some(FailOn::RuleFail),
            "unallowed_refusal" => Some(FailOn::UnallowedRefusal),
            "fit_out_of_band" => Some(FailOn::FitOutOfBand),
            "interference" => Some(FailOn::Interference),
            _ => None,
        }
    }
}

/// An output format a checked design can write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExportFormat {
    Step,
    Stl,
    ThreeMf,
    Dxf,
    Svg,
    Glb,
    Gltf,
    Pdf,
}

impl ExportFormat {
    /// Parse an export format name from `[export].formats` in `Cadio.toml`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "step" => Some(Self::Step),
            "stl" => Some(Self::Stl),
            "3mf" => Some(Self::ThreeMf),
            "dxf" => Some(Self::Dxf),
            "svg" => Some(Self::Svg),
            "glb" => Some(Self::Glb),
            "gltf" => Some(Self::Gltf),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    /// The canonical name of this format in `Cadio.toml` and file extensions.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Step => "step",
            Self::Stl => "stl",
            Self::ThreeMf => "3mf",
            Self::Dxf => "dxf",
            Self::Svg => "svg",
            Self::Glb => "glb",
            Self::Gltf => "gltf",
            Self::Pdf => "pdf",
        }
    }
}

impl std::fmt::Display for ExportFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where a design's exports are written and which formats are requested.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exports {
    pub dir: Option<String>,
    pub formats: Vec<ExportFormat>,
}

impl Default for Exports {
    fn default() -> Self {
        Self {
            dir: None,
            formats: vec![ExportFormat::Stl, ExportFormat::Step],
        }
    }
}

/// A project.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub units: Unit,
    pub kernel: String,
    pub crate_path: String,
    /// How the project's builder binary is invoked; `emit` or `check` is appended.
    pub builder: String,
    pub entries: Vec<String>,
    pub tolerance: f64,
    pub fail_on: Vec<FailOn>,
    pub exports: Exports,
    /// Product variants (SKUs) parsed from `[configurations.<name>]` sections.
    pub configurations: BTreeMap<String, Configuration>,
    /// Variant selected for the project viewport and its check.
    pub active_configuration: Option<String>,
}

/// Why a project file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError {
    pub line: usize,
    pub reason: String,
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for ManifestError {}

const SECTIONS: &[&str] = &["project", "design", "check", "export"];

impl Manifest {
    pub(crate) fn validate_entries(
        &self,
        parts: &[crate::Part],
        assemblies: &[crate::Assembly],
    ) -> Result<(), String> {
        for entry in &self.entries {
            if !parts.iter().any(|part| part.name() == entry)
                && !assemblies.iter().any(|assembly| assembly.name() == entry)
            {
                return Err(format!(
                    "`{entry}` is named in Cadio.toml and this builder does not build it"
                ));
            }
        }
        Ok(())
    }

    /// Read a project file.
    ///
    /// A key this build does not know is refused with its line, because a policy silently
    /// dropped is a gate that silently stops checking.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let mut manifest = Manifest {
            name: "design".to_owned(),
            units: Unit::Millimetre,
            kernel: String::new(),
            crate_path: ".".to_owned(),
            builder: "cargo run -q --bin design --".to_owned(),
            entries: Vec::new(),
            tolerance: 1e-6,
            fail_on: Vec::new(),
            exports: Exports::default(),
            configurations: BTreeMap::new(),
            active_configuration: None,
        };
        let mut units = false;
        let mut section = String::new();
        let mut active_config: Option<String> = None;

        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let text = without_comment(raw).trim();
            if text.is_empty() {
                continue;
            }
            if let Some(name) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
                let name = name.trim();
                if let Some(cfg_name) = name.strip_prefix("configurations.") {
                    let quoted = cfg_name.starts_with('"');
                    let key = if quoted {
                        string(cfg_name, line)?
                    } else {
                        cfg_name.to_owned()
                    };
                    let cfg_name = key.as_str();
                    if !cadio_model::document::is_valid_config_name(cfg_name)
                        || (!quoted && cfg_name.contains('.'))
                    {
                        return Err(ManifestError {
                            line,
                            reason: format!(
                                "invalid configuration name `{cfg_name}`; quote names containing dots"
                            ),
                        });
                    }
                    if manifest.configurations.contains_key(cfg_name) {
                        return Err(ManifestError {
                            line,
                            reason: format!("duplicate configuration `{cfg_name}`"),
                        });
                    }
                    manifest
                        .configurations
                        .insert(key.clone(), Configuration::default());
                    section = name.to_owned();
                    active_config = Some(key);
                    continue;
                }
                if name == "configurations" {
                    return Err(ManifestError {
                        line,
                        reason: "`configurations` must name a SKU: write `[configurations.<name>]`"
                            .to_owned(),
                    });
                }
                if !SECTIONS.contains(&name) {
                    return Err(ManifestError {
                        line,
                        reason: format!("`{name}` is not a section; try {}", SECTIONS.join(", ")),
                    });
                }
                section = name.to_owned();
                active_config = None;
                continue;
            }
            let (key, value) = text.split_once('=').ok_or(ManifestError {
                line,
                reason: format!("`{text}` is not `key = value`"),
            })?;
            let (key, value) = (key.trim(), value.trim());
            if let Some(cfg_name) = active_config.as_deref() {
                let cfg = manifest
                    .configurations
                    .get_mut(cfg_name)
                    .expect("active configuration exists");
                if key == "meta.description" {
                    if cfg.description.is_some() {
                        return Err(ManifestError {
                            line,
                            reason: format!(
                                "duplicate `description` in [configurations.{cfg_name}]"
                            ),
                        });
                    }
                    cfg.description = Some(string(value, line)?);
                } else {
                    if !cadio_model::is_valid_identifier(key) {
                        return Err(ManifestError {
                            line,
                            reason: format!(
                                "`{key}` is not a valid parameter identifier in [configurations.{cfg_name}]"
                            ),
                        });
                    }
                    if cfg.parameters.contains_key(key) {
                        return Err(ManifestError {
                            line,
                            reason: format!(
                                "duplicate parameter `{key}` in [configurations.{cfg_name}]"
                            ),
                        });
                    }
                    let val = number(value, line)?;
                    if !val.is_finite() {
                        return Err(ManifestError {
                            line,
                            reason: format!(
                                "parameter `{key}` in [configurations.{cfg_name}] must be a finite number"
                            ),
                        });
                    }
                    cfg.parameters.insert(key.to_owned(), val);
                }
                continue;
            }
            match (section.as_str(), key) {
                ("project", "name") => manifest.name = string(value, line)?,
                ("project", "units") => {
                    manifest.units = Unit::parse(&string(value, line)?).ok_or(ManifestError {
                        line,
                        reason: format!("`{value}` is not a unit; write mm, cm, m or in"),
                    })?;
                    units = true;
                }
                ("project", "kernel") => manifest.kernel = string(value, line)?,
                ("design", "active_configuration") => {
                    if manifest
                        .active_configuration
                        .replace(string(value, line)?)
                        .is_some()
                    {
                        return Err(ManifestError {
                            line,
                            reason: "duplicate active configuration".to_owned(),
                        });
                    }
                }
                ("design", "crate") => manifest.crate_path = string(value, line)?,
                ("design", "builder") => manifest.builder = string(value, line)?,
                ("design", "entry") => manifest.entries = array(value, line)?,
                ("check", "tolerance") => {
                    let tol = number(value, line)?;
                    if !tol.is_finite() || tol <= 0.0 {
                        return Err(ManifestError {
                            line,
                            reason: format!("`{value}` is not a positive finite tolerance"),
                        });
                    }
                    manifest.tolerance = tol;
                }
                ("check", "fail_on") => {
                    let mut names = Vec::new();
                    for name in array(value, line)? {
                        let policy = FailOn::parse(&name).ok_or(ManifestError {
                            line,
                            reason: format!(
                                "`{name}` is not a policy; write rule_fail, unallowed_refusal, fit_out_of_band or interference"
                            ),
                        })?;
                        names.push(policy);
                    }
                    manifest.fail_on = names;
                }
                ("export", "dir") => manifest.exports.dir = Some(string(value, line)?),
                ("export", "formats") => {
                    let mut formats = Vec::new();
                    for name in array(value, line)? {
                        let format = ExportFormat::parse(&name).ok_or(ManifestError {
                            line,
                            reason: format!(
                                "`{name}` is not an export format; write step, stl, 3mf, dxf, svg, glb, gltf or pdf"
                            ),
                        })?;
                        formats.push(format);
                    }
                    manifest.exports.formats = formats;
                }
                (_, other) => {
                    return Err(ManifestError {
                        line,
                        reason: format!("`{other}` is not a key of [{section}]"),
                    });
                }
            }
        }

        if !units {
            return Err(ManifestError {
                line: 1,
                reason: "the project declares `units`, which every length is recorded in"
                    .to_owned(),
            });
        }
        if let Some(active) = &manifest.active_configuration
            && !manifest.configurations.contains_key(active)
        {
            return Err(ManifestError {
                line: 1,
                reason: format!("unknown active configuration `{active}`"),
            });
        }
        Ok(manifest)
    }
}

fn without_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut chars = line.char_indices();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..at],
            _ => {}
        }
    }
    line
}

fn string(value: &str, line: usize) -> Result<String, ManifestError> {
    serde_json::from_str(value).map_err(|_| ManifestError {
        line,
        reason: format!("`{value}` is not a quoted string"),
    })
}

fn number(value: &str, line: usize) -> Result<f64, ManifestError> {
    value.trim_matches('"').parse().map_err(|_| ManifestError {
        line,
        reason: format!("`{value}` is not a number"),
    })
}

fn array(value: &str, line: usize) -> Result<Vec<String>, ManifestError> {
    let inner = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .ok_or(ManifestError {
            line,
            reason: format!("`{value}` is not a list"),
        })?;
    let mut items = Vec::new();
    for item in inner.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        items.push(string(item, line)?);
    }
    Ok(items)
}

/// The project file `cadio init` writes.
/// Rename one entry of the project's `entry` list, which names the parts the builder builds.
///
/// The identity is written in two places — the source and the manifest — and a rename that touches
/// one of them leaves a project whose builder refuses (`\`lid\` is named in Cadio.toml and this
/// builder does not build it`). A name already listed is refused rather than duplicated.
pub fn rename_entry(text: &str, from: &str, to: &str) -> Result<String, ManifestError> {
    let refuse = |reason: String| ManifestError { line: 0, reason };
    let listed = |needle: &str, haystack: &str| haystack.contains(&format!("\"{needle}\""));
    let start = text
        .find("entry")
        .ok_or_else(|| refuse("the project file has no `design.entry` list".to_owned()))?;
    let open = text[start..]
        .find('[')
        .map(|at| start + at)
        .ok_or_else(|| refuse("`design.entry` is not a list".to_owned()))?;
    let close = text[open..]
        .find(']')
        .map(|at| open + at)
        .ok_or_else(|| refuse("`design.entry` is not a list".to_owned()))?;
    let list = &text[open..close];
    if !listed(from, list) {
        return Ok(text.to_owned());
    }
    if listed(to, list) {
        return Err(refuse(format!(
            "`design.entry` already lists a part called `{to}`, so renaming onto it would build              two of one name"
        )));
    }
    let mut edited = text.to_owned();
    edited.replace_range(
        open..close,
        &list.replace(&format!("\"{from}\""), &format!("\"{to}\"")),
    );
    Ok(edited)
}

/// Cargo manifest for a standalone design that resolves the SDK at its installed location.
pub fn project_cargo_manifest(package: &str, crates_root: &std::path::Path) -> String {
    let literal = |name: &str| {
        serde_json::to_string(&crates_root.join(name).to_string_lossy())
            .expect("a path string serializes")
    };
    format!(
        "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [workspace]\n\n[dependencies]\ncadio-design = {{ path = {design} }}\n\
             cadio-model = {{ path = {model} }}\nserde_json = \"1\"\n",
        design = literal("crates/cadio-design"),
        model = literal("crates/cadio-model"),
    )
}

pub fn manifest_template(name: &str) -> String {
    format!(
        "[project]\n\
         name   = \"{name}\"\n\
         units  = \"mm\"\n\
         kernel = \"cadio-kernel 0.4.1\"\n\
         \n\
         [design]\n\
         crate  = \".\"\n\
         builder = \"cargo run -q --bin design --\"\n\
         entry  = [\"frame\"]\n\
         \n\
         [check]\n\
         tolerance = \"1e-6\"\n\
         fail_on   = [\"rule_fail\", \"unallowed_refusal\"]\n\
         \n\
         [export]\n\
         dir = \"out\"\n"
    )
}

/// The builder binary `cadio init` writes.
///
/// `emit` prints the program; `check` answers the rules the source declares and exits with
/// the code the answer carries under the project's own policy.
pub const DESIGN_BIN: &str = r#"//! Run `cargo run --bin design -- emit` or `check`. Configured projects also accept `export`.

use std::collections::BTreeMap;

use cadio_design::{Context, Manifest, emit_with_assemblies, rules::check};

fn main() {
    let verb = std::env::args().nth(1).unwrap_or_else(|| "emit".to_owned());
    let manifest = Manifest::parse(
        &std::fs::read_to_string("Cadio.toml").expect("a project file named Cadio.toml"),
    )
    .expect("a readable project file");

    if !manifest.configurations.is_empty() {
        let status = cadio_design::config::run_configurations(&verb, include_str!("../lib.rs"), &manifest)
            .unwrap_or_else(|error| { eprintln!("{error}"); cadio_design::Exit::RunFailed });
        std::process::exit(status.code());
    }

    let parts = vec![__PACKAGE__::frame()];
    let document = emit_with_assemblies(&parts, &[], &manifest)
        .unwrap_or_else(|error| { eprintln!("{error}"); std::process::exit(2) });
    match verb.as_str() {
        "emit" => print!("{}", document.to_text()),
        "check" => {
            // A body the cache already holds is not built again, and the count says how much
            // of this run was answered rather than computed.
            let cache = cadio_design::Cache::default_location();
            let mut bodies = BTreeMap::new();
            let mut refusals = Vec::new();
            let (mut rebuilt, mut reused) = (0, 0);
            for part in &parts {
                match part.body_with(cache.as_ref()) {
                    Ok(build) => {
                        rebuilt += build.rebuilt;
                        reused += build.reused;
                        bodies.insert(part.name().to_owned(), build.body);
                    }
                    Err(refusal) => refusals.push(refusal),
                }
            }
            eprintln!("built {rebuilt} of {} features", rebuilt + reused);
            let context = Context::from_manifest(&manifest);
            let report = check(&parts, &bodies, &refusals, &context);
            let status = report.status_with(&manifest.fail_on);
            print!("{}", report.text());
            if status == cadio_design::Status::Passed
                && let Some(dir) = &manifest.exports.dir
            {
                let dir = std::path::Path::new(dir);
                std::fs::create_dir_all(dir).expect("the export directory");
                let checked = cadio_design::Checked::new(
                    &parts,
                    &bodies,
                    &report,
                    &manifest.fail_on,
                    manifest.units,
                )
                .expect("a report that passed is checked")
                .with_project(&manifest.name);
                for path in checked
                    .export_formats(dir, &manifest.exports.formats)
                    .expect("the exports are written")
                {
                    eprintln!("wrote {}", path.display());
                }
            }
            std::process::exit(report.exit_with(&manifest.fail_on).code());
        }
        other => {
            eprintln!("usage: design emit|check, not `{other}`");
            std::process::exit(2);
        }
    }
}
"#;

/// The builder binary for a project whose library is called `package`.
pub fn design_bin(package: &str) -> String {
    DESIGN_BIN.replace("__PACKAGE__", package)
}

/// The design source `cadio init` writes beside the builder.
pub const DESIGN_SOURCE: &str = r#"//! The design: one part, and the rule the check answers.

use cadio_design::{Part, Rule, mm};

/// The plate the rule is about. `below + above` is its thickness.
pub fn frame() -> Part {
    Part::new("frame")
        .feature("wall", cadio_design::body_command(120.0, 160.0, 0.6, 0.6))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
}
"#;
