//! A part's features, lowered to the document program.
//!
//! One statement per feature, and the statement's own position in the source is captured by
//! `#[track_caller]`: a feature built inside a loop records the line of the `.feature(...)`
//! call on every iteration, and a duplicate id is reported with both lines. The loop's own
//! line is what the source editor reports as the place to change (`crates/cadio-design/src/
//! source.rs`), because one statement builds one feature per iteration.

mod blend_builders;
mod build;
mod builders;
mod eval;
mod eval_helpers;
mod instance;
mod outline;
mod params;
mod resolve;
mod selectors;

pub use build::{BodyRef, PartBuilder};
pub(crate) use builders::circle_sweep_source_recipe;
pub(crate) use params::{
    CutHoleParams, CylinderParams, PlaceParams, RevolveParams, SetConstraintsParams,
    SetHiddenParams, SlotParams, TorusParams, clamped_uniform_knots,
};
pub use params::{
    ExtrudeToLimitOptions, IntoDefeatureMode, IntoDirectionRef, IntoExtrudeProfile, IntoPlaneRef,
    IntoSweepPath, IntoSweepProfile, LoftOptions, LoftSection, SweepCurveExt, SweepOptions,
    SweepProfileInput, SweepSpineInput,
};
use resolve::{
    build_profile_from_outline, resolve_edge_list, resolve_face_selector, resolve_plane_word,
};

use std::collections::BTreeMap;
use std::panic::Location;

use cadio_model::commands::{
    BOOLEAN, BlendContinuityMode, BooleanParams, CHAMFER, CONCATENATE_SURFACES, CREATE_BODY,
    CREATE_PROFILE, CUT, ChamferParams, Command, ConcatenateSurfacesParams, CreateBodyParams,
    CreateProfileParams, CutBodiesParams, DATUM_AXIS, DATUM_PLANE, DEFEATURE, DELETE_FACES, DRAFT,
    DatumAxisParams, DatumPlaneParams, DefeatureMode, DefeatureParams, DeleteFacesParams,
    DimensionParams, DirectionRef, DraftParams, EXTRUDE_TO_LIMIT, ExtrudeToLimitParams,
    FILL_N_SIDED, FILLET, FILLET_FACE_TO_FACE, FILLET_TRITANGENT, FILLET_VARIABLE,
    FILLET_VERTEX_SETBACK, FillNSidedParams, FilletFaceToFaceParams, FilletParams, FilletRadiusLaw,
    FilletTritangentParams, FilletVariableParams, FilletVertexSetbackParams, HEAL, HealParams,
    LOFT, LimitKind, LoftParams, LoftSectionSpec, MIRROR, MOVE_FACES, MirrorParams,
    MoveFacesParams, NurbsCurveSpec, NurbsSurfaceSpec, OCCURRENCE, OFFSET_FACES, OccurrenceParams,
    OffsetFacesParams, OverflowMode, PARTITION, PartitionKeepMode, PartitionParams, PlaneRef,
    ProfileArc, REPLACE_FACE, ReplaceFaceParams, SWEEP, ShellParams, SweepParams, SweepPath,
    SweepSourceRecipe, VertexEdgeSetbackParam,
};
use cadio_model::{
    Body, CustomFeatureInstance, Document, DocumentId, NurbsCurve, NurbsSurface, Profile, Record,
    SourceLocation, Tolerance, Unit,
};
use serde_json::{Value, json};

use crate::design::{Duplicate, FeatureError, FeatureId};
use crate::placement::Placement;
use crate::sketch::{ConstraintBuilder, ExtrudedSketch, IntoMm, SketchConstraint};
use crate::unit::{IntoDeg, mm};

/// Command name for attaching persistent 2D sketch constraints to a profile feature.
pub const SET_CONSTRAINTS: &str = "doc.set_constraints";
/// Command name for creating a cylindrical solid primitive.
pub const CREATE_CYLINDER: &str = "doc.create_cylinder";
/// Command name for creating a solid ring torus primitive.
pub const TORUS: &str = "doc.torus";
/// Command name for creating an analytic helical coil spring solid.
pub const CREATE_COIL_SPRING: &str = cadio_model::commands::CREATE_COIL_SPRING;
/// Command name for creating an extruded slot solid.
pub const CREATE_SLOT: &str = "doc.create_slot";
/// Command name for creating a body of revolution.
pub const REVOLVE: &str = "doc.revolve";
/// Command name for cutting a through hole in a box feature.
pub const CUT_HOLE: &str = "doc.cut_hole";
/// Command name for positioning an existing feature's body.
pub const PLACE: &str = "doc.place";
/// Command name for toggling viewport visibility of a feature.
pub const SET_HIDDEN: &str = "doc.set_hidden";

/// One lowering step: the command it produces and the parameters it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    pub id: FeatureId,
    pub command: String,
    pub params: Value,
    pub at: SourceLocation,
    /// The entity this statement edits, when it edits one.
    pub target: Option<String>,
    /// The body this feature is laid out next to at creation.
    pub beside: Option<String>,
}

/// A refusal the source means to keep, with the reason it keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirmation {
    pub capability: String,
    pub reason: String,
    pub at: SourceLocation,
}

/// A part being written.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    name: String,
    parameters: BTreeMap<String, String>,
    bindings: BTreeMap<String, String>,
    features: Vec<Feature>,
    rules: Vec<crate::rules::Rule>,
    confirmations: Vec<Confirmation>,
    placement: crate::placement::Placement,
    pub(crate) custom_features: Vec<CustomFeatureInstance>,
    pub(crate) entity_materials: BTreeMap<String, String>,
    anchors: BTreeMap<String, crate::anchor::Anchor>,
}

impl Part {
    /// A part with a name of its own, which qualifies every feature's identity.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            parameters: BTreeMap::new(),
            bindings: BTreeMap::new(),
            features: Vec::new(),
            rules: Vec::new(),
            confirmations: Vec::new(),
            placement: crate::placement::Placement::origin(),
            custom_features: Vec::new(),
            entity_materials: BTreeMap::new(),
            anchors: BTreeMap::new(),
        }
    }

    /// Declare a named mechanical anchor on this part (`origin` in mm, `axis` as [`crate::Axis`]
    /// or `[f64; 3]`), auto-computing a deterministic orthonormal reference axis.
    pub fn anchor(
        mut self,
        id: impl Into<String>,
        origin: impl crate::anchor::IntoOriginMm,
        axis: impl crate::anchor::IntoAxisDir,
    ) -> Self {
        if let Ok(anchor) = crate::anchor::Anchor::new(id, origin, axis) {
            self.anchors.insert(anchor.id.clone(), anchor);
        }
        self
    }

    /// Fallible variant of [`Part::anchor`] used by the DSL evaluator.
    pub fn try_anchor(
        mut self,
        id: impl Into<String>,
        origin: impl crate::anchor::IntoOriginMm,
        axis: impl crate::anchor::IntoAxisDir,
    ) -> Result<Self, String> {
        let anchor = crate::anchor::Anchor::new(id, origin, axis)?;
        self.anchors.insert(anchor.id.clone(), anchor);
        Ok(self)
    }

    /// Named mechanical anchors declared on this part.
    pub fn anchors(&self) -> &BTreeMap<String, crate::anchor::Anchor> {
        &self.anchors
    }

    /// Look up a named mechanical anchor by ID.
    pub fn get_anchor(&self, id: &str) -> Option<&crate::anchor::Anchor> {
        self.anchors.get(id)
    }

    /// Declare a named scalar parameter expression on this part.
    pub fn param(mut self, name: impl Into<String>, expr: impl Into<String>) -> Self {
        self.parameters.insert(name.into(), expr.into());
        self
    }

    /// Declare multiple named scalar parameter expressions on this part.
    pub fn params<I, K, V>(mut self, params: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (name, expr) in params {
            self.parameters.insert(name.into(), expr.into());
        }
        self
    }

    /// Bind a feature or constraint field (`<feature_id>.<field_path>` or
    /// `<part>/<feature_id>.<field_path>`) to a parameter expression.
    pub fn bind(mut self, target: impl Into<String>, expr: impl Into<String>) -> Self {
        let raw_target = target.into();
        let qualified_target = match cadio_model::parse_binding_target(&raw_target) {
            Some((record_id, field_path)) => {
                format!("{}.{field_path}", self.resolve(record_id))
            }
            None => raw_target,
        };
        self.bindings.insert(qualified_target, expr.into());
        self
    }

    /// Say where this part sits in the design. A part that never says sits at the origin.
    pub fn placed(mut self, placement: crate::placement::Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Where this part sits.
    pub fn placement(&self) -> crate::placement::Placement {
        self.placement
    }

    /// Declare a rule about this part. The check answers it against the part's body.
    pub fn rule(mut self, rule: crate::rules::Rule) -> Self {
        self.rules.push(rule);
        self
    }

    /// The rules this part declares.
    pub fn rules(&self) -> &[crate::rules::Rule] {
        &self.rules
    }

    /// Accept a refusal this design means to keep, with the reason it keeps it.
    ///
    /// The reason is printed beside the refusal, so a reader sees the limit and why the design
    /// lives with it rather than discovering a missing feature later.
    #[track_caller]
    pub fn allow_refused(mut self, capability: impl Into<String>, reason: &str) -> Self {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.confirmations.push(Confirmation {
            capability: capability.into(),
            reason: reason.to_owned(),
            at,
        });
        self
    }

    /// The refusals this part's source accepts.
    pub fn confirmations(&self) -> &[Confirmation] {
        &self.confirmations
    }

    /// The part's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn definition_eq(&self, other: &Self) -> bool {
        let Self {
            name,
            parameters,
            bindings,
            features,
            rules,
            confirmations,
            placement,
            custom_features,
            entity_materials,
            anchors,
        } = self;
        *name == other.name
            && *parameters == other.parameters
            && *bindings == other.bindings
            && *features == other.features
            && *rules == other.rules
            && *confirmations == other.confirmations
            && *placement == other.placement
            && *custom_features == other.custom_features
            && *entity_materials == other.entity_materials
            && *anchors == other.anchors
    }

    /// The features written so far.
    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    /// Declare one feature: its id, the command it lowers to, and that command's parameters.
    ///
    /// The id is required and unique within the part. The duplicate error carries the line of
    /// the statement that had it first and the line of the statement that repeats it, because
    /// a duplicate is a mistake about a place in the source.
    #[track_caller]
    pub fn feature(self, id: &str, command: Command) -> Result<Self, FeatureError> {
        if let Err(reason) = cadio_model::commands::validate(&command) {
            return Err(FeatureError::Invalid(reason));
        }
        self.push_feature(id, command.name(), command.params(), command.target())
    }

    #[track_caller]
    fn push_feature(
        mut self,
        id: &str,
        command: &str,
        params: Value,
        target: Option<String>,
    ) -> Result<Self, FeatureError> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let identity = FeatureId::new(self.name.clone(), id).map_err(|reason| {
            FeatureError::Duplicate(Box::new(Duplicate {
                part: self.name.clone(),
                feature: id.to_owned(),
                first: None,
                second: Some(at.clone()),
                reason,
            }))
        })?;
        if let Some(first) = self.feature_claiming_id(&identity.qualified()) {
            return Err(FeatureError::Duplicate(Box::new(Duplicate {
                part: self.name.clone(),
                feature: id.to_owned(),
                first: Some(first.at.clone()),
                second: Some(at),
                reason: String::from("an id is unique within its part"),
            })));
        }
        self.features.push(Feature {
            id: identity,
            command: command.to_owned(),
            params,
            at,
            target,
            beside: None,
        });
        Ok(self)
    }

    #[track_caller]
    pub(crate) fn push_sketch3d_record(
        self,
        id: &str,
        command: &str,
        params: Value,
        target: Option<String>,
    ) -> Result<Self, FeatureError> {
        self.push_feature(id, command, params, target)
    }

    pub(crate) fn resolve_qualified(&self, id: &str) -> String {
        self.resolve(id)
    }

    #[track_caller]
    pub(crate) fn push_infallible(
        self,
        id: &str,
        command: &str,
        params: Value,
        target: Option<String>,
    ) -> Self {
        self.push_feature(id, command, params, target)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    #[track_caller]
    pub(crate) fn push_command(self, id: &str, command: Command) -> Self {
        self.feature(id, command)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    pub(crate) fn push_raw_feature(
        mut self,
        id: &str,
        command: &str,
        params: Value,
        target: Option<String>,
        at: SourceLocation,
    ) -> Result<Self, FeatureError> {
        let identity = FeatureId::new(self.name.clone(), id).map_err(|reason| {
            FeatureError::Duplicate(Box::new(Duplicate {
                part: self.name.clone(),
                feature: id.to_owned(),
                first: None,
                second: Some(at.clone()),
                reason,
            }))
        })?;
        if let Some(first) = self.feature_claiming_id(&identity.qualified()) {
            return Err(FeatureError::Duplicate(Box::new(Duplicate {
                part: self.name.clone(),
                feature: id.to_owned(),
                first: Some(first.at.clone()),
                second: Some(at),
                reason: String::from("an id is unique within its part"),
            })));
        }
        self.features.push(Feature {
            id: identity,
            command: command.to_owned(),
            params,
            at,
            target,
            beside: None,
        });
        Ok(self)
    }

    pub(crate) fn has_datum_plane(&self, name: &str) -> bool {
        self.features.iter().any(|feature| {
            feature.command == DATUM_PLANE
                && (feature.id.feature() == name
                    || feature.id.qualified() == name
                    || feature
                        .params
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n == name))
        })
    }

    #[track_caller]
    fn push_body_params(self, id: &str, params: CreateBodyParams) -> Self {
        if params
            .plane
            .as_deref()
            .is_some_and(|plane| self.has_datum_plane(plane))
        {
            let mut check_params = params.clone();
            check_params.plane = None;
            if let Err(reason) = cadio_model::commands::validate(&Command::CreateBody(check_params))
            {
                panic!("{}", FeatureError::Invalid(reason));
            }
            let value = serde_json::to_value(params).unwrap_or(serde_json::Value::Null);
            return self.push_infallible(id, CREATE_BODY, value, None);
        }
        self.push_command(id, Command::CreateBody(params))
    }

    fn raw_program(&self, units: Unit) -> Document {
        let id = DocumentId::new(self.name.clone()).unwrap_or_else(|e| panic!("part id: {e}"));
        let mut document = Document::new(id, self.name.clone(), units);
        document.parameters = self.parameters.clone();
        document.bindings = self.bindings.clone();
        document.custom_features = self.custom_features.clone();
        document.entity_materials = self.entity_materials.clone();
        for record in self.lower() {
            document.push(record);
        }
        document
    }

    /// The document this part lowers to, in the given unit.
    ///
    /// The record id is the feature's qualified identity, so the program, the check result, a
    /// refusal and a patch all quote the same string.
    pub fn program(&self, units: Unit) -> Document {
        let mut document = self.raw_program(units);
        if !document.parameters.is_empty() || !document.bindings.is_empty() {
            let _ = document.resolve_bindings();
        }
        document
    }

    /// Lower this part to a document and validate parameters, bindings, and constraints.
    pub fn try_program(&self, units: Unit) -> Result<Document, String> {
        let mut document = self.raw_program(units);
        if !document.parameters.is_empty() || !document.bindings.is_empty() {
            document.resolve_bindings().map_err(|err| err.to_string())?;
        }
        resolve::validate_document_constraints(&document.program)?;
        resolve::validate_document_records(&document.program)?;
        Ok(document)
    }

    /// Validate parameters, bindings, and sketch constraints without building geometry.
    pub fn validate(&self) -> Result<(), String> {
        self.try_program(Unit::Millimetre).map(|_| ())
    }

    /// The body this part builds: its features, applied in order.
    ///
    /// The first body-building feature gives a body, and each later one acts on what is there:
    /// a boolean combines two of the part's bodies, a fillet rounds a body the part built, and
    /// the part's solid is what the last body-building feature leaves. A feature a command
    /// names is resolved within the part, so a source writes `frame/wall` and the check asks
    /// about the same body the program does.
    ///
    /// A command the kernel's closure does not reach is refused in the kernel's own words, so
    /// a rule about that body is answered as refused rather than passing on a shape nobody
    /// measured.
    pub fn body(&self) -> Result<Body, crate::rules::Refusal> {
        #[cfg(feature = "std-fs")]
        let build = self.eval_features(None)?;
        #[cfg(not(feature = "std-fs"))]
        let build = self.eval_features()?;
        Ok(build.body)
    }

    /// A feature name resolved within this part: `wall` and `frame/wall` name one body.
    pub(crate) fn resolve(&self, name: &str) -> String {
        if name.contains('/') {
            name.to_owned()
        } else {
            format!("{}/{name}", self.name)
        }
    }

    /// Returns the first existing feature that owns `qualified_id` — either as its own feature ID
    /// or as a generated multi-output ID (`core_id`/`cavity_id`) of `doc.mold_split`.
    pub(crate) fn feature_claiming_id(&self, qualified_id: &str) -> Option<&Feature> {
        self.features.iter().find(|feature| {
            if feature.id.qualified() == qualified_id {
                return true;
            }
            if feature.command == cadio_model::commands::MOLD_SPLIT {
                let core = feature.params.get("core_id").and_then(Value::as_str);
                let cavity = feature.params.get("cavity_id").and_then(Value::as_str);
                return core == Some(qualified_id) || cavity == Some(qualified_id);
            }
            false
        })
    }

    /// Push a validated vertical workbench feature (`mold`, `routing`) ensuring unique feature ID.
    pub(crate) fn push_vertical_feature(&mut self, feature: Feature) -> Result<(), String> {
        let qual = feature.id.qualified();
        if let Some(existing) = self.feature_claiming_id(&qual) {
            return Err(format!(
                "duplicate feature id `{qual}` (already claimed by `{}` at {})",
                existing.id.qualified(),
                existing.at
            ));
        }
        self.features.push(feature);
        Ok(())
    }

    pub(crate) fn vertical_refusal(
        &self,
        capability: &str,
        feature: &Feature,
        reason: String,
    ) -> crate::rules::Refusal {
        self.refusal(capability, feature, reason)
    }

    pub(crate) fn built_body_for_vertical<'a>(
        &self,
        built: &'a BTreeMap<String, (Body, u64)>,
        feature: &Feature,
        name: &str,
    ) -> Result<&'a Body, crate::rules::Refusal> {
        self.built_body(built, feature, name)
    }

    /// Lower this part to its records, each naming its own identity and line.
    ///
    /// This is lowering, not export: a record is what the program holds, and `Checked` is
    /// what an export takes.
    pub fn lower(&self) -> Vec<Record> {
        self.features
            .iter()
            .map(|feature| {
                let mut record = Record::new(
                    feature.id.qualified(),
                    feature.command.clone(),
                    feature.params.clone(),
                )
                .at(feature.at.clone());
                if let Some(previous) = &feature.beside {
                    record = record.resolving("beside", [previous.clone()]);
                }
                // An edit names the entity it changed, the way a recorded session's edit does,
                // so a reader and a replay both know this record creates nothing.
                if let Some(target) = &feature.target {
                    record
                        .resolved
                        .insert("target".to_owned(), vec![target.clone()]);
                }
                if feature.command == cadio_model::commands::MOLD_SPLIT
                    && let (Some(core_id), Some(cavity_id)) = (
                        feature.params.get("core_id").and_then(Value::as_str),
                        feature.params.get("cavity_id").and_then(Value::as_str),
                    )
                {
                    record =
                        record.resolving("created", [core_id.to_owned(), cavity_id.to_owned()]);
                }
                record
            })
            .collect()
    }

    /// The canonical text this part lowers to.
    pub fn text(&self, units: Unit) -> String {
        self.program(units).to_text()
    }
}

/// A `CreateBody` command for a rectangle, which is what most parts start from.
pub fn body_command(width: f64, height: f64, below: f64, above: f64) -> Command {
    Command::CreateBody(CreateBodyParams {
        width,
        height,
        below,
        above,
        name: None,
        plane: None,
    })
}

#[cfg(test)]
mod s4_g2_tests {
    use super::*;
    use crate::eval::eval_rust_dsl;
    use crate::lift::lift_document;

    #[test]
    fn lift_and_eval_round_trip_preserves_g2_fillet_and_variable_fillet() {
        let g1_part = Part::new("g1")
            .box_("b1", 20.0, 20.0, 5.0, 5.0)
            .fillet_edges("f1", "b1", [0], 2.0);
        let g1_body = g1_part.body().expect("g1 body");

        let g2_part = Part::new("g2")
            .box_("b1", 20.0, 20.0, 5.0, 5.0)
            .feature(
                "f1",
                Command::Fillet(FilletParams {
                    id: "b1".to_owned(),
                    edges: Some(vec![0]),
                    radius: 2.0,
                    continuity: Some(BlendContinuityMode::G2),
                    ..Default::default()
                }),
            )
            .expect("f1 g2")
            .feature(
                "fv1",
                Command::FilletVariable(FilletVariableParams {
                    id: "b1".to_owned(),
                    edge: Some(1),
                    r0: 1.0,
                    r1: 2.0,
                    continuity: Some(BlendContinuityMode::G2),
                    ..Default::default()
                }),
            )
            .expect("fv1 g2");
        let g2_body = g2_part.body().expect("g2 body");
        cadio_kernel::validate::validate(&g2_body).expect("valid g2 part body");
        assert_ne!(g1_body.shells, g2_body.shells);

        let doc = g2_part.program(cadio_model::Unit::Millimetre);
        let lifted = lift_document(&doc);
        assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
        assert!(
            lifted.source.contains("BlendContinuityMode::G2"),
            "lifted source should preserve BlendContinuityMode::G2:\n{}",
            lifted.source
        );
        let evaluated = eval_rust_dsl(&lifted.source).expect("eval lifted g2");
        let round_tripped_body = evaluated.parts[0].body().expect("round-tripped body");
        assert_eq!(
            round_tripped_body.shells, g2_body.shells,
            "lifted + evaluated G2 body should match original Part::body()"
        );
    }
}
