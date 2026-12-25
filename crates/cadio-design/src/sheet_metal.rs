//! Parametric sheet metal builder, validation, and lowering to `.cadio` sheet metal commands.
//!
//! [`SheetMetal`] lets Rust design sources and `eval_rust_dsl` declare constant-thickness base
//! flanges, cylindrical edge bend flanges (with K-factor, bend allowance, or bend deduction),
//! corner bend reliefs (`Rectangular`, `Obround`, `Tear`), and engineering [`Rule`]s. Invalid
//! parameters or unresolved edge selectors refuse upfront with a typed [`SheetMetalError`]
//! before any document records are emitted.

use std::collections::BTreeMap;
use std::fmt;
use std::panic::Location;

use cadio_model::commands::{
    SHEET_BASE_FLANGE, SHEET_CORNER_RELIEF, SHEET_EDGE_FLANGE, SheetBaseFlangeParams,
    SheetCornerReliefParams, SheetEdgeFlangeParams,
};
use cadio_model::{Body, Document, DocumentId, Record, SourceLocation, Tolerance, Unit};

pub use cadio_kernel::sheet_metal::{BendLine, FlatPattern, FlatSegment, ReliefContour};
pub use cadio_model::sheet_metal::{
    BaseFlangeSpec, BendDirection, BendSpec, BendTableRow, CornerReliefKind, CornerReliefSpec,
    DEFAULT_INSIDE_RADIUS_MM, DEFAULT_K_FACTOR, ReliefEnd, SheetMetalModel,
};

/// Alias for [`CornerReliefKind`] used in fluent sheet metal DSL sources.
pub type ReliefKind = CornerReliefKind;

use crate::part::Part;
use crate::placement::Placement;
use crate::rules::Rule;
use crate::sketch::IntoMm;
use crate::unit::IntoDeg;

/// Typed error returned when a sheet metal declaration is invalid or cannot be unfolded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetMetalError {
    /// Qualified feature identifier (`<part>/base`, `<part>/<bend_id>`, etc.).
    pub feature: String,
    /// Offending parameter or constraint name (`thickness_mm`, `k_factor`, `edge`, ...).
    pub parameter: String,
    /// Human-readable diagnostic message.
    pub message: String,
}

impl SheetMetalError {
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

impl fmt::Display for SheetMetalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` ({}): {}",
            self.feature, self.parameter, self.message
        )
    }
}

impl std::error::Error for SheetMetalError {}

#[derive(Clone, Debug, PartialEq)]
struct RecordedBend {
    id: String,
    parent_flange: String,
    edge_selector: String,
    angle_deg: f64,
    flange_length_mm: f64,
    inside_radius_mm: Option<f64>,
    k_factor: Option<f64>,
    bend_allowance_mm: Option<f64>,
    bend_deduction_mm: Option<f64>,
    direction: BendDirection,
    start_offset_mm: f64,
    end_offset_mm: f64,
    relief: Option<CornerReliefSpec>,
    at: SourceLocation,
}

#[derive(Clone, Debug, PartialEq)]
struct RecordedRelief {
    bend_id: Option<String>,
    kind: CornerReliefKind,
    width_mm: Option<f64>,
    depth_mm: Option<f64>,
    end: ReliefEnd,
    at: SourceLocation,
}

/// Typed fluent builder for a constant-thickness parametric sheet metal part.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetMetal {
    name: String,
    thickness_mm: f64,
    default_k_factor: f64,
    default_inside_radius_mm: f64,
    base: BaseFlangeSpec,
    base_at: SourceLocation,
    bends: Vec<RecordedBend>,
    reliefs: Vec<RecordedRelief>,
    material: Option<String>,
    rules: Vec<Rule>,
    placement: Placement,
}

impl SheetMetal {
    /// Start a rectangular constant-thickness sheet metal part on XY.
    #[track_caller]
    pub fn base_flange(
        name: impl Into<String>,
        width: impl IntoMm,
        height: impl IntoMm,
        thickness: impl IntoMm,
    ) -> Self {
        let loc = Location::caller();
        Self::base_flange_at(
            name.into(),
            width.into_mm(),
            height.into_mm(),
            thickness.into_mm(),
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    pub(crate) fn base_flange_at(
        name: String,
        width_mm: f64,
        height_mm: f64,
        thickness_mm: f64,
        at: SourceLocation,
    ) -> Self {
        Self {
            name,
            thickness_mm,
            default_k_factor: DEFAULT_K_FACTOR,
            default_inside_radius_mm: DEFAULT_INSIDE_RADIUS_MM,
            base: BaseFlangeSpec::rectangle(width_mm, height_mm),
            base_at: at,
            bends: Vec::new(),
            reliefs: Vec::new(),
            material: None,
            rules: Vec::new(),
            placement: Placement::origin(),
        }
    }

    /// Start a sheet metal part from an explicit CCW outer polygon contour in millimetres.
    #[track_caller]
    pub fn base_polygon(
        name: impl Into<String>,
        points: Vec<[f64; 2]>,
        thickness: impl IntoMm,
    ) -> Self {
        let loc = Location::caller();
        Self::base_polygon_at(
            name.into(),
            points,
            thickness.into_mm(),
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    pub(crate) fn base_polygon_at(
        name: String,
        points: Vec<[f64; 2]>,
        thickness_mm: f64,
        at: SourceLocation,
    ) -> Self {
        Self {
            name,
            thickness_mm,
            default_k_factor: DEFAULT_K_FACTOR,
            default_inside_radius_mm: DEFAULT_INSIDE_RADIUS_MM,
            base: BaseFlangeSpec {
                width_mm: None,
                height_mm: None,
                points,
                holes: Vec::new(),
                plane: None,
            },
            base_at: at,
            bends: Vec::new(),
            reliefs: Vec::new(),
            material: None,
            rules: Vec::new(),
            placement: Placement::origin(),
        }
    }

    /// Add an interior cutout hole loop (2D points in millimetres) to the base flange.
    pub fn hole(mut self, points: Vec<[f64; 2]>) -> Self {
        self.base.holes.push(points);
        self
    }

    /// Set the base flange construction plane (`"xy"`, `"xz"`, or `"yz"`).
    pub fn plane(mut self, plane: impl Into<String>) -> Self {
        self.base.plane = Some(plane.into());
        self
    }

    /// Attach a material preset or material name to this sheet metal part.
    pub fn material(mut self, material: impl Into<String>) -> Self {
        self.material = Some(material.into());
        self
    }

    /// Set the default neutral-axis K-factor in `(0.0, 1.0]` for all bends without an override.
    pub fn k_factor(mut self, k_factor: f64) -> Self {
        self.default_k_factor = k_factor;
        self
    }

    /// Set the default inside cylindrical bend radius (`>= 0.0`) for all bends without an override.
    pub fn inside_radius(mut self, radius: impl IntoMm) -> Self {
        self.default_inside_radius_mm = radius.into_mm();
        self
    }

    /// Add an upward edge bend flange on `"base"`.
    #[track_caller]
    pub fn edge_flange(
        self,
        id: impl Into<String>,
        edge: impl Into<String>,
        angle: impl IntoDeg,
        length: impl IntoMm,
    ) -> Self {
        let loc = Location::caller();
        self.edge_flange_at(
            "base".to_owned(),
            id.into(),
            edge.into(),
            angle.into_deg(),
            length.into_mm(),
            None,
            None,
            BendDirection::Up,
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    /// Add a downward edge bend flange on `"base"`.
    #[track_caller]
    pub fn edge_flange_down(
        self,
        id: impl Into<String>,
        edge: impl Into<String>,
        angle: impl IntoDeg,
        length: impl IntoMm,
    ) -> Self {
        let loc = Location::caller();
        self.edge_flange_at(
            "base".to_owned(),
            id.into(),
            edge.into(),
            angle.into_deg(),
            length.into_mm(),
            None,
            None,
            BendDirection::Down,
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    /// Add an edge bend flange attached to an existing flange (`"base"` or an earlier bend ID).
    #[track_caller]
    pub fn edge_flange_on(
        self,
        parent_flange: impl Into<String>,
        id: impl Into<String>,
        edge: impl Into<String>,
        angle: impl IntoDeg,
        length: impl IntoMm,
    ) -> Self {
        let loc = Location::caller();
        self.edge_flange_at(
            parent_flange.into(),
            id.into(),
            edge.into(),
            angle.into_deg(),
            length.into_mm(),
            None,
            None,
            BendDirection::Up,
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    /// Add an upward edge bend flange on `"base"` with explicit inside radius and K-factor.
    #[track_caller]
    pub fn edge_flange_with(
        self,
        id: impl Into<String>,
        edge: impl Into<String>,
        angle: impl IntoDeg,
        length: impl IntoMm,
        inside_radius: impl IntoMm,
        k_factor: f64,
    ) -> Self {
        let loc = Location::caller();
        self.edge_flange_at(
            "base".to_owned(),
            id.into(),
            edge.into(),
            angle.into_deg(),
            length.into_mm(),
            Some(inside_radius.into_mm()),
            Some(k_factor),
            BendDirection::Up,
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn edge_flange_at(
        mut self,
        parent_flange: String,
        id: String,
        edge_selector: String,
        angle_deg: f64,
        flange_length_mm: f64,
        inside_radius_mm: Option<f64>,
        k_factor: Option<f64>,
        direction: BendDirection,
        at: SourceLocation,
    ) -> Self {
        self.bends.push(RecordedBend {
            id,
            parent_flange,
            edge_selector,
            angle_deg,
            flange_length_mm,
            inside_radius_mm,
            k_factor,
            bend_allowance_mm: None,
            bend_deduction_mm: None,
            direction,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: None,
            at,
        });
        self
    }

    /// Set the folding direction (`BendDirection::Up` or `Down`) of the most recently added flange.
    pub fn with_direction(mut self, direction: BendDirection) -> Self {
        if let Some(last) = self.bends.last_mut() {
            last.direction = direction;
        }
        self
    }

    /// Override the inside bend radius of the most recently added flange.
    pub fn with_inside_radius(mut self, radius: impl IntoMm) -> Self {
        if let Some(last) = self.bends.last_mut() {
            last.inside_radius_mm = Some(radius.into_mm());
        }
        self
    }

    /// Override the neutral-axis K-factor of the most recently added flange.
    pub fn with_k_factor(mut self, k_factor: f64) -> Self {
        if let Some(last) = self.bends.last_mut() {
            last.k_factor = Some(k_factor);
            last.bend_allowance_mm = None;
            last.bend_deduction_mm = None;
        }
        self
    }

    /// Specify an explicit bend allowance (`BA`) on the most recently added flange.
    ///
    /// Converted to its exact equivalent K-factor during validation; refused if the implied
    /// K-factor lies outside `(0.0, 1.0]`.
    pub fn with_bend_allowance(mut self, bend_allowance: impl IntoMm) -> Self {
        if let Some(last) = self.bends.last_mut() {
            last.bend_allowance_mm = Some(bend_allowance.into_mm());
            last.bend_deduction_mm = None;
            last.k_factor = None;
        }
        self
    }

    /// Specify an explicit bend deduction (`BD`) on the most recently added flange.
    ///
    /// Converted to its exact equivalent K-factor during validation; refused if the implied
    /// K-factor lies outside `(0.0, 1.0]`.
    pub fn with_bend_deduction(mut self, bend_deduction: impl IntoMm) -> Self {
        if let Some(last) = self.bends.last_mut() {
            last.bend_deduction_mm = Some(bend_deduction.into_mm());
            last.bend_allowance_mm = None;
            last.k_factor = None;
        }
        self
    }

    /// Set start/end edge insets (partial-width flange offsets) on the most recently added flange.
    pub fn with_offsets(mut self, start: impl IntoMm, end: impl IntoMm) -> Self {
        if let Some(last) = self.bends.last_mut() {
            last.start_offset_mm = start.into_mm();
            last.end_offset_mm = end.into_mm();
        }
        self
    }

    /// Apply a shop-standard corner bend relief cutout to all bends on this part.
    #[track_caller]
    pub fn corner_relief(self, kind: ReliefKind) -> Self {
        let loc = Location::caller();
        self.corner_relief_at(
            None,
            kind,
            None,
            None,
            ReliefEnd::Both,
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    /// Apply an explicitly sized corner bend relief cutout to all bends on this part.
    #[track_caller]
    pub fn corner_relief_sized(
        self,
        kind: ReliefKind,
        width: impl IntoMm,
        depth: impl IntoMm,
    ) -> Self {
        let loc = Location::caller();
        self.corner_relief_at(
            None,
            kind,
            Some(width.into_mm()),
            Some(depth.into_mm()),
            ReliefEnd::Both,
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    /// Apply a corner bend relief cutout to a specific bend ID and bend end(s).
    #[track_caller]
    pub fn corner_relief_on(
        self,
        bend_id: impl Into<String>,
        kind: ReliefKind,
        width: Option<f64>,
        depth: Option<f64>,
        end: ReliefEnd,
    ) -> Self {
        let loc = Location::caller();
        self.corner_relief_at(
            Some(bend_id.into()),
            kind,
            width,
            depth,
            end,
            SourceLocation::new(loc.file(), loc.line()),
        )
    }

    pub(crate) fn corner_relief_at(
        mut self,
        bend_id: Option<String>,
        kind: CornerReliefKind,
        width_mm: Option<f64>,
        depth_mm: Option<f64>,
        end: ReliefEnd,
        at: SourceLocation,
    ) -> Self {
        self.reliefs.push(RecordedRelief {
            bend_id,
            kind,
            width_mm,
            depth_mm,
            end,
            at,
        });
        self
    }

    /// Attach an engineering verification [`Rule`] checked via [`crate::rules::check`].
    pub fn rule(mut self, rule: Rule) -> Self {
        self.rules.push(rule);
        self
    }

    /// Set the rigid local placement of the lowered [`Part`].
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Part name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Validate all parameters, edge selectors, bend formulas, and flat-pattern unfoldability,
    /// returning the canonical [`SheetMetalModel`].
    pub fn to_sheet_metal_model(&self) -> Result<SheetMetalModel, SheetMetalError> {
        if let Err(err) = DocumentId::new(&self.name) {
            return Err(SheetMetalError::new(
                &self.name,
                "name",
                format!("invalid sheet metal part name `{}`: {err}", self.name),
            ));
        }
        let base_feature = format!("{}/base", self.name);
        if !self.thickness_mm.is_finite() || self.thickness_mm <= 0.0 {
            return Err(SheetMetalError::new(
                &base_feature,
                "thickness_mm",
                format!(
                    "thickness_mm ({}) must be finite and > 0",
                    self.thickness_mm
                ),
            ));
        }
        if !self.default_k_factor.is_finite()
            || self.default_k_factor <= 0.0
            || self.default_k_factor > 1.0
        {
            return Err(SheetMetalError::new(
                &base_feature,
                "k_factor",
                format!(
                    "k_factor ({}) must be finite and in (0.0, 1.0]",
                    self.default_k_factor
                ),
            ));
        }
        if !self.default_inside_radius_mm.is_finite() || self.default_inside_radius_mm < 0.0 {
            return Err(SheetMetalError::new(
                &base_feature,
                "inside_radius_mm",
                format!(
                    "inside_radius_mm ({}) must be finite and >= 0.0",
                    self.default_inside_radius_mm
                ),
            ));
        }
        self.base
            .validate()
            .map_err(|msg| SheetMetalError::new(&base_feature, "base", msg))?;

        let mut model = SheetMetalModel {
            thickness_mm: self.thickness_mm,
            default_k_factor: self.default_k_factor,
            default_inside_radius_mm: self.default_inside_radius_mm,
            base: self.base.clone(),
            bends: Vec::with_capacity(self.bends.len()),
        };

        for bend in &self.bends {
            let feat = format!("{}/{}", self.name, bend.id);
            let inside_radius = bend
                .inside_radius_mm
                .unwrap_or(self.default_inside_radius_mm);
            if !inside_radius.is_finite() || inside_radius < 0.0 {
                return Err(SheetMetalError::new(
                    &feat,
                    "inside_radius_mm",
                    format!("inside_radius_mm ({inside_radius}) must be finite and >= 0.0"),
                ));
            }
            if !bend.angle_deg.is_finite() || bend.angle_deg <= 0.0 || bend.angle_deg >= 180.0 {
                return Err(SheetMetalError::new(
                    &feat,
                    "angle_deg",
                    format!(
                        "angle_deg ({}) must be finite and strictly in (0.0, 180.0)",
                        bend.angle_deg
                    ),
                ));
            }
            if !bend.flange_length_mm.is_finite() || bend.flange_length_mm <= 0.0 {
                return Err(SheetMetalError::new(
                    &feat,
                    "length_mm",
                    format!(
                        "length_mm ({}) must be finite and > 0.0",
                        bend.flange_length_mm
                    ),
                ));
            }
            let k_factor = resolve_bend_k_factor(
                &feat,
                self.thickness_mm,
                inside_radius,
                bend.angle_deg,
                self.default_k_factor,
                bend.k_factor,
                bend.bend_allowance_mm,
                bend.bend_deduction_mm,
            )?;
            if !k_factor.is_finite() || k_factor <= 0.0 || k_factor > 1.0 {
                return Err(SheetMetalError::new(
                    &feat,
                    "k_factor",
                    format!("k_factor ({k_factor}) must be finite and in (0.0, 1.0]"),
                ));
            }
            let spec = BendSpec {
                id: bend.id.clone(),
                parent_flange: bend.parent_flange.clone(),
                edge_selector: bend.edge_selector.clone(),
                angle_deg: bend.angle_deg,
                inside_radius_mm: inside_radius,
                flange_length_mm: bend.flange_length_mm,
                k_factor,
                direction: bend.direction,
                start_offset_mm: bend.start_offset_mm,
                end_offset_mm: bend.end_offset_mm,
                relief: bend.relief,
            };
            spec.validate()
                .map_err(|msg| SheetMetalError::new(&feat, classify_param(&msg), msg))?;
            model.bends.push(spec);
        }

        for (idx, relief) in self.reliefs.iter().enumerate() {
            let feat = format!("{}/relief#{idx}", self.name);
            let params = SheetCornerReliefParams {
                id: base_feature.clone(),
                bend_id: relief.bend_id.clone(),
                kind: relief.kind,
                width_mm: relief.width_mm,
                depth_mm: relief.depth_mm,
                end: relief.end,
            };
            params
                .validate()
                .map_err(|msg| SheetMetalError::new(&feat, classify_param(&msg), msg))?;
            apply_corner_relief_to_model(&mut model, &params)
                .map_err(|msg| SheetMetalError::new(&feat, classify_param(&msg), msg))?;
        }

        model
            .validate()
            .map_err(|msg| SheetMetalError::new(&self.name, classify_param(&msg), msg))?;

        // Validate edge selectors, setback clearances, and flat-pattern developability upfront
        // so invalid selectors or self-intersecting flat patterns refuse before lowering.
        cadio_kernel::sheet_metal::unfold_flat_pattern(&model).map_err(|err| {
            let msg = err.to_string();
            let feat = offending_feature(&self.name, &model, &msg);
            SheetMetalError::new(feat, classify_param(&msg), msg)
        })?;

        Ok(model)
    }

    /// Validate parameters, edge selectors, and flat-pattern unfoldability without lowering.
    pub fn validate(&self) -> Result<(), SheetMetalError> {
        self.to_sheet_metal_model().map(|_| ())
    }

    /// Lower this sheet metal design to validated `.cadio` command records.
    pub fn try_lower(&self) -> Result<Vec<Record>, SheetMetalError> {
        Ok(self.to_part()?.lower())
    }

    /// Lower this sheet metal design into a [`Part`] that participates in [`crate::rules::check`]
    /// and [`crate::Checked`] export.
    pub fn to_part(&self) -> Result<Part, SheetMetalError> {
        let model = self.to_sheet_metal_model()?;
        let base_id = "base";
        let base_params = SheetBaseFlangeParams {
            width_mm: self.base.width_mm,
            height_mm: self.base.height_mm,
            points: self.base.points.clone(),
            holes: self.base.holes.clone(),
            thickness_mm: self.thickness_mm,
            k_factor: self.default_k_factor,
            inside_radius_mm: self.default_inside_radius_mm,
            plane: self.base.plane.clone(),
            name: Some(self.name.clone()),
        };

        let mut part = Part::new(&self.name).placed(self.placement);
        for rule in &self.rules {
            part = part.rule(rule.clone());
        }
        part = part
            .push_raw_feature(
                base_id,
                SHEET_BASE_FLANGE,
                serde_json::to_value(&base_params).unwrap_or(serde_json::Value::Null),
                None,
                self.base_at.clone(),
            )
            .map_err(|err| {
                SheetMetalError::new(format!("{}/base", self.name), "id", err.to_string())
            })?;

        let qualified_base = format!("{}/{base_id}", self.name);
        if let Some(material) = &self.material {
            part.entity_materials
                .insert(qualified_base.clone(), material.clone());
        }

        for (recorded, resolved) in self.bends.iter().zip(model.bends.iter()) {
            let edge_params = SheetEdgeFlangeParams {
                id: qualified_base.clone(),
                bend_id: Some(resolved.id.clone()),
                parent_flange: (resolved.parent_flange != "base")
                    .then(|| resolved.parent_flange.clone()),
                edge: resolved.edge_selector.clone(),
                angle_deg: resolved.angle_deg,
                length_mm: resolved.flange_length_mm,
                inside_radius_mm: Some(resolved.inside_radius_mm),
                k_factor: Some(resolved.k_factor),
                direction: resolved.direction,
                start_offset_mm: resolved.start_offset_mm,
                end_offset_mm: resolved.end_offset_mm,
                relief: recorded.relief,
            };
            part = part
                .push_raw_feature(
                    &resolved.id,
                    SHEET_EDGE_FLANGE,
                    serde_json::to_value(&edge_params).unwrap_or(serde_json::Value::Null),
                    Some(qualified_base.clone()),
                    recorded.at.clone(),
                )
                .map_err(|err| {
                    SheetMetalError::new(
                        format!("{}/{}", self.name, resolved.id),
                        "id",
                        err.to_string(),
                    )
                })?;
        }

        for (idx, relief) in self.reliefs.iter().enumerate() {
            let relief_id = format!("relief_{idx}");
            let relief_params = SheetCornerReliefParams {
                id: qualified_base.clone(),
                bend_id: relief.bend_id.clone(),
                kind: relief.kind,
                width_mm: relief.width_mm,
                depth_mm: relief.depth_mm,
                end: relief.end,
            };
            part = part
                .push_raw_feature(
                    &relief_id,
                    SHEET_CORNER_RELIEF,
                    serde_json::to_value(&relief_params).unwrap_or(serde_json::Value::Null),
                    Some(qualified_base.clone()),
                    relief.at.clone(),
                )
                .map_err(|err| {
                    SheetMetalError::new(
                        format!("{}/{relief_id}", self.name),
                        "id",
                        err.to_string(),
                    )
                })?;
        }

        Ok(part)
    }

    /// Lower this sheet metal design directly to a standalone [`Document`].
    pub fn to_document(&self, units: Unit) -> Result<Document, SheetMetalError> {
        Ok(self.to_part()?.program(units))
    }

    /// Build the exact closed 3D folded B-Rep solid for this sheet metal part.
    pub fn build_body(&self) -> Result<Body, SheetMetalError> {
        let model = self.to_sheet_metal_model()?;
        let body = cadio_kernel::sheet_metal::build_sheet_metal_body(&model, Tolerance::default())
            .map_err(|err| {
                let msg = err.to_string();
                SheetMetalError::new(offending_feature(&self.name, &model, &msg), "geometry", msg)
            })?;
        Ok(self.placement.apply(&body))
    }

    /// Unfold this sheet metal part into its exact 2D flat pattern.
    pub fn unfold(&self) -> Result<FlatPattern, SheetMetalError> {
        let model = self.to_sheet_metal_model()?;
        cadio_kernel::sheet_metal::unfold_flat_pattern(&model).map_err(|err| {
            let msg = err.to_string();
            SheetMetalError::new(
                offending_feature(&self.name, &model, &msg),
                classify_param(&msg),
                msg,
            )
        })
    }

    /// Extract the closed-form bend table (`OSSB`, `BA`, `BD`) for every bend on this part.
    pub fn bend_table(&self) -> Result<Vec<BendTableRow>, SheetMetalError> {
        let model = self.to_sheet_metal_model()?;
        cadio_kernel::sheet_metal::extract_bend_table(&model).map_err(|err| {
            let msg = err.to_string();
            SheetMetalError::new(
                offending_feature(&self.name, &model, &msg),
                classify_param(&msg),
                msg,
            )
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_bend_k_factor(
    feature: &str,
    thickness_mm: f64,
    inside_radius_mm: f64,
    angle_deg: f64,
    default_k: f64,
    explicit_k: Option<f64>,
    bend_allowance_mm: Option<f64>,
    bend_deduction_mm: Option<f64>,
) -> Result<f64, SheetMetalError> {
    if let Some(ba) = bend_allowance_mm {
        if !ba.is_finite() || ba <= 0.0 {
            return Err(SheetMetalError::new(
                feature,
                "bend_allowance_mm",
                format!("bend_allowance_mm ({ba}) must be finite and > 0.0"),
            ));
        }
        let theta_rad = angle_deg.to_radians();
        let k = (ba / theta_rad - inside_radius_mm) / thickness_mm;
        if !k.is_finite() || k <= 0.0 || k > 1.0 {
            return Err(SheetMetalError::new(
                feature,
                "bend_allowance_mm",
                format!(
                    "bend_allowance_mm ({ba}) implies K-factor {k:.6}, outside valid range (0.0, 1.0]"
                ),
            ));
        }
        return Ok(k);
    }
    if let Some(bd) = bend_deduction_mm {
        if !bd.is_finite() {
            return Err(SheetMetalError::new(
                feature,
                "bend_deduction_mm",
                format!("bend_deduction_mm ({bd}) must be finite"),
            ));
        }
        let ossb =
            cadio_kernel::sheet_metal::outside_setback(angle_deg, inside_radius_mm, thickness_mm);
        let ba = 2.0 * ossb - bd;
        let theta_rad = angle_deg.to_radians();
        let k = (ba / theta_rad - inside_radius_mm) / thickness_mm;
        if !k.is_finite() || k <= 0.0 || k > 1.0 {
            return Err(SheetMetalError::new(
                feature,
                "bend_deduction_mm",
                format!(
                    "bend_deduction_mm ({bd}) implies K-factor {k:.6}, outside valid range (0.0, 1.0]"
                ),
            ));
        }
        return Ok(k);
    }
    Ok(explicit_k.unwrap_or(default_k))
}

fn classify_param(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("k_factor") || lower.contains("k-factor") {
        "k_factor"
    } else if lower.contains("edge") || lower.contains("selector") {
        "edge"
    } else if lower.contains("angle") {
        "angle_deg"
    } else if lower.contains("radius") {
        "inside_radius_mm"
    } else if lower.contains("length") || lower.contains("setback") || lower.contains("ossb") {
        "length_mm"
    } else if lower.contains("relief") {
        "relief"
    } else if lower.contains("overlap") || lower.contains("self-intersect") {
        "flat_pattern"
    } else if lower.contains("thickness") {
        "thickness_mm"
    } else {
        "sheet_metal"
    }
}

fn offending_feature(part_name: &str, model: &SheetMetalModel, message: &str) -> String {
    for bend in &model.bends {
        if message.contains(&format!("`{}`", bend.id)) {
            return format!("{part_name}/{}", bend.id);
        }
    }
    format!("{part_name}/base")
}

/// Apply one `doc.sheet_edge_flange` command payload onto an existing [`SheetMetalModel`].
pub(crate) fn apply_edge_flange_to_model(
    model: &mut SheetMetalModel,
    params: &SheetEdgeFlangeParams,
) -> Result<String, String> {
    params.validate()?;
    let bend_id = params
        .bend_id
        .clone()
        .unwrap_or_else(|| model.next_bend_id());
    let spec = BendSpec {
        id: bend_id.clone(),
        parent_flange: params
            .parent_flange
            .clone()
            .unwrap_or_else(|| "base".to_owned()),
        edge_selector: params.edge.clone(),
        angle_deg: params.angle_deg,
        inside_radius_mm: params
            .inside_radius_mm
            .unwrap_or(model.default_inside_radius_mm),
        flange_length_mm: params.length_mm,
        k_factor: params.k_factor.unwrap_or(model.default_k_factor),
        direction: params.direction,
        start_offset_mm: params.start_offset_mm,
        end_offset_mm: params.end_offset_mm,
        relief: params.relief,
    };
    model.bends.push(spec);
    model.validate()?;
    Ok(bend_id)
}

/// Apply one `doc.sheet_corner_relief` command payload onto an existing [`SheetMetalModel`].
pub(crate) fn apply_corner_relief_to_model(
    model: &mut SheetMetalModel,
    params: &SheetCornerReliefParams,
) -> Result<(), String> {
    params.validate()?;
    if model.bends.is_empty() {
        return Err("cannot apply corner relief before at least one edge flange exists".to_owned());
    }
    let thickness = model.thickness_mm;
    let make_spec = |inside_radius: f64| {
        let mut spec = CornerReliefSpec::defaults_for(params.kind, thickness, inside_radius);
        if let Some(w) = params.width_mm {
            spec.width_mm = w;
        }
        if let Some(d) = params.depth_mm {
            spec.depth_mm = d;
        }
        spec.end = params.end;
        spec
    };
    match params.bend_id.as_deref() {
        Some(target_bend) => {
            let bend = model
                .bends
                .iter_mut()
                .find(|b| b.id == target_bend)
                .ok_or_else(|| format!("unknown sheet metal bend `{target_bend}`"))?;
            let spec = make_spec(bend.inside_radius_mm);
            spec.validate()?;
            bend.relief = Some(spec);
        }
        None => {
            for bend in &mut model.bends {
                let spec = make_spec(bend.inside_radius_mm);
                spec.validate()?;
                bend.relief = Some(spec);
            }
        }
    }
    model.validate()
}

/// Reconstruct the final [`SheetMetalModel`] declared by a [`Part`], if it contains sheet metal
/// features (`doc.sheet_base_flange` / `doc.sheet_edge_flange` / `doc.sheet_corner_relief`).
pub(crate) fn extract_sheet_metal_model_from_part(
    part: &Part,
) -> Result<Option<SheetMetalModel>, String> {
    let mut models: BTreeMap<String, SheetMetalModel> = BTreeMap::new();
    let mut last_key: Option<String> = None;

    for feature in part.features() {
        let identity = feature.id.qualified();
        match feature.command.as_str() {
            SHEET_BASE_FLANGE => {
                let params: SheetBaseFlangeParams = serde_json::from_value(feature.params.clone())
                    .map_err(|err| format!("`{identity}`: {err}"))?;
                let model = params.to_model()?;
                models.insert(identity.clone(), model);
                last_key = Some(identity);
            }
            SHEET_EDGE_FLANGE => {
                let params: SheetEdgeFlangeParams = serde_json::from_value(feature.params.clone())
                    .map_err(|err| format!("`{identity}`: {err}"))?;
                let target_key = part.resolve(&params.id);
                let model = models.get_mut(&target_key).ok_or_else(|| {
                    format!(
                        "`{}` is not a sheet metal feature built before `{identity}`",
                        params.id
                    )
                })?;
                apply_edge_flange_to_model(model, &params)?;
                last_key = Some(target_key);
            }
            SHEET_CORNER_RELIEF => {
                let params: SheetCornerReliefParams =
                    serde_json::from_value(feature.params.clone())
                        .map_err(|err| format!("`{identity}`: {err}"))?;
                let target_key = part.resolve(&params.id);
                let model = models.get_mut(&target_key).ok_or_else(|| {
                    format!(
                        "`{}` is not a sheet metal feature built before `{identity}`",
                        params.id
                    )
                })?;
                apply_corner_relief_to_model(model, &params)?;
                last_key = Some(target_key);
            }
            _ => {}
        }
    }

    Ok(last_key.and_then(|key| models.remove(&key)))
}
