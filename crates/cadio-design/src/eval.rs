//! Fast `syn`-based Rust DSL evaluator and Strict AST Ownership write-back.
//!
//! Evaluates the safe `cadio-design` Rust subset in milliseconds without spawning `rustc`,
//! lowering parts, sketches, constraints, assemblies, and `let` parameter formulas into a
//! canonical `cadio_model::Document` alongside an [`AstBindingMap`] that classifies every
//! emitted numeric parameter by its AST provenance.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use cadio_model::commands::{
    BlendContinuityMode, BooleanParams, ChamferParams, Command, CreateBodyParams, DatumAxisParams,
    DatumPlaneParams, DefeatureMode, DefeatureParams, DeleteFacesParams, DimensionParams,
    DirectionRef, DraftParams, ExplicitPlane, FilletParams, FilletRadiusLaw, FilletVariableParams,
    HealParams, LoftParams, LoftSectionSpec, MATE, MIRROR, MateParams, MirrorParams,
    MoveFacesParams, OCCURRENCE, OccurrenceParams, OffsetFacesParams, PartitionKeepMode,
    PartitionParams, PlaneRef, ProfileArc, ReplaceFaceParams, ReplaceSurface, ShellParams,
    SweepCurve, SweepParams, SweepPath, default_min_edge_length, default_sew_tolerance,
};
use cadio_model::{
    Document, DocumentId, MateKind, Record, Sense, SourceLocation, TopologyAnchor, Unit,
};
use proc_macro2::Span;
use syn::spanned::Spanned;

use crate::assembly::Assembly;
use crate::design::FeatureId;
use crate::part::{LoftSection, Part, SET_CONSTRAINTS, SET_HIDDEN, SweepOptions};
use crate::placement::Placement;
use crate::rules::Rule;
use crate::sketch::{ArcTarget, ConstraintBuilder, ExtrudedSketch, Plane, Sketch};
use crate::source::EditError;
use crate::unit::mm;

const MAX_LOOP_ITERATIONS: usize = 10_000;

/// Why a Rust DSL source could not be evaluated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DslEvalError {
    /// 1-based line number of the offending construct.
    pub line: usize,
    /// 1-based column number of the offending construct.
    pub column: usize,
    /// Human-readable diagnostic describing why evaluation was refused.
    pub message: String,
}

impl DslEvalError {
    fn new(line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            line: line.max(1),
            column: column.max(1),
            message: message.into(),
        }
    }
}

impl fmt::Display for DslEvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for DslEvalError {}

/// Strict AST ownership classification for an emitted numeric parameter `(record_index, json_key)`.
#[derive(Clone, Debug, PartialEq)]
pub enum AstOwnership {
    /// Written directly as a numeric literal at the call site; safe to rewrite in place.
    DirectLiteral {
        line: usize,
        byte_start: usize,
        byte_end: usize,
        value: f64,
    },
    /// Bound to a single `let name = <literal>` variable; safe to rewrite at its definition.
    SingleVar {
        name: String,
        def_line: usize,
        byte_start: usize,
        byte_end: usize,
        value: f64,
    },
    /// Computed from a formula, derived binding, or implicit default; direct rewrite is refused.
    FormulaLocked {
        expr: String,
        line: usize,
        value: f64,
    },
    /// Produced inside a `for` loop; direct rewrite is refused because one statement emits many.
    LoopLocked {
        loop_line: usize,
        expr: String,
        value: f64,
    },
}

impl AstOwnership {
    /// Numeric value produced by this parameter during evaluation.
    pub fn value(&self) -> f64 {
        match self {
            AstOwnership::DirectLiteral { value, .. }
            | AstOwnership::SingleVar { value, .. }
            | AstOwnership::FormulaLocked { value, .. }
            | AstOwnership::LoopLocked { value, .. } => *value,
        }
    }

    /// Whether [`rewrite_ast_binding`] permits rewriting this parameter in place.
    pub fn is_writable(&self) -> bool {
        matches!(
            self,
            AstOwnership::DirectLiteral { .. } | AstOwnership::SingleVar { .. }
        )
    }
}

/// Classification of every emitted numeric parameter `(record_index, json_key)` in a design.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AstBindingMap {
    entries: BTreeMap<(usize, String), AstOwnership>,
}

impl AstBindingMap {
    /// Look up the ownership classification for `(record_index, json_key)`.
    pub fn get(&self, record_index: usize, json_key: &str) -> Option<&AstOwnership> {
        self.entries.get(&(record_index, json_key.to_owned()))
    }

    /// Returns `true` if `(record_index, json_key)` is classified in the map.
    pub fn contains(&self, record_index: usize, json_key: &str) -> bool {
        self.entries
            .contains_key(&(record_index, json_key.to_owned()))
    }

    /// Number of classified numeric parameters.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no numeric parameters were emitted.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All classified entries keyed by `(record_index, json_key)`.
    pub fn entries(&self) -> &BTreeMap<(usize, String), AstOwnership> {
        &self.entries
    }

    /// Iterate over `((record_index, json_key), ownership)` pairs in deterministic order.
    pub fn iter(&self) -> impl Iterator<Item = ((usize, &str), &AstOwnership)> {
        self.entries
            .iter()
            .map(|((idx, key), own)| ((*idx, key.as_str()), own))
    }

    /// Return all classified `(json_key, ownership)` pairs belonging to `record_index`.
    pub fn for_record(&self, record_index: usize) -> Vec<(&str, &AstOwnership)> {
        self.entries
            .iter()
            .filter(|((idx, _), _)| *idx == record_index)
            .map(|((_, key), own)| (key.as_str(), own))
            .collect()
    }
}

/// Result of evaluating a `cadio-design` Rust source string.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedDesign {
    /// Canonical lowered document program (with `parameters` and resolved `bindings`).
    pub document: Document,
    /// Evaluated parts in declaration order.
    pub parts: Vec<Part>,
    /// Evaluated assemblies in declaration order.
    pub assemblies: Vec<Assembly>,
    /// Strict AST ownership map classifying every emitted numeric parameter.
    pub bindings: AstBindingMap,
}

impl EvaluatedDesign {
    /// Convenience lookup on [`EvaluatedDesign::bindings`].
    pub fn binding(&self, record_index: usize, json_key: &str) -> Option<&AstOwnership> {
        self.bindings.get(record_index, json_key)
    }
}

/// Evaluate a safe subset of `cadio-design` Rust DSL source into a canonical [`Document`] and
/// [`AstBindingMap`] without invoking `rustc`.
pub fn eval_rust_dsl(source: &str) -> Result<EvaluatedDesign, DslEvalError> {
    eval_rust_dsl_with_overrides(source, &BTreeMap::new())
}

/// Evaluate a safe subset of `cadio-design` Rust DSL source under scalar `overrides`, overriding
/// matching top-level `const` bindings, `let` scalar bindings, and `Part::param` defaults without
/// modifying `source`.
///
/// Rejects non-finite override values, invalid identifiers, and unknown override keys with a
/// clear [`DslEvalError`].
pub fn eval_rust_dsl_with_overrides(
    source: &str,
    overrides: &BTreeMap<String, f64>,
) -> Result<EvaluatedDesign, DslEvalError> {
    for (key, value) in overrides {
        if !cadio_model::is_valid_identifier(key) {
            return Err(DslEvalError::new(
                1,
                1,
                format!("override `{key}` is not a valid parameter identifier"),
            ));
        }
        if !value.is_finite() {
            return Err(DslEvalError::new(
                1,
                1,
                format!("override `{key}` must be a finite number, got {value}"),
            ));
        }
    }

    let index = SourceIndex::new(source);
    let file = syn::parse_file(source).map_err(|err| {
        let pos = err.span().start();
        DslEvalError::new(pos.line, pos.column + 1, format!("syntax error: {err}"))
    })?;

    let mut ctx = EvalCtx::new(&index, overrides);

    // First pass: register top-level `use` (validated) and `const` scalar bindings.
    for item in &file.items {
        match item {
            syn::Item::Use(_) | syn::Item::Fn(_) => {}
            syn::Item::Const(item_const) => {
                ctx.eval_top_const(item_const)?;
            }
            other => {
                return Err(index.err(
                    other.span(),
                    "unsupported top-level Rust item; only `use`, `const`, and `fn` are allowed",
                ));
            }
        }
    }

    // Second pass: evaluate each top-level `fn () -> Part | Assembly | Result<Assembly, String>`.
    for item in &file.items {
        if let syn::Item::Fn(item_fn) = item {
            ctx.eval_top_fn(item_fn)?;
        }
    }

    if let Some(unknown) = overrides
        .keys()
        .find(|key| !ctx.matched_overrides.contains(*key))
    {
        return Err(DslEvalError::new(
            1,
            1,
            format!(
                "unknown configuration override `{unknown}`: no matching `const`, `let`, or `Part::param` binding found"
            ),
        ));
    }

    build_evaluated_design(ctx)
}

/// Rewrite a writable AST binding (`DirectLiteral` or `SingleVar`) in place, preserving all
/// comments, formatting, loops, and formulas. Refuses `FormulaLocked` and `LoopLocked`.
pub fn rewrite_ast_binding(
    source: &str,
    target: &AstOwnership,
    new_value: f64,
) -> Result<String, EditError> {
    match target {
        AstOwnership::FormulaLocked { expr, line, .. } => Err(EditError::FormulaLocked {
            expr: expr.clone(),
            line: *line,
        }),
        AstOwnership::LoopLocked {
            loop_line, expr, ..
        } => Err(EditError::LoopLocked {
            expr: expr.clone(),
            loop_line: *loop_line,
        }),
        AstOwnership::DirectLiteral {
            byte_start,
            byte_end,
            value,
            ..
        } => rewrite_span(source, *byte_start, *byte_end, *value, None, new_value),
        AstOwnership::SingleVar {
            name,
            byte_start,
            byte_end,
            value,
            ..
        } => rewrite_span(
            source,
            *byte_start,
            *byte_end,
            *value,
            Some(name.as_str()),
            new_value,
        ),
    }
}

fn rewrite_span(
    source: &str,
    byte_start: usize,
    byte_end: usize,
    expected_value: f64,
    var_name: Option<&str>,
    new_value: f64,
) -> Result<String, EditError> {
    if !new_value.is_finite() {
        return Err(EditError::InvalidValue(format!(
            "expected a finite float, got {new_value}"
        )));
    }
    syn::parse_file(source).map_err(|err| EditError::Unparsable(err.to_string()))?;

    let label = var_name.unwrap_or("literal");
    if byte_start >= byte_end
        || byte_end > source.len()
        || !source.is_char_boundary(byte_start)
        || !source.is_char_boundary(byte_end)
    {
        return Err(EditError::NoLiteral {
            name: label.to_owned(),
            value: fmt_rust_float(expected_value),
        });
    }

    let slice = &source[byte_start..byte_end];
    if !is_numeric_literal_slice(slice) {
        return Err(EditError::NoLiteral {
            name: label.to_owned(),
            value: fmt_rust_float(expected_value),
        });
    }

    let mut edited = source.to_owned();
    edited.replace_range(byte_start..byte_end, &fmt_rust_float(new_value));
    syn::parse_file(&edited).map_err(|err| EditError::Unparsable(err.to_string()))?;
    Ok(edited)
}

fn is_numeric_literal_slice(slice: &str) -> bool {
    let trimmed = slice.strip_prefix('-').unwrap_or(slice);
    let Some(first) = trimmed.as_bytes().first() else {
        return false;
    };
    if !first.is_ascii_digit() {
        return false;
    }
    let clean: String = slice.chars().filter(|&c| c != '_').collect();
    let without_suffix = clean
        .strip_suffix("f64")
        .or_else(|| clean.strip_suffix("f32"))
        .unwrap_or(&clean);
    without_suffix.parse::<f64>().is_ok()
}

fn fmt_rust_float(value: f64) -> String {
    let clean = if value == 0.0 { 0.0 } else { value };
    let text = format!("{clean}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

// --- Source Indexing ---

struct SourceIndex<'a> {
    source: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> SourceIndex<'a> {
    fn new(source: &'a str) -> Self {
        let mut line_starts = vec![0];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            source,
            line_starts,
        }
    }

    fn offset(&self, pos: proc_macro2::LineColumn) -> usize {
        let line_idx = pos.line.saturating_sub(1);
        let Some(&line_start) = self.line_starts.get(line_idx) else {
            return self.source.len();
        };
        let line_end = self
            .line_starts
            .get(line_idx + 1)
            .copied()
            .unwrap_or(self.source.len());
        let line_slice = &self.source[line_start..line_end];
        let mut chars = line_slice.char_indices();
        for _ in 0..pos.column {
            if chars.next().is_none() {
                return line_end;
            }
        }
        line_start + chars.next().map(|(off, _)| off).unwrap_or(line_slice.len())
    }

    fn span_range(&self, span: Span) -> (usize, usize) {
        (self.offset(span.start()), self.offset(span.end()))
    }

    fn slice(&self, span: Span) -> &str {
        let (start, end) = self.span_range(span);
        if start <= end && end <= self.source.len() {
            &self.source[start..end]
        } else {
            ""
        }
    }

    fn line_col(&self, span: Span) -> (usize, usize) {
        let pos = span.start();
        (pos.line.max(1), pos.column + 1)
    }

    fn err(&self, span: Span, message: impl Into<String>) -> DslEvalError {
        let (line, column) = self.line_col(span);
        DslEvalError::new(line, column, message)
    }
}

// --- Tracked Runtime Values ---

#[derive(Clone, Debug)]
enum ScalarOrigin {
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
struct TrackedScalar {
    value: f64,
    origin: ScalarOrigin,
    /// Canonical `cadio_model::expression` text if expressible via document parameters.
    model_expr: Option<String>,
    /// Whether this expression references at least one document parameter.
    refs_param: bool,
}

impl TrackedScalar {
    fn to_ownership(&self, active_loop: Option<usize>, fallback_expr: &str) -> AstOwnership {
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

    fn implicit(value: f64, label: &str, line: usize, active_loop: Option<usize>) -> Self {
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

    fn as_binding_expr(&self) -> Option<String> {
        if self.refs_param {
            self.model_expr.clone()
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
struct FieldRecordEntry {
    json_key: String,
    ownership: AstOwnership,
    binding_expr: Option<String>,
}

#[derive(Clone, Debug)]
struct FeatureMeta {
    line: usize,
    fields: Vec<FieldRecordEntry>,
}

#[derive(Clone, Debug)]
struct ExplicitBind {
    target: String,
    expr: String,
    line: usize,
}

#[derive(Clone, Debug)]
struct TrackedPart {
    part: Part,
    feature_metas: Vec<FeatureMeta>,
    explicit_binds: Vec<ExplicitBind>,
}

#[derive(Clone, Debug)]
struct TrackedAssembly {
    assembly: Assembly,
    occurrence_metas: Vec<FeatureMeta>,
    fit_metas: Vec<FeatureMeta>,
    mate_metas: Vec<FeatureMeta>,
}

#[derive(Clone, Debug)]
struct TrackedTopologyAnchor {
    anchor: TopologyAnchor,
    origin: [TrackedScalar; 3],
    normal: [TrackedScalar; 3],
    ref_axis: [TrackedScalar; 3],
}

impl TrackedTopologyAnchor {
    fn from_tracked(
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

    fn fields(&self, role: &str, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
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
enum TrackedMateKind {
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
    fn to_mate_kind(&self) -> MateKind {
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

    fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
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
struct TrackedPlacement {
    placement: Placement,
    x: TrackedScalar,
    y: TrackedScalar,
    z: TrackedScalar,
    spin: TrackedScalar,
    tilt: TrackedScalar,
    roll: TrackedScalar,
}

impl TrackedPlacement {
    fn origin_at(line: usize, active_loop: Option<usize>) -> Self {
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

    fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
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
enum TrackedArcTarget {
    SketchArc(usize),
    ProjectedCircle {
        index: usize,
        x: TrackedScalar,
        y: TrackedScalar,
    },
}

impl TrackedArcTarget {
    fn to_arc_target(&self) -> ArcTarget {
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
enum TrackedConstraint {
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
    fn apply_to_builder(&self, builder: &mut ConstraintBuilder) {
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

    fn push_fields(&self, idx: usize, active_loop: Option<usize>, out: &mut Vec<FieldRecordEntry>) {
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
struct TrackedSketch {
    plane: Plane,
    datum_plane: Option<String>,
    at: Option<TrackedScalar>,
    name: Option<String>,
    points: Vec<[TrackedScalar; 2]>,
    arcs: Vec<(usize, [TrackedScalar; 2])>,
    dimensions: Vec<(usize, String, TrackedScalar)>,
    holes: Vec<Vec<[TrackedScalar; 2]>>,
    size: Option<(TrackedScalar, TrackedScalar)>,
    constraints: Vec<TrackedConstraint>,
    init_line: usize,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
enum TrackedPlaneRef {
    Named(String),
    Explicit {
        origin: [TrackedScalar; 3],
        normal: [TrackedScalar; 3],
        x_axis: Option<[TrackedScalar; 3]>,
    },
}

impl TrackedPlaneRef {
    fn to_plane_ref(&self) -> PlaneRef {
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

    fn push_fields(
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
enum TrackedDirectionRef {
    Named(String),
    Vector([TrackedScalar; 3]),
}

impl TrackedDirectionRef {
    fn to_direction_ref(&self) -> DirectionRef {
        match self {
            TrackedDirectionRef::Named(name) => DirectionRef::Named(name.clone()),
            TrackedDirectionRef::Vector(vec) => {
                DirectionRef::Vector([vec[0].value, vec[1].value, vec[2].value])
            }
        }
    }

    fn push_fields(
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
enum TrackedSweepCurve {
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
    fn to_sweep_curve(&self) -> SweepCurve {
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

    fn push_fields(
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
enum TrackedSweepPath {
    Text(String),
    Points(Vec<[TrackedScalar; 3]>),
    Curve(Box<TrackedSweepCurve>),
}

impl TrackedSweepPath {
    fn to_sweep_path(&self) -> SweepPath {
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

    fn push_fields(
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
struct TrackedSweepOptions {
    twist_radians: TrackedScalar,
    end_scale: TrackedScalar,
    has_twist: bool,
    has_end_scale: bool,
}

impl TrackedSweepOptions {
    fn default_at(line: usize, active_loop: Option<usize>) -> Self {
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

    fn to_options(&self) -> SweepOptions {
        SweepOptions {
            twist_radians: self.twist_radians.value,
            end_scale: self.end_scale.value,
        }
    }
}

#[derive(Clone, Debug)]
struct TrackedLoftSection {
    feature: Option<String>,
    points: Option<Vec<[TrackedScalar; 2]>>,
    arcs: Vec<(usize, [TrackedScalar; 2])>,
    holes: Vec<Vec<[TrackedScalar; 2]>>,
    plane: Option<TrackedPlaneRef>,
    at: Option<TrackedScalar>,
    unit: Option<String>,
}

impl TrackedLoftSection {
    fn to_spec(&self, resolve_feat: impl Fn(&str) -> String) -> LoftSectionSpec {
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

    fn to_loft_section(&self) -> LoftSection {
        LoftSection::from(self.to_spec(|s| s.to_owned()))
    }

    fn push_fields(&self, idx: usize, active_loop: Option<usize>, out: &mut Vec<FieldRecordEntry>) {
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

fn push_scalar_field(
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

fn push_vec3_fields(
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
struct TrackedExtrudedSketch {
    extruded: ExtrudedSketch,
    profile_fields: Vec<FieldRecordEntry>,
    constraint_fields: Vec<FieldRecordEntry>,
}

#[derive(Clone, Debug)]
struct TrackedCommand {
    command: Command,
    fields: Vec<FieldRecordEntry>,
}

#[derive(Clone, Debug)]
enum TrackedReplaceSurface {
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
    fn to_replace_surface(&self) -> ReplaceSurface {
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

    fn push_fields(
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
struct TrackedModelPlane {
    plane: cadio_model::Plane,
    origin: [TrackedScalar; 3],
    normal: [TrackedScalar; 3],
}

impl TrackedModelPlane {
    fn xy(line: usize, active_loop: Option<usize>) -> Self {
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

    fn from_sketch_plane(plane: Plane, line: usize, active_loop: Option<usize>) -> Self {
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

    fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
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
enum Value {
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
struct VarBinding {
    value: Value,
    mutable: bool,
}

// --- Evaluation Context ---

struct EvalCtx<'a> {
    source: &'a SourceIndex<'a>,
    overrides: &'a BTreeMap<String, f64>,
    matched_overrides: BTreeSet<String>,
    scopes: Vec<BTreeMap<String, VarBinding>>,
    loop_stack: Vec<usize>,
    active_constraints: Option<Vec<TrackedConstraint>>,
    parameters: BTreeMap<String, String>,
    current_fn: String,
    parts: Vec<TrackedPart>,
    assemblies: Vec<TrackedAssembly>,
}

impl<'a> EvalCtx<'a> {
    fn new(source: &'a SourceIndex<'a>, overrides: &'a BTreeMap<String, f64>) -> Self {
        Self {
            source,
            overrides,
            matched_overrides: BTreeSet::new(),
            scopes: vec![BTreeMap::new()],
            loop_stack: Vec::new(),
            active_constraints: None,
            parameters: BTreeMap::new(),
            current_fn: String::new(),
            parts: Vec::new(),
            assemblies: Vec::new(),
        }
    }

    fn active_loop(&self) -> Option<usize> {
        self.loop_stack.last().copied()
    }

    fn push_scope(&mut self) {
        self.scopes.push(BTreeMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    fn lookup(&self, name: &str) -> Option<&VarBinding> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn update_var(&mut self, name: &str, value: Value, span: Span) -> Result<(), DslEvalError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(binding) = scope.get_mut(name) {
                if !binding.mutable {
                    return Err(self.source.err(
                        span,
                        format!("cannot assign to immutable variable `{name}`"),
                    ));
                }
                binding.value = value;
                return Ok(());
            }
        }
        Err(self.source.err(span, format!("unknown variable `{name}`")))
    }

    fn insert_var(&mut self, name: String, binding: VarBinding) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, binding);
        }
    }

    fn register_param(&mut self, raw_name: &str, expr: &str) -> String {
        if let Some(existing) = self.parameters.get(raw_name) {
            if existing == expr {
                return raw_name.to_owned();
            }
            let base = format!("{}_{raw_name}", self.current_fn);
            let mut candidate = base.clone();
            let mut n = 2usize;
            while self.parameters.contains_key(&candidate) {
                candidate = format!("{base}_{n}");
                n += 1;
            }
            self.parameters.insert(candidate.clone(), expr.to_owned());
            return candidate;
        }
        self.parameters.insert(raw_name.to_owned(), expr.to_owned());
        raw_name.to_owned()
    }

    fn eval_top_const(&mut self, item: &syn::ItemConst) -> Result<(), DslEvalError> {
        let name = item.ident.to_string();
        let val = self.eval_expr(&item.expr)?;
        let line = self.source.line_col(item.span()).0;
        let ty_name = path_or_type_name(&item.ty);
        let val = self.apply_scalar_override(&name, val, &ty_name, line, item.expr.span())?;
        let bound = self.bind_let_value(&name, val, false, line, item.expr.span())?;
        self.insert_var(name, bound);
        Ok(())
    }

    fn apply_scalar_override(
        &mut self,
        name: &str,
        val: Value,
        ty_name: &str,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let Some(&override_val) = self.overrides.get(name) else {
            return Ok(val);
        };
        let clean = clean_zero(override_val);
        let expr_str = fmt_rust_float(clean);
        match val {
            Value::Scalar(mut s) => {
                s.value = clean;
                s.model_expr = Some(expr_str);
                self.matched_overrides.insert(name.to_owned());
                Ok(Value::Scalar(s))
            }
            Value::LengthMm(mut s) => {
                s.value = clean;
                s.model_expr = Some(expr_str);
                self.matched_overrides.insert(name.to_owned());
                Ok(Value::LengthMm(s))
            }
            Value::Int {
                span_line,
                byte_start,
                byte_end,
                is_literal,
                from_loop,
                ..
            } => {
                if ty_name == "f64" || ty_name == "f32" {
                    self.matched_overrides.insert(name.to_owned());
                    return Ok(Value::Scalar(TrackedScalar {
                        value: clean,
                        origin: ScalarOrigin::Formula {
                            expr: format!("{name} (override)"),
                            line,
                        },
                        model_expr: Some(expr_str),
                        refs_param: false,
                    }));
                }
                if clean.fract() == 0.0 && clean >= (i64::MIN as f64) && clean <= (i64::MAX as f64)
                {
                    self.matched_overrides.insert(name.to_owned());
                    return Ok(Value::Int {
                        value: clean as i64,
                        span_line,
                        byte_start,
                        byte_end,
                        is_literal,
                        from_loop,
                        expr_text: expr_str,
                    });
                }
                Err(self.source.err(
                    span,
                    format!(
                        "configuration override `{name}` = {override_val} cannot override integer binding"
                    ),
                ))
            }
            other => Err(self.source.err(
                span,
                format!(
                    "configuration override `{name}` cannot replace non-scalar binding of type {}",
                    value_kind_name(&other)
                ),
            )),
        }
    }

    fn eval_top_fn(&mut self, func: &syn::ItemFn) -> Result<(), DslEvalError> {
        if let Some(async_tok) = func.sig.asyncness {
            return Err(self
                .source
                .err(async_tok.span, "async functions are not supported"));
        }
        if let Some(unsafe_tok) = func.sig.unsafety {
            return Err(self
                .source
                .err(unsafe_tok.span, "unsafe functions are not supported"));
        }
        if let Some(abi) = &func.sig.abi {
            return Err(self
                .source
                .err(abi.span(), "extern functions are not supported"));
        }
        if !func.sig.generics.params.is_empty() {
            return Err(self.source.err(
                func.sig.generics.span(),
                "generic functions are not supported",
            ));
        }
        if !func.sig.inputs.is_empty() {
            return Err(self.source.err(
                func.sig.inputs.span(),
                "top-level design functions must take no parameters",
            ));
        }

        let ret_kind = classify_return_type(&func.sig.output, self.source)?;
        self.current_fn = func.sig.ident.to_string();
        self.push_scope();
        let res = self.eval_block(&func.block);
        self.pop_scope();
        let val = res?;

        match (ret_kind, val) {
            (FnReturnKind::Part, Value::Part(part)) => {
                self.parts.push(part);
            }
            (FnReturnKind::Assembly | FnReturnKind::ResultAssembly, Value::Assembly(asm)) => {
                self.assemblies.push(asm);
            }
            (FnReturnKind::Part, _) => {
                return Err(self.source.err(
                    func.block.span(),
                    format!("function `{}` must evaluate to a `Part`", func.sig.ident),
                ));
            }
            (FnReturnKind::Assembly | FnReturnKind::ResultAssembly, _) => {
                return Err(self.source.err(
                    func.block.span(),
                    format!(
                        "function `{}` must evaluate to an `Assembly`",
                        func.sig.ident
                    ),
                ));
            }
        }
        Ok(())
    }

    fn eval_block(&mut self, block: &syn::Block) -> Result<Value, DslEvalError> {
        self.push_scope();
        let mut result = Value::Unit;
        for (idx, stmt) in block.stmts.iter().enumerate() {
            let is_last = idx + 1 == block.stmts.len();
            match stmt {
                syn::Stmt::Local(local) => {
                    self.eval_local(local)?;
                    result = Value::Unit;
                }
                syn::Stmt::Expr(expr, semi) => {
                    let val = self.eval_expr(expr)?;
                    if is_last && semi.is_none() {
                        result = val;
                    }
                }
                syn::Stmt::Macro(stmt_macro) => {
                    let val = self.eval_macro(&stmt_macro.mac)?;
                    if is_last && stmt_macro.semi_token.is_none() {
                        result = val;
                    }
                }
                syn::Stmt::Item(item) => {
                    self.pop_scope();
                    return Err(self.source.err(
                        item.span(),
                        "nested items inside function bodies are not supported",
                    ));
                }
            }
        }
        self.pop_scope();
        Ok(result)
    }

    fn eval_local(&mut self, local: &syn::Local) -> Result<(), DslEvalError> {
        let Some(init) = &local.init else {
            return Err(self.source.err(
                local.span(),
                "uninitialized `let` bindings are not supported",
            ));
        };
        if let Some((else_tok, _)) = &init.diverge {
            return Err(self
                .source
                .err(else_tok.span, "`let ... else` is not supported"));
        }
        let val = self.eval_expr(&init.expr)?;
        let line = self.source.line_col(local.let_token.span).0;
        self.bind_pattern(&local.pat, val, line, init.expr.span())
    }

    fn bind_pattern(
        &mut self,
        pat: &syn::Pat,
        val: Value,
        line: usize,
        expr_span: Span,
    ) -> Result<(), DslEvalError> {
        match pat {
            syn::Pat::Wild(_) => Ok(()),
            syn::Pat::Type(pat_type) => self.bind_pattern(&pat_type.pat, val, line, expr_span),
            syn::Pat::Paren(pat_paren) => self.bind_pattern(&pat_paren.pat, val, line, expr_span),
            syn::Pat::Ident(pat_ident) => {
                if pat_ident.by_ref.is_some() || pat_ident.subpat.is_some() {
                    return Err(self.source.err(
                        pat_ident.span(),
                        "unsupported `ref` or `@` pattern in `let` / `for` binding",
                    ));
                }
                let name = pat_ident.ident.to_string();
                let mutable = pat_ident.mutability.is_some();
                let bound = self.bind_let_value(&name, val, mutable, line, expr_span)?;
                self.insert_var(name, bound);
                Ok(())
            }
            syn::Pat::Tuple(pat_tuple) => {
                let Value::Tuple(items) = val else {
                    return Err(self
                        .source
                        .err(pat_tuple.span(), "tuple pattern requires a tuple value"));
                };
                if pat_tuple.elems.len() != items.len() {
                    return Err(self.source.err(
                        pat_tuple.span(),
                        format!(
                            "tuple pattern expects {} element(s), found {}",
                            pat_tuple.elems.len(),
                            items.len()
                        ),
                    ));
                }
                for (elem_pat, item_val) in pat_tuple.elems.iter().zip(items) {
                    self.bind_pattern(elem_pat, item_val, line, expr_span)?;
                }
                Ok(())
            }
            other => Err(self
                .source
                .err(other.span(), "unsupported pattern in `let` or `for`")),
        }
    }

    fn bind_let_value(
        &mut self,
        name: &str,
        val: Value,
        mutable: bool,
        def_line: usize,
        expr_span: Span,
    ) -> Result<VarBinding, DslEvalError> {
        if self.active_loop().is_some() {
            return Ok(VarBinding {
                value: val,
                mutable,
            });
        }
        let val = self.apply_scalar_override(name, val, "", def_line, expr_span)?;
        match val {
            Value::Scalar(scalar) => {
                let bound_scalar =
                    self.promote_let_scalar(name, scalar, false, def_line, expr_span);
                Ok(VarBinding {
                    value: Value::Scalar(bound_scalar),
                    mutable,
                })
            }
            Value::LengthMm(scalar) => {
                let bound_scalar = self.promote_let_scalar(name, scalar, true, def_line, expr_span);
                Ok(VarBinding {
                    value: Value::LengthMm(bound_scalar),
                    mutable,
                })
            }
            other => Ok(VarBinding {
                value: other,
                mutable,
            }),
        }
    }

    fn promote_let_scalar(
        &mut self,
        name: &str,
        scalar: TrackedScalar,
        _is_length: bool,
        def_line: usize,
        expr_span: Span,
    ) -> TrackedScalar {
        let param_name = scalar
            .model_expr
            .as_deref()
            .filter(|_| cadio_model::is_valid_identifier(name))
            .map(|expr| self.register_param(name, expr));

        let origin = match &scalar.origin {
            ScalarOrigin::DirectLiteral {
                byte_start,
                byte_end,
                ..
            } => ScalarOrigin::SingleVar {
                name: name.to_owned(),
                def_line,
                byte_start: *byte_start,
                byte_end: *byte_end,
            },
            ScalarOrigin::SingleVar { .. } => ScalarOrigin::Formula {
                expr: self.source.slice(expr_span).trim().to_owned(),
                line: def_line,
            },
            ScalarOrigin::Formula { expr, line } => ScalarOrigin::Formula {
                expr: expr.clone(),
                line: *line,
            },
            ScalarOrigin::Loop { loop_line, expr } => ScalarOrigin::Loop {
                loop_line: *loop_line,
                expr: expr.clone(),
            },
        };

        let model_expr = param_name.clone().or(scalar.model_expr);
        let refs_param = param_name.is_some() || scalar.refs_param;
        TrackedScalar {
            value: scalar.value,
            origin,
            model_expr,
            refs_param,
        }
    }

    fn eval_expr(&mut self, expr: &syn::Expr) -> Result<Value, DslEvalError> {
        match expr {
            syn::Expr::Lit(expr_lit) => self.eval_lit(&expr_lit.lit, expr_lit.span()),
            syn::Expr::Paren(p) => self.eval_expr(&p.expr),
            syn::Expr::Group(g) => self.eval_expr(&g.expr),
            syn::Expr::Reference(r) => {
                if r.mutability.is_some() {
                    return Err(self
                        .source
                        .err(r.span(), "mutable references `&mut` are not supported"));
                }
                self.eval_expr(&r.expr)
            }
            syn::Expr::Unary(u) => self.eval_unary(u),
            syn::Expr::Binary(b) => self.eval_binary(b),
            syn::Expr::Cast(c) => self.eval_cast(c),
            syn::Expr::Path(p) => self.eval_path(p),
            syn::Expr::Call(c) => self.eval_call(c),
            syn::Expr::MethodCall(m) => self.eval_method_call(m),
            syn::Expr::Struct(s) => self.eval_struct(s),
            syn::Expr::Tuple(t) => {
                let mut items = Vec::with_capacity(t.elems.len());
                for elem in &t.elems {
                    items.push(self.eval_expr(elem)?);
                }
                Ok(Value::Tuple(items))
            }
            syn::Expr::Array(a) => {
                let mut items = Vec::with_capacity(a.elems.len());
                for elem in &a.elems {
                    items.push(self.eval_expr(elem)?);
                }
                Ok(Value::Array(items))
            }
            syn::Expr::Repeat(r) => {
                let elem = self.eval_expr(&r.expr)?;
                let len_val = self.eval_expr(&r.len)?;
                let count = expect_usize(&len_val, r.len.span(), self.source)?;
                if count > MAX_LOOP_ITERATIONS {
                    return Err(self.source.err(
                        r.span(),
                        format!("array repeat length `{count}` exceeds safety cap"),
                    ));
                }
                Ok(Value::Array(vec![elem; count]))
            }
            syn::Expr::Block(b) => self.eval_block(&b.block),
            syn::Expr::ForLoop(f) => self.eval_for_loop(f),
            syn::Expr::Assign(a) => self.eval_assign(a),
            syn::Expr::Try(t) => self.eval_expr(&t.expr),
            syn::Expr::Macro(m) => self.eval_macro(&m.mac),
            syn::Expr::Return(r) => {
                if let Some(inner) = &r.expr {
                    self.eval_expr(inner)
                } else {
                    Ok(Value::Unit)
                }
            }
            other => Err(self.source.err(
                other.span(),
                "unsupported Rust expression in cadio-design DSL",
            )),
        }
    }

    fn eval_lit(&self, lit: &syn::Lit, span: Span) -> Result<Value, DslEvalError> {
        match lit {
            syn::Lit::Float(f) => {
                let value: f64 = f.base10_parse().map_err(|err| {
                    self.source
                        .err(span, format!("invalid float literal: {err}"))
                })?;
                if !value.is_finite() {
                    return Err(self
                        .source
                        .err(span, "non-finite float literal is not allowed"));
                }
                let (byte_start, byte_end) = self.source.span_range(span);
                let line = self.source.line_col(span).0;
                let expr_text = self.source.slice(span).trim().to_owned();
                Ok(Value::Scalar(TrackedScalar {
                    value: clean_zero(value),
                    origin: match self.active_loop() {
                        Some(loop_line) => ScalarOrigin::Loop {
                            loop_line,
                            expr: expr_text.clone(),
                        },
                        None => ScalarOrigin::DirectLiteral {
                            line,
                            byte_start,
                            byte_end,
                        },
                    },
                    model_expr: Some(fmt_rust_float(clean_zero(value))),
                    refs_param: false,
                }))
            }
            syn::Lit::Int(i) => {
                let value: i64 = i.base10_parse().map_err(|err| {
                    self.source
                        .err(span, format!("invalid integer literal: {err}"))
                })?;
                let (byte_start, byte_end) = self.source.span_range(span);
                let line = self.source.line_col(span).0;
                Ok(Value::Int {
                    value,
                    span_line: line,
                    byte_start,
                    byte_end,
                    is_literal: true,
                    from_loop: self.active_loop(),
                    expr_text: self.source.slice(span).trim().to_owned(),
                })
            }
            syn::Lit::Str(s) => Ok(Value::Str(s.value())),
            syn::Lit::Bool(b) => Ok(Value::Bool(b.value)),
            other => Err(self
                .source
                .err(other.span(), "unsupported literal kind in cadio-design DSL")),
        }
    }

    fn eval_unary(&mut self, u: &syn::ExprUnary) -> Result<Value, DslEvalError> {
        match u.op {
            syn::UnOp::Neg(_) => {
                // Keep `-12.5` (direct unary negation of a numeric literal) as DirectLiteral
                // whose byte range spans the `-` sign too.
                if let syn::Expr::Lit(expr_lit) = u.expr.as_ref() {
                    match &expr_lit.lit {
                        syn::Lit::Float(f) => {
                            let mag: f64 = f.base10_parse().map_err(|err| {
                                self.source
                                    .err(u.span(), format!("invalid float literal: {err}"))
                            })?;
                            let value = clean_zero(-mag);
                            if !value.is_finite() {
                                return Err(self.source.err(u.span(), "non-finite float"));
                            }
                            let (byte_start, byte_end) = self.source.span_range(u.span());
                            let line = self.source.line_col(u.span()).0;
                            let expr_text = self.source.slice(u.span()).trim().to_owned();
                            return Ok(Value::Scalar(TrackedScalar {
                                value,
                                origin: match self.active_loop() {
                                    Some(loop_line) => ScalarOrigin::Loop {
                                        loop_line,
                                        expr: expr_text,
                                    },
                                    None => ScalarOrigin::DirectLiteral {
                                        line,
                                        byte_start,
                                        byte_end,
                                    },
                                },
                                model_expr: Some(fmt_rust_float(value)),
                                refs_param: false,
                            }));
                        }
                        syn::Lit::Int(i) => {
                            let mag: i64 = i.base10_parse().map_err(|err| {
                                self.source
                                    .err(u.span(), format!("invalid integer literal: {err}"))
                            })?;
                            let value = mag.checked_neg().ok_or_else(|| {
                                self.source.err(u.span(), "integer negation overflow")
                            })?;
                            let (byte_start, byte_end) = self.source.span_range(u.span());
                            let line = self.source.line_col(u.span()).0;
                            return Ok(Value::Int {
                                value,
                                span_line: line,
                                byte_start,
                                byte_end,
                                is_literal: true,
                                from_loop: self.active_loop(),
                                expr_text: self.source.slice(u.span()).trim().to_owned(),
                            });
                        }
                        _ => {}
                    }
                }
                let inner = self.eval_expr(&u.expr)?;
                match inner {
                    Value::Scalar(s) => {
                        let line = self.source.line_col(u.span()).0;
                        let expr_text = self.source.slice(u.span()).trim().to_owned();
                        let model_expr = s.model_expr.as_deref().map(|m| format!("-({m})"));
                        Ok(Value::Scalar(TrackedScalar {
                            value: clean_zero(-s.value),
                            origin: self.formula_or_loop(expr_text, line),
                            model_expr,
                            refs_param: s.refs_param,
                        }))
                    }
                    Value::Int { value, .. } => {
                        let negated = value.checked_neg().ok_or_else(|| {
                            self.source.err(u.span(), "integer negation overflow")
                        })?;
                        let (byte_start, byte_end) = self.source.span_range(u.span());
                        Ok(Value::Int {
                            value: negated,
                            span_line: self.source.line_col(u.span()).0,
                            byte_start,
                            byte_end,
                            is_literal: false,
                            from_loop: self.active_loop(),
                            expr_text: self.source.slice(u.span()).trim().to_owned(),
                        })
                    }
                    _ => Err(self
                        .source
                        .err(u.span(), "unary `-` requires a numeric operand")),
                }
            }
            syn::UnOp::Not(_) => match self.eval_expr(&u.expr)? {
                Value::Bool(b) => Ok(Value::Bool(!b)),
                _ => Err(self
                    .source
                    .err(u.span(), "unary `!` requires a boolean operand")),
            },
            _ => Err(self
                .source
                .err(u.span(), "unsupported unary operator in cadio-design DSL")),
        }
    }

    fn eval_binary(&mut self, b: &syn::ExprBinary) -> Result<Value, DslEvalError> {
        let lhs = self.eval_expr(&b.left)?;
        let rhs = self.eval_expr(&b.right)?;
        let span = b.span();
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();

        match (lhs, rhs) {
            (Value::LengthMm(l), Value::LengthMm(r)) => {
                let (val, op_ch) = match b.op {
                    syn::BinOp::Add(_) => (l.value + r.value, '+'),
                    syn::BinOp::Sub(_) => (l.value - r.value, '-'),
                    _ => {
                        return Err(self.source.err(
                            span,
                            "lengths only support `+` and `-` with another length of the same unit",
                        ));
                    }
                };
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite length arithmetic result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(format!("({a}) {op_ch} ({c})")),
                    _ => None,
                };
                Ok(Value::LengthMm(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            (
                Value::Int {
                    value: l,
                    from_loop: fl,
                    ..
                },
                Value::Int {
                    value: r,
                    from_loop: fr,
                    ..
                },
            ) => {
                let res = match b.op {
                    syn::BinOp::Add(_) => l.checked_add(r),
                    syn::BinOp::Sub(_) => l.checked_sub(r),
                    syn::BinOp::Mul(_) => l.checked_mul(r),
                    syn::BinOp::Div(_) => {
                        if r == 0 {
                            return Err(self.source.err(span, "integer division by zero"));
                        }
                        l.checked_div(r)
                    }
                    syn::BinOp::Rem(_) => {
                        if r == 0 {
                            return Err(self.source.err(span, "integer remainder by zero"));
                        }
                        l.checked_rem(r)
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(span, "unsupported binary operator on integers"));
                    }
                }
                .ok_or_else(|| self.source.err(span, "integer arithmetic overflow"))?;
                let (byte_start, byte_end) = self.source.span_range(span);
                Ok(Value::Int {
                    value: res,
                    span_line: line,
                    byte_start,
                    byte_end,
                    is_literal: false,
                    from_loop: self.active_loop().or(fl).or(fr),
                    expr_text,
                })
            }
            (Value::Scalar(l), Value::Scalar(r)) => {
                let (val, op_ch) = match b.op {
                    syn::BinOp::Add(_) => (l.value + r.value, '+'),
                    syn::BinOp::Sub(_) => (l.value - r.value, '-'),
                    syn::BinOp::Mul(_) => (l.value * r.value, '*'),
                    syn::BinOp::Div(_) => {
                        if r.value == 0.0 {
                            return Err(self.source.err(span, "division by zero"));
                        }
                        (l.value / r.value, '/')
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(span, "unsupported binary operator on floats"));
                    }
                };
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite floating-point result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(join_model_binop(op_ch, a, c)),
                    _ => None,
                };
                Ok(Value::Scalar(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            _ => Err(self.source.err(
                span,
                "mismatched or unsupported operand types in binary expression",
            )),
        }
    }

    fn eval_cast(&mut self, c: &syn::ExprCast) -> Result<Value, DslEvalError> {
        let val = self.eval_expr(&c.expr)?;
        let ty_str = path_or_type_name(&c.ty);
        let span = c.span();
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();
        match ty_str.as_str() {
            "f64" | "f32" => match val {
                Value::Int {
                    value, from_loop, ..
                } => Ok(Value::Scalar(TrackedScalar {
                    value: clean_zero(value as f64),
                    origin: match self.active_loop().or(from_loop) {
                        Some(loop_line) => ScalarOrigin::Loop {
                            loop_line,
                            expr: expr_text,
                        },
                        None => ScalarOrigin::Formula {
                            expr: expr_text,
                            line,
                        },
                    },
                    model_expr: if from_loop.is_some() {
                        None
                    } else {
                        Some(fmt_rust_float(value as f64))
                    },
                    refs_param: false,
                })),
                Value::Scalar(s) => Ok(Value::Scalar(s)),
                _ => Err(self
                    .source
                    .err(span, format!("cannot cast value to `{ty_str}`"))),
            },
            "usize" | "i64" | "i32" | "u32" | "isize" => match val {
                Value::Int { .. } => Ok(val),
                Value::Scalar(s) => {
                    let (byte_start, byte_end) = self.source.span_range(span);
                    Ok(Value::Int {
                        value: s.value as i64,
                        span_line: line,
                        byte_start,
                        byte_end,
                        is_literal: false,
                        from_loop: self.active_loop(),
                        expr_text,
                    })
                }
                _ => Err(self
                    .source
                    .err(span, format!("cannot cast value to `{ty_str}`"))),
            },
            _ => Err(self
                .source
                .err(c.ty.span(), format!("unsupported cast target `{ty_str}`"))),
        }
    }

    fn eval_path(&self, p: &syn::ExprPath) -> Result<Value, DslEvalError> {
        let joined = path_string(&p.path);
        match joined.as_str() {
            "std::f64::consts::PI" | "core::f64::consts::PI" | "f64::consts::PI" | "PI" | "pi" => {
                let line = self.source.line_col(p.span()).0;
                return Ok(Value::Scalar(TrackedScalar {
                    value: std::f64::consts::PI,
                    origin: self.formula_or_loop(joined, line),
                    model_expr: Some("PI".to_owned()),
                    refs_param: false,
                }));
            }
            "Plane::XY" | "cadio_design::Plane::XY" => return Ok(Value::Plane(Plane::XY)),
            "Plane::XZ" | "cadio_design::Plane::XZ" => return Ok(Value::Plane(Plane::XZ)),
            "Plane::YZ" | "cadio_design::Plane::YZ" => return Ok(Value::Plane(Plane::YZ)),
            "None" | "Option::None" | "std::option::Option::None" => {
                return Ok(Value::Option(None));
            }
            "DefeatureMode::Holes"
            | "cadio_model::commands::DefeatureMode::Holes"
            | "cadio_design::DefeatureMode::Holes" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Holes));
            }
            "DefeatureMode::Chamfers"
            | "cadio_model::commands::DefeatureMode::Chamfers"
            | "cadio_design::DefeatureMode::Chamfers" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Chamfers));
            }
            "DefeatureMode::Pockets"
            | "cadio_model::commands::DefeatureMode::Pockets"
            | "cadio_design::DefeatureMode::Pockets" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Pockets));
            }
            "DefeatureMode::Faces"
            | "cadio_model::commands::DefeatureMode::Faces"
            | "cadio_design::DefeatureMode::Faces" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Faces));
            }
            "PartitionKeepMode::AllVolumes"
            | "cadio_model::commands::PartitionKeepMode::AllVolumes"
            | "cadio_design::PartitionKeepMode::AllVolumes" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::AllVolumes));
            }
            "PartitionKeepMode::OnlyVolumes"
            | "cadio_model::commands::PartitionKeepMode::OnlyVolumes"
            | "cadio_design::PartitionKeepMode::OnlyVolumes" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::OnlyVolumes));
            }
            "PartitionKeepMode::Sheets"
            | "cadio_model::commands::PartitionKeepMode::Sheets"
            | "cadio_design::PartitionKeepMode::Sheets" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::Sheets));
            }
            "PartitionKeepMode::Wires"
            | "cadio_model::commands::PartitionKeepMode::Wires"
            | "cadio_design::PartitionKeepMode::Wires" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::Wires));
            }
            "BlendContinuityMode::G1"
            | "cadio_model::commands::BlendContinuityMode::G1"
            | "cadio_design::BlendContinuityMode::G1" => {
                return Ok(Value::BlendContinuityMode(BlendContinuityMode::G1));
            }
            "BlendContinuityMode::G2"
            | "cadio_model::commands::BlendContinuityMode::G2"
            | "cadio_design::BlendContinuityMode::G2" => {
                return Ok(Value::BlendContinuityMode(BlendContinuityMode::G2));
            }
            "Sense::Forward" | "cadio_model::Sense::Forward" => {
                return Ok(Value::Sense(Sense::Forward));
            }
            "Sense::Reversed" | "cadio_model::Sense::Reversed" => {
                return Ok(Value::Sense(Sense::Reversed));
            }
            _ => {}
        }
        match strip_mate_prefix(&joined) {
            "MateKind::Coincident" => return Ok(Value::MateKind(TrackedMateKind::Coincident)),
            "MateKind::Concentric" => return Ok(Value::MateKind(TrackedMateKind::Concentric)),
            "MateKind::Parallel" => return Ok(Value::MateKind(TrackedMateKind::Parallel)),
            "MateKind::Perpendicular" => {
                return Ok(Value::MateKind(TrackedMateKind::Perpendicular));
            }
            _ => {}
        }
        if let Some(ident) = p.path.get_ident() {
            let name = ident.to_string();
            if let Some(binding) = self.lookup(&name) {
                return Ok(binding.value.clone());
            }
            return Err(self
                .source
                .err(p.span(), format!("unknown identifier `{name}`")));
        }
        Err(self
            .source
            .err(p.span(), format!("unsupported path `{joined}`")))
    }

    fn eval_call(&mut self, c: &syn::ExprCall) -> Result<Value, DslEvalError> {
        let syn::Expr::Path(func_path) = c.func.as_ref() else {
            return Err(self
                .source
                .err(c.func.span(), "only named function calls are supported"));
        };
        let fn_name = path_string(&func_path.path);
        let span = c.span();
        let line = self.source.line_col(span).0;

        let mut args = Vec::with_capacity(c.args.len());
        for arg in &c.args {
            args.push(self.eval_expr(arg)?);
        }

        match fn_name.as_str() {
            "Part::new" | "cadio_design::Part::new" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                DocumentId::new(&name).map_err(|err| {
                    self.source.err(
                        c.args[0].span(),
                        format!("invalid part name `{name}`: {err}"),
                    )
                })?;
                Ok(Value::Part(TrackedPart {
                    part: Part::new(name),
                    feature_metas: Vec::new(),
                    explicit_binds: Vec::new(),
                }))
            }
            "Assembly::new" | "cadio_design::Assembly::new" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                if name.trim().is_empty() || name.contains('/') {
                    return Err(self
                        .source
                        .err(c.args[0].span(), format!("invalid assembly name `{name}`")));
                }
                Ok(Value::Assembly(TrackedAssembly {
                    assembly: Assembly::new(&name),
                    occurrence_metas: Vec::new(),
                    fit_metas: Vec::new(),
                    mate_metas: Vec::new(),
                }))
            }
            "TopologyAnchor::new"
            | "cadio_design::TopologyAnchor::new"
            | "cadio_model::TopologyAnchor::new"
            | "cadio_model::mate::TopologyAnchor::new" => {
                check_arity(&fn_name, &args, 5, span, self.source)?;
                let entity = expect_str(&args[0], c.args[0].span(), self.source)?;
                let origin = expect_vec3(&args[1], c.args[1].span(), self.source)?;
                let normal = expect_vec3(&args[2], c.args[2].span(), self.source)?;
                let ref_axis = expect_vec3(&args[3], c.args[3].span(), self.source)?;
                let label = expect_str(&args[4], c.args[4].span(), self.source)?;
                Ok(Value::TopologyAnchor(Box::new(
                    TrackedTopologyAnchor::from_tracked(entity, origin, normal, ref_axis, label),
                )))
            }
            "Point3::new" | "cadio_model::Point3::new" | "cadio_model::geometry::Point3::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let y = expect_scalar(&args[1], c.args[1].span(), self.source)?;
                let z = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Point3([x, y, z]))
            }
            "Vector3::new"
            | "cadio_model::Vector3::new"
            | "cadio_model::geometry::Vector3::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let y = expect_scalar(&args[1], c.args[1].span(), self.source)?;
                let z = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Vector3([x, y, z]))
            }
            "Plane::xy" | "cadio_model::Plane::xy" | "cadio_model::plane::Plane::xy" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::ModelPlane(TrackedModelPlane::xy(
                    line,
                    self.active_loop(),
                )))
            }
            "Plane::new" | "cadio_model::Plane::new" | "cadio_model::plane::Plane::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let origin = expect_point3(&args[0], c.args[0].span(), self.source)?;
                let normal = expect_vector3(&args[1], c.args[1].span(), self.source)?;
                let x_axis = expect_vector3(&args[2], c.args[2].span(), self.source)?;
                let plane = cadio_model::Plane::new(
                    cadio_model::Point3::new(origin[0].value, origin[1].value, origin[2].value),
                    cadio_model::Vector3::new(normal[0].value, normal[1].value, normal[2].value),
                    cadio_model::Vector3::new(x_axis[0].value, x_axis[1].value, x_axis[2].value),
                );
                Ok(Value::ModelPlane(TrackedModelPlane {
                    plane,
                    origin,
                    normal,
                }))
            }
            "Sketch::on" | "cadio_design::Sketch::on" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let plane = expect_plane(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Sketch(empty_sketch(plane, line)))
            }
            "Sketch::on_datum" | "cadio_design::Sketch::on_datum" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let datum = expect_str(&args[0], c.args[0].span(), self.source)?;
                let mut sk = empty_sketch(Plane::XY, line);
                sk.datum_plane = Some(datum);
                Ok(Value::Sketch(sk))
            }
            "Sketch::xy" | "cadio_design::Sketch::xy" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Sketch(empty_sketch(Plane::XY, line)))
            }
            "Sketch::xz" | "cadio_design::Sketch::xz" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Sketch(empty_sketch(Plane::XZ, line)))
            }
            "Sketch::yz" | "cadio_design::Sketch::yz" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Sketch(empty_sketch(Plane::YZ, line)))
            }
            "Placement::origin" | "cadio_design::Placement::origin" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Placement(TrackedPlacement::origin_at(
                    line,
                    self.active_loop(),
                )))
            }
            "Placement::at" | "cadio_design::Placement::at" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                let y = expect_mm_length(&args[1], c.args[1].span(), self.source)?;
                let z = expect_mm_length(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Placement(TrackedPlacement {
                    placement: Placement::at(mm(x.value), mm(y.value), mm(z.value)),
                    x,
                    y,
                    z,
                    spin: TrackedScalar::implicit(
                        0.0,
                        "implicit spin (0.0)",
                        line,
                        self.active_loop(),
                    ),
                    tilt: TrackedScalar::implicit(
                        0.0,
                        "implicit tilt (0.0)",
                        line,
                        self.active_loop(),
                    ),
                    roll: TrackedScalar::implicit(
                        0.0,
                        "implicit roll (0.0)",
                        line,
                        self.active_loop(),
                    ),
                }))
            }
            "ArcTarget::sketch_arc"
            | "ArcTarget::SketchArc"
            | "cadio_design::ArcTarget::sketch_arc"
            | "cadio_design::ArcTarget::SketchArc" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let seg = expect_usize(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::ArcTarget(TrackedArcTarget::SketchArc(seg)))
            }
            "ArcTarget::projected_circle" | "cadio_design::ArcTarget::projected_circle" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let index = expect_usize(&args[0], c.args[0].span(), self.source)?;
                let [x, y] = expect_point2(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::ArcTarget(TrackedArcTarget::ProjectedCircle {
                    index,
                    x,
                    y,
                }))
            }
            "Rule::MinWall" | "cadio_design::Rule::MinWall" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let len = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::Rule(Rule::MinWall(mm(len.value))))
            }
            "Rule::min_wall" | "cadio_design::Rule::min_wall" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let bound = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                let allowance = expect_mm_length(&args[1], c.args[1].span(), self.source)?;
                Ok(Value::Rule(Rule::min_wall(
                    mm(bound.value),
                    mm(allowance.value),
                )))
            }
            "Rule::envelope" | "cadio_design::Rule::envelope" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let x = expect_mm_length(&args[0], c.args[0].span(), self.source)?;
                let y = expect_mm_length(&args[1], c.args[1].span(), self.source)?;
                let z = expect_mm_length(&args[2], c.args[2].span(), self.source)?;
                Ok(Value::Rule(Rule::envelope(
                    mm(x.value),
                    mm(y.value),
                    mm(z.value),
                )))
            }
            "mm" | "cadio_design::mm" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(s))
            }
            "centimetres" | "cadio_design::centimetres" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(self.scale_scalar(s, 10.0, span)))
            }
            "metres" | "cadio_design::metres" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(self.scale_scalar(s, 1000.0, span)))
            }
            "inches" | "cadio_design::inches" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let s = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LengthMm(self.scale_scalar(s, 25.4, span)))
            }
            "body_command" | "cadio_design::body_command" => {
                check_arity(&fn_name, &args, 4, span, self.source)?;
                let w = expect_scalar(&args[0], c.args[0].span(), self.source)?;
                let h = expect_scalar(&args[1], c.args[1].span(), self.source)?;
                let b = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                let a = expect_scalar(&args[3], c.args[3].span(), self.source)?;
                let cmd = Command::CreateBody(CreateBodyParams {
                    width: w.value,
                    height: h.value,
                    below: b.value,
                    above: a.value,
                    name: None,
                    plane: None,
                });
                let fields = [("width", w), ("height", h), ("below", b), ("above", a)]
                    .into_iter()
                    .map(|(k, s)| FieldRecordEntry {
                        json_key: k.to_owned(),
                        ownership: s.to_ownership(self.active_loop(), k),
                        binding_expr: s.as_binding_expr(),
                    })
                    .collect();
                Ok(Value::Command(TrackedCommand {
                    command: cmd,
                    fields,
                }))
            }
            "Command::CreateBody" | "cadio_model::commands::Command::CreateBody" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::CreateProfile" | "cadio_model::commands::Command::CreateProfile" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Boolean" | "cadio_model::commands::Command::Boolean" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Fillet" | "cadio_model::commands::Command::Fillet" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Dimension" | "cadio_model::commands::Command::Dimension" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Shell" | "cadio_model::commands::Command::Shell" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::DatumPlane" | "cadio_model::commands::Command::DatumPlane" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::DatumAxis" | "cadio_model::commands::Command::DatumAxis" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Chamfer" | "cadio_model::commands::Command::Chamfer" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::FilletVariable" | "cadio_model::commands::Command::FilletVariable" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Partition" | "cadio_model::commands::Command::Partition" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Draft" | "cadio_model::commands::Command::Draft" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Sweep" | "cadio_model::commands::Command::Sweep" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Loft" | "cadio_model::commands::Command::Loft" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::OffsetFaces" | "cadio_model::commands::Command::OffsetFaces" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::MoveFaces" | "cadio_model::commands::Command::MoveFaces" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::ReplaceFace" | "cadio_model::commands::Command::ReplaceFace" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::DeleteFaces" | "cadio_model::commands::Command::DeleteFaces" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Defeature" | "cadio_model::commands::Command::Defeature" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Command::Heal" | "cadio_model::commands::Command::Heal" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "FilletParams::new" | "cadio_model::commands::FilletParams::new" => {
                check_arity(&fn_name, &args, 3, span, self.source)?;
                let id = expect_str(&args[0], c.args[0].span(), self.source)?;
                let edges = match &args[1] {
                    Value::Option(None) => None,
                    Value::Option(Some(inner)) => {
                        Some(expect_usize_list(inner, c.args[1].span(), self.source)?)
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(c.args[1].span(), "expected `Option<Vec<usize>>`"));
                    }
                };
                let radius = expect_scalar(&args[2], c.args[2].span(), self.source)?;
                let fields = self.scalar_fields(&[("radius", radius.clone())], self.active_loop());
                Ok(Value::Command(TrackedCommand {
                    command: Command::Fillet(FilletParams::new(id, edges, radius.value)),
                    fields,
                }))
            }
            "LoftSection::feature" | "cadio_design::LoftSection::feature" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let feat = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LoftSection(Box::new(TrackedLoftSection {
                    feature: Some(feat),
                    points: None,
                    arcs: Vec::new(),
                    holes: Vec::new(),
                    plane: None,
                    at: None,
                    unit: None,
                })))
            }
            "LoftSection::points" | "cadio_design::LoftSection::points" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let pts = expect_point2_list(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::LoftSection(Box::new(TrackedLoftSection {
                    feature: None,
                    points: Some(pts),
                    arcs: Vec::new(),
                    holes: Vec::new(),
                    plane: None,
                    at: None,
                    unit: None,
                })))
            }
            "PlaneRef::Named"
            | "cadio_model::commands::PlaneRef::Named"
            | "cadio_design::PlaneRef::Named" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::PlaneRef(TrackedPlaneRef::Named(name)))
            }
            "PlaneRef::Explicit"
            | "cadio_model::commands::PlaneRef::Explicit"
            | "cadio_design::PlaneRef::Explicit" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let pr = expect_plane_ref(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::PlaneRef(pr))
            }
            "DirectionRef::Named"
            | "cadio_model::commands::DirectionRef::Named"
            | "cadio_design::DirectionRef::Named" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let name = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::DirectionRef(TrackedDirectionRef::Named(name)))
            }
            "DirectionRef::Vector"
            | "cadio_model::commands::DirectionRef::Vector"
            | "cadio_design::DirectionRef::Vector" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let vec = expect_vec3(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::DirectionRef(TrackedDirectionRef::Vector(vec)))
            }
            "SweepPath::Text" | "cadio_model::commands::SweepPath::Text" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let text = expect_str(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::SweepPath(TrackedSweepPath::Text(text)))
            }
            "SweepPath::Points" | "cadio_model::commands::SweepPath::Points" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let pts = expect_vec3_list(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::SweepPath(TrackedSweepPath::Points(pts)))
            }
            "SweepPath::Curve" | "cadio_model::commands::SweepPath::Curve" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let curve = expect_sweep_curve(&args[0], c.args[0].span(), self.source)?;
                Ok(Value::SweepPath(TrackedSweepPath::Curve(Box::new(curve))))
            }
            "SweepOptions::new"
            | "cadio_design::SweepOptions::new"
            | "SweepOptions::default"
            | "cadio_design::SweepOptions::default" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::SweepOptions(TrackedSweepOptions::default_at(
                    line,
                    self.active_loop(),
                )))
            }
            "Some" | "Option::Some" | "std::option::Option::Some" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(Value::Option(Some(Box::new(
                    args.into_iter().next().expect("arity 1"),
                ))))
            }
            "Box::new" | "std::boxed::Box::new" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Ok" | "Result::Ok" | "std::result::Result::Ok" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                Ok(args.into_iter().next().expect("arity 1"))
            }
            "Err" | "Result::Err" | "std::result::Result::Err" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let msg = match &args[0] {
                    Value::Str(s) => s.clone(),
                    _ => "design returned `Err(...)`".to_owned(),
                };
                Err(self.source.err(span, msg))
            }
            "Vec::new" | "std::vec::Vec::new" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::Array(Vec::new()))
            }
            "Default::default"
            | "std::default::Default::default"
            | "CreateBodyParams::default"
            | "BooleanParams::default"
            | "FilletParams::default"
            | "DatumPlaneParams::default"
            | "DatumAxisParams::default"
            | "ChamferParams::default"
            | "FilletVariableParams::default"
            | "SweepParams::default"
            | "LoftSectionSpec::default"
            | "LoftParams::default" => {
                check_arity(&fn_name, &args, 0, span, self.source)?;
                Ok(Value::DefaultMarker)
            }
            "f64::from" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                match &args[0] {
                    Value::Int {
                        value, from_loop, ..
                    } => {
                        let expr_text = self.source.slice(span).trim().to_owned();
                        Ok(Value::Scalar(TrackedScalar {
                            value: clean_zero(*value as f64),
                            origin: match self.active_loop().or(*from_loop) {
                                Some(loop_line) => ScalarOrigin::Loop {
                                    loop_line,
                                    expr: expr_text,
                                },
                                None => ScalarOrigin::Formula {
                                    expr: expr_text,
                                    line,
                                },
                            },
                            model_expr: if from_loop.is_some() {
                                None
                            } else {
                                Some(fmt_rust_float(*value as f64))
                            },
                            refs_param: false,
                        }))
                    }
                    Value::Scalar(s) => Ok(Value::Scalar(s.clone())),
                    _ => Err(self
                        .source
                        .err(c.args[0].span(), "`f64::from` expects a numeric value")),
                }
            }
            other => {
                let short = other.strip_prefix("f64::").unwrap_or(other);
                if let Some(res) = self.try_eval_math_fn(short, &args, &c.args, span)? {
                    return Ok(res);
                }
                Err(self
                    .source
                    .err(span, format!("unsupported function call `{fn_name}`")))
            }
        }
    }

    fn try_eval_math_fn(
        &self,
        name: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();

        let (expected, model_fn) = match name {
            "abs" => (1, "abs"),
            "sqrt" => (1, "sqrt"),
            "sin" => (1, "sin"),
            "cos" => (1, "cos"),
            "tan" => (1, "tan"),
            "asin" => (1, "asin"),
            "acos" => (1, "acos"),
            "atan" => (1, "atan"),
            "floor" => (1, "floor"),
            "ceil" => (1, "ceil"),
            "round" => (1, "round"),
            "to_radians" | "to_rad" => (1, "to_rad"),
            "to_degrees" | "to_deg" => (1, "to_deg"),
            "min" => (2, "min"),
            "max" => (2, "max"),
            "atan2" => (2, "atan2"),
            "powf" | "pow" => (2, "pow"),
            "powi" => (2, "pow"),
            _ => return Ok(None),
        };

        check_arity(name, args, expected, span, self.source)?;

        if expected == 1 {
            let x = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
            let val = match name {
                "abs" => x.value.abs(),
                "sqrt" => x.value.sqrt(),
                "sin" => x.value.sin(),
                "cos" => x.value.cos(),
                "tan" => x.value.tan(),
                "asin" => x.value.asin(),
                "acos" => x.value.acos(),
                "atan" => x.value.atan(),
                "floor" => x.value.floor(),
                "ceil" => x.value.ceil(),
                "round" => x.value.round(),
                "to_radians" | "to_rad" => x.value.to_radians(),
                "to_degrees" | "to_deg" => x.value.to_degrees(),
                _ => unreachable!(),
            };
            if !val.is_finite() {
                return Err(self
                    .source
                    .err(span, format!("`{name}` evaluated to a non-finite value")));
            }
            let model_expr = x.model_expr.as_deref().map(|a| format!("{model_fn}({a})"));
            return Ok(Some(Value::Scalar(TrackedScalar {
                value: clean_zero(val),
                origin: self.formula_or_loop(expr_text, line),
                model_expr,
                refs_param: x.refs_param,
            })));
        }

        let a = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
        let (b_val, b_model, b_refs) = if name == "powi" {
            match &args[1] {
                Value::Int {
                    value, from_loop, ..
                } => (
                    *value as f64,
                    if from_loop.is_some() {
                        None
                    } else {
                        Some(value.to_string())
                    },
                    false,
                ),
                _ => {
                    return Err(self
                        .source
                        .err(arg_exprs[1].span(), "`powi` exponent must be an integer"));
                }
            }
        } else {
            let b = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
            (b.value, b.model_expr, b.refs_param)
        };

        let val = match name {
            "min" => a.value.min(b_val),
            "max" => a.value.max(b_val),
            "atan2" => a.value.atan2(b_val),
            "powf" | "pow" => a.value.powf(b_val),
            "powi" => a.value.powi(b_val as i32),
            _ => unreachable!(),
        };
        if !val.is_finite() {
            return Err(self
                .source
                .err(span, format!("`{name}` evaluated to a non-finite value")));
        }
        let model_expr = match (a.model_expr.as_deref(), b_model.as_deref()) {
            (Some(la), Some(rb)) => Some(format!("{model_fn}({la}, {rb})")),
            _ => None,
        };
        Ok(Some(Value::Scalar(TrackedScalar {
            value: clean_zero(val),
            origin: self.formula_or_loop(expr_text, line),
            model_expr,
            refs_param: a.refs_param || b_refs,
        })))
    }

    fn eval_method_call(&mut self, m: &syn::ExprMethodCall) -> Result<Value, DslEvalError> {
        let method = m.method.to_string();
        let full_span = m.span();
        let span = m.method.span();
        let line = self.source.line_col(m.dot_token.span).0;
        let receiver = self.eval_expr(&m.receiver)?;

        // Special handling for closure-taking methods (`constrain` and `set_constraints`).
        if method == "constrain" {
            let Value::Sketch(sketch) = receiver else {
                return Err(self
                    .source
                    .err(m.receiver.span(), "`.constrain(...)` requires a `Sketch`"));
            };
            if m.args.len() != 1 {
                return Err(self
                    .source
                    .err(span, "`.constrain(...)` expects 1 closure argument"));
            }
            let constraints = self.eval_constraint_closure(&m.args[0])?;
            let mut updated = sketch;
            updated.constraints.extend(constraints);
            return Ok(Value::Sketch(updated));
        }

        if method == "set_constraints" {
            let Value::Part(tracked_part) = receiver else {
                return Err(self.source.err(
                    m.receiver.span(),
                    "`.set_constraints(...)` requires a `Part`",
                ));
            };
            if m.args.len() != 3 {
                return Err(self.source.err(
                    span,
                    "`.set_constraints(id, target, |c| ...)` expects 3 arguments",
                ));
            }
            let id_val = self.eval_expr(&m.args[0])?;
            let target_val = self.eval_expr(&m.args[1])?;
            let id = expect_str(&id_val, m.args[0].span(), self.source)?;
            let target = expect_str(&target_val, m.args[1].span(), self.source)?;
            let constraints = self.eval_constraint_closure(&m.args[2])?;
            return self.apply_set_constraints(tracked_part, &id, &target, constraints, line, span);
        }

        let mut args = Vec::with_capacity(m.args.len());
        for arg in &m.args {
            args.push(self.eval_expr(arg)?);
        }

        match receiver {
            Value::Scalar(s) => {
                self.eval_scalar_method(s, &method, &args, &m.args, full_span, span)
            }
            Value::LengthMm(s) => self.eval_length_method(s, &method, &args, m, span),
            Value::Str(s) => match method.as_str() {
                "to_owned" | "to_string" | "into" | "as_str" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    Ok(Value::Str(s))
                }
                _ => Err(self
                    .source
                    .err(span, format!("unsupported method `.{method}` on string"))),
            },
            Value::Array(items) => match method.as_str() {
                "into_iter" | "iter" | "copied" | "cloned" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    Ok(Value::Array(items))
                }
                "enumerate" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    let enumerated = items
                        .into_iter()
                        .enumerate()
                        .map(|(idx, item)| {
                            Value::Tuple(vec![
                                Value::Int {
                                    value: idx as i64,
                                    span_line: line,
                                    byte_start: 0,
                                    byte_end: 0,
                                    is_literal: false,
                                    from_loop: self.active_loop(),
                                    expr_text: idx.to_string(),
                                },
                                item,
                            ])
                        })
                        .collect();
                    Ok(Value::Array(enumerated))
                }
                _ => Err(self
                    .source
                    .err(span, format!("unsupported method `.{method}` on array"))),
            },
            Value::Placement(p) => self.eval_placement_method(p, &method, &args, &m.args, span),
            Value::SweepOptions(opts) => {
                self.eval_sweep_options_method(opts, &method, &args, &m.args, line, span)
            }
            Value::LoftSection(sec) => {
                self.eval_loft_section_method(*sec, &method, &args, &m.args, span)
            }
            Value::Sketch(sk) => self.eval_sketch_method(sk, &method, &args, &m.args, line, span),
            Value::ConstraintBuilderRef => {
                self.eval_constraint_builder_method(&method, &args, &m.args, span)
            }
            Value::Part(tp) => self.eval_part_method(tp, &method, &args, &m.args, line, span),
            Value::Assembly(ta) => {
                self.eval_assembly_method(ta, &method, &args, &m.args, line, span)
            }
            other => Err(self.source.err(
                span,
                format!(
                    "unsupported method `.{method}` on {}",
                    value_kind_name(&other)
                ),
            )),
        }
    }

    fn eval_scalar_method(
        &self,
        recv: TrackedScalar,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        full_span: Span,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(full_span).trim().to_owned();
        let (expected, model_fn) = match method {
            "abs" => (0, "abs"),
            "sqrt" => (0, "sqrt"),
            "sin" => (0, "sin"),
            "cos" => (0, "cos"),
            "tan" => (0, "tan"),
            "asin" => (0, "asin"),
            "acos" => (0, "acos"),
            "atan" => (0, "atan"),
            "floor" => (0, "floor"),
            "ceil" => (0, "ceil"),
            "round" => (0, "round"),
            "to_radians" => (0, "to_rad"),
            "to_degrees" => (0, "to_deg"),
            "min" => (1, "min"),
            "max" => (1, "max"),
            "atan2" => (1, "atan2"),
            "powf" | "pow" => (1, "pow"),
            "powi" => (1, "pow"),
            _ => {
                return Err(self
                    .source
                    .err(span, format!("unsupported method `.{method}` on `f64`")));
            }
        };
        check_arity(method, args, expected, span, self.source)?;

        if expected == 0 {
            let val = match method {
                "abs" => recv.value.abs(),
                "sqrt" => recv.value.sqrt(),
                "sin" => recv.value.sin(),
                "cos" => recv.value.cos(),
                "tan" => recv.value.tan(),
                "asin" => recv.value.asin(),
                "acos" => recv.value.acos(),
                "atan" => recv.value.atan(),
                "floor" => recv.value.floor(),
                "ceil" => recv.value.ceil(),
                "round" => recv.value.round(),
                "to_radians" => recv.value.to_radians(),
                "to_degrees" => recv.value.to_degrees(),
                _ => unreachable!(),
            };
            if !val.is_finite() {
                return Err(self
                    .source
                    .err(span, format!("`.{method}()` evaluated to non-finite value")));
            }
            let model_expr = recv
                .model_expr
                .as_deref()
                .map(|a| format!("{model_fn}({a})"));
            return Ok(Value::Scalar(TrackedScalar {
                value: clean_zero(val),
                origin: self.formula_or_loop(expr_text, line),
                model_expr,
                refs_param: recv.refs_param,
            }));
        }

        let (b_val, b_model, b_refs) = if method == "powi" {
            match &args[0] {
                Value::Int {
                    value, from_loop, ..
                } => (
                    *value as f64,
                    if from_loop.is_some() {
                        None
                    } else {
                        Some(value.to_string())
                    },
                    false,
                ),
                _ => {
                    return Err(self
                        .source
                        .err(arg_exprs[0].span(), "`powi` exponent must be an integer"));
                }
            }
        } else {
            let b = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
            (b.value, b.model_expr, b.refs_param)
        };

        let val = match method {
            "min" => recv.value.min(b_val),
            "max" => recv.value.max(b_val),
            "atan2" => recv.value.atan2(b_val),
            "powf" | "pow" => recv.value.powf(b_val),
            "powi" => recv.value.powi(b_val as i32),
            _ => unreachable!(),
        };
        if !val.is_finite() {
            return Err(self
                .source
                .err(span, format!("`.{method}()` evaluated to non-finite value")));
        }
        let model_expr = match (recv.model_expr.as_deref(), b_model.as_deref()) {
            (Some(la), Some(rb)) => Some(format!("{model_fn}({la}, {rb})")),
            _ => None,
        };
        Ok(Value::Scalar(TrackedScalar {
            value: clean_zero(val),
            origin: self.formula_or_loop(expr_text, line),
            model_expr,
            refs_param: recv.refs_param || b_refs,
        }))
    }

    fn eval_length_method(
        &self,
        recv: TrackedScalar,
        method: &str,
        args: &[Value],
        m: &syn::ExprMethodCall,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity(method, args, 0, span, self.source)?;
        match method {
            "millimetres" | "value" => Ok(Value::Scalar(recv)),
            "to" => {
                let target_ty = m
                    .turbofish
                    .as_ref()
                    .and_then(|tf| tf.args.first())
                    .map(|arg| self.source.slice(arg.span()).trim().to_owned())
                    .unwrap_or_default();
                if target_ty.ends_with("Millimetre") {
                    Ok(Value::LengthMm(recv))
                } else {
                    Err(self
                        .source
                        .err(span, format!("unsupported length target `{target_ty}`")))
                }
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Length`"))),
        }
    }

    fn eval_placement_method(
        &self,
        mut p: TrackedPlacement,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity(method, args, 1, span, self.source)?;
        let deg = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
        match method {
            "turned" => {
                p.placement = p.placement.turned(deg.value);
                p.spin = deg;
            }
            "tilted" => {
                p.placement = p.placement.tilted(deg.value);
                p.tilt = deg;
            }
            "rolled" => {
                p.placement = p.placement.rolled(deg.value);
                p.roll = deg;
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `Placement`"),
                ));
            }
        }
        Ok(Value::Placement(p))
    }

    fn eval_sweep_options_method(
        &self,
        mut opts: TrackedSweepOptions,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity(method, args, 1, span, self.source)?;
        let val = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
        match method {
            "twist_degrees" => {
                let rad_val = clean_zero(val.value.to_radians());
                let expr_text = format!(
                    "({}) * PI / 180.0",
                    self.source.slice(arg_exprs[0].span()).trim()
                );
                let model_expr = val.model_expr.as_deref().map(|m| format!("to_rad({m})"));
                opts.twist_radians = TrackedScalar {
                    value: rad_val,
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: val.refs_param,
                };
                opts.has_twist = true;
            }
            "twist_radians" => {
                opts.twist_radians = val;
                opts.has_twist = true;
            }
            "end_scale" => {
                opts.end_scale = val;
                opts.has_end_scale = true;
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `SweepOptions`"),
                ));
            }
        }
        Ok(Value::SweepOptions(opts))
    }

    fn eval_loft_section_method(
        &self,
        mut sec: TrackedLoftSection,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "plane" | "on" => {
                check_arity(method, args, 1, span, self.source)?;
                sec.plane = Some(expect_plane_ref(
                    &args[0],
                    arg_exprs[0].span(),
                    self.source,
                )?);
                Ok(Value::LoftSection(Box::new(sec)))
            }
            "at" => {
                check_arity(method, args, 1, span, self.source)?;
                sec.at = Some(expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?);
                Ok(Value::LoftSection(Box::new(sec)))
            }
            "arc" => {
                check_arity(method, args, 2, span, self.source)?;
                let after = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let through = expect_point2(&args[1], arg_exprs[1].span(), self.source)?;
                sec.arcs.push((after, through));
                Ok(Value::LoftSection(Box::new(sec)))
            }
            "hole" => {
                check_arity(method, args, 1, span, self.source)?;
                let hole = expect_point2_list(&args[0], arg_exprs[0].span(), self.source)?;
                sec.holes.push(hole);
                Ok(Value::LoftSection(Box::new(sec)))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `LoftSection`"),
            )),
        }
    }

    fn eval_sketch_method(
        &self,
        mut sk: TrackedSketch,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        _line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "named" => {
                check_arity(method, args, 1, span, self.source)?;
                sk.name = Some(expect_str(&args[0], arg_exprs[0].span(), self.source)?);
                Ok(Value::Sketch(sk))
            }
            "at" => {
                check_arity(method, args, 1, span, self.source)?;
                sk.at = Some(expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?);
                Ok(Value::Sketch(sk))
            }
            "points" | "closed_loop" => {
                check_arity(method, args, 1, span, self.source)?;
                sk.points = expect_point2_list(&args[0], arg_exprs[0].span(), self.source)?;
                Ok(Value::Sketch(sk))
            }
            "arc" => {
                check_arity(method, args, 2, span, self.source)?;
                let after = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let through = expect_point2(&args[1], arg_exprs[1].span(), self.source)?;
                sk.arcs.push((after, through));
                Ok(Value::Sketch(sk))
            }
            "hole" => {
                check_arity(method, args, 1, span, self.source)?;
                let hole = expect_point2_list(&args[0], arg_exprs[0].span(), self.source)?;
                sk.holes.push(hole);
                Ok(Value::Sketch(sk))
            }
            "size" => {
                check_arity(method, args, 2, span, self.source)?;
                let w = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                let h = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                sk.size = Some((w, h));
                Ok(Value::Sketch(sk))
            }
            "dimension" => {
                check_arity(method, args, 3, span, self.source)?;
                let segment = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let kind = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let value = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                sk.dimensions.push((segment, kind, value));
                Ok(Value::Sketch(sk))
            }
            "extrude" => {
                check_arity(method, args, 2, span, self.source)?;
                let below = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                let above = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                Ok(Value::ExtrudedSketch(self.finish_sketch(sk, below, above)))
            }
            "extrude_on" => {
                check_arity(method, args, 3, span, self.source)?;
                sk.plane = expect_plane(&args[0], arg_exprs[0].span(), self.source)?;
                let below = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let above = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Ok(Value::ExtrudedSketch(self.finish_sketch(sk, below, above)))
            }
            "extrude_symmetric" => {
                check_arity(method, args, 1, span, self.source)?;
                let thickness = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                let half_val = clean_zero(thickness.value * 0.5);
                let sym_line = self.source.line_col(span).0;
                let expr_text =
                    format!("({}) * 0.5", self.source.slice(arg_exprs[0].span()).trim());
                let model_expr = thickness
                    .model_expr
                    .as_deref()
                    .map(|m| format!("({m}) * 0.5"));
                let half = TrackedScalar {
                    value: half_val,
                    origin: self.formula_or_loop(expr_text, sym_line),
                    model_expr,
                    refs_param: thickness.refs_param,
                };
                Ok(Value::ExtrudedSketch(self.finish_sketch(
                    sk,
                    half.clone(),
                    half,
                )))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Sketch`"))),
        }
    }

    fn finish_sketch(
        &self,
        sk: TrackedSketch,
        below: TrackedScalar,
        above: TrackedScalar,
    ) -> TrackedExtrudedSketch {
        let active_loop = self.active_loop();
        let mut built = if let Some(datum) = &sk.datum_plane {
            Sketch::on_datum(datum.clone())
        } else {
            Sketch::on(sk.plane)
        };
        if let Some(name) = &sk.name {
            built = built.named(name.clone());
        }
        let at_scalar = sk.at.unwrap_or_else(|| {
            TrackedScalar::implicit(0.0, "implicit sketch at (0.0)", sk.init_line, active_loop)
        });
        built = built.at(at_scalar.value);
        let pts_vals: Vec<[f64; 2]> = sk.points.iter().map(|[x, y]| [x.value, y.value]).collect();
        built = built.points(pts_vals);
        for (after, [tx, ty]) in &sk.arcs {
            built = built.arc(*after, [tx.value, ty.value]);
        }
        for hole in &sk.holes {
            let hole_vals: Vec<[f64; 2]> = hole.iter().map(|[x, y]| [x.value, y.value]).collect();
            built = built.hole(hole_vals);
        }
        let (w_scalar, h_scalar) = sk.size.unwrap_or_else(|| {
            (
                TrackedScalar::implicit(
                    0.0,
                    "implicit sketch width (0.0)",
                    sk.init_line,
                    active_loop,
                ),
                TrackedScalar::implicit(
                    0.0,
                    "implicit sketch height (0.0)",
                    sk.init_line,
                    active_loop,
                ),
            )
        });
        built = built.size(w_scalar.value, h_scalar.value);
        for (seg, kind, val) in &sk.dimensions {
            built = built.dimension(*seg, kind.clone(), val.value);
        }
        let tracked_constraints = sk.constraints;
        if !tracked_constraints.is_empty() {
            let snapshot = tracked_constraints.clone();
            built = built.constrain(|c| {
                for item in &snapshot {
                    item.apply_to_builder(c);
                }
            });
        }

        let mut profile_fields = Vec::new();
        for (idx, [px, py]) in sk.points.iter().enumerate() {
            profile_fields.push(FieldRecordEntry {
                json_key: format!("points[{idx}][0]"),
                ownership: px.to_ownership(active_loop, "x"),
                binding_expr: px.as_binding_expr(),
            });
            profile_fields.push(FieldRecordEntry {
                json_key: format!("points[{idx}][1]"),
                ownership: py.to_ownership(active_loop, "y"),
                binding_expr: py.as_binding_expr(),
            });
        }
        for (idx, (_, [tx, ty])) in sk.arcs.iter().enumerate() {
            profile_fields.push(FieldRecordEntry {
                json_key: format!("arcs[{idx}].through[0]"),
                ownership: tx.to_ownership(active_loop, "through[0]"),
                binding_expr: tx.as_binding_expr(),
            });
            profile_fields.push(FieldRecordEntry {
                json_key: format!("arcs[{idx}].through[1]"),
                ownership: ty.to_ownership(active_loop, "through[1]"),
                binding_expr: ty.as_binding_expr(),
            });
        }
        for (h_idx, hole) in sk.holes.iter().enumerate() {
            for (p_idx, [hx, hy]) in hole.iter().enumerate() {
                profile_fields.push(FieldRecordEntry {
                    json_key: format!("holes[{h_idx}][{p_idx}][0]"),
                    ownership: hx.to_ownership(active_loop, "x"),
                    binding_expr: hx.as_binding_expr(),
                });
                profile_fields.push(FieldRecordEntry {
                    json_key: format!("holes[{h_idx}][{p_idx}][1]"),
                    ownership: hy.to_ownership(active_loop, "y"),
                    binding_expr: hy.as_binding_expr(),
                });
            }
        }
        for (d_idx, (_, _, val)) in sk.dimensions.iter().enumerate() {
            profile_fields.push(FieldRecordEntry {
                json_key: format!("dimensions[{d_idx}].value"),
                ownership: val.to_ownership(active_loop, "value"),
                binding_expr: val.as_binding_expr(),
            });
        }
        for (key, scalar) in [
            ("width", &w_scalar),
            ("height", &h_scalar),
            ("below", &below),
            ("above", &above),
            ("at", &at_scalar),
        ] {
            profile_fields.push(FieldRecordEntry {
                json_key: key.to_owned(),
                ownership: scalar.to_ownership(active_loop, key),
                binding_expr: scalar.as_binding_expr(),
            });
        }

        let mut constraint_fields = Vec::new();
        for (c_idx, item) in tracked_constraints.iter().enumerate() {
            item.push_fields(c_idx, active_loop, &mut constraint_fields);
        }

        TrackedExtrudedSketch {
            extruded: built.extrude(below.value, above.value),
            profile_fields,
            constraint_fields,
        }
    }

    fn eval_constraint_closure(
        &mut self,
        expr: &syn::Expr,
    ) -> Result<Vec<TrackedConstraint>, DslEvalError> {
        let syn::Expr::Closure(closure) = expr else {
            return Err(self.source.err(
                expr.span(),
                "expected constraint builder closure `|c| { ... }`",
            ));
        };
        if closure.inputs.len() != 1 {
            return Err(self.source.err(
                closure.inputs.span(),
                "constraint closure must accept exactly 1 parameter",
            ));
        }
        let param_name = match &closure.inputs[0] {
            syn::Pat::Ident(pi) => pi.ident.to_string(),
            syn::Pat::Type(pt) => match pt.pat.as_ref() {
                syn::Pat::Ident(pi) => pi.ident.to_string(),
                other => {
                    return Err(self
                        .source
                        .err(other.span(), "unsupported closure parameter pattern"));
                }
            },
            other => {
                return Err(self
                    .source
                    .err(other.span(), "unsupported closure parameter pattern"));
            }
        };

        let previous = self.active_constraints.replace(Vec::new());
        self.push_scope();
        self.insert_var(
            param_name,
            VarBinding {
                value: Value::ConstraintBuilderRef,
                mutable: false,
            },
        );
        let eval_res = self.eval_expr(&closure.body);
        self.pop_scope();
        let collected = self.active_constraints.take().unwrap_or_default();
        self.active_constraints = previous;
        eval_res?;
        Ok(collected)
    }

    fn eval_constraint_builder_method(
        &mut self,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let constraint = match method {
            "fixed" => {
                check_arity(method, args, 3, span, self.source)?;
                let vertex = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let x = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let y = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                TrackedConstraint::Fixed { vertex, x, y }
            }
            "horizontal" => {
                check_arity(method, args, 1, span, self.source)?;
                let segment = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                TrackedConstraint::Horizontal { segment }
            }
            "vertical" => {
                check_arity(method, args, 1, span, self.source)?;
                let segment = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                TrackedConstraint::Vertical { segment }
            }
            "distance" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let value = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                TrackedConstraint::Distance { a, b, value }
            }
            "parallel" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Parallel { a, b }
            }
            "perpendicular" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Perpendicular { a, b }
            }
            "equal" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Equal { a, b }
            }
            "concentric" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_arc_target(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Concentric { a, b }
            }
            "concentric_arc" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let b_arc = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Concentric {
                    a,
                    b: TrackedArcTarget::SketchArc(b_arc),
                }
            }
            "concentric_circle" => {
                check_arity(method, args, 3, span, self.source)?;
                let a = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let index = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                let [x, y] = expect_point2(&args[2], arg_exprs[2].span(), self.source)?;
                TrackedConstraint::Concentric {
                    a,
                    b: TrackedArcTarget::ProjectedCircle { index, x, y },
                }
            }
            "tangent" => {
                check_arity(method, args, 2, span, self.source)?;
                let line = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let arc = expect_usize(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Tangent { line, arc }
            }
            "radius" => {
                check_arity(method, args, 2, span, self.source)?;
                let arc = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let value = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                TrackedConstraint::Radius { arc, value }
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `ConstraintBuilder`"),
                ));
            }
        };
        if let Some(list) = &mut self.active_constraints {
            list.push(constraint);
        }
        Ok(Value::ConstraintBuilderRef)
    }

    fn apply_set_constraints(
        &self,
        mut tp: TrackedPart,
        id: &str,
        target: &str,
        constraints: Vec<TrackedConstraint>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        self.ensure_feature_id_free(&tp.part, id, span)?;
        let active_loop = self.active_loop();
        let mut fields = Vec::new();
        for (idx, c) in constraints.iter().enumerate() {
            c.push_fields(idx, active_loop, &mut fields);
        }
        let snapshot = constraints;
        tp.part = tp.part.set_constraints(id, target, |builder| {
            for c in &snapshot {
                c.apply_to_builder(builder);
            }
        });
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }

    fn eval_part_method(
        &mut self,
        mut tp: TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        match method {
            "expect" | "unwrap" => {
                // `Part::feature(...)` already returned `Value::Part` on `Ok`; `.expect`/`.unwrap`
                // pass through cleanly.
                let expected = if method == "expect" { 1 } else { 0 };
                check_arity(method, args, expected, span, self.source)?;
                Ok(Value::Part(tp))
            }
            "param" => {
                check_arity(method, args, 2, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let mut expr = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                if let Some(&override_val) = self.overrides.get(&name) {
                    expr = fmt_rust_float(clean_zero(override_val));
                    self.matched_overrides.insert(name.clone());
                }
                tp.part = tp.part.param(name, expr);
                Ok(Value::Part(tp))
            }
            "params" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Array(items) = &args[0] else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        "`.params(...)` expects an array of `(key, expr)` tuples",
                    ));
                };
                for item in items {
                    let Value::Tuple(pair) = item else {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            "`.params(...)` elements must be `(key, expr)` tuples",
                        ));
                    };
                    if pair.len() != 2 {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            "`.params(...)` tuples must have 2 elements",
                        ));
                    }
                    let k = expect_str(&pair[0], arg_exprs[0].span(), self.source)?;
                    let mut v = expect_str(&pair[1], arg_exprs[0].span(), self.source)?;
                    if let Some(&override_val) = self.overrides.get(&k) {
                        v = fmt_rust_float(clean_zero(override_val));
                        self.matched_overrides.insert(k.clone());
                    }
                    tp.part = tp.part.param(k, v);
                }
                Ok(Value::Part(tp))
            }
            "bind" => {
                check_arity(method, args, 2, span, self.source)?;
                let target = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let expr = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                tp.part = tp.part.bind(target.clone(), expr.clone());
                let qualified_target = match cadio_model::parse_binding_target(&target) {
                    Some((rec_id, field_path)) => {
                        let rec = if rec_id.contains('/') {
                            rec_id.to_owned()
                        } else {
                            format!("{}/{rec_id}", tp.part.name())
                        };
                        format!("{rec}.{field_path}")
                    }
                    None => target,
                };
                tp.explicit_binds.push(ExplicitBind {
                    target: qualified_target,
                    expr,
                    line,
                });
                Ok(Value::Part(tp))
            }
            "rule" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Rule(rule) = args[0] else {
                    return Err(self
                        .source
                        .err(arg_exprs[0].span(), "`.rule(...)` expects a `Rule`"));
                };
                tp.part = tp.part.rule(rule);
                Ok(Value::Part(tp))
            }
            "placed" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Placement(p) = &args[0] else {
                    return Err(self
                        .source
                        .err(arg_exprs[0].span(), "`.placed(...)` expects a `Placement`"));
                };
                tp.part = tp.part.placed(p.placement);
                Ok(Value::Part(tp))
            }
            "allow_refused" => {
                check_arity(method, args, 2, span, self.source)?;
                let cap = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let reason = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                tp.part = tp.part.allow_refused(cap, &reason);
                Ok(Value::Part(tp))
            }
            "feature" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Command(cmd) = &args[1] else {
                    return Err(self
                        .source
                        .err(arg_exprs[1].span(), "`.feature(...)` expects a `Command`"));
                };
                tp.part = tp
                    .part
                    .feature(&id, cmd.command.clone())
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: cmd.fields.clone(),
                });
                Ok(Value::Part(tp))
            }
            "box_" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let w = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let h = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let b = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let a = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.validate_box(
                    &tp.part, &id, None, w.value, h.value, b.value, a.value, span,
                )?;
                tp.part = tp.part.box_(&id, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "box_on" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let w = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let h = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let b = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let a = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.validate_box(
                    &tp.part,
                    &id,
                    Some(plane.as_str()),
                    w.value,
                    h.value,
                    b.value,
                    a.value,
                    span,
                )?;
                tp.part = tp
                    .part
                    .box_on(&id, &plane, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "box_named" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let w = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let h = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let b = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let a = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.validate_box(
                    &tp.part, &id, None, w.value, h.value, b.value, a.value, span,
                )?;
                tp.part = tp
                    .part
                    .box_named(&id, &name, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "box_on_named" => {
                check_arity(method, args, 7, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let name = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let w = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let h = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let b = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let a = expect_scalar(&args[6], arg_exprs[6].span(), self.source)?;
                self.validate_box(
                    &tp.part,
                    &id,
                    Some(plane.as_str()),
                    w.value,
                    h.value,
                    b.value,
                    a.value,
                    span,
                )?;
                tp.part = tp
                    .part
                    .box_on_named(&id, &plane, &name, w.value, h.value, b.value, a.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("width", w), ("height", h), ("below", b), ("above", a)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "cylinder" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let radius = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let height = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.cylinder(&id, radius.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self
                        .scalar_fields(&[("radius", radius), ("height", height)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "cylinder_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let radius = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let height = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .cylinder_named(&id, &name, radius.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self
                        .scalar_fields(&[("radius", radius), ("height", height)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "slot" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let length = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let width = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let height = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.slot(&id, length.value, width.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "slot_on" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let length = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let width = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let height = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .slot_on(&id, &plane, length.value, width.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "slot_named" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let length = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let width = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let height = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .slot_named(&id, &name, length.value, width.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "slot_on_named" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let name = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let length = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let width = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let height = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.slot_on_named(
                    &id,
                    &plane,
                    &name,
                    length.value,
                    width.value,
                    height.value,
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("length", length), ("width", width), ("height", height)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "revolve" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let inner = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let outer = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let top = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let height = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let angle = TrackedScalar::implicit(
                    360.0,
                    "implicit revolve angle (360.0)",
                    line,
                    active_loop,
                );
                tp.part = tp
                    .part
                    .revolve(&id, inner.value, outer.value, top.value, height.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("inner", inner),
                            ("outer", outer),
                            ("top", top),
                            ("height", height),
                            ("angle", angle),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "revolve_named" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let inner = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let outer = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let top = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let height = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let angle = TrackedScalar::implicit(
                    360.0,
                    "implicit revolve angle (360.0)",
                    line,
                    active_loop,
                );
                tp.part = tp.part.revolve_named(
                    &id,
                    &name,
                    inner.value,
                    outer.value,
                    top.value,
                    height.value,
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("inner", inner),
                            ("outer", outer),
                            ("top", top),
                            ("height", height),
                            ("angle", angle),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "revolve_about" => {
                check_arity(method, args, 8, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let axis = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let angle = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let inner = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let outer = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let top = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let height = expect_scalar(&args[6], arg_exprs[6].span(), self.source)?;
                let name = expect_opt_str(&args[7], arg_exprs[7].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.revolve_about(
                    &id,
                    &axis,
                    angle.value,
                    inner.value,
                    outer.value,
                    top.value,
                    height.value,
                    name.as_deref(),
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("inner", inner),
                            ("outer", outer),
                            ("top", top),
                            ("height", height),
                            ("angle", angle),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "cut_hole" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let radius = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.cut_hole(&id, &target, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "cut_hole_at" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let hx = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let hy = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let radius = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp
                    .part
                    .cut_hole_at(&id, &target, hx.value, hy.value, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("hole_x", hx), ("hole_y", hy), ("radius", radius)],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "fillet" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let radius = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams::new(target.clone(), None, radius.value));
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet(&id, &target, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_edges" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let radius = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams::new(
                    target.clone(),
                    Some(edges.clone()),
                    radius.value,
                ));
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_edges(&id, &target, edges, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_chain" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let seed_edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let radius = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams {
                    id: target.clone(),
                    seed_edge: Some(seed_edge),
                    tangent_chain: true,
                    radius: radius.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_chain(&id, &target, seed_edge, radius.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("radius", radius)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_chordal" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let chordal_width = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Fillet(FilletParams {
                    id: target.clone(),
                    edges: Some(edges.clone()),
                    chordal_width: Some(chordal_width.value),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .fillet_chordal(&id, &target, edges, chordal_width.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("chordal_width", chordal_width)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_plane" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let plane_name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let offset = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::DatumPlane(DatumPlaneParams {
                    plane: Some(plane_name.clone()),
                    offset: offset.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_plane(&id, &plane_name, offset.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("offset", offset)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_plane_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let plane_name = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let offset = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::DatumPlane(DatumPlaneParams {
                    name: Some(name.clone()),
                    plane: Some(plane_name.clone()),
                    offset: offset.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .datum_plane_named(&id, &name, &plane_name, offset.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("offset", offset)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_plane_frame" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let mp = expect_model_plane(
                    &args[1],
                    arg_exprs[1].span(),
                    line,
                    active_loop,
                    self.source,
                )?;
                let cmd = Command::DatumPlane(DatumPlaneParams {
                    origin: Some([mp.plane.origin.x, mp.plane.origin.y, mp.plane.origin.z]),
                    normal: Some([mp.plane.normal.x, mp.plane.normal.y, mp.plane.normal.z]),
                    x_axis: Some([mp.plane.x_axis.x, mp.plane.x_axis.y, mp.plane.x_axis.z]),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_plane_frame(&id, mp.plane);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: mp.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "datum_axis" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let origin = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let direction = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let orig = [origin[0].value, origin[1].value, origin[2].value];
                let dir = [direction[0].value, direction[1].value, direction[2].value];
                let cmd = Command::DatumAxis(DatumAxisParams {
                    origin: Some(orig),
                    direction: Some(dir),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_axis(&id, orig, dir);
                let mut fields = Vec::new();
                push_vec3_fields("origin", &origin, active_loop, &mut fields);
                push_vec3_fields("direction", &direction, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "datum_axis_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let origin = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let direction = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                let orig = [origin[0].value, origin[1].value, origin[2].value];
                let dir = [direction[0].value, direction[1].value, direction[2].value];
                let cmd = Command::DatumAxis(DatumAxisParams {
                    name: Some(name.clone()),
                    origin: Some(orig),
                    direction: Some(dir),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_axis_named(&id, &name, orig, dir);
                let mut fields = Vec::new();
                push_vec3_fields("origin", &origin, active_loop, &mut fields);
                push_vec3_fields("direction", &direction, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "datum_axis_on" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let axis = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let cmd = Command::DatumAxis(DatumAxisParams {
                    axis: Some(axis.clone()),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.datum_axis_on(&id, &axis);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "chamfer" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let distance = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Chamfer(ChamferParams {
                    id: target.clone(),
                    edges: Some(edges.clone()),
                    distance: distance.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.chamfer(&id, &target, edges, distance.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("distance", distance)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "chamfer_chain" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let seed_edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let distance = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Chamfer(ChamferParams {
                    id: target.clone(),
                    seed_edge: Some(seed_edge),
                    tangent_chain: true,
                    distance: distance.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .chamfer_chain(&id, &target, seed_edge, distance.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("distance", distance)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_variable" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let r0 = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let r1 = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let cmd = Command::FilletVariable(FilletVariableParams {
                    id: target.clone(),
                    edge: Some(edge),
                    edge_id: None,
                    edges: None,
                    edge_ids: None,
                    r0: r0.value,
                    r1: r1.value,
                    law: None,
                    chordal_width: None,
                    continuity: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp
                    .part
                    .fillet_variable(&id, &target, edge, r0.value, r1.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("r0", r0), ("r1", r1)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "fillet_variable_law" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edge = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let law = expect_fillet_radius_law(&args[3], arg_exprs[3].span(), self.source)?;
                let (r0_val, r1_val) = law_endpoint_radii(&law);
                let cmd = Command::FilletVariable(FilletVariableParams {
                    id: target.clone(),
                    edge: Some(edge),
                    edge_id: None,
                    edges: None,
                    edge_ids: None,
                    r0: r0_val,
                    r1: r1_val,
                    law: Some(law.clone()),
                    chordal_width: None,
                    continuity: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_variable_law(&id, &target, edge, law);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "fillet_variable_edges" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edges = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let law = expect_fillet_radius_law(&args[3], arg_exprs[3].span(), self.source)?;
                let (r0_val, r1_val) = law_endpoint_radii(&law);
                let cmd = Command::FilletVariable(FilletVariableParams {
                    id: target.clone(),
                    edge: None,
                    edge_id: None,
                    edges: Some(edges.clone()),
                    edge_ids: None,
                    r0: r0_val,
                    r1: r1_val,
                    law: Some(law.clone()),
                    chordal_width: None,
                    continuity: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.fillet_variable_edges(&id, &target, edges, law);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "partition" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let bodies = expect_str_list(&args[1], arg_exprs[1].span(), self.source)?;
                let keep = expect_partition_keep_mode(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::Partition(PartitionParams {
                    bodies: bodies.clone(),
                    keep: keep.clone(),
                    fuzzy_tolerance: None,
                    split_cells: false,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let body_refs: Vec<&str> = bodies.iter().map(String::as_str).collect();
                tp.part = tp.part.partition(&id, body_refs, keep);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "partition_with" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let bodies = expect_str_list(&args[1], arg_exprs[1].span(), self.source)?;
                let keep = expect_partition_keep_mode(&args[2], arg_exprs[2].span(), self.source)?;
                let fuzzy_tolerance = match &args[3] {
                    Value::Option(None) => None,
                    Value::Option(Some(inner)) => {
                        Some(expect_scalar(inner, arg_exprs[3].span(), self.source)?.value)
                    }
                    other => {
                        return Err(self.source.err(
                            arg_exprs[3].span(),
                            format!(
                                "expected `Option<f64>` for `fuzzy_tolerance`, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let split_cells = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                let cmd = Command::Partition(PartitionParams {
                    bodies: bodies.clone(),
                    keep: keep.clone(),
                    fuzzy_tolerance,
                    split_cells,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let body_refs: Vec<&str> = bodies.iter().map(String::as_str).collect();
                tp.part =
                    tp.part
                        .partition_with(&id, body_refs, keep, fuzzy_tolerance, split_cells);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "draft" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_usize_list(&args[2], arg_exprs[2].span(), self.source)?;
                let neutral_plane = expect_plane_ref(&args[3], arg_exprs[3].span(), self.source)?;
                let pull_direction =
                    expect_direction_ref(&args[4], arg_exprs[4].span(), self.source)?;
                let angle_degrees = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let cmd = Command::Draft(DraftParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    face_ids: None,
                    neutral_plane: neutral_plane.to_plane_ref(),
                    pull_direction: pull_direction.to_direction_ref(),
                    angle_degrees: angle_degrees.value,
                    unit: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.draft(
                    &id,
                    &target,
                    faces,
                    neutral_plane.to_plane_ref(),
                    pull_direction.to_direction_ref(),
                    angle_degrees.value,
                );
                let mut fields = Vec::new();
                neutral_plane.push_fields("neutral_plane", active_loop, &mut fields);
                pull_direction.push_fields("pull_direction", active_loop, &mut fields);
                push_scalar_field("angle_degrees", &angle_degrees, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "sweep" | "sweep_with" => {
                let expected = if method == "sweep" { 3 } else { 4 };
                check_arity(method, args, expected, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let profile = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let spine_in =
                    expect_sweep_spine_input(&args[2], arg_exprs[2].span(), self.source)?;
                let opts = if method == "sweep_with" {
                    let Value::SweepOptions(o) = &args[3] else {
                        return Err(self.source.err(
                            arg_exprs[3].span(),
                            "`.sweep_with(...)` expects `SweepOptions`",
                        ));
                    };
                    o.clone()
                } else {
                    TrackedSweepOptions::default_at(line, active_loop)
                };
                let (path_val, spine_val, mut fields) = match &spine_in {
                    TrackedSweepSpine::Curve(c) => {
                        let mut f = Vec::new();
                        c.push_fields("spine", active_loop, &mut f);
                        (None, Some(Box::new(c.to_sweep_curve())), f)
                    }
                    TrackedSweepSpine::Path(p) => {
                        let mut f = Vec::new();
                        p.push_fields("path", active_loop, &mut f);
                        (Some(p.to_sweep_path()), None, f)
                    }
                };
                let twist_radians = if opts.twist_radians.value == 0.0 && !opts.has_twist {
                    None
                } else {
                    push_scalar_field(
                        "twist_radians",
                        &opts.twist_radians,
                        active_loop,
                        &mut fields,
                    );
                    Some(opts.twist_radians.value)
                };
                if opts.has_end_scale || (opts.end_scale.value - 1.0).abs() > f64::EPSILON {
                    push_scalar_field("end_scale", &opts.end_scale, active_loop, &mut fields);
                }
                let cmd = Command::Sweep(SweepParams {
                    profile: Some(profile.clone()),
                    path: path_val,
                    spine: spine_val,
                    twist_radians,
                    end_scale: opts.end_scale.value,
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = match spine_in {
                    TrackedSweepSpine::Curve(c) => {
                        tp.part
                            .sweep_with(&id, &profile, c.to_sweep_curve(), opts.to_options())
                    }
                    TrackedSweepSpine::Path(p) => {
                        tp.part
                            .sweep_with(&id, &profile, p.to_sweep_path(), opts.to_options())
                    }
                };
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "loft" | "loft_named" => {
                let (id, name_opt, sections_idx) = if method == "loft" {
                    check_arity(method, args, 2, span, self.source)?;
                    (
                        expect_str(&args[0], arg_exprs[0].span(), self.source)?,
                        None,
                        1usize,
                    )
                } else {
                    check_arity(method, args, 3, span, self.source)?;
                    (
                        expect_str(&args[0], arg_exprs[0].span(), self.source)?,
                        Some(expect_str(&args[1], arg_exprs[1].span(), self.source)?),
                        2usize,
                    )
                };
                let tracked_sections = expect_loft_section_list(
                    &args[sections_idx],
                    arg_exprs[sections_idx].span(),
                    self.source,
                )?;
                let specs: Vec<LoftSectionSpec> = tracked_sections
                    .iter()
                    .map(|s| s.to_spec(|f| f.to_owned()))
                    .collect();
                let cmd = Command::Loft(LoftParams {
                    sections: specs,
                    name: name_opt.clone(),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let sections: Vec<LoftSection> = tracked_sections
                    .iter()
                    .map(TrackedLoftSection::to_loft_section)
                    .collect();
                let mut fields = Vec::new();
                for (idx, sec) in tracked_sections.iter().enumerate() {
                    sec.push_fields(idx, active_loop, &mut fields);
                }
                tp.part = match name_opt {
                    Some(name) => tp.part.loft_named(&id, &name, sections),
                    None => tp.part.loft(&id, sections),
                };
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "shell" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let wall = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let open = expect_str(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Shell(ShellParams {
                    id: target.clone(),
                    wall: wall.value,
                    open: Some(open.clone()),
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.shell(&id, &target, wall.value, &open);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("wall", wall)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "offset_faces" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let distance = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::OffsetFaces(OffsetFacesParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    distance: distance.value,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.offset_faces(&id, &target, faces, distance.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("distance", distance)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "move_faces" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let translation = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                let t_arr = [
                    translation[0].value,
                    translation[1].value,
                    translation[2].value,
                ];
                let cmd = Command::MoveFaces(MoveFacesParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    translation: t_arr,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.move_faces(&id, &target, faces, t_arr);
                let mut fields = Vec::new();
                push_vec3_fields("translation", &translation, active_loop, &mut fields);
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            "delete_faces" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::DeleteFaces(DeleteFacesParams {
                    id: target.clone(),
                    faces: faces.clone(),
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.delete_faces(&id, &target, faces);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "defeature" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let mode = expect_defeature_mode(&args[2], arg_exprs[2].span(), self.source)?;
                let faces = expect_u64_list(&args[3], arg_exprs[3].span(), self.source)?;
                let cmd = Command::Defeature(DefeatureParams {
                    id: target.clone(),
                    mode,
                    faces: faces.clone(),
                    linear_tolerance: None,
                    angular_tolerance: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.defeature(&id, &target, mode, faces);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "defeature_holes" | "defeature_chamfers" | "defeature_pockets" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let mode = match method {
                    "defeature_holes" => DefeatureMode::Holes,
                    "defeature_chamfers" => DefeatureMode::Chamfers,
                    _ => DefeatureMode::Pockets,
                };
                let cmd = Command::Defeature(DefeatureParams {
                    id: target.clone(),
                    mode,
                    faces: Vec::new(),
                    linear_tolerance: None,
                    angular_tolerance: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.defeature(&id, &target, mode, []);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "defeature_faces" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let faces = expect_u64_list(&args[2], arg_exprs[2].span(), self.source)?;
                let cmd = Command::Defeature(DefeatureParams {
                    id: target.clone(),
                    mode: DefeatureMode::Faces,
                    faces: faces.clone(),
                    linear_tolerance: None,
                    angular_tolerance: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.defeature_faces(&id, &target, faces);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "heal" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let sew_tolerance = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let min_edge_length = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let resync_pcurves = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                let fix_orientation = expect_bool(&args[5], arg_exprs[5].span(), self.source)?;
                let cmd = Command::Heal(HealParams {
                    id: target.clone(),
                    sew_tolerance: sew_tolerance.value,
                    min_edge_length: min_edge_length.value,
                    resync_pcurves,
                    fix_orientation,
                    preset: None,
                    name: None,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.heal(
                    &id,
                    &target,
                    sew_tolerance.value,
                    min_edge_length.value,
                    resync_pcurves,
                    fix_orientation,
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("sew_tolerance", sew_tolerance),
                            ("min_edge_length", min_edge_length),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "mirror" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let mp = expect_model_plane(
                    &args[2],
                    arg_exprs[2].span(),
                    line,
                    active_loop,
                    self.source,
                )?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let params = MirrorParams {
                    id: target.clone(),
                    name: None,
                    plane: None,
                    origin: Some([mp.plane.origin.x, mp.plane.origin.y, mp.plane.origin.z]),
                    normal: Some([mp.plane.normal.x, mp.plane.normal.y, mp.plane.normal.z]),
                    unit: None,
                };
                let value = serde_json::to_value(params).expect("MirrorParams serializes");
                cadio_model::commands::validate_record(MIRROR, &value)
                    .map_err(|err| self.source.err(span, err))?;
                tp.part = tp.part.mirror(&id, &target, mp.plane);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: mp.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "mirror_named" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let target = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let mp = expect_model_plane(
                    &args[3],
                    arg_exprs[3].span(),
                    line,
                    active_loop,
                    self.source,
                )?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let params = MirrorParams {
                    id: target.clone(),
                    name: Some(name.clone()),
                    plane: None,
                    origin: Some([mp.plane.origin.x, mp.plane.origin.y, mp.plane.origin.z]),
                    normal: Some([mp.plane.normal.x, mp.plane.normal.y, mp.plane.normal.z]),
                    unit: None,
                };
                let value = serde_json::to_value(params).expect("MirrorParams serializes");
                cadio_model::commands::validate_record(MIRROR, &value)
                    .map_err(|err| self.source.err(span, err))?;
                tp.part = tp.part.mirror_named(&id, &name, &target, mp.plane);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: mp.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "mirror_on" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let plane_word = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                let params = MirrorParams {
                    id: target.clone(),
                    name: None,
                    plane: if tp.part.has_datum_plane(&plane_word) {
                        None
                    } else {
                        Some(plane_word.clone())
                    },
                    origin: None,
                    normal: None,
                    unit: None,
                };
                let value = serde_json::to_value(params).expect("MirrorParams serializes");
                cadio_model::commands::validate_record(MIRROR, &value)
                    .map_err(|err| self.source.err(span, err))?;
                tp.part = tp.part.mirror_on(&id, &target, &plane_word);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "heal_industrial" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let cmd = Command::Heal(HealParams {
                    id: target.clone(),
                    preset: Some("industrial".to_owned()),
                    ..Default::default()
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.heal_industrial(&id, &target);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "union" | "subtract" | "intersect" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let a = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let b = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let op = match method {
                    "union" => "union",
                    "subtract" => "difference",
                    _ => "intersection",
                };
                let cmd = Command::Boolean(BooleanParams {
                    a: a.clone(),
                    b: b.clone(),
                    operation: op.to_owned(),
                    fuzzy_tolerance: None,
                    tools: Vec::new(),
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = match method {
                    "union" => tp.part.union(&id, &a, &b),
                    "subtract" => tp.part.subtract(&id, &a, &b),
                    _ => tp.part.intersect(&id, &a, &b),
                };
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "union_fuzzy" | "subtract_fuzzy" | "intersect_fuzzy" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let a = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let b = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let fuzzy_tolerance = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let op = match method {
                    "union_fuzzy" => "union",
                    "subtract_fuzzy" => "difference",
                    _ => "intersection",
                };
                let cmd = Command::Boolean(BooleanParams {
                    a: a.clone(),
                    b: b.clone(),
                    operation: op.to_owned(),
                    fuzzy_tolerance: Some(fuzzy_tolerance.value),
                    tools: Vec::new(),
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = match method {
                    "union_fuzzy" => tp.part.union_fuzzy(&id, &a, &b, fuzzy_tolerance.value),
                    "subtract_fuzzy" => tp.part.subtract_fuzzy(&id, &a, &b, fuzzy_tolerance.value),
                    _ => tp.part.intersect_fuzzy(&id, &a, &b, fuzzy_tolerance.value),
                };
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self
                        .scalar_fields(&[("fuzzy_tolerance", fuzzy_tolerance)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "place_feature" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let Value::Placement(p) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.place_feature(...)` expects a `Placement`",
                    ));
                };
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.place_feature(&id, &target, p.placement);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: p.fields(active_loop),
                });
                Ok(Value::Part(tp))
            }
            "hide" => {
                check_arity(method, args, 3, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let Value::Bool(hidden) = args[2] else {
                    return Err(self
                        .source
                        .err(arg_exprs[2].span(), "`.hide(...)` expects a `bool`"));
                };
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.hide(&id, &target, hidden);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "dimension" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let segment = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let kind = expect_str(&args[3], arg_exprs[3].span(), self.source)?;
                let value = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let cmd = Command::Dimension(DimensionParams {
                    id: target.clone(),
                    segment,
                    kind: kind.clone(),
                    value: value.value,
                });
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                tp.part = tp.part.dimension(&id, &target, segment, &kind, value.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&[("value", value)], active_loop),
                });
                Ok(Value::Part(tp))
            }
            "sketch" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::ExtrudedSketch(ext) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.sketch(...)` expects an `ExtrudedSketch`",
                    ));
                };
                let mut check_profile = ext.extruded.profile_params().clone();
                if check_profile
                    .plane
                    .as_deref()
                    .is_some_and(|p| tp.part.has_datum_plane(p))
                {
                    check_profile.plane = None;
                }
                let cmd = Command::CreateProfile(check_profile);
                self.validate_cmd(&tp.part, &id, &cmd, span)?;
                let has_constraints = !ext.extruded.constraints().is_empty();
                if has_constraints {
                    self.ensure_feature_id_free(&tp.part, &format!("{id}#constraints"), span)?;
                }
                tp.part = tp.part.sketch(&id, ext.extruded.clone());
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: ext.profile_fields.clone(),
                });
                if has_constraints {
                    tp.feature_metas.push(FeatureMeta {
                        line,
                        fields: ext.constraint_fields.clone(),
                    });
                }
                Ok(Value::Part(tp))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Part`"))),
        }
    }

    fn eval_assembly_method(
        &self,
        mut ta: TrackedAssembly,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        match method {
            "expect" | "unwrap" => {
                let expected = if method == "expect" { 1 } else { 0 };
                check_arity(method, args, expected, span, self.source)?;
                Ok(Value::Assembly(ta))
            }
            "place" => {
                check_arity(method, args, 3, span, self.source)?;
                let def = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self
                        .source
                        .err(arg_exprs[1].span(), "`.place(...)` expects a `Placement`"));
                };
                let quantity = expect_u32(&args[2], arg_exprs[2].span(), self.source)?;
                ta.assembly = ta
                    .assembly
                    .place(&def, p.placement, quantity)
                    .map_err(|err| self.source.err(span, err))?;
                ta.occurrence_metas.push(FeatureMeta {
                    line,
                    fields: p.fields(active_loop),
                });
                Ok(Value::Assembly(ta))
            }
            "fit" => {
                check_arity(method, args, 4, span, self.source)?;
                let a = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let declared = expect_mm_length(&args[2], arg_exprs[2].span(), self.source)?;
                let tolerance = expect_mm_length(&args[3], arg_exprs[3].span(), self.source)?;
                ta.assembly = ta
                    .assembly
                    .fit(&a, &b, mm(declared.value), mm(tolerance.value))
                    .map_err(|err| self.source.err(span, err))?;
                ta.fit_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("declared", declared), ("tolerance", tolerance)],
                        active_loop,
                    ),
                });
                Ok(Value::Assembly(ta))
            }
            "mate" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::TopologyAnchor(parent) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.mate(...)` expects a `TopologyAnchor` for `parent`",
                    ));
                };
                let Value::TopologyAnchor(child) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.mate(...)` expects a `TopologyAnchor` for `child`",
                    ));
                };
                let Value::MateKind(kind) = &args[3] else {
                    return Err(self
                        .source
                        .err(arg_exprs[3].span(), "`.mate(...)` expects a `MateKind`"));
                };
                ta.assembly = ta
                    .assembly
                    .mate(
                        &id,
                        parent.anchor.clone(),
                        child.anchor.clone(),
                        kind.to_mate_kind(),
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let mut fields = parent.fields("parent", active_loop);
                fields.extend(child.fields("child", active_loop));
                fields.extend(kind.fields(active_loop));
                ta.mate_metas.push(FeatureMeta { line, fields });
                Ok(Value::Assembly(ta))
            }
            "pattern_linear" => {
                check_arity(method, args, 6, span, self.source)?;
                let def = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.pattern_linear(...)` expects a `Placement`",
                    ));
                };
                let dir = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let count = expect_u32(&args[3], arg_exprs[3].span(), self.source)?;
                let spacing = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let quantity_each = expect_u32(&args[5], arg_exprs[5].span(), self.source)?;
                let before = ta.assembly.occurrences().len();
                ta.assembly = ta
                    .assembly
                    .pattern_linear(
                        &def,
                        p.placement,
                        [dir[0].value, dir[1].value, dir[2].value],
                        count,
                        spacing.value,
                        quantity_each,
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let added = &ta.assembly.occurrences()[before..];
                if added.len() == 1 {
                    ta.occurrence_metas.push(FeatureMeta {
                        line,
                        fields: p.fields(active_loop),
                    });
                } else {
                    for occ in added {
                        ta.occurrence_metas.push(locked_placement_meta(
                            occ.placement,
                            line,
                            "expanded from pattern_linear",
                        ));
                    }
                }
                Ok(Value::Assembly(ta))
            }
            "pattern_circular" => {
                check_arity(method, args, 7, span, self.source)?;
                let def = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.pattern_circular(...)` expects a `Placement`",
                    ));
                };
                let axis_origin = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let axis_dir = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                let count = expect_u32(&args[4], arg_exprs[4].span(), self.source)?;
                let angle_degrees = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let quantity_each = expect_u32(&args[6], arg_exprs[6].span(), self.source)?;
                let before = ta.assembly.occurrences().len();
                ta.assembly = ta
                    .assembly
                    .pattern_circular(
                        &def,
                        p.placement,
                        [
                            axis_origin[0].value,
                            axis_origin[1].value,
                            axis_origin[2].value,
                        ],
                        [axis_dir[0].value, axis_dir[1].value, axis_dir[2].value],
                        count,
                        angle_degrees.value,
                        quantity_each,
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let added = &ta.assembly.occurrences()[before..];
                if added.len() == 1 {
                    ta.occurrence_metas.push(FeatureMeta {
                        line,
                        fields: p.fields(active_loop),
                    });
                } else {
                    for occ in added {
                        ta.occurrence_metas.push(locked_placement_meta(
                            occ.placement,
                            line,
                            "expanded from pattern_circular",
                        ));
                    }
                }
                Ok(Value::Assembly(ta))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `Assembly`"),
            )),
        }
    }

    fn eval_struct(&mut self, s: &syn::ExprStruct) -> Result<Value, DslEvalError> {
        let name = path_string(&s.path);
        let span = s.span();
        let active_loop = self.active_loop();

        let has_default_rest = match &s.rest {
            None => false,
            Some(rest_expr) => match self.eval_expr(rest_expr)? {
                Value::DefaultMarker => true,
                _ => {
                    return Err(self.source.err(
                        rest_expr.span(),
                        "only `..Default::default()` struct update syntax is supported",
                    ));
                }
            },
        };

        let mut field_vals: BTreeMap<String, (Value, Span)> = BTreeMap::new();
        for field in &s.fields {
            let fname = match &field.member {
                syn::Member::Named(ident) => ident.to_string(),
                syn::Member::Unnamed(idx) => {
                    return Err(self
                        .source
                        .err(idx.span, "unnamed struct field is not supported"));
                }
            };
            let val = self.eval_expr(&field.expr)?;
            field_vals.insert(fname, (val, field.expr.span()));
        }

        match name.as_str() {
            "Point3" | "cadio_model::Point3" | "cadio_model::geometry::Point3" => {
                let x = expect_struct_scalar(&field_vals, "x", span, self.source)?;
                let y = expect_struct_scalar(&field_vals, "y", span, self.source)?;
                let z = expect_struct_scalar(&field_vals, "z", span, self.source)?;
                Ok(Value::Point3([x, y, z]))
            }
            "Vector3" | "cadio_model::Vector3" | "cadio_model::geometry::Vector3" => {
                let x = expect_struct_scalar(&field_vals, "x", span, self.source)?;
                let y = expect_struct_scalar(&field_vals, "y", span, self.source)?;
                let z = expect_struct_scalar(&field_vals, "z", span, self.source)?;
                Ok(Value::Vector3([x, y, z]))
            }
            "cadio_model::Plane" | "cadio_model::plane::Plane" | "Plane" => {
                let (orig_v, orig_span) = field_vals
                    .get("origin")
                    .ok_or_else(|| self.source.err(span, "Plane missing `origin`"))?;
                let origin = expect_point3(orig_v, *orig_span, self.source)?;
                let (norm_v, norm_span) = field_vals
                    .get("normal")
                    .ok_or_else(|| self.source.err(span, "Plane missing `normal`"))?;
                let normal = expect_vector3(norm_v, *norm_span, self.source)?;
                let (x_v, x_span) = field_vals
                    .get("x_axis")
                    .ok_or_else(|| self.source.err(span, "Plane missing `x_axis`"))?;
                let x_axis = expect_vector3(x_v, *x_span, self.source)?;
                Ok(Value::ModelPlane(TrackedModelPlane {
                    plane: cadio_model::Plane {
                        origin: cadio_model::Point3::new(
                            origin[0].value,
                            origin[1].value,
                            origin[2].value,
                        ),
                        normal: cadio_model::Vector3::new(
                            normal[0].value,
                            normal[1].value,
                            normal[2].value,
                        ),
                        x_axis: cadio_model::Vector3::new(
                            x_axis[0].value,
                            x_axis[1].value,
                            x_axis[2].value,
                        ),
                    },
                    origin,
                    normal,
                }))
            }
            "CreateBodyParams" | "cadio_model::commands::CreateBodyParams" => {
                let mut params = CreateBodyParams::default();
                let mut tracked = Vec::new();
                for (key, default_val) in [
                    ("width", params.width),
                    ("height", params.height),
                    ("below", params.below),
                    ("above", params.above),
                ] {
                    let scalar = if let Some((val, fspan)) = field_vals.get(key) {
                        expect_scalar(val, *fspan, self.source)?
                    } else if has_default_rest {
                        TrackedScalar::implicit(
                            default_val,
                            "CreateBodyParams::default()",
                            self.source.line_col(span).0,
                            active_loop,
                        )
                    } else {
                        return Err(self.source.err(span, format!("missing field `{key}`")));
                    };
                    match key {
                        "width" => params.width = scalar.value,
                        "height" => params.height = scalar.value,
                        "below" => params.below = scalar.value,
                        "above" => params.above = scalar.value,
                        _ => unreachable!(),
                    }
                    tracked.push((key, scalar));
                }
                if let Some((val, fspan)) = field_vals.get("name") {
                    params.name = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("plane") {
                    params.plane = expect_opt_str(val, *fspan, self.source)?;
                }
                let fields = tracked
                    .into_iter()
                    .map(|(k, sc)| FieldRecordEntry {
                        json_key: k.to_owned(),
                        ownership: sc.to_ownership(active_loop, k),
                        binding_expr: sc.as_binding_expr(),
                    })
                    .collect();
                Ok(Value::Command(TrackedCommand {
                    command: Command::CreateBody(params),
                    fields,
                }))
            }
            "CreateProfileParams" | "cadio_model::commands::CreateProfileParams" => {
                let mut sk = empty_sketch(Plane::XY, self.source.line_col(span).0);
                if let Some((val, fspan)) = field_vals.get("plane")
                    && let Some(p_str) = expect_opt_str(val, *fspan, self.source)?
                {
                    sk.plane =
                        Plane::parse(Some(&p_str)).map_err(|err| self.source.err(*fspan, err))?;
                }
                if let Some((val, fspan)) = field_vals.get("points") {
                    sk.points = expect_point2_list(val, *fspan, self.source)?;
                } else {
                    return Err(self
                        .source
                        .err(span, "CreateProfileParams missing `points`"));
                }
                if let Some((val, fspan)) = field_vals.get("at") {
                    sk.at = Some(expect_scalar(val, *fspan, self.source)?);
                }
                if let Some((val, fspan)) = field_vals.get("name") {
                    sk.name = expect_opt_str(val, *fspan, self.source)?;
                }
                let width = field_vals
                    .get("width")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?;
                let height = field_vals
                    .get("height")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?;
                if let (Some(w), Some(h)) = (width, height) {
                    sk.size = Some((w, h));
                }
                let below = field_vals
                    .get("below")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?
                    .unwrap_or_else(|| {
                        TrackedScalar::implicit(
                            5.0,
                            "default below (5.0)",
                            sk.init_line,
                            active_loop,
                        )
                    });
                let above = field_vals
                    .get("above")
                    .map(|(v, sp)| expect_scalar(v, *sp, self.source))
                    .transpose()?
                    .unwrap_or_else(|| {
                        TrackedScalar::implicit(
                            5.0,
                            "default above (5.0)",
                            sk.init_line,
                            active_loop,
                        )
                    });
                let ext = self.finish_sketch(sk, below, above);
                Ok(Value::Command(TrackedCommand {
                    command: Command::CreateProfile(ext.extruded.profile_params().clone()),
                    fields: ext.profile_fields,
                }))
            }
            "BooleanParams" | "cadio_model::commands::BooleanParams" => {
                let mut params = BooleanParams::default();
                if let Some((val, fspan)) = field_vals.get("a") {
                    params.a = expect_str(val, *fspan, self.source)?;
                } else if !has_default_rest {
                    return Err(self.source.err(span, "BooleanParams missing `a`"));
                }
                if let Some((val, fspan)) = field_vals.get("b") {
                    params.b = expect_str(val, *fspan, self.source)?;
                } else if !has_default_rest {
                    return Err(self.source.err(span, "BooleanParams missing `b`"));
                }
                if let Some((val, fspan)) = field_vals.get("operation") {
                    params.operation = expect_str(val, *fspan, self.source)?;
                } else if !has_default_rest {
                    return Err(self.source.err(span, "BooleanParams missing `operation`"));
                }
                if let Some((val, fspan)) = field_vals.get("fuzzy_tolerance") {
                    match val {
                        Value::Option(None) => params.fuzzy_tolerance = None,
                        Value::Option(Some(inner)) => {
                            params.fuzzy_tolerance =
                                Some(expect_scalar(inner, *fspan, self.source)?.value);
                        }
                        _ => {
                            return Err(self
                                .source
                                .err(*fspan, "`fuzzy_tolerance` must be `Option<f64>`"));
                        }
                    }
                }
                if let Some((val, fspan)) = field_vals.get("tools") {
                    match val {
                        Value::Array(items) => {
                            let mut tools = Vec::with_capacity(items.len());
                            for item in items {
                                tools.push(expect_str(item, *fspan, self.source)?);
                            }
                            params.tools = tools;
                        }
                        _ => {
                            return Err(self.source.err(*fspan, "`tools` must be a `Vec<String>`"));
                        }
                    }
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::Boolean(params),
                    fields: Vec::new(),
                }))
            }
            "FilletParams" | "cadio_model::commands::FilletParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "FilletParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (rad_val, rad_span) = field_vals
                    .get("radius")
                    .ok_or_else(|| self.source.err(span, "FilletParams missing `radius`"))?;
                let radius = expect_scalar(rad_val, *rad_span, self.source)?;
                let edges = match field_vals.get("edges") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edges` must be `Option<Vec<usize>>`"));
                    }
                };
                let edge_ids = match field_vals.get("edge_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edge_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let seed_edge = match field_vals.get("seed_edge") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`seed_edge` must be `Option<usize>`"));
                    }
                };
                let tangent_chain = match field_vals.get("tangent_chain") {
                    None => false,
                    Some((Value::Bool(b), _)) => *b,
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`tangent_chain` must be `bool`"));
                    }
                };
                let mut fields = self.scalar_fields(&[("radius", radius.clone())], active_loop);
                let angle_tolerance = match field_vals.get("angle_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("angle_tolerance", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`angle_tolerance` must be `Option<f64>`"));
                    }
                };
                let chordal_width = match field_vals.get("chordal_width") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("chordal_width", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`chordal_width` must be `Option<f64>`"));
                    }
                };
                let continuity = match field_vals.get("continuity") {
                    Some((val, fspan)) => expect_opt_blend_continuity(val, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::Fillet(FilletParams {
                        id,
                        edges,
                        edge_ids,
                        seed_edge,
                        tangent_chain,
                        angle_tolerance,
                        radius: radius.value,
                        chordal_width,
                        continuity,
                        ..Default::default()
                    }),
                    fields,
                }))
            }
            "DatumPlaneParams" | "cadio_model::commands::DatumPlaneParams" => {
                let mut params = DatumPlaneParams::default();
                let mut fields = Vec::new();
                if let Some((val, fspan)) = field_vals.get("name") {
                    params.name = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("plane") {
                    params.plane = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("offset") {
                    let off = expect_scalar(val, *fspan, self.source)?;
                    params.offset = off.value;
                    push_scalar_field("offset", &off, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("origin")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.origin = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("origin", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("normal")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.normal = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("normal", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("x_axis")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.x_axis = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("x_axis", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("unit") {
                    params.unit = expect_opt_str(val, *fspan, self.source)?;
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::DatumPlane(params),
                    fields,
                }))
            }
            "DatumAxisParams" | "cadio_model::commands::DatumAxisParams" => {
                let mut params = DatumAxisParams::default();
                let mut fields = Vec::new();
                if let Some((val, fspan)) = field_vals.get("name") {
                    params.name = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("axis") {
                    params.axis = expect_opt_str(val, *fspan, self.source)?;
                }
                if let Some((val, fspan)) = field_vals.get("origin")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.origin = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("origin", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("direction")
                    && let Some(arr) = expect_opt_vec3(val, *fspan, self.source)?
                {
                    params.direction = Some([arr[0].value, arr[1].value, arr[2].value]);
                    push_vec3_fields("direction", &arr, active_loop, &mut fields);
                }
                if let Some((val, fspan)) = field_vals.get("unit") {
                    params.unit = expect_opt_str(val, *fspan, self.source)?;
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::DatumAxis(params),
                    fields,
                }))
            }
            "ChamferParams" | "cadio_model::commands::ChamferParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "ChamferParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (dist_val, dist_span) = field_vals
                    .get("distance")
                    .ok_or_else(|| self.source.err(span, "ChamferParams missing `distance`"))?;
                let distance = expect_scalar(dist_val, *dist_span, self.source)?;
                let edges = match field_vals.get("edges") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edges` must be `Option<Vec<usize>>`"));
                    }
                };
                let edge_ids = match field_vals.get("edge_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edge_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let seed_edge = match field_vals.get("seed_edge") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`seed_edge` must be `Option<usize>`"));
                    }
                };
                let tangent_chain = match field_vals.get("tangent_chain") {
                    None => false,
                    Some((Value::Bool(b), _)) => *b,
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`tangent_chain` must be `bool`"));
                    }
                };
                let mut fields = self.scalar_fields(&[("distance", distance.clone())], active_loop);
                let angle_tolerance = match field_vals.get("angle_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("angle_tolerance", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`angle_tolerance` must be `Option<f64>`"));
                    }
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::Chamfer(ChamferParams {
                        id,
                        edges,
                        edge_ids,
                        seed_edge,
                        tangent_chain,
                        angle_tolerance,
                        distance: distance.value,
                        ..Default::default()
                    }),
                    fields,
                }))
            }
            "FilletVariableParams" | "cadio_model::commands::FilletVariableParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "FilletVariableParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let edge = match field_vals.get("edge") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`edge` must be `Option<usize>`"));
                    }
                };
                let edge_id = match field_vals.get("edge_id") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`edge_id` must be `Option<u64>`"));
                    }
                };
                let edges = match field_vals.get("edges") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_usize_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edges` must be `Option<Vec<usize>>`"));
                    }
                };
                let edge_ids = match field_vals.get("edge_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`edge_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let law = match field_vals.get("law") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_fillet_radius_law(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`law` must be `Option<FilletRadiusLaw>`"));
                    }
                };
                let (r0_val, r0_span) = field_vals
                    .get("r0")
                    .ok_or_else(|| self.source.err(span, "FilletVariableParams missing `r0`"))?;
                let r0 = expect_scalar(r0_val, *r0_span, self.source)?;
                let (r1_val, r1_span) = field_vals
                    .get("r1")
                    .ok_or_else(|| self.source.err(span, "FilletVariableParams missing `r1`"))?;
                let r1 = expect_scalar(r1_val, *r1_span, self.source)?;
                let mut fields =
                    self.scalar_fields(&[("r0", r0.clone()), ("r1", r1.clone())], active_loop);
                let chordal_width = match field_vals.get("chordal_width") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("chordal_width", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`chordal_width` must be `Option<f64>`"));
                    }
                };
                let continuity = match field_vals.get("continuity") {
                    Some((val, fspan)) => expect_opt_blend_continuity(val, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::FilletVariable(FilletVariableParams {
                        id,
                        edge,
                        edge_id,
                        edges,
                        edge_ids,
                        r0: r0.value,
                        r1: r1.value,
                        law,
                        chordal_width,
                        continuity,
                    }),
                    fields,
                }))
            }
            "FilletRadiusLaw::Linear"
            | "cadio_model::commands::FilletRadiusLaw::Linear"
            | "cadio_design::FilletRadiusLaw::Linear" => {
                let (r0_val, r0_span) = field_vals.get("r0").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Linear missing `r0`")
                })?;
                let r0 = expect_scalar(r0_val, *r0_span, self.source)?;
                let (r1_val, r1_span) = field_vals.get("r1").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Linear missing `r1`")
                })?;
                let r1 = expect_scalar(r1_val, *r1_span, self.source)?;
                Ok(Value::FilletRadiusLaw(FilletRadiusLaw::Linear {
                    r0: r0.value,
                    r1: r1.value,
                }))
            }
            "FilletRadiusLaw::Smooth"
            | "cadio_model::commands::FilletRadiusLaw::Smooth"
            | "cadio_design::FilletRadiusLaw::Smooth" => {
                let (r0_val, r0_span) = field_vals.get("r0").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Smooth missing `r0`")
                })?;
                let r0 = expect_scalar(r0_val, *r0_span, self.source)?;
                let (r1_val, r1_span) = field_vals.get("r1").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Smooth missing `r1`")
                })?;
                let r1 = expect_scalar(r1_val, *r1_span, self.source)?;
                Ok(Value::FilletRadiusLaw(FilletRadiusLaw::Smooth {
                    r0: r0.value,
                    r1: r1.value,
                }))
            }
            "FilletRadiusLaw::Table"
            | "cadio_model::commands::FilletRadiusLaw::Table"
            | "cadio_design::FilletRadiusLaw::Table" => {
                let (s_val, s_span) = field_vals.get("samples").ok_or_else(|| {
                    self.source
                        .err(span, "FilletRadiusLaw::Table missing `samples`")
                })?;
                let samples = expect_f64_pair_list(s_val, *s_span, self.source)?;
                Ok(Value::FilletRadiusLaw(FilletRadiusLaw::Table { samples }))
            }
            "PartitionKeepMode::KeepOrigins"
            | "cadio_model::commands::PartitionKeepMode::KeepOrigins"
            | "cadio_design::PartitionKeepMode::KeepOrigins" => {
                let (i_val, i_span) = field_vals.get("indices").ok_or_else(|| {
                    self.source
                        .err(span, "PartitionKeepMode::KeepOrigins missing `indices`")
                })?;
                let indices = expect_usize_list(i_val, *i_span, self.source)?;
                Ok(Value::PartitionKeepMode(PartitionKeepMode::KeepOrigins {
                    indices,
                }))
            }
            "PartitionKeepMode::ExcludeOrigins"
            | "cadio_model::commands::PartitionKeepMode::ExcludeOrigins"
            | "cadio_design::PartitionKeepMode::ExcludeOrigins" => {
                let (i_val, i_span) = field_vals.get("indices").ok_or_else(|| {
                    self.source
                        .err(span, "PartitionKeepMode::ExcludeOrigins missing `indices`")
                })?;
                let indices = expect_usize_list(i_val, *i_span, self.source)?;
                Ok(Value::PartitionKeepMode(
                    PartitionKeepMode::ExcludeOrigins { indices },
                ))
            }
            "PartitionParams" | "cadio_model::commands::PartitionParams" => {
                let (b_val, b_span) = field_vals
                    .get("bodies")
                    .ok_or_else(|| self.source.err(span, "PartitionParams missing `bodies`"))?;
                let bodies = expect_str_list(b_val, *b_span, self.source)?;
                let keep = match field_vals.get("keep") {
                    None => PartitionKeepMode::default(),
                    Some((val, fspan)) => expect_partition_keep_mode(val, *fspan, self.source)?,
                };
                let fuzzy_tolerance = match field_vals.get("fuzzy_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_scalar(inner, *fspan, self.source)?.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`fuzzy_tolerance` must be `Option<f64>`"));
                    }
                };
                let split_cells = match field_vals.get("split_cells") {
                    None => false,
                    Some((val, fspan)) => expect_bool(val, *fspan, self.source)?,
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::Partition(PartitionParams {
                        bodies,
                        keep,
                        fuzzy_tolerance,
                        split_cells,
                    }),
                    fields: Vec::new(),
                }))
            }
            "ExplicitPlane"
            | "cadio_model::commands::ExplicitPlane"
            | "cadio_design::ExplicitPlane" => {
                let (orig_v, orig_span) = field_vals
                    .get("origin")
                    .ok_or_else(|| self.source.err(span, "ExplicitPlane missing `origin`"))?;
                let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                let (norm_v, norm_span) = field_vals
                    .get("normal")
                    .ok_or_else(|| self.source.err(span, "ExplicitPlane missing `normal`"))?;
                let normal = expect_vec3(norm_v, *norm_span, self.source)?;
                let x_axis = match field_vals.get("x_axis") {
                    Some((val, fspan)) => expect_opt_vec3(val, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::PlaneRef(TrackedPlaneRef::Explicit {
                    origin,
                    normal,
                    x_axis,
                }))
            }
            "SweepOptions" | "cadio_design::SweepOptions" => {
                let mut opts =
                    TrackedSweepOptions::default_at(self.source.line_col(span).0, active_loop);
                if let Some((val, fspan)) = field_vals.get("twist_radians") {
                    opts.twist_radians = expect_scalar(val, *fspan, self.source)?;
                    opts.has_twist = true;
                } else if !has_default_rest {
                    return Err(self
                        .source
                        .err(span, "SweepOptions missing `twist_radians`"));
                }
                if let Some((val, fspan)) = field_vals.get("end_scale") {
                    opts.end_scale = expect_scalar(val, *fspan, self.source)?;
                    opts.has_end_scale = true;
                } else if !has_default_rest {
                    return Err(self.source.err(span, "SweepOptions missing `end_scale`"));
                }
                Ok(Value::SweepOptions(opts))
            }
            "SweepCurve::Line"
            | "cadio_model::commands::SweepCurve::Line"
            | "cadio_design::SweepCurve::Line" => {
                let (s_val, s_span) = field_vals
                    .get("start")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Line missing `start`"))?;
                let start = expect_vec3(s_val, *s_span, self.source)?;
                let (e_val, e_span) = field_vals
                    .get("end")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Line missing `end`"))?;
                let end = expect_vec3(e_val, *e_span, self.source)?;
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Line {
                    start,
                    end,
                })))
            }
            "SweepCurve::Circle"
            | "cadio_model::commands::SweepCurve::Circle"
            | "cadio_design::SweepCurve::Circle" => {
                let line = self.source.line_col(span).0;
                let (c_val, c_span) = field_vals
                    .get("centre")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Circle missing `centre`"))?;
                let centre = expect_vec3(c_val, *c_span, self.source)?;
                let (n_val, n_span) = field_vals
                    .get("normal")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Circle missing `normal`"))?;
                let normal = expect_vec3(n_val, *n_span, self.source)?;
                let (r_val, r_span) = field_vals
                    .get("radius")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Circle missing `radius`"))?;
                let radius = expect_scalar(r_val, *r_span, self.source)?;
                let start = match field_vals.get("start") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        0.0,
                        "SweepCurve::Circle default start",
                        line,
                        active_loop,
                    ),
                };
                let span_val = match field_vals.get("span") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        std::f64::consts::TAU,
                        "SweepCurve::Circle default span",
                        line,
                        active_loop,
                    ),
                };
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span: span_val,
                })))
            }
            "SweepCurve::Ellipse"
            | "cadio_model::commands::SweepCurve::Ellipse"
            | "cadio_design::SweepCurve::Ellipse" => {
                let line = self.source.line_col(span).0;
                let (c_val, c_span) = field_vals.get("centre").ok_or_else(|| {
                    self.source
                        .err(span, "SweepCurve::Ellipse missing `centre`")
                })?;
                let centre = expect_vec3(c_val, *c_span, self.source)?;
                let (n_val, n_span) = field_vals.get("normal").ok_or_else(|| {
                    self.source
                        .err(span, "SweepCurve::Ellipse missing `normal`")
                })?;
                let normal = expect_vec3(n_val, *n_span, self.source)?;
                let (x_val, x_span) = field_vals.get("x_axis").ok_or_else(|| {
                    self.source
                        .err(span, "SweepCurve::Ellipse missing `x_axis`")
                })?;
                let x_axis = expect_vec3(x_val, *x_span, self.source)?;
                let (maj_val, maj_span) = field_vals
                    .get("major")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Ellipse missing `major`"))?;
                let major = expect_scalar(maj_val, *maj_span, self.source)?;
                let (min_val, min_span) = field_vals
                    .get("minor")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Ellipse missing `minor`"))?;
                let minor = expect_scalar(min_val, *min_span, self.source)?;
                let start = match field_vals.get("start") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        0.0,
                        "SweepCurve::Ellipse default start",
                        line,
                        active_loop,
                    ),
                };
                let span_val = match field_vals.get("span") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(
                        std::f64::consts::TAU,
                        "SweepCurve::Ellipse default span",
                        line,
                        active_loop,
                    ),
                };
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Ellipse {
                    centre,
                    normal,
                    x_axis,
                    major,
                    minor,
                    start,
                    span: span_val,
                })))
            }
            "SweepCurve::Nurbs"
            | "cadio_model::commands::SweepCurve::Nurbs"
            | "cadio_design::SweepCurve::Nurbs" => {
                let (d_val, d_span) = field_vals
                    .get("degree")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `degree`"))?;
                let degree = expect_usize(d_val, *d_span, self.source)?;
                let (c_val, c_span) = field_vals
                    .get("control")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `control`"))?;
                let control = expect_vec3_list(c_val, *c_span, self.source)?;
                let (w_val, w_span) = field_vals
                    .get("weights")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `weights`"))?;
                let weights = expect_f64_list(w_val, *w_span, self.source)?;
                let (k_val, k_span) = field_vals
                    .get("knots")
                    .ok_or_else(|| self.source.err(span, "SweepCurve::Nurbs missing `knots`"))?;
                let knots = expect_f64_list(k_val, *k_span, self.source)?;
                Ok(Value::SweepCurve(Box::new(TrackedSweepCurve::Nurbs {
                    degree,
                    control,
                    weights,
                    knots,
                })))
            }
            "DraftParams" | "cadio_model::commands::DraftParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "DraftParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let faces = match field_vals.get("faces") {
                    Some((v, fspan)) => expect_usize_list(v, *fspan, self.source)?,
                    None => Vec::new(),
                };
                let face_ids = match field_vals.get("face_ids") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_u64_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`face_ids` must be `Option<Vec<u64>>`"));
                    }
                };
                let (np_val, np_span) = field_vals
                    .get("neutral_plane")
                    .ok_or_else(|| self.source.err(span, "DraftParams missing `neutral_plane`"))?;
                let neutral_plane = expect_plane_ref(np_val, *np_span, self.source)?;
                let (pd_val, pd_span) = field_vals.get("pull_direction").ok_or_else(|| {
                    self.source
                        .err(span, "DraftParams missing `pull_direction`")
                })?;
                let pull_direction = expect_direction_ref(pd_val, *pd_span, self.source)?;
                let (ang_val, ang_span) = field_vals
                    .get("angle_degrees")
                    .ok_or_else(|| self.source.err(span, "DraftParams missing `angle_degrees`"))?;
                let angle_degrees = expect_scalar(ang_val, *ang_span, self.source)?;
                let unit = match field_vals.get("unit") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let mut fields = Vec::new();
                neutral_plane.push_fields("neutral_plane", active_loop, &mut fields);
                pull_direction.push_fields("pull_direction", active_loop, &mut fields);
                push_scalar_field("angle_degrees", &angle_degrees, active_loop, &mut fields);
                Ok(Value::Command(TrackedCommand {
                    command: Command::Draft(DraftParams {
                        id,
                        faces,
                        face_ids,
                        neutral_plane: neutral_plane.to_plane_ref(),
                        pull_direction: pull_direction.to_direction_ref(),
                        angle_degrees: angle_degrees.value,
                        unit,
                    }),
                    fields,
                }))
            }
            "SweepParams" | "cadio_model::commands::SweepParams" => {
                let mut params = SweepParams::default();
                let mut fields = Vec::new();
                if let Some((v, fspan)) = field_vals.get("on") {
                    params.on = expect_opt_str(v, *fspan, self.source)?;
                }
                if let Some((v, fspan)) = field_vals.get("profile") {
                    params.profile = expect_opt_str(v, *fspan, self.source)?;
                }
                if let Some((v, fspan)) = field_vals.get("path") {
                    params.path = match v {
                        Value::Option(None) => None,
                        Value::Option(Some(inner)) => {
                            let tp = expect_sweep_path(inner, *fspan, self.source)?;
                            tp.push_fields("path", active_loop, &mut fields);
                            Some(tp.to_sweep_path())
                        }
                        _ => {
                            return Err(self
                                .source
                                .err(*fspan, "`path` must be `Option<SweepPath>`"));
                        }
                    };
                }
                if let Some((v, fspan)) = field_vals.get("spine") {
                    params.spine = match v {
                        Value::Option(None) => None,
                        Value::Option(Some(inner)) => {
                            let tc = expect_sweep_curve(inner, *fspan, self.source)?;
                            tc.push_fields("spine", active_loop, &mut fields);
                            Some(Box::new(tc.to_sweep_curve()))
                        }
                        _ => {
                            return Err(self
                                .source
                                .err(*fspan, "`spine` must be `Option<Box<SweepCurve>>`"));
                        }
                    };
                }
                if let Some((v, fspan)) = field_vals.get("plane") {
                    params.plane = match v {
                        Value::Option(None) => None,
                        Value::Option(Some(inner)) => {
                            let pr = expect_plane_ref(inner, *fspan, self.source)?;
                            pr.push_fields("plane", active_loop, &mut fields);
                            Some(pr.to_plane_ref())
                        }
                        _ => {
                            return Err(self
                                .source
                                .err(*fspan, "`plane` must be `Option<PlaneRef>`"));
                        }
                    };
                }
                if let Some((v, fspan)) = field_vals.get("twist_degrees") {
                    params.twist_degrees = match v {
                        Value::Option(None) => None,
                        Value::Option(Some(inner)) => {
                            let sc = expect_scalar(inner, *fspan, self.source)?;
                            push_scalar_field("twist_degrees", &sc, active_loop, &mut fields);
                            Some(sc.value)
                        }
                        _ => {
                            return Err(self
                                .source
                                .err(*fspan, "`twist_degrees` must be `Option<f64>`"));
                        }
                    };
                }
                if let Some((v, fspan)) = field_vals.get("twist_radians") {
                    params.twist_radians = match v {
                        Value::Option(None) => None,
                        Value::Option(Some(inner)) => {
                            let sc = expect_scalar(inner, *fspan, self.source)?;
                            push_scalar_field("twist_radians", &sc, active_loop, &mut fields);
                            Some(sc.value)
                        }
                        _ => {
                            return Err(self
                                .source
                                .err(*fspan, "`twist_radians` must be `Option<f64>`"));
                        }
                    };
                }
                if let Some((v, fspan)) = field_vals.get("end_scale") {
                    let sc = expect_scalar(v, *fspan, self.source)?;
                    params.end_scale = sc.value;
                    push_scalar_field("end_scale", &sc, active_loop, &mut fields);
                }
                if let Some((v, fspan)) = field_vals.get("name") {
                    params.name = expect_opt_str(v, *fspan, self.source)?;
                }
                if let Some((v, fspan)) = field_vals.get("unit") {
                    params.unit = expect_opt_str(v, *fspan, self.source)?;
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::Sweep(params),
                    fields,
                }))
            }
            "LoftSectionSpec" | "cadio_model::commands::LoftSectionSpec" => {
                let feature = match field_vals.get("feature") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let points = match field_vals.get("points") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_point2_list(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`points` must be `Option<Vec<[f64; 2]>>`"));
                    }
                };
                let plane = match field_vals.get("plane") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_plane_ref(inner, *fspan, self.source)?)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`plane` must be `Option<PlaneRef>`"));
                    }
                };
                let at = match field_vals.get("at") {
                    Some((v, fspan)) => Some(expect_scalar(v, *fspan, self.source)?),
                    None => None,
                };
                let unit = match field_vals.get("unit") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::LoftSection(Box::new(TrackedLoftSection {
                    feature,
                    points,
                    arcs: Vec::new(),
                    holes: Vec::new(),
                    plane,
                    at,
                    unit,
                })))
            }
            "LoftParams" | "cadio_model::commands::LoftParams" => {
                let (sec_v, sec_span) = field_vals
                    .get("sections")
                    .ok_or_else(|| self.source.err(span, "LoftParams missing `sections`"))?;
                let tracked_sections = expect_loft_section_list(sec_v, *sec_span, self.source)?;
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let mut fields = Vec::new();
                let mut specs = Vec::with_capacity(tracked_sections.len());
                for (idx, sec) in tracked_sections.iter().enumerate() {
                    sec.push_fields(idx, active_loop, &mut fields);
                    specs.push(sec.to_spec(|f| f.to_owned()));
                }
                Ok(Value::Command(TrackedCommand {
                    command: Command::Loft(LoftParams {
                        sections: specs,
                        name,
                        ..Default::default()
                    }),
                    fields,
                }))
            }
            "DimensionParams" | "cadio_model::commands::DimensionParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "DimensionParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (seg_val, seg_span) = field_vals
                    .get("segment")
                    .ok_or_else(|| self.source.err(span, "DimensionParams missing `segment`"))?;
                let segment = expect_usize(seg_val, *seg_span, self.source)?;
                let kind = match field_vals.get("kind") {
                    Some((v, fspan)) => expect_str(v, *fspan, self.source)?,
                    None => String::new(),
                };
                let (val_v, val_span) = field_vals
                    .get("value")
                    .ok_or_else(|| self.source.err(span, "DimensionParams missing `value`"))?;
                let value = expect_scalar(val_v, *val_span, self.source)?;
                let fields = self.scalar_fields(&[("value", value.clone())], active_loop);
                Ok(Value::Command(TrackedCommand {
                    command: Command::Dimension(DimensionParams {
                        id,
                        segment,
                        kind,
                        value: value.value,
                    }),
                    fields,
                }))
            }
            "ShellParams" | "cadio_model::commands::ShellParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "ShellParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let (wall_val, wall_span) = field_vals
                    .get("wall")
                    .ok_or_else(|| self.source.err(span, "ShellParams missing `wall`"))?;
                let wall = expect_scalar(wall_val, *wall_span, self.source)?;
                let open = match field_vals.get("open") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let fields = self.scalar_fields(&[("wall", wall.clone())], active_loop);
                Ok(Value::Command(TrackedCommand {
                    command: Command::Shell(ShellParams {
                        id,
                        wall: wall.value,
                        open,
                    }),
                    fields,
                }))
            }
            "OffsetFacesParams" | "cadio_model::commands::OffsetFacesParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "OffsetFacesParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let faces = match field_vals.get("faces") {
                    Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
                    None if has_default_rest => Vec::new(),
                    None => {
                        return Err(self.source.err(span, "OffsetFacesParams missing `faces`"));
                    }
                };
                let distance = match field_vals.get("distance") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None if has_default_rest => TrackedScalar::implicit(
                        0.0,
                        "OffsetFacesParams::default()",
                        self.source.line_col(span).0,
                        active_loop,
                    ),
                    None => {
                        return Err(self
                            .source
                            .err(span, "OffsetFacesParams missing `distance`"));
                    }
                };
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let fields = self.scalar_fields(&[("distance", distance.clone())], active_loop);
                Ok(Value::Command(TrackedCommand {
                    command: Command::OffsetFaces(OffsetFacesParams {
                        id,
                        faces,
                        distance: distance.value,
                        name,
                    }),
                    fields,
                }))
            }
            "MoveFacesParams" | "cadio_model::commands::MoveFacesParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "MoveFacesParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let faces = match field_vals.get("faces") {
                    Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
                    None if has_default_rest => Vec::new(),
                    None => {
                        return Err(self.source.err(span, "MoveFacesParams missing `faces`"));
                    }
                };
                let translation = match field_vals.get("translation") {
                    Some((v, fspan)) => expect_vec3(v, *fspan, self.source)?,
                    None if has_default_rest => {
                        let line = self.source.line_col(span).0;
                        [
                            TrackedScalar::implicit(
                                0.0,
                                "MoveFacesParams::default()",
                                line,
                                active_loop,
                            ),
                            TrackedScalar::implicit(
                                0.0,
                                "MoveFacesParams::default()",
                                line,
                                active_loop,
                            ),
                            TrackedScalar::implicit(
                                0.0,
                                "MoveFacesParams::default()",
                                line,
                                active_loop,
                            ),
                        ]
                    }
                    None => {
                        return Err(self
                            .source
                            .err(span, "MoveFacesParams missing `translation`"));
                    }
                };
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let mut fields = Vec::new();
                push_vec3_fields("translation", &translation, active_loop, &mut fields);
                Ok(Value::Command(TrackedCommand {
                    command: Command::MoveFaces(MoveFacesParams {
                        id,
                        faces,
                        translation: [
                            translation[0].value,
                            translation[1].value,
                            translation[2].value,
                        ],
                        name,
                    }),
                    fields,
                }))
            }
            "ReplaceSurface::Plane"
            | "cadio_model::commands::ReplaceSurface::Plane"
            | "cadio_design::ReplaceSurface::Plane" => {
                let (orig_v, orig_span) = field_vals.get("origin").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Plane missing `origin`")
                })?;
                let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                let (norm_v, norm_span) = field_vals.get("normal").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Plane missing `normal`")
                })?;
                let normal = expect_vec3(norm_v, *norm_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Plane { origin, normal },
                )))
            }
            "ReplaceSurface::Cylinder"
            | "cadio_model::commands::ReplaceSurface::Cylinder"
            | "cadio_design::ReplaceSurface::Cylinder" => {
                let (orig_v, orig_span) = field_vals.get("origin").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cylinder missing `origin`")
                })?;
                let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                let (ax_v, ax_span) = field_vals.get("axis").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cylinder missing `axis`")
                })?;
                let axis = expect_vec3(ax_v, *ax_span, self.source)?;
                let (r_v, r_span) = field_vals.get("radius").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cylinder missing `radius`")
                })?;
                let radius = expect_scalar(r_v, *r_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Cylinder {
                        origin,
                        axis,
                        radius,
                    },
                )))
            }
            "ReplaceSurface::Cone"
            | "cadio_model::commands::ReplaceSurface::Cone"
            | "cadio_design::ReplaceSurface::Cone" => {
                let (ap_v, ap_span) = field_vals
                    .get("apex")
                    .ok_or_else(|| self.source.err(span, "ReplaceSurface::Cone missing `apex`"))?;
                let apex = expect_vec3(ap_v, *ap_span, self.source)?;
                let (ax_v, ax_span) = field_vals
                    .get("axis")
                    .ok_or_else(|| self.source.err(span, "ReplaceSurface::Cone missing `axis`"))?;
                let axis = expect_vec3(ax_v, *ax_span, self.source)?;
                let (sl_v, sl_span) = field_vals.get("slope").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Cone missing `slope`")
                })?;
                let slope = expect_scalar(sl_v, *sl_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Cone { apex, axis, slope },
                )))
            }
            "ReplaceSurface::Sphere"
            | "cadio_model::commands::ReplaceSurface::Sphere"
            | "cadio_design::ReplaceSurface::Sphere" => {
                let (c_v, c_span) = field_vals.get("centre").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Sphere missing `centre`")
                })?;
                let centre = expect_vec3(c_v, *c_span, self.source)?;
                let (r_v, r_span) = field_vals.get("radius").ok_or_else(|| {
                    self.source
                        .err(span, "ReplaceSurface::Sphere missing `radius`")
                })?;
                let radius = expect_scalar(r_v, *r_span, self.source)?;
                Ok(Value::ReplaceSurface(Box::new(
                    TrackedReplaceSurface::Sphere { centre, radius },
                )))
            }
            "ReplaceFaceParams" | "cadio_model::commands::ReplaceFaceParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "ReplaceFaceParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let face = match field_vals.get("face") {
                    Some((v, fspan)) => expect_u64(v, *fspan, self.source)?,
                    None if has_default_rest => 0,
                    None => {
                        return Err(self.source.err(span, "ReplaceFaceParams missing `face`"));
                    }
                };
                let (surf_v, surf_span) = field_vals
                    .get("surface")
                    .ok_or_else(|| self.source.err(span, "ReplaceFaceParams missing `surface`"))?;
                let surface = expect_replace_surface(surf_v, *surf_span, self.source)?;
                let sense = match field_vals.get("sense") {
                    Some((v, fspan)) => expect_sense(v, *fspan, self.source)?,
                    None => Sense::Forward,
                };
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let mut fields = Vec::new();
                surface.push_fields("surface", active_loop, &mut fields);
                Ok(Value::Command(TrackedCommand {
                    command: Command::ReplaceFace(ReplaceFaceParams {
                        id,
                        face,
                        surface: surface.to_replace_surface(),
                        sense,
                        name,
                    }),
                    fields,
                }))
            }
            "DeleteFacesParams" | "cadio_model::commands::DeleteFacesParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "DeleteFacesParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let faces = match field_vals.get("faces") {
                    Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
                    None if has_default_rest => Vec::new(),
                    None => {
                        return Err(self.source.err(span, "DeleteFacesParams missing `faces`"));
                    }
                };
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::DeleteFaces(DeleteFacesParams { id, faces, name }),
                    fields: Vec::new(),
                }))
            }
            "DefeatureParams" | "cadio_model::commands::DefeatureParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "DefeatureParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let mode = match field_vals.get("mode") {
                    Some((v, fspan)) => expect_defeature_mode(v, *fspan, self.source)?,
                    None if has_default_rest => DefeatureMode::default(),
                    None => {
                        return Err(self.source.err(span, "DefeatureParams missing `mode`"));
                    }
                };
                let faces = match field_vals.get("faces") {
                    Some((v, fspan)) => expect_u64_list(v, *fspan, self.source)?,
                    None => Vec::new(),
                };
                let mut fields = Vec::new();
                let linear_tolerance = match field_vals.get("linear_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("linear_tolerance", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`linear_tolerance` must be `Option<f64>`"));
                    }
                };
                let angular_tolerance = match field_vals.get("angular_tolerance") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        let sc = expect_scalar(inner, *fspan, self.source)?;
                        push_scalar_field("angular_tolerance", &sc, active_loop, &mut fields);
                        Some(sc.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self
                            .source
                            .err(*fspan, "`angular_tolerance` must be `Option<f64>`"));
                    }
                };
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                Ok(Value::Command(TrackedCommand {
                    command: Command::Defeature(DefeatureParams {
                        id,
                        mode,
                        faces,
                        linear_tolerance,
                        angular_tolerance,
                        name,
                    }),
                    fields,
                }))
            }
            "HealParams" | "cadio_model::commands::HealParams" => {
                let (id_val, id_span) = field_vals
                    .get("id")
                    .ok_or_else(|| self.source.err(span, "HealParams missing `id`"))?;
                let id = expect_str(id_val, *id_span, self.source)?;
                let line = self.source.line_col(span).0;
                let sew_tolerance = match field_vals.get("sew_tolerance") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None if has_default_rest => TrackedScalar::implicit(
                        default_sew_tolerance(),
                        "HealParams::default().sew_tolerance",
                        line,
                        active_loop,
                    ),
                    None => {
                        return Err(self.source.err(span, "HealParams missing `sew_tolerance`"));
                    }
                };
                let min_edge_length = match field_vals.get("min_edge_length") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None if has_default_rest => TrackedScalar::implicit(
                        default_min_edge_length(),
                        "HealParams::default().min_edge_length",
                        line,
                        active_loop,
                    ),
                    None => {
                        return Err(self
                            .source
                            .err(span, "HealParams missing `min_edge_length`"));
                    }
                };
                let resync_pcurves = match field_vals.get("resync_pcurves") {
                    Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
                    None if has_default_rest => true,
                    None => {
                        return Err(self.source.err(span, "HealParams missing `resync_pcurves`"));
                    }
                };
                let fix_orientation = match field_vals.get("fix_orientation") {
                    Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
                    None if has_default_rest => true,
                    None => {
                        return Err(self
                            .source
                            .err(span, "HealParams missing `fix_orientation`"));
                    }
                };
                let preset = match field_vals.get("preset") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let name = match field_vals.get("name") {
                    Some((v, fspan)) => expect_opt_str(v, *fspan, self.source)?,
                    None => None,
                };
                let fields = self.scalar_fields(
                    &[
                        ("sew_tolerance", sew_tolerance.clone()),
                        ("min_edge_length", min_edge_length.clone()),
                    ],
                    active_loop,
                );
                Ok(Value::Command(TrackedCommand {
                    command: Command::Heal(HealParams {
                        id,
                        sew_tolerance: sew_tolerance.value,
                        min_edge_length: min_edge_length.value,
                        resync_pcurves,
                        fix_orientation,
                        preset,
                        name,
                    }),
                    fields,
                }))
            }
            "ArcTarget::ProjectedCircle" | "cadio_design::ArcTarget::ProjectedCircle" => {
                let (idx_val, idx_span) = field_vals
                    .get("index")
                    .ok_or_else(|| self.source.err(span, "ProjectedCircle missing `index`"))?;
                let index = expect_usize(idx_val, *idx_span, self.source)?;
                let (ctr_val, ctr_span) = field_vals
                    .get("center")
                    .ok_or_else(|| self.source.err(span, "ProjectedCircle missing `center`"))?;
                let [x, y] = expect_point2(ctr_val, *ctr_span, self.source)?;
                Ok(Value::ArcTarget(TrackedArcTarget::ProjectedCircle {
                    index,
                    x,
                    y,
                }))
            }
            "Rule::MinWallWithin" | "cadio_design::Rule::MinWallWithin" => {
                let (b_val, b_span) = field_vals
                    .get("bound")
                    .ok_or_else(|| self.source.err(span, "MinWallWithin missing `bound`"))?;
                let bound = expect_mm_length(b_val, *b_span, self.source)?;
                let (a_val, a_span) = field_vals
                    .get("allowance")
                    .ok_or_else(|| self.source.err(span, "MinWallWithin missing `allowance`"))?;
                let allowance = expect_mm_length(a_val, *a_span, self.source)?;
                Ok(Value::Rule(Rule::MinWallWithin {
                    bound: mm(bound.value),
                    allowance: mm(allowance.value),
                }))
            }
            "Rule::Mass" | "cadio_design::Rule::Mass" => {
                let (m_val, m_span) = field_vals
                    .get("max_grams")
                    .ok_or_else(|| self.source.err(span, "Rule::Mass missing `max_grams`"))?;
                let max_grams = expect_scalar(m_val, *m_span, self.source)?;
                let density = match field_vals.get("density") {
                    Some((Value::Option(None), _)) | None => None,
                    Some((Value::Option(Some(inner)), fspan)) => {
                        Some(expect_scalar(inner, *fspan, self.source)?.value)
                    }
                    Some((_, fspan)) => {
                        return Err(self.source.err(*fspan, "`density` must be `Option<f64>`"));
                    }
                };
                Ok(Value::Rule(Rule::Mass {
                    max_grams: max_grams.value,
                    density,
                }))
            }
            "Rule::Envelope" | "cadio_design::Rule::Envelope" => {
                let (w_val, w_span) = field_vals
                    .get("within")
                    .ok_or_else(|| self.source.err(span, "Rule::Envelope missing `within`"))?;
                let Value::Array(items) = w_val else {
                    return Err(self
                        .source
                        .err(*w_span, "`within` must be `[Length<Millimetre>; 3]`"));
                };
                if items.len() != 3 {
                    return Err(self.source.err(*w_span, "`within` must have 3 elements"));
                }
                let x = expect_mm_length(&items[0], *w_span, self.source)?;
                let y = expect_mm_length(&items[1], *w_span, self.source)?;
                let z = expect_mm_length(&items[2], *w_span, self.source)?;
                Ok(Value::Rule(Rule::Envelope {
                    within: [mm(x.value), mm(y.value), mm(z.value)],
                }))
            }
            _ => match strip_mate_prefix(&name) {
                "TopologyAnchor" => {
                    let (ent_v, ent_span) = field_vals
                        .get("entity")
                        .ok_or_else(|| self.source.err(span, "TopologyAnchor missing `entity`"))?;
                    let entity = expect_str(ent_v, *ent_span, self.source)?;
                    let (orig_v, orig_span) = field_vals
                        .get("origin")
                        .ok_or_else(|| self.source.err(span, "TopologyAnchor missing `origin`"))?;
                    let origin = expect_vec3(orig_v, *orig_span, self.source)?;
                    let (norm_v, norm_span) = field_vals
                        .get("normal")
                        .ok_or_else(|| self.source.err(span, "TopologyAnchor missing `normal`"))?;
                    let normal = expect_vec3(norm_v, *norm_span, self.source)?;
                    let (ref_v, ref_span) = field_vals.get("ref_axis").ok_or_else(|| {
                        self.source.err(span, "TopologyAnchor missing `ref_axis`")
                    })?;
                    let ref_axis = expect_vec3(ref_v, *ref_span, self.source)?;
                    let label = match field_vals.get("label") {
                        Some((v, fspan)) => expect_str(v, *fspan, self.source)?,
                        None => String::new(),
                    };
                    Ok(Value::TopologyAnchor(Box::new(
                        TrackedTopologyAnchor::from_tracked(
                            entity, origin, normal, ref_axis, label,
                        ),
                    )))
                }
                "MateKind::Distance" => {
                    let (v, fspan) = field_vals.get("value").ok_or_else(|| {
                        self.source.err(span, "MateKind::Distance missing `value`")
                    })?;
                    let value = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Distance { value }))
                }
                "MateKind::Angle" => {
                    let (v, fspan) = field_vals.get("degrees").ok_or_else(|| {
                        self.source.err(span, "MateKind::Angle missing `degrees`")
                    })?;
                    let degrees = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Angle { degrees }))
                }
                "MateKind::Revolute" => {
                    let (v, fspan) = field_vals.get("angle").ok_or_else(|| {
                        self.source.err(span, "MateKind::Revolute missing `angle`")
                    })?;
                    let angle = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Revolute { angle }))
                }
                "MateKind::Slider" => {
                    let (v, fspan) = field_vals.get("offset").ok_or_else(|| {
                        self.source.err(span, "MateKind::Slider missing `offset`")
                    })?;
                    let offset = expect_scalar(v, *fspan, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Slider { offset }))
                }
                "MateKind::Fastened" => {
                    let (off_v, off_span) = field_vals.get("offset").ok_or_else(|| {
                        self.source.err(span, "MateKind::Fastened missing `offset`")
                    })?;
                    let offset = expect_vec3(off_v, *off_span, self.source)?;
                    let (ang_v, ang_span) = field_vals.get("angles").ok_or_else(|| {
                        self.source.err(span, "MateKind::Fastened missing `angles`")
                    })?;
                    let angles = expect_vec3(ang_v, *ang_span, self.source)?;
                    Ok(Value::MateKind(TrackedMateKind::Fastened {
                        offset: Box::new(offset),
                        angles: Box::new(angles),
                    }))
                }
                _ => Err(self
                    .source
                    .err(span, format!("unsupported struct literal `{name}`"))),
            },
        }
    }

    fn eval_for_loop(&mut self, f: &syn::ExprForLoop) -> Result<Value, DslEvalError> {
        let loop_line = self.source.line_col(f.for_token.span).0;
        let items = self.eval_loop_iterable(&f.expr, loop_line)?;
        if items.len() > MAX_LOOP_ITERATIONS {
            return Err(self.source.err(
                f.expr.span(),
                format!(
                    "loop iteration count {} exceeds safety cap ({MAX_LOOP_ITERATIONS})",
                    items.len()
                ),
            ));
        }

        self.loop_stack.push(loop_line);
        let res = (|| -> Result<(), DslEvalError> {
            for item in items {
                self.push_scope();
                self.bind_pattern(&f.pat, item, loop_line, f.expr.span())?;
                self.eval_block(&f.body)?;
                self.pop_scope();
            }
            Ok(())
        })();
        self.loop_stack.pop();
        res?;
        Ok(Value::Unit)
    }

    fn eval_loop_iterable(
        &mut self,
        expr: &syn::Expr,
        loop_line: usize,
    ) -> Result<Vec<Value>, DslEvalError> {
        if let syn::Expr::Range(range) = expr {
            let Some(start_expr) = &range.start else {
                return Err(self
                    .source
                    .err(range.span(), "open-start range `..end` is not supported"));
            };
            let Some(end_expr) = &range.end else {
                return Err(self
                    .source
                    .err(range.span(), "unbounded range `start..` is not supported"));
            };
            let start_val = self.eval_expr(start_expr)?;
            let end_val = self.eval_expr(end_expr)?;
            let start = expect_i64(&start_val, start_expr.span(), self.source)?;
            let end = expect_i64(&end_val, end_expr.span(), self.source)?;
            let inclusive = matches!(range.limits, syn::RangeLimits::Closed(_));
            let count = if inclusive {
                if end < start {
                    0
                } else {
                    (end - start).saturating_add(1) as usize
                }
            } else if end <= start {
                0
            } else {
                (end - start) as usize
            };
            if count > MAX_LOOP_ITERATIONS {
                return Err(self.source.err(
                    range.span(),
                    format!("loop range has {count} iterations (max {MAX_LOOP_ITERATIONS})"),
                ));
            }
            let iter: Box<dyn Iterator<Item = i64>> = if inclusive {
                Box::new(start..=end)
            } else {
                Box::new(start..end)
            };
            let values = iter
                .map(|v| Value::Int {
                    value: v,
                    span_line: loop_line,
                    byte_start: 0,
                    byte_end: 0,
                    is_literal: false,
                    from_loop: Some(loop_line),
                    expr_text: v.to_string(),
                })
                .collect();
            return Ok(values);
        }

        let val = self.eval_expr(expr)?;
        match val {
            Value::Array(items) => Ok(items
                .into_iter()
                .map(|item| mark_value_from_loop(item, loop_line))
                .collect()),
            _ => Err(self.source.err(
                expr.span(),
                "`for` loop expects an integer range (`a..b`, `a..=b`) or array literal `[...]`",
            )),
        }
    }

    fn eval_assign(&mut self, a: &syn::ExprAssign) -> Result<Value, DslEvalError> {
        let syn::Expr::Path(p) = a.left.as_ref() else {
            return Err(self.source.err(
                a.left.span(),
                "only simple variable assignment `var = expr` is supported",
            ));
        };
        let Some(ident) = p.path.get_ident() else {
            return Err(self
                .source
                .err(a.left.span(), "assignment target must be a local variable"));
        };
        let name = ident.to_string();
        let val = self.eval_expr(&a.right)?;
        let line = self.source.line_col(a.span()).0;
        let expr_text = self.source.slice(a.right.span()).trim().to_owned();
        let updated = match val {
            Value::Scalar(s) => Value::Scalar(TrackedScalar {
                value: s.value,
                origin: self.formula_or_loop(expr_text, line),
                model_expr: None,
                refs_param: false,
            }),
            Value::LengthMm(s) => Value::LengthMm(TrackedScalar {
                value: s.value,
                origin: self.formula_or_loop(expr_text, line),
                model_expr: None,
                refs_param: false,
            }),
            other => other,
        };
        self.update_var(&name, updated, a.left.span())?;
        Ok(Value::Unit)
    }

    fn eval_macro(&mut self, mac: &syn::Macro) -> Result<Value, DslEvalError> {
        let name = path_string(&mac.path);
        match name.as_str() {
            "format" | "std::format" => self.eval_format_macro(mac),
            "vec" | "std::vec" => self.eval_vec_macro(mac),
            _ => Err(self
                .source
                .err(mac.span(), format!("unsupported macro `{name}!`"))),
        }
    }

    fn eval_vec_macro(&mut self, mac: &syn::Macro) -> Result<Value, DslEvalError> {
        struct VecArgs {
            items: Vec<syn::Expr>,
            repeat: Option<syn::Expr>,
        }
        impl syn::parse::Parse for VecArgs {
            fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
                if input.is_empty() {
                    return Ok(Self {
                        items: Vec::new(),
                        repeat: None,
                    });
                }
                let first: syn::Expr = input.parse()?;
                if input.peek(syn::Token![;]) {
                    let _: syn::Token![;] = input.parse()?;
                    let count: syn::Expr = input.parse()?;
                    return Ok(Self {
                        items: vec![first],
                        repeat: Some(count),
                    });
                }
                let mut items = vec![first];
                while input.peek(syn::Token![,]) {
                    let _: syn::Token![,] = input.parse()?;
                    if input.is_empty() {
                        break;
                    }
                    items.push(input.parse()?);
                }
                Ok(Self {
                    items,
                    repeat: None,
                })
            }
        }
        let parsed: VecArgs = mac.parse_body().map_err(|err| {
            self.source
                .err(mac.span(), format!("invalid `vec!`: {err}"))
        })?;
        if let Some(count_expr) = parsed.repeat {
            let elem = self.eval_expr(&parsed.items[0])?;
            let count_val = self.eval_expr(&count_expr)?;
            let count = expect_usize(&count_val, count_expr.span(), self.source)?;
            if count > MAX_LOOP_ITERATIONS {
                return Err(self
                    .source
                    .err(mac.span(), format!("`vec![_; {count}]` exceeds safety cap")));
            }
            return Ok(Value::Array(vec![elem; count]));
        }
        let mut out = Vec::with_capacity(parsed.items.len());
        for expr in &parsed.items {
            out.push(self.eval_expr(expr)?);
        }
        Ok(Value::Array(out))
    }

    fn eval_format_macro(&mut self, mac: &syn::Macro) -> Result<Value, DslEvalError> {
        struct FormatArgs {
            template: syn::LitStr,
            args: Vec<syn::Expr>,
        }
        impl syn::parse::Parse for FormatArgs {
            fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
                let template: syn::LitStr = input.parse()?;
                let mut args = Vec::new();
                while input.peek(syn::Token![,]) {
                    let _: syn::Token![,] = input.parse()?;
                    if input.is_empty() {
                        break;
                    }
                    args.push(input.parse()?);
                }
                Ok(Self { template, args })
            }
        }
        let parsed: FormatArgs = mac.parse_body().map_err(|err| {
            self.source
                .err(mac.span(), format!("invalid `format!`: {err}"))
        })?;

        let mut pos_vals = Vec::with_capacity(parsed.args.len());
        let mut named_vals: BTreeMap<String, Value> = BTreeMap::new();
        for arg in &parsed.args {
            if let syn::Expr::Assign(assign) = arg
                && let syn::Expr::Path(p) = assign.left.as_ref()
                && let Some(ident) = p.path.get_ident()
            {
                let v = self.eval_expr(&assign.right)?;
                named_vals.insert(ident.to_string(), v);
            } else {
                pos_vals.push(self.eval_expr(arg)?);
            }
        }

        let fmt_str = parsed.template.value();
        let mut out = String::new();
        let chars: Vec<char> = fmt_str.chars().collect();
        let mut i = 0usize;
        let mut next_pos = 0usize;

        while i < chars.len() {
            if chars[i] == '{' {
                if i + 1 < chars.len() && chars[i + 1] == '{' {
                    out.push('{');
                    i += 2;
                    continue;
                }
                let start = i + 1;
                let mut end = start;
                while end < chars.len() && chars[end] != '}' {
                    end += 1;
                }
                if end >= chars.len() {
                    return Err(self
                        .source
                        .err(parsed.template.span(), "unclosed `{` in `format!`"));
                }
                let inner: String = chars[start..end].iter().collect();
                let (key, spec) = match inner.split_once(':') {
                    Some((k, s)) => (k.trim(), Some(s)),
                    None => (inner.trim(), None),
                };
                let val = if key.is_empty() {
                    let v = pos_vals.get(next_pos).ok_or_else(|| {
                        self.source
                            .err(mac.span(), "not enough positional arguments for `format!`")
                    })?;
                    next_pos += 1;
                    v.clone()
                } else if let Ok(idx) = key.parse::<usize>() {
                    pos_vals
                        .get(idx)
                        .ok_or_else(|| {
                            self.source.err(
                                mac.span(),
                                format!("missing positional arg {idx} in `format!`"),
                            )
                        })?
                        .clone()
                } else if let Some(v) = named_vals.get(key) {
                    v.clone()
                } else if let Some(binding) = self.lookup(key) {
                    binding.value.clone()
                } else {
                    return Err(self
                        .source
                        .err(mac.span(), format!("unknown `format!` argument `{key}`")));
                };
                out.push_str(&format_value(&val, spec, mac.span(), self.source)?);
                i = end + 1;
            } else if chars[i] == '}' {
                if i + 1 < chars.len() && chars[i + 1] == '}' {
                    out.push('}');
                    i += 2;
                    continue;
                }
                return Err(self
                    .source
                    .err(parsed.template.span(), "unmatched `}` in `format!`"));
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        Ok(Value::Str(out))
    }

    fn formula_or_loop(&self, expr: String, line: usize) -> ScalarOrigin {
        match self.active_loop() {
            Some(loop_line) => ScalarOrigin::Loop { loop_line, expr },
            None => ScalarOrigin::Formula { expr, line },
        }
    }

    fn scale_scalar(&self, s: TrackedScalar, factor: f64, span: Span) -> TrackedScalar {
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();
        let model_expr = s
            .model_expr
            .as_deref()
            .map(|m| format!("({m}) * {}", fmt_rust_float(factor)));
        TrackedScalar {
            value: clean_zero(s.value * factor),
            origin: self.formula_or_loop(expr_text, line),
            model_expr,
            refs_param: s.refs_param,
        }
    }

    fn scalar_fields(
        &self,
        items: &[(&str, TrackedScalar)],
        active_loop: Option<usize>,
    ) -> Vec<FieldRecordEntry> {
        items
            .iter()
            .map(|(k, s)| FieldRecordEntry {
                json_key: (*k).to_owned(),
                ownership: s.to_ownership(active_loop, k),
                binding_expr: s.as_binding_expr(),
            })
            .collect()
    }

    fn ensure_feature_id_free(
        &self,
        part: &Part,
        id: &str,
        span: Span,
    ) -> Result<(), DslEvalError> {
        FeatureId::new(part.name(), id).map_err(|err| self.source.err(span, err))?;
        if let Some(existing) = part.features().iter().find(|f| f.id.feature() == id) {
            return Err(self.source.err(
                span,
                format!(
                    "duplicate feature id `{}/{id}` (first declared at {})",
                    part.name(),
                    existing.at
                ),
            ));
        }
        Ok(())
    }

    fn validate_cmd(
        &self,
        part: &Part,
        id: &str,
        cmd: &Command,
        span: Span,
    ) -> Result<(), DslEvalError> {
        self.ensure_feature_id_free(part, id, span)?;
        cadio_model::commands::validate(cmd).map_err(|err| self.source.err(span, err))
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_box(
        &self,
        part: &Part,
        id: &str,
        plane: Option<&str>,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
        span: Span,
    ) -> Result<(), DslEvalError> {
        let effective_plane = plane
            .filter(|p| !part.has_datum_plane(p))
            .map(ToOwned::to_owned);
        let cmd = Command::CreateBody(CreateBodyParams {
            width,
            height,
            below,
            above,
            name: None,
            plane: effective_plane,
        });
        self.validate_cmd(part, id, &cmd, span)
    }
}

// --- Final Document & AstBindingMap Assembly ---

fn build_evaluated_design(ctx: EvalCtx<'_>) -> Result<EvaluatedDesign, DslEvalError> {
    let doc_name = ctx
        .parts
        .first()
        .map(|p| p.part.name().to_owned())
        .or_else(|| ctx.assemblies.first().map(|a| a.assembly.name().to_owned()))
        .unwrap_or_else(|| "design".to_owned());
    let doc_id = DocumentId::new(&doc_name)
        .unwrap_or_else(|_| DocumentId::new("design").expect("valid fallback id"));

    let mut document = Document::new(doc_id, doc_name, Unit::Millimetre);
    for (name, expr) in ctx.parameters {
        document.parameters.insert(name, expr);
    }

    let mut binding_map = AstBindingMap::default();
    let mut explicit_binds: Vec<ExplicitBind> = Vec::new();

    for tp in &ctx.parts {
        for (name, expr) in tp.part.parameters() {
            document.parameters.insert(name.clone(), expr.clone());
        }
        for (target, expr) in tp.part.bindings() {
            document.bindings.insert(target.clone(), expr.clone());
        }
        explicit_binds.extend(tp.explicit_binds.iter().cloned());

        let records = tp.part.lower();
        for (mut record, meta) in records.into_iter().zip(tp.feature_metas.iter()) {
            record.at = Some(SourceLocation::new("src/lib.rs", meta.line as u32));
            let record_index = document.program.len();
            let record_id = record.id.clone();
            document.push(record);
            for entry in &meta.fields {
                binding_map.entries.insert(
                    (record_index, entry.json_key.clone()),
                    entry.ownership.clone(),
                );
                if let Some(expr) = &entry.binding_expr {
                    let target = format!("{record_id}.{}", entry.json_key);
                    document
                        .bindings
                        .entry(target)
                        .or_insert_with(|| expr.clone());
                }
            }
        }
    }

    let raw_parts: Vec<Part> = ctx.parts.iter().map(|tp| tp.part.clone()).collect();
    let raw_assemblies: Vec<Assembly> = ctx
        .assemblies
        .iter()
        .map(|ta| ta.assembly.clone())
        .collect();

    let definition_of = |name: &str| -> Option<String> {
        raw_parts
            .iter()
            .filter(|part| part.name() == name)
            .flat_map(|part| part.features().iter())
            .rfind(|feature| {
                !matches!(
                    feature.command.as_str(),
                    cadio_model::commands::DIMENSION | SET_CONSTRAINTS | SET_HIDDEN
                )
            })
            .map(|feature| feature.id.qualified())
    };

    // Expand assembly leaves using the same tree order as `Assembly::leaves`, solving declared
    // mates and tracking the originating AST occurrence metadata so ownership and bindings stay exact.
    let expanded_leaves = expand_assembly_leaves(&ctx.assemblies, &raw_assemblies)?;
    for (leaf, meta_opt) in expanded_leaves {
        let occurrence = OccurrenceParams {
            definition: leaf.definition.clone(),
            x: leaf.placement.offset()[0],
            y: leaf.placement.offset()[1],
            z: leaf.placement.offset()[2],
            spin: leaf.placement.turn(),
            tilt: leaf.placement.tilt(),
            roll: leaf.placement.roll(),
            quantity: i64::from(leaf.quantity),
            unit: None,
        };
        let mut params = serde_json::to_value(occurrence).unwrap_or(serde_json::Value::Null);
        if let Some(resolved) = definition_of(&leaf.definition)
            && let Some(slot) = params.get_mut("definition")
        {
            *slot = serde_json::Value::from(resolved);
        }
        let record_index = document.program.len();
        let record_id = leaf.id.clone();
        let at_line = meta_opt.as_ref().map(|m| m.line).unwrap_or(1);
        document.push(
            Record::new(leaf.id, OCCURRENCE, params)
                .at(SourceLocation::new("src/lib.rs", at_line as u32)),
        );
        if let Some(meta) = meta_opt {
            for entry in &meta.fields {
                binding_map.entries.insert(
                    (record_index, entry.json_key.clone()),
                    entry.ownership.clone(),
                );
                if let Some(expr) = &entry.binding_expr {
                    let target = format!("{record_id}.{}", entry.json_key);
                    document
                        .bindings
                        .entry(target)
                        .or_insert_with(|| expr.clone());
                }
            }
        }
    }

    for ta in &ctx.assemblies {
        for (index, fit) in ta.assembly.fits().iter().enumerate() {
            let params = cadio_model::commands::FitParams {
                a: fit.a.clone(),
                b: fit.b.clone(),
                declared: fit.declared,
                tolerance: fit.tolerance,
            };
            let meta = ta.fit_metas.get(index);
            let at_line = meta.map(|m| m.line).unwrap_or(1);
            let record_index = document.program.len();
            let record_id = format!("{}/fit#{index}", ta.assembly.name());
            document.push(
                Record::new(
                    record_id.clone(),
                    cadio_model::commands::FIT,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(SourceLocation::new("src/lib.rs", at_line as u32)),
            );
            if let Some(meta) = meta {
                for entry in &meta.fields {
                    binding_map.entries.insert(
                        (record_index, entry.json_key.clone()),
                        entry.ownership.clone(),
                    );
                    if let Some(expr) = &entry.binding_expr {
                        let target = format!("{record_id}.{}", entry.json_key);
                        document
                            .bindings
                            .entry(target)
                            .or_insert_with(|| expr.clone());
                    }
                }
            }
        }
    }

    for ta in &ctx.assemblies {
        for (index, mate) in ta.assembly.mates().iter().enumerate() {
            let params = MateParams {
                id: mate.id.clone(),
                parent: mate.parent.clone(),
                child: mate.child.clone(),
                kind: mate.kind.clone(),
            };
            let meta = ta.mate_metas.get(index);
            let at_line = meta.map(|m| m.line).unwrap_or(1);
            let record_index = document.program.len();
            let record_id = format!("{}/mate#{index}", ta.assembly.name());
            document.push(
                Record::new(
                    record_id.clone(),
                    MATE,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(SourceLocation::new("src/lib.rs", at_line as u32)),
            );
            if let Some(meta) = meta {
                for entry in &meta.fields {
                    binding_map.entries.insert(
                        (record_index, entry.json_key.clone()),
                        entry.ownership.clone(),
                    );
                    if let Some(expr) = &entry.binding_expr {
                        let target = format!("{record_id}.{}", entry.json_key);
                        document
                            .bindings
                            .entry(target)
                            .or_insert_with(|| expr.clone());
                    }
                }
            }
        }
    }

    if !document.parameters.is_empty() || !document.bindings.is_empty() {
        document
            .resolve_bindings()
            .map_err(|err| DslEvalError::new(1, 1, err.to_string()))?;
    }

    // Explicit `.bind(target, expr)` overrides any literal classification on that target with
    // `FormulaLocked` carrying the resolved scalar value.
    for bind in explicit_binds {
        if let Some((record_id, field_path)) = cadio_model::parse_binding_target(&bind.target)
            && let Some((record_index, record)) = document
                .program
                .iter()
                .enumerate()
                .find(|(_, r)| r.id == record_id)
            && let Some(resolved_val) = read_json_f64(&record.params, field_path)
        {
            let key = (record_index, field_path.to_owned());
            if !matches!(
                binding_map.entries.get(&key),
                Some(AstOwnership::LoopLocked { .. })
            ) {
                binding_map.entries.insert(
                    key,
                    AstOwnership::FormulaLocked {
                        expr: bind.expr,
                        line: bind.line,
                        value: resolved_val,
                    },
                );
            }
        }
    }

    Ok(EvaluatedDesign {
        document,
        parts: raw_parts,
        assemblies: raw_assemblies,
        bindings: binding_map,
    })
}

fn expand_assembly_leaves(
    assemblies: &[TrackedAssembly],
    raw_assemblies: &[Assembly],
) -> Result<Vec<(crate::assembly::Leaf, Option<FeatureMeta>)>, DslEvalError> {
    fn expand(
        ta: &TrackedAssembly,
        by_name: &BTreeMap<String, &TrackedAssembly>,
        path: &str,
        parent: Option<&Placement>,
        seen: &mut BTreeMap<(String, String), usize>,
        out: &mut Vec<(crate::assembly::Leaf, Option<FeatureMeta>)>,
    ) {
        for (idx, occ) in ta.assembly.occurrences().iter().enumerate() {
            let placed = match parent {
                Some(p) => occ.placement.then(p),
                None => occ.placement,
            };
            let here = if path.is_empty() {
                ta.assembly.name().to_owned()
            } else {
                format!("{path}/{}", ta.assembly.name())
            };
            if let Some(inner) = by_name.get(&occ.definition) {
                expand(inner, by_name, &here, Some(&placed), seen, out);
                continue;
            }
            let count = seen.entry((here, occ.definition.clone())).or_insert(0);
            *count += 1;
            let leaf_id = format!(
                "{}/{}/{}#{}",
                path,
                ta.assembly.name(),
                occ.definition,
                count
            )
            .trim_start_matches('/')
            .to_owned();
            let leaf = crate::assembly::Leaf {
                id: leaf_id,
                definition: occ.definition.clone(),
                placement: placed,
                quantity: occ.quantity,
                at: occ.at().clone(),
            };
            let meta = if parent.is_none() {
                ta.occurrence_metas.get(idx).cloned()
            } else {
                Some(locked_placement_meta(
                    placed,
                    ta.occurrence_metas.get(idx).map(|m| m.line).unwrap_or(1),
                    "composed nested assembly placement",
                ))
            };
            out.push((leaf, meta));
        }
    }

    let by_name: BTreeMap<String, &TrackedAssembly> = assemblies
        .iter()
        .map(|ta| (ta.assembly.name().to_owned(), ta))
        .collect();
    let mut out = Vec::new();
    let mut seen = BTreeMap::new();
    for ta in assemblies {
        if assemblies.iter().any(|other| {
            other
                .assembly
                .occurrences()
                .iter()
                .any(|occ| occ.definition == ta.assembly.name())
        }) {
            continue;
        }
        expand(ta, &by_name, "", None, &mut seen, &mut out);
    }

    let total_mates: usize = raw_assemblies.iter().map(|a| a.mates().len()).sum();
    if total_mates > 0 {
        let mut raw_leaves: Vec<crate::assembly::Leaf> =
            out.iter().map(|(leaf, _)| leaf.clone()).collect();
        let (solved_leaves, driven_by) =
            crate::assembly::solve_leaves_with_mates(&mut raw_leaves, raw_assemblies)
                .map_err(|err| DslEvalError::new(1, 1, err))?;
        for ((leaf, meta), solved) in out.iter_mut().zip(solved_leaves) {
            if let Some(mate_id) = driven_by.get(&leaf.id) {
                leaf.placement = solved.placement;
                let line = meta.as_ref().map(|m| m.line).unwrap_or(1);
                *meta = Some(locked_placement_meta(
                    solved.placement,
                    line,
                    &format!("solved by mate `{mate_id}`"),
                ));
            }
        }
    }

    Ok(out)
}

fn locked_placement_meta(placed: Placement, line: usize, reason: &str) -> FeatureMeta {
    let offset = placed.offset();
    let fields = [
        ("x", offset[0]),
        ("y", offset[1]),
        ("z", offset[2]),
        ("spin", placed.turn()),
        ("tilt", placed.tilt()),
        ("roll", placed.roll()),
    ]
    .into_iter()
    .map(|(k, v)| FieldRecordEntry {
        json_key: k.to_owned(),
        ownership: AstOwnership::FormulaLocked {
            expr: format!("{reason} ({k})"),
            line,
            value: v,
        },
        binding_expr: None,
    })
    .collect();
    FeatureMeta { line, fields }
}

fn read_json_f64(value: &serde_json::Value, path: &str) -> Option<f64> {
    let mut cursor = value;
    for part in path.split('.') {
        if let Some((field, rest)) = part.split_once('[') {
            if !field.is_empty() {
                cursor = cursor.get(field)?;
            }
            let mut rem = rest;
            loop {
                let (idx_str, after) = rem.split_once(']')?;
                let idx: usize = idx_str.parse().ok()?;
                cursor = cursor.get(idx)?;
                if after.is_empty() {
                    break;
                }
                rem = after.strip_prefix('[')?;
            }
        } else {
            cursor = cursor.get(part)?;
        }
    }
    cursor.as_f64()
}

// --- Small Helpers ---

enum FnReturnKind {
    Part,
    Assembly,
    ResultAssembly,
}

fn classify_return_type(
    output: &syn::ReturnType,
    source: &SourceIndex<'_>,
) -> Result<FnReturnKind, DslEvalError> {
    let syn::ReturnType::Type(_, ty) = output else {
        return Err(source.err(
            output.span(),
            "top-level design function must return `Part`, `Assembly`, or `Result<Assembly, String>`",
        ));
    };
    let syn::Type::Path(type_path) = ty.as_ref() else {
        return Err(source.err(ty.span(), "unsupported function return type"));
    };
    let Some(last) = type_path.path.segments.last() else {
        return Err(source.err(ty.span(), "unsupported function return type"));
    };
    match last.ident.to_string().as_str() {
        "Part" => Ok(FnReturnKind::Part),
        "Assembly" => Ok(FnReturnKind::Assembly),
        "Result" => {
            if let syn::PathArguments::AngleBracketed(args) = &last.arguments
                && let Some(syn::GenericArgument::Type(syn::Type::Path(inner))) = args.args.first()
                && inner
                    .path
                    .segments
                    .last()
                    .is_some_and(|seg| seg.ident == "Assembly")
            {
                return Ok(FnReturnKind::ResultAssembly);
            }
            Err(source.err(
                ty.span(),
                "unsupported `Result` return type; expected `Result<Assembly, String>`",
            ))
        }
        other => Err(source.err(
            ty.span(),
            format!("unsupported function return type `{other}`; expected `Part` or `Assembly`"),
        )),
    }
}

fn empty_sketch(plane: Plane, init_line: usize) -> TrackedSketch {
    TrackedSketch {
        plane,
        datum_plane: None,
        at: None,
        name: None,
        points: Vec::new(),
        arcs: Vec::new(),
        dimensions: Vec::new(),
        holes: Vec::new(),
        size: None,
        constraints: Vec::new(),
        init_line,
    }
}

fn clean_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

fn join_model_binop(op: char, left: &str, right: &str) -> String {
    let lhs = if (op == '*' || op == '/') && has_top_level_add_sub(left) {
        format!("({left})")
    } else {
        left.to_owned()
    };
    let rhs = if ((op == '*' || op == '/') && has_top_level_add_sub(right))
        || (op == '-' && has_top_level_add_sub(right))
        || (op == '/' && has_top_level_mul_div(right))
    {
        format!("({right})")
    } else {
        right.to_owned()
    };
    format!("{lhs} {op} {rhs}")
}

fn has_top_level_add_sub(expr: &str) -> bool {
    let mut depth = 0usize;
    for (idx, ch) in expr.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '+' | '-' if depth == 0 && idx > 0 => return true,
            _ => {}
        }
    }
    false
}

fn has_top_level_mul_div(expr: &str) -> bool {
    let mut depth = 0usize;
    for ch in expr.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '*' | '/' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn mark_value_from_loop(val: Value, loop_line: usize) -> Value {
    match val {
        Value::Scalar(s) => Value::Scalar(TrackedScalar {
            value: s.value,
            origin: ScalarOrigin::Loop {
                loop_line,
                expr: fmt_rust_float(s.value),
            },
            model_expr: None,
            refs_param: false,
        }),
        Value::Int {
            value,
            span_line,
            byte_start,
            byte_end,
            is_literal,
            expr_text,
            ..
        } => Value::Int {
            value,
            span_line,
            byte_start,
            byte_end,
            is_literal,
            from_loop: Some(loop_line),
            expr_text,
        },
        Value::Tuple(items) => Value::Tuple(
            items
                .into_iter()
                .map(|item| mark_value_from_loop(item, loop_line))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| mark_value_from_loop(item, loop_line))
                .collect(),
        ),
        other => other,
    }
}

fn path_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn path_or_type_name(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(p) => path_string(&p.path),
        _ => String::new(),
    }
}

fn check_arity(
    name: &str,
    args: &[Value],
    expected: usize,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<(), DslEvalError> {
    if args.len() != expected {
        return Err(source.err(
            span,
            format!(
                "`{name}` expects {expected} argument(s), found {}",
                args.len()
            ),
        ));
    }
    Ok(())
}

fn expect_scalar(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    match val {
        Value::Scalar(s) => Ok(s.clone()),
        Value::Int {
            value,
            span_line,
            byte_start,
            byte_end,
            is_literal,
            from_loop,
            expr_text,
        } => Ok(TrackedScalar {
            value: clean_zero(*value as f64),
            origin: if let Some(loop_line) = from_loop {
                ScalarOrigin::Loop {
                    loop_line: *loop_line,
                    expr: expr_text.clone(),
                }
            } else if *is_literal {
                ScalarOrigin::DirectLiteral {
                    line: *span_line,
                    byte_start: *byte_start,
                    byte_end: *byte_end,
                }
            } else {
                ScalarOrigin::Formula {
                    expr: expr_text.clone(),
                    line: *span_line,
                }
            },
            model_expr: if from_loop.is_some() {
                None
            } else {
                Some(fmt_rust_float(*value as f64))
            },
            refs_param: false,
        }),
        other => Err(source.err(
            span,
            format!("expected `f64`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_mm_length(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    match val {
        Value::LengthMm(s) => Ok(s.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `Length<Millimetre>` (e.g. `mm(...)`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_into_mm(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    match val {
        Value::LengthMm(s) => Ok(s.clone()),
        _ => expect_scalar(val, span, source),
    }
}

fn expect_i64(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<i64, DslEvalError> {
    match val {
        Value::Int { value, .. } => Ok(*value),
        other => Err(source.err(
            span,
            format!("expected integer, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_usize(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<usize, DslEvalError> {
    match val {
        Value::Int { value, .. } if *value >= 0 => Ok(*value as usize),
        Value::Int { value, .. } => {
            Err(source.err(span, format!("expected non-negative index, found {value}")))
        }
        other => Err(source.err(
            span,
            format!("expected `usize`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_u32(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<u32, DslEvalError> {
    match val {
        Value::Int { value, .. } if *value >= 0 && *value <= i64::from(u32::MAX) => {
            Ok(*value as u32)
        }
        Value::Int { value, .. } => {
            Err(source.err(span, format!("integer `{value}` out of `u32` range")))
        }
        other => Err(source.err(
            span,
            format!("expected `u32`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_str(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<String, DslEvalError> {
    match val {
        Value::Str(s) => Ok(s.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `&str` / `String`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_opt_str(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Option<String>, DslEvalError> {
    match val {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => Ok(Some(expect_str(inner, span, source)?)),
        other => Err(source.err(
            span,
            format!("expected `Option<&str>`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_struct_scalar(
    field_vals: &BTreeMap<String, (Value, Span)>,
    key: &str,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    let (val, fspan) = field_vals
        .get(key)
        .ok_or_else(|| source.err(span, format!("missing field `{key}`")))?;
    expect_scalar(val, *fspan, source)
}

fn expect_point3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    match val {
        Value::Point3(coords) | Value::Vector3(coords) => Ok(coords.clone()),
        Value::Array(_) => expect_vec3(val, span, source),
        other => Err(source.err(
            span,
            format!("expected `Point3`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_vector3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    match val {
        Value::Vector3(coords) | Value::Point3(coords) => Ok(coords.clone()),
        Value::Array(_) => expect_vec3(val, span, source),
        other => Err(source.err(
            span,
            format!("expected `Vector3`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_model_plane(
    val: &Value,
    span: Span,
    line: usize,
    active_loop: Option<usize>,
    source: &SourceIndex<'_>,
) -> Result<TrackedModelPlane, DslEvalError> {
    match val {
        Value::ModelPlane(mp) => Ok(mp.clone()),
        Value::Plane(sp) => Ok(TrackedModelPlane::from_sketch_plane(*sp, line, active_loop)),
        other => Err(source.err(
            span,
            format!(
                "expected `cadio_model::Plane`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_plane(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<Plane, DslEvalError> {
    match val {
        Value::Plane(p) => Ok(*p),
        other => Err(source.err(
            span,
            format!("expected `Plane`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_arc_target(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedArcTarget, DslEvalError> {
    match val {
        Value::ArcTarget(t) => Ok(t.clone()),
        other => Err(source.err(
            span,
            format!("expected `ArcTarget`, found {}", value_kind_name(other)),
        )),
    }
}

fn strip_mate_prefix(path: &str) -> &str {
    path.strip_prefix("cadio_design::")
        .or_else(|| path.strip_prefix("cadio_model::mate::"))
        .or_else(|| path.strip_prefix("cadio_model::"))
        .unwrap_or(path)
}

fn expect_vec3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 3], DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[f64; 3]`, found {}", value_kind_name(val)),
        ));
    };
    if items.len() != 3 {
        return Err(source.err(
            span,
            format!(
                "expected 3D vector `[x, y, z]`, found {} elements",
                items.len()
            ),
        ));
    }
    Ok([
        expect_scalar(&items[0], span, source)?,
        expect_scalar(&items[1], span, source)?,
        expect_scalar(&items[2], span, source)?,
    ])
}

fn expect_point2(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[TrackedScalar; 2], DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[f64; 2]`, found {}", value_kind_name(val)),
        ));
    };
    if items.len() != 2 {
        return Err(source.err(
            span,
            format!("expected 2D point `[x, y]`, found {} elements", items.len()),
        ));
    }
    Ok([
        expect_scalar(&items[0], span, source)?,
        expect_scalar(&items[1], span, source)?,
    ])
}

fn expect_point2_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<[TrackedScalar; 2]>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected list of `[f64; 2]`, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| expect_point2(item, span, source))
        .collect()
}

fn expect_usize_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<usize>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[usize]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_usize(item, span, source))
        .collect()
}

fn expect_str_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<String>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[&str]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_str(item, span, source))
        .collect()
}

fn expect_f64_pair_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<(f64, f64)>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected `[(f64, f64)]` list, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| {
            let Value::Tuple(pair) = item else {
                return Err(source.err(
                    span,
                    format!(
                        "expected `(f64, f64)` tuple, found {}",
                        value_kind_name(item)
                    ),
                ));
            };
            if pair.len() != 2 {
                return Err(source.err(span, "expected `(f64, f64)` tuple of length 2"));
            }
            let s = expect_scalar(&pair[0], span, source)?.value;
            let r = expect_scalar(&pair[1], span, source)?.value;
            Ok((s, r))
        })
        .collect()
}

fn expect_partition_keep_mode(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<PartitionKeepMode, DslEvalError> {
    match val {
        Value::PartitionKeepMode(mode) => Ok(mode.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `PartitionKeepMode`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_opt_blend_continuity(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Option<BlendContinuityMode>, DslEvalError> {
    match val {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => match inner.as_ref() {
            Value::BlendContinuityMode(mode) => Ok(Some(*mode)),
            other => Err(source.err(
                span,
                format!(
                    "expected `Option<BlendContinuityMode>`, found `Some({})`",
                    value_kind_name(other)
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `Option<BlendContinuityMode>`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_fillet_radius_law(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<FilletRadiusLaw, DslEvalError> {
    match val {
        Value::FilletRadiusLaw(law) => Ok(law.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `FilletRadiusLaw`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn law_endpoint_radii(law: &FilletRadiusLaw) -> (f64, f64) {
    match law {
        FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => (*r0, *r1),
        FilletRadiusLaw::Table { samples } => (
            samples.first().map_or(1.0, |p| p.1),
            samples.last().map_or(1.0, |p| p.1),
        ),
    }
}

fn expect_u64(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<u64, DslEvalError> {
    match val {
        Value::Int { value, .. } if *value >= 0 => Ok(*value as u64),
        Value::Int { value, .. } => {
            Err(source.err(span, format!("expected non-negative `u64`, found {value}")))
        }
        other => Err(source.err(
            span,
            format!("expected `u64`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_bool(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<bool, DslEvalError> {
    match val {
        Value::Bool(b) => Ok(*b),
        other => Err(source.err(
            span,
            format!("expected `bool`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_defeature_mode(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<DefeatureMode, DslEvalError> {
    match val {
        Value::DefeatureMode(mode) => Ok(*mode),
        Value::Str(word) => match word.as_str() {
            "holes" => Ok(DefeatureMode::Holes),
            "chamfers" => Ok(DefeatureMode::Chamfers),
            "pockets" => Ok(DefeatureMode::Pockets),
            "faces" => Ok(DefeatureMode::Faces),
            other => Err(source.err(
                span,
                format!(
                    "`{other}` is not a defeature mode; write holes, chamfers, pockets or faces"
                ),
            )),
        },
        other => Err(source.err(
            span,
            format!(
                "expected `DefeatureMode` or mode string, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_sense(val: &Value, span: Span, source: &SourceIndex<'_>) -> Result<Sense, DslEvalError> {
    match val {
        Value::Sense(sense) => Ok(*sense),
        other => Err(source.err(
            span,
            format!("expected `Sense`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_replace_surface(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedReplaceSurface, DslEvalError> {
    match val {
        Value::ReplaceSurface(surface) => Ok((**surface).clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `ReplaceSurface`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_u64_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<u64>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[u64]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_u64(item, span, source))
        .collect()
}

fn expect_f64_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<TrackedScalar>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!("expected `[f64]` list, found {}", value_kind_name(val)),
        ));
    };
    items
        .iter()
        .map(|item| expect_scalar(item, span, source))
        .collect()
}

fn expect_vec3_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<[TrackedScalar; 3]>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected list of `[f64; 3]`, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| expect_vec3(item, span, source))
        .collect()
}

fn expect_opt_vec3(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Option<[TrackedScalar; 3]>, DslEvalError> {
    match val {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => Ok(Some(expect_vec3(inner, span, source)?)),
        _ => Err(source.err(
            span,
            format!(
                "expected `Option<[f64; 3]>`, found {}",
                value_kind_name(val)
            ),
        )),
    }
}

fn expect_plane_ref(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedPlaneRef, DslEvalError> {
    match val {
        Value::PlaneRef(pr) => Ok(pr.clone()),
        Value::Str(s) => Ok(TrackedPlaneRef::Named(s.clone())),
        Value::Plane(p) => Ok(TrackedPlaneRef::Named(p.as_str().to_owned())),
        Value::ModelPlane(mp) => Ok(TrackedPlaneRef::Explicit {
            origin: mp.origin.clone(),
            normal: mp.normal.clone(),
            x_axis: None,
        }),
        other => Err(source.err(
            span,
            format!(
                "expected plane reference (`&str`, `Plane`, or `PlaneRef`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_direction_ref(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedDirectionRef, DslEvalError> {
    match val {
        Value::DirectionRef(dr) => Ok(dr.clone()),
        Value::Str(s) => Ok(TrackedDirectionRef::Named(s.clone())),
        Value::Vector3(v) | Value::Point3(v) => Ok(TrackedDirectionRef::Vector(v.clone())),
        Value::Array(_) => Ok(TrackedDirectionRef::Vector(expect_vec3(val, span, source)?)),
        other => Err(source.err(
            span,
            format!(
                "expected direction reference (`&str`, `[f64; 3]`, or `DirectionRef`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_sweep_curve(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedSweepCurve, DslEvalError> {
    match val {
        Value::SweepCurve(c) => Ok((**c).clone()),
        other => Err(source.err(
            span,
            format!("expected `SweepCurve`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_sweep_path(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedSweepPath, DslEvalError> {
    match val {
        Value::SweepPath(p) => Ok(p.clone()),
        Value::Str(s) => Ok(TrackedSweepPath::Text(s.clone())),
        Value::Array(_) => Ok(TrackedSweepPath::Points(expect_vec3_list(
            val, span, source,
        )?)),
        Value::SweepCurve(c) => Ok(TrackedSweepPath::Curve(c.clone())),
        other => Err(source.err(
            span,
            format!("expected `SweepPath`, found {}", value_kind_name(other)),
        )),
    }
}

#[allow(clippy::large_enum_variant)]
enum TrackedSweepSpine {
    Curve(TrackedSweepCurve),
    Path(TrackedSweepPath),
}

fn expect_sweep_spine_input(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedSweepSpine, DslEvalError> {
    match val {
        Value::SweepCurve(c) => Ok(TrackedSweepSpine::Curve((**c).clone())),
        Value::SweepPath(p) => Ok(TrackedSweepSpine::Path(p.clone())),
        Value::Str(s) => Ok(TrackedSweepSpine::Path(TrackedSweepPath::Text(s.clone()))),
        Value::Array(_) => Ok(TrackedSweepSpine::Path(TrackedSweepPath::Points(
            expect_vec3_list(val, span, source)?,
        ))),
        other => Err(source.err(
            span,
            format!(
                "expected `SweepCurve` or sweep path, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_loft_section_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<TrackedLoftSection>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(
            span,
            format!(
                "expected `[LoftSection]` list, found {}",
                value_kind_name(val)
            ),
        ));
    };
    items
        .iter()
        .map(|item| match item {
            Value::LoftSection(sec) => Ok((**sec).clone()),
            other => Err(source.err(
                span,
                format!("expected `LoftSection`, found {}", value_kind_name(other)),
            )),
        })
        .collect()
}

fn format_value(
    val: &Value,
    spec: Option<&str>,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<String, DslEvalError> {
    match val {
        Value::Int { value, .. } => Ok(format!("{value}")),
        Value::Scalar(s) | Value::LengthMm(s) => {
            if let Some(prec_str) = spec.and_then(|sp| sp.strip_prefix('.'))
                && let Ok(prec) = prec_str.parse::<usize>()
            {
                return Ok(format!("{:.1$}", s.value, prec));
            }
            Ok(format!("{}", s.value))
        }
        Value::Str(s) => Ok(s.clone()),
        Value::Bool(b) => Ok(b.to_string()),
        other => Err(source.err(
            span,
            format!(
                "unsupported value `{}` in `format!`",
                value_kind_name(other)
            ),
        )),
    }
}

fn value_kind_name(val: &Value) -> &'static str {
    match val {
        Value::Unit => "()",
        Value::Bool(_) => "bool",
        Value::Int { .. } => "integer",
        Value::Scalar(_) => "f64",
        Value::LengthMm(_) => "Length<Millimetre>",
        Value::Str(_) => "String",
        Value::Tuple(_) => "tuple",
        Value::Array(_) => "array",
        Value::Option(_) => "Option",
        Value::Plane(_) => "Plane",
        Value::ModelPlane(_) => "cadio_model::Plane",
        Value::PlaneRef(_) => "PlaneRef",
        Value::DirectionRef(_) => "DirectionRef",
        Value::SweepCurve(_) => "SweepCurve",
        Value::SweepPath(_) => "SweepPath",
        Value::SweepOptions(_) => "SweepOptions",
        Value::LoftSection(_) => "LoftSection",
        Value::DefeatureMode(_) => "DefeatureMode",
        Value::PartitionKeepMode(_) => "PartitionKeepMode",
        Value::BlendContinuityMode(_) => "BlendContinuityMode",
        Value::FilletRadiusLaw(_) => "FilletRadiusLaw",
        Value::Sense(_) => "Sense",
        Value::ReplaceSurface(_) => "ReplaceSurface",
        Value::Point3(_) => "Point3",
        Value::Vector3(_) => "Vector3",
        Value::Placement(_) => "Placement",
        Value::TopologyAnchor(_) => "TopologyAnchor",
        Value::MateKind(_) => "MateKind",
        Value::ArcTarget(_) => "ArcTarget",
        Value::Sketch(_) => "Sketch",
        Value::ExtrudedSketch(_) => "ExtrudedSketch",
        Value::Command(_) => "Command",
        Value::Rule(_) => "Rule",
        Value::Part(_) => "Part",
        Value::Assembly(_) => "Assembly",
        Value::ConstraintBuilderRef => "ConstraintBuilder",
        Value::DefaultMarker => "Default",
    }
}
