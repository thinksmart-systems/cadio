//! Advanced mechanical assembly mate builders (`Gear`, `RackAndPinion`, `CamFollower`,
//! `LimitDistance`, `LimitAngle`) and `flexible(true)` sub-assembly mounts for `cadio-design`.

use std::panic::Location;

use cadio_model::{
    CamProfile, MateKind, SourceLocation, TopologyAnchor, validate_advanced_mate_kind,
};

use crate::anchor::{Anchor, IntoAxisDir};
use crate::assembly::Assembly;
use crate::assembly_build::{AnchorRef, AssemblyBuilder, SubAssemblyRef};
use crate::placement::Placement;

impl Assembly {
    /// Place a single definition occurrence marked as flexible (`flexible: true`) so its
    /// internal sub-assembly mates participate in the parent coupled solver.
    #[track_caller]
    pub fn place_flexible(
        mut self,
        definition: &str,
        placement: Placement,
        quantity: u32,
    ) -> Result<Self, String> {
        let idx = self.occurrences().len();
        self = self.place(definition, placement, quantity)?;
        self.mark_occurrence_flexible(idx);
        Ok(self)
    }

    /// Mount `sub_assembly` at `placement` with `flexible: true` so all mounted internal mates
    /// stay unconstrained in the parent coupled solver.
    #[track_caller]
    pub fn place_assembly_flexible(
        mut self,
        sub_assembly: &Assembly,
        placement: Placement,
    ) -> Result<Self, String> {
        let start = self.occurrences().len();
        self = self.place_assembly(sub_assembly, placement)?;
        let end = self.occurrences().len();
        for idx in start..end {
            self.mark_occurrence_flexible(idx);
        }
        Ok(self)
    }

    /// Mark every occurrence currently in this assembly as flexible (`true`) or rigid (`false`).
    pub fn flexible(mut self, enabled: bool) -> Self {
        self.set_all_flexible(enabled);
        self
    }

    /// Mark an occurrence entity ID explicitly grounded as a fixed kinematic root.
    pub fn ground(mut self, entity_id: &str) -> Self {
        self.mark_grounded(entity_id.to_owned());
        self
    }

    /// Declare a coupled [`MateKind::Gear`] mate between `parent` and `child` anchor axes.
    ///
    /// Refuses upfront with a typed error naming `id` and `ratio` when `ratio == 0.0` or non-finite.
    #[track_caller]
    pub fn gear_mate(
        self,
        id: &str,
        parent: TopologyAnchor,
        child: TopologyAnchor,
        ratio: f64,
        reverse: bool,
    ) -> Result<Self, String> {
        let kind = MateKind::Gear { ratio, reverse };
        validate_advanced_mate_kind(id, &kind).map_err(|err| err.to_string())?;
        self.mate(id, parent, child, kind)
    }

    /// Declare a coupled [`MateKind::RackAndPinion`] mate between pinion (`parent`) and rack
    /// (`child`) anchors.
    ///
    /// Refuses upfront when `pitch_radius <= 0.0` or non-finite.
    #[track_caller]
    pub fn rack_and_pinion_mate(
        self,
        id: &str,
        parent: TopologyAnchor,
        child: TopologyAnchor,
        pitch_radius: f64,
        reverse: bool,
    ) -> Result<Self, String> {
        let kind = MateKind::RackAndPinion {
            pitch_radius,
            reverse,
        };
        validate_advanced_mate_kind(id, &kind).map_err(|err| err.to_string())?;
        self.mate(id, parent, child, kind)
    }

    /// Declare a coupled [`MateKind::CamFollower`] mate between cam (`parent`) and follower
    /// (`child`) anchors.
    ///
    /// Refuses upfront when `follower_radius < 0.0`, `contact_sense == 0.0`, or `profile` is open
    /// or degenerate.
    #[track_caller]
    pub fn cam_follower_mate(
        self,
        id: &str,
        parent: TopologyAnchor,
        child: TopologyAnchor,
        profile: CamProfile,
        follower_radius: f64,
        contact_sense: f64,
    ) -> Result<Self, String> {
        let kind = MateKind::CamFollower {
            profile,
            follower_radius,
            contact_sense,
        };
        validate_advanced_mate_kind(id, &kind).map_err(|err| err.to_string())?;
        self.mate(id, parent, child, kind)
    }

    /// Declare a bounded [`MateKind::LimitDistance`] contact stop between `parent` and `child`.
    ///
    /// Refuses upfront when `min > max` or either bound is non-finite.
    #[track_caller]
    pub fn limit_distance_mate(
        self,
        id: &str,
        parent: TopologyAnchor,
        child: TopologyAnchor,
        min: f64,
        max: f64,
    ) -> Result<Self, String> {
        let kind = MateKind::LimitDistance { min, max };
        validate_advanced_mate_kind(id, &kind).map_err(|err| err.to_string())?;
        self.mate(id, parent, child, kind)
    }

    /// Declare a bounded [`MateKind::LimitAngle`] angular stop (degrees) between `parent` and `child`.
    ///
    /// Refuses upfront when `min_deg > max_deg`, out of range, or non-finite.
    #[track_caller]
    pub fn limit_angle_mate(
        self,
        id: &str,
        parent: TopologyAnchor,
        child: TopologyAnchor,
        min_deg: f64,
        max_deg: f64,
    ) -> Result<Self, String> {
        let kind = MateKind::LimitAngle { min_deg, max_deg };
        validate_advanced_mate_kind(id, &kind).map_err(|err| err.to_string())?;
        self.mate(id, parent, child, kind)
    }
}

impl SubAssemblyRef {
    /// Toggle whether this mounted sub-assembly is flexible (`true`) or rigid (`false`, default).
    ///
    /// When `flexible(true)` is set, internal unconstrained mates inside the sub-assembly remain
    /// live in the parent coupled solver and every mounted leaf occurrence records `flexible: true`.
    pub fn flexible(&self, enabled: bool) -> Self {
        self.set_mount_flexible(enabled);
        self.clone()
    }

    /// Build a topology anchor bound to the `leaf_index`-th leaf occurrence of this sub-assembly.
    pub fn leaf_anchor(
        &self,
        leaf_index: usize,
        origin: [f64; 3],
        axis: impl IntoAxisDir,
    ) -> AnchorRef {
        let Some(entity_id) = self.leaf_ids().get(leaf_index) else {
            return AnchorRef::err(format!(
                "sub-assembly `{}` has no leaf at index {leaf_index}",
                self.name()
            ));
        };
        match Anchor::new("leaf", origin, axis) {
            Ok(anchor) => AnchorRef::new(anchor.to_topology_anchor(entity_id.clone())),
            Err(err) => AnchorRef::err(err),
        }
    }
}

impl AssemblyBuilder {
    /// Mark an occurrence entity ID explicitly grounded inside [`Assembly::build`].
    pub fn ground(&mut self, entity_id: impl AsRef<str>) -> &mut Self {
        self.mark_builder_grounded(entity_id.as_ref().to_owned());
        self
    }

    /// Declare a coupled [`MateKind::Gear`] mate inside [`Assembly::build`].
    #[track_caller]
    pub fn gear_mate(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
        ratio: f64,
        reverse: bool,
    ) -> &mut Self {
        let id = id.into();
        let kind = MateKind::Gear { ratio, reverse };
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.push_advanced_joint(id, parent.into(), child.into(), kind, at);
        self
    }

    /// Declare a coupled [`MateKind::RackAndPinion`] mate inside [`Assembly::build`].
    #[track_caller]
    pub fn rack_and_pinion_mate(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
        pitch_radius: f64,
        reverse: bool,
    ) -> &mut Self {
        let id = id.into();
        let kind = MateKind::RackAndPinion {
            pitch_radius,
            reverse,
        };
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.push_advanced_joint(id, parent.into(), child.into(), kind, at);
        self
    }

    /// Declare a coupled [`MateKind::CamFollower`] mate inside [`Assembly::build`].
    #[track_caller]
    pub fn cam_follower_mate(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
        profile: CamProfile,
        follower_radius: f64,
        contact_sense: f64,
    ) -> &mut Self {
        let id = id.into();
        let kind = MateKind::CamFollower {
            profile,
            follower_radius,
            contact_sense,
        };
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.push_advanced_joint(id, parent.into(), child.into(), kind, at);
        self
    }

    /// Declare a bounded [`MateKind::LimitDistance`] mate inside [`Assembly::build`].
    #[track_caller]
    pub fn limit_distance_mate(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
        min: f64,
        max: f64,
    ) -> &mut Self {
        let id = id.into();
        let kind = MateKind::LimitDistance { min, max };
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.push_advanced_joint(id, parent.into(), child.into(), kind, at);
        self
    }

    /// Declare a bounded [`MateKind::LimitAngle`] mate inside [`Assembly::build`].
    #[track_caller]
    pub fn limit_angle_mate(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
        min_deg: f64,
        max_deg: f64,
    ) -> &mut Self {
        let id = id.into();
        let kind = MateKind::LimitAngle { min_deg, max_deg };
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.push_advanced_joint(id, parent.into(), child.into(), kind, at);
        self
    }
}
