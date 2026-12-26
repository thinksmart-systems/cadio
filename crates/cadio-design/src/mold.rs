//! Parametric Mold & Castings DSL builders (`Mold`, `MoldSplitBuilder`, `ShrinkageSpec`)
//! and inherent `Part` / `PartBuilder` extensions with upfront validation before lowering.

use std::collections::BTreeMap;
use std::fmt;
use std::panic::Location;

use cadio_model::commands::{MOLD_SHRINKAGE, MOLD_SPLIT, MoldShrinkageParams, MoldSplitParams};
use cadio_model::{
    Body, MoldBlockSpec, MoldSplitSpec, Point3, ShrinkageSpec, SourceLocation, Tolerance,
};

pub use cadio_model::mold::{DraftAnalysisReport, DraftClassification, FaceDraftEntry, MoldSide};

use crate::design::FeatureId;
use crate::part::{BodyRef, Feature, Part, PartBuilder};

/// Typed error returned when a mold declaration fails upfront validation before lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoldDesignError {
    pub feature: String,
    pub parameter: String,
    pub message: String,
}

impl MoldDesignError {
    pub fn new(
        feature: impl Into<String>,
        parameter: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            feature: feature.into(),
            parameter: parameter.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for MoldDesignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` ({}): {}",
            self.feature, self.parameter, self.message
        )
    }
}

impl std::error::Error for MoldDesignError {}

/// Namespace for fluent Mold & Castings Rust DSL constructors (`Mold::split`,
/// `Mold::isotropic_shrinkage`, `Mold::anisotropic_shrinkage`).
pub struct Mold;

impl Mold {
    /// Start configuring a straight-pull core/cavity mold split along `pull_direction` with
    /// minimum required draft angle `min_draft_angle_deg`.
    pub fn split(pull_direction: [f64; 3], min_draft_angle_deg: f64) -> MoldSplitBuilder {
        MoldSplitBuilder {
            pull_direction,
            min_draft_angle_deg,
            shrinkage: None,
            shrinkage_origin: None,
            block: MoldBlockSpec::padding(15.0, 15.0, 15.0),
            parting_plane_z: None,
            core_id: None,
            cavity_id: None,
            core_name: None,
            cavity_name: None,
        }
    }

    /// Construct an isotropic thermal shrinkage compensation percentage.
    pub fn isotropic_shrinkage(percent: f64) -> ShrinkageSpec {
        ShrinkageSpec::isotropic(percent)
    }

    /// Construct an anisotropic `(x, y, z)` thermal shrinkage compensation percentage.
    pub fn anisotropic_shrinkage(x_percent: f64, y_percent: f64, z_percent: f64) -> ShrinkageSpec {
        ShrinkageSpec::anisotropic(x_percent, y_percent, z_percent)
    }
}

/// Fluent builder for a `doc.mold_split` core/cavity mold-block split.
#[derive(Clone, Debug, PartialEq)]
pub struct MoldSplitBuilder {
    pub pull_direction: [f64; 3],
    pub min_draft_angle_deg: f64,
    pub shrinkage: Option<ShrinkageSpec>,
    pub shrinkage_origin: Option<[f64; 3]>,
    pub block: MoldBlockSpec,
    pub parting_plane_z: Option<f64>,
    pub core_id: Option<String>,
    pub cavity_id: Option<String>,
    pub core_name: Option<String>,
    pub cavity_name: Option<String>,
}

impl MoldSplitBuilder {
    /// Configure enclosing mold-block specification explicitly.
    pub fn block(mut self, block: MoldBlockSpec) -> Self {
        self.block = block;
        self
    }

    /// Size the enclosing mold block by positive clearance padding around the part AABB.
    pub fn padding(mut self, pad_xy_mm: f64, pad_z_plus_mm: f64, pad_z_minus_mm: f64) -> Self {
        self.block = MoldBlockSpec::padding(pad_xy_mm, pad_z_plus_mm, pad_z_minus_mm);
        self
    }

    /// Size the enclosing mold block with explicit world-space `[min, max]` bounds.
    pub fn bounds(mut self, min: [f64; 3], max: [f64; 3]) -> Self {
        self.block = MoldBlockSpec::bounds(min, max);
        self
    }

    /// Apply thermal shrinkage compensation before core/cavity splitting.
    pub fn shrinkage(mut self, spec: ShrinkageSpec) -> Self {
        self.shrinkage = Some(spec);
        self
    }

    /// Specify an explicit origin `[x, y, z]` for shrinkage scaling.
    pub fn shrinkage_origin(mut self, origin: [f64; 3]) -> Self {
        self.shrinkage_origin = Some(origin);
        self
    }

    /// Specify an explicit parting plane height offset along `pull_direction`.
    pub fn parting_plane_z(mut self, z: f64) -> Self {
        self.parting_plane_z = Some(z);
        self
    }

    /// Set an explicit part-local feature ID for the created core half (default: `<id>_core`).
    pub fn core_id(mut self, id: impl Into<String>) -> Self {
        self.core_id = Some(id.into());
        self
    }

    /// Set an explicit part-local feature ID for the created cavity half (default: `<id>_cavity`).
    pub fn cavity_id(mut self, id: impl Into<String>) -> Self {
        self.cavity_id = Some(id.into());
        self
    }

    /// Set a custom display name for the created core half.
    pub fn core_name(mut self, name: impl Into<String>) -> Self {
        self.core_name = Some(name.into());
        self
    }

    /// Set a custom display name for the created cavity half.
    pub fn cavity_name(mut self, name: impl Into<String>) -> Self {
        self.cavity_name = Some(name.into());
        self
    }

    /// Resolve the part-local `(core_local, cavity_local)` feature IDs for a split statement `id`.
    pub(crate) fn resolved_local_output_ids(&self, id: &str) -> (String, String) {
        let core_local = self.core_id.clone().unwrap_or_else(|| format!("{id}_core"));
        let cavity_local = self
            .cavity_id
            .clone()
            .unwrap_or_else(|| format!("{id}_cavity"));
        (core_local, cavity_local)
    }

    /// Validate all mold-split parameters upfront before emitting document commands.
    pub fn validate(&self, feature: &str) -> Result<MoldSplitSpec, MoldDesignError> {
        let spec = MoldSplitSpec {
            pull_direction: self.pull_direction,
            min_draft_angle_deg: self.min_draft_angle_deg,
            shrinkage: self.shrinkage,
            shrinkage_origin: self.shrinkage_origin,
            block: self.block,
            parting_plane_z: self.parting_plane_z,
        };
        spec.validate().map_err(|msg| {
            let param = if msg.contains("pull_direction") {
                "pull_direction"
            } else if msg.contains("min_draft_angle_deg") {
                "min_draft_angle_deg"
            } else if msg.contains("shrinkage") {
                "shrinkage"
            } else if msg.contains("parting_plane_z") {
                "parting_plane_z"
            } else {
                "block"
            };
            MoldDesignError::new(feature, param, msg)
        })?;
        Ok(spec)
    }
}

impl Part {
    /// Fallibly apply isotropic or anisotropic thermal shrinkage compensation (`doc.mold_shrinkage`),
    /// refusing invalid shrinkage factors before lowering.
    #[track_caller]
    pub fn try_mold_shrinkage(
        mut self,
        id: &str,
        target: impl AsRef<str>,
        shrinkage: ShrinkageSpec,
        origin: Option<[f64; 3]>,
    ) -> Result<Self, MoldDesignError> {
        let loc = Location::caller();
        let qualified_id = format!("{}/{id}", self.name());
        shrinkage
            .validate()
            .map_err(|msg| MoldDesignError::new(&qualified_id, "shrinkage", msg))?;
        let params = MoldShrinkageParams {
            id: self.resolve(target.as_ref()),
            shrinkage,
            origin,
            name: None,
        };
        params
            .validate()
            .map_err(|msg| MoldDesignError::new(&qualified_id, "mold_shrinkage", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| MoldDesignError::new(&qualified_id, "params", e.to_string()))?;
        let fid = FeatureId::new(self.name(), id)
            .map_err(|e| MoldDesignError::new(&qualified_id, "id", e.to_string()))?;
        self.push_vertical_feature(Feature {
            id: fid,
            command: MOLD_SHRINKAGE.to_owned(),
            params: val,
            at: SourceLocation::new(loc.file(), loc.line()),
            target: None,
            beside: None,
        })
        .map_err(|msg| MoldDesignError::new(&qualified_id, "id", msg))?;
        Ok(self)
    }

    /// Apply thermal shrinkage compensation (`doc.mold_shrinkage`) about the part centroid.
    #[track_caller]
    pub fn mold_shrinkage(
        self,
        id: &str,
        target: impl AsRef<str>,
        shrinkage: ShrinkageSpec,
    ) -> Self {
        self.try_mold_shrinkage(id, target, shrinkage, None)
            .unwrap_or_else(|e| panic!("invalid mold_shrinkage: {e}"))
    }

    /// Apply thermal shrinkage compensation (`doc.mold_shrinkage`) about an explicit `origin`.
    #[track_caller]
    pub fn mold_shrinkage_at(
        self,
        id: &str,
        target: impl AsRef<str>,
        shrinkage: ShrinkageSpec,
        origin: [f64; 3],
    ) -> Self {
        self.try_mold_shrinkage(id, target, shrinkage, Some(origin))
            .unwrap_or_else(|e| panic!("invalid mold_shrinkage_at: {e}"))
    }

    /// Fallibly split a mold block around `target` into watertight core and cavity solids
    /// (`doc.mold_split`), refusing invalid parameters before lowering.
    #[track_caller]
    pub fn try_mold_split(
        mut self,
        id: &str,
        target: impl AsRef<str>,
        split: MoldSplitBuilder,
    ) -> Result<Self, MoldDesignError> {
        let loc = Location::caller();
        let qualified_id = format!("{}/{id}", self.name());
        split.validate(&qualified_id)?;
        let fid = FeatureId::new(self.name(), id)
            .map_err(|e| MoldDesignError::new(&qualified_id, "id", e))?;
        let (core_local, cavity_local) = split.resolved_local_output_ids(id);
        let core_fid = FeatureId::new(self.name(), &core_local)
            .map_err(|e| MoldDesignError::new(&qualified_id, "core_id", e))?;
        let cavity_fid = FeatureId::new(self.name(), &cavity_local)
            .map_err(|e| MoldDesignError::new(&qualified_id, "cavity_id", e))?;
        let core_id = core_fid.qualified();
        let cavity_id = cavity_fid.qualified();

        if core_id == qualified_id {
            return Err(MoldDesignError::new(
                &qualified_id,
                "core_id",
                format!(
                    "mold_split `core_id` `{core_id}` must differ from split id `{qualified_id}`"
                ),
            ));
        }
        if cavity_id == qualified_id {
            return Err(MoldDesignError::new(
                &qualified_id,
                "cavity_id",
                format!(
                    "mold_split `cavity_id` `{cavity_id}` must differ from split id `{qualified_id}`"
                ),
            ));
        }
        if core_id == cavity_id {
            return Err(MoldDesignError::new(
                &qualified_id,
                "cavity_id",
                format!("mold_split `core_id` and `cavity_id` must differ (both `{core_id}`)"),
            ));
        }
        for (param, candidate) in [
            ("id", qualified_id.as_str()),
            ("core_id", core_id.as_str()),
            ("cavity_id", cavity_id.as_str()),
        ] {
            if let Some(existing) = self.feature_claiming_id(candidate) {
                return Err(MoldDesignError::new(
                    &qualified_id,
                    param,
                    format!(
                        "duplicate feature id `{candidate}` (already claimed by `{}` at {})",
                        existing.id.qualified(),
                        existing.at
                    ),
                ));
            }
        }

        let params = MoldSplitParams {
            id: self.resolve(target.as_ref()),
            pull_direction: split.pull_direction,
            min_draft_angle_deg: split.min_draft_angle_deg,
            shrinkage: split.shrinkage,
            shrinkage_origin: split.shrinkage_origin,
            block: split.block,
            parting_plane_z: split.parting_plane_z,
            core_id: Some(core_id),
            cavity_id: Some(cavity_id),
            core_name: split.core_name,
            cavity_name: split.cavity_name,
        };
        params
            .validate()
            .map_err(|msg| MoldDesignError::new(&qualified_id, "mold_split", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| MoldDesignError::new(&qualified_id, "params", e.to_string()))?;
        self.push_vertical_feature(Feature {
            id: fid,
            command: MOLD_SPLIT.to_owned(),
            params: val,
            at: SourceLocation::new(loc.file(), loc.line()),
            target: None,
            beside: None,
        })
        .map_err(|msg| MoldDesignError::new(&qualified_id, "id", msg))?;
        Ok(self)
    }

    /// Split a mold block around `target` into watertight core and cavity solids (`doc.mold_split`).
    #[track_caller]
    pub fn mold_split(self, id: &str, target: impl AsRef<str>, split: MoldSplitBuilder) -> Self {
        self.try_mold_split(id, target, split)
            .unwrap_or_else(|e| panic!("invalid mold_split: {e}"))
    }
}

impl PartBuilder {
    /// Apply thermal shrinkage compensation (`doc.mold_shrinkage`) inside [`Part::build`].
    #[track_caller]
    pub fn mold_shrinkage(
        &mut self,
        id: &str,
        target: impl AsRef<str>,
        shrinkage: ShrinkageSpec,
    ) -> BodyRef {
        let tgt = target.as_ref().to_owned();
        self.update_part(|p| p.mold_shrinkage(id, &tgt, shrinkage));
        BodyRef::new(id)
    }

    /// Split a mold block into `(core, cavity)` handles (`doc.mold_split`) inside [`Part::build`].
    #[track_caller]
    pub fn mold_split(
        &mut self,
        id: &str,
        target: impl AsRef<str>,
        split: MoldSplitBuilder,
    ) -> (BodyRef, BodyRef) {
        let (core_local, cavity_local) = split.resolved_local_output_ids(id);
        let tgt = target.as_ref().to_owned();
        self.update_part(|p| p.mold_split(id, &tgt, split));
        (BodyRef::new(core_local), BodyRef::new(cavity_local))
    }
}

/// Evaluate a `doc.mold_split` feature and return both `(core_body, cavity_body)` for multi-output
/// caching and registration in `Part::eval_features`.
pub(crate) fn eval_mold_split_bodies(
    part: &Part,
    feature: &Feature,
    built: &BTreeMap<String, (Body, u64)>,
) -> Result<(Body, Body), crate::rules::Refusal> {
    let tol = Tolerance::default();
    let params: MoldSplitParams = serde_json::from_value(feature.params.clone()).map_err(|e| {
        part.vertical_refusal(
            "params",
            feature,
            format!("`{}`: {e}", feature.id.qualified()),
        )
    })?;
    let spec = params
        .to_spec()
        .map_err(|msg| part.vertical_refusal(MOLD_SPLIT, feature, msg))?;
    let source = part.built_body_for_vertical(built, feature, &params.id)?;
    let res = cadio_kernel::mold::split_mold_block(source, &spec, tol)
        .map_err(|e| part.vertical_refusal(MOLD_SPLIT, feature, e.to_string()))?;
    Ok((res.core_body, res.cavity_body))
}

/// Evaluate a `doc.mold_shrinkage` feature inside `Part::eval_features`.
pub(crate) fn eval_mold_feature(
    part: &Part,
    feature: &Feature,
    built: &mut BTreeMap<String, (Body, u64)>,
    _key: u64,
) -> Result<Body, crate::rules::Refusal> {
    let tol = Tolerance::default();
    match feature.command.as_str() {
        MOLD_SHRINKAGE => {
            let params: MoldShrinkageParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| {
                    part.vertical_refusal(
                        "params",
                        feature,
                        format!("`{}`: {e}", feature.id.qualified()),
                    )
                })?;
            params
                .validate()
                .map_err(|msg| part.vertical_refusal(MOLD_SHRINKAGE, feature, msg))?;
            let source = part.built_body_for_vertical(built, feature, &params.id)?;
            let origin = params.origin.map(|o| Point3::new(o[0], o[1], o[2]));
            let res = cadio_kernel::mold::apply_shrinkage(source, params.shrinkage, origin, tol)
                .map_err(|e| part.vertical_refusal(MOLD_SHRINKAGE, feature, e.to_string()))?;
            Ok(res.body)
        }
        other => Err(part.vertical_refusal(
            other,
            feature,
            format!("unsupported mold feature `{other}`"),
        )),
    }
}
