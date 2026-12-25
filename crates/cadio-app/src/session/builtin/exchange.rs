use super::*;

/// Writing a body out as STL.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportStlParams {
    /// The body to write; absent means the selected one, or the last one.
    #[serde(default)]
    pub id: Option<String>,
    /// Where to write. Absent means the document's own name with an `.stl` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Write the binary form instead of the ASCII one; the same triangles either way.
    #[serde(default)]
    pub binary: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportStlResult {
    /// The file that was written.
    pub path: String,
    /// How many triangles it holds.
    pub triangles: usize,
    /// Which body was written.
    pub id: String,
    /// `ascii` or `binary`.
    pub format: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportStepParams {
    /// The STEP file to read. The body is re-read from it on every rebuild.
    #[schemars(extend("format" = "path"))]
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportStepParams {
    /// A part in local coordinates. Omit to write the evaluated document, including all placed members.
    #[serde(default)]
    pub id: Option<String>,
    /// Where to write. Absent means the document's own name with a `.step` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

/// Writing a body or visible assembly scene out as 3MF.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export3mfParams {
    /// Where to write. Absent means the document's own name with a `.3mf` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Target body or occurrence ID; absent exports all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
}

/// Typed summary returned by `doc.export_3mf`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export3mfResult {
    /// The file that was written.
    pub path: String,
    /// Number of unique mesh objects written to the archive.
    pub objects: usize,
    /// Total triangles across exported mesh objects.
    pub triangles: usize,
    /// Archive size on disk in bytes.
    pub bytes: usize,
}

/// Writing a body or visible assembly scene out as glTF 2.0 (`.glb` or `.gltf`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportGltfParams {
    /// Where to write. Absent means the document's own name with a `.glb` (or `.gltf`) suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Target body or occurrence ID; absent exports all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// Write binary `.glb` when `true` or JSON `.gltf` when `false`. Absent infers `false` from a `.gltf` path extension and defaults to `true`.
    #[serde(default)]
    pub binary: Option<bool>,
}

/// Typed summary returned by `doc.export_gltf`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportGltfResult {
    /// The file that was written.
    pub path: String,
    /// Number of unique mesh objects written to the asset.
    pub objects: usize,
    /// Total triangles across exported mesh objects.
    pub triangles: usize,
    /// Written asset size on disk in bytes.
    pub bytes: usize,
    /// Asset format (`glb` or `gltf`).
    pub format: String,
}

/// Canonical sketch plane name for 2D profile import.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaneName {
    #[default]
    Xy,
    Xz,
    Yz,
}

impl PlaneName {
    fn as_str(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::Xz => "xz",
            Self::Yz => "yz",
        }
    }
}

/// Importing closed 2D contours from DXF or SVG and extruding them into solid bodies.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Import2dParams {
    /// Path to the DXF or SVG file to import.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Distance to extrude against the plane normal; defaults to `5.0`.
    #[serde(default)]
    pub below: Option<f64>,
    /// Distance to extrude along the plane normal; defaults to `5.0`.
    #[serde(default)]
    pub above: Option<f64>,
    /// Canonical sketch plane (`xy`, `xz`, or `yz`); defaults to `xy`.
    #[serde(default)]
    pub plane: Option<PlaneName>,
    /// Optional base name for created body features.
    #[serde(default)]
    pub name: Option<String>,
}

/// Typed summary returned by `doc.import_dxf` and `doc.import_svg`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Import2dResult {
    /// Created feature IDs, one per imported closed `Profile`.
    pub ids: Vec<String>,
    /// Number of closed 2D profiles imported and extruded.
    pub profiles: usize,
    /// Document unit the imported contours were scaled into.
    pub unit: String,
}

/// Feature info enriched with Stage 3 STEP metadata and sewing diagnostics for `doc.import_step`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportStepResult {
    pub id: String,
    pub name: String,
    pub suppressed: bool,
    pub hidden: bool,
    pub size: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edges: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertices: Option<usize>,
    pub placement: Placement,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mass_unavailable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centroid: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia: Option<[[f64; 3]; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<crate::session::sketch_constraints::SketchConstraint>,
    /// Primary `PRODUCT` name declared in the STEP file, when present.
    pub part_name: Option<String>,
    /// Primary CAx-IF `COLOUR_RGB` color `[r, g, b]` in `0.0..=1.0`, when present.
    pub color_rgb: Option<[f64; 3]>,
    /// Whether all shell edges pair into a closed manifold boundary.
    pub closed: bool,
    /// Count of unpaired boundary edges detected without silent healing.
    pub open_edges: usize,
    /// Non-mutating Stage 3 diagnostic warnings.
    pub warnings: Vec<String>,
}

impl ImportStepResult {
    fn of(feature: &crate::session::Feature, report: &cadio_exchange::StepImportReport) -> Self {
        let info = FeatureInfo::of(feature);
        Self {
            id: info.id,
            name: info.name,
            suppressed: info.suppressed,
            hidden: info.hidden,
            size: info.size,
            faces: info.faces,
            edges: info.edges,
            vertices: info.vertices,
            placement: info.placement,
            volume: info.volume,
            mass_unavailable: info.mass_unavailable,
            area: info.area,
            centroid: info.centroid,
            inertia: info.inertia,
            constraints: info.constraints,
            part_name: report.part_name.clone(),
            color_rgb: report.color_rgb,
            closed: report.diagnostic.closed,
            open_edges: report.diagnostic.open_edges,
            warnings: report.diagnostic.warnings.clone(),
        }
    }
}

/// The body an export writes: the one named, else the selected one, else the last one.
pub(super) fn export_body(
    ctx: &CallCtx<'_>,
    named: Option<&str>,
) -> Result<(String, Arc<Body>), CommandError> {
    let id = named
        .map(str::to_owned)
        .or_else(|| ctx.session.selected_feature_id().map(str::to_owned))
        .or_else(|| {
            ctx.session
                .features()
                .iter()
                .rev()
                .find(|feature| !feature.suppressed)
                .map(|feature| feature.id.clone())
        })
        .ok_or_else(|| CommandError::Refused("there is no body to write out".to_owned()))?;
    let feature = ctx
        .session
        .features()
        .iter()
        .find(|feature| feature.id == id)
        .ok_or_else(|| CommandError::Refused(format!("no body `{id}`")))?;
    let body = feature
        .body
        .clone()
        .ok_or_else(|| CommandError::Refused(format!("`{id}` has no body")))?;
    Ok((id, body))
}

/// Where an export writes: the path named, else beside the saved document.
///
/// A file is never written into whatever directory the process happens to be in, so an
/// unsaved document with no path is a refusal rather than a surprise in the working tree.
fn export_path(
    ctx: &CallCtx<'_>,
    named: Option<String>,
    extension: &str,
) -> Result<String, CommandError> {
    match named {
        Some(path) => Ok(path),
        None => {
            let Some(document) = ctx.session.path().map(PathBuf::from) else {
                return Err(CommandError::Refused(
                    "name a path for the file, or save the document first: an export does not \
                     write into the working directory"
                        .to_owned(),
                ));
            };
            Ok(document
                .with_extension(extension)
                .to_string_lossy()
                .into_owned())
        }
    }
}

pub(super) struct ExportTarget {
    pub(super) id: String,
    object_id: String,
    pub(super) body: Arc<Body>,
    pub(super) placement: Placement,
}

/// Resolve either one explicitly named body/occurrence or all visible built bodies in the document.
pub(super) fn resolve_export_targets(
    ctx: &CallCtx<'_>,
    named: Option<&str>,
) -> Result<Vec<ExportTarget>, CommandError> {
    if let Some(id) = named {
        let feature = ctx
            .session
            .features()
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| CommandError::Refused(format!("no body `{id}`")))?;
        if !ctx.session.computed_features().iter().any(|f| f.id == id) {
            return Err(CommandError::Refused(format!("`{id}` is rolled back")));
        }
        if feature.suppressed {
            return Err(CommandError::Refused(format!("`{id}` is suppressed")));
        }
        let body = feature
            .body
            .clone()
            .ok_or_else(|| CommandError::Refused(format!("`{id}` has no body")))?;
        let object_id = feature
            .occurrence()
            .map_or_else(|| feature.id.clone(), |occ| occ.definition);
        return Ok(vec![ExportTarget {
            id: feature.id.clone(),
            object_id,
            body,
            placement: feature.placement,
        }]);
    }

    let targets: Vec<ExportTarget> = ctx
        .session
        .computed_features()
        .iter()
        .filter(|feature| !feature.suppressed && !feature.hidden)
        .filter_map(|feature| {
            let body = feature.body.clone()?;
            let object_id = feature
                .occurrence()
                .map_or_else(|| feature.id.clone(), |occ| occ.definition);
            Some(ExportTarget {
                id: feature.id.clone(),
                object_id,
                body,
                placement: feature.placement,
            })
        })
        .collect();
    if targets.is_empty() {
        return Err(CommandError::Refused(
            "there is no body to write out".to_owned(),
        ));
    }
    Ok(targets)
}

pub(super) fn resolve_export_path(
    ctx: &CallCtx<'_>,
    named: Option<String>,
    extension: &str,
) -> Result<String, CommandError> {
    if let Some(path) = named.as_deref()
        && path.trim().is_empty()
    {
        return Err(CommandError::Refused(
            "name a path for the file: export path cannot be empty".to_owned(),
        ));
    }
    export_path(ctx, named, extension)
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let clamped = c.clamp(0.0, 1.0);
    let s = if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn resolve_export_color_srgb(ctx: &CallCtx<'_>, target: &ExportTarget) -> Option<[u8; 3]> {
    let mat_name = ctx
        .session
        .entity_materials()
        .get(&target.id)
        .or_else(|| ctx.session.entity_materials().get(&target.object_id))
        .map(String::as_str)
        .unwrap_or_else(|| ctx.session.view().material_name());
    crate::gpu::MaterialPreset::parse(mat_name).map(|preset| {
        let (base, _) = preset.studio_uniforms();
        [
            linear_to_srgb_u8(base[0]),
            linear_to_srgb_u8(base[1]),
            linear_to_srgb_u8(base[2]),
        ]
    })
}

struct ClosedExportMesh {
    object_id: String,
    body: Arc<Body>,
    color_srgb: Option<[u8; 3]>,
    mesh: Vec<cadio_kernel::Triangle>,
}

pub(super) struct ClosedExportScene {
    meshes: Vec<ClosedExportMesh>,
    placements: Vec<(usize, String, cadio_model::OccurrencePlacement)>,
    triangles_total: usize,
}

pub(super) fn prepare_closed_export_scene(
    ctx: &CallCtx<'_>,
    id: Option<&str>,
    tol: cadio_model::Tolerance,
) -> Result<ClosedExportScene, CommandError> {
    let targets = resolve_export_targets(ctx, id)?;
    let mut object_indices: std::collections::BTreeMap<(usize, Option<[u8; 3]>), usize> =
        std::collections::BTreeMap::new();
    let mut meshes = Vec::new();
    let mut placements = Vec::with_capacity(targets.len());
    let mut triangles_total = 0usize;

    for target in &targets {
        let color_srgb = resolve_export_color_srgb(ctx, target);
        let key = (Arc::as_ptr(&target.body) as usize, color_srgb);
        let object_index = if let Some(&idx) = object_indices.get(&key) {
            idx
        } else {
            let mesh = {
                let candidate = cadio_kernel::tessellate(&target.body, tol)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                if !candidate.is_empty()
                    && cadio_kernel::is_closed(&candidate)
                    && cadio_kernel::mesh_volume(&candidate) > 0.0
                {
                    candidate
                } else {
                    cadio_kernel::tessellate(&target.body, cadio_model::Tolerance::default())
                        .map_err(|error| CommandError::Refused(error.to_string()))?
                }
            };
            if mesh.is_empty() || !cadio_kernel::is_closed(&mesh) {
                return Err(CommandError::Refused(format!(
                    "`{}` mesh is not closed",
                    target.id
                )));
            }
            let vol = cadio_kernel::mesh_volume(&mesh);
            if !vol.is_finite() || vol <= 0.0 {
                return Err(CommandError::Refused(format!(
                    "`{}` mesh encloses non-positive volume ({vol})",
                    target.id
                )));
            }
            triangles_total += mesh.len();
            let idx = meshes.len();
            object_indices.insert(key, idx);
            meshes.push(ClosedExportMesh {
                object_id: target.object_id.clone(),
                body: target.body.clone(),
                color_srgb,
                mesh,
            });
            idx
        };
        placements.push((
            object_index,
            target.id.clone(),
            target.placement.to_occurrence_placement(),
        ));
    }

    Ok(ClosedExportScene {
        meshes,
        placements,
        triangles_total,
    })
}

fn run_export_3mf(
    ctx: &mut CallCtx<'_>,
    params: Export3mfParams,
) -> Result<Export3mfResult, CommandError> {
    // 0.02 mm manufacturing chordal tolerance (20 microns — 5x finer than SLA and 10x finer than
    // FDM) converted into document units so curved/coped assemblies do not explode into hundreds
    // of thousands of sub-micron triangles while remaining watertight and dimensionally exact.
    let chord_linear = (0.02 / ctx.session.unit().millimetres_per_unit()).clamp(1.0e-6, 0.02);
    let tol = cadio_model::Tolerance::default()
        .with_linear(chord_linear)
        .unwrap_or_default();
    let scene = prepare_closed_export_scene(ctx, params.id.as_deref(), tol)?;
    let path = resolve_export_path(ctx, params.path, "3mf")?;

    let objects: Vec<cadio_exchange::ThreeMfObject<'_>> = scene
        .meshes
        .iter()
        .map(|entry| cadio_exchange::ThreeMfObject {
            id: entry.object_id.clone(),
            body: entry.body.as_ref(),
            color_srgb: entry.color_srgb,
            mesh: Some(entry.mesh.clone()),
        })
        .collect();
    let items: Vec<cadio_exchange::ThreeMfItem> = scene
        .placements
        .iter()
        .map(|(object_index, _, placement)| cadio_exchange::ThreeMfItem {
            object_index: *object_index,
            placement: *placement,
        })
        .collect();

    cadio_exchange::write_3mf(
        std::path::Path::new(&path),
        &objects,
        &items,
        ctx.session.unit(),
        tol,
    )
    .map_err(|error| CommandError::Refused(error.to_string()))?;

    let bytes = std::fs::metadata(&path)
        .map(|meta| meta.len() as usize)
        .map_err(|error| CommandError::Refused(format!("could not stat `{path}`: {error}")))?;

    Ok(Export3mfResult {
        path,
        objects: objects.len(),
        triangles: scene.triangles_total,
        bytes,
    })
}

fn run_export_gltf(
    ctx: &mut CallCtx<'_>,
    params: ExportGltfParams,
) -> Result<ExportGltfResult, CommandError> {
    let is_binary = params.binary.unwrap_or_else(|| {
        !params.path.as_deref().is_some_and(|raw| {
            std::path::Path::new(raw)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gltf"))
        })
    });
    let default_ext = if is_binary { "glb" } else { "gltf" };
    let tol = cadio_model::Tolerance::default();
    let scene = prepare_closed_export_scene(ctx, params.id.as_deref(), tol)?;
    let path = resolve_export_path(ctx, params.path, default_ext)?;

    let meshes: Vec<cadio_exchange::GltfMeshObject> = scene
        .meshes
        .into_iter()
        .map(|entry| cadio_exchange::GltfMeshObject {
            name: entry.object_id,
            triangles: entry.mesh,
            material: 0,
        })
        .collect();
    let nodes: Vec<cadio_exchange::GltfNode> = scene
        .placements
        .into_iter()
        .map(|(mesh, name, placement)| cadio_exchange::GltfNode {
            name,
            mesh,
            placement,
        })
        .collect();
    let materials = [cadio_exchange::GltfMaterial::default()];
    let unit = ctx.session.unit();

    if is_binary {
        cadio_exchange::write_glb(
            std::path::Path::new(&path),
            &meshes,
            &nodes,
            &materials,
            unit,
        )
    } else {
        cadio_exchange::write_gltf(
            std::path::Path::new(&path),
            &meshes,
            &nodes,
            &materials,
            unit,
        )
    }
    .map_err(|error| CommandError::Refused(error.to_string()))?;

    let bytes = std::fs::metadata(&path)
        .map(|meta| meta.len() as usize)
        .map_err(|error| CommandError::Refused(format!("could not stat `{path}`: {error}")))?;

    Ok(ExportGltfResult {
        path,
        objects: meshes.len(),
        triangles: scene.triangles_total,
        bytes,
        format: default_ext.to_owned(),
    })
}

fn run_import_dxf(
    ctx: &mut CallCtx<'_>,
    params: Import2dParams,
) -> Result<Import2dResult, CommandError> {
    run_import_2d(ctx, params, "doc.import_dxf")
}

fn run_import_svg(
    ctx: &mut CallCtx<'_>,
    params: Import2dParams,
) -> Result<Import2dResult, CommandError> {
    run_import_2d(ctx, params, "doc.import_svg")
}

fn run_import_2d(
    ctx: &mut CallCtx<'_>,
    params: Import2dParams,
    command_id: &str,
) -> Result<Import2dResult, CommandError> {
    let ids = ctx
        .session
        .import_2d_profiles(
            command_id,
            &params.path,
            params.below,
            params.above,
            params.plane.map(PlaneName::as_str),
            params.name,
        )
        .map_err(CommandError::Refused)?;
    Ok(Import2dResult {
        profiles: ids.len(),
        ids,
        unit: ctx.session.unit().as_str().to_owned(),
    })
}

pub(super) fn stl(commands: &mut Vec<Command>) {
    commands.push(
        command::<ExportStlParams, ExportStlResult>(
            "doc.export_stl",
            "Write a body out as an STL file",
            "STL",
            Group::Document,
            None,
            |ctx, params| {
                let (id, body) = export_body(ctx, params.id.as_deref())?;
                let triangles = cadio_kernel::tessellate(&body, cadio_model::Tolerance::default())
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                let path = export_path(ctx, params.path.clone(), "stl")?;
                let format = if params.binary { "binary" } else { "ascii" };
                if params.binary {
                    cadio_exchange::write_binary(
                        std::path::Path::new(&path),
                        &triangles,
                        ctx.session.unit().as_str(),
                    )
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                } else {
                    let text =
                        cadio_exchange::write_triangles(&triangles, ctx.session.unit().as_str());
                    std::fs::write(&path, text).map_err(|error| {
                        CommandError::Refused(format!("could not write `{path}`: {error}"))
                    })?;
                }
                Ok(ExportStlResult {
                    path,
                    triangles: triangles.len(),
                    id,
                    format: format.to_owned(),
                })
            },
        )
        .recorded(),
    );
}

pub(super) fn transfer(commands: &mut Vec<Command>) {
    commands.extend([
        command::<ImportStepParams, ImportStepResult>(
            "doc.import_step",
            "Read one STEP part; use doc.import_assembly for placed instances",
            "Import STEP",
            Group::Document,
            None,
            |ctx, params| {
                // The reader's own words travel: an entity it does not know is named, and a
                // file that is not there says which path was missing.
                let (feature, report) = ctx
                    .session
                    .import_step_with_report(&params.path)
                    .map_err(CommandError::Refused)?;
                Ok(ImportStepResult::of(&feature, &report))
            },
        )
        .recorded()
        .off_tile(),
        command::<Import2dParams, Import2dResult>(
            "doc.import_dxf",
            "Import closed 2D contours from a DXF R12 file and extrude them",
            "Import DXF",
            Group::Document,
            None,
            run_import_dxf,
        )
        .recorded()
        .off_tile(),
        command::<Import2dParams, Import2dResult>(
            "doc.import_svg",
            "Import closed 2D contours from an SVG 1.1 file and extrude them",
            "Import SVG",
            Group::Document,
            None,
            run_import_svg,
        )
        .recorded()
        .off_tile(),
        command::<ExportStepParams, step_export::ExportStepResult>(
            "doc.export_step",
            "Write the document assembly or a single part as STEP",
            "STEP",
            Group::Document,
            None,
            step_export::run,
        )
        .recorded(),
        command::<Export3mfParams, Export3mfResult>(
            "doc.export_3mf",
            "Write visible bodies and assembly occurrences out as a 3MF archive",
            "3MF",
            Group::Document,
            None,
            run_export_3mf,
        )
        .recorded(),
        command::<ExportGltfParams, ExportGltfResult>(
            "doc.export_gltf",
            "Write visible bodies and assembly occurrences out as glTF 2.0 (.glb or .gltf)",
            "glTF",
            Group::Document,
            None,
            run_export_gltf,
        )
        .recorded()
        .off_tile(),
    ]);
}
