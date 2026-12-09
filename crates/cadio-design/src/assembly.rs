//! An assembly: where a design's parts sit, how many of them, how two of them fit, and how
//! occurrences mate.
//!
//! The five commands a part writes build bodies. An assembly writes `doc.occurrence`, `doc.fit`,
//! and `doc.mate` records beside them — which state no geometry: a definition can be placed
//! several times, at different positions, and the bill of materials is counted from those
//! placements rather than entered. See `docs/adr/0028-an-assembly-is-stated-beside-its-parts.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::Location;

use cadio_model::commands::{
    FIT, FitParams, MATE, MateParams, OCCURRENCE, OccurrenceParams, PATTERN_CIRCULAR,
    PATTERN_LINEAR, PatternCircularParams, PatternLinearParams,
};
use cadio_model::{
    AssemblyMate, Document, DocumentId, MateKind, OccurrencePlacement, Record, SourceLocation,
    TopologyAnchor, Unit, Vector3, solve_mate_tree,
};

use crate::placement::Placement;
use crate::unit::{Length, Millimetre, mm};

/// One definition placed at the bottom of an assembly tree: where it sits, and how many.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    /// The path that names this instance: `product/sub/lid#1`.
    pub id: String,
    /// The part it is an instance of.
    pub definition: String,
    /// Where it sits, with every parent's placement composed in.
    pub placement: Placement,
    /// How many of it are there.
    pub quantity: u32,
    /// The statement that placed it, so a finding about it reveals the line.
    pub at: SourceLocation,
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
}

impl Assembly {
    /// An assembly with nothing placed yet.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            occurrences: Vec::new(),
            fits: Vec::new(),
            mates: Vec::new(),
        }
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
        let offset = placement.offset();
        let params = OccurrenceParams {
            definition: definition.to_owned(),
            x: offset[0],
            y: offset[1],
            z: offset[2],
            spin: placement.turn(),
            tilt: placement.tilt(),
            roll: placement.roll(),
            quantity: i64::from(quantity),
            unit: None,
        };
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
    pub fn bom(&self) -> Vec<BomRow> {
        Self::bom_all(std::slice::from_ref(self))
    }

    /// Bill of materials across an assembly hierarchy, aggregated deterministically by definition.
    pub fn bom_all(assemblies: &[Assembly]) -> Vec<BomRow> {
        let mut totals: BTreeMap<String, u32> = BTreeMap::new();
        for leaf in Self::leaves(assemblies) {
            *totals.entry(leaf.definition).or_insert(0) += leaf.quantity;
        }
        totals
            .into_iter()
            .map(|(definition, quantity)| BomRow {
                definition,
                quantity,
            })
            .collect()
    }

    /// The leaves of an assembly tree: every occurrence, with the assemblies it sits inside
    /// composed into one placement and a path that names it, with declared mates solved.
    ///
    /// A nested assembly states where its own parts sit; the instance of it states where that
    /// is placed. The leaf's placement is its own inside each parent, and the id reads
    /// `product/sub/lid#1` so a finding, a bill and an edit can tell two instances apart.
    pub fn leaves(assemblies: &[Assembly]) -> Vec<Leaf> {
        match Self::try_solve_leaves(assemblies) {
            Ok((leaves, _)) => leaves,
            Err(_) => Self::raw_leaves(assemblies),
        }
    }

    /// Expand and solve all assembly leaves against declared mates, returning an error if
    /// cross-assembly mate definitions conflict or form a cycle.
    pub fn try_leaves(assemblies: &[Assembly]) -> Result<Vec<Leaf>, String> {
        Self::try_solve_leaves(assemblies).map(|(leaves, _)| leaves)
    }

    /// Emit one document program for this assembly with solved leaf placements and `doc.mate`
    /// records.
    pub fn program(&self, units: Unit) -> Document {
        let id = DocumentId::new(&self.name)
            .unwrap_or_else(|_| DocumentId::new("assembly").expect("valid fallback assembly id"));
        let mut document = Document::new(id, self.name.clone(), units);
        crate::emit_assemblies_into(&mut document, std::slice::from_ref(self), &|_| None);
        document
    }

    fn raw_leaves(assemblies: &[Assembly]) -> Vec<Leaf> {
        fn expand(
            assembly: &Assembly,
            by_name: &BTreeMap<String, &Assembly>,
            path: &str,
            parent: Option<&Placement>,
            seen: &mut BTreeMap<(String, String), usize>,
            leaves: &mut Vec<Leaf>,
        ) {
            for occurrence in &assembly.occurrences {
                let placed = match parent {
                    Some(parent) => occurrence.placement.then(parent),
                    None => occurrence.placement,
                };
                let here = if path.is_empty() {
                    assembly.name.to_owned()
                } else {
                    format!("{path}/{}", assembly.name)
                };
                if let Some(inner) = by_name.get(&occurrence.definition) {
                    expand(inner, by_name, &here, Some(&placed), seen, leaves);
                    continue;
                }
                let count = seen
                    .entry((here.clone(), occurrence.definition.clone()))
                    .or_insert(0);
                *count += 1;
                leaves.push(Leaf {
                    id: format!(
                        "{}/{}/{}#{}",
                        path, assembly.name, occurrence.definition, count
                    )
                    .trim_start_matches('/')
                    .to_owned(),
                    definition: occurrence.definition.clone(),
                    placement: placed,
                    quantity: occurrence.quantity,
                    at: occurrence.at.clone(),
                });
            }
        }
        let by_name: BTreeMap<String, &Assembly> = assemblies
            .iter()
            .map(|assembly| (assembly.name().to_owned(), assembly))
            .collect();
        let mut leaves = Vec::new();
        let mut seen = BTreeMap::new();
        for assembly in assemblies {
            // A nested assembly is reached through its parent, not emitted on its own.
            if assemblies.iter().any(|other| {
                other
                    .occurrences
                    .iter()
                    .any(|occurrence| occurrence.definition == assembly.name)
            }) {
                continue;
            }
            expand(assembly, &by_name, "", None, &mut seen, &mut leaves);
        }
        leaves
    }

    pub(crate) fn try_solve_leaves(
        assemblies: &[Assembly],
    ) -> Result<(Vec<Leaf>, BTreeMap<String, String>), String> {
        let mut leaves = Self::raw_leaves(assemblies);
        let total_mates: usize = assemblies.iter().map(|a| a.mates.len()).sum();
        if total_mates == 0 {
            return Ok((leaves, BTreeMap::new()));
        }
        solve_leaves_with_mates(&mut leaves, assemblies)
    }

    /// The records the assembly writes: one per placement, one per fit, and one per mate.
    ///
    /// An occurrence's id is its assembly, its definition and the place in the list, so a second
    /// instance of one definition is its own identity — the property a bill of materials and an
    /// edit both need.
    pub fn lower(&self) -> Vec<Record> {
        let solved = Self::leaves(std::slice::from_ref(self));
        let has_matching_leaves = solved.len() == self.occurrences.len();
        let mut records =
            Vec::with_capacity(self.occurrences.len() + self.fits.len() + self.mates.len());
        for (index, occurrence) in self.occurrences.iter().enumerate() {
            let placement = if has_matching_leaves {
                solved[index].placement
            } else {
                occurrence.placement
            };
            let offset = placement.offset();
            let params = OccurrenceParams {
                definition: occurrence.definition.clone(),
                x: offset[0],
                y: offset[1],
                z: offset[2],
                spin: placement.turn(),
                tilt: placement.tilt(),
                roll: placement.roll(),
                quantity: i64::from(occurrence.quantity),
                unit: None,
            };
            records.push(
                Record::new(
                    format!("{}/{}#{index}", self.name, occurrence.definition),
                    OCCURRENCE,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(occurrence.at.clone()),
            );
        }
        for (index, fit) in self.fits.iter().enumerate() {
            let params = FitParams {
                a: fit.a.clone(),
                b: fit.b.clone(),
                declared: fit.declared,
                tolerance: fit.tolerance,
            };
            records.push(
                Record::new(
                    format!("{}/fit#{index}", self.name),
                    FIT,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(fit.at.clone()),
            );
        }
        for (index, mate) in self.mates.iter().enumerate() {
            let params = MateParams {
                id: mate.id.clone(),
                parent: mate.parent.clone(),
                child: mate.child.clone(),
                kind: mate.kind.clone(),
            };
            records.push(
                Record::new(
                    format!("{}/mate#{index}", self.name),
                    MATE,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(mate.at.clone()),
            );
        }
        records
    }
}

pub(crate) fn solve_leaves_with_mates(
    leaves: &mut [Leaf],
    assemblies: &[Assembly],
) -> Result<(Vec<Leaf>, BTreeMap<String, String>), String> {
    let base_placements: BTreeMap<String, OccurrencePlacement> = leaves
        .iter()
        .map(|leaf| (leaf.id.clone(), leaf.placement.to_occurrence_placement()))
        .collect();

    let mut resolvable: Vec<AssemblyMate> = Vec::new();
    let mut seen_ids = BTreeSet::new();
    for assembly in assemblies {
        for mate in &assembly.mates {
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
        return Ok((leaves.to_vec(), BTreeMap::new()));
    }

    let solved = solve_mate_tree(&base_placements, &resolvable).map_err(|err| err.to_string())?;
    for leaf in leaves.iter_mut() {
        if let Some(&placement) = solved.placements.get(&leaf.id) {
            leaf.placement = Placement::from_occurrence_placement(placement);
        }
    }
    let driven_by: BTreeMap<String, String> = solved
        .mates
        .into_iter()
        .map(|info| (info.child_entity, info.id))
        .collect();
    Ok((leaves.to_vec(), driven_by))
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
    if !(1..=9999).contains(&i64::from(quantity)) {
        return Err(cadio_model::OccurrenceError::BadQuantity {
            quantity: i64::from(quantity),
        }
        .to_string());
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

    let base_offset = origin_placement.offset();
    let base_rel = [
        base_offset[0] - axis_origin[0],
        base_offset[1] - axis_origin[1],
        base_offset[2] - axis_origin[2],
    ];
    let base_rot = placement_matrix(origin_placement);

    let mut occurrences = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let theta = (f64::from(idx) * step_degrees).to_radians();
        let rot = axis_angle_matrix(axis, theta);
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
    let sb = (-m[1][2]).clamp(-1.0, 1.0);
    let tilt = sb.asin();
    let cb = tilt.cos();
    let (turn, roll) = if cb.abs() > 1e-12 {
        (m[1][0].atan2(m[1][1]), m[0][2].atan2(m[2][2]))
    } else if sb > 0.0 {
        (0.0, m[0][1].atan2(m[0][0]))
    } else {
        (0.0, (-m[0][1]).atan2(m[0][0]))
    };
    (
        clean_zero(turn.to_degrees()),
        clean_zero(tilt.to_degrees()),
        clean_zero(roll.to_degrees()),
    )
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}
