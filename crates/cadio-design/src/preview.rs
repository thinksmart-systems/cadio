//! OS-agnostic scene evaluation and kinematic parameter sweeps for browser/WASM previews.
//!
//! Evaluates a `cadio-design` Rust DSL source into deterministic triangle meshes per part
//! definition plus closed-loop kinematic occurrence transforms, using zero filesystem, clock,
//! thread, or `unsafe` dependencies so it compiles and runs cleanly under
//! `--target wasm32-unknown-unknown --no-default-features`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use cadio_kernel::Triangle;
use cadio_kernel::kinematics::solve_kinematic_assembly;
use cadio_model::commands::{MATE, MateParams, OCCURRENCE, OccurrenceParams};
use cadio_model::{AssemblyMate, Document, OccurrencePlacement, Tolerance};
use serde::{Deserialize, Serialize};

use crate::assembly::seed_ungrounded_components;
use crate::definition_of_part;
use crate::eval::eval_rust_dsl;
use crate::placement::Placement;

/// Why a preview scene or kinematic parameter sweep could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewError(pub String);

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PreviewError {}

/// Flat, GPU/WebGL-ready triangle mesh for one reusable part definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreviewMesh {
    /// Interleaved triangle vertex positions `[x0, y0, z0, x1, y1, z1, x2, y2, z2, ...]`.
    pub positions: Vec<f32>,
    /// Per-vertex unit outward face normals matching [`Self::positions`].
    pub normals: Vec<f32>,
    /// Total triangle count (`positions.len() / 9`).
    pub triangle_count: usize,
    /// Local-space axis-aligned bounding box `[min, max]`.
    pub bounds: [[f32; 3]; 2],
}

/// One placed part occurrence in the preview assembly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewInstance {
    pub id: String,
    pub definition: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    pub grounded: bool,
}

/// Metadata for a top-level `#[param]` declaration exposed as a preview slider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreviewParameter {
    pub name: String,
    pub default_value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<(f64, f64)>,
    pub unit: String,
}

/// Exact rigid world pose and WebGL column-major 4x4 transform matrix for one occurrence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreviewPose {
    pub placement: OccurrencePlacement,
    pub matrix: [f32; 16],
}

/// Solved world poses for every instance at one scalar parameter value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreviewFrame {
    pub value: f64,
    pub poses: BTreeMap<String, PreviewPose>,
}

/// Self-contained JSON-serializable preview bundle consumed by `examples/wasm-preview/`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreviewBundle {
    pub model: String,
    pub parameter: String,
    pub parameters: Vec<PreviewParameter>,
    pub bounds: [[f32; 3]; 2],
    pub meshes: BTreeMap<String, PreviewMesh>,
    pub instances: Vec<PreviewInstance>,
    pub frames: Vec<PreviewFrame>,
}

/// Evaluated pure-core scene holding reusable part meshes and live kinematic state.
#[derive(Clone, Debug)]
pub struct PreviewScene {
    model: String,
    document: Document,
    meshes: BTreeMap<String, PreviewMesh>,
    instances: Vec<PreviewInstance>,
    base_placements: BTreeMap<String, OccurrencePlacement>,
    grounded: Vec<String>,
    parameters: Vec<PreviewParameter>,
    bounds: [[f32; 3]; 2],
}

impl PreviewScene {
    /// Evaluate a `cadio-design` Rust DSL source into tessellated part meshes and initial
    /// kinematic placements without touching the filesystem or OS threads.
    pub fn from_rust_dsl(source: &str) -> Result<Self, PreviewError> {
        let evaluated = eval_rust_dsl(source).map_err(|err| PreviewError(err.to_string()))?;
        // A part may place several tools from one definition. Its evaluated
        // mesh already contains their effects. Only assembly placements
        // contribute separate meshes and participate in the motion solve.
        let local_instances: BTreeSet<_> = evaluated
            .parts
            .iter()
            .flat_map(|part| part.features())
            .filter(|feature| feature.command == OCCURRENCE)
            .map(|feature| feature.id.qualified())
            .collect();
        let document = evaluated.document;

        let mut instances = Vec::new();
        let mut base_placements = BTreeMap::new();
        let mut grounded = Vec::new();
        let mut needed_defs = BTreeSet::new();

        for record in &document.program {
            if record.command != OCCURRENCE || local_instances.contains(&record.id) {
                continue;
            }
            let params: OccurrenceParams =
                serde_json::from_value(record.params.clone()).map_err(|err| {
                    PreviewError(format!("invalid occurrence `{}`: {err}", record.id))
                })?;
            let world = params.world_placement();
            if !world.is_finite() {
                return Err(PreviewError(format!(
                    "non-finite placement for occurrence `{}`",
                    record.id
                )));
            }
            let material = document
                .entity_materials
                .get(&record.id)
                .or_else(|| document.entity_materials.get(&params.definition))
                .cloned();
            needed_defs.insert(params.definition.clone());
            base_placements.insert(record.id.clone(), world);
            if params.grounded && !grounded.contains(&record.id) {
                grounded.push(record.id.clone());
            }
            instances.push(PreviewInstance {
                id: record.id.clone(),
                definition: params.definition,
                material,
                grounded: params.grounded,
            });
        }

        let has_occurrences = !instances.is_empty();
        let mut meshes = BTreeMap::new();
        let tol = Tolerance::default();

        for part in &evaluated.parts {
            let Some(def_id) = definition_of_part(part) else {
                continue;
            };
            if has_occurrences && !needed_defs.contains(&def_id) {
                continue;
            }
            // Occurrences already compose each part's local placement; build reusable definitions
            // in local origin coordinates so placement is never applied twice.
            let body = if has_occurrences && part.placement() != Placement::origin() {
                part.clone().placed(Placement::origin()).body()
            } else {
                part.body()
            }
            .map_err(|refusal| {
                PreviewError(format!(
                    "part `{}` ({}): {}",
                    part.name(),
                    refusal.capability,
                    refusal.reason
                ))
            })?;

            let triangles = cadio_kernel::tessellate(&body, tol).map_err(|err| {
                PreviewError(format!("tessellate `{}` (`{def_id}`): {err}", part.name()))
            })?;
            if triangles.is_empty() {
                return Err(PreviewError(format!(
                    "part `{}` (`{def_id}`) tessellated to zero triangles",
                    part.name()
                )));
            }
            meshes.insert(def_id.clone(), mesh_from_triangles(&triangles)?);

            if !has_occurrences {
                let material = document
                    .entity_materials
                    .get(&def_id)
                    .or_else(|| part.entity_materials().get(&def_id))
                    .cloned();
                let id = part.name().to_owned();
                base_placements.insert(id.clone(), OccurrencePlacement::at_origin());
                instances.push(PreviewInstance {
                    id,
                    definition: def_id,
                    material,
                    grounded: false,
                });
            }
        }

        for inst in &instances {
            if !meshes.contains_key(&inst.definition) {
                return Err(PreviewError(format!(
                    "occurrence `{}` references missing part mesh `{}`",
                    inst.id, inst.definition
                )));
            }
        }

        let parameters: Vec<PreviewParameter> = evaluated
            .declared_params
            .into_iter()
            .map(|p| PreviewParameter {
                name: p.name,
                default_value: p.value,
                range: p.range,
                unit: p.unit,
            })
            .collect();

        let bounds = assembled_bounds(&meshes, &instances, &base_placements);

        Ok(Self {
            model: document.id.as_str().to_owned(),
            document,
            meshes,
            instances,
            base_placements,
            grounded,
            parameters,
            bounds,
        })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn meshes(&self) -> &BTreeMap<String, PreviewMesh> {
        &self.meshes
    }

    pub fn instances(&self) -> &[PreviewInstance] {
        &self.instances
    }

    pub fn parameters(&self) -> &[PreviewParameter] {
        &self.parameters
    }

    pub fn bounds(&self) -> [[f32; 3]; 2] {
        self.bounds
    }

    /// Solve deterministic world poses for every instance under scalar parameter `overrides`
    /// without rebuilding any B-Rep geometry or touching the filesystem.
    pub fn solve_frame(
        &self,
        overrides: &BTreeMap<String, f64>,
    ) -> Result<BTreeMap<String, PreviewPose>, PreviewError> {
        for (name, &value) in overrides {
            if !value.is_finite() {
                return Err(PreviewError(format!(
                    "non-finite override for parameter `{name}`"
                )));
            }
        }

        let mut doc = self.document.clone();
        for (name, &value) in overrides {
            doc.parameters.insert(name.clone(), format!("{value}"));
        }
        if !doc.parameters.is_empty() || !doc.bindings.is_empty() {
            doc.resolve_bindings()
                .map_err(|err| PreviewError(err.to_string()))?;
        }

        let mut base = self.base_placements.clone();
        let mut mates: Vec<AssemblyMate> = Vec::new();

        for record in &doc.program {
            if record.command == OCCURRENCE
                && let Some(placement) = base.get_mut(&record.id)
            {
                let params: OccurrenceParams = serde_json::from_value(record.params.clone())
                    .map_err(|err| {
                        PreviewError(format!("invalid occurrence `{}`: {err}", record.id))
                    })?;
                *placement = params.world_placement();
            } else if record.command == MATE {
                let params: MateParams = serde_json::from_value(record.params.clone())
                    .map_err(|err| PreviewError(format!("invalid mate `{}`: {err}", record.id)))?;
                if base.contains_key(&params.parent.entity)
                    && base.contains_key(&params.child.entity)
                {
                    mates.push(params.to_mate());
                }
            }
        }

        let resolved_placements = if mates.is_empty() {
            base
        } else {
            let mut grounded = self.grounded.clone();
            if !grounded.is_empty() {
                seed_ungrounded_components(&mates, &mut grounded);
            }
            solve_kinematic_assembly(&base, &mates, &grounded)
                .map_err(|err| PreviewError(err.to_string()))?
                .placements
        };

        let mut poses = BTreeMap::new();
        for inst in &self.instances {
            let placement = resolved_placements
                .get(&inst.id)
                .copied()
                .or_else(|| self.base_placements.get(&inst.id).copied())
                .ok_or_else(|| PreviewError(format!("missing solved pose for `{}`", inst.id)))?;
            if !placement.is_finite() {
                return Err(PreviewError(format!(
                    "non-finite solved pose for `{}`",
                    inst.id
                )));
            }
            poses.insert(
                inst.id.clone(),
                PreviewPose {
                    placement,
                    matrix: placement_to_mat4(placement),
                },
            );
        }
        Ok(poses)
    }

    /// Sweep a single scalar parameter across `values`, producing a deterministic
    /// [`PreviewBundle`] ready for WebGL2/WASM rendering.
    pub fn sweep_parameter(
        &self,
        param: &str,
        values: &[f64],
    ) -> Result<PreviewBundle, PreviewError> {
        if values.is_empty() {
            return Err(PreviewError(
                "preview sweep requires at least one parameter sample".to_owned(),
            ));
        }
        let mut frames = Vec::with_capacity(values.len());
        let mut overrides = BTreeMap::new();
        for &value in values {
            overrides.insert(param.to_owned(), value);
            let poses = self.solve_frame(&overrides)?;
            frames.push(PreviewFrame { value, poses });
        }
        Ok(PreviewBundle {
            model: self.model.clone(),
            parameter: param.to_owned(),
            parameters: self.parameters.clone(),
            bounds: self.bounds,
            meshes: self.meshes.clone(),
            instances: self.instances.clone(),
            frames,
        })
    }
}

/// Convert an [`OccurrencePlacement`] into a WebGL column-major 4x4 matrix matching
/// `Ry(roll) * Rx(tilt) * Rz(spin)` followed by translation `(x, y, z)`.
pub fn placement_to_mat4(placement: OccurrencePlacement) -> [f32; 16] {
    let (sa, ca) = placement.spin.to_radians().sin_cos();
    let (sb, cb) = placement.tilt.to_radians().sin_cos();
    let (sg, cg) = placement.roll.to_radians().sin_cos();

    let r00 = cg * ca + sg * sb * sa;
    let r01 = -cg * sa + sg * sb * ca;
    let r02 = sg * cb;

    let r10 = cb * sa;
    let r11 = cb * ca;
    let r12 = -sb;

    let r20 = -sg * ca + cg * sb * sa;
    let r21 = sg * sa + cg * sb * ca;
    let r22 = cg * cb;

    [
        r00 as f32,
        r10 as f32,
        r20 as f32,
        0.0,
        r01 as f32,
        r11 as f32,
        r21 as f32,
        0.0,
        r02 as f32,
        r12 as f32,
        r22 as f32,
        0.0,
        placement.x as f32,
        placement.y as f32,
        placement.z as f32,
        1.0,
    ]
}

fn mesh_from_triangles(triangles: &[Triangle]) -> Result<PreviewMesh, PreviewError> {
    let mut positions = Vec::with_capacity(triangles.len() * 9);
    let mut normals = Vec::with_capacity(triangles.len() * 9);
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for tri in triangles {
        let ab = [tri.b.x - tri.a.x, tri.b.y - tri.a.y, tri.b.z - tri.a.z];
        let ac = [tri.c.x - tri.a.x, tri.c.y - tri.a.y, tri.c.z - tri.a.z];
        let cx = ab[1] * ac[2] - ab[2] * ac[1];
        let cy = ab[2] * ac[0] - ab[0] * ac[2];
        let cz = ab[0] * ac[1] - ab[1] * ac[0];
        let len = (cx * cx + cy * cy + cz * cz).sqrt();
        let normal = if len > 1e-12 && len.is_finite() {
            [(cx / len) as f32, (cy / len) as f32, (cz / len) as f32]
        } else {
            [0.0, 0.0, 1.0]
        };

        for p in [tri.a, tri.b, tri.c] {
            let coords = [p.x as f32, p.y as f32, p.z as f32];
            if coords.iter().any(|c| !c.is_finite()) {
                return Err(PreviewError(
                    "tessellation produced non-finite vertex coordinate".to_owned(),
                ));
            }
            for axis in 0..3 {
                min[axis] = min[axis].min(coords[axis]);
                max[axis] = max[axis].max(coords[axis]);
            }
            positions.extend_from_slice(&coords);
            normals.extend_from_slice(&normal);
        }
    }

    Ok(PreviewMesh {
        positions,
        normals,
        triangle_count: triangles.len(),
        bounds: [min, max],
    })
}

fn assembled_bounds(
    meshes: &BTreeMap<String, PreviewMesh>,
    instances: &[PreviewInstance],
    placements: &BTreeMap<String, OccurrencePlacement>,
) -> [[f32; 3]; 2] {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for inst in instances {
        let Some(mesh) = meshes.get(&inst.definition) else {
            continue;
        };
        let placement = placements
            .get(&inst.id)
            .copied()
            .unwrap_or_else(OccurrencePlacement::at_origin);
        let m = placement_to_mat4(placement);
        let [lo, hi] = mesh.bounds;
        for &x in &[lo[0], hi[0]] {
            for &y in &[lo[1], hi[1]] {
                for &z in &[lo[2], hi[2]] {
                    let wx = m[0] * x + m[4] * y + m[8] * z + m[12];
                    let wy = m[1] * x + m[5] * y + m[9] * z + m[13];
                    let wz = m[2] * x + m[6] * y + m[10] * z + m[14];
                    let w = [wx, wy, wz];
                    for axis in 0..3 {
                        min[axis] = min[axis].min(w[axis]);
                        max[axis] = max[axis].max(w[axis]);
                    }
                }
            }
        }
    }

    if !min[0].is_finite() {
        return [[-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]];
    }
    [min, max]
}
