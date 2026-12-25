//! An assembly: where a design's parts sit, how many of them, how two of them fit, and how
//! occurrences mate.
//!
//! The five commands a part writes build bodies. An assembly writes `doc.occurrence`, `doc.fit`,
//! and `doc.mate` records beside them — which state no geometry: a definition can be placed
//! several times, at different positions, and the bill of materials is counted from those
//! placements rather than entered. See `docs/adr/0028-an-assembly-is-stated-beside-its-parts.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::Location;

use cadio_kernel::kinematics::solve_kinematic_assembly;
use cadio_model::commands::{
    FIT, FitParams, MATE, MateParams, OCCURRENCE, PATTERN_CIRCULAR, PATTERN_LINEAR,
    PatternCircularParams, PatternLinearParams,
};
use cadio_model::{
    AssemblyMate, Document, DocumentId, MateKind, OccurrencePlacement, Record, SourceLocation,
    TopologyAnchor, Unit, Vector3, solve_mate_tree,
};

use crate::placement::Placement;
use crate::unit::{Length, Millimetre, mm};

/// Leaf names count placements per parent and definition. A BOM quantity
/// still gives one address. A pattern reserves one address per placement.
#[derive(Clone, Debug, Default)]
pub(crate) struct LeafNames(BTreeMap<(String, String), usize>);

impl LeafNames {
    fn allocate(&mut self, parent: &str, definition: &str, count: usize) -> (String, usize) {
        let n = self
            .0
            .entry((parent.to_owned(), definition.to_owned()))
            .or_default();
        let first = *n + 1;
        *n += count;
        (format!("{parent}/{definition}#"), first)
    }

    pub(crate) fn next_id(&mut self, parent: &str, definition: &str) -> String {
        let (prefix, n) = self.allocate(parent, definition, 1);
        format!("{prefix}{n}")
    }

    pub(crate) fn reserve(
        &mut self,
        parent: &str,
        definition: &str,
        count: usize,
    ) -> impl Iterator<Item = String> + use<> {
        let (prefix, first) = self.allocate(parent, definition, count);
        (0..count).map(move |i| format!("{prefix}{}", first + i))
    }
}

/// One definition placed at the bottom of an assembly tree: where it sits, and how many.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    /// The path that names this instance: `product/sub/lid#1`.
    pub id: String,
    /// The part it is an instance of.
    pub definition: String,
    /// Where it sits, with every parent's placement composed in.
    pub placement: Placement,
    /// Coordinates in the immediate mount, retained for replay.
    pub(crate) local: Placement,
    /// How many of it are there.
    pub quantity: u32,
    /// The statement that placed it, so a finding about it reveals the line.
    pub at: SourceLocation,
    /// Indices of the assembly and occurrence at each step from the root.
    pub(crate) path: Vec<(usize, usize)>,
}

impl Leaf {
    pub(crate) fn record(
        &self,
        assemblies: &[Assembly],
        definition: Option<String>,
    ) -> Result<Record, String> {
        let mut params = self.local.occurrence(
            definition.as_deref().unwrap_or(&self.definition),
            self.quantity,
        );
        if self.path.len() > 1 || assemblies.len() > 1 {
            params.assembly_path = self.frames(assemblies);
            params.validate_path()?;
        }
        params.grounded = assemblies
            .iter()
            .any(|a| a.grounded().iter().any(|g| g == &self.id));
        params.flexible = assemblies
            .iter()
            .any(|a| a.is_leaf_flexible(&self.id, &self.path, assemblies));
        Ok(Record::new(
            self.id.clone(),
            OCCURRENCE,
            serde_json::to_value(params).map_err(|e| e.to_string())?,
        )
        .at(self.at.clone()))
    }

    /// Root and parent mounts in local coordinates. The solved leaf is world-space.
    pub(crate) fn frames(&self, assemblies: &[Assembly]) -> Vec<cadio_model::AssemblyFrame> {
        self.path
            .iter()
            .enumerate()
            .map(|(depth, &(index, _))| {
                let name = assemblies[index].name();
                let (usage, quantity, placement) = if depth == 0 {
                    (name.to_owned(), 1, OccurrencePlacement::at_origin())
                } else {
                    let (parent, slot) = self.path[depth - 1];
                    let mount = &assemblies[parent].occurrences[slot];
                    (
                        format!("{name}#{slot}"),
                        i64::from(mount.quantity),
                        mount.placement.to_occurrence_placement(),
                    )
                };
                cadio_model::AssemblyFrame {
                    product: name.to_owned(),
                    name: name.to_owned(),
                    usage,
                    quantity,
                    placement,
                }
            })
            .collect()
    }
}

/// One line of an assembly bill of materials: a definition and its total instance count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BomRow {
    pub definition: String,
    pub quantity: u32,
}

/// One definition placed: where it sits, and how many of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    pub definition: String,
    pub placement: Placement,
    pub quantity: u32,
    at: SourceLocation,
}

/// A fit declared between two parts, with the gap it must land in.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub a: String,
    pub b: String,
    pub declared: f64,
    pub tolerance: f64,
    at: SourceLocation,
}

/// A parametric mate declared between two occurrence topology anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct Mate {
    pub id: String,
    pub parent: TopologyAnchor,
    pub child: TopologyAnchor,
    pub kind: MateKind,
    at: SourceLocation,
}

impl Fit {
    /// Use the same feature identity as the occurrence records. An explicit
    /// instance path already names its target and has no part definition.
    pub(crate) fn params(&self, definition_of: &dyn Fn(&str) -> Option<String>) -> FitParams {
        FitParams {
            a: definition_of(&self.a).unwrap_or_else(|| self.a.clone()),
            b: definition_of(&self.b).unwrap_or_else(|| self.b.clone()),
            declared: self.declared,
            tolerance: self.tolerance,
        }
    }

    /// Where the declaration is written.
    pub fn at(&self) -> &SourceLocation {
        &self.at
    }
}

impl Occurrence {
    /// Where the placement is written.
    pub fn at(&self) -> &SourceLocation {
        &self.at
    }
}

impl Mate {
    /// Where the mate declaration is written.
    pub fn at(&self) -> &SourceLocation {
        &self.at
    }

    /// Convert this mate declaration into the model's [`AssemblyMate`] contract.
    pub fn to_assembly_mate(&self) -> AssemblyMate {
        AssemblyMate {
            id: self.id.clone(),
            parent: self.parent.clone(),
            child: self.child.clone(),
            kind: self.kind.clone(),
        }
    }
}

/// The instances a design states, the fits between them, and the mates that constrain them.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    name: String,
    occurrences: Vec<Occurrence>,
    fits: Vec<Fit>,
    mates: Vec<Mate>,
    anchors: BTreeMap<String, crate::anchor::Anchor>,
    grounded: Vec<String>,
    flexible_entities: BTreeSet<String>,
    flexible_indices: BTreeSet<usize>,
}

impl Assembly {
    /// An assembly with nothing placed yet.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            occurrences: Vec::new(),
            fits: Vec::new(),
            mates: Vec::new(),
            anchors: BTreeMap::new(),
            grounded: Vec::new(),
            flexible_entities: BTreeSet::new(),
            flexible_indices: BTreeSet::new(),
        }
    }

    /// Named mechanical anchors declared on this assembly.
    pub fn anchors(&self) -> &BTreeMap<String, crate::anchor::Anchor> {
        &self.anchors
    }

    /// Look up a named mechanical anchor by ID.
    pub fn get_anchor(&self, id: &str) -> Option<&crate::anchor::Anchor> {
        self.anchors.get(id)
    }

    /// Occurrence entity IDs explicitly marked as grounded kinematic roots.
    pub fn grounded(&self) -> &[String] {
        &self.grounded
    }

    pub(crate) fn insert_anchor(&mut self, anchor: crate::anchor::Anchor) {
        self.anchors.insert(anchor.id.clone(), anchor);
    }

    pub(crate) fn mark_grounded(&mut self, entity_id: String) {
        if !self.grounded.iter().any(|id| id == &entity_id) {
            self.grounded.push(entity_id);
        }
    }

    pub(crate) fn extend_grounded(&mut self, entity_ids: impl IntoIterator<Item = String>) {
        for entity_id in entity_ids {
            self.mark_grounded(entity_id);
        }
    }

    pub(crate) fn mark_occurrence_flexible(&mut self, index: usize) {
        self.flexible_indices.insert(index);
    }

    pub(crate) fn set_all_flexible(&mut self, enabled: bool) {
        self.flexible_indices.clear();
        if enabled {
            for idx in 0..self.occurrences.len() {
                self.flexible_indices.insert(idx);
            }
        }
    }

    pub(crate) fn mark_flexible_entities(&mut self, ids: &[String]) {
        self.flexible_entities.extend(ids.iter().cloned());
    }

    pub(crate) fn unmark_flexible_entities(&mut self, ids: &[String]) {
        for id in ids {
            self.flexible_entities.remove(id);
        }
    }

    pub(crate) fn is_leaf_flexible(
        &self,
        leaf_id: &str,
        path: &[(usize, usize)],
        assemblies: &[Assembly],
    ) -> bool {
        self.flexible_entities.contains(leaf_id)
            || path
                .iter()
                .any(|&(asm_idx, occ_idx)| assemblies[asm_idx].flexible_indices.contains(&occ_idx))
    }

    pub(crate) fn push_kinematic_mate(
        &mut self,
        id: String,
        parent: TopologyAnchor,
        child: TopologyAnchor,
        kind: MateKind,
        at: SourceLocation,
    ) -> Result<(), String> {
        let params = MateParams {
            id,
            parent,
            child,
            kind,
        };
        cadio_model::commands::validate_assembly(
            MATE,
            &serde_json::to_value(&params).map_err(|error| error.to_string())?,
        )?;
        if params.parent.entity == params.child.entity {
            return Err(format!(
                "mate `{}` cannot mate `{}` to itself",
                params.id, params.parent.entity
            ));
        }
        if self.mates.iter().any(|m| m.id == params.id) {
            return Err(cadio_model::MateError::DuplicateMateId { id: params.id }.to_string());
        }
        self.mates.push(Mate {
            id: params.id,
            parent: params.parent,
            child: params.child,
            kind: params.kind,
            at,
        });
        Ok(())
    }

    /// The assembly's name, which qualifies the records it writes.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Place a definition: where it sits, and how many of it are there.
    #[track_caller]
    pub fn place(
        mut self,
        definition: &str,
        placement: Placement,
        quantity: u32,
    ) -> Result<Self, String> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let params = placement.occurrence(definition, quantity);
        cadio_model::commands::validate_assembly(
            OCCURRENCE,
            &serde_json::to_value(&params).map_err(|error| error.to_string())?,
        )?;
        self.occurrences.push(Occurrence {
            definition: definition.to_owned(),
            placement,
            quantity,
            at,
        });
        Ok(self)
    }

    /// Flatten every occurrence of `sub_assembly` into this assembly, placed by `placement`.
    ///
    /// The sub-assembly's occurrences keep their local definitions, quantities and relative
    /// transforms; each relative transform is composed with `placement` so the instances land
    /// at the exact parent-space positions. Child fits expand within this mount.
    /// Each mate anchor must resolve to a single child occurrence.
    #[track_caller]
    pub fn place_assembly(
        self,
        sub_assembly: &Assembly,
        placement: Placement,
    ) -> Result<Self, String> {
        self.mount(sub_assembly, placement)
            .map(|(product, _)| product)
    }

    /// Each emitted fit remembers the child declaration that supplies its source fields.
    #[track_caller]
    pub(crate) fn mount(
        mut self,
        unit: &Assembly,
        placement: Placement,
    ) -> Result<(Self, Vec<usize>), String> {
        let start = self.occurrences.len();
        for (idx, occ) in unit.occurrences.iter().enumerate() {
            let new_idx = self.occurrences.len();
            self = self.place(
                &occ.definition,
                Placement::compose(placement, occ.placement),
                occ.quantity,
            )?;
            if unit.flexible_indices.contains(&idx) {
                self.mark_occurrence_flexible(new_idx);
            }
        }
        let mut sources = Vec::new();
        if unit.fits.is_empty() && unit.mates.is_empty() && unit.grounded.is_empty() {
            return Ok((self, sources));
        }

        // Number addresses exactly like leaf emission. A quantity lives at one
        // address. Only occurrences from this mount can satisfy a child rule.
        let mut local = LeafNames::default();
        let mut parent = LeafNames::default();
        let mut targets = BTreeMap::<String, Vec<String>>::new();
        for (i, occ) in self.occurrences.iter().enumerate() {
            let def = &occ.definition;
            let id = parent.next_id(&self.name, def);
            if i >= start {
                let child = local.next_id(&unit.name, def);
                targets.entry(def.clone()).or_default().push(id.clone());
                targets.insert(child, vec![id]);
            }
        }
        for grounded_id in &unit.grounded {
            if let Some(mapped) = targets
                .get(grounded_id)
                .or_else(|| targets.get(&format!("{}/{grounded_id}", unit.name)))
            {
                for id in mapped {
                    self.mark_grounded(id.clone());
                }
            }
        }
        let mounted = MountedRules::resolve(unit, &targets)?;
        for (index, fit) in mounted.fits {
            self = self.fit(&fit.a, &fit.b, mm(fit.declared), mm(fit.tolerance))?;
            sources.push(index);
        }
        for (_, mate) in mounted.mates {
            self.push_kinematic_mate(mate.id, mate.parent, mate.child, mate.kind, mate.at)?;
        }
        Ok((self, sources))
    }

    /// Expand a linear pattern of `definition` starting at `origin_placement` along `direction`.
    ///
    /// Instance `i` (for `0..count`) sits at `origin_placement` translated by
    /// `normalize(direction) * (i as f64 * spacing)`, with `quantity_each` instances counted
    /// in BOM without duplicating solid geometry.
    #[track_caller]
    pub fn pattern_linear(
        mut self,
        definition: &str,
        origin_placement: Placement,
        direction: [f64; 3],
        count: u32,
        spacing: f64,
        quantity_each: u32,
    ) -> Result<Self, String> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let expanded = expand_linear_pattern(
            definition,
            origin_placement,
            direction,
            count,
            spacing,
            quantity_each,
            &at,
        )?;
        self.occurrences.extend(expanded);
        Ok(self)
    }

    /// Expand a circular pattern of `definition` around `(axis_origin, axis_dir)` through `angle_degrees`.
    ///
    /// Full-circle sweeps (`±360°`) divide evenly by `count`; partial sweeps divide by
    /// `(count - 1).max(1)` so the final instance lands at `angle_degrees`. Each placed
    /// occurrence carries `quantity_each` for BOM counting without duplicating solid geometry.
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn pattern_circular(
        mut self,
        definition: &str,
        origin_placement: Placement,
        axis_origin: [f64; 3],
        axis_dir: [f64; 3],
        count: u32,
        angle_degrees: f64,
        quantity_each: u32,
    ) -> Result<Self, String> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let expanded = expand_circular_pattern(
            definition,
            origin_placement,
            axis_origin,
            axis_dir,
            count,
            angle_degrees,
            quantity_each,
            &at,
        )?;
        self.occurrences.extend(expanded);
        Ok(self)
    }

    /// Declare the gap two parts must land in, and the tolerance the comparison uses.
    #[track_caller]
    pub fn fit(
        mut self,
        a: &str,
        b: &str,
        declared: Length<Millimetre>,
        tolerance: Length<Millimetre>,
    ) -> Result<Self, String> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let params = FitParams {
            a: a.to_owned(),
            b: b.to_owned(),
            declared: declared.millimetres(),
            tolerance: tolerance.millimetres(),
        };
        cadio_model::commands::validate_assembly(
            FIT,
            &serde_json::to_value(&params).map_err(|error| error.to_string())?,
        )?;
        self.fits.push(Fit {
            a: a.to_owned(),
            b: b.to_owned(),
            declared: params.declared,
            tolerance: params.tolerance,
            at,
        });
        Ok(self)
    }

    /// Declare a parametric mate constraining `child` relative to `parent`.
    #[track_caller]
    pub fn mate(
        mut self,
        id: &str,
        parent: TopologyAnchor,
        child: TopologyAnchor,
        kind: MateKind,
    ) -> Result<Self, String> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let params = MateParams {
            id: id.to_owned(),
            parent,
            child,
            kind,
        };
        cadio_model::commands::validate_assembly(
            MATE,
            &serde_json::to_value(&params).map_err(|error| error.to_string())?,
        )?;
        let candidate = params.to_mate();
        let mut all_mates: Vec<AssemblyMate> =
            self.mates.iter().map(Mate::to_assembly_mate).collect();
        all_mates.push(candidate);
        if all_mates
            .iter()
            .all(|m| !m.kind.is_free() && !m.kind.is_coupled())
        {
            let mut dummy_base = BTreeMap::new();
            for m in &all_mates {
                dummy_base
                    .entry(m.parent.entity.clone())
                    .or_insert_with(OccurrencePlacement::at_origin);
                dummy_base
                    .entry(m.child.entity.clone())
                    .or_insert_with(OccurrencePlacement::at_origin);
            }
            solve_mate_tree(&dummy_base, &all_mates).map_err(|error| error.to_string())?;
        } else {
            if params.parent.entity == params.child.entity {
                return Err(format!(
                    "mate `{}` cannot mate `{}` to itself",
                    params.id, params.parent.entity
                ));
            }
            if self.mates.iter().any(|m| m.id == params.id) {
                return Err(cadio_model::MateError::DuplicateMateId { id: params.id }.to_string());
            }
        }
        self.mates.push(Mate {
            id: params.id,
            parent: params.parent,
            child: params.child,
            kind: params.kind,
            at,
        });
        Ok(self)
    }

    /// The instances this assembly places, in the order they are written.
    pub fn occurrences(&self) -> &[Occurrence] {
        &self.occurrences
    }

    /// The fits it declares.
    pub fn fits(&self) -> &[Fit] {
        &self.fits
    }

    /// The mates it declares.
    pub fn mates(&self) -> &[Mate] {
        &self.mates
    }

    /// Bill of materials for this assembly, aggregated deterministically by definition.
    pub fn bom(&self) -> Result<Vec<BomRow>, String> {
        Self::bom_all(std::slice::from_ref(self))
    }

    /// Bill of materials across an assembly hierarchy, aggregated deterministically by definition.
    pub fn bom_all(assemblies: &[Assembly]) -> Result<Vec<BomRow>, String> {
        let mut totals: BTreeMap<String, u32> = BTreeMap::new();
        for leaf in Self::try_leaves(assemblies)? {
            let count = totals.entry(leaf.definition).or_default();
            *count = count
                .checked_add(leaf.quantity)
                .ok_or_else(|| format!("BOM quantity overflow at {}", leaf.id))?;
        }
        Ok(totals
            .into_iter()
            .map(|(definition, quantity)| BomRow {
                definition,
                quantity,
            })
            .collect())
    }

    /// The leaves of an assembly tree: every occurrence, with the assemblies it sits inside
    /// composed into one placement and a path that names it, with declared mates solved.
    ///
    /// A nested assembly states where its own parts sit; the instance of it states where that
    /// is placed. The leaf's placement is its own inside each parent, and the id reads
    /// `product/sub/lid#1` so a finding, a bill and an edit can tell two instances apart.
    pub fn try_leaves(assemblies: &[Assembly]) -> Result<Vec<Leaf>, String> {
        Self::try_solve_leaves(assemblies).map(|solved| solved.leaves)
    }

    /// The leaves of an assembly tree with each part's local `.placed(...)` transform composed in.
    #[cfg(feature = "std-fs")]
    pub(crate) fn try_leaves_with_part_placements(
        assemblies: &[Assembly],
        part_placements: &BTreeMap<String, Placement>,
    ) -> Result<Vec<Leaf>, String> {
        Self::try_solve_leaves_with_part_placements(assemblies, part_placements)
            .map(|solved| solved.leaves)
    }

    pub(crate) fn try_solve_leaves_with_part_placements(
        assemblies: &[Assembly],
        part_placements: &BTreeMap<String, Placement>,
    ) -> Result<SolvedAssembly, String> {
        let mut solved = Self::try_solve_leaves(assemblies)?;
        for leaf in &mut solved.leaves {
            if let Some(&local) = part_placements.get(&leaf.definition)
                && local != Placement::origin()
            {
                leaf.placement = Placement::compose(leaf.placement, local);
                leaf.local = Placement::compose(leaf.local, local);
            }
        }
        Ok(solved)
    }

    /// Emit one document program for this assembly with solved leaf placements and `doc.mate`
    /// records.
    pub fn program(&self, units: Unit) -> Result<Document, String> {
        let id = DocumentId::new(&self.name)
            .or_else(|_| DocumentId::new("assembly"))
            .map_err(|e| e.to_string())?;
        let mut document = Document::new(id, self.name.clone(), units);
        crate::emit_assemblies_into(
            &mut document,
            std::slice::from_ref(self),
            &|_| None,
            &BTreeMap::new(),
        )?;
        Ok(document)
    }

    pub(crate) fn try_solve_leaves(assemblies: &[Assembly]) -> Result<SolvedAssembly, String> {
        let mut by_name = BTreeMap::new();
        let mut referenced = BTreeSet::new();
        for (index, assembly) in assemblies.iter().enumerate() {
            if !cadio_model::document::is_valid_feature_component(assembly.name()) {
                return Err(format!(
                    "invalid assembly name `{}`: expected one document path component",
                    assembly.name()
                ));
            }
            if by_name.insert(assembly.name(), index).is_some() {
                return Err(format!("duplicate assembly {}", assembly.name()));
            }
            referenced.extend(
                assembly
                    .occurrences
                    .iter()
                    .map(|occ| occ.definition.as_str()),
            );
        }

        // Preserve source order, including repeated uses of the same subassembly.
        let mut visited = BTreeSet::new();
        let mut stack = Vec::new();
        for (index, root) in assemblies.iter().enumerate().rev() {
            if !referenced.contains(root.name()) {
                stack.push((
                    index,
                    0,
                    root.name.clone(),
                    Placement::origin(),
                    1u32,
                    Vec::new(),
                ));
            }
        }
        let mut leaves = Vec::new();
        let mut names = LeafNames::default();
        while let Some((index, start, here, parent, multiplier, mut path)) = stack.pop() {
            visited.insert(index);
            let assembly = &assemblies[index];
            for (i, occ) in assembly.occurrences.iter().enumerate().skip(start) {
                let placed = if path.is_empty() {
                    occ.placement
                } else {
                    occ.placement.then(&parent)
                };
                let quantity = multiplier
                    .checked_mul(occ.quantity)
                    .ok_or_else(|| format!("quantity overflow at {here}"))?;
                validate_placement_and_quantity(placed, quantity)
                    .map_err(|err| format!("{here}/{}: {err}", occ.definition))?;
                if let Some(&inner) = by_name.get(occ.definition.as_str()) {
                    if inner == index || path.iter().any(|&(a, _)| a == inner) {
                        return Err(format!("assembly cycle at {here}/{}", occ.definition));
                    }
                    stack.push((index, i + 1, here.clone(), parent, multiplier, path.clone()));
                    path.push((index, i));
                    stack.push((
                        inner,
                        0,
                        format!("{here}/{}", occ.definition),
                        placed,
                        quantity,
                        path,
                    ));
                    break;
                }
                let mut source = path.clone();
                source.push((index, i));
                leaves.push(Leaf {
                    id: names.next_id(&here, &occ.definition),
                    definition: occ.definition.clone(),
                    placement: placed,
                    local: occ.placement,
                    quantity,
                    at: occ.at.clone(),
                    path: source,
                });
            }
        }
        if let Some((index, _)) = assemblies
            .iter()
            .enumerate()
            .find(|(index, _)| !visited.contains(index))
        {
            return Err(format!(
                "assembly cycle prevents reaching {}",
                assemblies[index].name()
            ));
        }
        // A rule bound to concrete instance paths belongs to the product.
        // Keep the declaring assembly and field index for source edits.
        let mut rules = Vec::with_capacity(assemblies.len());
        for (index, unit) in assemblies.iter().enumerate() {
            let mut product = ProductRules::default();
            if !referenced.contains(unit.name()) {
                product.fits.extend(
                    unit.fits
                        .iter()
                        .cloned()
                        .enumerate()
                        .map(|(i, fit)| ((index, i), fit)),
                );
                product.mates.extend(
                    unit.mates
                        .iter()
                        .cloned()
                        .enumerate()
                        .map(|(i, mate)| ((index, i), mate)),
                );
            }
            rules.push(product);
        }
        for (index, unit) in assemblies.iter().enumerate() {
            if referenced.contains(unit.name()) {
                MountedRules::add_uses(index, unit, assemblies, &leaves, &mut rules)?;
            }
        }
        let driven_by = if rules.iter().all(|r| r.mates.is_empty()) {
            BTreeMap::new()
        } else {
            solve_leaves_with_mates(&mut leaves, assemblies, &rules)?
        };
        Ok(SolvedAssembly {
            leaves,
            driven_by,
            rules,
        })
    }

    /// The same solved records and identities as the standalone assembly program.
    pub fn lower(&self) -> Result<Vec<Record>, String> {
        Ok(self.program(Unit::Millimetre)?.program)
    }
}

pub(crate) struct SolvedAssembly {
    pub leaves: Vec<Leaf>,
    pub driven_by: BTreeMap<String, String>,
    pub rules: Vec<ProductRules>,
}

/// Indices point to the original declarations for source and parameter ownership.
#[derive(Default)]
pub(crate) struct Rules<I> {
    pub fits: Vec<(I, Fit)>,
    pub mates: Vec<(I, Mate)>,
}

type MountedRules = Rules<usize>;
type ProductRules = Rules<(usize, usize)>;

impl MountedRules {
    fn resolve(unit: &Assembly, targets: &BTreeMap<String, Vec<String>>) -> Result<Self, String> {
        let mut rules = Self::default();
        let resolve = |name: &str| {
            targets
                .get(name)
                .or_else(|| targets.get(&format!("{}/{name}", unit.name)))
                .ok_or_else(|| format!("{} has no placement for `{name}`", unit.name))
        };
        for (index, fit) in unit.fits.iter().enumerate() {
            let right = resolve(&fit.b)?;
            for a in resolve(&fit.a)? {
                for b in right {
                    if a == b {
                        return Err(format!("`{a}` cannot be asked to fit to itself"));
                    }
                    rules.fits.push((
                        index,
                        Fit {
                            a: a.clone(),
                            b: b.clone(),
                            ..fit.clone()
                        },
                    ));
                }
            }
        }
        let anchor = |input: &TopologyAnchor| -> Result<TopologyAnchor, String> {
            let [entity] = resolve(&input.entity)?.as_slice() else {
                return Err(format!(
                    "ambiguous mate target `{}` in {}",
                    input.entity, unit.name
                ));
            };
            Ok(TopologyAnchor {
                entity: entity.clone(),
                ..input.clone()
            })
        };
        for (index, mate) in unit.mates.iter().enumerate() {
            let child = anchor(&mate.child)?;
            let id = format!("{}/{}", child.entity, mate.id);
            rules.mates.push((
                index,
                Mate {
                    id,
                    parent: anchor(&mate.parent)?,
                    child,
                    ..mate.clone()
                },
            ));
        }
        Ok(rules)
    }

    // A parent slot identifies one use even when its name and transform repeat.
    fn add_uses(
        index: usize,
        unit: &Assembly,
        assemblies: &[Assembly],
        leaves: &[Leaf],
        products: &mut [ProductRules],
    ) -> Result<(), String> {
        if unit.fits.is_empty() && unit.mates.is_empty() {
            return Ok(());
        }
        let mut uses = BTreeMap::new();
        for leaf in leaves {
            if let Some(depth) = leaf.path.iter().position(|&(owner, _)| owner == index) {
                uses.entry(&leaf.path[..depth])
                    .or_insert_with(Vec::new)
                    .push((leaf, depth));
            }
        }
        if uses.is_empty() {
            return Err(format!(
                "{} declares rules without any placed parts",
                unit.name
            ));
        }
        for (path, group) in uses {
            let rules = &mut products[path[0].0];
            let mut local = LeafNames::default();
            let mut targets = BTreeMap::<String, Vec<String>>::new();
            for (leaf, depth) in group {
                let parent = leaf.path[depth..]
                    .iter()
                    .map(|&(owner, _)| assemblies[owner].name())
                    .collect::<Vec<_>>()
                    .join("/");
                let child = local.next_id(&parent, &leaf.definition);
                targets
                    .entry(leaf.definition.clone())
                    .or_default()
                    .push(leaf.id.clone());
                targets.insert(child, vec![leaf.id.clone()]);
            }
            let mounted = Self::resolve(unit, &targets)?;
            rules
                .fits
                .extend(mounted.fits.into_iter().map(|(i, fit)| ((index, i), fit)));
            rules.mates.extend(
                mounted
                    .mates
                    .into_iter()
                    .map(|(i, mate)| ((index, i), mate)),
            );
        }
        Ok(())
    }
}

fn solve_leaves_with_mates(
    leaves: &mut [Leaf],
    assemblies: &[Assembly],
    rules: &[ProductRules],
) -> Result<BTreeMap<String, String>, String> {
    let base_placements: BTreeMap<String, OccurrencePlacement> = leaves
        .iter()
        .map(|leaf| (leaf.id.clone(), leaf.placement.to_occurrence_placement()))
        .collect();

    let mut resolvable: Vec<AssemblyMate> = Vec::new();
    let mut seen_ids = BTreeSet::new();
    for group in rules {
        for (_, mate) in &group.mates {
            if !seen_ids.insert(mate.id.clone()) {
                return Err(cadio_model::MateError::DuplicateMateId {
                    id: mate.id.clone(),
                }
                .to_string());
            }
            let parent_id = resolve_leaf_entity(leaves, &mate.parent.entity);
            let child_id = resolve_leaf_entity(leaves, &mate.child.entity);
            if base_placements.contains_key(&parent_id) && base_placements.contains_key(&child_id) {
                let mut resolved = mate.to_assembly_mate();
                resolved.parent.entity = parent_id;
                resolved.child.entity = child_id;
                resolvable.push(resolved);
            }
        }
    }

    if resolvable.is_empty() {
        return Ok(BTreeMap::new());
    }

    let mut grounded = Vec::new();
    for asm in assemblies {
        for raw in asm.grounded() {
            let resolved = resolve_leaf_entity(leaves, raw);
            if base_placements.contains_key(&resolved) && !grounded.contains(&resolved) {
                grounded.push(resolved);
            }
        }
    }
    if !grounded.is_empty() {
        seed_ungrounded_components(&resolvable, &mut grounded);
    }

    let solved = solve_kinematic_assembly(&base_placements, &resolvable, &grounded)
        .map_err(|err| err.to_string())?;
    for leaf in leaves.iter_mut() {
        if let Some(&placement) = solved.placements.get(&leaf.id) {
            leaf.placement = Placement::from_occurrence_placement(placement);
            leaf.local = Placement::from_occurrence_placement(
                placement.in_parent_frame(&leaf.frames(assemblies)),
            );
        }
    }
    let driven_by: BTreeMap<String, String> = solved
        .mates
        .into_iter()
        .map(|info| (info.child_entity, info.id))
        .collect();
    Ok(driven_by)
}

pub(crate) fn seed_ungrounded_components(mates: &[AssemblyMate], grounded: &mut Vec<String>) {
    let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut undirected: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for m in mates {
        let p = m.parent.entity.as_str();
        let c = m.child.entity.as_str();
        in_degree.entry(p).or_insert(0);
        *in_degree.entry(c).or_insert(0) += 1;
        undirected.entry(p).or_default().push(c);
        undirected.entry(c).or_default().push(p);
    }

    let explicit: BTreeSet<String> = grounded.iter().cloned().collect();
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut extra: Vec<String> = Vec::new();
    for &start in undirected.keys() {
        if !visited.insert(start) {
            continue;
        }
        let mut comp = vec![start];
        let mut idx = 0;
        while idx < comp.len() {
            let node = comp[idx];
            idx += 1;
            if let Some(neighbors) = undirected.get(node) {
                for &next in neighbors {
                    if visited.insert(next) {
                        comp.push(next);
                    }
                }
            }
        }
        if comp.iter().any(|&n| explicit.contains(n)) {
            continue;
        }
        let mut comp_roots: Vec<&str> = comp
            .iter()
            .copied()
            .filter(|n| in_degree.get(n).copied().unwrap_or(0) == 0)
            .collect();
        comp_roots.sort_unstable();
        if comp_roots.is_empty() {
            let comp_set: BTreeSet<&str> = comp.iter().copied().collect();
            let chosen = mates
                .iter()
                .find_map(|m| comp_set.get(m.parent.entity.as_str()).copied())
                .or_else(|| comp.iter().copied().min());
            if let Some(root) = chosen {
                extra.push(root.to_owned());
            }
        } else {
            extra.extend(comp_roots.into_iter().map(str::to_owned));
        }
    }
    for id in extra {
        if !grounded.contains(&id) {
            grounded.push(id);
        }
    }
}

pub(crate) fn resolve_leaf_entity(leaves: &[Leaf], entity: &str) -> String {
    if leaves.iter().any(|leaf| leaf.id == entity) {
        return entity.to_owned();
    }
    let suffix = format!("/{entity}");
    let mut suffix_matches = leaves.iter().filter(|leaf| leaf.id.ends_with(&suffix));
    if let (Some(first), None) = (suffix_matches.next(), suffix_matches.next()) {
        return first.id.clone();
    }
    let mut def_matches = leaves.iter().filter(|leaf| leaf.definition == entity);
    if let (Some(first), None) = (def_matches.next(), def_matches.next()) {
        return first.id.clone();
    }
    entity.to_owned()
}

fn validate_placement_and_quantity(placement: Placement, quantity: u32) -> Result<(), String> {
    if !(1..=9999).contains(&quantity) {
        return Err(format!(
            "occurrence quantity {quantity} must be between 1 and 9999"
        ));
    }
    if !placement.to_occurrence_placement().is_finite() {
        return Err("origin placement must have finite coordinates and angles".to_owned());
    }
    Ok(())
}

pub(crate) fn expand_linear_pattern(
    definition: &str,
    origin_placement: Placement,
    direction: [f64; 3],
    count: u32,
    spacing: f64,
    quantity_each: u32,
    at: &SourceLocation,
) -> Result<Vec<Occurrence>, String> {
    validate_placement_and_quantity(origin_placement, quantity_each)?;
    let offset = origin_placement.offset();
    let params = PatternLinearParams {
        definition: definition.to_owned(),
        direction,
        count: i64::from(count),
        spacing,
        offset: Some(offset),
        unit: None,
    };
    cadio_model::commands::validate_record(
        PATTERN_LINEAR,
        &serde_json::to_value(&params).map_err(|error| error.to_string())?,
    )?;
    let dir = Vector3::new(direction[0], direction[1], direction[2])
        .normalized()
        .ok_or_else(|| "pattern direction must be finite and non-zero".to_owned())?;

    let mut occurrences = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let step = f64::from(idx) * spacing;
        let placement = Placement::at(
            mm(offset[0] + dir.x * step),
            mm(offset[1] + dir.y * step),
            mm(offset[2] + dir.z * step),
        )
        .turned(origin_placement.turn())
        .tilted(origin_placement.tilt())
        .rolled(origin_placement.roll());
        occurrences.push(Occurrence {
            definition: definition.to_owned(),
            placement,
            quantity: quantity_each,
            at: at.clone(),
        });
    }
    Ok(occurrences)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_circular_pattern(
    definition: &str,
    origin_placement: Placement,
    axis_origin: [f64; 3],
    axis_dir: [f64; 3],
    count: u32,
    angle_degrees: f64,
    quantity_each: u32,
    at: &SourceLocation,
) -> Result<Vec<Occurrence>, String> {
    validate_placement_and_quantity(origin_placement, quantity_each)?;
    let params = PatternCircularParams {
        definition: definition.to_owned(),
        origin: axis_origin,
        axis: axis_dir,
        count: i64::from(count),
        angle_degrees,
        unit: None,
    };
    cadio_model::commands::validate_record(
        PATTERN_CIRCULAR,
        &serde_json::to_value(&params).map_err(|error| error.to_string())?,
    )?;
    let base_offset = origin_placement.offset();
    let base_rel = [
        base_offset[0] - axis_origin[0],
        base_offset[1] - axis_origin[1],
        base_offset[2] - axis_origin[2],
    ];
    let base_rot = placement_matrix(origin_placement);

    let mut occurrences = Vec::with_capacity(count as usize);
    for rot in circular_rotations(axis_dir, count, angle_degrees)? {
        let rotated_rel = mat_vec(rot, base_rel);
        let pos = [
            axis_origin[0] + rotated_rel[0],
            axis_origin[1] + rotated_rel[1],
            axis_origin[2] + rotated_rel[2],
        ];
        let combined = mat_mul(rot, base_rot);
        let (turn, tilt, roll) = matrix_to_euler(combined);
        let placement = Placement::at(mm(pos[0]), mm(pos[1]), mm(pos[2]))
            .turned(turn)
            .tilted(tilt)
            .rolled(roll);
        occurrences.push(Occurrence {
            definition: definition.to_owned(),
            placement,
            quantity: quantity_each,
            at: at.clone(),
        });
    }
    Ok(occurrences)
}

/// The numeric occurrence and its parameter bindings use the same rotation.
pub(crate) fn circular_rotations(
    axis_dir: [f64; 3],
    count: u32,
    angle_degrees: f64,
) -> Result<impl Iterator<Item = [[f64; 3]; 3]>, String> {
    let axis = Vector3::new(axis_dir[0], axis_dir[1], axis_dir[2])
        .normalized()
        .ok_or_else(|| "circular pattern axis must be finite and non-zero".to_owned())?;

    let step_degrees = if count <= 1 {
        0.0
    } else if (angle_degrees.abs() - 360.0).abs() <= 1e-6 {
        angle_degrees / f64::from(count)
    } else {
        angle_degrees / f64::from(count - 1)
    };

    Ok(
        (0..count)
            .map(move |i| axis_angle_matrix(axis, (f64::from(i) * step_degrees).to_radians())),
    )
}

fn placement_matrix(placement: Placement) -> [[f64; 3]; 3] {
    let (a, b, g) = (
        placement.turn().to_radians(),
        placement.tilt().to_radians(),
        placement.roll().to_radians(),
    );
    let (sa, ca, sb, cb, sg, cg) = (a.sin(), a.cos(), b.sin(), b.cos(), g.sin(), g.cos());
    [
        [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
        [cb * sa, cb * ca, -sb],
        [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
    ]
}

fn axis_angle_matrix(axis: Vector3, theta: f64) -> [[f64; 3]; 3] {
    let (s, c) = theta.sin_cos();
    let omc = 1.0 - c;
    let (x, y, z) = (axis.x, axis.y, axis.z);
    [
        [c + x * x * omc, x * y * omc - z * s, x * z * omc + y * s],
        [y * x * omc + z * s, c + y * y * omc, y * z * omc - x * s],
        [z * x * omc - y * s, z * y * omc + x * s, c + z * z * omc],
    ]
}

fn mat_vec(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for col in 0..3 {
            out[row][col] = (0..3).map(|k| a[row][k] * b[k][col]).sum();
        }
    }
    out
}

fn matrix_to_euler(m: [[f64; 3]; 3]) -> (f64, f64, f64) {
    let (spin, tilt, roll) = OccurrencePlacement::angles_from_rotation_matrix(m);
    (clean_zero(spin), clean_zero(tilt), clean_zero(roll))
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}
