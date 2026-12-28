use super::assembly_reader::RepresentationOwners;
use super::*;

/// Keep coaxial circular trims on latitudes. In a transverse chart a large cap
/// contains both poles, so readers inferring seams from its 3D rim can pick the
/// complementary patch. Existing UV curves require the original chart.
fn spherical_trim_axes(body: &Body, trims: &EdgePcurves) -> BTreeMap<usize, Option<Vector3>> {
    let mut axes = BTreeMap::new();
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if !matches!(body.surface(face.surface), Some(SurfaceDef::Sphere { .. })) {
            continue;
        }
        if uses_vertex_loop(body, face) {
            axes.insert(face.surface.0, None);
            continue;
        }
        for coedge in face.loops.iter().flat_map(|ring| &ring.coedges) {
            let curve = body.edge(coedge.edge).and_then(|e| body.curve(e.curve));
            let Some(CurveDef::Circle { normal, .. }) = curve else {
                axes.insert(face.surface.0, None);
                break;
            };
            let axis = axes.entry(face.surface.0).or_insert(Some(*normal));
            if trims
                .get(&coedge.edge.value())
                .is_some_and(|curves| curves.contains_key(&face.surface.0))
                || axis.is_some_and(|a| a.cross(*normal).length() > body.tolerance.angular())
            {
                *axis = None;
                break;
            }
        }
    }
    axes
}

/// One instance of a part in an assembly, as the file places it.
#[derive(Clone, Debug)]
pub struct Instance {
    /// The product's name, as the file spells it.
    pub name: String,
    /// Source product, formation and definition identifiers, qualified by graph role only when shared.
    pub product_id: String,
    /// Root product identity followed by the source usage identifiers down to this leaf.
    pub usage_path: Vec<String>,
    pub parents: Vec<cadio_model::AssemblyFrame>,
    /// Full rigid transform from the definition to the assembly in the requested length unit.
    pub placement: OccurrencePlacement,
    /// The definition geometry in its own coordinate system.
    pub body: Body,
}

/// What an assembly file states: which parts it holds and where each one sits.
#[derive(Clone, Debug)]
pub struct Assembly {
    pub instances: Vec<Instance>,
    pub unit: Unit,
}

/// One part definition and its placed occurrences for AP214/AP242 styled STEP assembly export.
#[derive(Clone, Debug)]
pub struct StepPartSpec {
    pub name: String,
    pub body: Body,
    pub color_rgb: Option<[f64; 3]>,
    pub placements: Vec<OccurrencePlacement>,
}

/// Multi-part assembly specification for AP214/AP242 STEP export.
#[derive(Clone, Debug)]
pub struct StepExportAssembly {
    pub name: String,
    pub unit: Unit,
    pub parts: Vec<StepPartSpec>,
}

/// A node in a hierarchical AP242 assembly tree.
#[derive(Clone, Debug)]
pub enum StepAssemblyNode {
    /// A leaf part product with its B-rep body and optional CAx-IF color.
    Part {
        name: String,
        body: Box<Body>,
        color_rgb: Option<[f64; 3]>,
    },
    /// A sub-assembly product placing child nodes with rigid placements.
    SubAssembly {
        name: String,
        children: Vec<StepAssemblyChild>,
    },
}

/// A child placement inside a parent assembly or sub-assembly.
#[derive(Clone, Debug)]
pub struct StepAssemblyChild {
    /// Children referencing the same node share one STEP product definition.
    pub node: std::sync::Arc<StepAssemblyNode>,
    pub placements: Vec<OccurrencePlacement>,
}

/// Hierarchical AP242 assembly specification supporting arbitrary acyclic nesting.
#[derive(Clone, Debug)]
pub struct StepNestedAssembly {
    pub name: String,
    pub unit: Unit,
    pub children: Vec<StepAssemblyChild>,
}

/// Kind of semantic geometric tolerance (ISO 1101 / STEP AP242).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GeometricToleranceKind {
    Flatness,
    Perpendicularity,
    Position,
    Parallelism,
}

/// Target association for a semantic datum or geometric tolerance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PmiTarget {
    /// Associated with a product/part by name.
    Product(String),
    /// Associated with a specific face index (0-based).
    Face(usize),
    /// Associated with a specific solid index (0-based).
    Solid(usize),
}

/// A semantic datum definition (`DATUM_FEATURE` + `DATUM` + `SHAPE_ASPECT`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepDatum {
    pub label: String,
    pub name: String,
    pub target: PmiTarget,
}

/// A datum reference inside a datum reference frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatumReference {
    pub datum_label: String,
    pub precedence: usize,
}

/// A semantic geometric tolerance annotation (AP242 GD&T).
#[derive(Clone, Debug, PartialEq)]
pub struct StepGeometricTolerance {
    pub kind: GeometricToleranceKind,
    pub name: String,
    /// Nominal tolerance zone value in the document's length unit.
    pub value: f64,
    pub target: PmiTarget,
    pub datum_references: Vec<DatumReference>,
}

/// Collection of semantic PMI annotations for a STEP part or assembly.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepPmiData {
    pub datums: Vec<StepDatum>,
    pub tolerances: Vec<StepGeometricTolerance>,
}

impl StepPmiData {
    pub fn is_empty(&self) -> bool {
        self.datums.is_empty() && self.tolerances.is_empty()
    }
}

/// Write a multi-part styled assembly as AP214/AP242 STEP to `path`.
pub fn write_step_assembly(path: &Path, assembly: &StepExportAssembly) -> Result<(), StepError> {
    let text = step_assembly_text(assembly)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Write a multi-part styled assembly as AP214/AP242 STEP in explicit `file_unit`.
pub fn write_step_assembly_in_unit(
    path: &Path,
    assembly: &StepExportAssembly,
    file_unit: Unit,
) -> Result<(), StepError> {
    let text = step_assembly_text_in_unit(assembly, file_unit)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Write a nested multi-level AP242 assembly as STEP to `path`.
pub fn write_step_nested_assembly(
    path: &Path,
    assembly: &StepNestedAssembly,
) -> Result<(), StepError> {
    let text = step_nested_assembly_text(assembly)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Write a nested multi-level AP242 assembly as STEP in explicit `file_unit`.
pub fn write_step_nested_assembly_in_unit(
    path: &Path,
    assembly: &StepNestedAssembly,
    file_unit: Unit,
) -> Result<(), StepError> {
    let text = step_nested_assembly_text_in_unit(assembly, file_unit)?;
    std::fs::write(path, text)
        .map_err(|error| StepError::Io(format!("{}: {error}", path.display())))
}

/// Render a multi-part styled assembly (`PRODUCT`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`,
/// `AXIS2_PLACEMENT_3D`, `COLOUR_RGB`/`STYLED_ITEM`) to an ISO 10303-21 STEP string.
#[tracing::instrument(level = "debug", skip_all)]
pub fn step_assembly_text(assembly: &StepExportAssembly) -> Result<String, StepError> {
    step_assembly_text_in_unit(assembly, Unit::Millimetre)
}

/// Render a multi-part styled assembly to an ISO 10303-21 STEP string in explicit `file_unit`.
pub fn step_assembly_text_in_unit(
    assembly: &StepExportAssembly,
    file_unit: Unit,
) -> Result<String, StepError> {
    if assembly.parts.is_empty() {
        return Err(StepError::Unsupported(
            "STEP assembly must contain at least one part".to_owned(),
        ));
    }
    let nested = StepNestedAssembly {
        name: assembly.name.clone(),
        unit: assembly.unit,
        children: assembly
            .parts
            .iter()
            .map(|part| StepAssemblyChild {
                node: std::sync::Arc::new(StepAssemblyNode::Part {
                    name: part.name.clone(),
                    body: Box::new(part.body.clone()),
                    color_rgb: part.color_rgb,
                }),
                placements: part.placements.clone(),
            })
            .collect(),
    };
    step_nested_assembly_with_pmi(&nested, file_unit, &StepPmiData::default())
}

/// Render a nested multi-level AP242 assembly to an ISO 10303-21 STEP string.
pub fn step_nested_assembly_text(assembly: &StepNestedAssembly) -> Result<String, StepError> {
    step_nested_assembly_text_in_unit(assembly, Unit::Millimetre)
}

/// Render a nested multi-level AP242 assembly to an ISO 10303-21 STEP string in explicit `file_unit`.
pub fn step_nested_assembly_text_in_unit(
    assembly: &StepNestedAssembly,
    file_unit: Unit,
) -> Result<String, StepError> {
    step_nested_assembly_with_pmi(assembly, file_unit, &StepPmiData::default())
}

/// Render a nested multi-level AP242 assembly with semantic PMI annotations in explicit `file_unit`.
pub fn step_nested_assembly_with_pmi(
    assembly: &StepNestedAssembly,
    file_unit: Unit,
    pmi: &StepPmiData,
) -> Result<String, StepError> {
    if assembly.children.is_empty() {
        return Err(StepError::Unsupported(
            "STEP assembly must contain at least one part".to_owned(),
        ));
    }
    if assembly.name.trim().is_empty() {
        return Err(StepError::Unsupported(
            "STEP assembly name cannot be empty".to_owned(),
        ));
    }
    let scale = millimetres_per(assembly.unit) / millimetres_per(file_unit);
    let mut entities = Entities::new();

    let application = entities.add("APPLICATION_CONTEXT", "'automotive design'".to_owned());
    let unit_ref = emit_unit_entities(&mut entities, file_unit);
    let rep_context = product::representation_context(&mut entities, unit_ref);
    let prod_ctx = entities.add("PRODUCT_CONTEXT", format!("'',#{application},'mechanical'"));
    let pd_ctx = entities.add(
        "PRODUCT_DEFINITION_CONTEXT",
        format!("'part definition',#{application},'design'"),
    );

    // Shared origin frame.
    let origin_pt = entities.point(Point3::new(0.0, 0.0, 0.0), 1.0);
    let origin_z = entities.unit_direction(Vector3::new(0.0, 0.0, 1.0), "AXIS2_PLACEMENT_3D")?;
    let origin_x = entities.unit_direction(Vector3::new(1.0, 0.0, 0.0), "AXIS2_PLACEMENT_3D")?;
    let origin_frame = entities.add(
        "AXIS2_PLACEMENT_3D",
        format!("'',#{origin_pt},#{origin_z},#{origin_x}"),
    );

    let root_name = product::encode_label(&assembly.name);
    let root_id = "assembly";
    let root_pd = product::definition(
        &mut entities,
        root_id,
        &root_name,
        "assembly",
        prod_ctx,
        pd_ctx,
    );
    let mut total_occurrences = 0usize;
    let mut tol = Tolerance::default();
    let mut ctx = AssemblyEmitCtx {
        entities: &mut entities,
        rep_context,
        prod_ctx,
        pd_ctx,
        origin_frame,
        scale,
        definitions: BTreeMap::new(),
        total_occurrences: &mut total_occurrences,
        tol: &mut tol,
    };
    let (_, root_pds) =
        emit_assembly_children(&mut ctx, root_pd, root_id, &root_name, &assembly.children)?;

    if total_occurrences == 0 {
        return Err(StepError::Unsupported(
            "STEP assembly has zero placed occurrences".to_owned(),
        ));
    }

    if !pmi.is_empty() {
        emit_pmi_entities(&mut entities, root_pds, unit_ref, scale, pmi)?;
    }

    let mut text = String::with_capacity(entities.lines.len() * 96);
    text.push_str("ISO-10303-21;\nHEADER;\n");
    text.push_str(&format!(
        "FILE_DESCRIPTION(('Cadio STEP assembly; {DESCRIPTION_UNIT}{}{DESCRIPTION_TOLERANCE}{},{},{}'),'2;1');\n",
        assembly.unit.as_str(),
        tol.linear(),
        tol.angular(),
        tol.resolution()
    ));
    text.push_str("FILE_NAME('assembly.step','',(''),(''),'cadio','cadio-exchange','');\n");
    text.push_str("FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n");
    text.push_str("ENDSEC;\nDATA;\n");
    for line in &entities.lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(text)
}

pub(super) struct AssemblyEmitCtx<'a> {
    // Lookup only. The immutable input graph owns the nodes for the entire transfer.
    definitions: BTreeMap<*const StepAssemblyNode, (String, u64, u64)>,
    pub(super) entities: &'a mut Entities,
    pub(super) rep_context: u64,
    pub(super) prod_ctx: u64,
    pub(super) pd_ctx: u64,
    pub(super) origin_frame: u64,
    pub(super) scale: f64,
    pub(super) total_occurrences: &'a mut usize,
    pub(super) tol: &'a mut Tolerance,
}

fn emit_child(
    ctx: &mut AssemblyEmitCtx<'_>,
    node: &StepAssemblyNode,
    child_idx: usize,
    child_id: &str,
) -> Result<(String, u64, u64), StepError> {
    Ok(match node {
        StepAssemblyNode::Part {
            name,
            body,
            color_rgb,
        } => {
            if name.trim().is_empty() {
                return Err(StepError::Unsupported(format!(
                    "STEP assembly part at index {child_idx} has an empty name"
                )));
            }
            if body.shells.is_empty() {
                return Err(StepError::Unsupported(format!(
                    "STEP assembly part `{name}` has no shell"
                )));
            }
            *ctx.tol = body.tolerance;
            let mut solids = emit_body_brep(ctx.entities, body, ctx.scale)?;

            if let Some([r, g, b]) = color_rgb {
                for ch in [*r, *g, *b] {
                    if !ch.is_finite() || !(0.0..=1.0).contains(&ch) {
                        return Err(StepError::Unsupported(format!(
                            "part `{name}` color channel {ch} must be within [0.0, 1.0]"
                        )));
                    }
                }
                let colour = ctx.entities.add(
                    "COLOUR_RGB",
                    format!("'',{},{},{}", real(*r), real(*g), real(*b)),
                );
                let fill_colour = ctx
                    .entities
                    .add("FILL_AREA_STYLE_COLOUR", format!("'',#{colour}"));
                let fill_style = ctx
                    .entities
                    .add("FILL_AREA_STYLE", format!("'',(#{fill_colour})"));
                let surf_fill = ctx
                    .entities
                    .add("SURFACE_STYLE_FILL_AREA", format!("#{fill_style}"));
                let side_style = ctx
                    .entities
                    .add("SURFACE_SIDE_STYLE", format!("'',(#{surf_fill})"));
                let style_usage = ctx
                    .entities
                    .add("SURFACE_STYLE_USAGE", format!(".BOTH.,#{side_style}"));
                let psa = ctx
                    .entities
                    .add("PRESENTATION_STYLE_ASSIGNMENT", format!("(#{style_usage})"));
                for solid in &solids {
                    ctx.entities
                        .add("STYLED_ITEM", format!("'',(#{psa}),#{solid}"));
                }
            }

            let pname = product::encode_label(name);
            let part_pd = product::definition(
                ctx.entities,
                child_id,
                &pname,
                "design",
                ctx.prod_ctx,
                ctx.pd_ctx,
            );
            solids.push(ctx.origin_frame);
            let part_rep = ctx.entities.add(
                "ADVANCED_BREP_SHAPE_REPRESENTATION",
                format!("'{pname}',{},#{}", references(&solids), ctx.rep_context),
            );
            product::bind(ctx.entities, part_pd, part_rep);
            (pname, part_pd, part_rep)
        }
        StepAssemblyNode::SubAssembly {
            name,
            children: sub_children,
        } => {
            if name.trim().is_empty() {
                return Err(StepError::Unsupported(format!(
                    "STEP sub-assembly at index {child_idx} has an empty name"
                )));
            }
            if sub_children.is_empty() {
                return Err(StepError::Unsupported(format!(
                    "STEP sub-assembly `{name}` must contain at least one child"
                )));
            }
            let sname = product::encode_label(name);
            let sub_pd = product::definition(
                ctx.entities,
                child_id,
                &sname,
                "assembly",
                ctx.prod_ctx,
                ctx.pd_ctx,
            );
            let (sub_rep, _) = emit_assembly_children(ctx, sub_pd, child_id, &sname, sub_children)?;
            (sname, sub_pd, sub_rep)
        }
    })
}

pub(super) fn emit_assembly_children(
    ctx: &mut AssemblyEmitCtx<'_>,
    parent_pd: u64,
    parent_id: &str,
    name: &str,
    children: &[StepAssemblyChild],
) -> Result<(u64, u64), StepError> {
    let mut frames = vec![ctx.origin_frame];
    for child in children {
        for placement in &child.placements {
            if !placement.is_finite() {
                return Err(StepError::Unsupported(format!(
                    "assembly `{name}` has a non-finite placement"
                )));
            }
            frames.push(emit_placement_frame(ctx.entities, *placement, ctx.scale)?);
        }
    }
    let parent_rep = ctx.entities.add(
        "SHAPE_REPRESENTATION",
        format!("'{name}',{},#{}", references(&frames), ctx.rep_context),
    );
    let shape = product::bind(ctx.entities, parent_pd, parent_rep);
    let mut placements = frames[1..].iter().copied();
    for (child_idx, child) in children.iter().enumerate() {
        // The definition path is stable across geometry and placement edits and does not use
        // the display name or the Part 21 record number. All placements share this definition.
        let child_id = format!("{parent_id}.{}", child_idx + 1);
        let key = std::sync::Arc::as_ptr(&child.node);
        let (child_name, child_pd, child_rep) = if let Some(product) = ctx.definitions.get(&key) {
            product.clone()
        } else {
            let product = emit_child(ctx, &child.node, child_idx, &child_id)?;
            ctx.definitions.insert(key, product.clone());
            product
        };

        for (occ_idx, occ_frame) in placements.by_ref().take(child.placements.len()).enumerate() {
            *ctx.total_occurrences += 1;
            let occ_id = *ctx.total_occurrences;
            let nauo = ctx.entities.add(
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE",
                format!("'{occ_id}','{child_name}_{occ_idx}','',#{parent_pd},#{child_pd},$"),
            );
            let occ_pds = ctx
                .entities
                .add("PRODUCT_DEFINITION_SHAPE", format!("'','',#{nauo}"));
            let idt = ctx.entities.add(
                "ITEM_DEFINED_TRANSFORMATION",
                format!("'','',#{occ_frame},#{}", ctx.origin_frame),
            );
            let rrwt = ctx.entities.add_complex(&format!(
                "(REPRESENTATION_RELATIONSHIP('{occ_id}','',#{parent_rep},#{child_rep})REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{idt})SHAPE_REPRESENTATION_RELATIONSHIP())"
            ));
            ctx.entities.add(
                "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION",
                format!("#{rrwt},#{occ_pds}"),
            );
        }
    }
    Ok((parent_rep, shape))
}

pub(super) fn decompose_euler_zyx(
    rot: [[f64; 3]; 3],
    transform_id: u64,
) -> Result<(f64, f64, f64), StepError> {
    let det = rot[0][0] * (rot[1][1] * rot[2][2] - rot[1][2] * rot[2][1])
        - rot[0][1] * (rot[1][0] * rot[2][2] - rot[1][2] * rot[2][0])
        + rot[0][2] * (rot[1][0] * rot[2][1] - rot[1][1] * rot[2][0]);
    if det <= 0.5 {
        return Err(StepError::Unsupported(format!(
            "ITEM_DEFINED_TRANSFORMATION #{transform_id} is not a proper rigid rotation (det={det:.3})"
        )));
    }
    Ok(OccurrencePlacement::angles_from_rotation_matrix(rot))
}

pub(super) fn emit_placement_frame(
    entities: &mut Entities,
    placement: OccurrencePlacement,
    scale: f64,
) -> Result<u64, StepError> {
    let (sa, ca) = placement.spin.to_radians().sin_cos();
    let (sb, cb) = placement.tilt.to_radians().sin_cos();
    let (sg, cg) = placement.roll.to_radians().sin_cos();
    // R = Ry(roll) * Rx(tilt) * Rz(spin)
    let x_dir = Vector3::new(cg * ca + sg * sb * sa, cb * sa, -sg * ca + cg * sb * sa);
    let z_dir = Vector3::new(sg * cb, -sb, cg * cb);
    let pt = entities.point(Point3::new(placement.x, placement.y, placement.z), scale);
    let z_ref = entities.unit_direction(z_dir, "AXIS2_PLACEMENT_3D")?;
    let x_ref = entities.unit_direction(x_dir, "AXIS2_PLACEMENT_3D")?;
    Ok(entities.add("AXIS2_PLACEMENT_3D", format!("'',#{pt},#{z_ref},#{x_ref}")))
}

/// Only infer independence for shells without an explicit solid owner.
/// Display tessellation cannot establish ownership of a trimmed imported shell.
fn require_independent_shells(body: &Body) -> Result<(), StepError> {
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate_faces};
    if body.shells.len() < 2 || body.shells.iter().all(|s| s.boundary.is_some()) {
        return Ok(());
    }
    let mut faces = tessellate_faces(body, body.tolerance)
        .map_err(|e| {
            StepError::Unsupported(format!("cannot determine STEP shell orientation: {e}"))
        })?
        .into_iter();
    for shell in &body.shells {
        let mut triangles = faces
            .by_ref()
            .take(shell.faces.len())
            .flat_map(|(_, mesh)| mesh)
            .collect::<Vec<_>>();
        if shell.boundary.is_some() {
            continue;
        }
        // Evaluate in the shell's own frame to keep distant placements out of the sign test.
        let Some(origin) = triangles.first().map(|t| t.a) else {
            return Err(StepError::Unsupported(
                "cannot determine orientation of an empty shell".into(),
            ));
        };
        for triangle in &mut triangles {
            for point in [&mut triangle.a, &mut triangle.b, &mut triangle.c] {
                *point = Point3::default() + (*point - origin);
            }
        }
        let signed = mesh_volume(&triangles);
        if !is_closed(&triangles)
            || !signed.is_finite()
            || signed.abs() <= body.tolerance.resolution().powi(3)
        {
            return Err(StepError::Unsupported(
                "cannot establish a closed oriented shell for multi-shell STEP export".into(),
            ));
        }
        if signed < 0. {
            return Err(StepError::Unsupported("BREP_WITH_VOIDS requires an owning solid for each inward shell. This body does not record which solid contains the cavity.".into()));
        }
    }
    Ok(())
}

pub(super) fn emit_body_brep(
    entities: &mut Entities,
    body: &Body,
    scale: f64,
) -> Result<Vec<u64>, StepError> {
    require_independent_shells(body)?;
    // Vertices first, in the body's order: the file states them once and the reader takes
    // them in the order it meets them.
    let mut vertex_refs = BTreeMap::new();
    for vertex in &body.vertices {
        let point = entities.point(vertex.point, scale);
        let reference = entities.add("VERTEX_POINT", format!("'',#{point}"));
        vertex_refs.insert(vertex.id, reference);
    }

    let mut curve_refs = Vec::with_capacity(body.curves.len());
    for curve in &body.curves {
        curve_refs.push(curve_reference(
            entities,
            curve,
            scale,
            body.tolerance.linear(),
        )?);
    }

    let trims = collect_edge_pcurves(body)?;
    let sphere_axes = spherical_trim_axes(body, &trims);
    let mut surface_refs = Vec::with_capacity(body.surfaces.len());
    for (index, surface) in body.surfaces.iter().enumerate() {
        surface_refs.push(surface_reference(
            entities,
            surface,
            scale,
            body.tolerance.linear(),
            sphere_axes.get(&index).copied().flatten(),
        )?);
    }

    // A diagnostic import may be inspectable even when it cannot be
    // represented by the solid entities emitted below.
    if body.kind != BodyKind::Solid {
        return Err(StepError::Unsupported(
            "STEP solid export requires a solid body".into(),
        ));
    }
    cadio_kernel::validate::validate(body).map_err(|error| {
        StepError::Unsupported(format!(
            "STEP export requires a closed solid: {}",
            error.check()
        ))
    })?;

    // Emit `EDGE_CURVE` oriented along `edge.vertices[0] -> edge.vertices[1]`. When an edge's
    // stored curve runs backwards (`edge.vertices[0]` is closer to the curve end than its start),
    // emit a reversed curve definition so STEP readers and round-trips see `.T.` alignment.
    let edge_refs = emit_edge_curves(
        entities,
        body,
        &trims,
        &vertex_refs,
        &curve_refs,
        &surface_refs,
        scale,
    )?;

    let mut outer_shells = Vec::new();
    let mut voids: BTreeMap<EntityId, Vec<u64>> = BTreeMap::new();
    for shell in &body.shells {
        if shell.faces.is_empty() {
            return Err(StepError::Unsupported(format!(
                "CLOSED_SHELL: a shell of body {} has no face, so it bounds nothing",
                body.id
            )));
        }
        // STEP uses the direction of the bounds to distinguish complementary
        // bands. Match the authored domain and keep shared edges opposed by
        // applying that orientation to every bound of the same shell.
        let void = matches!(shell.boundary, Some(SolidBoundary::Void(_)));
        let bounds_forward = shell
            .faces
            .iter()
            .find_map(|face| {
                let stated = face.domain?;
                let band = parameters::torus_band(
                    body,
                    face.surface,
                    &face.loops,
                    face.sense == Sense::Forward,
                )?;
                let alignment = |u: f64, v: f64| (u - stated.u0).cos() + (v - stated.v0).cos();
                Some(alignment(band.u0, band.v0) >= alignment(band.u1, band.v1))
            })
            .or_else(|| {
                // A coherent shell can still walk every loop backwards. Use
                // the outer rim of a plane to align the walk with the face,
                // before reversing the oriented use of a cavity.
                shell.faces.iter().find_map(|face| {
                    let SurfaceDef::Plane { normal, .. } = body.surface(face.surface)? else {
                        return None;
                    };
                    let area = cadio_kernel::mass::loop_vector_area(body, face.outer_loop()?);
                    let signed = area.dot(*normal);
                    (signed.abs() > body.tolerance.resolution().powi(2))
                        .then_some((signed > 0.) == (face.sense == Sense::Forward))
                })
            })
            .unwrap_or(true)
            != void;
        let mut face_refs = Vec::with_capacity(shell.faces.len());
        for face in &shell.faces {
            if face.loops.is_empty() {
                return Err(StepError::Unsupported(format!(
                    "ADVANCED_FACE: face {} has no loop, so it has no boundary",
                    face.id
                )));
            }
            let surface = *surface_refs.get(face.surface.0).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "ADVANCED_FACE: face {} lies on surface {}, and the body has no such surface",
                    face.id, face.surface.0
                ))
            })?;
            let mut bounds = Vec::with_capacity(face.loops.len());
            for (index, loop_of_coedges) in face.loops.iter().enumerate() {
                // A seam used in both directions is an internal parameter cut.
                // A whole sphere has a pole bound in STEP, not a circular trim.
                if uses_vertex_loop(body, face) {
                    let pole = body
                        .edge(loop_of_coedges.coedges[0].edge)
                        .and_then(|edge| vertex_refs.get(&edge.vertices[0]))
                        .ok_or_else(|| StepError::Unsupported("sphere seam has no pole".into()))?;
                    let vertex_loop = entities.add("VERTEX_LOOP", format!("'',#{pole}"));
                    bounds.push(entities.add("FACE_BOUND", format!("'',#{vertex_loop},.T.")));
                    continue;
                }
                let mut oriented = Vec::with_capacity(loop_of_coedges.coedges.len());
                for coedge in &loop_of_coedges.coedges {
                    let edge = *edge_refs.get(&coedge.edge).ok_or_else(|| {
                        StepError::Unsupported(format!(
                            "EDGE_LOOP: face {} uses edge {}, and the body has no such edge",
                            face.id, coedge.edge
                        ))
                    })?;
                    oriented.push(entities.add(
                        "ORIENTED_EDGE",
                        format!(
                            "'',*,*,#{edge},{}",
                            flag(matches!(coedge.sense, Sense::Forward))
                        ),
                    ));
                }
                let edge_loop = entities.add("EDGE_LOOP", format!("'',{}", references(&oriented)));
                // A face that states its own holes says which loop is which; one written before the flag
                // existed keeps the old order — the first loop bounds it and the rest are holes in it.
                //
                // A **band** is neither: its rims are all boundary, so writing one as the outer bound and the
                // next as a hole tells a reader that a cylindrical wall is a plate with a bore in it.
                let band = !face.states_holes()
                    && face.loops.len() > 1
                    && !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }));
                let bound = if face.states_holes() {
                    if loop_of_coedges.internal {
                        "FACE_BOUND"
                    } else {
                        "FACE_OUTER_BOUND"
                    }
                } else if band {
                    "FACE_BOUND"
                } else if index == 0 {
                    "FACE_OUTER_BOUND"
                } else {
                    "FACE_BOUND"
                };
                bounds
                    .push(entities.add(bound, format!("'',#{edge_loop},{}", flag(bounds_forward))));
            }
            face_refs.push(entities.add(
                "ADVANCED_FACE",
                format!(
                    "'',{},#{surface},{}",
                    references(&bounds),
                    flag((face.sense == Sense::Forward) != void)
                ),
            ));
        }
        let shell_ref = entities.add("CLOSED_SHELL", format!("'',{}", references(&face_refs)));
        match shell.boundary {
            Some(SolidBoundary::Void(owner)) => {
                // Write the underlying shell outward. The oriented use reverses it once.
                let inner = entities.add("ORIENTED_CLOSED_SHELL", format!("'',*,#{shell_ref},.F."));
                voids.entry(owner).or_default().push(inner);
            }
            Some(SolidBoundary::Outer(owner)) => outer_shells.push((Some(owner), shell_ref)),
            None => outer_shells.push((None, shell_ref)),
        }
    }

    let mut solids = Vec::with_capacity(outer_shells.len());
    let mut seen = BTreeSet::new();
    for (owner, outer) in outer_shells {
        if let Some(id) = owner
            && !seen.insert(id)
        {
            return Err(StepError::Unsupported(
                "multiple outer shells for one solid".into(),
            ));
        }
        let solid = match owner.and_then(|id| voids.remove(&id)) {
            Some(inner) => entities.add(
                "BREP_WITH_VOIDS",
                format!("'',#{outer},{}", references(&inner)),
            ),
            None => entities.add("MANIFOLD_SOLID_BREP", format!("'',#{outer}")),
        };
        solids.push(solid);
    }
    if !voids.is_empty() {
        return Err(StepError::Unsupported(
            "BREP_WITH_VOIDS: missing outer shell".into(),
        ));
    }
    Ok(solids)
}

/// Read an assembly: one or more products placed by transforms.
pub fn read_assembly(path: &Path) -> Result<Assembly, StepError> {
    parse_assembly(&read_step_text(path)?)
}

/// Parse the same STEP data a caller has already read and identified.
pub fn parse_assembly(text: &str) -> Result<Assembly, StepError> {
    let part = Part21::parse(text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    part.assembly(unit)
}

/// Read an assembly converted into `target_unit`.
pub fn read_assembly_as(path: &Path, target_unit: Unit) -> Result<Assembly, StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    part.assembly(target_unit)
}

/// Read an assembly together with a Stage 3 `StepImportReport` summarizing metadata,
/// styling color, and boundary-closure diagnostics.
#[tracing::instrument(level = "debug", skip_all)]
pub fn read_assembly_with_report(path: &Path) -> Result<(Assembly, StepImportReport), StepError> {
    parse_assembly_with_report(&read_step_text(path)?)
}

/// Parse the same STEP data a caller has already read and identified.
pub fn parse_assembly_with_report(text: &str) -> Result<(Assembly, StepImportReport), StepError> {
    let part = Part21::parse(text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    let (assembly, diagnostic) = part.assembly_with_diagnostic(unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit,
            diagnostic,
        },
    ))
}

/// Read an assembly converted into `target_unit` together with a Stage 3 `StepImportReport`.
pub fn read_assembly_with_report_as(
    path: &Path,
    target_unit: Unit,
) -> Result<(Assembly, StepImportReport), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let (assembly, diagnostic) = part.assembly_with_diagnostic(target_unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit: target_unit,
            diagnostic,
        },
    ))
}

/// Read an assembly together with its Stage 3 `StepImportReport` and semantic `StepPmiData`.
pub fn read_assembly_with_pmi(
    path: &Path,
) -> Result<(Assembly, StepImportReport, StepPmiData), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let unit = part.unit.unwrap_or(Unit::Millimetre);
    let (assembly, diagnostic) = part.assembly_with_diagnostic(unit)?;
    let pmi = part.extract_pmi(unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit,
            diagnostic,
        },
        pmi,
    ))
}

/// Read an assembly converted into `target_unit`, Stage 3 `StepImportReport`, and semantic `StepPmiData`.
pub fn read_assembly_with_pmi_as(
    path: &Path,
    target_unit: Unit,
) -> Result<(Assembly, StepImportReport, StepPmiData), StepError> {
    let text = read_step_text(path)?;
    let part = Part21::parse(&text)?;
    let (assembly, diagnostic) = part.assembly_with_diagnostic(target_unit)?;
    let pmi = part.extract_pmi(target_unit)?;
    let part_name = part
        .primary_part_name()
        .or_else(|| assembly.instances.first().map(|i| i.name.clone()));
    let color_rgb = part.primary_color_rgb();
    Ok((
        assembly,
        StepImportReport {
            part_name,
            color_rgb,
            unit: target_unit,
            diagnostic,
        },
        pmi,
    ))
}

impl Part21 {
    /// The instances an assembly file states.
    pub(super) fn assembly(&self, unit: Unit) -> Result<Assembly, StepError> {
        let (assembly, diag) = self.assembly_with_diagnostic(unit)?;
        if !diag.closed {
            return Err(StepError::Unsupported(format!(
                "the file rebuilds an assembly body that is not closed: {}",
                diag.warnings.join("; ")
            )));
        }
        Ok(assembly)
    }

    pub(super) fn definition_shape(&self, definition: u64) -> Option<DefinitionShape> {
        let pds = self.records.iter().find_map(|(num, (name, args))| {
            if name != "PRODUCT_DEFINITION_SHAPE" {
                return None;
            }
            let items = named(args, 2).ok()?;
            (reference_of(items[1]).ok()? == definition).then_some(*num)
        })?;
        let shape_rep = self.records.values().find_map(|(name, args)| {
            if name != "SHAPE_DEFINITION_REPRESENTATION" {
                return None;
            }
            let items = arguments_of(inside(args));
            if items.len() < 2 {
                return None;
            }
            (reference_of(items[0]).ok()? == pds)
                .then(|| reference_of(items[1]).ok())
                .flatten()
        })?;
        let mut visited = BTreeSet::new();
        let mut queue = std::collections::VecDeque::from([shape_rep]);
        while let Some(rep_id) = queue.pop_front() {
            if !visited.insert(rep_id) {
                continue;
            }
            let Some((rep_name, rep_args)) = self.records.get(&rep_id) else {
                continue;
            };
            if !matches!(
                rep_name.as_str(),
                "SHAPE_REPRESENTATION"
                    | "ADVANCED_BREP_SHAPE_REPRESENTATION"
                    | "MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                    | "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                    | "GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION"
            ) {
                continue;
            }
            let items = named(rep_args, 2).ok()?;
            let rep_items = references_of(items[0]).ok()?;
            let solids: Vec<_> = rep_items
                .iter()
                .filter_map(|item| self.solid_shells.get(item))
                .flatten()
                .copied()
                .collect();
            if !solids.is_empty() {
                return Some(DefinitionShape::Shells(rep_id, rep_id, solids, false));
            }
            for item in &rep_items {
                if let Some(shells) = self.surface_model_shells.get(item) {
                    return Some(DefinitionShape::Shells(rep_id, *item, shells.clone(), true));
                }
                if let Some(wire_items) = self.wire_sets.get(item) {
                    return Some(DefinitionShape::Wire(rep_id, *item, wire_items.clone()));
                }
            }
            if rep_name == "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION" {
                let direct_shells: Vec<u64> = rep_items
                    .into_iter()
                    .filter(|item| {
                        self.shells.contains_key(item) || self.oriented_shells.contains_key(item)
                    })
                    .collect();
                if !direct_shells.is_empty() {
                    return Some(DefinitionShape::Shells(rep_id, rep_id, direct_shells, true));
                }
            }
            for (name, args) in self.records.values() {
                if name != "SHAPE_REPRESENTATION_RELATIONSHIP"
                    && name != "REPRESENTATION_RELATIONSHIP"
                {
                    continue;
                }
                let rel_items = arguments_of(inside(args));
                if rel_items.len() < 4 {
                    continue;
                }
                let (Ok(a), Ok(b)) = (reference_of(rel_items[2]), reference_of(rel_items[3]))
                else {
                    continue;
                };
                if a == rep_id && !visited.contains(&b) {
                    queue.push_back(b);
                } else if b == rep_id && !visited.contains(&a) {
                    queue.push_back(a);
                }
            }
        }
        None
    }

    /// Where one usage places its part: rigid translation in `unit`, 3x3 rotation, and transform id.
    pub(super) fn transform_of(
        &self,
        usage: u64,
        parent: u64,
        child: u64,
        owners: &RepresentationOwners,
        unit: Unit,
    ) -> Result<RigidTransform, StepError> {
        let unsupported = |what: String| StepError::Unsupported(what);
        let shape = self
            .records
            .iter()
            .find_map(|(number, (name, arguments))| {
                if name != "PRODUCT_DEFINITION_SHAPE" {
                    return None;
                }
                let items = named(arguments, 2).ok()?;
                (reference_of(items[1]).ok()? == usage).then_some(*number)
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE #{usage} has no PRODUCT_DEFINITION_SHAPE, so \
                     where it sits is unstated"
                ))
            })?;
        let relationship = self
            .records
            .values()
            .find_map(|(name, arguments)| {
                if name != "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION" {
                    return None;
                }
                let items = arguments_of(inside(arguments));
                if items.len() < 2 {
                    return None;
                }
                (reference_of(items[1]).ok()? == shape)
                    .then(|| reference_of(items[0]).ok())
                    .flatten()
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE #{usage}: no \
                     CONTEXT_DEPENDENT_SHAPE_REPRESENTATION says where it sits"
                ))
            })?;
        let (representations, transform) = self
            .complex_transforms
            .get(&relationship)
            .copied()
            .or_else(|| {
                self.records
                    .get(&relationship)
                    .and_then(|(name, arguments)| {
                        if name != "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION" {
                            return None;
                        }
                        let items = named(arguments, 4).ok()?;
                        Some((
                            [reference_of(items[1]).ok()?, reference_of(items[2]).ok()?],
                            reference_of(items[3]).ok()?,
                        ))
                    })
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "REPRESENTATION_RELATIONSHIP #{relationship} carries no \
                     ITEM_DEFINED_TRANSFORMATION, so the instance is not placed"
                ))
            })?;
        let (first, second) = self
            .records
            .get(&transform)
            .and_then(|(name, arguments)| {
                if name != "ITEM_DEFINED_TRANSFORMATION" {
                    return None;
                }
                let items = named(arguments, 3).ok()?;
                Some((reference_of(items[1]).ok()?, reference_of(items[2]).ok()?))
            })
            .ok_or_else(|| {
                unsupported(format!(
                    "ITEM_DEFINED_TRANSFORMATION #{transform} needs two \
                     AXIS2_PLACEMENT_3D arguments"
                ))
            })?;

        // ITEM_DEFINED_TRANSFORMATION items belong to rep_1 and rep_2 respectively.
        // Either representation may be the assembly parent.
        let [a, b] = representations;
        let owns = |definition, representation| {
            owners
                .get(&representation)
                .is_some_and(|definitions| definitions.contains(&definition))
        };
        let (parent_rep, child_rep, parent_frame, part_frame) = match (
            owns(parent, a) && owns(child, b),
            owns(child, a) && owns(parent, b),
        ) {
            (true, false) => (a, b, first, second),
            (false, true) => (b, a, second, first),
            _ => {
                return Err(unsupported(format!(
                    "usage #{usage}: representation relationship #{relationship} does not uniquely connect parent #{parent} and child #{child}"
                )));
            }
        };
        let parent_scale = self.rep_length_unit(parent_rep)? / millimetres_per(unit);
        let child_scale = self.rep_length_unit(child_rep)? / millimetres_per(unit);
        let (parent_at, parent_basis) = self.basis_of(parent_frame, parent_scale)?;
        let (part_at, part_basis) = self.basis_of(part_frame, child_scale)?;
        let rotation = multiply(parent_basis, transpose(part_basis));
        let at = [
            parent_at[0]
                - (rotation[0][0] * part_at[0]
                    + rotation[0][1] * part_at[1]
                    + rotation[0][2] * part_at[2]),
            parent_at[1]
                - (rotation[1][0] * part_at[0]
                    + rotation[1][1] * part_at[1]
                    + rotation[1][2] * part_at[2]),
            parent_at[2]
                - (rotation[2][0] * part_at[0]
                    + rotation[2][1] * part_at[1]
                    + rotation[2][2] * part_at[2]),
        ];
        Ok((at, rotation, transform))
    }

    /// The frame one `AXIS2_PLACEMENT_3D` states: a translation in millimetres and its basis.
    pub(super) fn basis_of(
        &self,
        placement: u64,
        scale: f64,
    ) -> Result<([f64; 3], [[f64; 3]; 3]), StepError> {
        let unsupported = |what: String| StepError::Unsupported(what);
        let references = self.placements.get(&placement).copied().ok_or_else(|| {
            unsupported(format!(
                "AXIS2_PLACEMENT_3D #{placement} is not in the file"
            ))
        })?;
        let origin_ref = references[0].ok_or_else(|| {
            unsupported(format!(
                "AXIS2_PLACEMENT_3D #{placement} names a point the file does not hold"
            ))
        })?;
        let point = self.points.get(&origin_ref).copied().ok_or_else(|| {
            unsupported(format!(
                "AXIS2_PLACEMENT_3D #{placement} names a point the file does not hold"
            ))
        })?;
        let z = match references[1] {
            Some(id) => self.directions.get(&id).copied().ok_or_else(|| {
                unsupported(format!(
                    "AXIS2_PLACEMENT_3D #{placement} names an axis the file does not hold"
                ))
            })?,
            None => Vector3::new(0.0, 0.0, 1.0),
        };
        let x = match references[2] {
            Some(id) => {
                let reference = self.directions.get(&id).copied().ok_or_else(|| {
                    unsupported(format!(
                        "AXIS2_PLACEMENT_3D #{placement} names a reference direction the file does not hold"
                    ))
                })?;
                // The reference direction is orthonormalised against the axis, which is the standard's own
                // rule when the two are not perpendicular.
                let along = dot(reference, z);
                unit(Vector3::new(
                    reference.x - z.x * along,
                    reference.y - z.y * along,
                    reference.z - z.z * along,
                ))
                .ok_or_else(|| {
                    unsupported(format!(
                        "AXIS2_PLACEMENT_3D #{placement} has a reference direction along its own axis"
                    ))
                })?
            }
            None => default_ref_direction(z),
        };
        let y = cross(z, x);
        Ok((
            [point.x * scale, point.y * scale, point.z * scale],
            [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]],
        ))
    }
}

/// A direction as a unit 3-array, or `None` when it has no length.
pub(super) fn unit(vector: Vector3) -> Option<Vector3> {
    let length = (vector.x * vector.x + vector.y * vector.y + vector.z * vector.z).sqrt();
    (length > 1e-12).then(|| Vector3::new(vector.x / length, vector.y / length, vector.z / length))
}

pub(super) fn dot(a: Vector3, b: Vector3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

pub(super) fn cross(a: Vector3, b: Vector3) -> Vector3 {
    Vector3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

pub(super) fn transpose(matrix: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = matrix[column][row];
        }
    }
    out
}

pub(super) fn multiply(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = (0..3)
                .map(|inner| left[row][inner] * right[inner][column])
                .sum();
        }
    }
    out
}

pub(super) fn predefined_step_color(name: &str) -> Option<[f64; 3]> {
    match name {
        "black" => Some([0.0, 0.0, 0.0]),
        "red" => Some([1.0, 0.0, 0.0]),
        "green" => Some([0.0, 1.0, 0.0]),
        "blue" => Some([0.0, 0.0, 1.0]),
        "yellow" => Some([1.0, 1.0, 0.0]),
        "magenta" => Some([1.0, 0.0, 1.0]),
        "cyan" => Some([0.0, 1.0, 1.0]),
        "white" => Some([1.0, 1.0, 1.0]),
        _ => None,
    }
}

/// A quoted string without its quotes.
pub(super) fn unquoted(text: &str) -> String {
    text.trim().trim_matches('\'').to_owned()
}

/// Entity kinds that state structure rather than geometry: kept in `records`, read by the assembly
/// pass, and not the typed parsers' business.
pub(super) fn is_metadata(entity: &str) -> bool {
    matches!(
        entity,
        "PRODUCT"
            | "PRODUCT_CONTEXT"
            | "PRODUCT_DEFINITION"
            | "PRODUCT_DEFINITION_FORMATION"
            | "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"
            | "PRODUCT_DEFINITION_CONTEXT"
            | "PRODUCT_DEFINITION_SHAPE"
            | "PRODUCT_DEFINITION_EFFECTIVITY"
            | "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS"
            | "PRODUCT_RELATED_PRODUCT_CATEGORY"
            | "NEXT_ASSEMBLY_USAGE_OCCURRENCE"
            | "SHAPE_REPRESENTATION"
            | "SHAPE_DEFINITION_REPRESENTATION"
            | "SHAPE_ASPECT_RELATIONSHIP"
            | "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"
            | "ITEM_DEFINED_TRANSFORMATION"
            | "REPRESENTATION"
            | "REPRESENTATION_RELATIONSHIP"
            | "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION"
            | "SHAPE_REPRESENTATION_RELATIONSHIP"
            | "APPLICATION_PROTOCOL_DEFINITION"
            | "ADVANCED_BREP_SHAPE_REPRESENTATION"
            | "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION"
            | "MECHANICAL_DESIGN_SHADED_PRESENTATION_REPRESENTATION"
            | "UNCERTAINTY_MEASURE_WITH_UNIT"
            | "PRESENTATION_LAYER_ASSIGNMENT"
            | "DRAUGHTING_PRE_DEFINED_COLOUR"
            | "DRAUGHTING_PRE_DEFINED_CURVE_FONT"
            | "DRAUGHTING_MODEL"
            | "CAMERA_MODEL_D3"
            | "CURVE_STYLE"
            | "ORGANIZATION"
            | "CALENDAR_DATE"
            | "LOCAL_TIME"
            | "DATE_AND_TIME"
            | "DATE_TIME_ROLE"
            | "COORDINATED_UNIVERSAL_TIME_OFFSET"
            | "DESIGN_CONTEXT"
            | "MEASURE_REPRESENTATION_ITEM"
            | "OVER_RIDING_STYLED_ITEM"
            | "DESCRIPTIVE_REPRESENTATION_ITEM"
            | "SURFACE_STYLE_TRANSPARENT"
            | "INVISIBILITY"
            | "APPLIED_DOCUMENT_REFERENCE"
            | "APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT"
            | "APPLIED_DATE_AND_TIME_ASSIGNMENT"
            | "APPLIED_DATE_ASSIGNMENT"
            | "APPLIED_APPROVAL_ASSIGNMENT"
            | "APPLIED_SECURITY_CLASSIFICATION_ASSIGNMENT"
            | "APPLIED_ORGANIZATION_ASSIGNMENT"
            | "APPLIED_GROUP_ASSIGNMENT"
            | "APPLIED_EFFECTIVITY_ASSIGNMENT"
            | "APPLIED_NAME_ASSIGNMENT"
            | "APPLIED_IDENTIFICATION_ASSIGNMENT"
            | "APPLIED_EXTERNAL_IDENTIFICATION_ASSIGNMENT"
            | "APPLIED_CLASSIFICATION_ASSIGNMENT"
            | "APPLIED_ACTION_ASSIGNMENT"
            | "APPLIED_CONTRACT_ASSIGNMENT"
            | "APPLIED_TIME_INTERVAL_ASSIGNMENT"
            | "OBJECT_ROLE"
            | "ROLE_ASSOCIATION"
    ) || entity.starts_with("CC_DESIGN_")
        || entity.starts_with("APPROVAL")
        || entity.starts_with("SECURITY_CLASSIFICATION")
        || entity.starts_with("PERSON")
        || entity.starts_with("PRODUCT_CATEGORY")
        || entity.starts_with("PROPERTY_DEFINITION")
        || entity.starts_with("DERIVED_UNIT")
        || entity.starts_with("DOCUMENT")
        || entity.starts_with("SURFACE_STYLE_RENDERING")
        || entity.starts_with("GENERAL_PROPERTY")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spherical_trim_uses_the_longitude_frame_stated_in_step() {
        let source = include_str!("../../../../fixtures/exchange/spherical-end.step");
        let (stock, _) = parse_step_with_report(source).unwrap();
        for turn in [-90., 90.] {
            let mut body = stock.rotated_about(cadio_model::Axis::X, turn);
            cadio_kernel::pcurve::fill_pcurves(&mut body);
            let text = step_text(&body, Unit::Millimetre).unwrap();
            let file = Part21::parse(&text).unwrap();
            let ((origin, axis, x), radius) = file
                .surfaces
                .iter()
                .find_map(|(_, surface)| match surface {
                    SurfaceEntity::Sphere { placement, radius } => {
                        Some((file.frame_at(*placement, 1.).unwrap(), *radius))
                    }
                    _ => None,
                })
                .unwrap();
            let (back, _) = parse_step_with_report(&text).unwrap();
            let face = back.shells[0]
                .faces
                .iter()
                .find(|f| matches!(back.surface(f.surface), Some(SurfaceDef::Sphere { .. })))
                .unwrap();
            let coedge = &face.loops[0].coedges[0];
            let edge = back.edge(coedge.edge).unwrap();
            let curve = back.curve(edge.curve).unwrap();
            let trim = coedge
                .pcurve
                .as_ref()
                .expect("a latitude has an exact parameter line");
            for t in [0., 0.125, 0.25, 0.625, 1.] {
                let uv = trim.point_at(t);
                let radial = x * uv.x.cos() + axis.cross(x) * uv.x.sin();
                let lifted = origin + (radial * uv.y.cos() + axis * uv.y.sin()) * radius;
                assert!(
                    lifted.distance(curve.point_at(t)) <= edge.tolerance.linear(),
                    "rotation {turn} at {t} missed by {}",
                    lifted.distance(curve.point_at(t))
                );
            }
        }
    }

    #[test]
    fn a_spherical_end_keeps_its_rim_on_a_latitude_across_step() {
        let source = include_str!("../../../../fixtures/exchange/spherical-end.step");
        let (mut stock, _) = parse_step_with_report(source).unwrap();
        let text = step_text(&stock, Unit::Millimetre).unwrap();
        // Our own 3D trim reconstruction does not depend on the sphere chart.
        // Inspect the serialized frame as a reader reconstructing UV would.
        let part = Part21::parse(&text).unwrap();
        let pole = part
            .surfaces
            .iter()
            .find_map(|(_, surface)| match surface {
                SurfaceEntity::Sphere { placement, .. } => {
                    Some(part.placement_at(*placement, 1.).unwrap().1)
                }
                _ => None,
            })
            .unwrap();
        assert!((pole.y.abs() - 1.).abs() < 1e-12);

        // A sampled trim agrees at its stations, but the interpolation
        // leaves the spatial circle. Omitting it must also free the frame.
        let cap = stock.shells[0]
            .faces
            .iter()
            .position(|face| matches!(stock.surfaces[face.surface.0], SurfaceDef::Sphere { .. }))
            .unwrap();
        let face = &stock.shells[0].faces[cap];
        let index = face.surface.0;
        let edge = stock.edge(face.loops[0].coedges[0].edge).unwrap();
        let circle = stock.curve(edge.curve).unwrap();
        let stations = (0..=4)
            .map(|i| {
                let point = circle.point_at(f64::from(i) / 4.);
                let (u, v) =
                    cadio_kernel::pcurve::parameters(&stock.surfaces[index], point).unwrap();
                cadio_model::Point2::new(u, v)
            })
            .collect();
        let sampled = cadio_model::NurbsCurve2::new(
            1,
            stations,
            vec![1.; 5],
            vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
        )
        .unwrap();
        stock.shells[0].faces[cap].loops[0].coedges[0].pcurve = Some(PCurve::Nurbs2(sampled));
        assert_eq!(step_text(&stock, Unit::Millimetre).unwrap(), text);

        // A curve emitted in the original parameter space pins that chart.
        let face = &mut stock.shells[0].faces[cap];
        face.loops[0].coedges[0].pcurve = Some(cadio_model::PCurve::Line2 {
            from: cadio_model::Point2::new(0., 0.),
            to: cadio_model::Point2::new(1., 0.),
        });
        assert_eq!(
            spherical_trim_axes(&stock, &collect_edge_pcurves(&stock).unwrap())[&index],
            None
        );
    }
}
