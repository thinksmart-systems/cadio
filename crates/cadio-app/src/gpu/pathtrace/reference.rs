//! Native test harness for fixed-pose Glint references. This bypasses capture and presentation.
//! Call [`integrate`] with frozen masks, then [`Evidence::write_bundle`] even on non-convergence.
//! To export the 8×8 studio and absorption fixtures to a new directory, run
//! `CADIO_GLINT_REFERENCE_OUT=./raw cargo test -p cadio-app --test gpu_display glint_reference`.
//! Passing the supplied regions does not certify unmeasured pixels or effects.

use super::{
    CaptureStyle, InstancedSceneData, PtUniforms, RtScene, StudioPathTracer, offline_batch_spp,
    shared_device,
};
use crate::gpu::{
    MaterialPreset,
    bvh::{GpuBvhNode2, GpuMaterial, GpuTriGeom, GpuTriShade},
    pathtrace_instancing::transform_aabb,
};
use cadio_viewer::{CameraState, Vec3, Viewport};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

const STRIDE: u32 = 1 << 30;
const LIMIT: f64 = 0.002;
type Rgb = [f32; 3];

/// Analytic controls replace the scene materials and studio lights, keeping the same
/// intersection, sampling, transport and accumulation code. Use a face-on closed plate.
#[derive(Clone, Copy, Serialize)]
pub enum Rig {
    Studio,
    DiffuseFurnace {
        radiance: f32,
    },
    /// Unit illumination, index-matched absorption. Distance is in scene units.
    AbsorptionSlab {
        color: Rgb,
        distance: f32,
    },
}

pub struct Shot<'a> {
    pub scene: &'a RtScene,
    pub camera: &'a CameraState,
    pub size: [u32; 2],
    pub background: [u8; 3],
    pub style: &'a CaptureStyle,
    pub rig: Rig,
}

#[derive(Clone, Copy)]
pub struct Region<'a> {
    /// Strictly increasing row-major pixel indices, origin at top left.
    pub pixels: &'a [u32],
    /// Independent expected mean linear RGB and absolute tolerance per channel.
    pub control: Option<(Rgb, f32)>,
}

#[derive(Debug, PartialEq)]
pub struct Batch {
    pub seed: u32,
    pub spp: u32,
    pub rgb: Vec<Rgb>,
}

struct Mask {
    pixels: Box<[u32]>,
    control: Option<(Rgb, f32)>,
}

pub struct Evidence {
    batches: [Batch; 3],
    scores: Vec<Score>,
    masks: Vec<Mask>,
    setup: Value,
}

#[derive(Serialize)]
pub struct Score {
    pub b_vs_c: f64,
    pub a_vs_bc: f64,
    pub control_error: Option<f64>,
    pub passed: bool,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Evidence {
    pub fn batches(&self) -> &[Batch; 3] {
        &self.batches
    }

    pub fn scores(&self) -> &[Score] {
        &self.scores
    }

    /// B/C mean is usable only after *every* region and requested control passes.
    pub fn reference(&self) -> Option<Vec<Rgb>> {
        let [_, b, c] = &self.batches;
        self.scores.iter().all(|r| r.passed).then(|| {
            b.rgb
                .iter()
                .zip(&c.rgb)
                .map(|(x, y)| std::array::from_fn(|i| x[i] * 0.5 + y[i] * 0.5))
                .collect()
        })
    }

    /// Write a new directory. The manifest is the completion marker. Reconstruct the
    /// reference as (B + C) / 2 only when the manifest records convergence.
    /// Each setup mask indexes the RGB files in the same order as the region scores.
    pub fn write_bundle(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)?;
        let mut images = Vec::new();
        for (name, batch) in ["A", "B", "C"].into_iter().zip(&self.batches) {
            let file = format!("{name}.rgb32f");
            let bytes: Vec<_> = batch
                .rgb
                .iter()
                .flatten()
                .flat_map(|x| x.to_le_bytes())
                .collect();
            fs::write(path.join(&file), &bytes)?;
            images.push(json!({"file": file, "sha256": digest(&bytes), "seed": batch.seed, "spp": batch.spp}));
        }
        let mut masks = Vec::new();
        for (i, mask) in self.masks.iter().enumerate() {
            use std::io::Write;
            let file = format!("mask-{i}.u32le");
            let mut out = fs::File::create(path.join(&file))?;
            let mut hash = Sha256::new();
            for chunk in mask.pixels.chunks(16_384) {
                let bytes: Vec<_> = chunk.iter().flat_map(|p| p.to_le_bytes()).collect();
                out.write_all(&bytes)?;
                hash.update(&bytes);
            }
            masks.push(
                json!({"file":file, "sha256":format!("{:x}", hash.finalize()),
                "count":mask.pixels.len(), "control":mask.control}),
            );
        }
        let mut manifest = json!({
            "version": 1, "format":"linear RGB f32 LE, top left, row major",
            "mask_format":"zero-based u32 LE pixel indices, top left, row major",
            "exposure":1.0, "display_transform":"identity", "backend":"software_bvh",
            "setup":self.setup, "batches":images, "regions": self.scores, "limit":LIMIT,
            "converged":self.scores.iter().all(|r|r.passed),
        });
        manifest["setup"]["masks"] = Value::Array(masks);
        fs::write(
            path.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )
    }
}

fn score(region: &Region<'_>, [a, b, c]: &[Batch; 3]) -> Score {
    let (mut bc, mut diff, mut mean) = (0., 0., [0.; 3]);
    let count = region.pixels.len() as f64;
    for &p in region.pixels {
        let p = p as usize;
        for (i, m) in mean.iter_mut().enumerate() {
            let (x, y) = (f64::from(b.rgb[p][i]), f64::from(c.rgb[p][i]));
            bc += (x - y).abs();
            let v = (x + y) * 0.5;
            diff += (f64::from(a.rgb[p][i]) - v).abs();
            *m += v;
        }
    }
    let b_vs_c = bc / (count * 3.);
    let a_vs_bc = diff / (count * 3.);
    let control_error = region.control.map(|(expected, _)| {
        mean.into_iter()
            .zip(expected)
            .map(|(m, x)| (m / count - f64::from(x)).abs())
            .fold(0., f64::max)
    });
    let passed = b_vs_c <= LIMIT
        && a_vs_bc <= LIMIT
        && control_error
            .zip(region.control)
            .is_none_or(|(error, (_, limit))| error <= f64::from(limit));
    Score {
        b_vs_c,
        a_vs_bc,
        control_error,
        passed,
    }
}

/// Advance a single disjoint sequence without repeating samples on a doubling. Bound
/// the length of each f32 progressive accumulation before averaging blocks on the host.
fn extend(
    tracer: &mut StudioPathTracer,
    mut pt: PtUniforms,
    batch: &mut Batch,
    target: u32,
) -> Result<(), &'static str> {
    let step = offline_batch_spp(tracer.width, tracer.height);
    let mut sums: Vec<_> = batch
        .rgb
        .iter()
        .map(|rgb| rgb.map(|v| f64::from(v) * f64::from(batch.spp)))
        .collect();
    while batch.spp < target {
        let count = (target - batch.spp).min(512);
        tracer.reset_accumulation();
        // History/reuse flags are unused for references, so this lane carries the block base.
        pt.batch_info[3] = batch.seed + batch.spp;
        let mut n = 0;
        while n < count {
            pt.dims[2] = n;
            pt.batch_info[0] = step.min(count - n);
            tracer
                .queue
                .write_buffer(&tracer.pt_uniforms, 0, bytemuck::bytes_of(&pt));
            let mut encoder = tracer.device.create_command_encoder(&Default::default());
            tracer.encode_trace_pass(&mut encoder, false, false, n, false);
            tracer.queue.submit(Some(encoder.finish()));
            n += pt.batch_info[0];
        }
        let rgba = tracer.read_hdr_accum().ok_or("reference readback failed")?;
        if rgba.len() != batch.rgb.len() * 4 || rgba.iter().any(|v| !v.is_finite() || *v < 0.) {
            return Err("invalid reference radiance, moment or transport overflow");
        }
        for (rgb, sample) in sums.iter_mut().zip(rgba.as_chunks::<4>().0) {
            for (v, &x) in rgb.iter_mut().zip(sample) {
                *v += f64::from(x) * f64::from(count);
            }
        }
        batch.spp += count;
    }
    for (pixel, sum) in batch.rgb.iter_mut().zip(sums) {
        *pixel = sum.map(|v| (v / f64::from(target)) as f32);
    }
    Ok(())
}

fn calibrate(rig: Rig, materials: &mut [GpuMaterial]) -> Result<f32, &'static str> {
    let incident = match rig {
        Rig::Studio => 0.,
        Rig::DiffuseFurnace { radiance } if radiance.is_finite() && radiance > 0. => radiance,
        Rig::AbsorptionSlab { color, distance }
            if distance.is_finite()
                && distance >= 1e-3
                && color.iter().all(|v| (1e-4..=1.).contains(v)) =>
        {
            1.
        }
        _ => return Err("invalid calibration rig"),
    };
    if incident > 0. {
        for mat in materials {
            let mm = mat.emission_mm[3];
            *mat = GpuMaterial::from_preset(MaterialPreset::Glass);
            mat.emission_mm[3] = mm;
            mat.base_color = [1.; 3];
            mat.coat = 0.;
            mat.ior = 1.;
            mat.transmission = 0.;
            if let Rig::AbsorptionSlab { color, distance } = rig {
                mat.transmission = 1.;
                mat.attenuation_color = color;
                mat.attenuation_distance = distance;
            }
        }
    }
    Ok(incident)
}

// Flattening transforms normals as directions and retains the winding of each face.
fn rigid(m: [f32; 12]) -> bool {
    let row = |i: usize| Vec3::new(m[i], m[i + 1], m[i + 2]);
    let (x, y, z) = (row(0), row(4), row(8));
    m.iter().all(|v| v.is_finite())
        && (x.dot(x) - 1.).abs() < 1e-4
        && (y.dot(y) - 1.).abs() < 1e-4
        && x.dot(y).abs() < 1e-4
        && (x.cross(y) - z).length() < 1e-4
}

// Before duplicating geometry, bound each complete storage binding. A packed
// binary tree needs at most one internal node per triangle, including a leaf root.
fn triangle_budget(
    mut counts: impl Iterator<Item = u32>,
    materials: usize,
    limit: u64,
) -> Result<u32, &'static str> {
    let count = counts
        .try_fold(0u32, u32::checked_add)
        .ok_or("reference triangle count overflow")?;
    let stride = size_of::<GpuBvhNode2>()
        .max(size_of::<GpuTriGeom>())
        .max(size_of::<GpuTriShade>());
    if count == 0
        || count > u32::MAX / 2
        || u64::from(count) > limit / stride as u64
        || materials as u64 > limit / size_of::<GpuMaterial>() as u64
    {
        return Err("reference BVH empty or exceeds storage limits");
    }
    Ok(count)
}

#[test]
fn glint_reference_bounds_flattened_bindings_before_allocation() {
    let budget = |counts: &[u32], mats, bytes| triangle_budget(counts.iter().copied(), mats, bytes);
    assert_eq!(budget(&[1, 2], 1, 192), Ok(3));
    assert!(budget(&[1, 2], 1, 191).is_err());
    assert!(budget(&[1], 100, 192).is_err());
    assert!(budget(&[u32::MAX, 2], 1, u64::MAX).is_err());
}

// Restrict certified reference inputs until we can preflight containment and
// reject interpenetrating solids before tracing, independent of sampled rays.
fn check_media(shot: &Shot<'_>, data: &InstancedSceneData) -> Result<(), &'static str> {
    let mut solid = false;
    for (i, inst) in data.instances.iter().enumerate() {
        let mat = data.materials[inst.material_index as usize];
        if mat.transmission <= 0. || mat.thin_walled >= 0.5 {
            continue;
        }
        if solid {
            return Err("reference supports only one volumetric dielectric");
        }
        solid = true;
        let slot = data.instance_def_slots[i];
        if !shot.scene.definitions[slot].local.closed || shot.style.section_plane[..3] != [0.; 3] {
            return Err("reference cannot infer a closed medium for open or sectioned solids");
        }
        // Both perspective and orthographic rays must start in air.
        let def = &data.definitions[slot];
        let (lo, hi) = transform_aabb(def.local_min, def.local_max, data.instance_transforms[i]);
        let forward = shot.camera.basis().0;
        let near = |i: usize, v| if v >= 0. { lo[i] } else { hi[i] };
        let corner = Vec3::new(near(0, forward.x), near(1, forward.y), near(2, forward.z));
        let depth = (corner - shot.camera.eye()).dot(forward);
        if !depth.is_finite() || depth <= 0. {
            return Err("reference requires a dielectric entirely in front of the camera plane");
        }
    }
    Ok(())
}

/// Synchronously integrate disjoint A/B/C batches on the shared GPU. Start at N=512,
/// doubling to the caller's power-of-two ceiling. No history, reconstruction or display pass.
/// Supports rigid instances with resolved materials and at most one closed,
/// unsectioned volumetric dielectric entirely in front of the camera plane.
pub fn integrate(
    shot: &Shot<'_>,
    regions: &[Region<'_>],
    max_n: u32,
) -> Result<Evidence, &'static str> {
    let [width, height] = shot.size;
    let pixels = width
        .checked_mul(height)
        .filter(|&n| n > 0)
        .ok_or("invalid reference size")?;
    if !max_n.is_power_of_two() || !(512..=STRIDE).contains(&max_n) || regions.is_empty() {
        return Err("invalid reference budget or missing regions");
    }
    for r in regions {
        if r.pixels.last().is_none_or(|&i| i >= pixels)
            || r.pixels.windows(2).any(|p| p[0] >= p[1])
            || r.control.is_some_and(|(rgb, t)| {
                rgb.into_iter().chain([t]).any(|v| !v.is_finite() || v < 0.)
            })
        {
            return Err("invalid reference region or control");
        }
    }
    let style = shot.style;
    if !style.unit_scale_mm.is_finite()
        || style.unit_scale_mm <= 0.
        || style.section_plane.iter().any(|v| !v.is_finite())
    {
        return Err("invalid reference units or section plane");
    }
    if shot.scene.instances.is_empty() {
        return Err("missing reference geometry");
    }
    for inst in &shot.scene.instances {
        if !rigid(inst.transform) {
            return Err("invalid reference transform");
        }
        let name = style
            .entity_materials
            .get(&inst.entity_id)
            .or(style.material_override.as_ref());
        if name.is_some_and(|name| {
            MaterialPreset::parse(name).is_none()
                && !style
                    .pbr_packs
                    .contains_key(&name.trim().to_ascii_lowercase())
        }) {
            return Err("reference requires a resolved material");
        }
    }
    let (device, queue) = shared_device().ok_or("reference requires a GPU")?;
    if width.max(height) > device.limits().max_texture_dimension_2d
        || u64::from(width * 16).next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT))
            * u64::from(height)
            > device.limits().max_buffer_size
    {
        return Err("reference exceeds device limits");
    }
    let viewport = Viewport::new(width as f32, height as f32);
    let mut data = InstancedSceneData::from_rt_scene(shot.scene, shot.camera, viewport, style);
    if data.instances.len() != shot.scene.instances.len() {
        return Err("missing reference geometry");
    }
    let limit = device
        .limits()
        .max_buffer_size
        .min(device.limits().max_storage_buffer_binding_size);
    let triangles = triangle_budget(
        data.instances.iter().map(|i| i.tri_count),
        data.materials.len().saturating_add(data.instances.len()),
        limit,
    )?;
    let incident = calibrate(shot.rig, &mut data.materials)?;
    check_media(shot, &data)?;
    let bvh = data.to_software_bvh();
    if bvh.triangle_count != triangles
        || bvh.triangles.iter().any(|t| {
            t.v0.iter()
                .chain(&t.e1)
                .chain(&t.e2)
                .chain(&t.n0)
                .chain(&t.n1)
                .chain(&t.n2)
                .any(|v| !v.is_finite())
        })
    {
        return Err("reference lost geometry during world-space flattening");
    }
    if bytemuck::cast_slice::<_, f32>(&bvh.materials)
        .iter()
        .any(|v| !v.is_finite())
    {
        return Err("non-finite reference material");
    }
    let mut tracer =
        StudioPathTracer::create(device.clone(), queue.clone(), width, height, true, false);
    tracer.set_hybrid_gbuffer(false);
    if !tracer.sync_finishes(style) {
        return Err("invalid reference texture pack");
    }
    tracer.upload_sw_bvh(&bvh);
    let (mut pt, _) = tracer
        .build_uniforms(
            shot.camera,
            shot.background,
            style,
            0,
            1,
            false,
            false,
            false,
        )
        .ok_or("invalid reference camera")?;
    pt.ground_info[3] = 1.;
    pt.scene_center[3] = incident;
    if incident > 0. {
        pt.ground_info[1] = 0.;
    }
    let setup = json!({
        "size":shot.size, "rig":shot.rig, "eye":pt.cam_eye, "forward":pt.cam_forward,
        "sequence":"pcg3d(pixel, wang(seed + sample), draw)", "unit_scale_mm":style.unit_scale_mm,
        "right":pt.cam_right, "up":pt.cam_up, "ground":pt.ground_info, "clip":pt.clip_plane,
        "background":pt.background, "transforms":data.instance_transforms,
        "entity_ids":data.instance_entity_ids, "software_adapter":crate::gpu::is_software_adapter(),
        "triangles_sha256":digest(bytemuck::cast_slice(&bvh.triangles)),
        "materials_sha256":digest(bytemuck::cast_slice(&bvh.materials)),
        "shader_sha256":digest(super::finish::SOFTWARE_SHADER.as_bytes()),
        "texture_layers":style.pbr_packs.iter().map(|(name, loaded)| {
            let p = &loaded.pack;
            json!({"name":name, "albedo_sha256":digest(&p.albedo_mips), "normal_sha256":digest(&p.normal_mips), "mra_sha256":digest(&p.mra_mips)})
        }).collect::<Vec<_>>(),
    });
    drop(data);
    drop(bvh);
    // Two high bits are the stream tag. The low 30 bits index samples within that stream.
    let mut batches = [STRIDE, 2 * STRIDE, 3 * STRIDE].map(|seed| Batch {
        seed,
        spp: 0,
        rgb: vec![[0.; 3]; pixels as usize],
    });
    let mut n = 512;
    loop {
        for (batch, target) in batches.iter_mut().zip([n / 2, n, n]) {
            extend(&mut tracer, pt, batch, target)?;
        }
        let scores: Vec<_> = regions.iter().map(|r| score(r, &batches)).collect();
        if scores.iter().all(|s| s.passed) || n == max_n {
            return Ok(Evidence {
                batches,
                masks: regions
                    .iter()
                    .map(|region| Mask {
                        pixels: region.pixels.into(),
                        control: region.control,
                    })
                    .collect(),
                scores,
                setup,
            });
        }
        n *= 2;
    }
}

#[test]
fn glint_reference_rejects_common_bias_and_each_independent_outlier() {
    let patch = Region {
        pixels: &[1],
        control: Some(([1.; 3], 0.01)),
    };
    let mut images = [1, 2, 3].map(|seed| Batch {
        seed,
        spp: 512,
        rgb: vec![[1.; 3]; 2],
    });
    assert!(score(&patch, &images).passed);
    for image in &mut images {
        image.rgb[1][0] *= 0.98;
    }
    let biased = score(&patch, &images);
    assert_eq!((biased.b_vs_c, biased.a_vs_bc), (0., 0.));
    assert!(!biased.passed);
    for image in &mut images {
        image.rgb[1][0] = 1.;
    }
    images[0].rgb[1][0] += 0.009;
    assert!(!score(&patch, &images).passed);
    images[0].rgb[1][0] = 1.;
    images[1].rgb[1][0] += 0.009;
    let divergent = score(&patch, &images);
    assert!(divergent.a_vs_bc <= LIMIT && !divergent.passed);
}
