//! Imperative closure-based [`Assembly::build`] API with typed [`InstanceRef`],
//! [`SubAssemblyRef`], [`AnchorRef`], and declarative kinematic joints.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::Location;
use std::rc::Rc;

use cadio_model::{MateKind, SourceLocation, TopologyAnchor};

use crate::anchor::{Anchor, Axis, IntoAxisDir, IntoOriginMm};
use crate::assembly::{Assembly, LeafNames};
use crate::part::Part;
use crate::placement::Placement;
use crate::sketch::IntoMm;
use crate::unit::{IntoDeg, mm};

/// Resolved part definition metadata accepted by [`AssemblyBuilder::place`] and
/// [`AssemblyBuilder::pattern_circular`].
#[derive(Clone, Debug)]
pub struct PartDef {
    /// Part definition name.
    pub name: String,
    /// Named mechanical anchors declared on the part.
    pub anchors: BTreeMap<String, Anchor>,
}

/// Conversion into [`PartDef`] from a part name, [`Part`], `&Part`, or `fn() -> Part`.
pub trait IntoPartDef {
    /// Extract the part's definition name and declared mechanical anchors.
    fn into_part_def(self) -> PartDef;
}

impl IntoPartDef for &str {
    fn into_part_def(self) -> PartDef {
        PartDef {
            name: self.to_owned(),
            anchors: BTreeMap::new(),
        }
    }
}

impl IntoPartDef for String {
    fn into_part_def(self) -> PartDef {
        PartDef {
            name: self,
            anchors: BTreeMap::new(),
        }
    }
}

impl IntoPartDef for &Part {
    fn into_part_def(self) -> PartDef {
        PartDef {
            name: self.name().to_owned(),
            anchors: self.anchors().clone(),
        }
    }
}

impl IntoPartDef for Part {
    fn into_part_def(self) -> PartDef {
        PartDef {
            name: self.name().to_owned(),
            anchors: self.anchors().clone(),
        }
    }
}

impl IntoPartDef for fn() -> Part {
    fn into_part_def(self) -> PartDef {
        let part = self();
        part.into_part_def()
    }
}

impl AsRef<Assembly> for Assembly {
    fn as_ref(&self) -> &Assembly {
        self
    }
}

/// A resolved mechanical anchor bound to a concrete assembly occurrence.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorRef {
    resolved: Result<TopologyAnchor, String>,
}

impl AnchorRef {
    /// Wrap a resolved [`TopologyAnchor`].
    pub fn new(anchor: TopologyAnchor) -> Self {
        Self {
            resolved: Ok(anchor),
        }
    }

    /// Construct a failed anchor lookup error.
    pub(crate) fn err(message: impl Into<String>) -> Self {
        Self {
            resolved: Err(message.into()),
        }
    }

    /// Borrow the underlying [`TopologyAnchor`], or return the lookup error.
    pub fn try_topology_anchor(&self) -> Result<&TopologyAnchor, &str> {
        self.resolved.as_ref().map_err(String::as_str)
    }

    /// Extract the underlying [`TopologyAnchor`], or return the lookup error.
    pub fn into_topology_anchor(self) -> Result<TopologyAnchor, String> {
        self.resolved
    }
}

impl From<TopologyAnchor> for AnchorRef {
    fn from(anchor: TopologyAnchor) -> Self {
        Self::new(anchor)
    }
}

/// Typed handle to a single part occurrence placed inside [`Assembly::build`].
#[derive(Clone, Debug)]
pub struct InstanceRef {
    entity_id: String,
    definition: String,
    anchors: BTreeMap<String, Anchor>,
    grounded: Rc<RefCell<Vec<String>>>,
}

impl InstanceRef {
    /// The canonical occurrence entity ID (e.g. `"radial5/crankcase#1"`).
    pub fn id(&self) -> &str {
        &self.entity_id
    }

    /// The part definition name this instance was placed from.
    pub fn definition(&self) -> &str {
        &self.definition
    }

    /// Mark this occurrence as a grounded kinematic root and return a clone of the handle.
    pub fn grounded(&self) -> Self {
        let mut grounded = self.grounded.borrow_mut();
        if !grounded.iter().any(|id| id == &self.entity_id) {
            grounded.push(self.entity_id.clone());
        }
        self.clone()
    }

    /// Resolve a named mechanical anchor declared on this occurrence's part.
    pub fn anchor(&self, name: &str) -> AnchorRef {
        match self.anchors.get(name) {
            Some(anchor) => AnchorRef::new(anchor.to_topology_anchor(self.entity_id.clone())),
            None => AnchorRef::err(format!(
                "part `{}` (instance `{}`) has no anchor `{name}`",
                self.definition, self.entity_id
            )),
        }
    }

    /// Default mechanical anchor at the part's local origin `[0, 0, 0]` along [`Axis::Z`].
    pub fn origin(&self) -> AnchorRef {
        self.origin_axis(Axis::Z)
    }

    /// Default mechanical anchor at the part's local origin `[0, 0, 0]` along `axis`.
    pub fn origin_axis(&self, axis: impl IntoAxisDir) -> AnchorRef {
        match Anchor::new("origin", [0.0, 0.0, 0.0], axis) {
            Ok(anchor) => AnchorRef::new(anchor.to_topology_anchor(self.entity_id.clone())),
            Err(err) => AnchorRef::err(err),
        }
    }
}

impl AsRef<str> for InstanceRef {
    fn as_ref(&self) -> &str {
        &self.entity_id
    }
}

/// Typed handle to a mounted sub-assembly inside [`Assembly::build`].
#[derive(Clone, Debug)]
pub struct SubAssemblyRef {
    name: String,
    anchor_entity: Option<(String, Placement)>,
    leaf_ids: Vec<String>,
    anchors: BTreeMap<String, Anchor>,
    grounded: Rc<RefCell<Vec<String>>>,
    flexible_mounts: Rc<RefCell<BTreeSet<String>>>,
}

impl SubAssemblyRef {
    /// The mount label given to this sub-assembly instance.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// All leaf occurrence IDs flattened into the parent assembly by this mount.
    pub fn leaf_ids(&self) -> &[String] {
        &self.leaf_ids
    }

    pub(crate) fn set_mount_flexible(&self, enabled: bool) {
        let mut set = self.flexible_mounts.borrow_mut();
        if enabled {
            set.insert(self.name.clone());
        } else {
            set.remove(&self.name);
        }
    }

    /// Mark all mounted occurrences of this sub-assembly as grounded kinematic roots.
    pub fn grounded(&self) -> Self {
        let mut grounded = self.grounded.borrow_mut();
        for leaf_id in &self.leaf_ids {
            if !grounded.iter().any(|id| id == leaf_id) {
                grounded.push(leaf_id.clone());
            }
        }
        self.clone()
    }

    /// Resolve a named mechanical anchor declared on the sub-assembly, expressed in the
    /// local frame of its mounted anchor occurrence so world coordinates compose with the
    /// sub-assembly's mount placement.
    pub fn anchor(&self, name: &str) -> AnchorRef {
        let Some(anchor) = self.anchors.get(name) else {
            return AnchorRef::err(format!(
                "sub-assembly `{}` has no anchor `{name}`",
                self.name
            ));
        };
        let Some((entity_id, local_placement)) = &self.anchor_entity else {
            return AnchorRef::err(format!(
                "sub-assembly `{}` has no placed occurrences to host anchor `{name}`",
                self.name
            ));
        };
        let local_anchor = anchor.inverse_transformed_by(*local_placement);
        AnchorRef::new(local_anchor.to_topology_anchor(entity_id.clone()))
    }

    /// Default mechanical anchor at the sub-assembly's origin `[0, 0, 0]` along [`Axis::Z`].
    pub fn origin(&self) -> AnchorRef {
        self.origin_axis(Axis::Z)
    }

    /// Default mechanical anchor at the sub-assembly's origin `[0, 0, 0]` along `axis`.
    pub fn origin_axis(&self, axis: impl IntoAxisDir) -> AnchorRef {
        let anchor = match Anchor::new("origin", [0.0, 0.0, 0.0], axis) {
            Ok(anchor) => anchor,
            Err(err) => return AnchorRef::err(err),
        };
        let Some((entity_id, local_placement)) = &self.anchor_entity else {
            return AnchorRef::err(format!(
                "sub-assembly `{}` has no placed occurrences to host origin anchor",
                self.name
            ));
        };
        let local_anchor = anchor.inverse_transformed_by(*local_placement);
        AnchorRef::new(local_anchor.to_topology_anchor(entity_id.clone()))
    }
}

/// Declarative revolute joint builder returned by [`AssemblyBuilder::revolute`].
pub struct RevoluteJointBuilder<'a> {
    builder: &'a mut AssemblyBuilder,
    id: String,
    parent: AnchorRef,
    child: AnchorRef,
    at: SourceLocation,
}

impl<'a> RevoluteJointBuilder<'a> {
    /// Drive this revolute joint to `angle` (degrees or [`crate::Angle`]).
    pub fn driven(self, angle: impl IntoDeg) -> &'a mut AssemblyBuilder {
        self.builder.push_joint(
            self.id,
            self.parent,
            self.child,
            MateKind::Revolute {
                angle: angle.into_deg(),
            },
            self.at,
        );
        self.builder
    }

    /// Leave this revolute joint free (1 rotational DOF solved by the kinematic solver).
    pub fn free(self) -> &'a mut AssemblyBuilder {
        self.builder.push_joint(
            self.id,
            self.parent,
            self.child,
            MateKind::FreeRevolute,
            self.at,
        );
        self.builder
    }
}

/// Declarative slider (prismatic) joint builder returned by [`AssemblyBuilder::slider`].
pub struct SliderJointBuilder<'a> {
    builder: &'a mut AssemblyBuilder,
    id: String,
    parent: AnchorRef,
    child: AnchorRef,
    at: SourceLocation,
}

impl<'a> SliderJointBuilder<'a> {
    /// Drive this slider joint to `offset` (millimetres or [`crate::Length`]).
    pub fn driven(self, offset: impl IntoMm) -> &'a mut AssemblyBuilder {
        self.builder.push_joint(
            self.id,
            self.parent,
            self.child,
            MateKind::Slider {
                offset: offset.into_mm(),
            },
            self.at,
        );
        self.builder
    }

    /// Leave this slider joint free (1 translational DOF solved by the kinematic solver).
    pub fn free(self) -> &'a mut AssemblyBuilder {
        self.builder.push_joint(
            self.id,
            self.parent,
            self.child,
            MateKind::FreeSlider,
            self.at,
        );
        self.builder
    }
}

#[derive(Clone, Debug)]
struct PendingRigidSubAssembly {
    name: String,
    leaves: Vec<(String, Placement)>,
    at: SourceLocation,
}

/// Imperative mutable builder passed to [`Assembly::build`].
pub struct AssemblyBuilder {
    assembly: Assembly,
    leaf_names: LeafNames,
    grounded: Rc<RefCell<Vec<String>>>,
    flexible_mounts: Rc<RefCell<BTreeSet<String>>>,
    rigid_sub_assemblies: Vec<PendingRigidSubAssembly>,
    errors: Vec<String>,
}

impl AssemblyBuilder {
    fn new(name: &str) -> Self {
        Self {
            assembly: Assembly::new(name),
            leaf_names: LeafNames::default(),
            grounded: Rc::new(RefCell::new(Vec::new())),
            flexible_mounts: Rc::new(RefCell::new(BTreeSet::new())),
            rigid_sub_assemblies: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Place a single occurrence of `part` at [`Placement::origin()`] and return a typed
    /// [`InstanceRef`].
    #[track_caller]
    pub fn add(&mut self, part: impl IntoPartDef) -> InstanceRef {
        self.place(part, Placement::origin())
    }

    /// Place a single occurrence of `part` at `placement` and return a typed [`InstanceRef`].
    #[track_caller]
    pub fn place(&mut self, part: impl IntoPartDef, placement: Placement) -> InstanceRef {
        let def = part.into_part_def();
        let entity_id = self.leaf_names.next_id(self.assembly.name(), &def.name);
        let current = std::mem::replace(&mut self.assembly, Assembly::new(""));
        match current.place(&def.name, placement, 1) {
            Ok(updated) => self.assembly = updated,
            Err(err) => self.errors.push(err),
        }
        InstanceRef {
            entity_id,
            definition: def.name,
            anchors: def.anchors,
            grounded: Rc::clone(&self.grounded),
        }
    }

    /// Mount `sub_assembly` at `placement` and return a typed [`SubAssemblyRef`].
    #[track_caller]
    pub fn place_assembly(
        &mut self,
        name: impl Into<String>,
        sub_assembly: impl AsRef<Assembly>,
        placement: Placement,
    ) -> SubAssemblyRef {
        let mount_name = name.into();
        let sub = sub_assembly.as_ref();
        let mut leaf_ids = Vec::with_capacity(sub.occurrences().len());
        let mut leaves = Vec::with_capacity(sub.occurrences().len());
        let mut anchor_entity = None;
        for (idx, occ) in sub.occurrences().iter().enumerate() {
            let id = self
                .leaf_names
                .next_id(self.assembly.name(), &occ.definition);
            if idx == 0 {
                anchor_entity = Some((id.clone(), occ.placement));
            }
            leaves.push((id.clone(), occ.placement));
            leaf_ids.push(id);
        }
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let current = std::mem::replace(&mut self.assembly, Assembly::new(""));
        match current.mount(sub, placement) {
            Ok((updated, _)) => self.assembly = updated,
            Err(err) => self.errors.push(err),
        }
        if leaves.len() > 1 {
            self.rigid_sub_assemblies.push(PendingRigidSubAssembly {
                name: mount_name.clone(),
                leaves,
                at,
            });
        }
        SubAssemblyRef {
            name: mount_name,
            anchor_entity,
            leaf_ids,
            anchors: sub.anchors().clone(),
            grounded: Rc::clone(&self.grounded),
            flexible_mounts: Rc::clone(&self.flexible_mounts),
        }
    }

    /// Declare a named mechanical anchor on this assembly (so parent assemblies can resolve
    /// `sub.anchor(id)` after mounting).
    pub fn anchor(
        &mut self,
        id: impl Into<String>,
        origin: impl IntoOriginMm,
        axis: impl IntoAxisDir,
    ) -> &mut Self {
        match Anchor::new(id, origin, axis) {
            Ok(anchor) => self.assembly.insert_anchor(anchor),
            Err(err) => self.errors.push(err),
        }
        self
    }

    /// Place `count` copies of `part` evenly around `axis` (360° full circle around origin).
    #[track_caller]
    pub fn pattern_circular(
        &mut self,
        part: impl IntoPartDef,
        seed_placement: Placement,
        axis: impl IntoAxisDir,
        count: u32,
    ) -> Vec<InstanceRef> {
        self.pattern_circular_full(part, seed_placement, [0.0, 0.0, 0.0], axis, count, 360.0, 1)
    }

    /// Place a circular pattern of `part` with explicit axis origin, sweep angle, and quantity.
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn pattern_circular_full(
        &mut self,
        part: impl IntoPartDef,
        seed_placement: Placement,
        axis_origin: [f64; 3],
        axis_dir: impl IntoAxisDir,
        count: u32,
        angle_degrees: impl IntoDeg,
        quantity_each: u32,
    ) -> Vec<InstanceRef> {
        let def = part.into_part_def();
        let ids: Vec<String> = self
            .leaf_names
            .reserve(self.assembly.name(), &def.name, count as usize)
            .collect();
        let current = std::mem::replace(&mut self.assembly, Assembly::new(""));
        match current.pattern_circular(
            &def.name,
            seed_placement,
            axis_origin,
            axis_dir.into_axis_dir(),
            count,
            angle_degrees.into_deg(),
            quantity_each,
        ) {
            Ok(updated) => self.assembly = updated,
            Err(err) => self.errors.push(err),
        }
        ids.into_iter()
            .map(|entity_id| InstanceRef {
                entity_id,
                definition: def.name.clone(),
                anchors: def.anchors.clone(),
                grounded: Rc::clone(&self.grounded),
            })
            .collect()
    }

    /// Place a linear pattern of `part` along `direction`.
    #[track_caller]
    pub fn pattern_linear(
        &mut self,
        part: impl IntoPartDef,
        origin_placement: Placement,
        direction: impl IntoAxisDir,
        count: u32,
        spacing: impl IntoMm,
        quantity_each: u32,
    ) -> Vec<InstanceRef> {
        let def = part.into_part_def();
        let ids: Vec<String> = self
            .leaf_names
            .reserve(self.assembly.name(), &def.name, count as usize)
            .collect();
        let current = std::mem::replace(&mut self.assembly, Assembly::new(""));
        match current.pattern_linear(
            &def.name,
            origin_placement,
            direction.into_axis_dir(),
            count,
            spacing.into_mm(),
            quantity_each,
        ) {
            Ok(updated) => self.assembly = updated,
            Err(err) => self.errors.push(err),
        }
        ids.into_iter()
            .map(|entity_id| InstanceRef {
                entity_id,
                definition: def.name.clone(),
                anchors: def.anchors.clone(),
                grounded: Rc::clone(&self.grounded),
            })
            .collect()
    }

    /// Declare a revolute joint between `parent` and `child` anchors. Follow with `.driven(angle)`
    /// or `.free()`.
    #[track_caller]
    pub fn revolute(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
    ) -> RevoluteJointBuilder<'_> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        RevoluteJointBuilder {
            builder: self,
            id: id.into(),
            parent: parent.into(),
            child: child.into(),
            at,
        }
    }

    /// Declare a slider (prismatic) joint between `parent` and `child` anchors. Follow with
    /// `.driven(offset)` or `.free()`.
    #[track_caller]
    pub fn slider(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
    ) -> SliderJointBuilder<'_> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        SliderJointBuilder {
            builder: self,
            id: id.into(),
            parent: parent.into(),
            child: child.into(),
            at,
        }
    }

    /// Declare a rigid fastened joint between `parent` and `child` anchors (0 DOF).
    #[track_caller]
    pub fn fastened(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
    ) -> &mut Self {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.push_joint(
            id.into(),
            parent.into(),
            child.into(),
            MateKind::Fastened {
                offset: [0.0; 3],
                angles: [0.0; 3],
            },
            at,
        );
        self
    }

    /// Declare a general parametric mate between `parent` and `child` anchors.
    #[track_caller]
    pub fn mate(
        &mut self,
        id: impl Into<String>,
        parent: impl Into<AnchorRef>,
        child: impl Into<AnchorRef>,
        kind: MateKind,
    ) -> &mut Self {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.push_joint(id.into(), parent.into(), child.into(), kind, at);
        self
    }

    /// Declare a fit between two occurrences.
    #[track_caller]
    pub fn fit(
        &mut self,
        a: impl AsRef<str>,
        b: impl AsRef<str>,
        declared: impl IntoMm,
        tolerance: impl IntoMm,
    ) -> &mut Self {
        let current = std::mem::replace(&mut self.assembly, Assembly::new(""));
        match current.fit(
            a.as_ref(),
            b.as_ref(),
            mm(declared.into_mm()),
            mm(tolerance.into_mm()),
        ) {
            Ok(updated) => self.assembly = updated,
            Err(err) => self.errors.push(err),
        }
        self
    }

    fn push_joint(
        &mut self,
        id: String,
        parent: AnchorRef,
        child: AnchorRef,
        kind: MateKind,
        at: SourceLocation,
    ) {
        let parent = match parent.into_topology_anchor() {
            Ok(anchor) => anchor,
            Err(err) => {
                self.errors.push(err);
                return;
            }
        };
        let child = match child.into_topology_anchor() {
            Ok(anchor) => anchor,
            Err(err) => {
                self.errors.push(err);
                return;
            }
        };
        if let Err(err) = self
            .assembly
            .push_kinematic_mate(id, parent, child, kind, at)
        {
            self.errors.push(err);
        }
    }

    pub(crate) fn push_advanced_joint(
        &mut self,
        id: String,
        parent: AnchorRef,
        child: AnchorRef,
        kind: MateKind,
        at: SourceLocation,
    ) {
        if let Err(err) = cadio_model::validate_advanced_mate_kind(&id, &kind) {
            self.errors.push(err.to_string());
            return;
        }
        self.push_joint(id, parent, child, kind, at);
    }

    pub(crate) fn mark_builder_grounded(&mut self, entity_id: String) {
        let mut grounded = self.grounded.borrow_mut();
        if !grounded.iter().any(|id| id == &entity_id) {
            grounded.push(entity_id);
        }
    }

    fn finalize_rigid_sub_assemblies(&mut self) {
        let grounded = self.grounded.borrow().clone();
        self.assembly.extend_grounded(grounded);
        let flexible_mounts = self.flexible_mounts.borrow().clone();

        let grounded_ids: BTreeSet<String> = self.assembly.grounded().iter().cloned().collect();
        let mut mated_entities: BTreeSet<String> = self
            .assembly
            .mates()
            .iter()
            .flat_map(|m| [m.parent.entity.clone(), m.child.entity.clone()])
            .collect();
        let mut mate_ids: BTreeSet<String> =
            self.assembly.mates().iter().map(|m| m.id.clone()).collect();

        let origin_anchor =
            Anchor::with_ref_axis("origin", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let subs = std::mem::take(&mut self.rigid_sub_assemblies);
        for sub in subs {
            if flexible_mounts.contains(&sub.name) {
                let ids: Vec<String> = sub.leaves.iter().map(|(id, _)| id.clone()).collect();
                self.assembly.mark_flexible_entities(&ids);
                continue;
            }
            let Some((root_id, root_local)) = sub.leaves.first() else {
                continue;
            };
            if grounded_ids.contains(root_id) || !mated_entities.contains(root_id) {
                continue;
            }
            let root_inv = root_local.inverse();
            for (idx, (leaf_id, leaf_local)) in sub.leaves.iter().enumerate().skip(1) {
                if grounded_ids.contains(leaf_id) || mated_entities.contains(leaf_id) {
                    continue;
                }
                let rel = Placement::compose(root_inv, *leaf_local);
                let parent_anchor = origin_anchor
                    .transformed_by(rel)
                    .to_topology_anchor(root_id.clone());
                let child_anchor = origin_anchor.to_topology_anchor(leaf_id.clone());
                let base_id = format!("{}__rigid_{idx}", sub.name);
                let mut mate_id = base_id.clone();
                let mut suffix = 2usize;
                while mate_ids.contains(&mate_id) {
                    mate_id = format!("{base_id}_{suffix}");
                    suffix += 1;
                }
                mate_ids.insert(mate_id.clone());
                if let Err(err) = self.assembly.push_kinematic_mate(
                    mate_id,
                    parent_anchor,
                    child_anchor,
                    MateKind::Fastened {
                        offset: [0.0; 3],
                        angles: [0.0; 3],
                    },
                    sub.at.clone(),
                ) {
                    self.errors.push(err);
                } else {
                    mated_entities.insert(leaf_id.clone());
                }
            }
        }
    }

    fn finish(mut self) -> Result<Assembly, String> {
        self.finalize_rigid_sub_assemblies();
        if let Some(first_err) = self.errors.into_iter().next() {
            return Err(first_err);
        }
        Ok(self.assembly)
    }
}

impl Assembly {
    /// Build an assembly imperatively using an [`AssemblyBuilder`] with typed [`InstanceRef`],
    /// [`SubAssemblyRef`], [`AnchorRef`], and declarative kinematic joints.
    pub fn build(name: impl Into<String>, f: impl FnOnce(&mut AssemblyBuilder)) -> Self {
        let name = name.into();
        let mut builder = AssemblyBuilder::new(&name);
        f(&mut builder);
        builder.finalize_rigid_sub_assemblies();
        builder.assembly
    }

    /// Fallible variant of [`Assembly::build`] that surfaces any anchor lookup or mate validation
    /// errors.
    pub fn try_build(
        name: impl Into<String>,
        f: impl FnOnce(&mut AssemblyBuilder),
    ) -> Result<Self, String> {
        let name = name.into();
        let mut builder = AssemblyBuilder::new(&name);
        f(&mut builder);
        builder.finish()
    }
}
