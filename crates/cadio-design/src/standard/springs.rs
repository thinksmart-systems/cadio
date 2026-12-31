//! Parametric helical compression coil spring builders and `Part::coil_spring*` methods.

use std::collections::BTreeMap;

use cadio_kernel::spring::{
    CoilSpringProperties, CoilSpringSpec, Helix, SpringEndStyle, SpringError, build_coil_spring,
};
use cadio_model::commands::{CREATE_COIL_SPRING, CoilSpringEndStyle, CoilSpringParams};
use cadio_model::{Body, Tolerance};
use serde_json::{Value, json};

use super::{
    StandardPartError, apply_placement, attach_metadata, require_non_negative, require_positive,
    validate_part_name,
};
use crate::part::Part;
use crate::placement::Placement;
use crate::sketch::IntoMm;

/// Convert a model-level [`CoilSpringEndStyle`] into its kernel [`SpringEndStyle`].
pub fn model_end_style_to_kernel(style: CoilSpringEndStyle) -> SpringEndStyle {
    match style {
        CoilSpringEndStyle::Open => SpringEndStyle::Open,
        CoilSpringEndStyle::ClosedAndGround => SpringEndStyle::ClosedAndGround,
    }
}

/// Convert a kernel [`SpringEndStyle`] into its model-level [`CoilSpringEndStyle`].
pub fn kernel_end_style_to_model(style: SpringEndStyle) -> CoilSpringEndStyle {
    match style {
        SpringEndStyle::Open => CoilSpringEndStyle::Open,
        SpringEndStyle::ClosedAndGround => CoilSpringEndStyle::ClosedAndGround,
    }
}

/// Convert validated document [`CoilSpringParams`] into a kernel [`CoilSpringSpec`].
pub fn params_to_kernel_spec(params: &CoilSpringParams) -> CoilSpringSpec {
    CoilSpringSpec {
        wire_diameter_mm: params.wire_diameter,
        mean_diameter_mm: params.mean_diameter,
        active_coils: params.active_coils,
        free_length_mm: params.free_length,
        compressed_length_mm: params.compressed_length,
        travel_mm: params.travel,
        right_handed: params.right_handed,
        end_style: model_end_style_to_kernel(params.end_style),
    }
}

/// Fluent builder for an analytic helical compression coil spring part (`doc.create_coil_spring`).
#[derive(Clone, Debug, PartialEq)]
pub struct CoilSpringBuilder {
    name: String,
    wire_diameter_mm: f64,
    mean_diameter_mm: f64,
    active_coils: f64,
    free_length_mm: f64,
    compressed_length_mm: Option<f64>,
    travel_mm: f64,
    right_handed: bool,
    end_style: SpringEndStyle,
    placement: Placement,
}

impl CoilSpringBuilder {
    /// Start a right-handed `ClosedAndGround` compression coil spring builder.
    pub fn new(
        name: impl Into<String>,
        wire_diameter_mm: f64,
        mean_diameter_mm: f64,
        active_coils: f64,
        free_length_mm: f64,
    ) -> Self {
        Self {
            name: name.into(),
            wire_diameter_mm,
            mean_diameter_mm,
            active_coils,
            free_length_mm,
            compressed_length_mm: None,
            travel_mm: 0.0,
            right_handed: true,
            end_style: SpringEndStyle::ClosedAndGround,
            placement: Placement::origin(),
        }
    }

    /// Set an explicit compressed/installed length in millimetres.
    pub fn compressed_length(mut self, length_mm: f64) -> Self {
        self.compressed_length_mm = Some(length_mm);
        self
    }

    /// Set axial compression travel in millimetres (`>= 0.0`).
    pub fn travel(mut self, travel_mm: f64) -> Self {
        self.travel_mm = travel_mm;
        self
    }

    /// Set helix winding handedness (`true` = right-handed, `false` = left-handed).
    pub fn right_handed(mut self, right_handed: bool) -> Self {
        self.right_handed = right_handed;
        self
    }

    /// Select left-handed helical winding.
    pub fn left_handed(mut self) -> Self {
        self.right_handed = false;
        self
    }

    /// Select end-conditioning style (`Open` or `ClosedAndGround`).
    pub fn end_style(mut self, end_style: SpringEndStyle) -> Self {
        self.end_style = end_style;
        self
    }

    /// Select plain open helical ends.
    pub fn open_ends(mut self) -> Self {
        self.end_style = SpringEndStyle::Open;
        self
    }

    /// Select closed-and-ground horizontal planar ends (default).
    pub fn closed_and_ground(mut self) -> Self {
        self.end_style = SpringEndStyle::ClosedAndGround;
        self
    }

    /// Position the completed spring at `placement`.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Validate all parameters (including coil-bind refusal) and return the kernel [`CoilSpringSpec`].
    pub fn spec(&self) -> Result<(CoilSpringSpec, CoilSpringProperties), StandardPartError> {
        const COMP: &str = "coil_spring";
        validate_part_name(COMP, &self.name)?;
        let d = require_positive(COMP, &self.name, "wire_diameter_mm", self.wire_diameter_mm)?;
        let mean_d = require_positive(COMP, &self.name, "mean_diameter_mm", self.mean_diameter_mm)?;
        let coils = require_positive(COMP, &self.name, "active_coils", self.active_coils)?;
        let free_l = require_positive(COMP, &self.name, "free_length_mm", self.free_length_mm)?;
        let travel = require_non_negative(COMP, &self.name, "travel_mm", self.travel_mm)?;
        if let Some(comp) = self.compressed_length_mm {
            require_positive(COMP, &self.name, "compressed_length_mm", comp)?;
        }

        let spec = CoilSpringSpec {
            wire_diameter_mm: d,
            mean_diameter_mm: mean_d,
            active_coils: coils,
            free_length_mm: free_l,
            compressed_length_mm: self.compressed_length_mm,
            travel_mm: travel,
            right_handed: self.right_handed,
            end_style: self.end_style,
        };
        let props = spec
            .validate()
            .map_err(|err| map_spring_error(&self.name, err))?;
        Ok((spec, props))
    }

    /// Build the exact validated B-Rep solid directly via `cadio-kernel`.
    pub fn build_body(&self, tolerance: Tolerance) -> Result<Body, StandardPartError> {
        let (spec, _) = self.spec()?;
        build_coil_spring(&spec, tolerance).map_err(|err| map_spring_error(&self.name, err))
    }

    /// Lower this helical coil spring into a typed [`Part`] emitting `doc.create_coil_spring` and
    /// carrying structured engineering metadata.
    pub fn build(self) -> Result<Part, StandardPartError> {
        let (spec, props) = self.spec()?;
        let mut part = Part::new(&self.name).coil_spring_full(
            "spring",
            spec.wire_diameter_mm,
            spec.mean_diameter_mm,
            spec.active_coils,
            spec.free_length_mm,
            spec.compressed_length_mm,
            spec.travel_mm,
            spec.right_handed,
            spec.end_style,
            None,
        );
        part = apply_placement(part, "spring", self.placement);

        let mut meta = BTreeMap::<String, Value>::new();
        meta.insert("wire_diameter_mm".to_owned(), json!(spec.wire_diameter_mm));
        meta.insert("mean_diameter_mm".to_owned(), json!(spec.mean_diameter_mm));
        meta.insert("active_coils".to_owned(), json!(spec.active_coils));
        meta.insert("total_coils".to_owned(), json!(props.total_coils));
        meta.insert("free_length_mm".to_owned(), json!(spec.free_length_mm));
        meta.insert(
            "working_length_mm".to_owned(),
            json!(props.working_length_mm),
        );
        meta.insert("solid_height_mm".to_owned(), json!(props.solid_height_mm));
        meta.insert("travel_mm".to_owned(), json!(spec.travel_mm));
        meta.insert("right_handed".to_owned(), json!(spec.right_handed));
        meta.insert("end_style".to_owned(), json!(spec.end_style.as_str()));
        meta.insert("wire_length_mm".to_owned(), json!(props.wire_length_mm));
        attach_metadata(
            &mut part,
            "spring_meta",
            "cadio.standard/coil_spring",
            format!(
                "Coil Spring Ø{:.1}×Ø{:.1} ({:.1} coils)",
                spec.wire_diameter_mm, spec.mean_diameter_mm, spec.active_coils
            ),
            meta,
        );
        Ok(part)
    }
}

/// Start a compression helical coil spring builder (`ClosedAndGround`, right-handed by default).
pub fn compression_spring(
    name: impl Into<String>,
    wire_diameter: impl IntoMm,
    mean_diameter: impl IntoMm,
    active_coils: f64,
    free_length: impl IntoMm,
) -> CoilSpringBuilder {
    CoilSpringBuilder::new(
        name,
        wire_diameter.into_mm(),
        mean_diameter.into_mm(),
        active_coils,
        free_length.into_mm(),
    )
}

fn map_spring_error(part: &str, err: SpringError) -> StandardPartError {
    match err {
        SpringError::InvalidDimension {
            parameter, reason, ..
        } => StandardPartError::new("coil_spring", part, parameter, reason),
        SpringError::MeanDiameterTooSmall { .. } => {
            StandardPartError::new("coil_spring", part, "mean_diameter_mm", err.to_string())
        }
        SpringError::CoilBind { .. } => {
            StandardPartError::new("coil_spring", part, "working_length_mm", err.to_string())
        }
        SpringError::Kernel(k) => {
            StandardPartError::new("coil_spring", part, "geometry", k.to_string())
        }
    }
}

impl Part {
    /// Create a right-handed `ClosedAndGround` helical coil spring along `+Z` (`z in [0, free_length]`).
    #[track_caller]
    pub fn coil_spring(
        self,
        id: &str,
        wire_diameter: impl IntoMm,
        mean_diameter: impl IntoMm,
        active_coils: f64,
        free_length: impl IntoMm,
    ) -> Self {
        self.coil_spring_full(
            id,
            wire_diameter,
            mean_diameter,
            active_coils,
            free_length,
            None,
            0.0,
            true,
            SpringEndStyle::ClosedAndGround,
            None,
        )
    }

    /// Create a right-handed `ClosedAndGround` helical coil spring compressed by `travel` along `+Z`.
    #[track_caller]
    pub fn coil_spring_compressed(
        self,
        id: &str,
        wire_diameter: impl IntoMm,
        mean_diameter: impl IntoMm,
        active_coils: f64,
        free_length: impl IntoMm,
        travel: impl IntoMm,
    ) -> Self {
        self.coil_spring_full(
            id,
            wire_diameter,
            mean_diameter,
            active_coils,
            free_length,
            None,
            travel,
            true,
            SpringEndStyle::ClosedAndGround,
            None,
        )
    }

    /// Create a helical coil spring with full control over compression, handedness, end style, and name.
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn coil_spring_full(
        self,
        id: &str,
        wire_diameter: impl IntoMm,
        mean_diameter: impl IntoMm,
        active_coils: f64,
        free_length: impl IntoMm,
        compressed_length: Option<f64>,
        travel: impl IntoMm,
        right_handed: bool,
        end_style: SpringEndStyle,
        name: Option<&str>,
    ) -> Self {
        let params = CoilSpringParams {
            wire_diameter: wire_diameter.into_mm(),
            mean_diameter: mean_diameter.into_mm(),
            active_coils,
            free_length: free_length.into_mm(),
            compressed_length,
            travel: travel.into_mm(),
            right_handed,
            end_style: kernel_end_style_to_model(end_style),
            name: name.map(ToOwned::to_owned),
        };
        let value = serde_json::to_value(&params)
            .unwrap_or_else(|e| panic!("failed to serialize CoilSpringParams: {e}"));
        self.push_infallible(id, CREATE_COIL_SPRING, value, None)
    }
}

/// Re-export analytic helix helper type for spring callers.
pub type SpringHelix = Helix;
