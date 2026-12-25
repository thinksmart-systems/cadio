//! Workshop drawing polish types: orthographic break views and associative BOM callout balloons.
//!
//! These pure-data types extend `cadio_model::drawing` with backward-compatible (`#[serde(default)]`)
//! break-view interval declarations and BOM balloon validation helpers.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::drawing::DrawingError;

/// Axis shortened by an orthographic break interval.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum BreakOrientation {
    /// Shortens horizontal span along the view's `x` axis with vertical break lines.
    #[default]
    Horizontal,
    /// Shortens vertical span along the view's `y` axis with horizontal break lines.
    Vertical,
}

impl BreakOrientation {
    /// Canonical snake_case word used in commands and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}

/// Visual break-line stroke style drawn at both sides of a collapsed break gap.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum BreakStyle {
    /// ISO 128 long-break polyline with a central triangular jog.
    #[default]
    Zigzag,
    /// Tubular / cylindrical shaft S-curve break strokes.
    SCurve,
}

impl BreakStyle {
    /// Canonical snake_case word used in commands and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zigzag => "zigzag",
            Self::SCurve => "s_curve",
        }
    }
}

/// One span removed from an orthographic view along a principal axis.
///
/// The span `(start_mm, end_mm)` is stated in unshortened view millimetres and collapsed down to
/// `gap_mm` (`0 < gap_mm < end_mm - start_mm`), shifting downstream coordinates by
/// `-((end_mm - start_mm) - gap_mm)`.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq)]
pub struct BreakInterval {
    /// Axis shortened by this interval (`Horizontal` shortens `x`, `Vertical` shortens `y`).
    #[serde(default)]
    pub orientation: BreakOrientation,
    /// Lower bound of the removed span in unshortened view millimetres.
    pub start_mm: f64,
    /// Upper bound of the removed span in unshortened view millimetres.
    pub end_mm: f64,
    /// Residual paper gap between the left/right or bottom/top break strokes, in view millimetres.
    pub gap_mm: f64,
    /// Break-line style drawn along both sides of the gap.
    #[serde(default)]
    pub style: BreakStyle,
}

impl BreakInterval {
    /// Construct a horizontal break interval shortening the view's `x` span.
    pub const fn horizontal(start_mm: f64, end_mm: f64, gap_mm: f64, style: BreakStyle) -> Self {
        Self {
            orientation: BreakOrientation::Horizontal,
            start_mm,
            end_mm,
            gap_mm,
            style,
        }
    }

    /// Construct a vertical break interval shortening the view's `y` span.
    pub const fn vertical(start_mm: f64, end_mm: f64, gap_mm: f64, style: BreakStyle) -> Self {
        Self {
            orientation: BreakOrientation::Vertical,
            start_mm,
            end_mm,
            gap_mm,
            style,
        }
    }

    /// The coordinate shortening applied to points past `end_mm`: `(end_mm - start_mm) - gap_mm`.
    pub fn shortening_mm(self) -> f64 {
        (self.end_mm - self.start_mm) - self.gap_mm
    }

    /// Validate numeric bounds for a single break interval.
    pub fn validate(&self, view: &str) -> Result<(), DrawingError> {
        if !self.start_mm.is_finite() || !self.end_mm.is_finite() || !self.gap_mm.is_finite() {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: "break interval bounds and gap must be finite".to_owned(),
            });
        }
        if self.start_mm >= self.end_mm {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!(
                    "break start_mm ({}) must be strictly less than end_mm ({})",
                    self.start_mm, self.end_mm
                ),
            });
        }
        if self.gap_mm <= 0.0 {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!("break gap_mm ({}) must be greater than zero", self.gap_mm),
            });
        }
        let span = self.end_mm - self.start_mm;
        if self.gap_mm >= span {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!(
                    "break gap_mm ({}) must be strictly less than removed span ({span})",
                    self.gap_mm
                ),
            });
        }
        Ok(())
    }
}

/// Named grouping of break intervals along one orthographic orientation.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)]
pub struct BreakViewSpec {
    pub orientation: BreakOrientation,
    pub intervals: Vec<BreakInterval>,
}

impl BreakViewSpec {
    /// Construct a break specification aligning every interval to `orientation`.
    pub fn new(
        orientation: BreakOrientation,
        intervals: impl IntoIterator<Item = BreakInterval>,
    ) -> Self {
        let intervals = intervals
            .into_iter()
            .map(|mut interval| {
                interval.orientation = orientation;
                interval
            })
            .collect();
        Self {
            orientation,
            intervals,
        }
    }

    /// Validate all intervals in this break specification.
    pub fn validate(&self, view: &str) -> Result<(), DrawingError> {
        for interval in &self.intervals {
            if interval.orientation != self.orientation {
                return Err(DrawingError::InvalidBreak {
                    view: view.to_owned(),
                    reason: format!(
                        "break interval orientation `{}` does not match spec orientation `{}`",
                        interval.orientation.as_str(),
                        self.orientation.as_str()
                    ),
                });
            }
        }
        validate_break_intervals(view, &self.intervals)
    }
}

/// Validate a sequence of orthographic break intervals: every interval must have
/// `start_mm < end_mm`, `0 < gap_mm < end_mm - start_mm`, and intervals of each orientation must
/// appear in strictly increasing, non-overlapping order.
pub fn validate_break_intervals(view: &str, breaks: &[BreakInterval]) -> Result<(), DrawingError> {
    let mut prev_horizontal: Option<BreakInterval> = None;
    let mut prev_vertical: Option<BreakInterval> = None;

    for interval in breaks {
        interval.validate(view)?;
        let prev = match interval.orientation {
            BreakOrientation::Horizontal => &mut prev_horizontal,
            BreakOrientation::Vertical => &mut prev_vertical,
        };
        if let Some(previous) = *prev {
            if interval.start_mm < previous.start_mm {
                return Err(DrawingError::InvalidBreak {
                    view: view.to_owned(),
                    reason: format!(
                        "{} break intervals must be sorted by start_mm ({} follows {})",
                        interval.orientation.as_str(),
                        interval.start_mm,
                        previous.start_mm
                    ),
                });
            }
            if interval.start_mm <= previous.end_mm + 1e-9 {
                return Err(DrawingError::InvalidBreak {
                    view: view.to_owned(),
                    reason: format!(
                        "overlapping {} break intervals [{}, {}] and [{}, {}]",
                        interval.orientation.as_str(),
                        previous.start_mm,
                        previous.end_mm,
                        interval.start_mm,
                        interval.end_mm
                    ),
                });
            }
        }
        *prev = Some(*interval);
    }
    Ok(())
}

/// Insert `interval` into an existing slice of breaks in canonical sorted order, refusing
/// invalid bounds or any overlap with an existing break of the same orientation.
pub fn insert_break_interval(
    view: &str,
    existing: &[BreakInterval],
    interval: BreakInterval,
) -> Result<Vec<BreakInterval>, DrawingError> {
    interval.validate(view)?;
    for current in existing {
        if current.orientation == interval.orientation
            && !(interval.end_mm + 1e-9 < current.start_mm
                || current.end_mm + 1e-9 < interval.start_mm)
        {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!(
                    "overlapping {} break intervals [{}, {}] and [{}, {}]",
                    interval.orientation.as_str(),
                    current.start_mm,
                    current.end_mm,
                    interval.start_mm,
                    interval.end_mm
                ),
            });
        }
    }
    let mut next = existing.to_vec();
    next.push(interval);
    next.sort_by(|a, b| {
        a.orientation
            .cmp(&b.orientation)
            .then_with(|| a.start_mm.total_cmp(&b.start_mm))
            .then_with(|| a.end_mm.total_cmp(&b.end_mm))
    });
    validate_break_intervals(view, &next)?;
    Ok(next)
}

/// Validate fields of an [`crate::drawing::AnnotationGeometry::BomBalloon`].
pub(crate) fn validate_bom_balloon(
    anchor_mm: [f64; 2],
    center_mm: [f64; 2],
    radius_mm: f64,
    item_number: u32,
    occurrence_id: &str,
    definition_id: &str,
) -> Result<(), DrawingError> {
    if !anchor_mm.iter().all(|v| v.is_finite()) {
        return Err(DrawingError::NonFinite {
            what: "BOM balloon anchor",
        });
    }
    if !center_mm.iter().all(|v| v.is_finite()) {
        return Err(DrawingError::NonFinite {
            what: "BOM balloon center",
        });
    }
    if !radius_mm.is_finite() || radius_mm <= 0.0 {
        return Err(DrawingError::NotPositive {
            what: "BOM balloon radius",
        });
    }
    if item_number == 0 {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "BOM balloon item_number must be >= 1".to_owned(),
        });
    }
    if occurrence_id.trim().is_empty() {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "BOM balloon occurrence_id cannot be empty".to_owned(),
        });
    }
    if definition_id.trim().is_empty() {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "BOM balloon definition_id cannot be empty".to_owned(),
        });
    }
    Ok(())
}
