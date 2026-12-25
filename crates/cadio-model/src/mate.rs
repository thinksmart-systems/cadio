//! Parametric assembly mates and deterministic closed-form tree solver.
//!
//! Mates bind a child occurrence's [`TopologyAnchor`] frame to a parent occurrence's
//! [`TopologyAnchor`] frame without mutating any definition geometry. [`solve_mate_tree`]
//! traverses the mate forest topologically from root occurrences and computes each child's
//! [`OccurrencePlacement`] in closed form using Cadio's `spin (Z) -> tilt (X) -> roll (Y)`
//! Euler convention.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::geometry::Vector3;
use crate::occurrence::OccurrencePlacement;

/// A semantic coordinate frame on an occurrence's topology.
///
/// `origin`, `normal`, and `ref_axis` are stated in the owning occurrence's local part
/// coordinates. `normal` acts as the anchor frame's primary Z axis and `ref_axis` is
/// orthonormalized against `normal` to form the X axis of a right-handed frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopologyAnchor {
    /// Owning occurrence identity.
    pub entity: String,
    /// Anchor origin in occurrence-local coordinates.
    pub origin: [f64; 3],
    /// Primary normal / joint axis direction in occurrence-local coordinates.
    pub normal: [f64; 3],
    /// Reference in-plane axis in occurrence-local coordinates.
    pub ref_axis: [f64; 3],
    /// Human-readable topology selector or semantic label.
    #[serde(default)]
    pub label: String,
}

impl TopologyAnchor {
    /// Construct a topology anchor from local frame vectors.
    pub fn new(
        entity: impl Into<String>,
        origin: [f64; 3],
        normal: [f64; 3],
        ref_axis: [f64; 3],
        label: impl Into<String>,
    ) -> Self {
        Self {
            entity: entity.into(),
            origin,
            normal,
            ref_axis,
            label: label.into(),
        }
    }

    /// Validate that the anchor names an entity, has finite coordinates, and spans a
    /// non-degenerate frame.
    pub fn validate(&self) -> Result<(), MateError> {
        if self.entity.trim().is_empty() {
            return Err(MateError::InvalidAnchor {
                reason: "topology anchor entity cannot be empty".to_owned(),
            });
        }
        for v in self
            .origin
            .iter()
            .chain(self.normal.iter())
            .chain(self.ref_axis.iter())
        {
            if !v.is_finite() {
                return Err(MateError::NonFinite);
            }
        }
        let normal = Vector3::new(self.normal[0], self.normal[1], self.normal[2]);
        if normal.length() <= 1e-12 {
            return Err(MateError::InvalidAnchor {
                reason: format!(
                    "topology anchor on `{}` has a zero-length normal",
                    self.entity
                ),
            });
        }
        let ref_axis = Vector3::new(self.ref_axis[0], self.ref_axis[1], self.ref_axis[2]);
        if ref_axis.length() <= 1e-12 {
            return Err(MateError::InvalidAnchor {
                reason: format!(
                    "topology anchor on `{}` has a zero-length ref_axis",
                    self.entity
                ),
            });
        }
        Ok(())
    }

    fn local_frame(&self) -> Result<RigidTransform, MateError> {
        self.validate()?;
        let n = Vector3::new(self.normal[0], self.normal[1], self.normal[2])
            .normalized()
            .ok_or_else(|| MateError::InvalidAnchor {
                reason: format!(
                    "topology anchor on `{}` has a zero-length normal",
                    self.entity
                ),
            })?;
        let raw_ref = Vector3::new(self.ref_axis[0], self.ref_axis[1], self.ref_axis[2]);
        let projected = raw_ref - n * raw_ref.dot(n);
        let u = projected.normalized().unwrap_or_else(|| {
            let helper = if n.x.abs() < 0.9 {
                Vector3::new(1.0, 0.0, 0.0)
            } else {
                Vector3::new(0.0, 1.0, 0.0)
            };
            n.cross(helper).normalized().unwrap_or(helper)
        });
        let v = n.cross(u);
        Ok(RigidTransform {
            rot: [[u.x, v.x, n.x], [u.y, v.y, n.y], [u.z, v.z, n.z]],
            trans: self.origin,
        })
    }
}

/// The geometric constraint kind between parent and child topology anchors.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MateKind {
    /// Align anchor origins and normals coincidently.
    Coincident,
    /// Align anchor axes coaxially (cylindrical DOF).
    Concentric,
    /// Align anchor normals parallel.
    Parallel,
    /// Orient anchor normals perpendicular.
    Perpendicular,
    /// Offset child anchor along parent normal by `value`.
    Distance { value: f64 },
    /// Tilt child anchor normal relative to parent normal by `degrees`.
    Angle { degrees: f64 },
    /// Rigidly attach child anchor to parent anchor with local offset and Z-X-Y angles.
    Fastened {
        #[serde(default)]
        offset: [f64; 3],
        #[serde(default)]
        angles: [f64; 3],
    },
    /// Coaxial joint rotating child about the shared normal by `angle` degrees.
    Revolute {
        #[serde(default)]
        angle: f64,
    },
    /// Coaxial joint translating child along the shared normal by `offset`.
    Slider {
        #[serde(default)]
        offset: f64,
    },
    /// Undriven coaxial revolute (pin/hinge) joint whose rotation angle is solved by the
    /// kinematic solver.
    FreeRevolute,
    /// Undriven coaxial prismatic (slider) joint whose axial offset is solved by the
    /// kinematic solver.
    FreeSlider,
    /// Rotational gear ratio coupling between parent and child anchor axes.
    Gear {
        ratio: f64,
        #[serde(default)]
        reverse: bool,
    },
    /// Linear rack translation coupled to pinion rotation (`delta_d = s * pitch_radius * delta_theta`).
    RackAndPinion {
        pitch_radius: f64,
        #[serde(default)]
        reverse: bool,
    },
    /// Planar cam profile contact maintaining signed follower clearance equal to `follower_radius`.
    CamFollower {
        profile: crate::mate_advanced::CamProfile,
        follower_radius: f64,
        #[serde(default = "crate::mate_advanced::default_contact_sense")]
        contact_sense: f64,
    },
    /// Inequality axial distance stop `min <= (p_b - p_a) . n_a <= max`.
    LimitDistance { min: f64, max: f64 },
    /// Inequality angular stop `min_deg <= theta(a, b) <= max_deg` about shared anchor normal.
    LimitAngle { min_deg: f64, max_deg: f64 },
}

/// Shadow wire enum using empty struct variants so `deny_unknown_fields` rejects extra keys
/// on unit variants such as `{"kind": "coincident", "value": 1.0}`.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum MateKindWire {
    Coincident {},
    Concentric {},
    Parallel {},
    Perpendicular {},
    Distance {
        value: f64,
    },
    Angle {
        degrees: f64,
    },
    Fastened {
        #[serde(default)]
        offset: [f64; 3],
        #[serde(default)]
        angles: [f64; 3],
    },
    Revolute {
        #[serde(default)]
        angle: f64,
    },
    Slider {
        #[serde(default)]
        offset: f64,
    },
    FreeRevolute {},
    FreeSlider {},
    Gear {
        ratio: f64,
        #[serde(default)]
        reverse: bool,
    },
    RackAndPinion {
        pitch_radius: f64,
        #[serde(default)]
        reverse: bool,
    },
    CamFollower {
        profile: crate::mate_advanced::CamProfile,
        follower_radius: f64,
        #[serde(default = "crate::mate_advanced::default_contact_sense")]
        contact_sense: f64,
    },
    LimitDistance {
        min: f64,
        max: f64,
    },
    LimitAngle {
        min_deg: f64,
        max_deg: f64,
    },
}

impl<'de> Deserialize<'de> for MateKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match MateKindWire::deserialize(deserializer)? {
            MateKindWire::Coincident {} => Ok(MateKind::Coincident),
            MateKindWire::Concentric {} => Ok(MateKind::Concentric),
            MateKindWire::Parallel {} => Ok(MateKind::Parallel),
            MateKindWire::Perpendicular {} => Ok(MateKind::Perpendicular),
            MateKindWire::Distance { value } => Ok(MateKind::Distance { value }),
            MateKindWire::Angle { degrees } => Ok(MateKind::Angle { degrees }),
            MateKindWire::Fastened { offset, angles } => Ok(MateKind::Fastened { offset, angles }),
            MateKindWire::Revolute { angle } => Ok(MateKind::Revolute { angle }),
            MateKindWire::Slider { offset } => Ok(MateKind::Slider { offset }),
            MateKindWire::FreeRevolute {} => Ok(MateKind::FreeRevolute),
            MateKindWire::FreeSlider {} => Ok(MateKind::FreeSlider),
            MateKindWire::Gear { ratio, reverse } => Ok(MateKind::Gear { ratio, reverse }),
            MateKindWire::RackAndPinion {
                pitch_radius,
                reverse,
            } => Ok(MateKind::RackAndPinion {
                pitch_radius,
                reverse,
            }),
            MateKindWire::CamFollower {
                profile,
                follower_radius,
                contact_sense,
            } => Ok(MateKind::CamFollower {
                profile,
                follower_radius,
                contact_sense,
            }),
            MateKindWire::LimitDistance { min, max } => Ok(MateKind::LimitDistance { min, max }),
            MateKindWire::LimitAngle { min_deg, max_deg } => {
                Ok(MateKind::LimitAngle { min_deg, max_deg })
            }
        }
    }
}

impl MateKind {
    /// Canonical snake_case name of this mate kind.
    pub fn name(&self) -> &'static str {
        match self {
            MateKind::Coincident => "coincident",
            MateKind::Concentric => "concentric",
            MateKind::Parallel => "parallel",
            MateKind::Perpendicular => "perpendicular",
            MateKind::Distance { .. } => "distance",
            MateKind::Angle { .. } => "angle",
            MateKind::Fastened { .. } => "fastened",
            MateKind::Revolute { .. } => "revolute",
            MateKind::Slider { .. } => "slider",
            MateKind::FreeRevolute => "free_revolute",
            MateKind::FreeSlider => "free_slider",
            MateKind::Gear { .. } => "gear",
            MateKind::RackAndPinion { .. } => "rack_and_pinion",
            MateKind::CamFollower { .. } => "cam_follower",
            MateKind::LimitDistance { .. } => "limit_distance",
            MateKind::LimitAngle { .. } => "limit_angle",
        }
    }

    /// Return `true` when this mate requires the coupled multi-loop active-set solver.
    pub fn is_coupled(&self) -> bool {
        matches!(
            self,
            MateKind::Gear { .. }
                | MateKind::RackAndPinion { .. }
                | MateKind::CamFollower { .. }
                | MateKind::LimitDistance { .. }
                | MateKind::LimitAngle { .. }
        )
    }

    /// Return `true` when this mate represents an undriven kinematic joint (`free_revolute`
    /// or `free_slider`) whose DOF is determined by closed-loop kinematic constraints.
    pub fn is_free(&self) -> bool {
        matches!(self, MateKind::FreeRevolute | MateKind::FreeSlider)
    }

    /// Return the scalar parameter of this mate kind if it is scalar-driven.
    pub fn scalar_value(&self) -> Option<f64> {
        match self {
            MateKind::Distance { value } => Some(*value),
            MateKind::Angle { degrees } => Some(*degrees),
            MateKind::Revolute { angle } => Some(*angle),
            MateKind::Slider { offset } => Some(*offset),
            MateKind::Coincident
            | MateKind::Concentric
            | MateKind::Parallel
            | MateKind::Perpendicular
            | MateKind::Fastened { .. }
            | MateKind::FreeRevolute
            | MateKind::FreeSlider
            | MateKind::Gear { .. }
            | MateKind::RackAndPinion { .. }
            | MateKind::CamFollower { .. }
            | MateKind::LimitDistance { .. }
            | MateKind::LimitAngle { .. } => None,
        }
    }

    /// Return a copy of this mate kind updated with `value`, or an error if non-scalar or
    /// non-finite.
    pub fn with_scalar_value(&self, value: f64) -> Result<Self, MateError> {
        if !value.is_finite() {
            return Err(MateError::NonFinite);
        }
        match self {
            MateKind::Distance { .. } => Ok(MateKind::Distance { value }),
            MateKind::Angle { .. } => Ok(MateKind::Angle { degrees: value }),
            MateKind::Revolute { .. } => Ok(MateKind::Revolute { angle: value }),
            MateKind::Slider { .. } => Ok(MateKind::Slider { offset: value }),
            other => Err(MateError::NonScalarKind {
                kind: other.name().to_owned(),
            }),
        }
    }

    /// Validate that all numeric fields in the mate kind are finite.
    pub fn validate(&self) -> Result<(), MateError> {
        match self {
            MateKind::Coincident
            | MateKind::Concentric
            | MateKind::Parallel
            | MateKind::Perpendicular
            | MateKind::FreeRevolute
            | MateKind::FreeSlider => Ok(()),
            MateKind::Distance { value } => {
                if value.is_finite() {
                    Ok(())
                } else {
                    Err(MateError::NonFinite)
                }
            }
            MateKind::Angle { degrees } => {
                if degrees.is_finite() {
                    Ok(())
                } else {
                    Err(MateError::NonFinite)
                }
            }
            MateKind::Fastened { offset, angles } => {
                if offset.iter().chain(angles.iter()).all(|v| v.is_finite()) {
                    Ok(())
                } else {
                    Err(MateError::NonFinite)
                }
            }
            MateKind::Revolute { angle } => {
                if angle.is_finite() {
                    Ok(())
                } else {
                    Err(MateError::NonFinite)
                }
            }
            MateKind::Slider { offset } => {
                if offset.is_finite() {
                    Ok(())
                } else {
                    Err(MateError::NonFinite)
                }
            }
            MateKind::Gear { .. }
            | MateKind::RackAndPinion { .. }
            | MateKind::CamFollower { .. }
            | MateKind::LimitDistance { .. }
            | MateKind::LimitAngle { .. } => {
                crate::mate_advanced::validate_advanced_mate_kind("", self)
            }
        }
    }
}

/// A directed assembly mate constraining `child` relative to `parent`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssemblyMate {
    /// Unique mate identifier.
    pub id: String,
    /// Anchor on the parent occurrence.
    pub parent: TopologyAnchor,
    /// Anchor on the child occurrence.
    pub child: TopologyAnchor,
    /// Constraint kind and parameters.
    pub kind: MateKind,
}

impl AssemblyMate {
    /// Validate the mate's identity, anchors, and numeric parameters.
    pub fn validate(&self) -> Result<(), MateError> {
        if self.id.trim().is_empty() {
            return Err(MateError::InvalidAnchor {
                reason: "mate id cannot be empty".to_owned(),
            });
        }
        self.parent.validate()?;
        self.child.validate()?;
        if self.kind.is_coupled() {
            crate::mate_advanced::validate_advanced_mate_kind(&self.id, &self.kind)?;
        } else {
            self.kind.validate()?;
        }
        if self.parent.entity == self.child.entity {
            return Err(MateError::Cycle {
                chain: vec![self.parent.entity.clone(), self.child.entity.clone()],
            });
        }
        Ok(())
    }
}

/// Remaining degrees of freedom described by a solved mate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "dof", rename_all = "snake_case")]
pub enum MateDofKind {
    /// Fully constrained rigid joint (0 DOF).
    Fixed,
    /// Single rotational degree of freedom about an axis in world coordinates.
    Revolute {
        axis_origin: [f64; 3],
        axis_dir: [f64; 3],
        angle: f64,
    },
    /// Single translational degree of freedom along an axis in world coordinates.
    Slider {
        axis_origin: [f64; 3],
        axis_dir: [f64; 3],
        offset: f64,
    },
    /// Planar motion constrained to the parent anchor's plane normal.
    Planar,
    /// Cylindrical motion along and about the shared axis.
    Cylindrical,
    /// Orientation constraint only (translation remains free).
    ParallelOrient,
}

/// Per-mate metadata emitted by [`solve_mate_tree`].
#[derive(Clone, Debug, PartialEq)]
pub struct SolvedMateInfo {
    /// Mate identifier.
    pub id: String,
    /// Parent occurrence entity.
    pub parent_entity: String,
    /// Child occurrence entity.
    pub child_entity: String,
    /// Mate kind.
    pub kind: MateKind,
    /// Remaining DOF descriptor in solved world space.
    pub dof: MateDofKind,
}

/// Complete deterministic result of [`solve_mate_tree`].
#[derive(Clone, Debug, PartialEq)]
pub struct SolvedMateTree {
    /// Final world placements for every occurrence in `base_placements`.
    pub placements: BTreeMap<String, OccurrencePlacement>,
    /// Solved mates in topological evaluation order.
    pub mates: Vec<SolvedMateInfo>,
    /// Root occurrence identities (unmated occurrences).
    pub roots: Vec<String>,
}

impl SolvedMateTree {
    /// Look up a solved occurrence placement by occurrence ID.
    pub fn placement(&self, occurrence: &str) -> Option<&OccurrencePlacement> {
        self.placements.get(occurrence)
    }

    /// Look up solved mate metadata by mate ID.
    pub fn mate(&self, id: &str) -> Option<&SolvedMateInfo> {
        self.mates.iter().find(|m| m.id == id)
    }
}

/// Errors returned by mate validation and [`solve_mate_tree`].
#[derive(Clone, Debug, PartialEq)]
pub enum MateError {
    /// A self-loop or directed cycle was detected in the mate graph.
    Cycle { chain: Vec<String> },
    /// An anchor is malformed or references an unknown occurrence.
    InvalidAnchor { reason: String },
    /// A coordinate or scalar parameter is NaN or infinite.
    NonFinite,
    /// Two mates share the same `id`.
    DuplicateMateId { id: String },
    /// No mate exists with the given `id`.
    UnknownMate { id: String },
    /// A child occurrence is targeted by more than one parent mate.
    MultipleParents {
        child: String,
        existing_parent: String,
        new_parent: String,
    },
    /// Attempted to set a scalar value on a non-scalar mate kind.
    NonScalarKind { kind: String },
    /// A closed kinematic loop has no real geometric solution (e.g. rod too short to reach).
    Unsolvable { reason: String },
    /// Conflicting or over-constrained mates cannot be satisfied simultaneously.
    OverConstrained { reason: String },
    /// A mate parameter violates its physical or domain bounds.
    InvalidParameter {
        mate: String,
        parameter: String,
        reason: String,
    },
}

impl fmt::Display for MateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MateError::Cycle { chain } => {
                write!(f, "mate cycle detected: {}", chain.join(" -> "))
            }
            MateError::InvalidAnchor { reason } => write!(f, "invalid mate anchor: {reason}"),
            MateError::NonFinite => {
                f.write_str("mate contains a non-finite coordinate or scalar value")
            }
            MateError::DuplicateMateId { id } => write!(f, "duplicate mate id `{id}`"),
            MateError::UnknownMate { id } => write!(f, "unknown mate `{id}`"),
            MateError::MultipleParents {
                child,
                existing_parent,
                new_parent,
            } => write!(
                f,
                "occurrence `{child}` already has parent `{existing_parent}` and cannot also be mated to `{new_parent}`"
            ),
            MateError::NonScalarKind { kind } => {
                write!(f, "mate kind `{kind}` does not accept a scalar value")
            }
            MateError::Unsolvable { reason } => {
                write!(f, "kinematic loop is unsolvable: {reason}")
            }
            MateError::OverConstrained { reason } => {
                write!(f, "assembly mates are over-constrained: {reason}")
            }
            MateError::InvalidParameter {
                mate,
                parameter,
                reason,
            } => {
                if mate.is_empty() {
                    write!(f, "invalid mate parameter `{parameter}`: {reason}")
                } else {
                    write!(
                        f,
                        "mate `{mate}` has invalid parameter `{parameter}`: {reason}"
                    )
                }
            }
        }
    }
}

impl std::error::Error for MateError {}

/// An anchor transformed into world coordinates by an occurrence placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldFrame {
    pub origin: [f64; 3],
    pub normal: [f64; 3],
    pub ref_axis: [f64; 3],
    pub binormal: [f64; 3],
}

/// Transform a local [`TopologyAnchor`] by an [`OccurrencePlacement`] into world space.
pub fn anchor_world_frame(
    anchor: &TopologyAnchor,
    placement: OccurrencePlacement,
) -> Result<WorldFrame, MateError> {
    if !placement.is_finite() {
        return Err(MateError::NonFinite);
    }
    let occ_tf = RigidTransform::from_placement(placement);
    let local_tf = anchor.local_frame()?;
    let world_tf = occ_tf.compose(local_tf);
    Ok(WorldFrame {
        origin: world_tf.trans,
        ref_axis: [world_tf.rot[0][0], world_tf.rot[1][0], world_tf.rot[2][0]],
        binormal: [world_tf.rot[0][1], world_tf.rot[1][1], world_tf.rot[2][1]],
        normal: [world_tf.rot[0][2], world_tf.rot[1][2], world_tf.rot[2][2]],
    })
}

/// Update a scalar mate's value by ID inside a slice of mates.
pub fn apply_mate_value(mates: &mut [AssemblyMate], id: &str, value: f64) -> Result<(), MateError> {
    let mate = mates
        .iter_mut()
        .find(|m| m.id == id)
        .ok_or_else(|| MateError::UnknownMate { id: id.to_owned() })?;
    mate.kind = mate.kind.with_scalar_value(value)?;
    Ok(())
}

/// Solve a directed forest of assembly mates in closed form from root occurrences to leaves.
///
/// Root occurrences keep their placements from `base_placements`. Every mated child
/// occurrence has its [`OccurrencePlacement`] computed deterministically from its parent's
/// solved world frame and the mate's alignment rules. Refuses cycles, self-mates, missing
/// occurrences, duplicate mate IDs, multiple parents on one child, and non-finite inputs
/// before returning any placements.
pub fn solve_mate_tree(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<SolvedMateTree, MateError> {
    for placement in base_placements.values() {
        if !placement.is_finite() {
            return Err(MateError::NonFinite);
        }
    }

    let mut seen_ids = BTreeSet::new();
    for mate in mates {
        if !seen_ids.insert(mate.id.clone()) {
            return Err(MateError::DuplicateMateId {
                id: mate.id.clone(),
            });
        }
        mate.validate()?;
        if !base_placements.contains_key(&mate.parent.entity) {
            return Err(MateError::InvalidAnchor {
                reason: format!("unknown parent occurrence `{}`", mate.parent.entity),
            });
        }
        if !base_placements.contains_key(&mate.child.entity) {
            return Err(MateError::InvalidAnchor {
                reason: format!("unknown child occurrence `{}`", mate.child.entity),
            });
        }
    }

    detect_cycles(base_placements, mates)?;

    let mut child_to_parent: BTreeMap<String, String> = BTreeMap::new();
    let mut children_by_parent: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, mate) in mates.iter().enumerate() {
        if let Some(existing_parent) = child_to_parent.get(&mate.child.entity) {
            return Err(MateError::MultipleParents {
                child: mate.child.entity.clone(),
                existing_parent: existing_parent.clone(),
                new_parent: mate.parent.entity.clone(),
            });
        }
        child_to_parent.insert(mate.child.entity.clone(), mate.parent.entity.clone());
        children_by_parent
            .entry(mate.parent.entity.clone())
            .or_default()
            .push(idx);
    }

    let mut placements = base_placements.clone();
    let mut roots = Vec::new();
    let mut queue = VecDeque::new();
    for occ in base_placements.keys() {
        if !child_to_parent.contains_key(occ) {
            roots.push(occ.clone());
            queue.push_back(occ.clone());
        }
    }

    let mut solved_mates = Vec::with_capacity(mates.len());
    while let Some(parent_id) = queue.pop_front() {
        if let Some(edge_indices) = children_by_parent.get(&parent_id) {
            let parent_placement = placements[&parent_id];
            for &idx in edge_indices {
                let mate = &mates[idx];
                let child_base = base_placements[&mate.child.entity];
                let (child_placement, dof) = solve_single_mate(parent_placement, child_base, mate)?;
                placements.insert(mate.child.entity.clone(), child_placement);
                solved_mates.push(SolvedMateInfo {
                    id: mate.id.clone(),
                    parent_entity: mate.parent.entity.clone(),
                    child_entity: mate.child.entity.clone(),
                    kind: mate.kind.clone(),
                    dof,
                });
                queue.push_back(mate.child.entity.clone());
            }
        }
    }

    Ok(SolvedMateTree {
        placements,
        mates: solved_mates,
        roots,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Unvisited,
    Visiting,
    Visited,
}

fn detect_cycles(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<(), MateError> {
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for mate in mates {
        adj.entry(mate.parent.entity.as_str())
            .or_default()
            .push(mate.child.entity.as_str());
    }
    let mut state: BTreeMap<&str, VisitState> = base_placements
        .keys()
        .map(|k| (k.as_str(), VisitState::Unvisited))
        .collect();
    let mut stack: Vec<&str> = Vec::new();

    for key in base_placements.keys() {
        if state[key.as_str()] == VisitState::Unvisited {
            dfs_cycle(key.as_str(), &adj, &mut state, &mut stack)?;
        }
    }
    Ok(())
}

fn dfs_cycle<'a>(
    node: &'a str,
    adj: &BTreeMap<&'a str, Vec<&'a str>>,
    state: &mut BTreeMap<&'a str, VisitState>,
    stack: &mut Vec<&'a str>,
) -> Result<(), MateError> {
    state.insert(node, VisitState::Visiting);
    stack.push(node);
    if let Some(neighbors) = adj.get(node) {
        for &next in neighbors {
            match state.get(next).copied().unwrap_or(VisitState::Unvisited) {
                VisitState::Visiting => {
                    let start = stack.iter().position(|&n| n == next).unwrap_or(0);
                    let mut chain: Vec<String> =
                        stack[start..].iter().map(|s| (*s).to_owned()).collect();
                    chain.push(next.to_owned());
                    return Err(MateError::Cycle { chain });
                }
                VisitState::Unvisited => {
                    dfs_cycle(next, adj, state, stack)?;
                }
                VisitState::Visited => {}
            }
        }
    }
    stack.pop();
    state.insert(node, VisitState::Visited);
    Ok(())
}

fn solve_single_mate(
    parent_placement: OccurrencePlacement,
    child_base: OccurrencePlacement,
    mate: &AssemblyMate,
) -> Result<(OccurrencePlacement, MateDofKind), MateError> {
    let parent_occ_tf = RigidTransform::from_placement(parent_placement);
    let parent_anchor_local = mate.parent.local_frame()?;
    let parent_world = parent_occ_tf.compose(parent_anchor_local);

    let child_base_tf = RigidTransform::from_placement(child_base);
    let child_anchor_local = mate.child.local_frame()?;
    let child_base_world = child_base_tf.compose(child_anchor_local);

    let p_origin = Vector3::new(
        parent_world.trans[0],
        parent_world.trans[1],
        parent_world.trans[2],
    );
    let p_u = col(&parent_world.rot, 0);
    let p_n = col(&parent_world.rot, 2);

    let c0_origin = Vector3::new(
        child_base_world.trans[0],
        child_base_world.trans[1],
        child_base_world.trans[2],
    );
    let c0_n = col(&child_base_world.rot, 2);

    let (target_world, dof) = match mate.kind {
        MateKind::Fastened { offset, angles } => {
            let rel = RigidTransform {
                rot: rotation_matrix(angles[0], angles[1], angles[2]),
                trans: offset,
            };
            (parent_world.compose(rel), MateDofKind::Fixed)
        }
        MateKind::Revolute { angle } => {
            let rel = RigidTransform {
                rot: rotation_matrix(angle, 0.0, 0.0),
                trans: [0.0, 0.0, 0.0],
            };
            let target = parent_world.compose(rel);
            let dof = MateDofKind::Revolute {
                axis_origin: parent_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                angle,
            };
            (target, dof)
        }
        MateKind::Slider { offset } => {
            let rel = RigidTransform {
                rot: IDENTITY_ROT,
                trans: [0.0, 0.0, offset],
            };
            let target = parent_world.compose(rel);
            let dof = MateDofKind::Slider {
                axis_origin: parent_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                offset,
            };
            (target, dof)
        }
        MateKind::FreeRevolute => {
            let align = minimal_rotation(c0_n, p_n);
            let aligned_u = Vector3::new(
                align[0][0] * child_base_world.rot[0][0]
                    + align[0][1] * child_base_world.rot[1][0]
                    + align[0][2] * child_base_world.rot[2][0],
                align[1][0] * child_base_world.rot[0][0]
                    + align[1][1] * child_base_world.rot[1][0]
                    + align[1][2] * child_base_world.rot[2][0],
                align[2][0] * child_base_world.rot[0][0]
                    + align[2][1] * child_base_world.rot[1][0]
                    + align[2][2] * child_base_world.rot[2][0],
            );
            let p_v = col(&parent_world.rot, 1);
            let angle = clean_zero(aligned_u.dot(p_v).atan2(aligned_u.dot(p_u)).to_degrees());
            let rel = RigidTransform {
                rot: rotation_matrix(angle, 0.0, 0.0),
                trans: [0.0, 0.0, 0.0],
            };
            let target = parent_world.compose(rel);
            let dof = MateDofKind::Revolute {
                axis_origin: parent_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                angle,
            };
            (target, dof)
        }
        MateKind::FreeSlider => {
            let offset = clean_zero((c0_origin - p_origin).dot(p_n));
            let rel = RigidTransform {
                rot: IDENTITY_ROT,
                trans: [0.0, 0.0, offset],
            };
            let target = parent_world.compose(rel);
            let dof = MateDofKind::Slider {
                axis_origin: parent_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                offset,
            };
            (target, dof)
        }
        MateKind::Coincident => {
            let align = minimal_rotation(c0_n, p_n);
            let rot = mat_mul(align, child_base_world.rot);
            let target = RigidTransform {
                rot,
                trans: parent_world.trans,
            };
            (target, MateDofKind::Planar)
        }
        MateKind::Distance { value } => {
            let align = minimal_rotation(c0_n, p_n);
            let rot = mat_mul(align, child_base_world.rot);
            let trans = p_origin + p_n * value;
            let target = RigidTransform {
                rot,
                trans: [trans.x, trans.y, trans.z],
            };
            (target, MateDofKind::Planar)
        }
        MateKind::Concentric => {
            let align = minimal_rotation(c0_n, p_n);
            let rot = mat_mul(align, child_base_world.rot);
            let axial = (c0_origin - p_origin).dot(p_n);
            let trans = p_origin + p_n * axial;
            let target = RigidTransform {
                rot,
                trans: [trans.x, trans.y, trans.z],
            };
            (target, MateDofKind::Cylindrical)
        }
        MateKind::Parallel => {
            let align = minimal_rotation(c0_n, p_n);
            let rot = mat_mul(align, child_base_world.rot);
            let target = RigidTransform {
                rot,
                trans: child_base_world.trans,
            };
            (target, MateDofKind::ParallelOrient)
        }
        MateKind::Perpendicular => {
            let perp_dir = (c0_n - p_n * c0_n.dot(p_n)).normalized().unwrap_or(p_u);
            let align = minimal_rotation(c0_n, perp_dir);
            let rot = mat_mul(align, child_base_world.rot);
            let target = RigidTransform {
                rot,
                trans: child_base_world.trans,
            };
            (target, MateDofKind::ParallelOrient)
        }
        MateKind::Angle { degrees } => {
            let theta = degrees.to_radians();
            let perp_dir = (c0_n - p_n * c0_n.dot(p_n)).normalized().unwrap_or(p_u);
            let goal_n = (p_n * theta.cos() + perp_dir * theta.sin())
                .normalized()
                .unwrap_or(p_n);
            let align = minimal_rotation(c0_n, goal_n);
            let rot = mat_mul(align, child_base_world.rot);
            let target = RigidTransform {
                rot,
                trans: child_base_world.trans,
            };
            (target, MateDofKind::ParallelOrient)
        }
        MateKind::Gear { .. }
        | MateKind::RackAndPinion { .. }
        | MateKind::CamFollower { .. }
        | MateKind::LimitDistance { .. }
        | MateKind::LimitAngle { .. } => {
            return Err(crate::mate_advanced::coupled_tree_refusal(mate));
        }
    };

    let child_world_tf = target_world.compose(child_anchor_local.inverse());
    Ok((child_world_tf.to_placement(), dof))
}

const IDENTITY_ROT: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

#[derive(Clone, Copy, Debug)]
struct RigidTransform {
    rot: [[f64; 3]; 3],
    trans: [f64; 3],
}

impl OccurrencePlacement {
    /// Place a local occurrence in this parent's frame.
    pub fn compose(self, local: Self) -> Self {
        RigidTransform::from_placement(self)
            .compose(RigidTransform::from_placement(local))
            .to_placement()
    }

    /// Express this world placement in the immediate parent's frame.
    pub fn relative_to(self, parent: Self) -> Self {
        let mut local = RigidTransform::from_placement(self);
        let outer = RigidTransform::from_placement(parent);
        let inverse = transpose(outer.rot);
        local.trans = mat_vec(
            inverse,
            std::array::from_fn(|i| local.trans[i] - outer.trans[i]),
        );
        local.rot = mat_mul(inverse, local.rot);
        local.to_placement()
    }
}

impl RigidTransform {
    fn from_placement(placement: OccurrencePlacement) -> Self {
        Self {
            rot: rotation_matrix(placement.spin, placement.tilt, placement.roll),
            trans: [placement.x, placement.y, placement.z],
        }
    }

    fn compose(self, inner: Self) -> Self {
        let rot = mat_mul(self.rot, inner.rot);
        let moved = mat_vec(self.rot, inner.trans);
        Self {
            rot,
            trans: [
                self.trans[0] + moved[0],
                self.trans[1] + moved[1],
                self.trans[2] + moved[2],
            ],
        }
    }

    fn inverse(self) -> Self {
        let rt = transpose(self.rot);
        let rotated_t = mat_vec(rt, self.trans);
        Self {
            rot: rt,
            trans: [-rotated_t[0], -rotated_t[1], -rotated_t[2]],
        }
    }

    fn to_placement(self) -> OccurrencePlacement {
        let (spin, tilt, roll) = OccurrencePlacement::angles_from_rotation_matrix(self.rot);
        OccurrencePlacement {
            x: clean_zero(self.trans[0]),
            y: clean_zero(self.trans[1]),
            z: clean_zero(self.trans[2]),
            spin: clean_zero(spin),
            tilt: clean_zero(tilt),
            roll: clean_zero(roll),
        }
    }
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}

fn col(rot: &[[f64; 3]; 3], idx: usize) -> Vector3 {
    Vector3::new(rot[0][idx], rot[1][idx], rot[2][idx])
}

/// Cadio canonical Euler rotation matrix: `Ry(roll) * Rx(tilt) * Rz(spin)`.
fn rotation_matrix(spin_deg: f64, tilt_deg: f64, roll_deg: f64) -> [[f64; 3]; 3] {
    let (sa, ca) = spin_deg.to_radians().sin_cos();
    let (sb, cb) = tilt_deg.to_radians().sin_cos();
    let (sg, cg) = roll_deg.to_radians().sin_cos();
    [
        [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
        [cb * sa, cb * ca, -sb],
        [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
    ]
}

fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

fn mat_vec(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn transpose(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ]
}

/// Minimal rotation matrix mapping unit vector `from` onto unit vector `to`.
fn minimal_rotation(from: Vector3, to: Vector3) -> [[f64; 3]; 3] {
    let d = from.dot(to);
    if d > 1.0 - 1e-12 {
        return IDENTITY_ROT;
    }
    if d < -1.0 + 1e-12 {
        let helper = if from.x.abs() < 0.9 {
            Vector3::new(1.0, 0.0, 0.0)
        } else {
            Vector3::new(0.0, 1.0, 0.0)
        };
        let axis = from.cross(helper).normalized().unwrap_or(helper);
        return [
            [
                2.0 * axis.x * axis.x - 1.0,
                2.0 * axis.x * axis.y,
                2.0 * axis.x * axis.z,
            ],
            [
                2.0 * axis.y * axis.x,
                2.0 * axis.y * axis.y - 1.0,
                2.0 * axis.y * axis.z,
            ],
            [
                2.0 * axis.z * axis.x,
                2.0 * axis.z * axis.y,
                2.0 * axis.z * axis.z - 1.0,
            ],
        ];
    }
    let c = from.cross(to);
    let k = [[0.0, -c.z, c.y], [c.z, 0.0, -c.x], [-c.y, c.x, 0.0]];
    let k2 = mat_mul(k, k);
    let scale = 1.0 / (1.0 + d);
    let mut out = IDENTITY_ROT;
    for r in 0..3 {
        for col_idx in 0..3 {
            out[r][col_idx] += k[r][col_idx] + scale * k2[r][col_idx];
        }
    }
    out
}
