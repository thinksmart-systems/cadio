//! Semantic topology selector AST for deterministic B-Rep face and edge queries.
//!
//! Selectors are pure, serializable values shared across `cadio-model` command records,
//! `cadio-kernel` exact B-Rep evaluation, `cadio-design` fluent DSL builders, and
//! `cadio-app` modeling commands (`doc.fillet`, `doc.chamfer`, `doc.shell`, `doc.draft`).

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use crate::geometry::Axis;

/// Analytic or free-form carrier surface kind filter for [`FaceSelector::SurfaceKind`].
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKindFilter {
    Plane,
    Cylinder,
    Cone,
    Sphere,
    Torus,
    Nurbs,
}

impl SurfaceKindFilter {
    /// Canonical lowercase identifier used in diagnostics and DSL lifting.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plane => "plane",
            Self::Cylinder => "cylinder",
            Self::Cone => "cone",
            Self::Sphere => "sphere",
            Self::Torus => "torus",
            Self::Nurbs => "nurbs",
        }
    }
}

impl fmt::Display for SurfaceKindFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Composable semantic predicate over a body's faces.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FaceSelector {
    /// Every face on the body.
    All,
    /// Planar faces whose outward normal aligns with `+Z`.
    Top,
    /// Planar faces whose outward normal aligns with `-Z`.
    Bottom,
    /// Planar faces whose outward normal aligns with `-Y`.
    Front,
    /// Planar faces whose outward normal aligns with `+Y`.
    Back,
    /// Planar faces whose outward normal aligns with `-X`.
    Left,
    /// Planar faces whose outward normal aligns with `+X`.
    Right,
    /// Lateral faces whose outward normal is perpendicular to `Z` (neither top nor bottom).
    Sides,
    /// Faces whose centroid (or extreme point) attains the maximum coordinate along `axis`.
    MaxAxis { axis: Axis },
    /// Faces whose centroid (or extreme point) attains the minimum coordinate along `axis`.
    MinAxis { axis: Axis },
    /// Faces whose representative coordinate along `axis` is strictly greater than `value`.
    CoordGt { axis: Axis, value: f64 },
    /// Faces whose representative coordinate along `axis` is strictly less than `value`.
    CoordLt { axis: Axis, value: f64 },
    /// Faces carried by the named analytic or free-form surface kind.
    SurfaceKind { surface: SurfaceKindFilter },
    /// Inward-facing cylindrical faces (material outside the cylinder, e.g. a drilled bore).
    Bore,
    /// Outward-facing cylindrical faces (material inside the cylinder, e.g. a boss or pin).
    Boss,
    /// Surviving faces descended from the named feature in the `TopologyJournal`.
    CreatedBy { feature: String },
    /// Logical conjunction of all child selectors.
    And { selectors: Vec<FaceSelector> },
    /// Logical disjunction of any child selector.
    Or { selectors: Vec<FaceSelector> },
    /// Logical negation of the inner selector.
    Not { selector: Box<FaceSelector> },
}

impl FaceSelector {
    /// Construct a conjunction of two face selectors, flattening nested `And` nodes.
    pub fn and(self, other: FaceSelector) -> FaceSelector {
        let mut selectors = match self {
            FaceSelector::And { selectors } => selectors,
            single => vec![single],
        };
        match other {
            FaceSelector::And { selectors: more } => selectors.extend(more),
            single => selectors.push(single),
        }
        FaceSelector::And { selectors }
    }

    /// Construct a disjunction of two face selectors, flattening nested `Or` nodes.
    pub fn or(self, other: FaceSelector) -> FaceSelector {
        let mut selectors = match self {
            FaceSelector::Or { selectors } => selectors,
            single => vec![single],
        };
        match other {
            FaceSelector::Or { selectors: more } => selectors.extend(more),
            single => selectors.push(single),
        }
        FaceSelector::Or { selectors }
    }

    /// Negate this face selector.
    pub fn negated(self) -> FaceSelector {
        FaceSelector::Not {
            selector: Box::new(self),
        }
    }

    /// Validate that all numeric parameters are finite and feature IDs are non-empty.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::All
            | Self::Top
            | Self::Bottom
            | Self::Front
            | Self::Back
            | Self::Left
            | Self::Right
            | Self::Sides
            | Self::MaxAxis { .. }
            | Self::MinAxis { .. }
            | Self::SurfaceKind { .. }
            | Self::Bore
            | Self::Boss => Ok(()),
            Self::CoordGt { value, .. } | Self::CoordLt { value, .. } => {
                if !value.is_finite() {
                    return Err("face selector coordinate threshold must be finite".to_owned());
                }
                Ok(())
            }
            Self::CreatedBy { feature } => {
                if feature.trim().is_empty() {
                    return Err(
                        "`created_by` face selector requires a non-empty feature id".to_owned()
                    );
                }
                Ok(())
            }
            Self::And { selectors } | Self::Or { selectors } => {
                if selectors.is_empty() {
                    return Err(
                        "composite face selector requires at least one child selector".to_owned(),
                    );
                }
                for child in selectors {
                    child.validate()?;
                }
                Ok(())
            }
            Self::Not { selector } => selector.validate(),
        }
    }
}

impl fmt::Display for FaceSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => f.write_str("faces.all"),
            Self::Top => f.write_str("faces.top"),
            Self::Bottom => f.write_str("faces.bottom"),
            Self::Front => f.write_str("faces.front"),
            Self::Back => f.write_str("faces.back"),
            Self::Left => f.write_str("faces.left"),
            Self::Right => f.write_str("faces.right"),
            Self::Sides => f.write_str("faces.sides"),
            Self::MaxAxis { axis } => write!(f, "faces.max({})", axis.name()),
            Self::MinAxis { axis } => write!(f, "faces.min({})", axis.name()),
            Self::CoordGt { axis, value } => write!(f, "faces.coord_gt({}, {value})", axis.name()),
            Self::CoordLt { axis, value } => write!(f, "faces.coord_lt({}, {value})", axis.name()),
            Self::SurfaceKind { surface } => write!(f, "faces.surface({surface})"),
            Self::Bore => f.write_str("faces.bore"),
            Self::Boss => f.write_str("faces.boss"),
            Self::CreatedBy { feature } => write!(f, "faces.created_by({feature:?})"),
            Self::And { selectors } => {
                f.write_str("(")?;
                for (idx, child) in selectors.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(" && ")?;
                    }
                    write!(f, "{child}")?;
                }
                f.write_str(")")
            }
            Self::Or { selectors } => {
                f.write_str("(")?;
                for (idx, child) in selectors.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(" || ")?;
                    }
                    write!(f, "{child}")?;
                }
                f.write_str(")")
            }
            Self::Not { selector } => write!(f, "!({selector})"),
        }
    }
}

/// Composable semantic predicate over a body's edges.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EdgeSelector {
    /// Every edge on the body.
    All,
    /// Straight edges parallel to the world `Z` axis.
    Vertical,
    /// Edges lying in a horizontal plane (tangent perpendicular to `Z`).
    Horizontal,
    /// Edges bordering a top (`+Z`) face.
    TopRim,
    /// Edges bordering a bottom (`-Z`) face.
    BottomRim,
    /// Outer perimeter edges on the exterior boundary loop of horizontal cap faces (excluding internal hole loops).
    OuterRim,
    /// Manifold edges whose adjacent faces meet convexly (outward material dihedral < 180°).
    Convex,
    /// Manifold edges whose adjacent faces meet concavely (outward material dihedral > 180°).
    Concave,
    /// Manifold edges whose turning angle between adjacent outward face normals is at least `min_deg` degrees.
    Sharp { min_deg: f64 },
    /// Manifold intersection seam edges shared between a face descended from `feature` and a face from another feature.
    SeamOf { feature: String },
    /// Edges incident to at least one face matching `faces`.
    OnFaces { faces: Box<FaceSelector> },
    /// Manifold edges shared between a face matching `a` and a distinct face matching `b`.
    Between {
        a: Box<FaceSelector>,
        b: Box<FaceSelector>,
    },
    /// Logical conjunction of all child selectors.
    And { selectors: Vec<EdgeSelector> },
    /// Logical disjunction of any child selector.
    Or { selectors: Vec<EdgeSelector> },
    /// Logical negation of the inner selector.
    Not { selector: Box<EdgeSelector> },
}

impl EdgeSelector {
    /// Construct a conjunction of two edge selectors, flattening nested `And` nodes.
    pub fn and(self, other: EdgeSelector) -> EdgeSelector {
        let mut selectors = match self {
            EdgeSelector::And { selectors } => selectors,
            single => vec![single],
        };
        match other {
            EdgeSelector::And { selectors: more } => selectors.extend(more),
            single => selectors.push(single),
        }
        EdgeSelector::And { selectors }
    }

    /// Construct a disjunction of two edge selectors, flattening nested `Or` nodes.
    pub fn or(self, other: EdgeSelector) -> EdgeSelector {
        let mut selectors = match self {
            EdgeSelector::Or { selectors } => selectors,
            single => vec![single],
        };
        match other {
            EdgeSelector::Or { selectors: more } => selectors.extend(more),
            single => selectors.push(single),
        }
        EdgeSelector::Or { selectors }
    }

    /// Negate this edge selector.
    pub fn negated(self) -> EdgeSelector {
        EdgeSelector::Not {
            selector: Box::new(self),
        }
    }

    /// Validate that all numeric parameters are finite/in-range and feature IDs are non-empty.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::All
            | Self::Vertical
            | Self::Horizontal
            | Self::TopRim
            | Self::BottomRim
            | Self::OuterRim
            | Self::Convex
            | Self::Concave => Ok(()),
            Self::Sharp { min_deg } => {
                if !min_deg.is_finite() || *min_deg < 0.0 || *min_deg > 180.0 {
                    return Err(format!(
                        "`sharp` edge selector `min_deg` is {min_deg}; must be finite in [0, 180]"
                    ));
                }
                Ok(())
            }
            Self::SeamOf { feature } => {
                if feature.trim().is_empty() {
                    return Err(
                        "`seam_of` edge selector requires a non-empty feature id".to_owned()
                    );
                }
                Ok(())
            }
            Self::OnFaces { faces } => faces.validate(),
            Self::Between { a, b } => {
                a.validate()?;
                b.validate()
            }
            Self::And { selectors } | Self::Or { selectors } => {
                if selectors.is_empty() {
                    return Err(
                        "composite edge selector requires at least one child selector".to_owned(),
                    );
                }
                for child in selectors {
                    child.validate()?;
                }
                Ok(())
            }
            Self::Not { selector } => selector.validate(),
        }
    }
}

impl fmt::Display for EdgeSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => f.write_str("edges.all"),
            Self::Vertical => f.write_str("edges.vertical"),
            Self::Horizontal => f.write_str("edges.horizontal"),
            Self::TopRim => f.write_str("edges.top_rim"),
            Self::BottomRim => f.write_str("edges.bottom_rim"),
            Self::OuterRim => f.write_str("edges.outer_rim"),
            Self::Convex => f.write_str("edges.convex"),
            Self::Concave => f.write_str("edges.concave"),
            Self::Sharp { min_deg } => write!(f, "edges.sharp({min_deg})"),
            Self::SeamOf { feature } => write!(f, "edges.seam_of({feature:?})"),
            Self::OnFaces { faces } => write!(f, "edges.on_faces({faces})"),
            Self::Between { a, b } => write!(f, "edges.between({a}, {b})"),
            Self::And { selectors } => {
                f.write_str("(")?;
                for (idx, child) in selectors.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(" && ")?;
                    }
                    write!(f, "{child}")?;
                }
                f.write_str(")")
            }
            Self::Or { selectors } => {
                f.write_str("(")?;
                for (idx, child) in selectors.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(" || ")?;
                    }
                    write!(f, "{child}")?;
                }
                f.write_str(")")
            }
            Self::Not { selector } => write!(f, "!({selector})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, DocumentId, Record, Unit};

    #[test]
    fn face_selector_json_round_trip_and_schema() {
        let sel = FaceSelector::Top
            .or(FaceSelector::CreatedBy {
                feature: "bore".to_owned(),
            })
            .and(FaceSelector::CoordGt {
                axis: Axis::Z,
                value: 2.5,
            })
            .and(FaceSelector::SurfaceKind {
                surface: SurfaceKindFilter::Cylinder,
            })
            .and(FaceSelector::Bore.negated());

        sel.validate().expect("valid selector");
        let json = serde_json::to_string(&sel).expect("serialize");
        let back: FaceSelector = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, sel);

        let schema = schemars::schema_for!(FaceSelector);
        let schema_json = serde_json::to_string(&schema).expect("schema json");
        assert!(schema_json.contains("FaceSelector"));
    }

    #[test]
    fn edge_selector_json_round_trip_and_document_v2_record() {
        let sel = EdgeSelector::Vertical
            .and(EdgeSelector::Convex)
            .or(EdgeSelector::SeamOf {
                feature: "bore".to_owned(),
            })
            .and(EdgeSelector::Sharp { min_deg: 45.0 })
            .and(EdgeSelector::Between {
                a: Box::new(FaceSelector::Top),
                b: Box::new(FaceSelector::Sides),
            });

        sel.validate().expect("valid selector");
        let json = serde_json::to_string(&sel).expect("serialize");
        let back: EdgeSelector = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, sel);

        let schema = schemars::schema_for!(EdgeSelector);
        let schema_json = serde_json::to_string(&schema).expect("schema json");
        assert!(schema_json.contains("EdgeSelector"));

        // Verify `# cadio-document 2` record serialization round-trip.
        let mut doc = Document::new(
            DocumentId::new("selector-roundtrip").expect("doc id"),
            "Selector Roundtrip",
            Unit::Millimetre,
        );
        let params = crate::commands::FilletParams {
            id: "plate/body".to_owned(),
            radius: 2.0,
            selector: Some(sel.clone()),
            ..Default::default()
        };
        doc.push(Record::new(
            "plate/round",
            crate::commands::FILLET,
            serde_json::to_value(&params).expect("params value"),
        ));
        let text = doc.to_text();
        assert!(text.starts_with("# cadio-document 2"));
        let parsed = Document::parse(&text).expect("parse document v2");
        assert_eq!(parsed.program.len(), 1);
        let decoded: crate::commands::FilletParams =
            serde_json::from_value(parsed.program[0].params.clone()).expect("decode params");
        assert_eq!(decoded.selector, Some(sel));
    }

    #[test]
    fn selector_validation_rejects_non_finite_and_empty_feature() {
        assert!(
            FaceSelector::CoordGt {
                axis: Axis::X,
                value: f64::NAN
            }
            .validate()
            .is_err()
        );
        assert!(
            FaceSelector::CreatedBy {
                feature: "   ".to_owned()
            }
            .validate()
            .is_err()
        );
        assert!(EdgeSelector::Sharp { min_deg: -1.0 }.validate().is_err());
        assert!(EdgeSelector::Sharp { min_deg: 181.0 }.validate().is_err());
        assert!(
            EdgeSelector::SeamOf {
                feature: String::new()
            }
            .validate()
            .is_err()
        );
    }
}
