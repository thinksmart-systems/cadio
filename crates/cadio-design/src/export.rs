//! What a design may export: a checked design's bodies, in the project's unit.
//!
//! Export is reachable from `Checked` and nowhere else. A `Checked` is built from a report the
//! project's own policy passed, so "checks before files" is a property of the type rather than
//! a step someone remembers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cadio_exchange::{
    GltfError, GltfMaterial, GltfMeshObject, GltfNode, ThreeMfItem, ThreeMfObject,
};
use cadio_kernel::Triangle;
use cadio_model::{Body, OccurrencePlacement, Tolerance, Unit};

use crate::design::Finding;
use crate::manifest::{ExportFormat, FailOn};
use crate::part::Part;
use crate::rules::{Report, Status};

/// Why a design could not be exported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportError {
    pub part: String,
    pub reason: String,
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}`: {}", self.part, self.reason)
    }
}

impl std::error::Error for ExportError {}

/// A design whose rules held, with the bodies those rules were answered against.
#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    parts: Vec<(String, Body)>,
    units: Unit,
    project: Option<String>,
    configuration: Option<String>,
}

impl Checked {
    /// A design that may be exported.
    ///
    /// The report and the project's own policy are the gate: a finding the policy gates stops
    /// the export, and the findings come back so a caller can print them. A policy that does not
    /// gate a kind of finding lets that finding through, which is what `fail_on` is for.
    pub fn new(
        parts: &[Part],
        bodies: &BTreeMap<String, Body>,
        report: &Report,
        policy: &[FailOn],
        units: Unit,
    ) -> Result<Self, Vec<Finding>> {
        if report.status_with(policy) == Status::Failed {
            let failing: Vec<Finding> = report
                .findings
                .iter()
                .filter(|finding| finding.outcome != crate::design::Outcome::Ok)
                .cloned()
                .collect();
            return Err(failing);
        }
        Ok(Self {
            parts: parts
                .iter()
                .filter_map(|part| {
                    bodies
                        .get(part.name())
                        .map(|body| (part.name().to_owned(), body.clone()))
                })
                .collect(),
            units,
            project: None,
            configuration: None,
        })
    }

    /// Attach a project name for engineering drawing title blocks.
    pub fn with_project(mut self, project: impl Into<String>) -> Self {
        let project = project.into();
        if !project.trim().is_empty() {
            self.project = Some(project);
        }
        self
    }

    /// Attach a configuration (SKU) name for engineering drawing title blocks.
    pub fn with_configuration(mut self, configuration: impl Into<String>) -> Self {
        let configuration = configuration.into();
        if !configuration.trim().is_empty() {
            self.configuration = Some(configuration);
        }
        self
    }

    /// The parts this design may write.
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().map(|(name, _)| name.as_str())
    }

    /// Write one ASCII STL per part into `dir`, at the mesh tolerance.
    ///
    /// The mesh is the kernel's, so the file's triangles enclose the body the mass properties
    /// measure rather than a display approximation of it. Every mesh is measured *before* any file
    /// is written: a mesh that does not close is not a solid, and a design whose later part is not
    /// one must not leave the parts before it on disk, because a file that looks like a solid and
    /// is not one is worse than no file.
    pub fn export_stl(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_stl(dir)?;
        write_prepared(files)
    }

    /// Write one STEP file per part into `dir`.
    ///
    /// Every part's file is composed before any is written, the same rule the STL keeps: a part
    /// the writer refuses must not leave the parts before it on disk.
    pub fn export_step(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_step(dir)?;
        write_prepared(files)
    }

    /// Write one 3MF Core 1.2.3 archive per part into `dir`.
    ///
    /// Every part's mesh is verified closed and serialized into memory before any file is opened,
    /// so an unclosed solid or archive error leaves zero files on disk.
    pub fn export_3mf(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_3mf(dir)?;
        write_prepared(files)
    }

    /// Write one 4-view third-angle DXF R12 (`AC1009`) drawing sheet per part into `dir`.
    ///
    /// Every part's mesh is verified closed and its HLR sheet rendered before any file is written.
    pub fn export_dxf(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_dxf(dir)?;
        write_prepared(files)
    }

    /// Write one 4-view third-angle SVG 1.1 drawing sheet per part into `dir`.
    ///
    /// Every part's mesh is verified closed and its HLR sheet rendered before any file is written.
    pub fn export_svg(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_svg(dir)?;
        write_prepared(files)
    }

    /// Write one binary glTF 2.0 (`.glb`) asset per part into `dir`.
    ///
    /// Every part's mesh is verified closed and packed in metres into memory before any file is
    /// opened, so an unclosed solid or encoding refusal leaves zero files on disk.
    pub fn export_glb(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_glb(dir)?;
        write_prepared(files)
    }

    /// Write one self-contained glTF 2.0 (`.gltf`) asset per part into `dir`.
    ///
    /// Every part's mesh is verified closed and serialized in metres with an embedded binary
    /// buffer before any file is opened, so an unclosed solid or encoding refusal leaves zero
    /// files on disk.
    pub fn export_gltf(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_gltf(dir)?;
        write_prepared(files)
    }

    /// Write one Vector PDF 1.4 engineering drawing sheet per part into `dir`.
    ///
    /// Every part's mesh is verified closed, its orthographic drawing and annotations built via
    /// [`cadio_kernel::hlr::build_engineering_drawing`], and its PDF bytes serialized in memory
    /// before any file is opened, so an unclosed solid or encoding refusal leaves zero files on
    /// disk.
    pub fn export_pdf(&self, dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_pdf(dir)?;
        write_prepared(files)
    }

    /// Write all requested `formats` into `dir` atomically across all parts and formats.
    ///
    /// Every file for every requested format is prepared and validated before any write touches
    /// disk, so a refusal in any part or format leaves zero files behind.
    pub fn export_formats(
        &self,
        dir: &Path,
        formats: &[ExportFormat],
    ) -> Result<Vec<PathBuf>, ExportError> {
        let files = self.prepare_formats(dir, formats)?;
        write_prepared(files)
    }

    pub(crate) fn prepare_formats(
        &self,
        dir: &Path,
        formats: &[ExportFormat],
    ) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        let mut seen = Vec::with_capacity(formats.len());
        let mut files = Vec::new();
        for &format in formats {
            if seen.contains(&format) {
                continue;
            }
            seen.push(format);
            let mut prepared = match format {
                ExportFormat::Step => self.prepare_step(dir)?,
                ExportFormat::Stl => self.prepare_stl(dir)?,
                ExportFormat::ThreeMf => self.prepare_3mf(dir)?,
                ExportFormat::Dxf => self.prepare_dxf(dir)?,
                ExportFormat::Svg => self.prepare_svg(dir)?,
                ExportFormat::Glb => self.prepare_glb(dir)?,
                ExportFormat::Gltf => self.prepare_gltf(dir)?,
                ExportFormat::Pdf => self.prepare_pdf(dir)?,
            };
            files.append(&mut prepared);
        }
        Ok(files)
    }

    fn prepare_stl(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        let mut files = Vec::with_capacity(self.parts.len());
        for (name, body) in &self.parts {
            let triangles = closed_mesh(name, body, "no STL is written for it")?;
            let text = cadio_exchange::write_triangles(&triangles, self.units.as_str());
            files.push((
                name.clone(),
                dir.join(format!("{name}.stl")),
                text.into_bytes(),
            ));
        }
        Ok(files)
    }

    fn prepare_step(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        let mut files = Vec::with_capacity(self.parts.len());
        for (name, body) in &self.parts {
            let text =
                cadio_exchange::step_text(body, self.units).map_err(|error| ExportError {
                    part: name.clone(),
                    reason: error.to_string(),
                })?;
            let _ = closed_mesh(name, body, "no STEP is written for it")?;
            files.push((
                name.clone(),
                dir.join(format!("{name}.step")),
                text.into_bytes(),
            ));
        }
        Ok(files)
    }

    fn prepare_3mf(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        let mut files = Vec::with_capacity(self.parts.len());
        for (name, body) in &self.parts {
            let triangles = closed_mesh(name, body, "no 3MF is written for it")?;
            let objects = [ThreeMfObject {
                id: name.clone(),
                body,
                color_srgb: None,
                mesh: Some(triangles),
            }];
            let items = [ThreeMfItem {
                object_index: 0,
                placement: OccurrencePlacement::at_origin(),
            }];
            let bytes =
                cadio_exchange::write_3mf_bytes(&objects, &items, self.units, Tolerance::default())
                    .map_err(|error| ExportError {
                        part: name.clone(),
                        reason: error.to_string(),
                    })?;
            files.push((name.clone(), dir.join(format!("{name}.3mf")), bytes));
        }
        Ok(files)
    }

    fn prepare_dxf(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        self.prepare_sheet(dir, "dxf", "no DXF is written for it", |_, sheet, units| {
            cadio_exchange::dxf_sheet_text(sheet, units)
        })
    }

    fn prepare_svg(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        self.prepare_sheet(
            dir,
            "svg",
            "no SVG is written for it",
            |name, sheet, units| cadio_exchange::svg_sheet(sheet, name, units),
        )
    }

    fn prepare_pdf(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        let mut files = Vec::with_capacity(self.parts.len());
        for (name, body) in &self.parts {
            let _ = closed_mesh(name, body, "no PDF is written for it")?;
            let title_block = self.title_block_for(name);
            let drawing = cadio_kernel::hlr::build_engineering_drawing(
                &[(name.as_str(), body)],
                title_block,
                None,
                Tolerance::default(),
            );
            let bytes =
                cadio_exchange::pdf::pdf_drawing_bytes(&drawing, self.units).map_err(|error| {
                    ExportError {
                        part: name.clone(),
                        reason: error.to_string(),
                    }
                })?;
            files.push((name.clone(), dir.join(format!("{name}.pdf")), bytes));
        }
        Ok(files)
    }

    fn title_block_for(&self, part_name: &str) -> cadio_kernel::hlr::TitleBlock {
        let title = match (&self.project, &self.configuration) {
            (Some(project), Some(sku)) => format!("{project} ({sku}) - {part_name}"),
            (Some(project), None) => format!("{project} - {part_name}"),
            (None, Some(sku)) => format!("{sku} - {part_name}"),
            (None, None) => part_name.to_owned(),
        };
        let part_number = match &self.configuration {
            Some(sku) => format!("{part_name}-{sku}"),
            None => part_name.to_owned(),
        };
        cadio_kernel::hlr::TitleBlock {
            title,
            part_number,
            unit_label: self.units.as_str().to_owned(),
            ..cadio_kernel::hlr::TitleBlock::default()
        }
    }

    fn prepare_glb(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        self.prepare_gltf_asset(
            dir,
            "glb",
            "no GLB is written for it",
            cadio_exchange::write_glb_bytes,
        )
    }

    fn prepare_gltf(&self, dir: &Path) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        self.prepare_gltf_asset(
            dir,
            "gltf",
            "no glTF is written for it",
            |meshes, nodes, materials, units| {
                cadio_exchange::write_gltf_json(meshes, nodes, materials, units)
                    .map(String::into_bytes)
            },
        )
    }

    fn prepare_gltf_asset(
        &self,
        dir: &Path,
        ext: &str,
        refusal_tail: &str,
        encode: impl Fn(
            &[GltfMeshObject],
            &[GltfNode],
            &[GltfMaterial],
            Unit,
        ) -> Result<Vec<u8>, GltfError>,
    ) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        let mut files = Vec::with_capacity(self.parts.len());
        for (name, body) in &self.parts {
            let triangles = closed_mesh(name, body, refusal_tail)?;
            let materials = [GltfMaterial {
                name: name.clone(),
                ..GltfMaterial::default()
            }];
            let meshes = [GltfMeshObject {
                name: name.clone(),
                triangles,
                material: 0,
            }];
            let nodes = [GltfNode {
                name: name.clone(),
                mesh: 0,
                placement: OccurrencePlacement::at_origin(),
            }];
            let bytes =
                encode(&meshes, &nodes, &materials, self.units).map_err(|error| ExportError {
                    part: name.clone(),
                    reason: error.to_string(),
                })?;
            files.push((name.clone(), dir.join(format!("{name}.{ext}")), bytes));
        }
        Ok(files)
    }

    fn prepare_sheet(
        &self,
        dir: &Path,
        ext: &str,
        refusal_tail: &str,
        render: impl Fn(&str, &cadio_kernel::hlr::OrthographicSheet, Unit) -> String,
    ) -> Result<Vec<(String, PathBuf, Vec<u8>)>, ExportError> {
        let mut files = Vec::with_capacity(self.parts.len());
        for (name, body) in &self.parts {
            let _ = closed_mesh(name, body, refusal_tail)?;
            let sheet = cadio_kernel::hlr::orthographic_sheet(
                &[(name.as_str(), body)],
                Tolerance::default(),
            );
            let text = render(name, &sheet, self.units);
            files.push((
                name.clone(),
                dir.join(format!("{name}.{ext}")),
                text.into_bytes(),
            ));
        }
        Ok(files)
    }
}

fn closed_mesh(name: &str, body: &Body, refusal_tail: &str) -> Result<Vec<Triangle>, ExportError> {
    let triangles =
        cadio_kernel::tessellate(body, Tolerance::default()).map_err(|error| ExportError {
            part: name.to_owned(),
            reason: error.to_string(),
        })?;
    if triangles.is_empty() || !cadio_kernel::tessellate::is_closed(&triangles) {
        return Err(ExportError {
            part: name.to_owned(),
            reason: format!(
                "the mesh is not closed: its triangles do not enclose one solid, so {refusal_tail}"
            ),
        });
    }
    Ok(triangles)
}

fn write_prepared(files: Vec<(String, PathBuf, Vec<u8>)>) -> Result<Vec<PathBuf>, ExportError> {
    let mut written = Vec::with_capacity(files.len());
    for (part, path, bytes) in files {
        std::fs::write(&path, bytes).map_err(|error| ExportError {
            part,
            reason: format!("{}: {error}", path.display()),
        })?;
        written.push(path);
    }
    Ok(written)
}
