//! Read definition geometry and compose assembly usage placements in the source graph.
use super::*;

pub(super) type RepresentationOwners = BTreeMap<u64, BTreeSet<u64>>;

impl Part21 {
    /// Resolve the product definitions whose shape is given by each representation.
    /// An untransformed relationship can connect a product's shape to its detailed B-Rep.
    fn representation_owners(&self) -> Result<RepresentationOwners, StepError> {
        let mut neighbors: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        let mut bindings = Vec::new();
        for (kind, args) in self.records.values() {
            match kind.as_str() {
                "SHAPE_DEFINITION_REPRESENTATION" => {
                    let items = arguments_of(inside(args));
                    if let [shape, representation] = items[..]
                        && let (Ok(shape), Ok(rep)) =
                            (reference_of(shape), reference_of(representation))
                        && let Some((kind, args)) = self.records.get(&shape)
                        && kind == "PRODUCT_DEFINITION_SHAPE"
                        && let Ok(items) = named(args, 2)
                        && let Ok(pd) = reference_of(items[1])
                    {
                        bindings.push((rep, pd));
                    }
                }
                "REPRESENTATION_RELATIONSHIP" | "SHAPE_REPRESENTATION_RELATIONSHIP" => {
                    if let Ok(items) = named(args, 3)
                        && let (Ok(a), Ok(b)) = (reference_of(items[1]), reference_of(items[2]))
                    {
                        neighbors.entry(a).or_default().push(b);
                        neighbors.entry(b).or_default().push(a);
                    }
                }
                _ => {}
            }
        }
        // Resolve direct bindings before expanding any links. When both ends
        // are bound, a shape can use a more specific detail, but the detail
        // does not acquire its user's geometry. Peer bindings stay separate.
        let is_generic = |id: u64| {
            self.records
                .get(&id)
                .is_some_and(|(kind, _)| kind == "SHAPE_REPRESENTATION")
        };
        let bound: BTreeSet<_> = bindings.iter().map(|&(id, _)| id).collect();
        let mut pending = Vec::new();
        for (rep, pd) in bindings {
            pending.push((rep, pd));
            for &detail in neighbors.get(&rep).into_iter().flatten() {
                if !bound.contains(&detail) || (is_generic(rep) && !is_generic(detail)) {
                    pending.push((detail, pd));
                }
            }
        }

        // Walk longer sheet and wire paths without crossing another product's
        // binding or taking a sibling solid through a shared representation.
        let anchored: BTreeSet<_> = pending.iter().map(|&(id, _)| id).collect();
        let mut owners = RepresentationOwners::new();
        while let Some((id, pd)) = pending.pop() {
            if !owners.entry(id).or_default().insert(pd) {
                continue;
            }
            if !anchored.contains(&id)
                && let Some((kind, items)) = self.shape_items(id)?
                && items
                    .iter()
                    .any(|item| self.solid_shells.contains_key(item))
            {
                return Err(StepError::Unsupported(format!(
                    "linked {kind} #{id} has solids without a product definition"
                )));
            }
            for &next in neighbors.get(&id).into_iter().flatten() {
                if !anchored.contains(&next) {
                    pending.push((next, pd));
                }
            }
        }
        Ok(owners)
    }

    fn shape_items(&self, rep_id: u64) -> Result<Option<(&str, Vec<u64>)>, StepError> {
        let (name, args) = self
            .records
            .get(&rep_id)
            .ok_or_else(|| Self::missing(rep_id, "shape representation"))?;
        if !matches!(
            name.as_str(),
            "SHAPE_REPRESENTATION"
                | "ADVANCED_BREP_SHAPE_REPRESENTATION"
                | "MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                | "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                | "GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION"
        ) {
            return Ok(None);
        }
        let items = named(args, 2)
            .and_then(|args| references_of(args[0]))
            .map_err(|what| StepError::Unsupported(format!("{name} #{rep_id}: {what}")))?;
        Ok(Some((name, items)))
    }

    // A part may bind several representations directly or through untransformed
    // relationships. Use the same ownership graph as the occurrence transforms.
    fn definition_shape(
        &self,
        definition: u64,
        owners: &RepresentationOwners,
    ) -> Result<Option<DefinitionShape>, StepError> {
        let mut seen = BTreeSet::new();
        let mut shells = Vec::new();
        let mut solid_rep = None;
        let mut fallback = None;
        for (&rep_id, definitions) in owners {
            if !definitions.contains(&definition) {
                continue;
            }
            let Some((name, items)) = self.shape_items(rep_id)? else {
                continue;
            };
            for &item in &items {
                if let Some(boundary) = self.solid_shells.get(&item) {
                    let first = *solid_rep.get_or_insert(rep_id);
                    // One shell build has one scale. Different parts can still
                    // use different units, but never rescale a sibling silently.
                    if first != rep_id
                        && self.rep_length_unit(first)? != self.rep_length_unit(rep_id)?
                    {
                        return Err(StepError::Unsupported(format!(
                            "PRODUCT_DEFINITION #{definition} has solids in different length units in representations #{first} and #{rep_id}"
                        )));
                    }
                    if seen.insert(item) {
                        shells.extend_from_slice(boundary);
                    }
                } else if name == "ADVANCED_BREP_SHAPE_REPRESENTATION"
                    && !self.placements.contains_key(&item)
                {
                    return Err(StepError::Unsupported(format!(
                        "{name} #{rep_id} has no supported solid or placement for item #{item}"
                    )));
                }
            }
            if solid_rep.is_none() && fallback.is_none() {
                fallback = self.surface_or_wire_shape(rep_id, name, &items);
            }
        }
        // A shared representation alone does not identify the whole part.
        Ok(match solid_rep {
            Some(rep) => Some(DefinitionShape::Shells(rep, definition, shells, false)),
            None => fallback,
        })
    }

    /// Whether `definition` only binds generic `SHAPE_REPRESENTATION`(s) whose items are all
    /// placements (`AXIS2_PLACEMENT_3D`), i.e. an empty/reference subcomponent with zero geometry.
    fn is_empty_placement_only_definition(
        &self,
        definition: u64,
        owners: &RepresentationOwners,
    ) -> Result<bool, StepError> {
        let mut saw_shape_rep = false;
        for (&rep_id, definitions) in owners {
            if !definitions.contains(&definition) {
                continue;
            }
            let Some((name, items)) = self.shape_items(rep_id)? else {
                continue;
            };
            if name != "SHAPE_REPRESENTATION" {
                return Ok(false);
            }
            if !items.iter().all(|item| self.placements.contains_key(item)) {
                return Ok(false);
            }
            saw_shape_rep = true;
        }
        Ok(saw_shape_rep)
    }

    fn surface_or_wire_shape(
        &self,
        rep_id: u64,
        name: &str,
        items: &[u64],
    ) -> Option<DefinitionShape> {
        for &item in items {
            if let Some(shells) = self.surface_model_shells.get(&item) {
                return Some(DefinitionShape::Shells(rep_id, item, shells.clone(), true));
            }
            if let Some(wire_items) = self.wire_sets.get(&item) {
                return Some(DefinitionShape::Wire(rep_id, item, wire_items.clone()));
            }
        }
        if name == "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION" {
            let direct_shells: Vec<_> = items
                .iter()
                .copied()
                .filter(|item| {
                    self.shells.contains_key(item) || self.oriented_shells.contains_key(item)
                })
                .collect();
            if !direct_shells.is_empty() {
                return Some(DefinitionShape::Shells(rep_id, rep_id, direct_shells, true));
            }
        }
        None
    }

    pub(super) fn assembly_with_diagnostic(
        &self,
        unit: Unit,
    ) -> Result<(Assembly, StepSewingDiagnostic), StepError> {
        let unsupported = |what: String| StepError::Unsupported(what);
        let mut children_by_parent: BTreeMap<u64, Vec<(u64, u64, String)>> = BTreeMap::new();
        let mut child_nodes: BTreeSet<u64> = BTreeSet::new();
        let mut usage_ids = BTreeSet::new();
        for (number, (name, arguments)) in &self.records {
            if name != "NEXT_ASSEMBLY_USAGE_OCCURRENCE" {
                continue;
            }
            let items = named(arguments, 4).map_err(|what| {
                unsupported(format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE #{number}: {what}"))
            })?;
            let usage_id = unquoted(named_item(arguments));
            let parent = reference_of(items[2]).map_err(|what| {
                unsupported(format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE #{number}: {what}"))
            })?;
            let child = reference_of(items[3]).map_err(|what| {
                unsupported(format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE #{number}: {what}"))
            })?;
            if usage_id.is_empty() || !usage_ids.insert((parent, usage_id.clone())) {
                return Err(unsupported(format!(
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE #{number} has an empty or duplicate identifier under its parent"
                )));
            }
            children_by_parent
                .entry(parent)
                .or_default()
                .push((*number, child, usage_id));
            child_nodes.insert(child);
        }
        // A context-dependent shape is an assembly declaration even if its usage was lost.
        for (number, (kind, args)) in &self.records {
            if kind != "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION" {
                continue;
            }
            let usage = arguments_of(inside(args))
                .get(1)
                .and_then(|shape| reference_of(shape).ok())
                .and_then(|pds| self.records.get(&pds))
                .filter(|(kind, _)| kind == "PRODUCT_DEFINITION_SHAPE")
                .and_then(|(_, args)| named(args, 2).ok())
                .and_then(|items| reference_of(items[1]).ok())
                .and_then(|usage| self.records.get(&usage));
            if !matches!(usage, Some((kind, _)) if kind == "NEXT_ASSEMBLY_USAGE_OCCURRENCE") {
                return Err(unsupported(format!(
                    "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION #{number} has no assembly usage"
                )));
            }
        }
        if children_by_parent.is_empty() {
            return Err(StepError::NoAssembly);
        }

        // Detect any cycle in the assembly product graph before traversing.
        let mut visiting: BTreeSet<u64> = BTreeSet::new();
        let mut visited: BTreeSet<u64> = BTreeSet::new();
        for &parent in children_by_parent.keys() {
            detect_assembly_cycle(parent, &children_by_parent, &mut visiting, &mut visited)?;
        }

        let roots: Vec<u64> = children_by_parent
            .keys()
            .copied()
            .filter(|parent| !child_nodes.contains(parent))
            .collect();
        if roots.is_empty() {
            return Err(unsupported(
                "cyclic assembly reference: no root product definition exists".to_owned(),
            ));
        }

        let owners = self.representation_owners()?;
        let mut products = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for pd in child_nodes.iter().copied().chain(roots.iter().copied()) {
            let product = self.product_identity(pd)?;
            *counts.entry(product.0.clone()).or_insert(0usize) += 1;
            products.insert(pd, product);
        }
        // A unique source tuple is already the stable key for links and
        // usage paths. Shared tuples first disambiguate by graph role; if multiple
        // distinct leaves/subassemblies still share a tuple (common in MCAD/ECAD
        // STEP exports), disambiguate by record-number-independent canonical usage path
        // ONLY when their owned shape representations are non-empty and pairwise disjoint.
        let mut by_role_id: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        for (&pd, (identity, _)) in &mut products {
            if counts[identity] > 1 {
                let role = if !child_nodes.contains(&pd) {
                    "root"
                } else if children_by_parent.contains_key(&pd) {
                    "assembly"
                } else {
                    "part"
                };
                *identity = format!("{role}:{identity}");
            }
            by_role_id.entry(identity.clone()).or_default().push(pd);
        }
        let mut pd_reps: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
        for (&rep_id, defs) in &owners {
            for &pd in defs {
                pd_reps.entry(pd).or_default().insert(rep_id);
            }
        }
        let mut canonical_paths: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        if by_role_id.values().any(|group| group.len() > 1) {
            fn collect_paths(
                node: u64,
                path: &mut Vec<String>,
                children_by_parent: &BTreeMap<u64, Vec<(u64, u64, String)>>,
                canonical: &mut BTreeMap<u64, Vec<String>>,
            ) {
                canonical
                    .entry(node)
                    .and_modify(|best| {
                        if *path < *best {
                            *best = path.clone();
                        }
                    })
                    .or_insert_with(|| path.clone());
                if let Some(children) = children_by_parent.get(&node) {
                    for (_, child, usage_id) in children {
                        path.push(usage_id.clone());
                        collect_paths(*child, path, children_by_parent, canonical);
                        path.pop();
                    }
                }
            }
            for &root in &roots {
                let mut path = vec![products[&root].0.clone()];
                collect_paths(root, &mut path, &children_by_parent, &mut canonical_paths);
            }
        }
        let mut claimed = BTreeSet::new();
        for (base_id, group) in by_role_id {
            if group.len() == 1 {
                claimed.insert(base_id);
                continue;
            }
            let mut seen_reps = BTreeSet::new();
            for &pd in &group {
                let Some(reps) = pd_reps.get(&pd) else {
                    return Err(unsupported(format!(
                        "ambiguous source product identity for PRODUCT_DEFINITION #{pd}"
                    )));
                };
                if reps.is_empty() || reps.iter().any(|r| !seen_reps.insert(*r)) {
                    return Err(unsupported(format!(
                        "ambiguous source product identity for PRODUCT_DEFINITION #{pd}"
                    )));
                }
            }
            for &pd in &group {
                let Some(path) = canonical_paths.get(&pd).filter(|p| p.len() > 1) else {
                    return Err(unsupported(format!(
                        "ambiguous source product identity for PRODUCT_DEFINITION #{pd}"
                    )));
                };
                let suffix: String = path
                    .iter()
                    .skip(1)
                    .map(|seg| format!("{}:{seg}", seg.len()))
                    .collect();
                let disambiguated = format!("{base_id}@{suffix}");
                if !claimed.insert(disambiguated.clone()) {
                    return Err(unsupported(format!(
                        "ambiguous source product identity for PRODUCT_DEFINITION #{pd}"
                    )));
                }
                if let Some((identity, _)) = products.get_mut(&pd) {
                    *identity = disambiguated;
                }
            }
        }
        let mut part_cache: BTreeMap<(u64, u64), (Body, StepSewingDiagnostic)> = BTreeMap::new();
        let mut total_edges = 0usize;
        let mut paired_edges = 0usize;
        let mut open_edges = 0usize;
        let mut all_closed = true;
        let mut warnings = self.omitted.clone();
        let mut seen_parts = BTreeSet::new();
        let mut instances = Vec::new();

        let identity_rot = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let identity_pos = [0.0, 0.0, 0.0];

        struct WalkCtx<'a> {
            part: &'a Part21,
            unit: Unit,
            children_by_parent: &'a BTreeMap<u64, Vec<(u64, u64, String)>>,
            owners: &'a RepresentationOwners,
            products: &'a BTreeMap<u64, (String, String)>,
            part_cache: &'a mut BTreeMap<(u64, u64), (Body, StepSewingDiagnostic)>,
            total_edges: &'a mut usize,
            paired_edges: &'a mut usize,
            open_edges: &'a mut usize,
            all_closed: &'a mut bool,
            warnings: &'a mut Vec<String>,
            seen_parts: &'a mut BTreeSet<(u64, u64)>,
            instances: &'a mut Vec<Instance>,
            skipped_empty_leaves: &'a mut Vec<(u64, String)>,
            used_solid_shells: &'a mut BTreeSet<u64>,
        }

        fn walk(
            ctx: &mut WalkCtx<'_>,
            node_pd: u64,
            parent_rot: [[f64; 3]; 3],
            parent_pos: [f64; 3],
            usage_path: &mut Vec<String>,
            parents: &mut Vec<cadio_model::AssemblyFrame>,
        ) -> Result<(), StepError> {
            let children = ctx.children_by_parent.get(&node_pd);
            let (product_id, name) = &ctx.products[&node_pd];
            if let Some(shape) = ctx.part.definition_shape(node_pd, ctx.owners)? {
                let body = {
                    let (rep_id, cache_key) = match &shape {
                        DefinitionShape::Shells(rep_id, key, _, _) => (*rep_id, *key),
                        DefinitionShape::Wire(rep_id, key, _) => (*rep_id, *key),
                    };
                    let part_key = (rep_id, cache_key);
                    if let Some((cached, _)) = ctx.part_cache.get(&part_key) {
                        cached.clone()
                    } else {
                        let rep_scale =
                            millimetres_per(ctx.unit) / ctx.part.rep_length_unit(rep_id)?;
                        let (built_body, diag) = match shape {
                            DefinitionShape::Shells(_, _, shell_refs, false) => {
                                ctx.used_solid_shells.extend(shell_refs.iter().copied());
                                match ctx.part.build_solid_shells_with_scale(
                                    ctx.unit,
                                    rep_scale,
                                    &shell_refs,
                                ) {
                                    Ok((valid_body, import_warnings)) => {
                                        let mut d = diagnose_body(&valid_body);
                                        d.warnings.extend(import_warnings);
                                        (valid_body, d)
                                    }
                                    Err(_) => {
                                        let (mut raw, import_warnings) =
                                            ctx.part.build_shells_with_scale_and_warnings(
                                                ctx.unit,
                                                rep_scale,
                                                &shell_refs,
                                            )?;
                                        prune_unused_entities(&mut raw);
                                        let mut d = diagnose_body(&raw);
                                        d.warnings.extend(import_warnings);
                                        if d.open_edges > 0 {
                                            raw.kind = BodyKind::Sheet;
                                        }
                                        d.closed = false;
                                        (raw, d)
                                    }
                                }
                            }
                            DefinitionShape::Shells(_, _, shell_refs, true) => {
                                let (mut raw, import_warnings) =
                                    ctx.part.build_shells_with_scale_and_warnings(
                                        ctx.unit,
                                        rep_scale,
                                        &shell_refs,
                                    )?;
                                prune_unused_entities(&mut raw);
                                raw.kind = BodyKind::Sheet;
                                let mut d = diagnose_body(&raw);
                                d.warnings.extend(import_warnings);
                                d.closed = false;
                                (raw, d)
                            }
                            DefinitionShape::Wire(_, _, item_refs) => {
                                let (raw, import_warnings) = ctx
                                    .part
                                    .build_wire_with_scale_and_warnings(rep_scale, &item_refs)?;
                                let mut d = diagnose_body(&raw);
                                d.warnings.extend(import_warnings);
                                (raw, d)
                            }
                        };
                        if ctx.seen_parts.insert(part_key) {
                            *ctx.total_edges += diag.total_edges;
                            *ctx.paired_edges += diag.paired_edges;
                            *ctx.open_edges += diag.open_edges;
                            *ctx.all_closed &= diag.closed;
                            ctx.warnings.extend(diag.warnings.clone());
                        }
                        ctx.part_cache.insert(part_key, (built_body.clone(), diag));
                        built_body
                    }
                };
                let (spin, tilt, roll) = decompose_euler_zyx(parent_rot, node_pd)?;
                let [x, y, z] = parent_pos;
                ctx.instances.push(Instance {
                    name: if children.is_some() {
                        "SOLID".into()
                    } else {
                        name.clone()
                    },
                    parents: parents.clone(),
                    product_id: product_id.clone(),
                    usage_path: usage_path.clone(),
                    placement: OccurrencePlacement {
                        x,
                        y,
                        z,
                        spin,
                        tilt,
                        roll,
                    },
                    body,
                });
            } else if children.is_none() {
                if ctx
                    .part
                    .is_empty_placement_only_definition(node_pd, ctx.owners)?
                {
                    ctx.skipped_empty_leaves.push((node_pd, name.clone()));
                } else {
                    return Err(StepError::Unsupported(format!(
                        "PRODUCT_DEFINITION #{node_pd} ({name}) has no supported shape representation"
                    )));
                }
            }
            let Some(edges) = children else { return Ok(()) };
            for (usage, child, usage_id) in edges {
                usage_path.push(usage_id.clone());
                let (local_pos, local_rot, transform_id) = ctx
                    .part
                    .transform_of(*usage, node_pd, *child, ctx.owners, ctx.unit)?;
                let world_rot = multiply(parent_rot, local_rot);
                let world_pos = [
                    parent_pos[0]
                        + parent_rot[0][0] * local_pos[0]
                        + parent_rot[0][1] * local_pos[1]
                        + parent_rot[0][2] * local_pos[2],
                    parent_pos[1]
                        + parent_rot[1][0] * local_pos[0]
                        + parent_rot[1][1] * local_pos[1]
                        + parent_rot[1][2] * local_pos[2],
                    parent_pos[2]
                        + parent_rot[2][0] * local_pos[0]
                        + parent_rot[2][1] * local_pos[1]
                        + parent_rot[2][2] * local_pos[2],
                ];
                let branch = ctx.children_by_parent.contains_key(child);
                if branch {
                    let (spin, tilt, roll) = decompose_euler_zyx(local_rot, transform_id)?;
                    let [x, y, z] = local_pos;
                    let (product, name) = &ctx.products[child];
                    parents.push(cadio_model::AssemblyFrame {
                        quantity: 1,
                        product: product.clone(),
                        name: name.clone(),
                        usage: usage_id.clone(),
                        placement: OccurrencePlacement {
                            x,
                            y,
                            z,
                            spin,
                            tilt,
                            roll,
                        },
                    });
                }
                walk(ctx, *child, world_rot, world_pos, usage_path, parents)?;
                if branch {
                    parents.pop();
                }
                usage_path.pop();
            }
            Ok(())
        }

        let mut skipped_empty_leaves = Vec::new();
        let mut used_solid_shells = BTreeSet::new();
        let mut walk_ctx = WalkCtx {
            part: self,
            unit,
            children_by_parent: &children_by_parent,
            owners: &owners,
            products: &products,
            part_cache: &mut part_cache,
            total_edges: &mut total_edges,
            paired_edges: &mut paired_edges,
            open_edges: &mut open_edges,
            all_closed: &mut all_closed,
            warnings: &mut warnings,
            seen_parts: &mut seen_parts,
            instances: &mut instances,
            skipped_empty_leaves: &mut skipped_empty_leaves,
            used_solid_shells: &mut used_solid_shells,
        };

        for root in roots {
            walk(
                &mut walk_ctx,
                root,
                identity_rot,
                identity_pos,
                &mut vec![products[&root].0.clone()],
                &mut vec![cadio_model::AssemblyFrame {
                    quantity: 1,
                    product: products[&root].0.clone(),
                    name: products[&root].1.clone(),
                    usage: products[&root].0.clone(),
                    placement: OccurrencePlacement::at_origin(),
                }],
            )?;
        }

        // Only tolerate empty placement-only placeholder leaves when the assembly still delivers
        // real geometry and leaves no unreferenced solid shells orphaned by a broken link.
        if !skipped_empty_leaves.is_empty() {
            let has_orphaned_solids = self
                .solid_shells
                .values()
                .flatten()
                .any(|shell_id| !used_solid_shells.contains(shell_id));
            if instances.is_empty() || has_orphaned_solids {
                let (node_pd, name) = &skipped_empty_leaves[0];
                return Err(StepError::Unsupported(format!(
                    "PRODUCT_DEFINITION #{node_pd} ({name}) has no supported shape representation"
                )));
            }
        }

        let diagnostic = StepSewingDiagnostic {
            total_edges,
            paired_edges,
            open_edges,
            closed: all_closed && open_edges == 0 && total_edges > 0,
            warnings,
        };
        // Part 21 record numbers are arbitrary. Stable traversal order also keeps document
        // occurrence numbers unchanged when an author rewrites the same product graph.
        instances.sort_by(|a, b| a.usage_path.cmp(&b.usage_path));
        Ok((Assembly { instances, unit }, diagnostic))
    }

    /// Resolve product identity through the STEP definition chain. The length prefixes keep
    /// different identifier tuples distinct even when their text contains a separator.
    fn product_identity(&self, pd: u64) -> Result<(String, String), StepError> {
        let read = || -> Option<(String, String)> {
            let (kind, args) = self.records.get(&pd)?;
            if kind != "PRODUCT_DEFINITION" {
                return None;
            }
            let definition = unquoted(named_item(args));
            let formation_ref = reference_of(named(args, 3).ok()?[1]).ok()?;
            let (kind, args) = self.records.get(&formation_ref)?;
            if !matches!(
                kind.as_str(),
                "PRODUCT_DEFINITION_FORMATION"
                    | "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"
            ) {
                return None;
            }
            let formation = unquoted(named_item(args));
            let product_ref = reference_of(named(args, 2).ok()?[1]).ok()?;
            let (kind, args) = self.records.get(&product_ref)?;
            if kind != "PRODUCT" {
                return None;
            }
            let product = unquoted(named_item(args));
            let name = product::label(named(args, 1).ok()?[0]);
            let identity = [product.as_str(), formation.as_str(), definition.as_str()]
                .map(|field| format!("{}:{field}", field.len()))
                .concat();
            Some((
                identity,
                if name.trim().is_empty() {
                    product::label(named_item(args))
                } else {
                    name
                },
            ))
        };
        read().ok_or_else(|| {
            StepError::Unsupported(format!(
                "PRODUCT_DEFINITION #{pd} has no complete source product identity"
            ))
        })
    }
}
