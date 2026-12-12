use super::*;

// --- Tracked Runtime Values ---

#[derive(Clone, Debug)]
pub(super) enum ScalarOrigin {
    DirectLiteral {
        line: usize,
        byte_start: usize,
        byte_end: usize,
    },
    SingleVar {
        name: String,
        def_line: usize,
        byte_start: usize,
        byte_end: usize,
    },
    Formula {
        expr: String,
        line: usize,
    },
    Loop {
        loop_line: usize,
        expr: String,
    },
}

#[derive(Clone, Debug)]
pub(super) struct TrackedScalar {
    pub(super) value: f64,
    pub(super) origin: ScalarOrigin,
    /// Canonical `cadio_model::expression` text if expressible via document parameters.
    pub(super) model_expr: Option<String>,
    /// Whether this expression references at least one document parameter.
    pub(super) refs_param: bool,
}

impl TrackedScalar {
    pub(super) fn to_ownership(
        &self,
        active_loop: Option<usize>,
        fallback_expr: &str,
    ) -> AstOwnership {
        if let Some(loop_line) = active_loop {
            return AstOwnership::LoopLocked {
                loop_line,
                expr: fallback_expr.to_owned(),
                value: self.value,
            };
        }
        match &self.origin {
            ScalarOrigin::DirectLiteral {
                line,
                byte_start,
                byte_end,
            } => AstOwnership::DirectLiteral {
                line: *line,
                byte_start: *byte_start,
                byte_end: *byte_end,
                value: self.value,
            },
            ScalarOrigin::SingleVar {
                name,
                def_line,
                byte_start,
                byte_end,
            } => AstOwnership::SingleVar {
                name: name.clone(),
                def_line: *def_line,
                byte_start: *byte_start,
                byte_end: *byte_end,
                value: self.value,
            },
            ScalarOrigin::Formula { expr, line } => AstOwnership::FormulaLocked {
                expr: expr.clone(),
                line: *line,
                value: self.value,
            },
            ScalarOrigin::Loop { loop_line, expr } => AstOwnership::LoopLocked {
                loop_line: *loop_line,
                expr: expr.clone(),
                value: self.value,
            },
        }
    }

    pub(super) fn implicit(
        value: f64,
        label: &str,
        line: usize,
        active_loop: Option<usize>,
    ) -> Self {
        Self {
            value,
            origin: match active_loop {
                Some(loop_line) => ScalarOrigin::Loop {
                    loop_line,
                    expr: label.to_owned(),
                },
                None => ScalarOrigin::Formula {
                    expr: label.to_owned(),
                    line,
                },
            },
            model_expr: None,
            refs_param: false,
        }
    }

    pub(super) fn as_binding_expr(&self) -> Option<String> {
        if self.refs_param {
            self.model_expr.clone()
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct FieldRecordEntry {
    pub(super) json_key: String,
    pub(super) ownership: AstOwnership,
    pub(super) binding_expr: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct FeatureMeta {
    pub(super) line: usize,
    pub(super) fields: Vec<FieldRecordEntry>,
}

#[derive(Clone, Debug)]
pub(super) struct ExplicitBind {
    pub(super) target: String,
    pub(super) expr: String,
    pub(super) line: usize,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedPart {
    pub(super) part: Part,
    pub(super) feature_metas: Vec<FeatureMeta>,
    pub(super) explicit_binds: Vec<ExplicitBind>,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedAssembly {
    pub(super) assembly: Assembly,
    pub(super) occurrence_metas: Vec<FeatureMeta>,
    pub(super) fit_metas: Vec<FeatureMeta>,
    pub(super) mate_metas: Vec<FeatureMeta>,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedTopologyAnchor {
    pub(super) anchor: TopologyAnchor,
    pub(super) origin: [TrackedScalar; 3],
    pub(super) normal: [TrackedScalar; 3],
    pub(super) ref_axis: [TrackedScalar; 3],
}

impl TrackedTopologyAnchor {
    pub(super) fn from_tracked(
        entity: String,
        origin: [TrackedScalar; 3],
        normal: [TrackedScalar; 3],
        ref_axis: [TrackedScalar; 3],
        label: String,
    ) -> Self {
        let anchor = TopologyAnchor::new(
            entity,
            [origin[0].value, origin[1].value, origin[2].value],
            [normal[0].value, normal[1].value, normal[2].value],
            [ref_axis[0].value, ref_axis[1].value, ref_axis[2].value],
            label,
        );
        Self {
            anchor,
            origin,
            normal,
            ref_axis,
        }
    }

    pub(super) fn fields(&self, role: &str, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
        let mut out = Vec::with_capacity(9);
        for (vec_name, arr) in [
            ("origin", &self.origin),
            ("normal", &self.normal),
            ("ref_axis", &self.ref_axis),
        ] {
            for (idx, scalar) in arr.iter().enumerate() {
                let json_key = format!("{role}.{vec_name}[{idx}]");
                out.push(FieldRecordEntry {
                    ownership: scalar.to_ownership(active_loop, &json_key),
                    binding_expr: scalar.as_binding_expr(),
                    json_key,
                });
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub(super) enum TrackedMateKind {
    Coincident,
    Concentric,
    Parallel,
    Perpendicular,
    Distance {
        value: TrackedScalar,
    },
    Angle {
        degrees: TrackedScalar,
    },
    Fastened {
        offset: Box<[TrackedScalar; 3]>,
        angles: Box<[TrackedScalar; 3]>,
    },
    Revolute {
        angle: TrackedScalar,
    },
    Slider {
        offset: TrackedScalar,
    },
}

impl TrackedMateKind {
    pub(super) fn to_mate_kind(&self) -> MateKind {
        match self {
            TrackedMateKind::Coincident => MateKind::Coincident,
            TrackedMateKind::Concentric => MateKind::Concentric,
            TrackedMateKind::Parallel => MateKind::Parallel,
            TrackedMateKind::Perpendicular => MateKind::Perpendicular,
            TrackedMateKind::Distance { value } => MateKind::Distance { value: value.value },
            TrackedMateKind::Angle { degrees } => MateKind::Angle {
                degrees: degrees.value,
            },
            TrackedMateKind::Fastened { offset, angles } => MateKind::Fastened {
                offset: [offset[0].value, offset[1].value, offset[2].value],
                angles: [angles[0].value, angles[1].value, angles[2].value],
            },
            TrackedMateKind::Revolute { angle } => MateKind::Revolute { angle: angle.value },
            TrackedMateKind::Slider { offset } => MateKind::Slider {
                offset: offset.value,
            },
        }
    }

    pub(super) fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
        let entry = |json_key: String, scalar: &TrackedScalar| FieldRecordEntry {
            ownership: scalar.to_ownership(active_loop, &json_key),
            binding_expr: scalar.as_binding_expr(),
            json_key,
        };
        match self {
            TrackedMateKind::Coincident
            | TrackedMateKind::Concentric
            | TrackedMateKind::Parallel
            | TrackedMateKind::Perpendicular => Vec::new(),
            TrackedMateKind::Distance { value } => vec![entry("kind.value".to_owned(), value)],
            TrackedMateKind::Angle { degrees } => vec![entry("kind.degrees".to_owned(), degrees)],
            TrackedMateKind::Revolute { angle } => vec![entry("kind.angle".to_owned(), angle)],
            TrackedMateKind::Slider { offset } => vec![entry("kind.offset".to_owned(), offset)],
            TrackedMateKind::Fastened { offset, angles } => {
                let mut out = Vec::with_capacity(6);
                for (idx, scalar) in offset.iter().enumerate() {
                    out.push(entry(format!("kind.offset[{idx}]"), scalar));
                }
                for (idx, scalar) in angles.iter().enumerate() {
                    out.push(entry(format!("kind.angles[{idx}]"), scalar));
                }
                out
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedPlacement {
    pub(super) placement: Placement,
    pub(super) x: TrackedScalar,
    pub(super) y: TrackedScalar,
    pub(super) z: TrackedScalar,
    pub(super) spin: TrackedScalar,
    pub(super) tilt: TrackedScalar,
    pub(super) roll: TrackedScalar,
}

impl TrackedPlacement {
    pub(super) fn origin_at(line: usize, active_loop: Option<usize>) -> Self {
        Self {
            placement: Placement::origin(),
            x: TrackedScalar::implicit(0.0, "Placement::origin() (implicit x)", line, active_loop),
            y: TrackedScalar::implicit(0.0, "Placement::origin() (implicit y)", line, active_loop),
            z: TrackedScalar::implicit(0.0, "Placement::origin() (implicit z)", line, active_loop),
            spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
            tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
            roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
        }
    }

    pub(super) fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
        [
            ("x", &self.x),
            ("y", &self.y),
            ("z", &self.z),
            ("spin", &self.spin),
            ("tilt", &self.tilt),
            ("roll", &self.roll),
        ]
        .into_iter()
        .map(|(key, scalar)| FieldRecordEntry {
            json_key: key.to_owned(),
            ownership: scalar.to_ownership(active_loop, key),
            binding_expr: scalar.as_binding_expr(),
        })
        .collect()
    }
}

#[derive(Clone, Debug)]
pub(super) enum TrackedArcTarget {
    SketchArc(usize),
    ProjectedCircle {
        index: usize,
        x: TrackedScalar,
        y: TrackedScalar,
    },
}

impl TrackedArcTarget {
    pub(super) fn to_arc_target(&self) -> ArcTarget {
        match self {
            TrackedArcTarget::SketchArc(seg) => ArcTarget::SketchArc(*seg),
            TrackedArcTarget::ProjectedCircle { index, x, y } => ArcTarget::ProjectedCircle {
                index: *index,
                center: [x.value, y.value],
            },
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum TrackedConstraint {
    Fixed {
        vertex: usize,
        x: TrackedScalar,
        y: TrackedScalar,
    },
    Horizontal {
        segment: usize,
    },
    Vertical {
        segment: usize,
    },
    Distance {
        a: usize,
        b: usize,
        value: TrackedScalar,
    },
    Parallel {
        a: usize,
        b: usize,
    },
    Perpendicular {
        a: usize,
        b: usize,
    },
    Equal {
        a: usize,
        b: usize,
    },
    Concentric {
        a: usize,
        b: TrackedArcTarget,
    },
    Tangent {
        line: usize,
        arc: usize,
    },
    Radius {
        arc: usize,
        value: TrackedScalar,
    },
}

impl TrackedConstraint {
    pub(super) fn apply_to_builder(&self, builder: &mut ConstraintBuilder) {
        match self {
            TrackedConstraint::Fixed { vertex, x, y } => {
                builder.fixed(*vertex, x.value, y.value);
            }
            TrackedConstraint::Horizontal { segment } => {
                builder.horizontal(*segment);
            }
            TrackedConstraint::Vertical { segment } => {
                builder.vertical(*segment);
            }
            TrackedConstraint::Distance { a, b, value } => {
                builder.distance(*a, *b, value.value);
            }
            TrackedConstraint::Parallel { a, b } => {
                builder.parallel(*a, *b);
            }
            TrackedConstraint::Perpendicular { a, b } => {
                builder.perpendicular(*a, *b);
            }
            TrackedConstraint::Equal { a, b } => {
                builder.equal(*a, *b);
            }
            TrackedConstraint::Concentric { a, b } => {
                builder.concentric(*a, b.to_arc_target());
            }
            TrackedConstraint::Tangent { line, arc } => {
                builder.tangent(*line, *arc);
            }
            TrackedConstraint::Radius { arc, value } => {
                builder.radius(*arc, value.value);
            }
        }
    }

    pub(super) fn push_fields(
        &self,
        idx: usize,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        match self {
            TrackedConstraint::Fixed { x, y, .. } => {
                out.push(FieldRecordEntry {
                    json_key: format!("constraints[{idx}].x"),
                    ownership: x.to_ownership(active_loop, "x"),
                    binding_expr: x.as_binding_expr(),
                });
                out.push(FieldRecordEntry {
                    json_key: format!("constraints[{idx}].y"),
                    ownership: y.to_ownership(active_loop, "y"),
                    binding_expr: y.as_binding_expr(),
                });
            }
            TrackedConstraint::Distance { value, .. } | TrackedConstraint::Radius { value, .. } => {
                out.push(FieldRecordEntry {
                    json_key: format!("constraints[{idx}].value"),
                    ownership: value.to_ownership(active_loop, "value"),
                    binding_expr: value.as_binding_expr(),
                });
            }
            TrackedConstraint::Concentric {
                b: TrackedArcTarget::ProjectedCircle { x, y, .. },
                ..
            } => {
                out.push(FieldRecordEntry {
                    json_key: format!("constraints[{idx}].b.projected_circle.center.x"),
                    ownership: x.to_ownership(active_loop, "x"),
                    binding_expr: x.as_binding_expr(),
                });
                out.push(FieldRecordEntry {
                    json_key: format!("constraints[{idx}].b.projected_circle.center.y"),
                    ownership: y.to_ownership(active_loop, "y"),
                    binding_expr: y.as_binding_expr(),
                });
            }
            TrackedConstraint::Horizontal { .. }
            | TrackedConstraint::Vertical { .. }
            | TrackedConstraint::Parallel { .. }
            | TrackedConstraint::Perpendicular { .. }
            | TrackedConstraint::Equal { .. }
            | TrackedConstraint::Tangent { .. }
            | TrackedConstraint::Concentric {
                b: TrackedArcTarget::SketchArc(_),
                ..
            } => {}
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedSketch {
    pub(super) plane: Plane,
    pub(super) datum_plane: Option<String>,
    pub(super) at: Option<TrackedScalar>,
    pub(super) name: Option<String>,
    pub(super) points: Vec<[TrackedScalar; 2]>,
    pub(super) arcs: Vec<(usize, [TrackedScalar; 2])>,
    pub(super) dimensions: Vec<(usize, String, TrackedScalar)>,
    pub(super) holes: Vec<Vec<[TrackedScalar; 2]>>,
    pub(super) size: Option<(TrackedScalar, TrackedScalar)>,
    pub(super) constraints: Vec<TrackedConstraint>,
    pub(super) init_line: usize,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub(super) enum TrackedPlaneRef {
    Named(String),
    Explicit {
        origin: [TrackedScalar; 3],
        normal: [TrackedScalar; 3],
        x_axis: Option<[TrackedScalar; 3]>,
    },
}

impl TrackedPlaneRef {
    pub(super) fn to_plane_ref(&self) -> PlaneRef {
        match self {
            TrackedPlaneRef::Named(name) => PlaneRef::Named(name.clone()),
            TrackedPlaneRef::Explicit {
                origin,
                normal,
                x_axis,
            } => PlaneRef::Explicit(ExplicitPlane {
                origin: [origin[0].value, origin[1].value, origin[2].value],
                normal: [normal[0].value, normal[1].value, normal[2].value],
                x_axis: x_axis
                    .as_ref()
                    .map(|ax| [ax[0].value, ax[1].value, ax[2].value]),
            }),
        }
    }

    pub(super) fn push_fields(
        &self,
        prefix: &str,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        if let TrackedPlaneRef::Explicit {
            origin,
            normal,
            x_axis,
        } = self
        {
            push_vec3_fields(&format!("{prefix}.origin"), origin, active_loop, out);
            push_vec3_fields(&format!("{prefix}.normal"), normal, active_loop, out);
            if let Some(ax) = x_axis {
                push_vec3_fields(&format!("{prefix}.x_axis"), ax, active_loop, out);
            }
        }
    }
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub(super) enum TrackedDirectionRef {
    Named(String),
    Vector([TrackedScalar; 3]),
}

impl TrackedDirectionRef {
    pub(super) fn to_direction_ref(&self) -> DirectionRef {
        match self {
            TrackedDirectionRef::Named(name) => DirectionRef::Named(name.clone()),
            TrackedDirectionRef::Vector(vec) => {
                DirectionRef::Vector([vec[0].value, vec[1].value, vec[2].value])
            }
        }
    }

    pub(super) fn push_fields(
        &self,
        prefix: &str,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        if let TrackedDirectionRef::Vector(vec) = self {
            push_vec3_fields(prefix, vec, active_loop, out);
        }
    }
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub(super) enum TrackedSweepCurve {
    Line {
        start: [TrackedScalar; 3],
        end: [TrackedScalar; 3],
    },
    Circle {
        centre: [TrackedScalar; 3],
        normal: [TrackedScalar; 3],
        radius: TrackedScalar,
        start: TrackedScalar,
        span: TrackedScalar,
    },
    Ellipse {
        centre: [TrackedScalar; 3],
        normal: [TrackedScalar; 3],
        x_axis: [TrackedScalar; 3],
        major: TrackedScalar,
        minor: TrackedScalar,
        start: TrackedScalar,
        span: TrackedScalar,
    },
    Nurbs {
        degree: usize,
        control: Vec<[TrackedScalar; 3]>,
        weights: Vec<TrackedScalar>,
        knots: Vec<TrackedScalar>,
    },
}

impl TrackedSweepCurve {
    pub(super) fn to_sweep_curve(&self) -> SweepCurve {
        match self {
            TrackedSweepCurve::Line { start, end } => SweepCurve::Line {
                start: [start[0].value, start[1].value, start[2].value],
                end: [end[0].value, end[1].value, end[2].value],
            },
            TrackedSweepCurve::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => SweepCurve::Circle {
                centre: [centre[0].value, centre[1].value, centre[2].value],
                normal: [normal[0].value, normal[1].value, normal[2].value],
                radius: radius.value,
                start: start.value,
                span: span.value,
            },
            TrackedSweepCurve::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => SweepCurve::Ellipse {
                centre: [centre[0].value, centre[1].value, centre[2].value],
                normal: [normal[0].value, normal[1].value, normal[2].value],
                x_axis: [x_axis[0].value, x_axis[1].value, x_axis[2].value],
                major: major.value,
                minor: minor.value,
                start: start.value,
                span: span.value,
            },
            TrackedSweepCurve::Nurbs {
                degree,
                control,
                weights,
                knots,
            } => SweepCurve::Nurbs {
                degree: *degree,
                control: control
                    .iter()
                    .map(|p| [p[0].value, p[1].value, p[2].value])
                    .collect(),
                weights: weights.iter().map(|w| w.value).collect(),
                knots: knots.iter().map(|k| k.value).collect(),
            },
        }
    }

    pub(super) fn push_fields(
        &self,
        prefix: &str,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        match self {
            TrackedSweepCurve::Line { start, end } => {
                push_vec3_fields(&format!("{prefix}.start"), start, active_loop, out);
                push_vec3_fields(&format!("{prefix}.end"), end, active_loop, out);
            }
            TrackedSweepCurve::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                push_vec3_fields(&format!("{prefix}.centre"), centre, active_loop, out);
                push_vec3_fields(&format!("{prefix}.normal"), normal, active_loop, out);
                push_scalar_field(&format!("{prefix}.radius"), radius, active_loop, out);
                push_scalar_field(&format!("{prefix}.start"), start, active_loop, out);
                push_scalar_field(&format!("{prefix}.span"), span, active_loop, out);
            }
            TrackedSweepCurve::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => {
                push_vec3_fields(&format!("{prefix}.centre"), centre, active_loop, out);
                push_vec3_fields(&format!("{prefix}.normal"), normal, active_loop, out);
                push_vec3_fields(&format!("{prefix}.x_axis"), x_axis, active_loop, out);
                push_scalar_field(&format!("{prefix}.major"), major, active_loop, out);
                push_scalar_field(&format!("{prefix}.minor"), minor, active_loop, out);
                push_scalar_field(&format!("{prefix}.start"), start, active_loop, out);
                push_scalar_field(&format!("{prefix}.span"), span, active_loop, out);
            }
            TrackedSweepCurve::Nurbs {
                control,
                weights,
                knots,
                ..
            } => {
                for (i, pt) in control.iter().enumerate() {
                    push_vec3_fields(&format!("{prefix}.control[{i}]"), pt, active_loop, out);
                }
                for (i, w) in weights.iter().enumerate() {
                    push_scalar_field(&format!("{prefix}.weights[{i}]"), w, active_loop, out);
                }
                for (i, k) in knots.iter().enumerate() {
                    push_scalar_field(&format!("{prefix}.knots[{i}]"), k, active_loop, out);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum TrackedSweepPath {
    Text(String),
    Points(Vec<[TrackedScalar; 3]>),
    Curve(Box<TrackedSweepCurve>),
}

impl TrackedSweepPath {
    pub(super) fn to_sweep_path(&self) -> SweepPath {
        match self {
            TrackedSweepPath::Text(t) => SweepPath::Text(t.clone()),
            TrackedSweepPath::Points(pts) => SweepPath::Points(
                pts.iter()
                    .map(|p| [p[0].value, p[1].value, p[2].value])
                    .collect(),
            ),
            TrackedSweepPath::Curve(c) => SweepPath::Curve(Box::new(c.to_sweep_curve())),
        }
    }

    pub(super) fn push_fields(
        &self,
        prefix: &str,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        match self {
            TrackedSweepPath::Text(_) => {}
            TrackedSweepPath::Points(pts) => {
                for (i, pt) in pts.iter().enumerate() {
                    push_vec3_fields(&format!("{prefix}[{i}]"), pt, active_loop, out);
                }
            }
            TrackedSweepPath::Curve(c) => c.push_fields(prefix, active_loop, out),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedSweepOptions {
    pub(super) twist_radians: TrackedScalar,
    pub(super) end_scale: TrackedScalar,
    pub(super) has_twist: bool,
    pub(super) has_end_scale: bool,
}

impl TrackedSweepOptions {
    pub(super) fn default_at(line: usize, active_loop: Option<usize>) -> Self {
        Self {
            twist_radians: TrackedScalar::implicit(
                0.0,
                "SweepOptions::default().twist_radians",
                line,
                active_loop,
            ),
            end_scale: TrackedScalar::implicit(
                1.0,
                "SweepOptions::default().end_scale",
                line,
                active_loop,
            ),
            has_twist: false,
            has_end_scale: false,
        }
    }

    pub(super) fn to_options(&self) -> SweepOptions {
        SweepOptions {
            twist_radians: self.twist_radians.value,
            end_scale: self.end_scale.value,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedLoftSection {
    pub(super) feature: Option<String>,
    pub(super) points: Option<Vec<[TrackedScalar; 2]>>,
    pub(super) arcs: Vec<(usize, [TrackedScalar; 2])>,
    pub(super) holes: Vec<Vec<[TrackedScalar; 2]>>,
    pub(super) plane: Option<TrackedPlaneRef>,
    pub(super) at: Option<TrackedScalar>,
    pub(super) unit: Option<String>,
}

impl TrackedLoftSection {
    pub(super) fn to_spec(&self, resolve_feat: impl Fn(&str) -> String) -> LoftSectionSpec {
        LoftSectionSpec {
            feature: self.feature.as_deref().map(resolve_feat),
            points: self
                .points
                .as_ref()
                .map(|pts| pts.iter().map(|[x, y]| [x.value, y.value]).collect()),
            arcs: self
                .arcs
                .iter()
                .map(|(after, [x, y])| ProfileArc {
                    after: *after,
                    through: [x.value, y.value],
                })
                .collect(),
            holes: self
                .holes
                .iter()
                .map(|h| h.iter().map(|[x, y]| [x.value, y.value]).collect())
                .collect(),
            plane: self.plane.as_ref().map(TrackedPlaneRef::to_plane_ref),
            at: self.at.as_ref().map(|a| a.value).unwrap_or(0.0),
            unit: self.unit.clone(),
        }
    }

    pub(super) fn to_loft_section(&self) -> LoftSection {
        LoftSection::from(self.to_spec(|s| s.to_owned()))
    }

    pub(super) fn push_fields(
        &self,
        idx: usize,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        let prefix = format!("sections[{idx}]");
        if let Some(points) = &self.points {
            for (p_idx, [px, py]) in points.iter().enumerate() {
                push_scalar_field(
                    &format!("{prefix}.points[{p_idx}][0]"),
                    px,
                    active_loop,
                    out,
                );
                push_scalar_field(
                    &format!("{prefix}.points[{p_idx}][1]"),
                    py,
                    active_loop,
                    out,
                );
            }
        }
        for (a_idx, (_, [tx, ty])) in self.arcs.iter().enumerate() {
            push_scalar_field(
                &format!("{prefix}.arcs[{a_idx}].through[0]"),
                tx,
                active_loop,
                out,
            );
            push_scalar_field(
                &format!("{prefix}.arcs[{a_idx}].through[1]"),
                ty,
                active_loop,
                out,
            );
        }
        for (h_idx, hole) in self.holes.iter().enumerate() {
            for (p_idx, [hx, hy]) in hole.iter().enumerate() {
                push_scalar_field(
                    &format!("{prefix}.holes[{h_idx}][{p_idx}][0]"),
                    hx,
                    active_loop,
                    out,
                );
                push_scalar_field(
                    &format!("{prefix}.holes[{h_idx}][{p_idx}][1]"),
                    hy,
                    active_loop,
                    out,
                );
            }
        }
        if let Some(plane) = &self.plane {
            plane.push_fields(&format!("{prefix}.plane"), active_loop, out);
        }
        if let Some(at) = &self.at {
            push_scalar_field(&format!("{prefix}.at"), at, active_loop, out);
        }
    }
}

pub(super) fn push_scalar_field(
    json_key: &str,
    scalar: &TrackedScalar,
    active_loop: Option<usize>,
    out: &mut Vec<FieldRecordEntry>,
) {
    let leaf = json_key.rsplit('.').next().unwrap_or(json_key);
    out.push(FieldRecordEntry {
        json_key: json_key.to_owned(),
        ownership: scalar.to_ownership(active_loop, leaf),
        binding_expr: scalar.as_binding_expr(),
    });
}

pub(super) fn push_vec3_fields(
    prefix: &str,
    vec: &[TrackedScalar; 3],
    active_loop: Option<usize>,
    out: &mut Vec<FieldRecordEntry>,
) {
    for (idx, scalar) in vec.iter().enumerate() {
        push_scalar_field(&format!("{prefix}[{idx}]"), scalar, active_loop, out);
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedExtrudedSketch {
    pub(super) extruded: ExtrudedSketch,
    pub(super) profile_fields: Vec<FieldRecordEntry>,
    pub(super) constraint_fields: Vec<FieldRecordEntry>,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedCommand {
    pub(super) command: Command,
    pub(super) fields: Vec<FieldRecordEntry>,
}

#[derive(Clone, Debug)]
pub(super) enum TrackedReplaceSurface {
    Plane {
        origin: [TrackedScalar; 3],
        normal: [TrackedScalar; 3],
    },
    Cylinder {
        origin: [TrackedScalar; 3],
        axis: [TrackedScalar; 3],
        radius: TrackedScalar,
    },
    Cone {
        apex: [TrackedScalar; 3],
        axis: [TrackedScalar; 3],
        slope: TrackedScalar,
    },
    Sphere {
        centre: [TrackedScalar; 3],
        radius: TrackedScalar,
    },
}

impl TrackedReplaceSurface {
    pub(super) fn to_replace_surface(&self) -> ReplaceSurface {
        match self {
            TrackedReplaceSurface::Plane { origin, normal } => ReplaceSurface::Plane {
                origin: [origin[0].value, origin[1].value, origin[2].value],
                normal: [normal[0].value, normal[1].value, normal[2].value],
            },
            TrackedReplaceSurface::Cylinder {
                origin,
                axis,
                radius,
            } => ReplaceSurface::Cylinder {
                origin: [origin[0].value, origin[1].value, origin[2].value],
                axis: [axis[0].value, axis[1].value, axis[2].value],
                radius: radius.value,
            },
            TrackedReplaceSurface::Cone { apex, axis, slope } => ReplaceSurface::Cone {
                apex: [apex[0].value, apex[1].value, apex[2].value],
                axis: [axis[0].value, axis[1].value, axis[2].value],
                slope: slope.value,
            },
            TrackedReplaceSurface::Sphere { centre, radius } => ReplaceSurface::Sphere {
                centre: [centre[0].value, centre[1].value, centre[2].value],
                radius: radius.value,
            },
        }
    }

    pub(super) fn push_fields(
        &self,
        prefix: &str,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        match self {
            TrackedReplaceSurface::Plane { origin, normal } => {
                push_vec3_fields(&format!("{prefix}.origin"), origin, active_loop, out);
                push_vec3_fields(&format!("{prefix}.normal"), normal, active_loop, out);
            }
            TrackedReplaceSurface::Cylinder {
                origin,
                axis,
                radius,
            } => {
                push_vec3_fields(&format!("{prefix}.origin"), origin, active_loop, out);
                push_vec3_fields(&format!("{prefix}.axis"), axis, active_loop, out);
                push_scalar_field(&format!("{prefix}.radius"), radius, active_loop, out);
            }
            TrackedReplaceSurface::Cone { apex, axis, slope } => {
                push_vec3_fields(&format!("{prefix}.apex"), apex, active_loop, out);
                push_vec3_fields(&format!("{prefix}.axis"), axis, active_loop, out);
                push_scalar_field(&format!("{prefix}.slope"), slope, active_loop, out);
            }
            TrackedReplaceSurface::Sphere { centre, radius } => {
                push_vec3_fields(&format!("{prefix}.centre"), centre, active_loop, out);
                push_scalar_field(&format!("{prefix}.radius"), radius, active_loop, out);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedModelPlane {
    pub(super) plane: cadio_model::Plane,
    pub(super) origin: [TrackedScalar; 3],
    pub(super) normal: [TrackedScalar; 3],
}

impl TrackedModelPlane {
    pub(super) fn xy(line: usize, active_loop: Option<usize>) -> Self {
        Self {
            plane: cadio_model::Plane::xy(),
            origin: [
                TrackedScalar::implicit(0.0, "Plane::xy() origin.x", line, active_loop),
                TrackedScalar::implicit(0.0, "Plane::xy() origin.y", line, active_loop),
                TrackedScalar::implicit(0.0, "Plane::xy() origin.z", line, active_loop),
            ],
            normal: [
                TrackedScalar::implicit(0.0, "Plane::xy() normal.x", line, active_loop),
                TrackedScalar::implicit(0.0, "Plane::xy() normal.y", line, active_loop),
                TrackedScalar::implicit(1.0, "Plane::xy() normal.z", line, active_loop),
            ],
        }
    }

    pub(super) fn from_sketch_plane(plane: Plane, line: usize, active_loop: Option<usize>) -> Self {
        let model = cadio_model::commands::plane(Some(plane.as_str()))
            .expect("sketch plane maps to valid model plane");
        let label = format!("Plane::{plane:?}");
        Self {
            plane: model,
            origin: [
                TrackedScalar::implicit(
                    model.origin.x,
                    &format!("{label} origin.x"),
                    line,
                    active_loop,
                ),
                TrackedScalar::implicit(
                    model.origin.y,
                    &format!("{label} origin.y"),
                    line,
                    active_loop,
                ),
                TrackedScalar::implicit(
                    model.origin.z,
                    &format!("{label} origin.z"),
                    line,
                    active_loop,
                ),
            ],
            normal: [
                TrackedScalar::implicit(
                    model.normal.x,
                    &format!("{label} normal.x"),
                    line,
                    active_loop,
                ),
                TrackedScalar::implicit(
                    model.normal.y,
                    &format!("{label} normal.y"),
                    line,
                    active_loop,
                ),
                TrackedScalar::implicit(
                    model.normal.z,
                    &format!("{label} normal.z"),
                    line,
                    active_loop,
                ),
            ],
        }
    }

    pub(super) fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
        let mut out = Vec::with_capacity(6);
        for (prefix, arr) in [("origin", &self.origin), ("normal", &self.normal)] {
            for (idx, scalar) in arr.iter().enumerate() {
                let json_key = format!("{prefix}[{idx}]");
                out.push(FieldRecordEntry {
                    ownership: scalar.to_ownership(active_loop, &json_key),
                    binding_expr: scalar.as_binding_expr(),
                    json_key,
                });
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub(super) enum Value {
    Unit,
    Bool(bool),
    Int {
        value: i64,
        span_line: usize,
        byte_start: usize,
        byte_end: usize,
        is_literal: bool,
        from_loop: Option<usize>,
        expr_text: String,
    },
    Scalar(TrackedScalar),
    LengthMm(TrackedScalar),
    Str(String),
    Tuple(Vec<Value>),
    Array(Vec<Value>),
    Option(Option<Box<Value>>),
    Plane(Plane),
    ModelPlane(TrackedModelPlane),
    PlaneRef(TrackedPlaneRef),
    DirectionRef(TrackedDirectionRef),
    SweepCurve(Box<TrackedSweepCurve>),
    SweepPath(TrackedSweepPath),
    SweepOptions(TrackedSweepOptions),
    LoftSection(Box<TrackedLoftSection>),
    DefeatureMode(DefeatureMode),
    PartitionKeepMode(PartitionKeepMode),
    BlendContinuityMode(BlendContinuityMode),
    FilletRadiusLaw(FilletRadiusLaw),
    Sense(Sense),
    ReplaceSurface(Box<TrackedReplaceSurface>),
    Point3([TrackedScalar; 3]),
    Vector3([TrackedScalar; 3]),
    Placement(TrackedPlacement),
    TopologyAnchor(Box<TrackedTopologyAnchor>),
    MateKind(TrackedMateKind),
    ArcTarget(TrackedArcTarget),
    Sketch(TrackedSketch),
    ExtrudedSketch(TrackedExtrudedSketch),
    Command(TrackedCommand),
    Rule(Rule),
    Part(TrackedPart),
    Assembly(TrackedAssembly),
    ConstraintBuilderRef,
    DefaultMarker,
}

#[derive(Clone, Debug)]
pub(super) struct VarBinding {
    pub(super) value: Value,
    pub(super) mutable: bool,
}
