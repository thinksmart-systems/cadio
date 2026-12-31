//! Lift a `# cadio-document` Document Program into typed `cadio-design` Rust source.
//!
//! Lowering turns `cadio-design` Rust code into `.cadio` records (`emit` / `emit_with_assemblies`).
//! This module provides the reverse projection so any document (including GUI-authored or
//! `.cadio`-opened parts) can be inspected, navigated, scrubbed, or scaffolded as a standalone
//! `Cadio.toml` Rust project. Shell-only commands outside the typed `cadio-design` vocabulary are
//! never dropped silently: every unlifted record is returned in `unlifted` and annotated inline.

use std::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "std-fs")]
use std::io;
#[cfg(feature = "std-fs")]
use std::path::{Path, PathBuf};

use cadio_model::commands::{
    BOOLEAN, BlendContinuityMode, BooleanParams, CHAMFER, CREATE_BODY, CREATE_PROFILE, CUT,
    ChamferParams, CreateBodyParams, CreateProfileParams, CutBodiesParams, DATUM_AXIS, DATUM_PLANE,
    DEFEATURE, DELETE_FACES, DIMENSION, DRAFT, DatumAxisParams, DatumPlaneParams, DefeatureMode,
    DefeatureParams, DeleteFacesParams, DimensionParams, DirectionRef, FILLET, FILLET_FACE_TO_FACE,
    FILLET_VARIABLE, FILLET_VERTEX_SETBACK, FIT, FilletFaceToFaceParams, FilletParams,
    FilletRadiusLaw, FilletVariableParams, FilletVertexSetbackParams, FitParams, HEAL, HealParams,
    LOFT, LoftParams, MATE, MIRROR, MOVE_FACES, MateParams, MirrorParams, MoveFacesParams,
    OCCURRENCE, OFFSET_FACES, OccurrenceParams, OffsetFacesParams, PARTITION, PATTERN_CIRCULAR,
    PATTERN_LINEAR, PartitionKeepMode, PartitionParams, PatternCircularParams, PatternLinearParams,
    PlaneRef, REPLACE_FACE, ReplaceFaceParams, ReplaceSurface, SHELL, SWEEP, SweepCurve, SweepLaw,
    SweepParams, SweepPath, VertexEdgeSetbackParam, boolean_word,
};
use cadio_model::{Document, MateKind, Record, Sense, TopologyAnchor};

use crate::part::{
    CREATE_COIL_SPRING, CREATE_CYLINDER, CREATE_SLOT, CUT_HOLE, CutHoleParams, CylinderParams,
    PLACE, PlaceParams, REVOLVE, RevolveParams, SET_CONSTRAINTS, SET_HIDDEN, SetConstraintsParams,
    SetHiddenParams, SlotParams, TORUS, TorusParams,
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
    #[cfg(feature = "std-fs")]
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
        let cargo_toml = crate::manifest::project_cargo_manifest(&package, crates_root);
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
    sketch3d: bool,
    mold: bool,
    routing: bool,
    pmi_datum: bool,
    pmi_fcf: bool,
    pmi_standard: bool,
    cam_dsl: bool,
    cam_indexed: bool,
    axis3d: bool,
    profile: bool,
    weldment: bool,
    joint_kind: bool,
    weld_callout: bool,
    plane: bool,
    arc_target: bool,
    placement: bool,
    mm: bool,
    assembly: bool,
    mate: bool,
    cam_profile: bool,
    cam_segment: bool,
    loft_section: bool,
    sweep_options: bool,
    sweep_law: bool,
    sweep_curve: bool,
    vertex_edge_setback_param: bool,
    plane_ref: bool,
    direction_ref: bool,
    explicit_plane: bool,
    sense: bool,
    selectors: bool,
    surfacing_subd: bool,
    surfacing_curve: bool,
    surfacing_surface: bool,
    surfacing_match_ref: bool,
    surfacing_enums: bool,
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

    let local = identity::local_sources(document);
    for (index, record) in document.program.iter().enumerate() {
        if identity::is_assembly_record(record, &local) {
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

    let mut bindings = LiftContext::new(document);
    let param_order = topological_param_order(&document.parameters);
    let part_params = partition_parameters(
        document,
        &param_order,
        &part_order,
        &part_records,
        &assembly_records,
    );

    let mut chosen_ids_by_part: BTreeMap<String, BTreeMap<usize, String>> = BTreeMap::new();
    for part_name in &part_order {
        let items = part_records
            .get(part_name)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        chosen_ids_by_part.insert(part_name.clone(), bindings.choose_ids(part_name, items));
    }
    if !assembly_records.is_empty()
        && !assembly_records
            .iter()
            .any(|(_, r)| r.params.get("assembly_path").is_some())
    {
        bindings.flat_assembly_bind = Some(bindings.bind_placements("assembly", &assembly_records));
    }

    let mut body = SourceWriter::default();
    let mut used_fn_names = BTreeSet::new();
    let mut part_fn_names = Vec::new();
    let mut part_entries = Vec::new();

    for (part_index, part_name) in part_order.iter().enumerate() {
        let fn_name = unique_ident(&sanitize_ident(part_name, "part"), &mut used_fn_names);
        part_fn_names.push(fn_name.clone());
        part_entries.push(part_name.clone());

        let items = part_records
            .get(part_name)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if sketch3d::is_weldment_group(items) {
            sketch3d::emit_weldment_fn(
                &mut body,
                &mut imports,
                document,
                part_name,
                &fn_name,
                items,
            );
            continue;
        }
        let chosen_ids = chosen_ids_by_part.remove(part_name).unwrap_or_default();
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
        body.push_line("");
        if !items.is_empty() {
            emit_part_body(
                &mut body,
                &mut imports,
                &mut bindings,
                part_name,
                items,
                &chosen_ids,
            );
        }
        mounts::emit_entity_materials(
            &mut body,
            document,
            &bindings,
            part_name,
            part_index,
            &part_order,
        );
        body.push_line("}");
    }

    let (assembly_fn_names, assembly_entries) = mounts::emit(
        &mut body,
        &mut imports,
        &mut bindings,
        &assembly_records,
        document,
        &param_order,
        &mut used_fn_names,
    );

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
    if imports.axis3d {
        design_imports.push("Axis3D");
    }
    if imports.cam_profile {
        design_imports.push("CamProfile");
    }
    if imports.cam_segment {
        design_imports.push("CamSegment");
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
    if imports.mold {
        design_imports.push("Mold");
        design_imports.push("ShrinkageSpec");
    }
    design_imports.push("Part");
    if imports.routing {
        design_imports.push("PipeRoute");
        design_imports.push("RoutingFitting");
        design_imports.push("WireHarness");
        design_imports.push("WireSpec");
    }
    if imports.placement {
        design_imports.push("Placement");
    }
    if imports.plane {
        design_imports.push("Plane");
    }
    if imports.plane_ref {
        design_imports.push("PlaneRef");
    }
    if imports.profile {
        design_imports.push("Profile");
    }
    if imports.sketch {
        design_imports.push("Sketch");
    }
    if imports.sketch3d {
        design_imports.push("Sketch3D");
        design_imports.push("Sketch3DRef");
    }
    if imports.pmi_datum {
        design_imports.push("Datum");
    }
    if imports.pmi_fcf {
        design_imports.push("Fcf");
    }
    if imports.pmi_standard {
        design_imports.push("PmiStandard");
    }
    if imports.cam_dsl {
        design_imports.push("CamSetup");
        design_imports.push("ToolSpec");
    }
    if imports.cam_indexed {
        design_imports.push("CamWorkPlane");
        design_imports.push("RotaryConvention");
    }
    if imports.joint_kind {
        design_imports.push("JointKind");
    }
    if imports.weldment {
        design_imports.push("Weldment");
    }
    if imports.weld_callout {
        design_imports.push("WeldCallout");
        design_imports.push("WeldKind");
        design_imports.push("WeldStandard");
    }
    if imports.sweep_curve {
        design_imports.push("SweepCurve");
    }
    if imports.sweep_law {
        design_imports.push("SweepLaw");
    }
    if imports.sweep_options {
        design_imports.push("SweepOptions");
    }
    if imports.vertex_edge_setback_param {
        design_imports.push("VertexEdgeSetbackParam");
    }
    if imports.mate {
        design_imports.push("TopologyAnchor");
    }
    if imports.mm {
        design_imports.push("mm");
    }
    if imports.selectors {
        design_imports.push("Axis");
        design_imports.push("SurfaceKindFilter");
        design_imports.push("edges");
        design_imports.push("faces");
    }
    if imports.surfacing_subd {
        design_imports.push("SubdCageBuilder");
    }
    if imports.surfacing_curve {
        design_imports.push("NurbsCurveBuilder");
    }
    if imports.surfacing_surface {
        design_imports.push("NurbsSurfaceBuilder");
    }
    if imports.surfacing_match_ref {
        design_imports.push("MatchReferenceBuilder");
    }
    if imports.surfacing_enums {
        design_imports.push("FairingBoundaryConstraint");
        design_imports.push("SurfaceBoundarySide");
        design_imports.push("SurfaceContinuityOrder");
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

    let manifest = project::build_manifest(
        document,
        &part_entries,
        &assembly_entries,
        has_assembly && part_entries.is_empty(),
    );
    let design_bin = project::build_design_bin(&part_fn_names, &assembly_fn_names);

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

mod assembly_advanced;
mod cam;
mod emit_helpers;
mod expr;
mod features;
mod features_advanced;
mod identity;
mod mounts;
mod outline;
mod pattern;
mod pmi;
mod project;
mod selectors;
mod sketch3d;
mod surfacing;
mod verticals;

use emit_helpers::*;
use expr::*;
use features::emit_part_feature;
use identity::collect_entity_ids;

fn emit_part_body(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &mut LiftContext<'_>,
    part_name: &str,
    items: &[(usize, &Record, String)],
    chosen_ids: &BTreeMap<usize, String>,
) {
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

    let (grouped_sketch3d, consumed_sketch3d) =
        sketch3d::group_sketch3d_records(part_name, items, chosen_ids);

    let mut last_created_id: Option<String> = None;
    let mut known_datums: BTreeSet<String> = BTreeSet::new();
    let mut deferred_unlifted: Vec<(usize, &Record, String, Vec<String>)> = Vec::new();
    let mut emitted: BTreeSet<String> = BTreeSet::new();

    for &(record_index, record, _) in items {
        if consumed_constraints.contains(&record_index) || consumed_sketch3d.contains(&record_index)
        {
            continue;
        }
        let feature_id = chosen_ids
            .get(&record_index)
            .map(String::as_str)
            .unwrap_or(record.id.as_str());
        let entity_ids = collect_entity_ids(record);
        let paired = paired_constraints.get(&record_index);

        let emit_result = if record.command == cadio_model::commands::CREATE_SKETCH_3D {
            sketch3d::emit_sketch3d_feature(
                w,
                imports,
                record_index,
                record,
                feature_id,
                &entity_ids,
                grouped_sketch3d.get(&record_index),
            )
            .map(|created| (created, Vec::new()))
        } else if verticals::is_vertical_command(&record.command) {
            verticals::emit_vertical_feature(
                w,
                imports,
                part_name,
                record_index,
                record,
                feature_id,
                &entity_ids,
                &emitted,
            )
        } else if surfacing::is_surfacing_command(&record.command) {
            surfacing::emit_surfacing_feature(
                w,
                imports,
                bindings,
                part_name,
                record_index,
                record,
                feature_id,
                &entity_ids,
            )
            .map(|created| (created, Vec::new()))
        } else if matches!(
            record.command.as_str(),
            cadio_model::commands::ADD_DATUM_FEATURE | cadio_model::commands::ADD_FCF
        ) {
            pmi::emit_pmi_feature(
                w,
                imports,
                bindings,
                part_name,
                record_index,
                record,
                feature_id,
                &entity_ids,
            )
            .map(|created| (created, Vec::new()))
        } else if record.command == cadio_model::commands::GENERATE_TOOLPATH {
            cam::emit_cam_feature(
                w,
                imports,
                part_name,
                record_index,
                record,
                feature_id,
                &entity_ids,
            )
            .map(|created| (created, Vec::new()))
        } else {
            emit_part_feature(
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
                &emitted,
            )
            .map(|created| (created, Vec::new()))
        };
        match emit_result {
            Ok((created_target, extra_emitted)) => {
                if let Some(previous) = record.resolved.get("beside").and_then(|ids| ids.first()) {
                    let local = strip_part_prefix(part_name, previous);
                    w.push_line(&format!(
                        "        .beside({}).expect(\"neighbouring body\")",
                        rust_str(local)
                    ));
                }
                if record.command != cadio_model::commands::MOLD_SPLIT {
                    emitted.insert(feature_id.to_owned());
                }
                emitted.extend(extra_emitted);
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
                if !emitted.is_empty() {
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

    if let Some(id) = last_created_id {
        bindings
            .final_parts
            .insert(format!("{part_name}/{id}"), part_name.to_owned());
    }
    for (record_index, record, reason, entity_ids) in deferred_unlifted {
        emit_unlifted_comment(
            w,
            if !emitted.is_empty() {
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
