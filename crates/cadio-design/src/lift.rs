//! Lift a `# cadio-document` Document Program into typed `cadio-design` Rust source.
//!
//! Lowering turns `cadio-design` Rust code into `.cadio` records (`emit` / `emit_with_assemblies`).
//! This module provides the reverse projection so any document (including GUI-authored or
//! `.cadio`-opened parts) can be inspected, navigated, scrubbed, or scaffolded as a standalone
//! `Cadio.toml` Rust project. Shell-only commands outside the typed `cadio-design` vocabulary are
//! never dropped silently: every unlifted record is returned in `unlifted` and annotated inline.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use cadio_model::commands::{
    BOOLEAN, BlendContinuityMode, BooleanParams, CHAMFER, CREATE_BODY, CREATE_PROFILE,
    ChamferParams, CreateBodyParams, CreateProfileParams, DATUM_AXIS, DATUM_PLANE, DEFEATURE,
    DELETE_FACES, DIMENSION, DRAFT, DatumAxisParams, DatumPlaneParams, DefeatureMode,
    DefeatureParams, DeleteFacesParams, DimensionParams, DirectionRef, DraftParams, FILLET,
    FILLET_VARIABLE, FIT, FilletParams, FilletRadiusLaw, FilletVariableParams, FitParams, HEAL,
    HealParams, LOFT, LoftParams, MATE, MIRROR, MOVE_FACES, MateParams, MirrorParams,
    MoveFacesParams, OCCURRENCE, OFFSET_FACES, OccurrenceParams, OffsetFacesParams, PARTITION,
    PATTERN_CIRCULAR, PATTERN_LINEAR, PartitionKeepMode, PartitionParams, PatternCircularParams,
    PatternLinearParams, PlaneRef, REPLACE_FACE, ReplaceFaceParams, ReplaceSurface, SHELL, SWEEP,
    ShellParams, SweepCurve, SweepParams, SweepPath, boolean_word,
};
use cadio_model::{Document, MateKind, Record, Sense, TopologyAnchor};

use crate::part::{
    CREATE_CYLINDER, CREATE_SLOT, CUT_HOLE, CutHoleParams, CylinderParams, PLACE, PlaceParams,
    REVOLVE, RevolveParams, SET_CONSTRAINTS, SET_HIDDEN, SetConstraintsParams, SetHiddenParams,
    SlotParams,
};
use crate::sketch::{ArcTarget, ConstraintKind, Plane};

/// Maps a 1-based line in the lifted Rust source back to its originating `.cadio` record and
/// 3D entity identities for bidirectional highlight and hover preselection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiftedLineLink {
    pub line: usize,
    pub record_index: usize,
    pub record_id: String,
    pub entity_ids: Vec<String>,
}

/// Maps a numeric literal inside the lifted Rust source back to its originating `.cadio` record
/// and parameter key so interactive scrubbing drives the live preview.
#[derive(Clone, Debug, PartialEq)]
pub struct LiftedLiteralLink {
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub record_index: usize,
    pub json_key: String,
    pub literal: String,
    pub value: f64,
}

/// A `.cadio` record that has no typed `cadio-design` constructor and could not be lifted cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnliftedRecord {
    pub record_index: usize,
    pub record_id: String,
    pub command: String,
    pub reason: String,
}

/// Complete output of lifting a `cadio_model::Document` into `cadio-design` Rust DSL and project
/// metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct LiftedDesign {
    pub source: String,
    pub manifest: String,
    pub design_bin: String,
    pub part_entries: Vec<String>,
    pub assembly_entries: Vec<String>,
    pub line_links: Vec<LiftedLineLink>,
    pub literal_links: Vec<LiftedLiteralLink>,
    pub unlifted: Vec<UnliftedRecord>,
}

impl LiftedDesign {
    /// Returns `true` when every record in the source document lifted without omitted or
    /// unlifted commands.
    pub fn is_complete(&self) -> bool {
        self.unlifted.is_empty()
    }

    /// Scaffolds a standalone `cadio-design` Rust project in `dir`, refusing to overwrite an
    /// existing `Cadio.toml`.
    pub fn write_project(&self, dir: &Path, crates_root: &Path) -> io::Result<Vec<PathBuf>> {
        let manifest_path = dir.join("Cadio.toml");
        if manifest_path.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is already a project", dir.display()),
            ));
        }

        let stem = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "design".to_owned());
        let package = sanitize_package(&stem);
        let cargo_toml = format!(
            "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [workspace]\n\n[dependencies]\ncadio-design = {{ path = \"{design}\" }}\n\
             cadio-model = {{ path = \"{model}\" }}\nserde_json = \"1\"\n",
            design = crates_root.join("crates/cadio-design").display(),
            model = crates_root.join("crates/cadio-model").display(),
        );
        let bin_source = self.design_bin.replace("__PACKAGE__", &package);

        let files = [
            (manifest_path, self.manifest.as_str()),
            (dir.join("Cargo.toml"), cargo_toml.as_str()),
            (dir.join("src/lib.rs"), self.source.as_str()),
            (dir.join("src/bin/design.rs"), bin_source.as_str()),
        ];
        let mut written = Vec::with_capacity(files.len());
        for (path, contents) in files {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, contents)?;
            written.push(path);
        }
        Ok(written)
    }
}

#[derive(Default)]
struct UsedImports {
    sketch: bool,
    plane: bool,
    arc_target: bool,
    placement: bool,
    mm: bool,
    assembly: bool,
    mate: bool,
    loft_section: bool,
    sweep_options: bool,
    sweep_curve: bool,
    plane_ref: bool,
    direction_ref: bool,
    explicit_plane: bool,
    sense: bool,
    cmd_imports: BTreeSet<&'static str>,
}

/// Projects any `cadio_model::Document` into idiomatic `cadio-design` Rust source (`src/lib.rs`),
/// a matching `Cadio.toml`, `src/bin/design.rs`, bidirectional line links, numeric literal links,
/// and explicit unlifted-record diagnostics.
pub fn lift_document(document: &Document) -> LiftedDesign {
    let default_part = sanitize_ident(document.id.as_str(), "part");
    let mut part_order: Vec<String> = Vec::new();
    let mut part_records: BTreeMap<String, Vec<(usize, &Record, String)>> = BTreeMap::new();
    let mut assembly_records: Vec<(usize, &Record)> = Vec::new();

    for (index, record) in document.program.iter().enumerate() {
        if record.command == OCCURRENCE
            || record.command == FIT
            || record.command == MATE
            || record.command == PATTERN_LINEAR
            || record.command == PATTERN_CIRCULAR
        {
            assembly_records.push((index, record));
            continue;
        }
        let (part_name, feature_id) = match record.id.split_once('/') {
            Some((part, feat)) if !part.is_empty() && !feat.is_empty() => {
                (part.to_owned(), feat.to_owned())
            }
            _ => (default_part.clone(), record.id.clone()),
        };
        if !part_order.contains(&part_name) {
            part_order.push(part_name.clone());
        }
        part_records
            .entry(part_name)
            .or_default()
            .push((index, record, feature_id));
    }

    if part_order.is_empty() && assembly_records.is_empty() {
        part_order.push(default_part.clone());
        part_records.insert(default_part, Vec::new());
    }

    let has_assembly = !assembly_records.is_empty();
    let mut imports = UsedImports {
        assembly: has_assembly,
        placement: has_assembly,
        mm: has_assembly,
        ..UsedImports::default()
    };

    let bindings = LiftContext::new(document);
    let param_order = topological_param_order(&document.parameters);
    let (part_params, assembly_params) = partition_parameters(
        document,
        &param_order,
        &part_order,
        &part_records,
        &assembly_records,
    );

    let mut body = SourceWriter::default();
    let mut used_fn_names = BTreeSet::new();
    let mut part_fn_names = Vec::new();
    let mut part_entries = Vec::new();

    for part_name in &part_order {
        let fn_name = unique_ident(&sanitize_ident(part_name, "part"), &mut used_fn_names);
        part_fn_names.push(fn_name.clone());
        part_entries.push(part_name.clone());

        let items = part_records
            .get(part_name)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let let_names = part_params
            .get(part_name.as_str())
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        body.push_line("");
        body.push_line(&format!("/// Part `{part_name}`."));
        if has_unused_params(document, let_names, &part_record_ids(items)) {
            body.push_line("#[allow(unused_variables)]");
        }
        body.push_line(&format!("pub fn {fn_name}() -> Part {{"));
        emit_param_decls(&mut body, &document.parameters, let_names);
        body.push_str(&format!("    Part::new({})", rust_str(part_name)));

        if items.is_empty() {
            body.push_line("");
        } else {
            body.push_line("");
            emit_part_body(&mut body, &mut imports, &bindings, part_name, items);
        }
        body.push_line("}");
    }

    let mut assembly_fn_names = Vec::new();
    let mut assembly_entries = Vec::new();
    if has_assembly {
        let asm_fn = unique_ident("assembly", &mut used_fn_names);
        assembly_fn_names.push(asm_fn.clone());
        assembly_entries.push("assembly".to_owned());

        body.push_line("");
        body.push_line("/// Top-level assembly placements and fit declarations.");
        body.push_line(&format!("pub fn {asm_fn}() -> Result<Assembly, String> {{"));
        emit_param_decls(&mut body, &document.parameters, &assembly_params);
        body.push_str("    let mut assembly = Assembly::new(\"assembly\");\n");
        for &(record_index, record) in &assembly_records {
            let entity_ids = collect_entity_ids(record);
            if let Err(reason) = emit_assembly_step(
                &mut body,
                &mut imports,
                &bindings,
                record_index,
                record,
                &entity_ids,
            ) {
                emit_unlifted_comment(&mut body, "    ", record_index, record, reason, &entity_ids);
            }
        }
        body.push_line("    Ok(assembly)");
        body.push_line("}");
    }

    let mut header = SourceWriter::default();
    header.push_line(&format!(
        "//! Lifted from document `{}` ({}, {} record(s)).",
        document.id,
        document.units.as_str(),
        document.program.len()
    ));
    header.push_line("");

    let mut design_imports = Vec::new();
    if imports.arc_target {
        design_imports.push("ArcTarget");
    }
    if imports.assembly {
        design_imports.push("Assembly");
    }
    if imports.direction_ref {
        design_imports.push("DirectionRef");
    }
    if imports.explicit_plane {
        design_imports.push("ExplicitPlane");
    }
    if imports.loft_section {
        design_imports.push("LoftSection");
    }
    if imports.mate {
        design_imports.push("MateKind");
    }
    design_imports.push("Part");
    if imports.placement {
        design_imports.push("Placement");
    }
    if imports.plane {
        design_imports.push("Plane");
    }
    if imports.plane_ref {
        design_imports.push("PlaneRef");
    }
    if imports.sketch {
        design_imports.push("Sketch");
    }
    if imports.sweep_curve {
        design_imports.push("SweepCurve");
    }
    if imports.sweep_options {
        design_imports.push("SweepOptions");
    }
    if imports.mate {
        design_imports.push("TopologyAnchor");
    }
    if imports.mm {
        design_imports.push("mm");
    }
    if design_imports.len() == 1 {
        header.push_line(&format!("use cadio_design::{};", design_imports[0]));
    } else {
        header.push_line(&format!(
            "use cadio_design::{{{}}};",
            design_imports.join(", ")
        ));
    }
    if !imports.cmd_imports.is_empty() {
        header.push_line(&format!(
            "use cadio_model::commands::{{{}}};",
            imports
                .cmd_imports
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if imports.sense {
        header.push_line("use cadio_model::Sense;");
    }

    let header_bytes = header.buf.len();
    let header_lines = header.line;
    let mut full_source = header.buf;
    full_source.push_str(&body.buf);

    let line_links = body
        .line_links
        .into_iter()
        .map(|mut link| {
            link.line += header_lines;
            link
        })
        .collect();
    let literal_links = body
        .literal_links
        .into_iter()
        .map(|mut lit| {
            lit.line += header_lines;
            lit.byte_start += header_bytes;
            lit.byte_end += header_bytes;
            lit
        })
        .collect();

    let manifest = build_manifest(
        document,
        &part_entries,
        &assembly_entries,
        has_assembly && part_entries.is_empty(),
    );
    let design_bin = build_design_bin(&part_fn_names, &assembly_fn_names);

    LiftedDesign {
        source: full_source,
        manifest,
        design_bin,
        part_entries,
        assembly_entries,
        line_links,
        literal_links,
        unlifted: body.unlifted,
    }
}

fn emit_part_body(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    part_name: &str,
    items: &[(usize, &Record, String)],
) {
    // Choose stable, collision-free Rust feature IDs, preferring the created entity ID
    // (e.g. `f1`, `f2`) for creation commands so downstream targets match directly.
    let mut used_ids = BTreeSet::new();
    let mut chosen_ids: BTreeMap<usize, String> = BTreeMap::new();
    for &(record_index, record, ref raw_feat_id) in items {
        let is_creator = matches!(
            record.command.as_str(),
            CREATE_BODY
                | CREATE_PROFILE
                | CREATE_CYLINDER
                | CREATE_SLOT
                | REVOLVE
                | BOOLEAN
                | SHELL
                | MIRROR
                | DATUM_PLANE
                | DATUM_AXIS
                | SWEEP
                | LOFT
        );
        let preferred = if is_creator
            && let Some(created) = record.resolved.get("created")
            && created.len() == 1
        {
            let candidate = strip_part_prefix(part_name, &created[0]);
            if !candidate.is_empty() && !candidate.contains('/') && !used_ids.contains(candidate) {
                candidate.to_owned()
            } else {
                raw_feat_id.clone()
            }
        } else {
            raw_feat_id.clone()
        };
        let final_id = unique_feature_id(&preferred, &mut used_ids);
        chosen_ids.insert(record_index, final_id);
    }

    // Pre-pair `doc.create_profile` with its matching `doc.set_constraints` in the same part.
    let mut profile_by_key: BTreeMap<String, usize> = BTreeMap::new();
    let mut paired_constraints: BTreeMap<usize, (usize, &Record, SetConstraintsParams)> =
        BTreeMap::new();
    let mut consumed_constraints: BTreeSet<usize> = BTreeSet::new();

    for &(record_index, record, ref raw_feat_id) in items {
        match record.command.as_str() {
            CREATE_PROFILE => {
                if serde_json::from_value::<CreateProfileParams>(record.params.clone()).is_ok() {
                    profile_by_key.insert(record.id.clone(), record_index);
                    profile_by_key.insert(raw_feat_id.clone(), record_index);
                    if let Some(chosen) = chosen_ids.get(&record_index) {
                        profile_by_key.insert(chosen.clone(), record_index);
                        profile_by_key.insert(format!("{part_name}/{chosen}"), record_index);
                    }
                    if let Some(created) = record.resolved.get("created") {
                        for cid in created {
                            profile_by_key.insert(cid.clone(), record_index);
                            profile_by_key
                                .insert(strip_part_prefix(part_name, cid).to_owned(), record_index);
                        }
                    }
                }
            }
            SET_CONSTRAINTS => {
                if let Ok(sc_params) = SetConstraintsParams::from_json(&record.params) {
                    let stripped = strip_part_prefix(part_name, &sc_params.id);
                    let target_profile = profile_by_key
                        .get(&sc_params.id)
                        .or_else(|| profile_by_key.get(stripped))
                        .copied();
                    if let Some(cp_idx) = target_profile
                        && !paired_constraints.contains_key(&cp_idx)
                    {
                        paired_constraints.insert(cp_idx, (record_index, record, sc_params));
                        consumed_constraints.insert(record_index);
                    }
                }
            }
            _ => {}
        }
    }

    let mut last_created_id: Option<String> = None;
    let mut known_datums: BTreeSet<String> = BTreeSet::new();
    let mut deferred_unlifted: Vec<(usize, &Record, String, Vec<String>)> = Vec::new();
    let mut emitted_any_feature = false;

    for &(record_index, record, _) in items {
        if consumed_constraints.contains(&record_index) {
            continue;
        }
        let feature_id = chosen_ids
            .get(&record_index)
            .map(String::as_str)
            .unwrap_or(record.id.as_str());
        let entity_ids = collect_entity_ids(record);
        let paired = paired_constraints.get(&record_index);

        match emit_part_feature(
            w,
            imports,
            bindings,
            part_name,
            record_index,
            record,
            feature_id,
            &entity_ids,
            paired,
            last_created_id.as_deref(),
            &known_datums,
        ) {
            Ok(created_target) => {
                emitted_any_feature = true;
                if record.command == DATUM_PLANE {
                    known_datums.insert(feature_id.to_owned());
                    known_datums.insert(record.id.clone());
                    if let Some(name) = record
                        .params
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                    {
                        known_datums.insert(name.to_owned());
                    }
                }
                if let Some(created) = created_target {
                    last_created_id = Some(created);
                }
            }
            Err(reason) => {
                if emitted_any_feature {
                    emit_unlifted_comment(
                        w,
                        "        ",
                        record_index,
                        record,
                        reason_owned(record, &reason),
                        &entity_ids,
                    );
                } else {
                    deferred_unlifted.push((record_index, record, reason, entity_ids));
                }
            }
        }
    }

    for (record_index, record, reason, entity_ids) in deferred_unlifted {
        emit_unlifted_comment(
            w,
            if emitted_any_feature {
                "    "
            } else {
                "        "
            },
            record_index,
            record,
            reason_owned(record, &reason),
            &entity_ids,
        );
    }
}

#[derive(Default)]
struct SourceWriter {
    buf: String,
    line: usize,
    line_links: Vec<LiftedLineLink>,
    literal_links: Vec<LiftedLiteralLink>,
    unlifted: Vec<UnliftedRecord>,
}

impl SourceWriter {
    fn current_line(&self) -> usize {
        self.line + 1
    }

    fn push_str(&mut self, text: &str) {
        self.line += text.bytes().filter(|&b| b == b'\n').count();
        self.buf.push_str(text);
    }

    fn push_line(&mut self, text: &str) {
        self.push_str(text);
        self.push_str("\n");
    }

    fn push_num(&mut self, value: f64, record_index: usize, json_key: &str) {
        let formatted = fmt_f64(value);
        let byte_start = self.buf.len();
        let line = self.current_line();
        self.push_str(&formatted);
        let byte_end = self.buf.len();
        self.literal_links.push(LiftedLiteralLink {
            line,
            byte_start,
            byte_end,
            record_index,
            json_key: json_key.to_owned(),
            literal: formatted,
            value,
        });
    }

    fn push_param_num(&mut self, value: f64, param_name: &str) {
        let formatted = fmt_param_f64(value);
        let byte_start = self.buf.len();
        let line = self.current_line();
        self.push_str(&formatted);
        let byte_end = self.buf.len();
        self.literal_links.push(LiftedLiteralLink {
            line,
            byte_start,
            byte_end,
            record_index: usize::MAX,
            json_key: param_name.to_owned(),
            literal: formatted,
            value,
        });
    }

    fn push_field(
        &mut self,
        value: f64,
        record: &Record,
        record_index: usize,
        field_path: &str,
        json_key: &str,
        bindings: &LiftContext<'_>,
    ) {
        if let Some(expr) = bindings.get(&record.id, field_path) {
            self.push_str(&format_rust_expr(expr));
        } else {
            self.push_num(value, record_index, json_key);
        }
    }

    fn push_num_exact(&mut self, value: f64, record_index: usize, json_key: &str) {
        let formatted = fmt_param_f64(value);
        let byte_start = self.buf.len();
        let line = self.current_line();
        self.push_str(&formatted);
        let byte_end = self.buf.len();
        self.literal_links.push(LiftedLiteralLink {
            line,
            byte_start,
            byte_end,
            record_index,
            json_key: json_key.to_owned(),
            literal: formatted,
            value,
        });
    }

    fn push_field_exact(
        &mut self,
        value: f64,
        record: &Record,
        record_index: usize,
        field_path: &str,
        json_key: &str,
        bindings: &LiftContext<'_>,
    ) {
        if let Some(expr) = bindings.get(&record.id, field_path) {
            self.push_str(&format_rust_expr(expr));
        } else {
            self.push_num_exact(value, record_index, json_key);
        }
    }

    fn push_coord(
        &mut self,
        value: f64,
        record: &Record,
        field_path: &str,
        bindings: &LiftContext<'_>,
    ) {
        if let Some(expr) = bindings.get(&record.id, field_path) {
            self.push_str(&format_rust_expr(expr));
        } else {
            self.push_str(&fmt_f64(value));
        }
    }

    fn record_line_range(
        &mut self,
        start_line: usize,
        end_line: usize,
        record_index: usize,
        record_id: &str,
        entity_ids: &[String],
    ) {
        for line in start_line..=end_line {
            self.line_links.push(LiftedLineLink {
                line,
                record_index,
                record_id: record_id.to_owned(),
                entity_ids: entity_ids.to_vec(),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_part_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
    paired_constraints: Option<&(usize, &Record, SetConstraintsParams)>,
    last_created_id: Option<&str>,
    known_datums: &BTreeSet<String>,
) -> Result<Option<String>, String> {
    match record.command.as_str() {
        CREATE_BODY => {
            let p: CreateBodyParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CREATE_BODY} params: {e}"))?;
            let datum_plane_name = p
                .plane
                .as_deref()
                .filter(|name| known_datums.contains(*name));
            let plane_word = if let Some(datum) = datum_plane_name {
                datum
            } else {
                Plane::parse(p.plane.as_deref())?.as_str()
            };
            let non_xy = plane_word != "xy";
            let start_line = w.current_line();
            match (non_xy, p.name.as_deref()) {
                (false, None) => {
                    w.push_str(&format!("        .box_({}, ", rust_str(feature_id)));
                }
                (false, Some(name)) => {
                    w.push_str(&format!(
                        "        .box_named({}, {}, ",
                        rust_str(feature_id),
                        rust_str(name)
                    ));
                }
                (true, None) => {
                    w.push_str(&format!(
                        "        .box_on({}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_word)
                    ));
                }
                (true, Some(name)) => {
                    w.push_str(&format!(
                        "        .box_on_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_word),
                        rust_str(name)
                    ));
                }
            }
            w.push_field(p.width, record, record_index, "width", "width", bindings);
            w.push_str(", ");
            w.push_field(p.height, record, record_index, "height", "height", bindings);
            w.push_str(", ");
            w.push_field(p.below, record, record_index, "below", "below", bindings);
            w.push_str(", ");
            w.push_field(p.above, record, record_index, "above", "above", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        CREATE_PROFILE => {
            let p: CreateProfileParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CREATE_PROFILE} params: {e}"))?;
            let datum_plane_name = p
                .plane
                .as_deref()
                .filter(|name| known_datums.contains(*name));
            imports.sketch = true;

            let outer_start = w.current_line();
            w.push_line("        .sketch(");
            w.push_line(&format!("            {},", rust_str(feature_id)));
            if let Some(datum) = datum_plane_name {
                w.push_line(&format!(
                    "            Sketch::on_datum({})",
                    rust_str(datum)
                ));
            } else {
                let parsed_plane = Plane::parse(p.plane.as_deref())?;
                imports.plane = true;
                let plane_variant = match parsed_plane {
                    Plane::XY => "Plane::XY",
                    Plane::XZ => "Plane::XZ",
                    Plane::YZ => "Plane::YZ",
                };
                w.push_line(&format!("            Sketch::on({plane_variant})"));
            }
            if let Some(name) = p.name.as_deref() {
                w.push_line(&format!("                .named({})", rust_str(name)));
            }
            if p.at != 0.0 || bindings.has(&record.id, "at") {
                w.push_str("                .at(");
                w.push_field(p.at, record, record_index, "at", "at", bindings);
                w.push_line(")");
            }
            w.push_str("                .closed_loop([");
            for (idx, pt) in p.points.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str("[");
                w.push_coord(pt[0], record, &format!("points[{idx}][0]"), bindings);
                w.push_str(", ");
                w.push_coord(pt[1], record, &format!("points[{idx}][1]"), bindings);
                w.push_str("]");
            }
            w.push_line("])");
            for (arc_idx, arc) in p.arcs.iter().enumerate() {
                w.push_str(&format!("                .arc({}, [", arc.after));
                w.push_coord(
                    arc.through[0],
                    record,
                    &format!("arcs[{arc_idx}].through[0]"),
                    bindings,
                );
                w.push_str(", ");
                w.push_coord(
                    arc.through[1],
                    record,
                    &format!("arcs[{arc_idx}].through[1]"),
                    bindings,
                );
                w.push_line("])");
            }
            for (hole_idx, hole) in p.holes.iter().enumerate() {
                w.push_str("                .hole([");
                for (pt_idx, pt) in hole.iter().enumerate() {
                    if pt_idx > 0 {
                        w.push_str(", ");
                    }
                    w.push_str("[");
                    w.push_coord(
                        pt[0],
                        record,
                        &format!("holes[{hole_idx}][{pt_idx}][0]"),
                        bindings,
                    );
                    w.push_str(", ");
                    w.push_coord(
                        pt[1],
                        record,
                        &format!("holes[{hole_idx}][{pt_idx}][1]"),
                        bindings,
                    );
                    w.push_str("]");
                }
                w.push_line("])");
            }
            if p.width != 0.0
                || p.height != 0.0
                || bindings.has(&record.id, "width")
                || bindings.has(&record.id, "height")
            {
                w.push_str("                .size(");
                w.push_field(p.width, record, record_index, "width", "width", bindings);
                w.push_str(", ");
                w.push_field(p.height, record, record_index, "height", "height", bindings);
                w.push_line(")");
            }
            for (dim_idx, dim) in p.dimensions.iter().enumerate() {
                w.push_str(&format!(
                    "                .dimension({}, {}, ",
                    dim.segment,
                    rust_str(&dim.kind)
                ));
                w.push_field(
                    dim.value,
                    record,
                    record_index,
                    &format!("dimensions[{dim_idx}].value"),
                    "value",
                    bindings,
                );
                w.push_line(")");
            }

            let pre_constrain_end = w.current_line() - 1;
            w.record_line_range(
                outer_start,
                pre_constrain_end,
                record_index,
                &record.id,
                entity_ids,
            );

            if let Some(&(sc_index, sc_record, ref sc_params)) = paired_constraints {
                let sc_entity_ids = collect_entity_ids(sc_record);
                if !sc_params.constraints.is_empty() {
                    let sc_start = w.current_line();
                    emit_constrain_block(
                        w,
                        imports,
                        bindings,
                        "                ",
                        sc_index,
                        sc_record,
                        &sc_params.constraints,
                    );
                    let sc_end = w.current_line() - 1;
                    w.record_line_range(sc_start, sc_end, sc_index, &sc_record.id, &sc_entity_ids);
                } else {
                    w.record_line_range(
                        outer_start,
                        outer_start,
                        sc_index,
                        &sc_record.id,
                        &sc_entity_ids,
                    );
                }
            }

            let extrude_start = w.current_line();
            w.push_str("                .extrude(");
            w.push_field(p.below, record, record_index, "below", "below", bindings);
            w.push_str(", ");
            w.push_field(p.above, record, record_index, "above", "above", bindings);
            w.push_line("),");
            w.push_line("        )");
            let extrude_end = w.current_line() - 1;
            w.record_line_range(
                extrude_start,
                extrude_end,
                record_index,
                &record.id,
                entity_ids,
            );
            Ok(Some(feature_id.to_owned()))
        }
        SET_CONSTRAINTS => {
            let p = SetConstraintsParams::from_json(&record.params)?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            w.push_line(&format!(
                "        .set_constraints({}, {}, |c| {{",
                rust_str(feature_id),
                rust_str(target)
            ));
            emit_constraint_calls(
                w,
                imports,
                bindings,
                "            ",
                record_index,
                record,
                &p.constraints,
            );
            w.push_line("        })");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        CREATE_CYLINDER => {
            let p = CylinderParams::from_json(&record.params)?;
            let start_line = w.current_line();
            match p.name.as_deref() {
                None => w.push_str(&format!("        .cylinder({}, ", rust_str(feature_id))),
                Some(name) => w.push_str(&format!(
                    "        .cylinder_named({}, {}, ",
                    rust_str(feature_id),
                    rust_str(name)
                )),
            }
            w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
            w.push_str(", ");
            w.push_field(p.height, record, record_index, "height", "height", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        CREATE_SLOT => {
            let p = SlotParams::from_json(&record.params)?;
            let plane_arg =
                if let Some(name) = p.plane.as_deref().filter(|n| known_datums.contains(*n)) {
                    Some(name.to_owned())
                } else {
                    let parsed_plane = Plane::parse(p.plane.as_deref())?;
                    (parsed_plane != Plane::XY).then(|| parsed_plane.as_str().to_owned())
                };
            let start_line = w.current_line();
            match (plane_arg.as_deref(), p.name.as_deref()) {
                (None, None) => {
                    w.push_str(&format!("        .slot({}, ", rust_str(feature_id)));
                }
                (None, Some(name)) => {
                    w.push_str(&format!(
                        "        .slot_named({}, {}, ",
                        rust_str(feature_id),
                        rust_str(name)
                    ));
                }
                (Some(plane_name), None) => {
                    w.push_str(&format!(
                        "        .slot_on({}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_name)
                    ));
                }
                (Some(plane_name), Some(name)) => {
                    w.push_str(&format!(
                        "        .slot_on_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_name),
                        rust_str(name)
                    ));
                }
            }
            w.push_field(p.length, record, record_index, "length", "length", bindings);
            w.push_str(", ");
            w.push_field(p.width, record, record_index, "width", "width", bindings);
            w.push_str(", ");
            w.push_field(p.height, record, record_index, "height", "height", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        REVOLVE => {
            let p = RevolveParams::from_json(&record.params)?;
            let start_line = w.current_line();
            if p.axis == "z"
                && (p.angle - 360.0).abs() <= 1e-9
                && !bindings.has(&record.id, "angle")
            {
                match p.name.as_deref() {
                    None => w.push_str(&format!("        .revolve({}, ", rust_str(feature_id))),
                    Some(name) => w.push_str(&format!(
                        "        .revolve_named({}, {}, ",
                        rust_str(feature_id),
                        rust_str(name)
                    )),
                }
                w.push_field(p.inner, record, record_index, "inner", "inner", bindings);
                w.push_str(", ");
                w.push_field(p.outer, record, record_index, "outer", "outer", bindings);
                w.push_str(", ");
                w.push_field(p.top, record, record_index, "top", "top", bindings);
                w.push_str(", ");
                w.push_field(p.height, record, record_index, "height", "height", bindings);
                w.push_line(")");
            } else {
                w.push_str(&format!(
                    "        .revolve_about({}, {}, ",
                    rust_str(feature_id),
                    rust_str(&p.axis)
                ));
                w.push_field(p.angle, record, record_index, "angle", "angle", bindings);
                w.push_str(", ");
                w.push_field(p.inner, record, record_index, "inner", "inner", bindings);
                w.push_str(", ");
                w.push_field(p.outer, record, record_index, "outer", "outer", bindings);
                w.push_str(", ");
                w.push_field(p.top, record, record_index, "top", "top", bindings);
                w.push_str(", ");
                w.push_field(p.height, record, record_index, "height", "height", bindings);
                w.push_line(&format!(", {})", opt_str_ref(p.name.as_deref())));
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        CUT_HOLE => {
            let p = CutHoleParams::from_json(&record.params)?;
            let target_raw =
                p.id.as_deref()
                    .or_else(|| {
                        record
                            .resolved
                            .get("target")
                            .and_then(|v| v.first())
                            .map(String::as_str)
                    })
                    .or(last_created_id)
                    .ok_or_else(|| "doc.cut_hole missing target `id`".to_owned())?;
            let target = strip_part_prefix(part_name, target_raw);
            let (hx, hy) = p.xy();
            let x_path = if bindings.has(&record.id, "hole_x") {
                "hole_x"
            } else {
                "x"
            };
            let y_path = if bindings.has(&record.id, "hole_y") {
                "hole_y"
            } else {
                "y"
            };
            let start_line = w.current_line();
            if hx == 0.0
                && hy == 0.0
                && !bindings.has(&record.id, x_path)
                && !bindings.has(&record.id, y_path)
            {
                w.push_str(&format!(
                    "        .cut_hole({}, {}, ",
                    rust_str(feature_id),
                    rust_str(target)
                ));
            } else {
                w.push_str(&format!(
                    "        .cut_hole_at({}, {}, ",
                    rust_str(feature_id),
                    rust_str(target)
                ));
                w.push_field(hx, record, record_index, x_path, "hole_x", bindings);
                w.push_str(", ");
                w.push_field(hy, record, record_index, y_path, "hole_y", bindings);
                w.push_str(", ");
            }
            w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        BOOLEAN => {
            let p: BooleanParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {BOOLEAN} params: {e}"))?;
            let a = strip_part_prefix(part_name, &p.a);
            let b = strip_part_prefix(part_name, &p.b);
            let start_line = w.current_line();
            if p.fuzzy_tolerance.is_none() && p.tools.is_empty() {
                match boolean_word(&p.operation) {
                    Ok("union") => {
                        w.push_line(&format!(
                            "        .union({}, {}, {})",
                            rust_str(feature_id),
                            rust_str(a),
                            rust_str(b)
                        ));
                    }
                    Ok("difference") => {
                        w.push_line(&format!(
                            "        .subtract({}, {}, {})",
                            rust_str(feature_id),
                            rust_str(a),
                            rust_str(b)
                        ));
                    }
                    Ok("intersection") => {
                        w.push_line(&format!(
                            "        .intersect({}, {}, {})",
                            rust_str(feature_id),
                            rust_str(a),
                            rust_str(b)
                        ));
                    }
                    _ => {
                        imports.cmd_imports.insert("Command");
                        imports.cmd_imports.insert("BooleanParams");
                        w.push_line(&format!(
                            "        .feature({}, Command::Boolean(BooleanParams {{ a: {}.to_owned(), b: {}.to_owned(), operation: {}.to_owned(), fuzzy_tolerance: None, tools: Vec::new() }}))",
                            rust_str(feature_id),
                            rust_str(&p.a),
                            rust_str(&p.b),
                            rust_str(&p.operation)
                        ));
                        w.push_line("        .expect(\"valid unique feature id\")");
                    }
                }
            } else if let Some(ft) = p.fuzzy_tolerance
                && p.tools.is_empty()
                && matches!(
                    boolean_word(&p.operation),
                    Ok("union" | "difference" | "intersection")
                )
            {
                let method = match boolean_word(&p.operation) {
                    Ok("union") => "union_fuzzy",
                    Ok("difference") => "subtract_fuzzy",
                    _ => "intersect_fuzzy",
                };
                w.push_line(&format!(
                    "        .{method}({}, {}, {}, {ft:?})",
                    rust_str(feature_id),
                    rust_str(a),
                    rust_str(b)
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("BooleanParams");
                let ft = p
                    .fuzzy_tolerance
                    .map_or_else(|| "None".to_owned(), |v| format!("Some({v:?})"));
                let tools = if p.tools.is_empty() {
                    "Vec::new()".to_owned()
                } else {
                    let items: Vec<String> = p
                        .tools
                        .iter()
                        .map(|t| format!("{}.to_owned()", rust_str(t)))
                        .collect();
                    format!("vec![{}]", items.join(", "))
                };
                w.push_line(&format!(
                    "        .feature({}, Command::Boolean(BooleanParams {{ a: {}.to_owned(), b: {}.to_owned(), operation: {}.to_owned(), fuzzy_tolerance: {ft}, tools: {tools} }}))",
                    rust_str(feature_id),
                    rust_str(&p.a),
                    rust_str(&p.b),
                    rust_str(&p.operation)
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        FILLET => {
            let p: FilletParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FILLET} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if let Some(seed) = p.seed_edge
                && p.tangent_chain
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
                && p.chordal_width.is_none()
                && p.overflow_mode.is_none()
                && p.keep_edges.is_none()
                && p.keep_edge_ids.is_none()
                && p.continuity.is_none()
            {
                w.push_str(&format!(
                    "        .fillet_chain({}, {}, {seed}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_line(")");
            } else if let Some(chordal_width) = p.chordal_width
                && let Some(edges) = &p.edges
                && p.seed_edge.is_none()
                && !p.tangent_chain
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
                && p.overflow_mode.is_none()
                && p.keep_edges.is_none()
                && p.keep_edge_ids.is_none()
                && p.radius == 0.0
                && p.continuity.is_none()
            {
                let items = edges
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_str(&format!(
                    "        .fillet_chordal({}, {}, [{items}], ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    chordal_width,
                    record,
                    record_index,
                    "chordal_width",
                    "chordal_width",
                    bindings,
                );
                w.push_line(")");
            } else if p.seed_edge.is_none()
                && !p.tangent_chain
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
                && p.chordal_width.is_none()
                && p.overflow_mode.is_none()
                && p.keep_edges.is_none()
                && p.keep_edge_ids.is_none()
                && p.continuity.is_none()
            {
                match &p.edges {
                    None => {
                        w.push_str(&format!(
                            "        .fillet({}, {}, ",
                            rust_str(feature_id),
                            rust_str(target)
                        ));
                    }
                    Some(edges) => {
                        let items = edges
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!(
                            "        .fillet_edges({}, {}, [{items}], ",
                            rust_str(feature_id),
                            rust_str(target)
                        ));
                    }
                }
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("FilletParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Fillet(FilletParams {{ id: {}.to_owned(), edges: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match &p.edges {
                    None => w.push_str("None"),
                    Some(edges) => {
                        let items = edges
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", edge_ids: ");
                match &p.edge_ids {
                    None => w.push_str("None"),
                    Some(edge_ids) => {
                        let items = edge_ids
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", seed_edge: ");
                match p.seed_edge {
                    None => w.push_str("None"),
                    Some(seed) => w.push_str(&format!("Some({seed})")),
                }
                w.push_str(&format!(
                    ", tangent_chain: {}, angle_tolerance: ",
                    p.tangent_chain
                ));
                match p.angle_tolerance {
                    None => w.push_str("None"),
                    Some(tol) => {
                        w.push_str("Some(");
                        w.push_field(
                            tol,
                            record,
                            record_index,
                            "angle_tolerance",
                            "angle_tolerance",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", radius: ");
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                if let Some(chordal_width) = p.chordal_width {
                    w.push_str(", chordal_width: Some(");
                    w.push_field(
                        chordal_width,
                        record,
                        record_index,
                        "chordal_width",
                        "chordal_width",
                        bindings,
                    );
                    w.push_str(")");
                }
                if let Some(continuity) = p.continuity {
                    imports.cmd_imports.insert("BlendContinuityMode");
                    let variant = match continuity {
                        BlendContinuityMode::G1 => "G1",
                        BlendContinuityMode::G2 => "G2",
                    };
                    w.push_str(&format!(
                        ", continuity: Some(BlendContinuityMode::{variant})"
                    ));
                }
                w.push_line(", ..Default::default() }))");
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DIMENSION => {
            let p: DimensionParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DIMENSION} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            w.push_str(&format!(
                "        .dimension({}, {}, {}, {}, ",
                rust_str(feature_id),
                rust_str(target),
                p.segment,
                rust_str(&p.kind)
            ));
            w.push_field(p.value, record, record_index, "value", "value", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        SHELL => {
            let p: ShellParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {SHELL} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let open = p.open.as_deref().unwrap_or("top");
            let start_line = w.current_line();
            w.push_str(&format!(
                "        .shell({}, {}, ",
                rust_str(feature_id),
                rust_str(target)
            ));
            w.push_field(p.wall, record, record_index, "wall", "wall", bindings);
            w.push_line(&format!(", {})", rust_str(open)));
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        PLACE => {
            let p = PlaceParams::from_json(&record.params)?;
            let target = strip_part_prefix(part_name, &p.id);
            imports.placement = true;
            let start_line = w.current_line();
            w.push_str(&format!(
                "        .place_feature({}, {}, ",
                rust_str(feature_id),
                rust_str(target)
            ));
            emit_placement_expr(
                w,
                imports,
                bindings,
                record,
                record_index,
                p.x,
                p.y,
                p.z,
                p.spin,
                p.tilt,
                p.roll,
            );
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        SET_HIDDEN => {
            let p = SetHiddenParams::from_json(&record.params)?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            w.push_line(&format!(
                "        .hide({}, {}, {})",
                rust_str(feature_id),
                rust_str(target),
                p.hidden
            ));
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        MIRROR => {
            let p: MirrorParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MIRROR} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if p.origin.is_none()
                && p.normal.is_none()
                && p.name.is_none()
                && p.unit.is_none()
                && let Some(plane_name) = p.plane.as_deref()
                && known_datums.contains(plane_name)
            {
                w.push_line(&format!(
                    "        .mirror_on({}, {}, {})",
                    rust_str(feature_id),
                    rust_str(target),
                    rust_str(plane_name),
                ));
            } else {
                let base = cadio_model::commands::plane(p.plane.as_deref())?;
                let origin = p
                    .origin
                    .unwrap_or([base.origin.x, base.origin.y, base.origin.z]);
                let normal = p
                    .normal
                    .unwrap_or([base.normal.x, base.normal.y, base.normal.z]);
                let model_plane = cadio_model::Plane::new(
                    cadio_model::Point3::new(origin[0], origin[1], origin[2]),
                    cadio_model::Vector3::new(normal[0], normal[1], normal[2]),
                    base.x_axis,
                );
                match p.name.as_deref() {
                    None => w.push_str(&format!(
                        "        .mirror({}, {}, ",
                        rust_str(feature_id),
                        rust_str(target)
                    )),
                    Some(name) => w.push_str(&format!(
                        "        .mirror_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(name),
                        rust_str(target)
                    )),
                }
                w.push_str("cadio_model::Plane::new(cadio_model::Point3::new(");
                for (idx, coord) in origin.iter().enumerate() {
                    if idx > 0 {
                        w.push_str(", ");
                    }
                    let path = format!("origin[{idx}]");
                    if p.origin.is_some() {
                        w.push_field(*coord, record, record_index, &path, &path, bindings);
                    } else {
                        w.push_coord(*coord, record, &path, bindings);
                    }
                }
                w.push_str("), cadio_model::Vector3::new(");
                for (idx, coord) in normal.iter().enumerate() {
                    if idx > 0 {
                        w.push_str(", ");
                    }
                    let path = format!("normal[{idx}]");
                    if p.normal.is_some() {
                        w.push_field(*coord, record, record_index, &path, &path, bindings);
                    } else {
                        w.push_coord(*coord, record, &path, bindings);
                    }
                }
                w.push_line(&format!(
                    "), cadio_model::Vector3::new({}, {}, {})))",
                    fmt_f64(model_plane.x_axis.x),
                    fmt_f64(model_plane.x_axis.y),
                    fmt_f64(model_plane.x_axis.z),
                ));
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        DATUM_PLANE => {
            let p: DatumPlaneParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DATUM_PLANE} params: {e}"))?;
            let start_line = w.current_line();
            if let Some(plane_name) = p.plane.as_deref()
                && p.origin.is_none()
                && p.normal.is_none()
                && p.x_axis.is_none()
                && p.unit.is_none()
            {
                match p.name.as_deref() {
                    None => w.push_str(&format!(
                        "        .datum_plane({}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_name),
                    )),
                    Some(name) => w.push_str(&format!(
                        "        .datum_plane_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(name),
                        rust_str(plane_name),
                    )),
                }
                w.push_field(p.offset, record, record_index, "offset", "offset", bindings);
                w.push_line(")");
            } else if p.plane.is_none()
                && p.name.is_none()
                && p.unit.is_none()
                && p.offset == 0.0
                && !bindings.has(&record.id, "offset")
                && let (Some(origin), Some(normal), Some(x_axis)) = (p.origin, p.normal, p.x_axis)
            {
                w.push_str(&format!(
                    "        .datum_plane_frame({}, cadio_model::Plane::new(cadio_model::Point3::new(",
                    rust_str(feature_id),
                ));
                push_vec3_fields(w, &origin, "origin", record, record_index, bindings);
                w.push_str("), cadio_model::Vector3::new(");
                push_vec3_fields(w, &normal, "normal", record, record_index, bindings);
                w.push_line(&format!(
                    "), cadio_model::Vector3::new({}, {}, {})))",
                    fmt_f64(x_axis[0]),
                    fmt_f64(x_axis[1]),
                    fmt_f64(x_axis[2]),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("DatumPlaneParams");
                w.push_str(&format!(
                    "        .feature({}, Command::DatumPlane(DatumPlaneParams {{ name: {}, plane: {}, offset: ",
                    rust_str(feature_id),
                    opt_str_owned(p.name.as_deref()),
                    opt_str_owned(p.plane.as_deref()),
                ));
                w.push_field(p.offset, record, record_index, "offset", "offset", bindings);
                w.push_str(", origin: ");
                push_opt_vec3(w, p.origin, "origin", record, record_index, bindings);
                w.push_str(", normal: ");
                push_opt_vec3(w, p.normal, "normal", record, record_index, bindings);
                w.push_str(", x_axis: ");
                match p.x_axis {
                    None => w.push_str("None"),
                    Some(x) => w.push_str(&format!(
                        "Some([{}, {}, {}])",
                        fmt_f64(x[0]),
                        fmt_f64(x[1]),
                        fmt_f64(x[2]),
                    )),
                }
                w.push_line(&format!(
                    ", unit: {} }}))",
                    opt_str_owned(p.unit.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DATUM_AXIS => {
            let p: DatumAxisParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DATUM_AXIS} params: {e}"))?;
            let start_line = w.current_line();
            match (&p.axis, &p.origin, &p.direction) {
                (Some(axis), None, None) if p.name.is_none() && p.unit.is_none() => {
                    w.push_line(&format!(
                        "        .datum_axis_on({}, {})",
                        rust_str(feature_id),
                        rust_str(axis),
                    ));
                }
                (None, Some(origin), Some(dir)) if p.unit.is_none() => {
                    match p.name.as_deref() {
                        None => {
                            w.push_str(&format!("        .datum_axis({}, [", rust_str(feature_id),))
                        }
                        Some(name) => w.push_str(&format!(
                            "        .datum_axis_named({}, {}, [",
                            rust_str(feature_id),
                            rust_str(name),
                        )),
                    }
                    push_vec3_fields(w, origin, "origin", record, record_index, bindings);
                    w.push_str("], [");
                    push_vec3_fields(w, dir, "direction", record, record_index, bindings);
                    w.push_line("])");
                }
                _ => {
                    imports.cmd_imports.insert("Command");
                    imports.cmd_imports.insert("DatumAxisParams");
                    w.push_str(&format!(
                        "        .feature({}, Command::DatumAxis(DatumAxisParams {{ name: {}, axis: {}, origin: ",
                        rust_str(feature_id),
                        opt_str_owned(p.name.as_deref()),
                        opt_str_owned(p.axis.as_deref()),
                    ));
                    push_opt_vec3(w, p.origin, "origin", record, record_index, bindings);
                    w.push_str(", direction: ");
                    push_opt_vec3(w, p.direction, "direction", record, record_index, bindings);
                    w.push_line(&format!(
                        ", unit: {} }}))",
                        opt_str_owned(p.unit.as_deref())
                    ));
                    w.push_line("        .expect(\"valid unique feature id\")");
                }
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        CHAMFER => {
            let p: ChamferParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CHAMFER} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if let Some(seed_edge) = p.seed_edge
                && p.tangent_chain
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
            {
                w.push_str(&format!(
                    "        .chamfer_chain({}, {}, {seed_edge}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(")");
            } else if let Some(edges) = &p.edges
                && p.edge_ids.is_none()
                && p.seed_edge.is_none()
                && !p.tangent_chain
                && p.angle_tolerance.is_none()
            {
                let items = edges
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_str(&format!(
                    "        .chamfer({}, {}, [{items}], ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("ChamferParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Chamfer(ChamferParams {{ id: {}.to_owned(), edges: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match &p.edges {
                    None => w.push_str("None"),
                    Some(edges) => {
                        let items = edges
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", edge_ids: ");
                match &p.edge_ids {
                    None => w.push_str("None"),
                    Some(edge_ids) => {
                        let items = edge_ids
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", seed_edge: ");
                match p.seed_edge {
                    None => w.push_str("None"),
                    Some(seed) => w.push_str(&format!("Some({seed})")),
                }
                w.push_str(&format!(
                    ", tangent_chain: {}, angle_tolerance: ",
                    p.tangent_chain
                ));
                match p.angle_tolerance {
                    None => w.push_str("None"),
                    Some(tol) => {
                        w.push_str("Some(");
                        w.push_field(
                            tol,
                            record,
                            record_index,
                            "angle_tolerance",
                            "angle_tolerance",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", distance: ");
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(", ..Default::default() }))");
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        FILLET_VARIABLE => {
            let p: FilletVariableParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FILLET_VARIABLE} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if let Some(edge) = p.edge
                && p.edge_id.is_none()
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.law.is_none()
                && p.chordal_width.is_none()
                && p.continuity.is_none()
            {
                w.push_str(&format!(
                    "        .fillet_variable({}, {}, {edge}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(p.r0, record, record_index, "r0", "r0", bindings);
                w.push_str(", ");
                w.push_field(p.r1, record, record_index, "r1", "r1", bindings);
                w.push_line(")");
            } else if let Some(edges) = &p.edges
                && let Some(law) = &p.law
                && p.edge.is_none()
                && p.edge_id.is_none()
                && p.edge_ids.is_none()
                && p.chordal_width.is_none()
                && p.continuity.is_none()
            {
                imports.cmd_imports.insert("FilletRadiusLaw");
                let items = edges
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_line(&format!(
                    "        .fillet_variable_edges({}, {}, [{items}], {})",
                    rust_str(feature_id),
                    rust_str(target),
                    format_fillet_radius_law(law),
                ));
            } else if let Some(edge) = p.edge
                && let Some(law) = &p.law
                && p.edge_id.is_none()
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.chordal_width.is_none()
                && p.continuity.is_none()
            {
                imports.cmd_imports.insert("FilletRadiusLaw");
                w.push_line(&format!(
                    "        .fillet_variable_law({}, {}, {edge}, {})",
                    rust_str(feature_id),
                    rust_str(target),
                    format_fillet_radius_law(law),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("FilletVariableParams");
                if p.law.is_some() {
                    imports.cmd_imports.insert("FilletRadiusLaw");
                }
                w.push_str(&format!(
                    "        .feature({}, Command::FilletVariable(FilletVariableParams {{ id: {}.to_owned(), edge: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match p.edge {
                    None => w.push_str("None"),
                    Some(idx) => w.push_str(&format!("Some({idx})")),
                }
                w.push_str(", edge_id: ");
                match p.edge_id {
                    None => w.push_str("None"),
                    Some(eid) => w.push_str(&format!("Some({eid})")),
                }
                w.push_str(", edges: ");
                match &p.edges {
                    None => w.push_str("None"),
                    Some(edges) => {
                        let items = edges
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", edge_ids: ");
                match &p.edge_ids {
                    None => w.push_str("None"),
                    Some(edge_ids) => {
                        let items = edge_ids
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", r0: ");
                w.push_field(p.r0, record, record_index, "r0", "r0", bindings);
                w.push_str(", r1: ");
                w.push_field(p.r1, record, record_index, "r1", "r1", bindings);
                w.push_str(", law: ");
                match &p.law {
                    None => w.push_str("None"),
                    Some(law) => w.push_str(&format!("Some({})", format_fillet_radius_law(law))),
                }
                w.push_str(", chordal_width: ");
                match p.chordal_width {
                    None => w.push_str("None"),
                    Some(cw) => {
                        w.push_str("Some(");
                        w.push_field(
                            cw,
                            record,
                            record_index,
                            "chordal_width",
                            "chordal_width",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", continuity: ");
                match p.continuity {
                    None => w.push_str("None"),
                    Some(continuity) => {
                        imports.cmd_imports.insert("BlendContinuityMode");
                        let variant = match continuity {
                            BlendContinuityMode::G1 => "G1",
                            BlendContinuityMode::G2 => "G2",
                        };
                        w.push_str(&format!("Some(BlendContinuityMode::{variant})"));
                    }
                }
                w.push_line(" }))");
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        PARTITION => {
            let p: PartitionParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {PARTITION} params: {e}"))?;
            imports.cmd_imports.insert("PartitionKeepMode");
            let bodies = p
                .bodies
                .iter()
                .map(|b| rust_str(strip_part_prefix(part_name, b)))
                .collect::<Vec<_>>()
                .join(", ");
            let keep = format_partition_keep_mode(&p.keep);
            let start_line = w.current_line();
            if p.fuzzy_tolerance.is_none() && !p.split_cells {
                w.push_line(&format!(
                    "        .partition({}, [{bodies}], {keep})",
                    rust_str(feature_id),
                ));
            } else {
                let fuzzy = match p.fuzzy_tolerance {
                    None => "None".to_owned(),
                    Some(tol) => format!("Some({})", fmt_f64(tol)),
                };
                w.push_line(&format!(
                    "        .partition_with({}, [{bodies}], {keep}, {fuzzy}, {})",
                    rust_str(feature_id),
                    p.split_cells,
                ));
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DRAFT => {
            let p: DraftParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DRAFT} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            if p.unit.is_none() && p.face_ids.is_none() {
                w.push_str(&format!(
                    "        .draft({}, {}, [{faces}], ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                match &p.neutral_plane {
                    PlaneRef::Named(name) => w.push_str(&rust_str(name)),
                    PlaneRef::Explicit(_) => push_plane_ref_expr(
                        w,
                        imports,
                        &p.neutral_plane,
                        "neutral_plane",
                        record,
                        record_index,
                        bindings,
                    ),
                }
                w.push_str(", ");
                match &p.pull_direction {
                    DirectionRef::Named(name) => w.push_str(&rust_str(name)),
                    DirectionRef::Vector(vec) => {
                        w.push_str("[");
                        push_vec3_fields(w, vec, "pull_direction", record, record_index, bindings);
                        w.push_str("]");
                    }
                }
                w.push_str(", ");
                w.push_field(
                    p.angle_degrees,
                    record,
                    record_index,
                    "angle_degrees",
                    "angle_degrees",
                    bindings,
                );
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("DraftParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Draft(DraftParams {{ id: {}.to_owned(), faces: vec![{faces}], face_ids: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match &p.face_ids {
                    None => w.push_str("None"),
                    Some(face_ids) => {
                        let items = face_ids
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", neutral_plane: ");
                push_plane_ref_expr(
                    w,
                    imports,
                    &p.neutral_plane,
                    "neutral_plane",
                    record,
                    record_index,
                    bindings,
                );
                w.push_str(", pull_direction: ");
                push_direction_ref_expr(
                    w,
                    imports,
                    &p.pull_direction,
                    "pull_direction",
                    record,
                    record_index,
                    bindings,
                );
                w.push_str(", angle_degrees: ");
                w.push_field(
                    p.angle_degrees,
                    record,
                    record_index,
                    "angle_degrees",
                    "angle_degrees",
                    bindings,
                );
                w.push_line(&format!(
                    ", unit: {} }}))",
                    opt_str_owned(p.unit.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        SWEEP => {
            let p: SweepParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {SWEEP} params: {e}"))?;
            let is_legacy_on_path = p.profile.is_none()
                && p.spine.is_none()
                && p.on.is_some()
                && matches!(p.path, Some(SweepPath::Text(_) | SweepPath::Points(_)))
                && p.twist_degrees.is_none()
                && p.twist_radians.is_none()
                && (p.end_scale - 1.0).abs() <= f64::EPSILON
                && p.plane.is_none()
                && p.unit.is_none()
                && p.name.is_none()
                && p.source.is_none();
            if is_legacy_on_path {
                return Err(format!(
                    "`{SWEEP}` legacy `on`/`path` sweep has no typed constructor"
                ));
            }
            if p.source.is_some() {
                return Err(format!(
                    "`{SWEEP}` with embedded `source` recipe has no typed constructor"
                ));
            }
            let start_line = w.current_line();
            let profile_raw = p.profile.as_deref().or(p.on.as_deref());
            if let Some(profile) = profile_raw
                && (p.spine.is_some() || p.path.is_some())
                && p.plane.is_none()
                && p.unit.is_none()
                && p.name.is_none()
            {
                let profile_target = strip_part_prefix(part_name, profile);
                let has_options = p.twist_degrees.is_some()
                    || p.twist_radians.is_some()
                    || (p.end_scale - 1.0).abs() > 1e-12
                    || bindings.has(&record.id, "end_scale");
                if has_options {
                    w.push_str(&format!(
                        "        .sweep_with({}, {}, ",
                        rust_str(feature_id),
                        rust_str(profile_target),
                    ));
                } else {
                    w.push_str(&format!(
                        "        .sweep({}, {}, ",
                        rust_str(feature_id),
                        rust_str(profile_target),
                    ));
                }
                if let Some(curve) = p.spine.as_deref() {
                    push_sweep_curve_expr(
                        w,
                        imports,
                        curve,
                        "spine",
                        record,
                        record_index,
                        bindings,
                    );
                } else if let Some(path) = p.path.as_ref() {
                    push_sweep_path_expr(
                        w,
                        imports,
                        part_name,
                        path,
                        "path",
                        record,
                        record_index,
                        bindings,
                        false,
                    );
                }
                if has_options {
                    imports.sweep_options = true;
                    w.push_str(", SweepOptions::new()");
                    if let Some(deg) = p.twist_degrees {
                        w.push_str(".twist_degrees(");
                        w.push_field(
                            deg,
                            record,
                            record_index,
                            "twist_degrees",
                            "twist_degrees",
                            bindings,
                        );
                        w.push_str(")");
                    } else if let Some(rad) = p.twist_radians {
                        w.push_str(".twist_radians(");
                        w.push_field(
                            rad,
                            record,
                            record_index,
                            "twist_radians",
                            "twist_radians",
                            bindings,
                        );
                        w.push_str(")");
                    }
                    if (p.end_scale - 1.0).abs() > 1e-12 || bindings.has(&record.id, "end_scale") {
                        w.push_str(".end_scale(");
                        w.push_field(
                            p.end_scale,
                            record,
                            record_index,
                            "end_scale",
                            "end_scale",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("SweepParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Sweep(SweepParams {{ on: {}, profile: {}, source: None, path: ",
                    rust_str(feature_id),
                    opt_str_owned(p.on.as_deref()),
                    opt_str_owned(p.profile.as_deref()),
                ));
                match &p.path {
                    None => w.push_str("None"),
                    Some(path) => {
                        w.push_str("Some(");
                        push_sweep_path_expr(
                            w,
                            imports,
                            part_name,
                            path,
                            "path",
                            record,
                            record_index,
                            bindings,
                            true,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", spine: ");
                match p.spine.as_deref() {
                    None => w.push_str("None"),
                    Some(curve) => {
                        w.push_str("Some(Box::new(");
                        push_sweep_curve_expr(
                            w,
                            imports,
                            curve,
                            "spine",
                            record,
                            record_index,
                            bindings,
                        );
                        w.push_str("))");
                    }
                }
                w.push_str(", plane: ");
                match &p.plane {
                    None => w.push_str("None"),
                    Some(plane_ref) => {
                        w.push_str("Some(");
                        push_plane_ref_expr(
                            w,
                            imports,
                            plane_ref,
                            "plane",
                            record,
                            record_index,
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", twist_degrees: ");
                match p.twist_degrees {
                    None => w.push_str("None"),
                    Some(deg) => {
                        w.push_str("Some(");
                        w.push_field(
                            deg,
                            record,
                            record_index,
                            "twist_degrees",
                            "twist_degrees",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", twist_radians: ");
                match p.twist_radians {
                    None => w.push_str("None"),
                    Some(rad) => {
                        w.push_str("Some(");
                        w.push_field(
                            rad,
                            record,
                            record_index,
                            "twist_radians",
                            "twist_radians",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", end_scale: ");
                w.push_field(
                    p.end_scale,
                    record,
                    record_index,
                    "end_scale",
                    "end_scale",
                    bindings,
                );
                w.push_line(&format!(
                    ", name: {}, unit: {} }}))",
                    opt_str_owned(p.name.as_deref()),
                    opt_str_owned(p.unit.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        LOFT => {
            let p: LoftParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {LOFT} params: {e}"))?;
            let start_line = w.current_line();
            let all_sections_fluent = p
                .sections
                .iter()
                .all(|sec| (sec.feature.is_some() || sec.points.is_some()) && sec.unit.is_none());
            if all_sections_fluent {
                imports.loft_section = true;
                match p.name.as_deref() {
                    None => w.push_line(&format!("        .loft({}, [", rust_str(feature_id))),
                    Some(name) => w.push_line(&format!(
                        "        .loft_named({}, {}, [",
                        rust_str(feature_id),
                        rust_str(name),
                    )),
                }
                for (s_idx, sec) in p.sections.iter().enumerate() {
                    w.push_str("            ");
                    if let Some(feat) = sec.feature.as_deref() {
                        let target = strip_part_prefix(part_name, feat);
                        w.push_str(&format!("LoftSection::feature({})", rust_str(target)));
                    } else if let Some(pts) = &sec.points {
                        w.push_str("LoftSection::points([");
                        for (p_idx, pt) in pts.iter().enumerate() {
                            if p_idx > 0 {
                                w.push_str(", ");
                            }
                            w.push_str("[");
                            w.push_coord(
                                pt[0],
                                record,
                                &format!("sections[{s_idx}].points[{p_idx}][0]"),
                                bindings,
                            );
                            w.push_str(", ");
                            w.push_coord(
                                pt[1],
                                record,
                                &format!("sections[{s_idx}].points[{p_idx}][1]"),
                                bindings,
                            );
                            w.push_str("]");
                        }
                        w.push_str("])");
                    }
                    if let Some(plane) = &sec.plane {
                        match plane {
                            PlaneRef::Named(name) => {
                                w.push_str(&format!(".on({})", rust_str(name)))
                            }
                            PlaneRef::Explicit(_) => {
                                w.push_str(".on(");
                                push_plane_ref_expr(
                                    w,
                                    imports,
                                    plane,
                                    &format!("sections[{s_idx}].plane"),
                                    record,
                                    record_index,
                                    bindings,
                                );
                                w.push_str(")");
                            }
                        }
                    }
                    let at_key = format!("sections[{s_idx}].at");
                    if sec.at != 0.0 || bindings.has(&record.id, &at_key) {
                        w.push_str(".at(");
                        w.push_field(sec.at, record, record_index, &at_key, &at_key, bindings);
                        w.push_str(")");
                    }
                    for (a_idx, arc) in sec.arcs.iter().enumerate() {
                        w.push_str(&format!(".arc({}, [", arc.after));
                        w.push_coord(
                            arc.through[0],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[0]"),
                            bindings,
                        );
                        w.push_str(", ");
                        w.push_coord(
                            arc.through[1],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[1]"),
                            bindings,
                        );
                        w.push_str("])");
                    }
                    for (h_idx, hole) in sec.holes.iter().enumerate() {
                        w.push_str(".hole([");
                        for (p_idx, pt) in hole.iter().enumerate() {
                            if p_idx > 0 {
                                w.push_str(", ");
                            }
                            w.push_str("[");
                            w.push_coord(
                                pt[0],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][0]"),
                                bindings,
                            );
                            w.push_str(", ");
                            w.push_coord(
                                pt[1],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][1]"),
                                bindings,
                            );
                            w.push_str("]");
                        }
                        w.push_str("])");
                    }
                    w.push_line(",");
                }
                w.push_line("        ])");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("LoftParams");
                imports.cmd_imports.insert("LoftSectionSpec");
                w.push_line(&format!(
                    "        .feature({}, Command::Loft(LoftParams {{ sections: vec![",
                    rust_str(feature_id),
                ));
                for (s_idx, sec) in p.sections.iter().enumerate() {
                    w.push_str(&format!(
                        "            LoftSectionSpec {{ feature: {}, points: ",
                        opt_str_owned(sec.feature.as_deref()),
                    ));
                    match &sec.points {
                        None => w.push_str("None"),
                        Some(pts) => {
                            w.push_str("Some(vec![");
                            for (p_idx, pt) in pts.iter().enumerate() {
                                if p_idx > 0 {
                                    w.push_str(", ");
                                }
                                w.push_str("[");
                                w.push_coord(
                                    pt[0],
                                    record,
                                    &format!("sections[{s_idx}].points[{p_idx}][0]"),
                                    bindings,
                                );
                                w.push_str(", ");
                                w.push_coord(
                                    pt[1],
                                    record,
                                    &format!("sections[{s_idx}].points[{p_idx}][1]"),
                                    bindings,
                                );
                                w.push_str("]");
                            }
                            w.push_str("])");
                        }
                    }
                    w.push_str(", arcs: vec![");
                    for (a_idx, arc) in sec.arcs.iter().enumerate() {
                        if a_idx > 0 {
                            w.push_str(", ");
                        }
                        imports.cmd_imports.insert("ProfileArc");
                        w.push_str(&format!("ProfileArc {{ after: {}, through: [", arc.after));
                        w.push_coord(
                            arc.through[0],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[0]"),
                            bindings,
                        );
                        w.push_str(", ");
                        w.push_coord(
                            arc.through[1],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[1]"),
                            bindings,
                        );
                        w.push_str("] }");
                    }
                    w.push_str("], holes: vec![");
                    for (h_idx, hole) in sec.holes.iter().enumerate() {
                        if h_idx > 0 {
                            w.push_str(", ");
                        }
                        w.push_str("vec![");
                        for (p_idx, pt) in hole.iter().enumerate() {
                            if p_idx > 0 {
                                w.push_str(", ");
                            }
                            w.push_str("[");
                            w.push_coord(
                                pt[0],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][0]"),
                                bindings,
                            );
                            w.push_str(", ");
                            w.push_coord(
                                pt[1],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][1]"),
                                bindings,
                            );
                            w.push_str("]");
                        }
                        w.push_str("]");
                    }
                    w.push_str("], plane: ");
                    match &sec.plane {
                        None => w.push_str("None"),
                        Some(plane) => {
                            w.push_str("Some(");
                            push_plane_ref_expr(
                                w,
                                imports,
                                plane,
                                &format!("sections[{s_idx}].plane"),
                                record,
                                record_index,
                                bindings,
                            );
                            w.push_str(")");
                        }
                    }
                    let at_key = format!("sections[{s_idx}].at");
                    w.push_str(", at: ");
                    w.push_field(sec.at, record, record_index, &at_key, &at_key, bindings);
                    w.push_line(&format!(
                        ", unit: {} }},",
                        opt_str_owned(sec.unit.as_deref())
                    ));
                }
                w.push_line(&format!(
                    "        ], name: {}, ..Default::default() }}))",
                    opt_str_owned(p.name.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        OFFSET_FACES => {
            let p: OffsetFacesParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {OFFSET_FACES} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.name.is_none() {
                w.push_str(&format!(
                    "        .offset_faces({}, {}, [{faces}], ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("OffsetFacesParams");
                w.push_str(&format!(
                    "        .feature({}, Command::OffsetFaces(OffsetFacesParams {{ id: {}.to_owned(), faces: vec![{faces}], distance: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(&format!(
                    ", name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        MOVE_FACES => {
            let p: MoveFacesParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MOVE_FACES} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.name.is_none() {
                w.push_str(&format!(
                    "        .move_faces({}, {}, [{faces}], [",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                push_vec3_fields(
                    w,
                    &p.translation,
                    "translation",
                    record,
                    record_index,
                    bindings,
                );
                w.push_line("])");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("MoveFacesParams");
                w.push_str(&format!(
                    "        .feature({}, Command::MoveFaces(MoveFacesParams {{ id: {}.to_owned(), faces: vec![{faces}], translation: [",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                push_vec3_fields(
                    w,
                    &p.translation,
                    "translation",
                    record,
                    record_index,
                    bindings,
                );
                w.push_line(&format!(
                    "], name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        REPLACE_FACE => {
            let p: ReplaceFaceParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {REPLACE_FACE} params: {e}"))?;
            imports.cmd_imports.insert("Command");
            imports.cmd_imports.insert("ReplaceFaceParams");
            imports.cmd_imports.insert("ReplaceSurface");
            imports.sense = true;
            let start_line = w.current_line();
            w.push_str(&format!(
                "        .feature({}, Command::ReplaceFace(ReplaceFaceParams {{ id: {}.to_owned(), face: {}, surface: ",
                rust_str(feature_id),
                rust_str(&p.id),
                p.face,
            ));
            match &p.surface {
                ReplaceSurface::Plane { origin, normal } => {
                    w.push_str("ReplaceSurface::Plane { origin: [");
                    push_vec3_fields(w, origin, "surface.origin", record, record_index, bindings);
                    w.push_str("], normal: [");
                    push_vec3_fields(w, normal, "surface.normal", record, record_index, bindings);
                    w.push_str("] }");
                }
                ReplaceSurface::Cylinder {
                    origin,
                    axis,
                    radius,
                } => {
                    w.push_str("ReplaceSurface::Cylinder { origin: [");
                    push_vec3_fields(w, origin, "surface.origin", record, record_index, bindings);
                    w.push_str("], axis: [");
                    push_vec3_fields(w, axis, "surface.axis", record, record_index, bindings);
                    w.push_str("], radius: ");
                    w.push_field(
                        *radius,
                        record,
                        record_index,
                        "surface.radius",
                        "surface.radius",
                        bindings,
                    );
                    w.push_str(" }");
                }
                ReplaceSurface::Cone { apex, axis, slope } => {
                    w.push_str("ReplaceSurface::Cone { apex: [");
                    push_vec3_fields(w, apex, "surface.apex", record, record_index, bindings);
                    w.push_str("], axis: [");
                    push_vec3_fields(w, axis, "surface.axis", record, record_index, bindings);
                    w.push_str("], slope: ");
                    w.push_field(
                        *slope,
                        record,
                        record_index,
                        "surface.slope",
                        "surface.slope",
                        bindings,
                    );
                    w.push_str(" }");
                }
                ReplaceSurface::Sphere { centre, radius } => {
                    w.push_str("ReplaceSurface::Sphere { centre: [");
                    push_vec3_fields(w, centre, "surface.centre", record, record_index, bindings);
                    w.push_str("], radius: ");
                    w.push_field(
                        *radius,
                        record,
                        record_index,
                        "surface.radius",
                        "surface.radius",
                        bindings,
                    );
                    w.push_str(" }");
                }
            }
            let sense_str = match p.sense {
                Sense::Forward => "Sense::Forward",
                Sense::Reversed => "Sense::Reversed",
            };
            w.push_line(&format!(
                ", sense: {sense_str}, name: {} }}))",
                opt_str_owned(p.name.as_deref())
            ));
            w.push_line("        .expect(\"valid unique feature id\")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DELETE_FACES => {
            let p: DeleteFacesParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DELETE_FACES} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.name.is_none() {
                w.push_line(&format!(
                    "        .delete_faces({}, {}, [{faces}])",
                    rust_str(feature_id),
                    rust_str(target),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("DeleteFacesParams");
                w.push_line(&format!(
                    "        .feature({}, Command::DeleteFaces(DeleteFacesParams {{ id: {}.to_owned(), faces: vec![{faces}], name: {} }}))",
                    rust_str(feature_id),
                    rust_str(&p.id),
                    opt_str_owned(p.name.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DEFEATURE => {
            let p: DefeatureParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DEFEATURE} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.linear_tolerance.is_none() && p.angular_tolerance.is_none() && p.name.is_none() {
                let mode_word = match p.mode {
                    DefeatureMode::Holes => "holes",
                    DefeatureMode::Chamfers => "chamfers",
                    DefeatureMode::Pockets => "pockets",
                    DefeatureMode::Faces => "faces",
                };
                w.push_line(&format!(
                    "        .defeature({}, {}, {}, [{faces}])",
                    rust_str(feature_id),
                    rust_str(target),
                    rust_str(mode_word),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("DefeatureMode");
                imports.cmd_imports.insert("DefeatureParams");
                let mode_variant = match p.mode {
                    DefeatureMode::Holes => "DefeatureMode::Holes",
                    DefeatureMode::Chamfers => "DefeatureMode::Chamfers",
                    DefeatureMode::Pockets => "DefeatureMode::Pockets",
                    DefeatureMode::Faces => "DefeatureMode::Faces",
                };
                w.push_str(&format!(
                    "        .feature({}, Command::Defeature(DefeatureParams {{ id: {}.to_owned(), mode: {mode_variant}, faces: vec![{faces}], linear_tolerance: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match p.linear_tolerance {
                    None => w.push_str("None"),
                    Some(tol) => {
                        w.push_str("Some(");
                        w.push_field_exact(
                            tol,
                            record,
                            record_index,
                            "linear_tolerance",
                            "linear_tolerance",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", angular_tolerance: ");
                match p.angular_tolerance {
                    None => w.push_str("None"),
                    Some(tol) => {
                        w.push_str("Some(");
                        w.push_field_exact(
                            tol,
                            record,
                            record_index,
                            "angular_tolerance",
                            "angular_tolerance",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_line(&format!(
                    ", name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        HEAL => {
            let p: HealParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {HEAL} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if p.preset.as_deref() == Some("industrial") && p.name.is_none() {
                w.push_line(&format!(
                    "        .heal_industrial({}, {})",
                    rust_str(feature_id),
                    rust_str(target),
                ));
            } else if p.name.is_none() && p.preset.is_none() {
                w.push_str(&format!(
                    "        .heal({}, {}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field_exact(
                    p.sew_tolerance,
                    record,
                    record_index,
                    "sew_tolerance",
                    "sew_tolerance",
                    bindings,
                );
                w.push_str(", ");
                w.push_field_exact(
                    p.min_edge_length,
                    record,
                    record_index,
                    "min_edge_length",
                    "min_edge_length",
                    bindings,
                );
                w.push_line(&format!(", {}, {})", p.resync_pcurves, p.fix_orientation));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("HealParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Heal(HealParams {{ id: {}.to_owned(), sew_tolerance: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                w.push_field_exact(
                    p.sew_tolerance,
                    record,
                    record_index,
                    "sew_tolerance",
                    "sew_tolerance",
                    bindings,
                );
                w.push_str(", min_edge_length: ");
                w.push_field_exact(
                    p.min_edge_length,
                    record,
                    record_index,
                    "min_edge_length",
                    "min_edge_length",
                    bindings,
                );
                w.push_line(&format!(
                    ", resync_pcurves: {}, fix_orientation: {}, preset: {}, name: {} }}))",
                    p.resync_pcurves,
                    p.fix_orientation,
                    opt_str_owned(p.preset.as_deref()),
                    opt_str_owned(p.name.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        other => Err(format!("`{other}` has no typed `cadio-design` constructor")),
    }
}

fn opt_str_owned(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("Some({}.to_owned())", rust_str(text)),
        None => "None".to_owned(),
    }
}

fn push_opt_vec3(
    w: &mut SourceWriter,
    coords: Option<[f64; 3]>,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    match coords {
        None => w.push_str("None"),
        Some(vec) => {
            w.push_str("Some([");
            push_vec3_fields(w, &vec, prefix, record, record_index, bindings);
            w.push_str("])");
        }
    }
}

fn push_vec3_fields(
    w: &mut SourceWriter,
    coords: &[f64; 3],
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    for (idx, coord) in coords.iter().enumerate() {
        if idx > 0 {
            w.push_str(", ");
        }
        let path = format!("{prefix}[{idx}]");
        w.push_field(*coord, record, record_index, &path, &path, bindings);
    }
}

fn push_plane_ref_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    plane_ref: &PlaneRef,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    imports.plane_ref = true;
    match plane_ref {
        PlaneRef::Named(name) => {
            w.push_str(&format!("PlaneRef::Named({}.to_owned())", rust_str(name)))
        }
        PlaneRef::Explicit(ep) => {
            imports.explicit_plane = true;
            w.push_str("PlaneRef::Explicit(ExplicitPlane { origin: [");
            push_vec3_fields(
                w,
                &ep.origin,
                &format!("{prefix}.origin"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], normal: [");
            push_vec3_fields(
                w,
                &ep.normal,
                &format!("{prefix}.normal"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], x_axis: ");
            match ep.x_axis {
                None => w.push_str("None"),
                Some(x) => w.push_str(&format!(
                    "Some([{}, {}, {}])",
                    fmt_f64(x[0]),
                    fmt_f64(x[1]),
                    fmt_f64(x[2]),
                )),
            }
            w.push_str(" })");
        }
    }
}

fn push_direction_ref_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    dir_ref: &DirectionRef,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    imports.direction_ref = true;
    match dir_ref {
        DirectionRef::Named(name) => w.push_str(&format!(
            "DirectionRef::Named({}.to_owned())",
            rust_str(name)
        )),
        DirectionRef::Vector(vec) => {
            w.push_str("DirectionRef::Vector([");
            push_vec3_fields(w, vec, prefix, record, record_index, bindings);
            w.push_str("])");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_sweep_curve_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    curve: &SweepCurve,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    imports.sweep_curve = true;
    match curve {
        SweepCurve::Line { start, end } => {
            w.push_str("SweepCurve::Line { start: [");
            push_vec3_fields(
                w,
                start,
                &format!("{prefix}.start"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], end: [");
            push_vec3_fields(
                w,
                end,
                &format!("{prefix}.end"),
                record,
                record_index,
                bindings,
            );
            w.push_str("] }");
        }
        SweepCurve::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            w.push_str("SweepCurve::Circle { centre: [");
            push_vec3_fields(
                w,
                centre,
                &format!("{prefix}.centre"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], normal: [");
            push_vec3_fields(
                w,
                normal,
                &format!("{prefix}.normal"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], radius: ");
            let r_key = format!("{prefix}.radius");
            w.push_field(*radius, record, record_index, &r_key, &r_key, bindings);
            w.push_str(", start: ");
            let s_key = format!("{prefix}.start");
            w.push_field(*start, record, record_index, &s_key, &s_key, bindings);
            w.push_str(", span: ");
            let sp_key = format!("{prefix}.span");
            w.push_field(*span, record, record_index, &sp_key, &sp_key, bindings);
            w.push_str(" }");
        }
        SweepCurve::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            w.push_str("SweepCurve::Ellipse { centre: [");
            push_vec3_fields(
                w,
                centre,
                &format!("{prefix}.centre"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], normal: [");
            push_vec3_fields(
                w,
                normal,
                &format!("{prefix}.normal"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], x_axis: [");
            push_vec3_fields(
                w,
                x_axis,
                &format!("{prefix}.x_axis"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], major: ");
            let maj_key = format!("{prefix}.major");
            w.push_field(*major, record, record_index, &maj_key, &maj_key, bindings);
            w.push_str(", minor: ");
            let min_key = format!("{prefix}.minor");
            w.push_field(*minor, record, record_index, &min_key, &min_key, bindings);
            w.push_str(", start: ");
            let s_key = format!("{prefix}.start");
            w.push_field(*start, record, record_index, &s_key, &s_key, bindings);
            w.push_str(", span: ");
            let sp_key = format!("{prefix}.span");
            w.push_field(*span, record, record_index, &sp_key, &sp_key, bindings);
            w.push_str(" }");
        }
        SweepCurve::Nurbs {
            degree,
            control,
            weights,
            knots,
        } => {
            w.push_str(&format!(
                "SweepCurve::Nurbs {{ degree: {degree}, control: vec!["
            ));
            for (idx, pt) in control.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str("[");
                push_vec3_fields(
                    w,
                    pt,
                    &format!("{prefix}.control[{idx}]"),
                    record,
                    record_index,
                    bindings,
                );
                w.push_str("]");
            }
            w.push_str("], weights: vec![");
            for (idx, w_val) in weights.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let k = format!("{prefix}.weights[{idx}]");
                w.push_field(*w_val, record, record_index, &k, &k, bindings);
            }
            w.push_str("], knots: vec![");
            for (idx, k_val) in knots.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let k = format!("{prefix}.knots[{idx}]");
                w.push_field(*k_val, record, record_index, &k, &k, bindings);
            }
            w.push_str("] }");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_sweep_path_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    part_name: &str,
    path: &SweepPath,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
    as_enum: bool,
) {
    match path {
        SweepPath::Text(text) => {
            if as_enum {
                imports.cmd_imports.insert("SweepPath");
                w.push_str(&format!("SweepPath::Text({}.to_owned())", rust_str(text)));
            } else {
                let target = strip_part_prefix(part_name, text);
                w.push_str(&rust_str(target));
            }
        }
        SweepPath::Points(pts) => {
            if as_enum {
                imports.cmd_imports.insert("SweepPath");
                w.push_str("SweepPath::Points(vec![");
            } else {
                w.push_str("[");
            }
            for (idx, pt) in pts.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str("[");
                push_vec3_fields(
                    w,
                    pt,
                    &format!("{prefix}[{idx}]"),
                    record,
                    record_index,
                    bindings,
                );
                w.push_str("]");
            }
            if as_enum {
                w.push_str("])");
            } else {
                w.push_str("]");
            }
        }
        SweepPath::Curve(curve) => {
            if as_enum {
                imports.cmd_imports.insert("SweepPath");
                w.push_str("SweepPath::Curve(Box::new(");
                push_sweep_curve_expr(w, imports, curve, prefix, record, record_index, bindings);
                w.push_str("))");
            } else {
                push_sweep_curve_expr(w, imports, curve, prefix, record, record_index, bindings);
            }
        }
    }
}

fn emit_constrain_block(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    indent: &str,
    record_index: usize,
    record: &Record,
    constraints: &[crate::sketch::SketchConstraint],
) {
    w.push_line(&format!("{indent}.constrain(|c| {{"));
    emit_constraint_calls(
        w,
        imports,
        bindings,
        &format!("{indent}    "),
        record_index,
        record,
        constraints,
    );
    w.push_line(&format!("{indent}}})"));
}

fn emit_constraint_calls(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    indent: &str,
    record_index: usize,
    record: &Record,
    constraints: &[crate::sketch::SketchConstraint],
) {
    let last_idx = constraints.len().saturating_sub(1);
    for (idx, c) in constraints.iter().enumerate() {
        let prefix = if idx == 0 {
            format!("{indent}c.")
        } else {
            format!("{indent} .")
        };
        w.push_str(&prefix);
        match c.kind {
            ConstraintKind::Fixed { vertex, x, y } => {
                w.push_str(&format!("fixed({vertex}, "));
                w.push_field(
                    x,
                    record,
                    record_index,
                    &format!("constraints[{idx}].x"),
                    "x",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    y,
                    record,
                    record_index,
                    &format!("constraints[{idx}].y"),
                    "y",
                    bindings,
                );
                w.push_str(")");
            }
            ConstraintKind::Horizontal { segment } => {
                w.push_str(&format!("horizontal({segment})"));
            }
            ConstraintKind::Vertical { segment } => {
                w.push_str(&format!("vertical({segment})"));
            }
            ConstraintKind::Distance { a, b, value } => {
                w.push_str(&format!("distance({a}, {b}, "));
                w.push_field(
                    value,
                    record,
                    record_index,
                    &format!("constraints[{idx}].value"),
                    "value",
                    bindings,
                );
                w.push_str(")");
            }
            ConstraintKind::Parallel { a, b } => {
                w.push_str(&format!("parallel({a}, {b})"));
            }
            ConstraintKind::Perpendicular { a, b } => {
                w.push_str(&format!("perpendicular({a}, {b})"));
            }
            ConstraintKind::Equal { a, b } => {
                w.push_str(&format!("equal({a}, {b})"));
            }
            ConstraintKind::Concentric { a, b } => {
                imports.arc_target = true;
                match b {
                    ArcTarget::SketchArc(seg) => {
                        w.push_str(&format!("concentric({a}, ArcTarget::SketchArc({seg}))"));
                    }
                    ArcTarget::ProjectedCircle { index, center } => {
                        w.push_str(&format!(
                            "concentric({a}, ArcTarget::ProjectedCircle {{ index: {index}, center: ["
                        ));
                        w.push_field(
                            center[0],
                            record,
                            record_index,
                            &format!("constraints[{idx}].b.projected_circle.center.x"),
                            "x",
                            bindings,
                        );
                        w.push_str(", ");
                        w.push_field(
                            center[1],
                            record,
                            record_index,
                            &format!("constraints[{idx}].b.projected_circle.center.y"),
                            "y",
                            bindings,
                        );
                        w.push_str("] })");
                    }
                }
            }
            ConstraintKind::Tangent { line, arc } => {
                w.push_str(&format!("tangent({line}, {arc})"));
            }
            ConstraintKind::Radius { arc, value } => {
                w.push_str(&format!("radius({arc}, "));
                w.push_field(
                    value,
                    record,
                    record_index,
                    &format!("constraints[{idx}].value"),
                    "value",
                    bindings,
                );
                w.push_str(")");
            }
        }
        if idx == last_idx {
            w.push_line(";");
        } else {
            w.push_line("");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_placement_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    x: f64,
    y: f64,
    z: f64,
    spin: f64,
    tilt: f64,
    roll: f64,
) {
    if x == 0.0
        && y == 0.0
        && z == 0.0
        && !bindings.has(&record.id, "x")
        && !bindings.has(&record.id, "y")
        && !bindings.has(&record.id, "z")
    {
        w.push_str("Placement::origin()");
    } else {
        imports.mm = true;
        w.push_str("Placement::at(mm(");
        w.push_field(x, record, record_index, "x", "x", bindings);
        w.push_str("), mm(");
        w.push_field(y, record, record_index, "y", "y", bindings);
        w.push_str("), mm(");
        w.push_field(z, record, record_index, "z", "z", bindings);
        w.push_str("))");
    }
    if spin != 0.0 || bindings.has(&record.id, "spin") {
        w.push_str(".turned(");
        w.push_field(spin, record, record_index, "spin", "spin", bindings);
        w.push_str(")");
    }
    if tilt != 0.0 || bindings.has(&record.id, "tilt") {
        w.push_str(".tilted(");
        w.push_field(tilt, record, record_index, "tilt", "tilt", bindings);
        w.push_str(")");
    }
    if roll != 0.0 || bindings.has(&record.id, "roll") {
        w.push_str(".rolled(");
        w.push_field(roll, record, record_index, "roll", "roll", bindings);
        w.push_str(")");
    }
}

fn emit_assembly_step(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record_index: usize,
    record: &Record,
    entity_ids: &[String],
) -> Result<(), String> {
    match record.command.as_str() {
        OCCURRENCE => {
            let p: OccurrenceParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {OCCURRENCE} params: {e}"))?;
            let start_line = w.current_line();
            w.push_str(&format!(
                "    assembly = assembly.place({}, ",
                rust_str(&p.definition)
            ));
            emit_placement_expr(
                w,
                imports,
                bindings,
                record,
                record_index,
                p.x,
                p.y,
                p.z,
                p.spin,
                p.tilt,
                p.roll,
            );
            w.push_line(&format!(", {})?;", p.quantity.max(1)));
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        FIT => {
            let p: FitParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FIT} params: {e}"))?;
            let start_line = w.current_line();
            w.push_str(&format!(
                "    assembly = assembly.fit({}, {}, mm(",
                rust_str(&p.a),
                rust_str(&p.b)
            ));
            w.push_field(
                p.declared,
                record,
                record_index,
                "declared",
                "declared",
                bindings,
            );
            w.push_str("), mm(");
            w.push_field(
                p.tolerance,
                record,
                record_index,
                "tolerance",
                "tolerance",
                bindings,
            );
            w.push_line("))?;");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        MATE => {
            let p: MateParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MATE} params: {e}"))?;
            imports.mate = true;
            let start_line = w.current_line();
            w.push_str(&format!(
                "    assembly = assembly.mate({}, ",
                rust_str(&p.id)
            ));
            emit_topology_anchor(w, bindings, record, "parent", &p.parent);
            w.push_str(", ");
            emit_topology_anchor(w, bindings, record, "child", &p.child);
            w.push_str(", ");
            emit_mate_kind(w, bindings, record, record_index, &p.kind);
            w.push_line(")?;");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        PATTERN_LINEAR => {
            let p: PatternLinearParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {PATTERN_LINEAR} params: {e}"))?;
            let off = p.offset.unwrap_or([0.0, 0.0, 0.0]);
            let start_line = w.current_line();
            w.push_str(&format!(
                "    assembly = assembly.pattern_linear({}, ",
                rust_str(&p.definition)
            ));
            emit_placement_expr(
                w,
                imports,
                bindings,
                record,
                record_index,
                off[0],
                off[1],
                off[2],
                0.0,
                0.0,
                0.0,
            );
            w.push_str(", [");
            for (idx, val) in p.direction.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str(&fmt_f64(*val));
            }
            w.push_str(&format!("], {}, ", p.count.max(1)));
            w.push_field(
                p.spacing,
                record,
                record_index,
                "spacing",
                "spacing",
                bindings,
            );
            w.push_line(", 1)?;");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        PATTERN_CIRCULAR => {
            let p: PatternCircularParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {PATTERN_CIRCULAR} params: {e}"))?;
            let start_line = w.current_line();
            w.push_str(&format!(
                "    assembly = assembly.pattern_circular({}, Placement::origin(), [",
                rust_str(&p.definition)
            ));
            for (idx, val) in p.origin.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str(&fmt_f64(*val));
            }
            w.push_str("], [");
            for (idx, val) in p.axis.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str(&fmt_f64(*val));
            }
            w.push_str(&format!("], {}, ", p.count.max(1)));
            w.push_field(
                p.angle_degrees,
                record,
                record_index,
                "angle_degrees",
                "angle_degrees",
                bindings,
            );
            w.push_line(", 1)?;");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        other => Err(format!("`{other}` has no typed `cadio-design` constructor")),
    }
}

fn emit_anchor_vec3(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    record: &Record,
    prefix: &str,
    values: [f64; 3],
) {
    w.push_str("[");
    for (idx, value) in values.iter().enumerate() {
        if idx > 0 {
            w.push_str(", ");
        }
        w.push_coord(*value, record, &format!("{prefix}[{idx}]"), bindings);
    }
    w.push_str("]");
}

fn emit_topology_anchor(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    record: &Record,
    role: &str,
    anchor: &TopologyAnchor,
) {
    w.push_str(&format!(
        "TopologyAnchor::new({}, ",
        rust_str(&anchor.entity)
    ));
    emit_anchor_vec3(
        w,
        bindings,
        record,
        &format!("{role}.origin"),
        anchor.origin,
    );
    w.push_str(", ");
    emit_anchor_vec3(
        w,
        bindings,
        record,
        &format!("{role}.normal"),
        anchor.normal,
    );
    w.push_str(", ");
    emit_anchor_vec3(
        w,
        bindings,
        record,
        &format!("{role}.ref_axis"),
        anchor.ref_axis,
    );
    w.push_str(&format!(", {})", rust_str(&anchor.label)));
}

fn emit_mate_kind(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    kind: &MateKind,
) {
    match kind {
        MateKind::Coincident => w.push_str("MateKind::Coincident"),
        MateKind::Concentric => w.push_str("MateKind::Concentric"),
        MateKind::Parallel => w.push_str("MateKind::Parallel"),
        MateKind::Perpendicular => w.push_str("MateKind::Perpendicular"),
        MateKind::Distance { value } => {
            w.push_str("MateKind::Distance { value: ");
            w.push_field(
                *value,
                record,
                record_index,
                "kind.value",
                "value",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Angle { degrees } => {
            w.push_str("MateKind::Angle { degrees: ");
            w.push_field(
                *degrees,
                record,
                record_index,
                "kind.degrees",
                "degrees",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Revolute { angle } => {
            w.push_str("MateKind::Revolute { angle: ");
            w.push_field(
                *angle,
                record,
                record_index,
                "kind.angle",
                "angle",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Slider { offset } => {
            w.push_str("MateKind::Slider { offset: ");
            w.push_field(
                *offset,
                record,
                record_index,
                "kind.offset",
                "offset",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Fastened { offset, angles } => {
            w.push_str("MateKind::Fastened { offset: [");
            for (idx, val) in offset.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let path = format!("kind.offset[{idx}]");
                w.push_field(*val, record, record_index, &path, &path, bindings);
            }
            w.push_str("], angles: [");
            for (idx, val) in angles.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let path = format!("kind.angles[{idx}]");
                w.push_field(*val, record, record_index, &path, &path, bindings);
            }
            w.push_str("] }");
        }
    }
}

fn emit_unlifted_comment(
    w: &mut SourceWriter,
    indent: &str,
    record_index: usize,
    record: &Record,
    reason: String,
    entity_ids: &[String],
) {
    let line = w.current_line();
    let compact = serde_json::to_string(&record.params).unwrap_or_else(|_| "{}".to_owned());
    w.push_line(&format!(
        "{indent}// unlifted: {} {} {}",
        record.id, record.command, compact
    ));
    w.record_line_range(line, line, record_index, &record.id, entity_ids);
    w.unlifted.push(UnliftedRecord {
        record_index,
        record_id: record.id.clone(),
        command: record.command.clone(),
        reason,
    });
}

fn reason_owned(record: &Record, reason: &str) -> String {
    if reason.is_empty() {
        reason_for_unlifted(record)
    } else {
        reason.to_owned()
    }
}

fn reason_for_unlifted(record: &Record) -> String {
    format!(
        "`{}` is a shell/session command without a typed `cadio-design` builder",
        record.command
    )
}

fn strip_part_prefix<'a>(part_name: &str, id: &'a str) -> &'a str {
    id.strip_prefix(part_name)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(id)
}

fn unique_feature_id(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn collect_entity_ids(record: &Record) -> Vec<String> {
    let mut ids = Vec::new();
    let mut push = |id: &str| {
        if !id.is_empty() && !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_owned());
        }
    };
    push(&record.id);
    for values in record.resolved.values() {
        for value in values {
            push(value);
        }
    }
    for key in ["id", "a", "b", "definition", "profile", "on"] {
        if let Some(id) = record.params.get(key).and_then(serde_json::Value::as_str) {
            push(id);
        }
    }
    if let Some(sections) = record
        .params
        .get("sections")
        .and_then(serde_json::Value::as_array)
    {
        for section in sections {
            if let Some(feature) = section.get("feature").and_then(serde_json::Value::as_str) {
                push(feature);
            }
        }
    }
    for role in ["parent", "child"] {
        if let Some(entity) = record
            .params
            .get(role)
            .and_then(|v| v.get("entity"))
            .and_then(serde_json::Value::as_str)
        {
            push(entity);
        }
    }
    ids
}

fn build_manifest(
    document: &Document,
    part_entries: &[String],
    assembly_entries: &[String],
    assembly_only: bool,
) -> String {
    let mut entries: Vec<String> = if assembly_only {
        Vec::new()
    } else {
        part_entries.iter().map(|e| rust_str(e)).collect()
    };
    for asm in assembly_entries {
        entries.push(rust_str(asm));
    }
    if entries.is_empty() {
        entries.push("\"part\"".to_owned());
    }
    format!(
        "[project]\n\
         name   = {}\n\
         units  = {}\n\
         kernel = \"{}\"\n\
         \n\
         [design]\n\
         crate  = \".\"\n\
         entry  = [{}]\n\
         \n\
         [check]\n\
         tolerance = \"1e-6\"\n\
         fail_on   = [\"rule_fail\", \"unallowed_refusal\"]\n\
         \n\
         [export]\n\
         dir = \"out\"\n",
        rust_str(document.id.as_str()),
        rust_str(document.units.as_str()),
        env!("CARGO_PKG_VERSION"),
        entries.join(", ")
    )
}

fn build_design_bin(part_fns: &[String], assembly_fns: &[String]) -> String {
    let parts_vec = part_fns
        .iter()
        .map(|name| format!("__PACKAGE__::{name}()"))
        .collect::<Vec<_>>()
        .join(", ");
    let assemblies_vec = assembly_fns
        .iter()
        .map(|name| format!("__PACKAGE__::{name}().expect(\"valid assembly\")"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"//! The builder binary: `cargo run --bin design -- emit | check`.

use std::collections::BTreeMap;

use cadio_design::{{Context, Manifest, emit_with_assemblies, rules::check}};

fn main() {{
    let verb = std::env::args().nth(1).unwrap_or_else(|| "emit".to_owned());
    let manifest = Manifest::parse(
        &std::fs::read_to_string("Cadio.toml").expect("a project file named Cadio.toml"),
    )
    .expect("a readable project file");

    let parts = vec![{parts_vec}];
    let assemblies = vec![{assemblies_vec}];
    let document = emit_with_assemblies(&parts, &assemblies, &manifest);
    match verb.as_str() {{
        "emit" => print!("{{}}", document.to_text()),
        "check" => {{
            let cache = cadio_design::Cache::default_location();
            let mut bodies = BTreeMap::new();
            let mut refusals = Vec::new();
            let (mut rebuilt, mut reused) = (0, 0);
            for part in &parts {{
                match part.body_with(cache.as_ref()) {{
                    Ok(build) => {{
                        rebuilt += build.rebuilt;
                        reused += build.reused;
                        bodies.insert(part.name().to_owned(), build.body);
                    }}
                    Err(refusal) => refusals.push(refusal),
                }}
            }}
            eprintln!("built {{rebuilt}} of {{}} features", rebuilt + reused);
            let context = Context::from_manifest(&manifest);
            let report = check(&parts, &bodies, &refusals, &context);
            print!("{{}}", report.text());
            std::process::exit(report.exit_with(&manifest.fail_on).code());
        }}
        other => {{
            eprintln!("usage: design emit|check, not `{{other}}`");
            std::process::exit(2);
        }}
    }}
}}
"#
    )
}

fn fmt_f64(value: f64) -> String {
    let clean = if value == 0.0 { 0.0 } else { value };
    let text = format!("{clean:.4}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.contains('.') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}.0")
    }
}

fn rust_str(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

fn format_fillet_radius_law(law: &FilletRadiusLaw) -> String {
    match law {
        FilletRadiusLaw::Linear { r0, r1 } => {
            format!(
                "FilletRadiusLaw::Linear {{ r0: {}, r1: {} }}",
                fmt_f64(*r0),
                fmt_f64(*r1)
            )
        }
        FilletRadiusLaw::Smooth { r0, r1 } => {
            format!(
                "FilletRadiusLaw::Smooth {{ r0: {}, r1: {} }}",
                fmt_f64(*r0),
                fmt_f64(*r1)
            )
        }
        FilletRadiusLaw::Table { samples } => {
            let items = samples
                .iter()
                .map(|(s, r)| format!("({}, {})", fmt_f64(*s), fmt_f64(*r)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("FilletRadiusLaw::Table {{ samples: vec![{items}] }}")
        }
    }
}

fn format_partition_keep_mode(keep: &PartitionKeepMode) -> String {
    match keep {
        PartitionKeepMode::AllVolumes => "PartitionKeepMode::AllVolumes".to_owned(),
        PartitionKeepMode::OnlyVolumes => "PartitionKeepMode::OnlyVolumes".to_owned(),
        PartitionKeepMode::Sheets => "PartitionKeepMode::Sheets".to_owned(),
        PartitionKeepMode::Wires => "PartitionKeepMode::Wires".to_owned(),
        PartitionKeepMode::KeepOrigins { indices } => {
            let items = indices
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("PartitionKeepMode::KeepOrigins {{ indices: vec![{items}] }}")
        }
        PartitionKeepMode::ExcludeOrigins { indices } => {
            let items = indices
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("PartitionKeepMode::ExcludeOrigins {{ indices: vec![{items}] }}")
        }
    }
}

fn opt_str_ref(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("Some({})", rust_str(text)),
        None => "None".to_owned(),
    }
}

fn sanitize_package(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert_str(0, "p_");
    }
    out
}

fn sanitize_ident(raw: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    let mut ident = if trimmed.is_empty() {
        fallback.to_owned()
    } else if trimmed.as_bytes()[0].is_ascii_digit() {
        format!("_{trimmed}")
    } else {
        trimmed
    };
    if matches!(
        ident.as_str(),
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    ) {
        ident.push_str("_part");
    }
    ident
}

fn unique_ident(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

struct LiftContext<'a> {
    bindings_by_record: BTreeMap<&'a str, BTreeMap<&'a str, &'a str>>,
}

impl<'a> LiftContext<'a> {
    fn new(document: &'a Document) -> Self {
        let mut bindings_by_record: BTreeMap<&'a str, BTreeMap<&'a str, &'a str>> = BTreeMap::new();
        for (target, expr) in &document.bindings {
            if let Some((record_id, field_path)) = cadio_model::parse_binding_target(target) {
                bindings_by_record
                    .entry(record_id)
                    .or_default()
                    .insert(field_path, expr.as_str());
            }
        }
        Self { bindings_by_record }
    }

    fn get(&self, record_id: &str, field_path: &str) -> Option<&'a str> {
        self.bindings_by_record
            .get(record_id)
            .and_then(|fields| fields.get(field_path).copied())
    }

    fn has(&self, record_id: &str, field_path: &str) -> bool {
        self.get(record_id, field_path).is_some()
    }
}

fn topological_param_order(params: &BTreeMap<String, String>) -> Vec<&str> {
    if params.is_empty() {
        return Vec::new();
    }
    let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, expr) in params {
        let deps: Vec<&str> = cadio_model::referenced_identifiers(expr)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|dep| {
                params
                    .get_key_value(dep.as_str())
                    .map(|(k, _)| k.as_str())
                    .filter(|&k| k != name.as_str())
            })
            .collect();
        in_degree.insert(name.as_str(), deps.len());
        for dep in deps {
            dependents.entry(dep).or_default().push(name.as_str());
        }
    }

    let mut ready: BTreeSet<&str> = in_degree
        .iter()
        .filter_map(|(&name, &deg)| (deg == 0).then_some(name))
        .collect();
    let mut order = Vec::with_capacity(params.len());
    let mut emitted = BTreeSet::new();
    while let Some(&next) = ready.iter().next() {
        ready.remove(next);
        if !emitted.insert(next) {
            continue;
        }
        order.push(next);
        if let Some(children) = dependents.get(next) {
            for &child in children {
                if let Some(deg) = in_degree.get_mut(child) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(child);
                    }
                }
            }
        }
    }
    for name in params.keys() {
        if emitted.insert(name.as_str()) {
            order.push(name.as_str());
        }
    }
    order
}

fn part_record_ids<'a>(items: &[(usize, &'a Record, String)]) -> BTreeSet<&'a str> {
    items.iter().map(|(_, r, _)| r.id.as_str()).collect()
}

fn referenced_params_for_records<'a>(
    document: &'a Document,
    record_ids: &BTreeSet<&str>,
) -> BTreeSet<&'a str> {
    let mut needed = BTreeSet::new();
    let mut queue: Vec<&'a str> = Vec::new();
    for (target, expr) in &document.bindings {
        if let Some((rec_id, _)) = cadio_model::parse_binding_target(target)
            && record_ids.contains(rec_id)
        {
            for ident in cadio_model::referenced_identifiers(expr).unwrap_or_default() {
                if let Some((key, _)) = document.parameters.get_key_value(ident.as_str())
                    && needed.insert(key.as_str())
                {
                    queue.push(key.as_str());
                }
            }
        }
    }
    while let Some(param) = queue.pop() {
        if let Some(expr) = document.parameters.get(param) {
            for ident in cadio_model::referenced_identifiers(expr).unwrap_or_default() {
                if let Some((key, _)) = document.parameters.get_key_value(ident.as_str())
                    && needed.insert(key.as_str())
                {
                    queue.push(key.as_str());
                }
            }
        }
    }
    needed
}

fn partition_parameters<'a>(
    document: &'a Document,
    param_order: &[&'a str],
    part_order: &[String],
    part_records: &'a BTreeMap<String, Vec<(usize, &'a Record, String)>>,
    assembly_records: &[(usize, &'a Record)],
) -> (BTreeMap<&'a str, Vec<&'a str>>, Vec<&'a str>) {
    let mut by_part: BTreeMap<&'a str, Vec<&'a str>> = BTreeMap::new();
    if param_order.is_empty() {
        return (by_part, Vec::new());
    }
    if part_order.len() == 1 && assembly_records.is_empty() {
        if let Some(part_name) = part_order.first()
            && let Some((key, _)) = part_records.get_key_value(part_name)
        {
            by_part.insert(key.as_str(), param_order.to_vec());
        }
        return (by_part, Vec::new());
    }

    let mut claimed: BTreeSet<&'a str> = BTreeSet::new();
    for part_name in part_order {
        let Some((key, items)) = part_records.get_key_value(part_name) else {
            continue;
        };
        let ids = part_record_ids(items);
        let needed = referenced_params_for_records(document, &ids);
        let ordered: Vec<&'a str> = param_order
            .iter()
            .copied()
            .filter(|name| needed.contains(name))
            .collect();
        claimed.extend(ordered.iter().copied());
        by_part.insert(key.as_str(), ordered);
    }

    let asm_ids: BTreeSet<&str> = assembly_records
        .iter()
        .map(|(_, r)| r.id.as_str())
        .collect();
    let asm_needed = referenced_params_for_records(document, &asm_ids);
    let asm_params: Vec<&'a str> = param_order
        .iter()
        .copied()
        .filter(|name| asm_needed.contains(name))
        .collect();
    claimed.extend(asm_params.iter().copied());

    if claimed.len() < param_order.len()
        && let Some(first_part) = part_order.first()
        && let Some((key, _)) = part_records.get_key_value(first_part)
    {
        let merged: Vec<&'a str> = param_order
            .iter()
            .copied()
            .filter(|name| {
                !claimed.contains(name)
                    || by_part
                        .get(key.as_str())
                        .is_some_and(|list| list.contains(name))
            })
            .collect();
        by_part.insert(key.as_str(), merged);
    }

    (by_part, asm_params)
}

fn has_unused_params(document: &Document, let_names: &[&str], record_ids: &BTreeSet<&str>) -> bool {
    if let_names.is_empty() {
        return false;
    }
    let mut used = BTreeSet::new();
    for (target, expr) in &document.bindings {
        if let Some((rec_id, _)) = cadio_model::parse_binding_target(target)
            && record_ids.contains(rec_id)
        {
            for ident in cadio_model::referenced_identifiers(expr).unwrap_or_default() {
                used.insert(ident);
            }
        }
    }
    for &name in let_names {
        if let Some(expr) = document.parameters.get(name) {
            for ident in cadio_model::referenced_identifiers(expr).unwrap_or_default() {
                used.insert(ident);
            }
        }
    }
    let_names.iter().any(|&name| !used.contains(name))
}

fn emit_param_decls(
    w: &mut SourceWriter,
    params: &BTreeMap<String, String>,
    ordered_names: &[&str],
) {
    for &name in ordered_names {
        let Some(expr) = params.get(name) else {
            continue;
        };
        w.push_str(&format!("    let {name}: f64 = "));
        if let Some(value) = parse_single_float_literal(expr) {
            w.push_param_num(value, name);
        } else {
            w.push_str(&format_rust_expr(expr));
        }
        w.push_line(";");
    }
}

fn parse_single_float_literal(expr: &str) -> Option<f64> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rest = trimmed.strip_prefix('-').unwrap_or(trimmed);
    let first = *rest.as_bytes().first()?;
    if !first.is_ascii_digit() && first != b'.' {
        return None;
    }
    if !rest
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
    {
        return None;
    }
    let value: f64 = trimmed.parse().ok()?;
    if value.is_finite() {
        Some(if value == 0.0 { 0.0 } else { value })
    } else {
        None
    }
}

fn fmt_param_f64(value: f64) -> String {
    let rounded = fmt_f64(value);
    if let Ok(parsed) = rounded.parse::<f64>()
        && (parsed - value).abs() < 1e-12
    {
        return rounded;
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    let text = format!("{clean}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

fn format_rust_expr(expr: &str) -> String {
    let Ok(tokens) = lex_expr(expr) else {
        return expr.trim().to_owned();
    };
    let mut parser = ExprPrinterParser { tokens, cursor: 0 };
    let Ok(ast) = parser.parse_additive() else {
        return expr.trim().to_owned();
    };
    if !matches!(parser.peek(), ExprToken::Eof) {
        return expr.trim().to_owned();
    }
    render_rust_expr(&ast, 0)
}

#[derive(Clone, Debug)]
enum ExprToken {
    Number(String),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
    Eof,
}

fn format_num_token(raw: &str) -> String {
    if !raw.contains('.') && !raw.contains('e') && !raw.contains('E') {
        return format!("{raw}.0");
    }
    let mut out = raw.to_owned();
    if out.starts_with('.') {
        out.insert(0, '0');
    }
    if out.ends_with('.') {
        out.push('0');
    }
    if let Some(pos) = out.find(".e").or_else(|| out.find(".E")) {
        out.insert(pos + 1, '0');
    }
    out
}

fn lex_expr(input: &str) -> Result<Vec<ExprToken>, ()> {
    let bytes = input.as_bytes();
    let mut pos = 0;
    let mut tokens = Vec::new();
    while pos < bytes.len() {
        let ch = input[pos..].chars().next().ok_or(())?;
        if ch.is_whitespace() {
            pos += ch.len_utf8();
            continue;
        }
        let start = pos;
        match ch {
            '+' => {
                tokens.push(ExprToken::Plus);
                pos += 1;
            }
            '-' => {
                tokens.push(ExprToken::Minus);
                pos += 1;
            }
            '*' => {
                tokens.push(ExprToken::Star);
                pos += 1;
            }
            '/' => {
                tokens.push(ExprToken::Slash);
                pos += 1;
            }
            '(' => {
                tokens.push(ExprToken::LParen);
                pos += 1;
            }
            ')' => {
                tokens.push(ExprToken::RParen);
                pos += 1;
            }
            ',' => {
                tokens.push(ExprToken::Comma);
                pos += 1;
            }
            c if c.is_ascii_digit() || c == '.' => {
                while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                    pos += 1;
                }
                if pos < bytes.len() && bytes[pos] == b'.' {
                    pos += 1;
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                        pos += 1;
                    }
                }
                if pos < bytes.len() && (bytes[pos] == b'e' || bytes[pos] == b'E') {
                    pos += 1;
                    if pos < bytes.len() && (bytes[pos] == b'+' || bytes[pos] == b'-') {
                        pos += 1;
                    }
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                        pos += 1;
                    }
                }
                tokens.push(ExprToken::Number(format_num_token(&input[start..pos])));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                pos += 1;
                while pos < bytes.len()
                    && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_')
                {
                    pos += 1;
                }
                tokens.push(ExprToken::Ident(input[start..pos].to_owned()));
            }
            _ => return Err(()),
        }
    }
    tokens.push(ExprToken::Eof);
    Ok(tokens)
}

#[derive(Clone, Debug)]
enum RustExpr {
    Number(String),
    Ident(String),
    Neg(Box<RustExpr>),
    Group(Box<RustExpr>),
    Binary {
        op: char,
        left: Box<RustExpr>,
        right: Box<RustExpr>,
    },
    Call {
        name: String,
        args: Vec<RustExpr>,
    },
}

struct ExprPrinterParser {
    tokens: Vec<ExprToken>,
    cursor: usize,
}

impl ExprPrinterParser {
    fn peek(&self) -> &ExprToken {
        &self.tokens[self.cursor]
    }

    fn advance(&mut self) -> ExprToken {
        let tok = self.tokens[self.cursor].clone();
        if self.cursor + 1 < self.tokens.len() {
            self.cursor += 1;
        }
        tok
    }

    fn parse_additive(&mut self) -> Result<RustExpr, ()> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek() {
                ExprToken::Plus => '+',
                ExprToken::Minus => '-',
                _ => break,
            };
            self.advance();
            let right = self.parse_multiplicative()?;
            left = RustExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<RustExpr, ()> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                ExprToken::Star => '*',
                ExprToken::Slash => '/',
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            left = RustExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<RustExpr, ()> {
        match self.peek() {
            ExprToken::Plus => {
                self.advance();
                self.parse_unary()
            }
            ExprToken::Minus => {
                self.advance();
                Ok(RustExpr::Neg(Box::new(self.parse_unary()?)))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<RustExpr, ()> {
        match self.advance() {
            ExprToken::Number(lit) => Ok(RustExpr::Number(lit)),
            ExprToken::Ident(name) => {
                if matches!(self.peek(), ExprToken::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), ExprToken::RParen) {
                        loop {
                            args.push(self.parse_additive()?);
                            match self.peek() {
                                ExprToken::Comma => {
                                    self.advance();
                                }
                                ExprToken::RParen => break,
                                _ => return Err(()),
                            }
                        }
                    }
                    self.advance();
                    Ok(RustExpr::Call { name, args })
                } else {
                    Ok(RustExpr::Ident(name))
                }
            }
            ExprToken::LParen => {
                let inner = self.parse_additive()?;
                if !matches!(self.peek(), ExprToken::RParen) {
                    return Err(());
                }
                self.advance();
                Ok(RustExpr::Group(Box::new(inner)))
            }
            _ => Err(()),
        }
    }
}

fn render_rust_expr(expr: &RustExpr, parent_prec: u8) -> String {
    match expr {
        RustExpr::Number(lit) => lit.clone(),
        RustExpr::Ident(name) => {
            if name == "pi" || name == "PI" {
                "std::f64::consts::PI".to_owned()
            } else {
                name.clone()
            }
        }
        RustExpr::Group(inner) => format!("({})", render_rust_expr(inner, 0)),
        RustExpr::Neg(inner) => match inner.as_ref() {
            RustExpr::Number(_) | RustExpr::Ident(_) | RustExpr::Call { .. } => {
                format!("-{}", render_rust_expr(inner, 3))
            }
            _ => format!("-({})", render_rust_expr(inner, 0)),
        },
        RustExpr::Binary { op, left, right } => {
            let prec = match op {
                '+' | '-' => 1,
                '*' | '/' => 2,
                _ => 0,
            };
            let lhs = render_rust_expr(left, prec);
            let rhs_prec = if *op == '-' || *op == '/' {
                prec + 1
            } else {
                prec
            };
            let rhs = render_rust_expr(right, rhs_prec);
            let joined = format!("{lhs} {op} {rhs}");
            if prec < parent_prec {
                format!("({joined})")
            } else {
                joined
            }
        }
        RustExpr::Call { name, args } => {
            let fn_name = match name.as_str() {
                "to_rad" => "f64::to_radians".to_owned(),
                "to_deg" => "f64::to_degrees".to_owned(),
                "pow" => "f64::powf".to_owned(),
                "abs" | "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "floor"
                | "ceil" | "round" | "min" | "max" | "atan2" => format!("f64::{name}"),
                _ => name.clone(),
            };
            let rendered_args: Vec<String> =
                args.iter().map(|arg| render_rust_expr(arg, 0)).collect();
            format!("{fn_name}({})", rendered_args.join(", "))
        }
    }
}
