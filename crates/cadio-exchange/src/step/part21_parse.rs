use super::*;

/// One curve as the file states it, with its references unresolved.
#[derive(Clone, Debug)]
pub(super) enum CurveEntity {
    /// A polynomial or rational B-spline curve (`B_SPLINE_CURVE_WITH_KNOTS`, optionally
    /// paired with `RATIONAL_B_SPLINE_CURVE` inside a Part 21 complex instance).
    Nurbs {
        degree: usize,
        control: Vec<u64>,
        weights: Option<Vec<f64>>,
        multiplicities: Vec<usize>,
        knots: Vec<f64>,
    },
    Ellipse {
        placement: u64,
        major: f64,
        minor: f64,
    },
    /// A curve stated as a wrapper around another — `SURFACE_CURVE` and its `SEAM_CURVE` and
    /// `INTERSECTION_CURVE` subtypes. Its own arguments add pcurves, which are the same curve in a
    /// surface's parameter space; this reader has no use for one, so the wrapper resolves to the curve
    /// inside it.
    Alias {
        inner: u64,
    },
    Line {
        point: u64,
        vector: u64,
    },
    Circle {
        placement: u64,
        radius: f64,
    },
    /// A curve run between two of its own parameters or points.
    Trimmed {
        basis: u64,
        trims: [Option<f64>; 2],
        trim_points: [Option<u64>; 2],
        sense: bool,
    },
    Parabola {
        placement: u64,
        focal_dist: f64,
    },
    Hyperbola {
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
    },
    Polyline {
        points: Vec<u64>,
    },
    CompositeCurve {
        segments: Vec<u64>,
    },
    Offset3d {
        basis: u64,
        distance: f64,
        ref_direction: u64,
    },
}

#[derive(Clone, Debug)]
pub(super) struct TessellatedFaceEntity {
    pub(super) coords_ref: u64,
    pub(super) pnindex: Vec<usize>,
    pub(super) triangles: Vec<[usize; 3]>,
}

/// One surface as the file states it, with its references unresolved.
#[derive(Clone, Debug)]
pub(super) enum SurfaceEntity {
    Plane {
        placement: u64,
    },
    Cylinder {
        placement: u64,
        radius: f64,
    },
    Cone {
        placement: u64,
        radius: f64,
        angle: f64,
    },
    Sphere {
        placement: u64,
        radius: f64,
    },
    /// `SURFACE_OF_LINEAR_EXTRUSION`: a generator carried along a direction. Its own length is not read —
    /// a surface here is unbounded and the face that uses it trims it (ADR 0036).
    Extrusion {
        generator: u64,
        direction: u64,
    },
    /// A polynomial or rational B-spline patch (`B_SPLINE_SURFACE_WITH_KNOTS`, optionally
    /// paired with `RATIONAL_B_SPLINE_SURFACE` inside a Part 21 complex instance).
    Nurbs {
        degree_u: usize,
        degree_v: usize,
        /// Control points, with the u index varying fastest as the file orders them.
        control: Vec<u64>,
        weights: Option<Vec<f64>>,
        multiplicities_u: Vec<usize>,
        multiplicities_v: Vec<usize>,
        knots_u: Vec<f64>,
        knots_v: Vec<f64>,
    },
    /// `TOROIDAL_SURFACE`: a placement, a major radius and a minor radius (ADR 0039).
    Torus {
        placement: u64,
        major: f64,
        minor: f64,
    },
    /// `SURFACE_OF_REVOLUTION`: a generator turned about an `AXIS1_PLACEMENT`.
    Revolution {
        generator: u64,
        axis: u64,
    },
    /// `OFFSET_SURFACE`: a surface offset along its normal by `distance`.
    Offset {
        basis_surface: u64,
        distance: f64,
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeEntity {
    pub(super) number: u64,
    pub(super) vertices: [u64; 2],
    pub(super) curve: u64,
    pub(super) same_sense: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct BoundEntity {
    pub(super) loop_of_coedges: u64,
    pub(super) outer: bool,
    pub(super) oriented: bool,
}

#[derive(Clone, Debug)]
pub(super) struct FaceEntity {
    pub(super) bounds: Vec<u64>,
    pub(super) surface: u64,
    pub(super) same_sense: bool,
}

/// A Part 21 file as stated: entities by number, and the records that refer to them.
#[derive(Default)]
pub(super) struct Part21 {
    pub(super) points: BTreeMap<u64, Point3>,
    pub(super) directions: BTreeMap<u64, Vector3>,
    pub(super) vectors: BTreeMap<u64, (u64, f64)>,
    pub(super) placements: BTreeMap<u64, [Option<u64>; 3]>,
    pub(super) curves: Vec<(u64, CurveEntity)>,
    pub(super) composite_segments: BTreeMap<u64, (bool, u64)>,
    pub(super) surfaces: Vec<(u64, SurfaceEntity)>,
    /// A 2D placement: a point and a reference direction in a parameter plane.
    pub(super) placements2: BTreeMap<u64, [u64; 2]>,
    /// An axis a revolution turns about: a point and a direction.
    pub(super) axis1_placements: BTreeMap<u64, [u64; 2]>,
    /// A pcurve: the surface whose parameters it is written in, and the representation that holds
    /// its 2D curve.
    pub(super) pcurves: BTreeMap<u64, [u64; 2]>,
    /// The 2D curves a `DEFINITIONAL_REPRESENTATION` states, by its number.
    pub(super) definitions: BTreeMap<u64, Vec<u64>>,
    /// The pcurves a surface-curve wrapper lists.
    pub(super) wrappers: BTreeMap<u64, Vec<u64>>,
    /// The millimetres one unit of a numbered length entity is worth.
    pub(super) unit_scales: BTreeMap<u64, f64>,
    /// The radians one unit of a numbered angle entity is worth.
    pub(super) angle_unit_scales: BTreeMap<u64, f64>,
    /// A `CONVERSION_BASED_UNIT`: the `MEASURE_WITH_UNIT` that states its factor.
    pub(super) conversion: Option<u64>,
    /// A `CONVERSION_BASED_UNIT` with `PLANE_ANGLE_UNIT`: the `PLANE_ANGLE_MEASURE_WITH_UNIT` id.
    pub(super) angle_conversion: Option<u64>,
    /// Numbered length `CONVERSION_BASED_UNIT` id -> `MEASURE_WITH_UNIT` id.
    pub(super) conversion_units: BTreeMap<u64, u64>,
    /// Numbered angle `CONVERSION_BASED_UNIT` id -> `MEASURE_WITH_UNIT` id.
    pub(super) angle_conversion_units: BTreeMap<u64, u64>,
    /// Numbered `GLOBAL_UNIT_ASSIGNED_CONTEXT` id -> assigned unit entity ids.
    pub(super) context_units: BTreeMap<u64, Vec<u64>>,
    /// The value and unit a `MEASURE_WITH_UNIT` states, by its number.
    pub(super) measures: BTreeMap<u64, (f64, u64)>,
    /// `SHAPE_ASPECT` id -> `(name, description, of_shape)`.
    pub(super) shape_aspects: BTreeMap<u64, (String, String, u64)>,
    /// `DATUM_FEATURE` id -> `(name, description, of_shape)`.
    pub(super) datum_features: BTreeMap<u64, (String, String, u64)>,
    /// `DATUM` id -> `(name, description, of_shape, identification)`.
    pub(super) datums: BTreeMap<u64, (String, String, u64, String)>,
    /// `LENGTH_MEASURE_WITH_UNIT` id -> `(value, unit_ref)`.
    pub(super) length_measures: BTreeMap<u64, (f64, u64)>,
    /// `VALUE_REPRESENTATION_ITEM` id -> `(name, value)`.
    pub(super) value_items: BTreeMap<u64, (String, f64)>,
    /// Geometric tolerances in file order: `(kind, name, magnitude_ref, target_aspect_ref, datum_refs)`.
    pub(super) geometric_tolerances: Vec<(GeometricToleranceKind, String, u64, u64, Vec<u64>)>,
    /// Extended AP242 semantic PMI entity graph (all 8 characteristics, datum systems, modifiers).
    pub(super) ap242_pmi: pmi_ap242::Ap242PmiStore,
    pub(super) vertices: Vec<(u64, u64)>,
    pub(super) edges: Vec<EdgeEntity>,
    pub(super) oriented: BTreeMap<u64, (u64, bool)>,
    pub(super) loops: BTreeMap<u64, Vec<u64>>,
    pub(super) vertex_loops: BTreeMap<u64, u64>,
    pub(super) bounds: BTreeMap<u64, BoundEntity>,
    pub(super) faces: BTreeMap<u64, FaceEntity>,
    pub(super) shells: BTreeMap<u64, Vec<u64>>,
    pub(super) oriented_shells: BTreeMap<u64, (u64, bool)>,
    pub(super) solids: Vec<u64>,
    /// `MANIFOLD_SOLID_BREP` / `BREP_WITH_VOIDS` id -> shell / oriented shell ids.
    pub(super) solid_shells: BTreeMap<u64, Vec<u64>>,
    /// Shell refs from `SHELL_BASED_SURFACE_MODEL`.
    pub(super) surface_models: Vec<u64>,
    /// `SHELL_BASED_SURFACE_MODEL` id -> shell ids.
    pub(super) surface_model_shells: BTreeMap<u64, Vec<u64>>,
    /// `NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION` id -> representation item ids.
    pub(super) non_manifold_rep_items: BTreeMap<u64, Vec<u64>>,
    /// Curve / point refs from `GEOMETRIC_CURVE_SET`.
    pub(super) wire_items: Vec<u64>,
    /// `GEOMETRIC_CURVE_SET` id -> item ids.
    pub(super) wire_sets: BTreeMap<u64, Vec<u64>>,
    /// CAx-IF `COLOUR_RGB` id -> normalized `[r, g, b]`.
    pub(super) colors: BTreeMap<u64, [f64; 3]>,
    pub(super) fill_area_style_colours: BTreeMap<u64, u64>,
    pub(super) fill_area_styles: BTreeMap<u64, Vec<u64>>,
    pub(super) surface_style_fill_areas: BTreeMap<u64, u64>,
    pub(super) surface_side_styles: BTreeMap<u64, Vec<u64>>,
    pub(super) surface_style_usages: BTreeMap<u64, u64>,
    pub(super) presentation_style_assignments: BTreeMap<u64, Vec<u64>>,
    pub(super) styled_items: Vec<(Vec<u64>, u64)>,
    pub(super) unit: Option<Unit>,
    /// The tolerance the file states, when it states one.
    pub(super) stated_tolerance: Option<Tolerance>,
    pub(super) si_unit: Option<(String, String)>,
    /// Every entity as it was written, so the assembly pass can read the product chain without the
    /// typed parsers having to know about it.
    pub(super) records: BTreeMap<u64, (String, String)>,
    pub(super) omitted: Vec<String>,
    /// Complex relationship id -> ordered representation endpoints and item-defined transformation.
    pub(super) complex_transforms: BTreeMap<u64, ([u64; 2], u64)>,
    /// AP242 `COORDINATES_LIST` id -> 3D point list (1-based indexed in faces).
    pub(super) coordinates_lists: BTreeMap<u64, Vec<Point3>>,
    /// AP242 triangulated face id -> face triangle mesh.
    pub(super) tessellated_faces: BTreeMap<u64, TessellatedFaceEntity>,
    /// AP242 `TESSELLATED_SOLID` id -> triangulated face ids.
    pub(super) tessellated_solids: BTreeMap<u64, Vec<u64>>,
    pub(super) tessellated_solid_ids: Vec<u64>,
    /// `REPRESENTATION_MAP` id -> `(mapping_origin, mapped_representation)`.
    pub(super) representation_maps: BTreeMap<u64, (u64, u64)>,
    /// `MAPPED_ITEM` id -> `(mapping_source, mapping_target)`.
    pub(super) mapped_items: BTreeMap<u64, (u64, u64)>,
}

impl Part21 {
    /// Stage 1: parse Part 21 `HEADER` and `DATA`, including complex instances, and validate units.
    pub(super) fn parse(text: &str) -> Result<Self, StepError> {
        let part = Self::read(text)?;
        part.validate_units()?;
        Ok(part)
    }
    /// Read one header statement, keeping the unit the document was written in.
    pub(super) fn header(&mut self, statement: &str, line: usize) -> Result<(), StepError> {
        let keyword = statement.split('(').next().unwrap_or(statement).trim();
        match keyword {
            "ISO-10303-21" | "HEADER" | "ENDSEC" | "DATA" | "END-ISO-10303-21" | "FILE_NAME"
            | "FILE_SCHEMA" => Ok(()),
            "FILE_DESCRIPTION" => {
                // A file that does not say which unit the document was written in is in
                // millimetres, which is the file's own unit.
                let Some((_, described)) = statement.split_once(DESCRIPTION_UNIT) else {
                    return Ok(());
                };
                let code: String = described
                    .chars()
                    .take_while(|character| character.is_ascii_alphanumeric())
                    .collect();
                // A file may say what tolerance its body claims. Absent means the reader
                // derives one from the extent, which is what an older file implies.
                if let Some((_, stated)) = described.split_once(DESCRIPTION_TOLERANCE) {
                    let numbers: Vec<f64> = stated
                        .chars()
                        .take_while(|character| *character != '\'')
                        .collect::<String>()
                        .split(',')
                        .filter_map(|part| part.trim().parse::<f64>().ok())
                        .collect();
                    let [linear, angular, resolution] = numbers.as_slice() else {
                        return Err(StepError::Unsupported(format!(
                            "the file description states the tolerance `{stated}`, which is not \
                             three numbers"
                        )));
                    };
                    self.stated_tolerance = Some(
                        Tolerance::stated(*linear, *angular, *resolution).ok_or_else(|| {
                            StepError::Unsupported(format!(
                                "the file states a tolerance of {linear}, {angular}, \
                                 {resolution}, which is not a usable bound"
                            ))
                        })?,
                    );
                }
                self.unit = Some(Unit::parse(&code).ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "the file description names the unit `{code}`, which is not one of mm, \
                         cm, m or in"
                    ))
                })?);
                Ok(())
            }
            other => Err(StepError::Malformed {
                line,
                what: format!("`{other}` is not a header statement this subset reads"),
            }),
        }
    }

    /// Read one entity (simple or complex instance), refusing a name outside the subset by that name.
    pub(super) fn entity(
        &mut self,
        instance: ParsedInstance,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let (number, entity, arguments) = match instance {
            ParsedInstance::Simple {
                number,
                entity,
                arguments,
            } => (number, entity, arguments),
            ParsedInstance::Complex { number, parts } => {
                return self.complex_entity(number, &parts, line);
            }
        };
        self.records
            .insert(number, (entity.clone(), arguments.clone()));
        match entity.as_str() {
            "CARTESIAN_POINT" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let point = coordinates_of(items[0]).map_err(malformed)?;
                self.points.insert(number, point);
            }
            "DIRECTION" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let direction = direction_of(items[0]).map_err(malformed)?;
                self.directions.insert(number, direction);
            }
            "VECTOR" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let direction = reference_of(items[0]).map_err(malformed)?;
                let magnitude = number_of(items[1]).map_err(malformed)?;
                self.vectors.insert(number, (direction, magnitude));
            }
            "AXIS2_PLACEMENT_3D" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let placement = [
                    Some(reference_of(items[0]).map_err(malformed)?),
                    optional_reference_of(items[1]).map_err(malformed)?,
                    optional_reference_of(items[2]).map_err(malformed)?,
                ];
                self.placements.insert(number, placement);
            }
            "PARABOLA" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Parabola {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        focal_dist: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "HYPERBOLA" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let placement = reference_of(items[0]).map_err(malformed)?;
                let semi_axis = number_of(items[1]).map_err(malformed)?;
                let semi_imag_axis = number_of(items[2]).map_err(malformed)?;
                if !(semi_axis.is_finite()
                    && semi_imag_axis.is_finite()
                    && semi_axis > 0.0
                    && semi_imag_axis > 0.0)
                {
                    return Err(StepError::Unsupported(format!(
                        "HYPERBOLA #{number} must have positive finite semi-axes, got \
                         ({semi_axis}, {semi_imag_axis})"
                    )));
                }
                self.curves.push((
                    number,
                    CurveEntity::Hyperbola {
                        placement,
                        semi_axis,
                        semi_imag_axis,
                    },
                ));
            }
            "POLYLINE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Polyline {
                        points: references_of(items[0]).map_err(malformed)?,
                    },
                ));
            }
            "COMPOSITE_CURVE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::CompositeCurve {
                        segments: references_of(items[0]).map_err(malformed)?,
                    },
                ));
            }
            "COMPOSITE_CURVE_SEGMENT" => {
                let items = arguments_of(inside(&arguments));
                if items.len() < 3 {
                    return Err(malformed(
                        "COMPOSITE_CURVE_SEGMENT needs transition, same_sense, and parent_curve"
                            .to_owned(),
                    ));
                }
                let same_sense = flag_of(items[1]).map_err(malformed)?;
                let parent_curve = reference_of(items[2]).map_err(malformed)?;
                self.composite_segments
                    .insert(number, (same_sense, parent_curve));
            }
            "ELLIPSE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Ellipse {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        major: number_of(items[1]).map_err(malformed)?,
                        minor: number_of(items[2]).map_err(malformed)?,
                    },
                ));
            }
            "LINE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Line {
                        point: reference_of(items[0]).map_err(malformed)?,
                        vector: reference_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "B_SPLINE_CURVE_WITH_KNOTS" => {
                // `('',degree,control_points,curve_form,closed,self_intersect,multiplicities,knots)`
                let items = named(&arguments, 8).map_err(malformed)?;
                let degree = integer_of(items[0]).map_err(malformed)?;
                let control = references_of(items[1]).map_err(malformed)?;
                let multiplicities = integers_of(items[5]).map_err(malformed)?;
                let knots = numbers_of(items[6]).map_err(malformed)?;
                if multiplicities.len() != knots.len() {
                    return Err(malformed(
                        "a knot list and its multiplicities have different lengths".to_owned(),
                    ));
                }
                self.curves.push((
                    number,
                    CurveEntity::Nurbs {
                        degree,
                        control,
                        weights: None,
                        multiplicities,
                        knots,
                    },
                ));
            }
            "RATIONAL_B_SPLINE_CURVE" => {
                return Err(StepError::Unsupported(
                    "RATIONAL_B_SPLINE_CURVE must appear inside a Part 21 complex instance \
                     alongside B_SPLINE_CURVE and B_SPLINE_CURVE_WITH_KNOTS"
                        .to_owned(),
                ));
            }
            "RATIONAL_B_SPLINE_SURFACE" => {
                return Err(StepError::Unsupported(
                    "RATIONAL_B_SPLINE_SURFACE must appear inside a Part 21 complex instance \
                     alongside B_SPLINE_SURFACE and B_SPLINE_SURFACE_WITH_KNOTS"
                        .to_owned(),
                ));
            }
            "CIRCLE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Circle {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" => {
                // ISO 10303-42: `('',#curve_3d,(#pcurve,…),.PCURVE_S1.)`. A file written before the
                // pcurve list moved beside the curve states the associated surface as well —
                // `('',#curve_3d,#surface,(#pcurve,…),.PCURVE_S1.)` — and both are read.
                let items = named(&arguments, 2).map_err(malformed)?;
                let inner = reference_of(items[0]).map_err(malformed)?;
                let pcurves = if items[1].trim_start().starts_with('(') {
                    references_of(items[1]).map_err(malformed)?
                } else {
                    match items.get(2) {
                        Some(list) => references_of(list).map_err(malformed)?,
                        None => Vec::new(),
                    }
                };
                self.wrappers.insert(number, pcurves);
                self.curves.push((number, CurveEntity::Alias { inner }));
            }
            "PLANE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Plane {
                        placement: reference_of(items[0]).map_err(malformed)?,
                    },
                ));
            }
            "CYLINDRICAL_SURFACE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Cylinder {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "SURFACE_OF_LINEAR_EXTRUSION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Extrusion {
                        generator: reference_of(items[0]).map_err(malformed)?,
                        direction: reference_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "SPHERICAL_SURFACE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Sphere {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "CONICAL_SURFACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Cone {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        radius: number_of(items[1]).map_err(malformed)?,
                        angle: number_of(items[2]).map_err(malformed)?,
                    },
                ));
            }
            "B_SPLINE_SURFACE_WITH_KNOTS" => {
                let items = named(&arguments, 12).map_err(malformed)?;
                let degree_u = integer_of(items[0]).map_err(malformed)?;
                let degree_v = integer_of(items[1]).map_err(malformed)?;
                let control = references_of(items[2]).map_err(malformed)?;
                let multiplicities_u = integers_of(items[7]).map_err(malformed)?;
                let multiplicities_v = integers_of(items[8]).map_err(malformed)?;
                let knots_u = numbers_of(items[9]).map_err(malformed)?;
                let knots_v = numbers_of(items[10]).map_err(malformed)?;
                if multiplicities_u.len() != knots_u.len()
                    || multiplicities_v.len() != knots_v.len()
                {
                    return Err(malformed(
                        "a knot list and its multiplicities have different lengths".to_owned(),
                    ));
                }
                self.surfaces.push((
                    number,
                    SurfaceEntity::Nurbs {
                        degree_u,
                        degree_v,
                        control,
                        weights: None,
                        multiplicities_u,
                        multiplicities_v,
                        knots_u,
                        knots_v,
                    },
                ));
            }
            "VERTEX_POINT" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                self.vertices
                    .push((number, reference_of(items[0]).map_err(malformed)?));
            }
            "EDGE_CURVE" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                self.edges.push(EdgeEntity {
                    number,
                    vertices: [
                        reference_of(items[0]).map_err(malformed)?,
                        reference_of(items[1]).map_err(malformed)?,
                    ],
                    curve: reference_of(items[2]).map_err(malformed)?,
                    same_sense: flag_of(items[3]).map_err(malformed)?,
                });
            }
            "ORIENTED_EDGE" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                self.oriented.insert(
                    number,
                    (
                        reference_of(items[2]).map_err(malformed)?,
                        flag_of(items[3]).map_err(malformed)?,
                    ),
                );
            }
            "EDGE_LOOP" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let coedges = references_of(items[0]).map_err(malformed)?;
                self.loops.insert(number, coedges);
            }
            "VERTEX_LOOP" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let vertex = reference_of(items[0]).map_err(malformed)?;
                self.vertex_loops.insert(number, vertex);
            }
            "FACE_OUTER_BOUND" | "FACE_BOUND" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.bounds.insert(
                    number,
                    BoundEntity {
                        loop_of_coedges: reference_of(items[0]).map_err(malformed)?,
                        outer: entity == "FACE_OUTER_BOUND",
                        oriented: flag_of(items[1]).map_err(malformed)?,
                    },
                );
            }
            "ADVANCED_FACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let bounds = references_of(items[0]).map_err(malformed)?;
                self.faces.insert(
                    number,
                    FaceEntity {
                        bounds,
                        surface: reference_of(items[1]).map_err(malformed)?,
                        same_sense: flag_of(items[2]).map_err(malformed)?,
                    },
                );
            }
            "CLOSED_SHELL" | "OPEN_SHELL" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let faces = references_of(items[0]).map_err(malformed)?;
                self.shells.insert(number, faces);
            }
            "ORIENTED_CLOSED_SHELL" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.oriented_shells.insert(
                    number,
                    (
                        reference_of(items[1]).map_err(malformed)?,
                        flag_of(items[2]).map_err(malformed)?,
                    ),
                );
            }
            "MANIFOLD_SOLID_BREP" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let shell_ref = reference_of(items[0]).map_err(malformed)?;
                self.solids.push(shell_ref);
                self.solid_shells.insert(number, vec![shell_ref]);
            }
            "BREP_WITH_VOIDS" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let outer = reference_of(items[0]).map_err(malformed)?;
                let voids = references_of(items[1]).map_err(malformed)?;
                let mut all = Vec::with_capacity(1 + voids.len());
                all.push(outer);
                all.extend(voids);
                self.solids.extend(all.iter().copied());
                self.solid_shells.insert(number, all);
            }
            "SHELL_BASED_SURFACE_MODEL" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let shells = references_of(items[0]).map_err(malformed)?;
                self.surface_models.extend(shells.iter().copied());
                self.surface_model_shells.insert(number, shells);
            }
            "GEOMETRIC_CURVE_SET" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let refs = references_of(items[0]).map_err(malformed)?;
                self.wire_items.extend(refs.iter().copied());
                self.wire_sets.insert(number, refs);
            }
            "COLOUR_RGB" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let r = number_of(items[0]).map_err(malformed)?;
                let g = number_of(items[1]).map_err(malformed)?;
                let b = number_of(items[2]).map_err(malformed)?;
                self.colors.insert(number, [r, g, b]);
            }
            "FILL_AREA_STYLE_COLOUR" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let colour = reference_of(items[0]).map_err(malformed)?;
                self.fill_area_style_colours.insert(number, colour);
            }
            "FILL_AREA_STYLE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let refs = references_of(items[0]).map_err(malformed)?;
                self.fill_area_styles.insert(number, refs);
            }
            "SURFACE_STYLE_FILL_AREA" => {
                let items = arguments_of(inside(&arguments));
                let Some(first) = items.first() else {
                    return Err(malformed(
                        "SURFACE_STYLE_FILL_AREA missing fill_area_style".to_owned(),
                    ));
                };
                self.surface_style_fill_areas
                    .insert(number, reference_of(first).map_err(malformed)?);
            }
            "SURFACE_SIDE_STYLE" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let refs = references_of(items[0]).map_err(malformed)?;
                self.surface_side_styles.insert(number, refs);
            }
            "SURFACE_STYLE_USAGE" => {
                let items = arguments_of(inside(&arguments));
                if items.len() < 2 {
                    return Err(malformed(
                        "SURFACE_STYLE_USAGE needs side and style".to_owned(),
                    ));
                }
                self.surface_style_usages
                    .insert(number, reference_of(items[1]).map_err(malformed)?);
            }
            "PRESENTATION_STYLE_ASSIGNMENT" => {
                let items = arguments_of(inside(&arguments));
                let Some(first) = items.first() else {
                    return Err(malformed(
                        "PRESENTATION_STYLE_ASSIGNMENT missing styles".to_owned(),
                    ));
                };
                self.presentation_style_assignments
                    .insert(number, references_of(first).map_err(malformed)?);
            }
            "STYLED_ITEM" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let styles = references_of(items[0]).map_err(malformed)?;
                let item = reference_of(items[1]).map_err(malformed)?;
                self.styled_items.push((styles, item));
            }
            "APPLICATION_CONTEXT" | "MECHANICAL_CONTEXT" => {}
            "SI_UNIT" => self.si_unit_part(Some(number), &arguments, line)?,
            "MEASURE_WITH_UNIT" => self.measure(number, &arguments, line)?,
            "CONVERSION_BASED_UNIT" => self.conversion_unit(Some(number), &arguments, line)?,
            "DIMENSIONAL_EXPONENTS" => {}
            "SHAPE_ASPECT" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let desc = unquoted(items[0]);
                let of_shape = reference_of(items[1]).map_err(malformed)?;
                self.shape_aspects.insert(number, (name, desc, of_shape));
            }
            "DATUM_FEATURE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let desc = unquoted(items[0]);
                let of_shape = reference_of(items[1]).map_err(malformed)?;
                self.datum_features.insert(number, (name, desc, of_shape));
            }
            "DATUM" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let desc = unquoted(items[0]);
                let of_shape = reference_of(items[1]).map_err(malformed)?;
                let ident = unquoted(items[3]);
                self.datums.insert(number, (name, desc, of_shape, ident));
            }
            "LENGTH_MEASURE_WITH_UNIT" => {
                let items = arguments_of(inside(&arguments));
                if items.len() < 2 {
                    return Err(malformed(
                        "LENGTH_MEASURE_WITH_UNIT needs a value and a unit".to_owned(),
                    ));
                }
                let val = measure_value_of(items[0]).map_err(malformed)?;
                let unit_ref = reference_of(items[1]).map_err(malformed)?;
                self.length_measures.insert(number, (val, unit_ref));
                if val.is_finite() && val > 0.0 {
                    self.measures.insert(number, (val, unit_ref));
                }
            }
            "COORDINATES_LIST" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let coords = point_tuples_of(items[1]).map_err(malformed)?;
                self.coordinates_lists.insert(number, coords);
            }
            "COMPLEX_TRIANGULATED_FACE" => {
                let items = named(&arguments, 7).map_err(malformed)?;
                let coords_ref = reference_of(items[0]).map_err(malformed)?;
                let pnindex = if items[4].trim() == "$" || items[4].trim() == "()" {
                    Vec::new()
                } else {
                    integers_of(items[4]).map_err(malformed)?
                };
                let strips = index_tuples_of(items[5]).map_err(malformed)?;
                let fans = index_tuples_of(items[6]).map_err(malformed)?;
                let mut triangles = Vec::new();
                for strip in strips {
                    for i in 0..strip.len().saturating_sub(2) {
                        if i % 2 == 0 {
                            triangles.push([strip[i], strip[i + 1], strip[i + 2]]);
                        } else {
                            triangles.push([strip[i + 1], strip[i], strip[i + 2]]);
                        }
                    }
                }
                for fan in fans {
                    if fan.len() >= 3 {
                        for i in 1..fan.len() - 1 {
                            triangles.push([fan[0], fan[i], fan[i + 1]]);
                        }
                    }
                }
                self.tessellated_faces.insert(
                    number,
                    TessellatedFaceEntity {
                        coords_ref,
                        pnindex,
                        triangles,
                    },
                );
            }
            "TRIANGULATED_FACE" => {
                let items = named(&arguments, 6).map_err(malformed)?;
                let coords_ref = reference_of(items[0]).map_err(malformed)?;
                let pnindex = if items[4].trim() == "$" || items[4].trim() == "()" {
                    Vec::new()
                } else {
                    integers_of(items[4]).map_err(malformed)?
                };
                let raw_tris = index_tuples_of(items[5]).map_err(malformed)?;
                let triangles = raw_tris
                    .into_iter()
                    .filter(|t| t.len() >= 3)
                    .map(|t| [t[0], t[1], t[2]])
                    .collect();
                self.tessellated_faces.insert(
                    number,
                    TessellatedFaceEntity {
                        coords_ref,
                        pnindex,
                        triangles,
                    },
                );
            }
            "TRIANGULATED_SURFACE_SET" => {
                let items = named(&arguments, 5).map_err(malformed)?;
                let coords_ref = reference_of(items[0]).map_err(malformed)?;
                let pnindex = if items[3].trim() == "$" || items[3].trim() == "()" {
                    Vec::new()
                } else {
                    integers_of(items[3]).map_err(malformed)?
                };
                let raw_tris = index_tuples_of(items[4]).map_err(malformed)?;
                let triangles = raw_tris
                    .into_iter()
                    .filter(|t| t.len() >= 3)
                    .map(|t| [t[0], t[1], t[2]])
                    .collect();
                self.tessellated_faces.insert(
                    number,
                    TessellatedFaceEntity {
                        coords_ref,
                        pnindex,
                        triangles,
                    },
                );
            }
            "TESSELLATED_SOLID" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let faces = references_of(items[0]).map_err(malformed)?;
                self.tessellated_solids.insert(number, faces);
                self.tessellated_solid_ids.push(number);
            }
            "TESSELLATED_SHAPE_REPRESENTATION" => {}
            "VALUE_REPRESENTATION_ITEM" => {
                let items = named(&arguments, 1).map_err(malformed)?;
                let name = unquoted(named_item(&arguments));
                let val = measure_value_of(items[0]).map_err(malformed)?;
                self.value_items.insert(number, (name, val));
            }
            "FLATNESS_TOLERANCE" => {
                self.parse_geometric_tolerance(GeometricToleranceKind::Flatness, &arguments, line)?;
                pmi_ap242::record_legacy_simple_tolerance(
                    self,
                    GeometricToleranceKind::Flatness,
                    &arguments,
                    line,
                )?;
            }
            "PERPENDICULARITY_TOLERANCE" => {
                self.parse_geometric_tolerance(
                    GeometricToleranceKind::Perpendicularity,
                    &arguments,
                    line,
                )?;
                pmi_ap242::record_legacy_simple_tolerance(
                    self,
                    GeometricToleranceKind::Perpendicularity,
                    &arguments,
                    line,
                )?;
            }
            "POSITION_TOLERANCE" => {
                self.parse_geometric_tolerance(GeometricToleranceKind::Position, &arguments, line)?;
                pmi_ap242::record_legacy_simple_tolerance(
                    self,
                    GeometricToleranceKind::Position,
                    &arguments,
                    line,
                )?;
            }
            "PARALLELISM_TOLERANCE" => {
                self.parse_geometric_tolerance(
                    GeometricToleranceKind::Parallelism,
                    &arguments,
                    line,
                )?;
                pmi_ap242::record_legacy_simple_tolerance(
                    self,
                    GeometricToleranceKind::Parallelism,
                    &arguments,
                    line,
                )?;
            }
            "GEOMETRIC_TOLERANCE" => {
                self.parse_geometric_tolerance(GeometricToleranceKind::Flatness, &arguments, line)?;
                pmi_ap242::record_legacy_simple_tolerance(
                    self,
                    GeometricToleranceKind::Flatness,
                    &arguments,
                    line,
                )?;
            }
            "DATUM_REFERENCE_COMPARTMENT"
            | "DATUM_SYSTEM"
            | "CYLINDRICITY_TOLERANCE"
            | "CONCENTRICITY_TOLERANCE"
            | "CIRCULAR_RUNOUT_TOLERANCE"
            | "TOTAL_RUNOUT_TOLERANCE"
            | "SURFACE_PROFILE_TOLERANCE" => {
                pmi_ap242::parse_ap242_pmi_simple(self, number, entity.as_str(), &arguments, line)?;
            }
            "AXIS2_PLACEMENT_2D" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.placements2.insert(
                    number,
                    [
                        reference_of(items[0]).map_err(malformed)?,
                        reference_of(items[1]).map_err(malformed)?,
                    ],
                );
            }
            "AXIS1_PLACEMENT" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.axis1_placements.insert(
                    number,
                    [
                        reference_of(items[0]).map_err(malformed)?,
                        reference_of(items[1]).map_err(malformed)?,
                    ],
                );
            }
            "PCURVE" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let surface = reference_of(items[0]).map_err(malformed)?;
                let definition = reference_of(items[1]).map_err(malformed)?;
                self.pcurves.insert(number, [surface, definition]);
            }
            "DEFINITIONAL_REPRESENTATION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let curves = references_of(items[0]).map_err(malformed)?;
                self.definitions.insert(number, curves);
            }
            "OFFSET_CURVE_3D" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                let basis = reference_of(items[0]).map_err(malformed)?;
                let distance = number_of(items[1]).map_err(malformed)?;
                // ISO 10303-42 `self_intersect` is EXPRESS `LOGICAL` (.T., .F., or .U.).
                match items[2].trim() {
                    ".T." | ".F." | ".U." => {}
                    other => {
                        return Err(malformed(format!(
                            "expected LOGICAL (.T., .F., or .U.) for self_intersect, got `{other}`"
                        )));
                    }
                }
                let ref_direction = reference_of(items[3]).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Offset3d {
                        basis,
                        distance,
                        ref_direction,
                    },
                ));
            }
            "TRIMMED_CURVE" => {
                let items = named(&arguments, 5).map_err(malformed)?;
                let (p0, v0) = trim_select_of(items[1]).map_err(malformed)?;
                let (p1, v1) = trim_select_of(items[2]).map_err(malformed)?;
                self.curves.push((
                    number,
                    CurveEntity::Trimmed {
                        basis: reference_of(items[0]).map_err(malformed)?,
                        trims: [v0, v1],
                        trim_points: [p0, p1],
                        sense: flag_of(items[3]).map_err(malformed)?,
                    },
                ));
            }
            "TOROIDAL_SURFACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Torus {
                        placement: reference_of(items[0]).map_err(malformed)?,
                        major: number_of(items[1]).map_err(malformed)?,
                        minor: number_of(items[2]).map_err(malformed)?,
                    },
                ));
            }
            "DEGENERATE_TOROIDAL_SURFACE" => {
                let items = named(&arguments, 4).map_err(malformed)?;
                let placement = reference_of(items[0]).map_err(malformed)?;
                let major = number_of(items[1]).map_err(malformed)?;
                let minor = number_of(items[2]).map_err(malformed)?;
                let select_outer = flag_of(items[3]).map_err(malformed)?;
                if !select_outer {
                    return Err(StepError::Unsupported(format!(
                        "DEGENERATE_TOROIDAL_SURFACE #{number} selects the inner lemon lobe \
                         (select_outer = .F.), which this subset does not read"
                    )));
                }
                if !(major.is_finite() && minor.is_finite() && major > 0.0 && minor > 0.0) {
                    return Err(StepError::Unsupported(format!(
                        "DEGENERATE_TOROIDAL_SURFACE #{number} requires positive finite radii, \
                         got major={major}, minor={minor}"
                    )));
                }
                self.surfaces.push((
                    number,
                    SurfaceEntity::Torus {
                        placement,
                        major,
                        minor,
                    },
                ));
            }
            "REPRESENTATION_MAP" => {
                let items = arguments_of(inside(&arguments));
                if items.len() != 2 {
                    return Err(malformed(
                        "REPRESENTATION_MAP needs mapping_origin and mapped_representation"
                            .to_owned(),
                    ));
                }
                let origin = reference_of(items[0]).map_err(malformed)?;
                let mapped_rep = reference_of(items[1]).map_err(malformed)?;
                self.representation_maps
                    .insert(number, (origin, mapped_rep));
            }
            "MAPPED_ITEM" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let source = reference_of(items[0]).map_err(malformed)?;
                let target = reference_of(items[1]).map_err(malformed)?;
                self.mapped_items.insert(number, (source, target));
            }
            "SURFACE_OF_REVOLUTION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Revolution {
                        generator: reference_of(items[0]).map_err(malformed)?,
                        axis: reference_of(items[1]).map_err(malformed)?,
                    },
                ));
            }
            "OFFSET_SURFACE" => {
                let items = named(&arguments, 3).map_err(malformed)?;
                let basis_surface = reference_of(items[0]).map_err(malformed)?;
                let distance = number_of(items[1]).map_err(malformed)?;
                if !distance.is_finite() {
                    return Err(malformed(
                        "OFFSET_SURFACE distance must be finite".to_owned(),
                    ));
                }
                let _self_intersect = flag_of(items[2]).map_err(malformed)?;
                self.surfaces.push((
                    number,
                    SurfaceEntity::Offset {
                        basis_surface,
                        distance,
                    },
                ));
            }
            "LENGTH_UNIT"
            | "NAMED_UNIT"
            | "PLANE_ANGLE_UNIT"
            | "SOLID_ANGLE_UNIT"
            | "MASS_UNIT"
            | "AREA_UNIT"
            | "VOLUME_UNIT"
            | "TIME_UNIT"
            | "FORCE_UNIT"
            | "ELECTRIC_CURRENT_UNIT"
            | "THERMODYNAMIC_TEMPERATURE_UNIT"
            | "AMOUNT_OF_SUBSTANCE_UNIT"
            | "LUMINOUS_INTENSITY_UNIT"
            | "RATIO_UNIT"
            | "MASS_MEASURE_WITH_UNIT"
            | "AREA_MEASURE_WITH_UNIT"
            | "VOLUME_MEASURE_WITH_UNIT"
            | "TIME_MEASURE_WITH_UNIT"
            | "RATIO_MEASURE_WITH_UNIT" => {}
            "PLANE_ANGLE_MEASURE_WITH_UNIT" => self.measure(number, &arguments, line)?,
            "GEOMETRIC_REPRESENTATION_CONTEXT" => {}
            "PARAMETRIC_REPRESENTATION_CONTEXT" => {}
            "REPRESENTATION_CONTEXT" => {}
            "GLOBAL_UNIT_ASSIGNED_CONTEXT" => {
                self.record_context_units(number, &arguments, line)?;
            }
            "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT" => {}
            "MANIFOLD_SURFACE_SHAPE_REPRESENTATION" => {}
            "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION" => {
                let items = named(&arguments, 2).map_err(malformed)?;
                let rep_items = references_of(items[0]).map_err(malformed)?;
                self.non_manifold_rep_items.insert(number, rep_items);
            }
            "GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION" => {}
            other if is_metadata(other) => self.record_metadata_color(other, number, &arguments),
            other => {
                return Err(StepError::Unknown {
                    entity: other.to_owned(),
                });
            }
        }
        Ok(())
    }

    pub(super) fn record_metadata_color(&mut self, kind: &str, number: u64, arguments: &str) {
        if kind == "DRAUGHTING_PRE_DEFINED_COLOUR" {
            let name = unquoted(named_item(arguments)).to_ascii_lowercase();
            if let Some(rgb) = predefined_step_color(&name) {
                self.colors.insert(number, rgb);
            }
        }
    }

    pub(super) fn complex_entity(
        &mut self,
        number: u64,
        parts: &[(String, String)],
        line: usize,
    ) -> Result<(), StepError> {
        if pmi_ap242::parse_ap242_pmi_complex(self, parts, line)? {
            return Ok(());
        }
        let malformed = |what: String| StepError::Malformed { line, what };
        let mut is_curve = false;
        let mut is_surface = false;
        let mut b_spline_curve: Option<&str> = None;
        let mut b_spline_curve_knots: Option<&str> = None;
        let mut rational_curve: Option<&str> = None;
        let mut b_spline_surface: Option<&str> = None;
        let mut b_spline_surface_knots: Option<&str> = None;
        let mut rational_surface: Option<&str> = None;
        let has_angle_unit = parts
            .iter()
            .any(|(name, _)| matches!(name.as_str(), "PLANE_ANGLE_UNIT" | "SOLID_ANGLE_UNIT"));
        let has_length_unit = parts.iter().any(|(name, _)| name == "LENGTH_UNIT");
        let has_other_unit = parts.iter().any(|(name, _)| {
            matches!(
                name.as_str(),
                "MASS_UNIT"
                    | "AREA_UNIT"
                    | "VOLUME_UNIT"
                    | "TIME_UNIT"
                    | "FORCE_UNIT"
                    | "ELECTRIC_CURRENT_UNIT"
                    | "THERMODYNAMIC_TEMPERATURE_UNIT"
                    | "AMOUNT_OF_SUBSTANCE_UNIT"
                    | "LUMINOUS_INTENSITY_UNIT"
                    | "RATIO_UNIT"
            )
        });

        for (name, args) in parts {
            match name.as_str() {
                "REPRESENTATION_ITEM" | "GEOMETRIC_REPRESENTATION_ITEM" => {}
                "CURVE" | "BOUNDED_CURVE" => is_curve = true,
                "B_SPLINE_CURVE" => {
                    is_curve = true;
                    b_spline_curve = Some(args.as_str());
                }
                "B_SPLINE_CURVE_WITH_KNOTS" => {
                    is_curve = true;
                    b_spline_curve_knots = Some(args.as_str());
                }
                "RATIONAL_B_SPLINE_CURVE" => {
                    is_curve = true;
                    rational_curve = Some(args.as_str());
                }
                "SURFACE" | "BOUNDED_SURFACE" => is_surface = true,
                "B_SPLINE_SURFACE" => {
                    is_surface = true;
                    b_spline_surface = Some(args.as_str());
                }
                "B_SPLINE_SURFACE_WITH_KNOTS" => {
                    is_surface = true;
                    b_spline_surface_knots = Some(args.as_str());
                }
                "RATIONAL_B_SPLINE_SURFACE" => {
                    is_surface = true;
                    rational_surface = Some(args.as_str());
                }
                // Units and representation contexts are complex instances too; their parts were
                // read above, and they carry no geometry of their own.
                "SI_UNIT" => {
                    if !has_other_unit || has_length_unit || has_angle_unit {
                        self.si_unit_part(Some(number), args, line)?;
                    }
                }
                "CONVERSION_BASED_UNIT" => {
                    if has_angle_unit && !has_length_unit {
                        let items = named(args, 1).map_err(malformed)?;
                        let measure = reference_of(items[0]).map_err(malformed)?;
                        self.angle_conversion_unit(Some(number), measure)?;
                    } else if has_other_unit && !has_length_unit {
                        // Non-length physical conversion unit (e.g. MASS_UNIT gram -> kg).
                    } else if !has_angle_unit || has_length_unit {
                        self.conversion_unit(Some(number), args, line)?;
                    }
                }
                "MEASURE_WITH_UNIT" => self.measure(number, args, line)?,
                "LENGTH_UNIT"
                | "NAMED_UNIT"
                | "PLANE_ANGLE_UNIT"
                | "SOLID_ANGLE_UNIT"
                | "MASS_UNIT"
                | "AREA_UNIT"
                | "VOLUME_UNIT"
                | "TIME_UNIT"
                | "FORCE_UNIT"
                | "ELECTRIC_CURRENT_UNIT"
                | "THERMODYNAMIC_TEMPERATURE_UNIT"
                | "AMOUNT_OF_SUBSTANCE_UNIT"
                | "LUMINOUS_INTENSITY_UNIT"
                | "RATIO_UNIT"
                | "TESSELLATED_SHAPE_REPRESENTATION" => {}
                "PLANE_ANGLE_MEASURE_WITH_UNIT" => self.measure(number, args, line)?,
                "GEOMETRIC_REPRESENTATION_CONTEXT" => {}
                "PARAMETRIC_REPRESENTATION_CONTEXT" => {}
                "REPRESENTATION_CONTEXT" => {}
                "GLOBAL_UNIT_ASSIGNED_CONTEXT" => {
                    self.record_context_units(number, args, line)?;
                }
                "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT" => {}
                "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION" => {
                    let items = arguments_of(inside(args));
                    let transform_item = if items.len() >= 5 {
                        items[4]
                    } else {
                        items.first().copied().unwrap_or("")
                    };
                    let transform = reference_of(transform_item).map_err(malformed)?;
                    let (_, relationship) = parts
                        .iter()
                        .find(|(name, _)| name == "REPRESENTATION_RELATIONSHIP")
                        .ok_or_else(|| {
                            malformed("missing REPRESENTATION_RELATIONSHIP endpoints".into())
                        })?;
                    let endpoints = named(relationship, 3).map_err(malformed)?;
                    self.complex_transforms.insert(
                        number,
                        (
                            [
                                reference_of(endpoints[1]).map_err(malformed)?,
                                reference_of(endpoints[2]).map_err(malformed)?,
                            ],
                            transform,
                        ),
                    );
                }
                "REPRESENTATION_RELATIONSHIP" | "SHAPE_REPRESENTATION_RELATIONSHIP" => {}
                other if is_metadata(other) => {}
                other => {
                    return Err(StepError::Unknown {
                        entity: other.to_owned(),
                    });
                }
            }
        }

        if is_curve && is_surface {
            return Err(StepError::Unsupported(format!(
                "complex instance #{number} states both a curve and a surface"
            )));
        }

        if is_curve {
            let weights = match rational_curve {
                Some(args) => Some(numbers_nested_of(args).map_err(malformed)?),
                None => None,
            };
            let (degree, control, multiplicities, knots) =
                match (b_spline_curve, b_spline_curve_knots) {
                    (Some(curve_args), Some(knot_args)) => {
                        let c = partial_items(curve_args, 5).map_err(malformed)?;
                        let k = partial_items(knot_args, 2).map_err(malformed)?;
                        (
                            integer_of(c[0]).map_err(malformed)?,
                            references_of(c[1]).map_err(malformed)?,
                            integers_of(k[0]).map_err(malformed)?,
                            numbers_of(k[1]).map_err(malformed)?,
                        )
                    }
                    // A complex instance this writer emits states the whole curve in one partial entity,
                    // with its trailing name argument; the standard split form is read above.
                    (None, Some(knot_args)) => {
                        let k = partial_items(knot_args, 8).map_err(malformed)?;
                        (
                            integer_of(k[0]).map_err(malformed)?,
                            references_of(k[1]).map_err(malformed)?,
                            integers_of(k[5]).map_err(malformed)?,
                            numbers_of(k[6]).map_err(malformed)?,
                        )
                    }
                    _ => {
                        return Err(malformed(
                            "complex curve instance missing B_SPLINE_CURVE_WITH_KNOTS".to_owned(),
                        ));
                    }
                };
            if multiplicities.len() != knots.len() {
                return Err(malformed(
                    "a knot list and its multiplicities have different lengths".to_owned(),
                ));
            }
            self.curves.push((
                number,
                CurveEntity::Nurbs {
                    degree,
                    control,
                    weights,
                    multiplicities,
                    knots,
                },
            ));
            return Ok(());
        }

        if is_surface {
            let weights = match rational_surface {
                Some(args) => Some(numbers_nested_of(args).map_err(malformed)?),
                None => None,
            };
            let (degree_u, degree_v, control, multiplicities_u, multiplicities_v, knots_u, knots_v) =
                match (b_spline_surface, b_spline_surface_knots) {
                    (Some(surface_args), Some(knot_args)) => {
                        let s = partial_items(surface_args, 7).map_err(malformed)?;
                        let k = partial_items(knot_args, 4).map_err(malformed)?;
                        (
                            integer_of(s[0]).map_err(malformed)?,
                            integer_of(s[1]).map_err(malformed)?,
                            references_of(s[2]).map_err(malformed)?,
                            integers_of(k[0]).map_err(malformed)?,
                            integers_of(k[1]).map_err(malformed)?,
                            numbers_of(k[2]).map_err(malformed)?,
                            numbers_of(k[3]).map_err(malformed)?,
                        )
                    }
                    (None, Some(knot_args)) => {
                        let k = partial_items(knot_args, 12).map_err(malformed)?;
                        (
                            integer_of(k[0]).map_err(malformed)?,
                            integer_of(k[1]).map_err(malformed)?,
                            references_of(k[2]).map_err(malformed)?,
                            integers_of(k[7]).map_err(malformed)?,
                            integers_of(k[8]).map_err(malformed)?,
                            numbers_of(k[9]).map_err(malformed)?,
                            numbers_of(k[10]).map_err(malformed)?,
                        )
                    }
                    _ => {
                        return Err(malformed(
                            "complex surface instance missing B_SPLINE_SURFACE_WITH_KNOTS"
                                .to_owned(),
                        ));
                    }
                };
            if multiplicities_u.len() != knots_u.len() || multiplicities_v.len() != knots_v.len() {
                return Err(malformed(
                    "a knot list and its multiplicities have different lengths".to_owned(),
                ));
            }
            self.surfaces.push((
                number,
                SurfaceEntity::Nurbs {
                    degree_u,
                    degree_v,
                    control,
                    weights,
                    multiplicities_u,
                    multiplicities_v,
                    knots_u,
                    knots_v,
                },
            ));
            return Ok(());
        }

        Ok(())
    }
}
