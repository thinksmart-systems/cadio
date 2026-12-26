//! Display-only viewport surface quality diagnostic commands (`view.zebra`, `view.curvature_comb`).
//!
//! Both commands mutate display-only `ViewState` only: zero `Document` mutation, zero revision
//! increment, and zero undo history entries. Out-of-range parameters refuse cleanly with
//! `CommandError::Refused` while preserving prior diagnostic settings.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::super::surface_diagnostics::{CurvatureCombMetric, ZebraAxis, ZebraConfig};
use super::{Command, CommandError, Group, command};

/// Parameters for `view.zebra`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZebraParams {
    /// Enable or disable Zebra reflection stripes; omitted with no other fields toggles.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Number of alternating reflection stripe bands across the hemisphere (`1..=128`, default `16`).
    #[serde(default)]
    pub stripe_count: Option<u32>,
    /// Stripe orientation angle in degrees (finite, default `0.0`).
    #[serde(default)]
    pub orientation_deg: Option<f64>,
    /// Reflection reference axis (`view`, `x`, `y`, or `z`; default `view`).
    #[serde(default)]
    pub axis: Option<String>,
}

/// Active Zebra reflection-stripe state returned by `view.zebra`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZebraResult {
    pub enabled: bool,
    pub stripe_count: u32,
    pub orientation_deg: f32,
    pub axis: String,
}

/// Parameters for `view.curvature_comb`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvatureCombParams {
    /// Enable or disable the 3D Curvature Comb overlay; omitted with no other fields toggles.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Curvature metric (`gaussian`, `mean`, `principal_max`, `principal_min`, or `edge`).
    #[serde(default)]
    pub metric: Option<String>,
    /// Positive finite quill length scale factor (default `10.0`).
    #[serde(default)]
    pub scale: Option<f64>,
    /// Number of parameter samples along each curve/isoparametric strand (`2..=256`, default `24`).
    #[serde(default)]
    pub samples: Option<usize>,
    /// Number of isoparametric curves per `(u, v)` direction on each face (`1..=32`, default `4`).
    #[serde(default)]
    pub iso_curves: Option<usize>,
    /// Optional single body/feature ID to restrict comb evaluation.
    #[serde(default)]
    pub entity: Option<String>,
    /// Optional list of body/feature IDs to restrict comb evaluation (empty clears filter).
    #[serde(default)]
    pub entities: Option<Vec<String>>,
}

/// Active Curvature Comb diagnostic state & summary returned by `view.curvature_comb`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvatureCombResult {
    pub enabled: bool,
    pub metric: String,
    pub scale: f64,
    pub samples: usize,
    pub iso_curves: usize,
    pub entities: Vec<String>,
    pub strand_count: usize,
    pub quill_count: usize,
    pub non_zero_quill_count: usize,
    pub skipped_singularities: usize,
    pub min_curvature: f64,
    pub max_curvature: f64,
}

fn zebra_result(cfg: ZebraConfig) -> ZebraResult {
    ZebraResult {
        enabled: cfg.enabled,
        stripe_count: cfg.stripe_count,
        orientation_deg: cfg.orientation_deg,
        axis: cfg.axis.as_str().to_owned(),
    }
}

pub(super) fn surface_diagnostics(commands: &mut Vec<Command>) {
    commands.extend([
        command::<ZebraParams, ZebraResult>(
            "view.zebra",
            "Toggle or configure real-time Zebra reflection-stripe surface diagnostics",
            "Zebra",
            Group::Display,
            None,
            |ctx, params| {
                let mut candidate = ctx.session.view().zebra();
                let all_none = params.enabled.is_none()
                    && params.stripe_count.is_none()
                    && params.orientation_deg.is_none()
                    && params.axis.is_none();

                if all_none {
                    candidate.enabled = !candidate.enabled;
                } else {
                    if let Some(count) = params.stripe_count {
                        candidate.stripe_count = count;
                    }
                    if let Some(deg) = params.orientation_deg {
                        if !deg.is_finite() || !(deg as f32).is_finite() {
                            return Err(CommandError::Refused(format!(
                                "zebra `orientation_deg` must be finite, got {deg}"
                            )));
                        }
                        candidate.orientation_deg = deg as f32;
                    }
                    if let Some(raw_axis) = params.axis.as_deref() {
                        candidate.axis = ZebraAxis::parse(raw_axis).ok_or_else(|| {
                            CommandError::Refused(format!(
                                "unknown zebra `axis` `{raw_axis}` (expected `view`, `x`, `y`, or `z`)"
                            ))
                        })?;
                    }
                    candidate.enabled = params.enabled.unwrap_or(true);
                }

                candidate.validate().map_err(CommandError::Refused)?;
                ctx.session
                    .view_mut()
                    .set_zebra(candidate)
                    .map_err(CommandError::Refused)?;
                Ok(zebra_result(ctx.session.view().zebra()))
            },
        )
        .off_tile(),
        command::<CurvatureCombParams, CurvatureCombResult>(
            "view.curvature_comb",
            "Toggle or configure exact SurfaceEval 3D Curvature Comb viewport overlay",
            "Curvature",
            Group::Display,
            None,
            |ctx, params| {
                if params.entity.is_some() && params.entities.is_some() {
                    return Err(CommandError::Refused(
                        "specify either `entity` or `entities`, not both".to_owned(),
                    ));
                }

                let mut candidate = ctx.session.view().curvature_comb_config().clone();
                let all_none = params.enabled.is_none()
                    && params.metric.is_none()
                    && params.scale.is_none()
                    && params.samples.is_none()
                    && params.iso_curves.is_none()
                    && params.entity.is_none()
                    && params.entities.is_none();

                let explicit_entities = params.entity.is_some() || params.entities.is_some();

                if all_none {
                    candidate.enabled = !candidate.enabled;
                } else {
                    if let Some(raw_metric) = params.metric.as_deref() {
                        candidate.metric = CurvatureCombMetric::parse(raw_metric).ok_or_else(
                            || {
                                CommandError::Refused(format!(
                                    "unknown curvature comb `metric` `{raw_metric}` (expected `gaussian`, `mean`, `principal_max`, `principal_min`, or `edge`)"
                                ))
                            },
                        )?;
                    }
                    if let Some(scale) = params.scale {
                        candidate.scale = scale;
                    }
                    if let Some(samples) = params.samples {
                        candidate.samples = samples;
                    }
                    if let Some(iso_curves) = params.iso_curves {
                        candidate.iso_curves = iso_curves;
                    }
                    if let Some(entity) = params.entity {
                        let trimmed = entity.trim();
                        if trimmed.is_empty() {
                            return Err(CommandError::Refused(
                                "curvature comb `entity` must not be empty".to_owned(),
                            ));
                        }
                        candidate.entities = vec![trimmed.to_owned()];
                    } else if let Some(entities) = params.entities {
                        candidate.entities = entities;
                    }
                    candidate.enabled = params.enabled.unwrap_or(true);
                }

                candidate.validate().map_err(CommandError::Refused)?;

                if candidate.enabled {
                    let overlay = ctx
                        .session
                        .evaluate_curvature_comb_for(&candidate, true)?;
                    let result = CurvatureCombResult {
                        enabled: true,
                        metric: candidate.metric.as_str().to_owned(),
                        scale: candidate.scale,
                        samples: candidate.samples,
                        iso_curves: candidate.iso_curves,
                        entities: candidate.entities.clone(),
                        strand_count: overlay.strands.len(),
                        quill_count: overlay.quill_count,
                        non_zero_quill_count: overlay.non_zero_quill_count,
                        skipped_singularities: overlay.skipped_singularities,
                        min_curvature: overlay.min_curvature,
                        max_curvature: overlay.max_curvature,
                    };
                    ctx.session
                        .view_mut()
                        .set_curvature_comb(candidate, Some(Arc::new(overlay)));
                    Ok(result)
                } else {
                    if explicit_entities && !candidate.entities.is_empty() {
                        let placed = ctx
                            .session
                            .visible_placements()
                            .map_err(CommandError::Refused)?;
                        for raw in &candidate.entities {
                            let id = raw.trim();
                            if id.is_empty() || !placed.iter().any(|pb| pb.feature.id == id) {
                                return Err(CommandError::Refused(format!(
                                    "curvature comb entity `{id}` is not an active visible body"
                                )));
                            }
                        }
                    }
                    let result = CurvatureCombResult {
                        enabled: false,
                        metric: candidate.metric.as_str().to_owned(),
                        scale: candidate.scale,
                        samples: candidate.samples,
                        iso_curves: candidate.iso_curves,
                        entities: candidate.entities.clone(),
                        strand_count: 0,
                        quill_count: 0,
                        non_zero_quill_count: 0,
                        skipped_singularities: 0,
                        min_curvature: 0.0,
                        max_curvature: 0.0,
                    };
                    ctx.session.view_mut().set_curvature_comb(candidate, None);
                    Ok(result)
                }
            },
        )
        .off_tile(),
    ]);
}
