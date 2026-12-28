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
    DirectionRef, DraftParams, ExplicitPlane, FilletFaceToFaceParams, FilletParams,
    FilletRadiusLaw, FilletVariableParams, FilletVertexSetbackParams, HealParams, LoftParams,
    LoftSectionSpec, MATE, MIRROR, MateParams, MirrorParams, MoveFacesParams, OffsetFacesParams,
    PartitionKeepMode, PartitionParams, PlaneRef, ProfileArc, ReplaceFaceParams, ReplaceSurface,
    ShellParams, SweepCurve, SweepLaw, SweepParams, SweepPath, VertexEdgeSetbackParam,
    default_min_edge_length, default_sew_tolerance,
};
use cadio_model::{
    Document, DocumentId, MateKind, Record, Sense, SourceLocation, TopologyAnchor, Unit,
};
use proc_macro2::Span;
use syn::spanned::Spanned;

use crate::assembly::Assembly;
use crate::design::FeatureId;
use crate::part::{LoftSection, Part, SweepOptions};
use crate::placement::Placement;
use crate::rules::{Process, Rule};
use crate::selector::{EdgeQuery, FaceQuery, edges, faces};
use crate::sketch::{ArcTarget, ConstraintBuilder, ExtrudedSketch, Plane, Sketch};
use crate::unit::mm;

mod arguments;
mod assembly_advanced_methods;
mod assembly_methods;
mod calls;
mod cam_methods;
mod expressions;
mod face_commands;
mod helpers;
mod literals;
mod lowering;
mod methods;
mod part_methods;
mod pmi_methods;
mod primitive_methods;
mod selector_methods;
mod sheet_metal_methods;
mod sketch3d_methods;
mod sketch_methods;
mod standard_methods;
mod surfacing_methods;
mod tracked;
mod verticals_methods;
mod weldment_methods;
use arguments::{
    TrackedSweepSpine, check_arity, clean_zero, expect_arc_target, expect_axis, expect_bool,
    expect_defeature_mode, expect_direction_ref, expect_f64_list, expect_f64_pair_list,
    expect_fillet_radius_law, expect_i64, expect_into_mm, expect_loft_section_list,
    expect_mm_length, expect_model_plane, expect_opt_blend_continuity, expect_opt_str,
    expect_opt_vec3, expect_partition_keep_mode, expect_plane, expect_plane_ref, expect_point2,
    expect_point2_list, expect_point3, expect_replace_surface, expect_scalar, expect_sense,
    expect_str, expect_str_list, expect_struct_scalar, expect_surface_kind, expect_sweep_curve,
    expect_sweep_law, expect_sweep_path, expect_sweep_spine_input, expect_tracked_edge_query,
    expect_tracked_face_query, expect_u32, expect_u64, expect_u64_list, expect_usize,
    expect_usize_list, expect_vec3, expect_vec3_list, expect_vector3,
    expect_vertex_edge_setback_list, format_value, join_model_binop, law_endpoint_radii,
    mark_value_from_loop, path_or_type_name, path_string, strip_mate_prefix, value_kind_name,
};
use assembly_methods::{
    ActiveAssemblyBuilder, TrackedAnchor, TrackedInstanceRef, TrackedPendingJoint,
    TrackedSubAssemblyRef, parse_param_attr,
};
use helpers::{UserStructDef, eval_comparison, expect_into_deg, parse_material_path};
use lowering::{build_evaluated_design, locked_placement_meta};
use pmi_methods::TrackedFcf;
use selector_methods::{TrackedEdgeQuery, TrackedFaceQuery};
use sheet_metal_methods::TrackedSheetMetal;
use tracked::{
    TrackedArcTarget, TrackedCommand, TrackedConstraint, TrackedDirectionRef,
    TrackedExtrudedSketch, TrackedLoftSection, TrackedModelPlane, TrackedPlaneRef,
    TrackedReplaceSurface, TrackedSketch, TrackedSweepCurve, TrackedSweepOptions, TrackedSweepPath,
    push_scalar_field, push_vec3_fields,
};
use weldment_methods::{ActiveWeldmentBuilder, TrackedWeldment};
mod source_text;
use source_text::{SourceIndex, fmt_rust_float};
pub use source_text::{rewrite_ast_binding, rewrite_param_literal};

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

/// A top-level `const` parameter declared with `#[param]` or `#[param(range = lo..hi)]`.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclaredParam {
    /// Rust constant identifier (e.g. `crank_deg`, `BORE_DIAMETER`).
    pub name: String,
    /// Evaluated numeric value in canonical units (`mm` for lengths, `°` for angles, scalar otherwise).
    pub value: f64,
    /// Optional explicit bounds from `#[param(range = lo..hi)]` or `#[param(range = lo..=hi)]`.
    pub range: Option<(f64, f64)>,
    /// Display unit inferred from the typed value or name (`"mm"`, `"°"`, or `""`).
    pub unit: String,
    /// 1-based source line of the `const` declaration.
    pub line: usize,
    /// Whether the underlying `const` is an integer type (`usize`, `i64`, etc.).
    pub is_integer: bool,
    /// Strict AST ownership of the initializer (writable literal vs formula/loop-locked).
    pub ownership: AstOwnership,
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
    /// Top-level `#[param]` / `#[param(range = ...)]` declarations in source order.
    pub declared_params: Vec<DeclaredParam>,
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
    evaluate_source(source, overrides, None)
}

pub(crate) fn evaluate_source(
    source: &str,
    overrides: &BTreeMap<String, f64>,
    project: Option<Document>,
) -> Result<EvaluatedDesign, DslEvalError> {
    inputs::validate(overrides)?;
    let index = SourceIndex::new(source);
    let file = syn::parse_file(source).map_err(|err| {
        let pos = err.span().start();
        DslEvalError::new(pos.line, pos.column + 1, format!("syntax error: {err}"))
    })?;

    let mut ctx = EvalCtx::new(&index, overrides);

    // First pass: register top-level `use`, `const`, `struct`, and private helper `fn`s.
    let has_pub_fn = file.items.iter().any(|item| {
        matches!(
            item,
            syn::Item::Fn(f) if matches!(f.vis, syn::Visibility::Public(_))
        )
    });
    for item in &file.items {
        match item {
            syn::Item::Use(_) => {}
            syn::Item::Struct(item_struct) => {
                ctx.register_user_struct(item_struct)?;
            }
            syn::Item::Const(item_const) => {
                ctx.eval_top_const(item_const)?;
            }
            syn::Item::Fn(item_fn) => {
                if !matches!(item_fn.vis, syn::Visibility::Public(_)) {
                    ctx.register_helper_fn(item_fn)?;
                }
            }
            other => {
                return Err(index.err(
                    other.span(),
                    "unsupported top-level Rust item; only `use`, `const`, `struct`, and `fn` are allowed",
                ));
            }
        }
    }

    // Second pass: evaluate top-level `Part` functions first so assembly builders can resolve
    // part anchors by function name regardless of item order, then evaluate `Assembly` functions.
    let mut part_fns = Vec::new();
    let mut assembly_fns = Vec::new();
    for item in &file.items {
        if let syn::Item::Fn(item_fn) = item {
            let is_pub = matches!(item_fn.vis, syn::Visibility::Public(_));
            if is_pub {
                match classify_return_type(&item_fn.sig.output, &index)? {
                    FnReturnKind::Part => part_fns.push(item_fn),
                    FnReturnKind::SheetMetal => part_fns.push(item_fn),
                    FnReturnKind::Weldment => part_fns.push(item_fn),
                    FnReturnKind::Assembly | FnReturnKind::ResultAssembly => {
                        assembly_fns.push(item_fn);
                    }
                }
            } else if item_fn.sig.inputs.is_empty()
                && !has_pub_fn
                && let Ok(kind) = classify_return_type(&item_fn.sig.output, &index)
            {
                match kind {
                    FnReturnKind::Part | FnReturnKind::SheetMetal | FnReturnKind::Weldment => {
                        part_fns.push(item_fn);
                    }
                    FnReturnKind::Assembly | FnReturnKind::ResultAssembly => {
                        assembly_fns.push(item_fn);
                    }
                }
            }
        }
    }
    for item_fn in part_fns {
        ctx.eval_top_fn(item_fn)?;
    }
    for item_fn in assembly_fns {
        ctx.eval_top_fn(item_fn)?;
    }

    build_evaluated_design(ctx, project)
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
    tracked_anchors: BTreeMap<String, TrackedAnchor>,
}

#[derive(Clone, Debug)]
struct TrackedAssembly {
    assembly: Assembly,
    occurrence_metas: Vec<FeatureMeta>,
    fit_metas: Vec<FeatureMeta>,
    mate_metas: Vec<FeatureMeta>,
    tracked_anchors: BTreeMap<String, TrackedAnchor>,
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
    FreeRevolute,
    FreeSlider,
    Gear {
        ratio: TrackedScalar,
        reverse: bool,
    },
    RackAndPinion {
        pitch_radius: TrackedScalar,
        reverse: bool,
    },
    CamFollower {
        profile: Box<cadio_model::CamProfile>,
        follower_radius: TrackedScalar,
        contact_sense: TrackedScalar,
    },
    LimitDistance {
        min: TrackedScalar,
        max: TrackedScalar,
    },
    LimitAngle {
        min_deg: TrackedScalar,
        max_deg: TrackedScalar,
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
            TrackedMateKind::FreeRevolute => MateKind::FreeRevolute,
            TrackedMateKind::FreeSlider => MateKind::FreeSlider,
            other => other.advanced_to_mate_kind(),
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
            | TrackedMateKind::Perpendicular
            | TrackedMateKind::FreeRevolute
            | TrackedMateKind::FreeSlider => Vec::new(),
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
            other => other.advanced_fields(active_loop),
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

mod inputs;
mod placement;
#[derive(Clone, Debug)]
struct TrackedOutlineProfile {
    profile: crate::outline::Profile<crate::outline::Closed>,
    fields: Vec<(String, TrackedScalar)>,
}

#[derive(Clone, Debug)]
enum Value {
    Unit,
    Bool(bool),
    Char(char),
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
    AngleDeg(TrackedScalar),
    Material(String),
    CircleProfile(TrackedScalar),
    AnnulusProfile {
        outer: TrackedScalar,
        inner: TrackedScalar,
    },
    ImportedProfile(Box<crate::outline::Profile<crate::outline::Closed>>),
    OutlineProfile(TrackedOutlineProfile),
    BodyRef(String),
    PartBuilderRef(usize),
    AssemblyBuilderRef(usize),
    InstanceRef(TrackedInstanceRef),
    SubAssemblyRef(TrackedSubAssemblyRef),
    PendingJoint(TrackedPendingJoint),
    PartRef(String),
    UserStruct {
        name: String,
        fields: BTreeMap<String, Value>,
    },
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
    SweepLaw(SweepLaw),
    VertexEdgeSetbackParam(VertexEdgeSetbackParam),
    LoftSection(Box<TrackedLoftSection>),
    DefeatureMode(DefeatureMode),
    PartitionKeepMode(PartitionKeepMode),
    BlendContinuityMode(BlendContinuityMode),
    FilletRadiusLaw(FilletRadiusLaw),
    Axis(crate::anchor::Axis),
    SurfaceKindFilter(cadio_model::SurfaceKindFilter),
    FaceQuery(TrackedFaceQuery),
    EdgeQuery(TrackedEdgeQuery),
    Sense(Sense),
    ReplaceSurface(Box<TrackedReplaceSurface>),
    Point3([TrackedScalar; 3]),
    Vector3([TrackedScalar; 3]),
    Placement(Box<TrackedPlacement>),
    TopologyAnchor(Box<TrackedTopologyAnchor>),
    MateKind(TrackedMateKind),
    CamProfile(Box<cadio_model::CamProfile>),
    CamSegment(cadio_model::CamSegment),
    ArcTarget(TrackedArcTarget),
    Sketch(TrackedSketch),
    ExtrudedSketch(TrackedExtrudedSketch),
    Sketch3D(Box<crate::Sketch3D>),
    Sketch3DRef(crate::Sketch3DRef),
    ToolSpec(Box<cadio_model::ToolSpec>),
    CamWorkPlane(cadio_model::CamWorkPlane),
    RotaryConvention(cadio_model::RotaryConvention),
    CamSetup(Box<crate::CamSetup>),
    Axis3D(cadio_model::Axis3D),
    PmiStandard(cadio_model::PmiStandard),
    DatumGeometryKind(cadio_model::DatumGeometryKind),
    MaterialCondition(cadio_model::MaterialCondition),
    PmiDatum(Box<crate::Datum>),
    PmiFcf(Box<TrackedFcf>),
    Command(TrackedCommand),
    Rule(Rule),
    Process(Process),
    Part(TrackedPart),
    Assembly(TrackedAssembly),
    Weldment(TrackedWeldment),
    WeldmentBuilderRef(usize),
    MemberRef(String),
    JointKind(crate::weldment::JointKind),
    WeldStandard(cadio_model::WeldStandard),
    WeldKind(cadio_model::WeldKind),
    WeldCallout(weldment_methods::TrackedWeldCallout),
    SheetMetal(TrackedSheetMetal),
    ReliefKind(cadio_model::CornerReliefKind),
    BendDirection(cadio_model::BendDirection),
    StandardEnum(standard_methods::StandardEnumValue),
    StandardBuilder(Box<standard_methods::StandardBuilderValue>),
    Vertical(Box<verticals_methods::VerticalValue>),
    Surfacing(Box<surfacing_methods::SurfacingEvalValue>),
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
    active_part_builders: Vec<Option<TrackedPart>>,
    active_assembly_builders: Vec<ActiveAssemblyBuilder>,
    active_weldment_builders: Vec<Option<ActiveWeldmentBuilder>>,
    part_fn_to_name: BTreeMap<String, String>,
    user_structs: BTreeMap<String, UserStructDef>,
    helper_fns: BTreeMap<String, syn::ItemFn>,
    call_depth: usize,
    pending_return: Option<Value>,
    parameters: BTreeMap<String, String>,
    declared_params: Vec<DeclaredParam>,
    current_fn: String,
    parts: Vec<TrackedPart>,
    assemblies: Vec<TrackedAssembly>,
    weldments: Vec<TrackedWeldment>,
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
            active_part_builders: Vec::new(),
            active_assembly_builders: Vec::new(),
            active_weldment_builders: Vec::new(),
            part_fn_to_name: BTreeMap::new(),
            user_structs: BTreeMap::new(),
            helper_fns: BTreeMap::new(),
            call_depth: 0,
            pending_return: None,
            parameters: BTreeMap::new(),
            declared_params: Vec::new(),
            current_fn: String::new(),
            parts: Vec::new(),
            assemblies: Vec::new(),
            weldments: Vec::new(),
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
        let param_attr = parse_param_attr(item, self.source)?;
        let name = item.ident.to_string();
        let val = self.eval_expr(&item.expr)?;
        let line = self.source.line_col(item.span()).0;
        let ty_name = path_or_type_name(&item.ty);
        let val = self.apply_scalar_override(&name, val, &ty_name, line, item.expr.span())?;
        let bound = self.bind_let_value(&name, val, false, line, item.expr.span())?;
        if let Some(attr) = param_attr {
            if let Value::Int { value, .. } = &bound.value
                && cadio_model::is_valid_identifier(&name)
            {
                self.register_param(&name, &value.to_string());
            }
            let declared = match &bound.value {
                Value::LengthMm(s) => {
                    Some((s.value, "mm".to_owned(), false, s.to_ownership(None, &name)))
                }
                Value::AngleDeg(s) => {
                    Some((s.value, "°".to_owned(), false, s.to_ownership(None, &name)))
                }
                Value::Scalar(s) => Some((
                    s.value,
                    infer_declared_param_unit(&name).to_owned(),
                    false,
                    s.to_ownership(None, &name),
                )),
                Value::Int {
                    value,
                    span_line,
                    byte_start,
                    byte_end,
                    is_literal,
                    from_loop,
                    ..
                } => {
                    let ownership = if let Some(loop_line) = from_loop {
                        AstOwnership::LoopLocked {
                            loop_line: *loop_line,
                            expr: self.source.slice(item.expr.span()).trim().to_owned(),
                            value: *value as f64,
                        }
                    } else if *is_literal && is_direct_int_literal_expr(&item.expr) {
                        AstOwnership::SingleVar {
                            name: name.clone(),
                            def_line: *span_line,
                            byte_start: *byte_start,
                            byte_end: *byte_end,
                            value: *value as f64,
                        }
                    } else {
                        AstOwnership::FormulaLocked {
                            expr: self.source.slice(item.expr.span()).trim().to_owned(),
                            line,
                            value: *value as f64,
                        }
                    };
                    Some((*value as f64, String::new(), true, ownership))
                }
                _ => None,
            };
            if let Some((v, unit, is_integer, ownership)) = declared {
                if let Some((lo, hi)) = attr.range
                    && (!v.is_finite() || v < lo || v > hi)
                {
                    return Err(self.source.err(
                        item.span(),
                        format!(
                            "parameter `{name}` value {v} is outside declared range {lo}..={hi}"
                        ),
                    ));
                }
                self.declared_params.push(DeclaredParam {
                    name: name.clone(),
                    value: v,
                    range: attr.range,
                    unit,
                    line,
                    is_integer,
                    ownership,
                });
            }
        }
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
            // Float inputs have a document identity only after registration.
            Value::Scalar(_) | Value::LengthMm(_) | Value::AngleDeg(_) => Ok(val),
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
        let returned = self.pending_return.take();
        self.pop_scope();
        let val = returned.unwrap_or(res?);

        match (ret_kind, val) {
            (FnReturnKind::Part, Value::Part(part)) => {
                self.part_fn_to_name
                    .insert(func.sig.ident.to_string(), part.part.name().to_owned());
                self.parts.push(part);
            }
            (FnReturnKind::SheetMetal, Value::SheetMetal(tracked)) => {
                let tp = self.lower_sheet_metal_to_tracked_part(tracked, func.block.span())?;
                self.part_fn_to_name
                    .insert(func.sig.ident.to_string(), tp.part.name().to_owned());
                self.parts.push(tp);
            }
            (FnReturnKind::SheetMetal, _) => {
                return Err(self.source.err(
                    func.block.span(),
                    format!(
                        "function `{}` must evaluate to a `SheetMetal`",
                        func.sig.ident
                    ),
                ));
            }
            (FnReturnKind::Assembly | FnReturnKind::ResultAssembly, Value::Assembly(asm)) => {
                self.assemblies.push(asm);
            }
            (FnReturnKind::Weldment, Value::Weldment(weldment)) => {
                self.weldments.push(weldment);
            }
            (FnReturnKind::Weldment, _) => {
                return Err(self.source.err(
                    func.block.span(),
                    format!(
                        "function `{}` must evaluate to a `Weldment`",
                        func.sig.ident
                    ),
                ));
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
            if let Some(ret) = self.pending_return.clone() {
                self.pop_scope();
                return Ok(ret);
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
            syn::Pat::Struct(pat_struct) => {
                let Value::UserStruct { name, fields } = val else {
                    return Err(self
                        .source
                        .err(pat_struct.span(), "struct pattern requires a struct value"));
                };
                for field_pat in &pat_struct.fields {
                    let syn::Member::Named(ident) = &field_pat.member else {
                        return Err(self
                            .source
                            .err(field_pat.span(), "unnamed field in struct pattern"));
                    };
                    let fname = ident.to_string();
                    let fval = fields.get(&fname).cloned().ok_or_else(|| {
                        self.source
                            .err(ident.span(), format!("no field `{fname}` on `{name}`"))
                    })?;
                    self.bind_pattern(&field_pat.pat, fval, line, expr_span)?;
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
        if self.active_loop().is_some() || self.call_depth > 0 {
            return Ok(VarBinding {
                value: val,
                mutable,
            });
        }
        let val = self.apply_scalar_override(name, val, "", def_line, expr_span)?;
        match val {
            Value::Scalar(scalar) => {
                let bound_scalar = self.promote_let_scalar(name, scalar, def_line, expr_span);
                Ok(VarBinding {
                    value: Value::Scalar(bound_scalar),
                    mutable,
                })
            }
            Value::LengthMm(scalar) => {
                let bound_scalar = self.promote_let_scalar(name, scalar, def_line, expr_span);
                Ok(VarBinding {
                    value: Value::LengthMm(bound_scalar),
                    mutable,
                })
            }
            Value::AngleDeg(scalar) => {
                let bound_scalar = self.promote_let_scalar(name, scalar, def_line, expr_span);
                Ok(VarBinding {
                    value: Value::AngleDeg(bound_scalar),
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
        mut scalar: TrackedScalar,
        def_line: usize,
        expr_span: Span,
    ) -> TrackedScalar {
        let param_name = scalar
            .model_expr
            .as_deref()
            .filter(|_| cadio_model::is_valid_identifier(name))
            .map(|expr| self.register_param(name, expr));

        let key = param_name.as_deref().unwrap_or(name);
        if let Some(value) = self.overrides.get(key) {
            self.matched_overrides.insert(key.to_owned());
            scalar.value = clean_zero(*value);
        }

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
}

enum FnReturnKind {
    Part,
    SheetMetal,
    Assembly,
    ResultAssembly,
    Weldment,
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
        "SheetMetal" => Ok(FnReturnKind::SheetMetal),
        "Weldment" => Ok(FnReturnKind::Weldment),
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

fn is_direct_int_literal_expr(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(_),
            ..
        }) => true,
        syn::Expr::Unary(syn::ExprUnary {
            op: syn::UnOp::Neg(_),
            expr: inner,
            ..
        }) => is_direct_int_literal_expr(inner),
        syn::Expr::Group(group) => is_direct_int_literal_expr(&group.expr),
        _ => false,
    }
}

fn infer_declared_param_unit(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with("_deg")
        || lower.ends_with("deg")
        || lower.ends_with("_angle")
        || lower.ends_with("angle")
    {
        "°"
    } else if lower.ends_with("_mm") {
        "mm"
    } else {
        ""
    }
}

mod projection;
use projection::empty_sketch;
