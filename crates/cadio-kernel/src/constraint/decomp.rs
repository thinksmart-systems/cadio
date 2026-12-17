use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// One constraint hyperedge in the bipartite constraint graph.
#[derive(Clone, Debug)]
pub struct ConstraintEdge {
    pub entities: BTreeSet<usize>,
    pub eq_count: usize,
    pub is_ground: bool,
}

/// Deterministic bipartite constraint graph for Owen / Sitharam decomposition.
#[derive(Clone, Debug)]
pub struct BipartiteGraph {
    pub entity_dofs: Vec<usize>,
    pub constraints: Vec<ConstraintEdge>,
    pub rigidity_dof: usize,
}

/// One bottom-up step in the DR-plan solve order.
#[derive(Clone, Debug)]
pub enum PlanStep {
    /// Solve a minimal rigid cluster in its local frame (anchoring its first entity if ungrounded).
    Cluster {
        entities: Vec<usize>,
        anchor_first: bool,
    },
    /// Solve one or more frontier entities with already-solved entities held fixed.
    Frontier { entities: Vec<usize> },
}

impl BipartiteGraph {
    /// Partition entities and constraints into deterministic connected components.
    pub fn connected_components(&self) -> Vec<(Vec<usize>, Vec<usize>)> {
        let n = self.entity_dofs.len();
        let mut entity_to_constraints: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (c_idx, edge) in self.constraints.iter().enumerate() {
            for &e in &edge.entities {
                entity_to_constraints.entry(e).or_default().push(c_idx);
            }
        }

        let mut visited_entities = BTreeSet::new();
        let mut visited_constraints = BTreeSet::new();
        let mut components = Vec::new();

        for start in 0..n {
            if visited_entities.contains(&start) {
                continue;
            }
            let mut comp_entities = BTreeSet::new();
            let mut comp_constraints = BTreeSet::new();
            let mut queue = VecDeque::new();
            visited_entities.insert(start);
            queue.push_back(start);

            while let Some(u) = queue.pop_front() {
                comp_entities.insert(u);
                if let Some(c_list) = entity_to_constraints.get(&u) {
                    for &c_idx in c_list {
                        if visited_constraints.insert(c_idx) {
                            comp_constraints.insert(c_idx);
                            for &v in &self.constraints[c_idx].entities {
                                if visited_entities.insert(v) {
                                    queue.push_back(v);
                                }
                            }
                        }
                    }
                }
            }

            components.push((
                comp_entities.into_iter().collect(),
                comp_constraints.into_iter().collect(),
            ));
        }

        components
    }

    /// Try to pull one free pebble to `target` from outside `protected` via directed edges.
    fn pull_pebble(
        target: usize,
        protected: &BTreeSet<usize>,
        pebbles: &mut BTreeMap<usize, usize>,
        adj: &mut BTreeMap<usize, Vec<usize>>,
    ) -> bool {
        let mut parent: BTreeMap<usize, usize> = BTreeMap::new();
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        visited.insert(target);
        queue.push_back(target);

        let mut found = None;
        while let Some(u) = queue.pop_front() {
            if !protected.contains(&u) && pebbles.get(&u).copied().unwrap_or(0) > 0 {
                found = Some(u);
                break;
            }
            if let Some(neighbors) = adj.get(&u) {
                for &v in neighbors {
                    if visited.insert(v) {
                        parent.insert(v, u);
                        queue.push_back(v);
                    }
                }
            }
        }

        let Some(source) = found else {
            return false;
        };

        // Reverse directed path from target -> ... -> source.
        let mut cur = source;
        while let Some(&prev) = parent.get(&cur) {
            if let Some(list) = adj.get_mut(&prev)
                && let Some(pos) = list.iter().position(|&x| x == cur)
            {
                list.swap_remove(pos);
            }
            adj.entry(cur).or_default().push(prev);
            cur = prev;
        }
        if let Some(p) = pebbles.get_mut(&source) {
            *p -= 1;
        }
        *pebbles.entry(target).or_insert(0) += 1;
        true
    }

    /// Collect the set of vertices reachable from `seeds` in `adj`.
    fn reachable_set(
        seeds: &BTreeSet<usize>,
        adj: &BTreeMap<usize, Vec<usize>>,
    ) -> BTreeSet<usize> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        for &s in seeds {
            if visited.insert(s) {
                queue.push_back(s);
            }
        }
        while let Some(u) = queue.pop_front() {
            if let Some(neighbors) = adj.get(&u) {
                for &v in neighbors {
                    if visited.insert(v) {
                        queue.push_back(v);
                    }
                }
            }
        }
        visited
    }

    /// Run `(k, l)`-sparsity pebble game to detect minimal rigid sub-clusters.
    pub fn pebble_game_clusters(
        &self,
        entities: &[usize],
        constraint_indices: &[usize],
    ) -> Vec<Vec<usize>> {
        let l = self.rigidity_dof;
        let mut pebbles: BTreeMap<usize, usize> = BTreeMap::new();
        for &e in entities {
            pebbles.insert(e, self.entity_dofs[e]);
        }
        let mut adj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut raw_clusters: BTreeSet<Vec<usize>> = BTreeSet::new();

        for &c_idx in constraint_indices {
            let edge = &self.constraints[c_idx];
            if edge.entities.len() < 2 {
                continue;
            }
            let verts: Vec<usize> = edge.entities.iter().copied().collect();
            for _ in 0..edge.eq_count {
                loop {
                    let sum: usize = verts.iter().map(|v| pebbles[v]).sum();
                    if sum > l {
                        break;
                    }
                    let mut pulled = false;
                    for &v in &verts {
                        if Self::pull_pebble(v, &edge.entities, &mut pebbles, &mut adj) {
                            pulled = true;
                            break;
                        }
                    }
                    if !pulled {
                        // Rigid cluster detected: reachable set from `edge.entities`
                        let reach = Self::reachable_set(&edge.entities, &adj);
                        if reach.len() >= 2 {
                            raw_clusters.insert(reach.into_iter().collect());
                        }
                        break;
                    }
                }
                let sum: usize = verts.iter().map(|v| pebbles[v]).sum();
                if sum > l
                    && let Some(&u) = verts.iter().find(|v| pebbles[v] > 0)
                    && let Some(&v) = verts.iter().find(|&&x| x != u)
                    && let Some(p) = pebbles.get_mut(&u)
                {
                    *p -= 1;
                    adj.entry(u).or_default().push(v);
                }
            }
        }

        let mut clusters: Vec<Vec<usize>> = raw_clusters.into_iter().collect();
        clusters.sort_by_key(|c| (c.len(), c.clone()));
        clusters
    }

    /// Build a bottom-up DR-plan for one connected component.
    pub fn build_solve_plan(
        &self,
        entities: &[usize],
        constraint_indices: &[usize],
    ) -> Vec<PlanStep> {
        let mut grounded = BTreeSet::new();
        let mut entity_to_constraints: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &c_idx in constraint_indices {
            let edge = &self.constraints[c_idx];
            if edge.is_ground {
                for &e in &edge.entities {
                    grounded.insert(e);
                }
            }
            for &e in &edge.entities {
                entity_to_constraints.entry(e).or_default().push(c_idx);
            }
        }

        let clusters = self.pebble_game_clusters(entities, constraint_indices);
        let mut solved = BTreeSet::new();
        let mut steps = Vec::new();

        // First, solve grounded entities individually if they have ground constraints.
        if !grounded.is_empty() {
            let grounded_vec: Vec<usize> = grounded.iter().copied().collect();
            for &g in &grounded_vec {
                solved.insert(g);
            }
            steps.push(PlanStep::Frontier {
                entities: grounded_vec,
            });
        }

        // Propagate frontier outward from solved entities whenever an entity is
        // sufficiently constrained by already-solved neighbors (Henneberg / greedy order).
        let all_entities: BTreeSet<usize> = entities.iter().copied().collect();
        let mut cluster_idx = 0usize;
        while solved.len() < all_entities.len() {
            let mut best_entity = None;
            let mut best_score = 0usize;
            for &e in &all_entities {
                if solved.contains(&e) {
                    continue;
                }
                let mut eq_score = 0usize;
                if let Some(c_list) = entity_to_constraints.get(&e) {
                    for &c_idx in c_list {
                        let edge = &self.constraints[c_idx];
                        if edge
                            .entities
                            .iter()
                            .all(|&other| other == e || solved.contains(&other))
                        {
                            eq_score += edge.eq_count;
                        }
                    }
                }
                if eq_score >= self.entity_dofs[e] && eq_score > best_score {
                    best_score = eq_score;
                    best_entity = Some(e);
                }
            }

            if let Some(e) = best_entity {
                solved.insert(e);
                steps.push(PlanStep::Frontier { entities: vec![e] });
                continue;
            }

            // If no single frontier entity is fully determined, solve the next minimal rigid cluster.
            let mut used_cluster = false;
            while cluster_idx < clusters.len() {
                let cluster = &clusters[cluster_idx];
                cluster_idx += 1;
                if cluster.len() > 12 {
                    continue;
                }
                let unsolved_in_cluster: Vec<usize> = cluster
                    .iter()
                    .copied()
                    .filter(|e| !solved.contains(e))
                    .collect();
                let has_solved = cluster.iter().any(|e| solved.contains(e));
                if !has_solved && unsolved_in_cluster.len() >= 2 {
                    steps.push(PlanStep::Cluster {
                        entities: unsolved_in_cluster.clone(),
                        anchor_first: true,
                    });
                    for e in unsolved_in_cluster {
                        solved.insert(e);
                    }
                    used_cluster = true;
                    break;
                }
            }
            if used_cluster {
                continue;
            }

            // Fallback: pick the unsolved entity with highest constraint count to `solved`.
            let mut fallback_entity = None;
            let mut fallback_score = 0usize;
            for &e in &all_entities {
                if solved.contains(&e) {
                    continue;
                }
                let mut eq_score = 0usize;
                if let Some(c_list) = entity_to_constraints.get(&e) {
                    for &c_idx in c_list {
                        let edge = &self.constraints[c_idx];
                        if edge
                            .entities
                            .iter()
                            .all(|&other| other == e || solved.contains(&other))
                        {
                            eq_score += edge.eq_count;
                        }
                    }
                }
                if eq_score > fallback_score {
                    fallback_score = eq_score;
                    fallback_entity = Some(e);
                }
            }
            let Some(chosen) = fallback_entity
                .or_else(|| all_entities.iter().find(|e| !solved.contains(e)).copied())
            else {
                break;
            };
            solved.insert(chosen);
            steps.push(PlanStep::Frontier {
                entities: vec![chosen],
            });
        }

        steps
    }
}

/// QuickXplain algorithm for finding a Minimal Conflicting Subset (MCS).
///
/// Precondition: `is_consistent(background)` is `true` and
/// `is_consistent(background U candidates)` is `false`.
pub fn quick_xplain<F>(
    background: &[usize],
    candidates: &[usize],
    is_consistent: &mut F,
) -> Vec<usize>
where
    F: FnMut(&[usize]) -> bool,
{
    if candidates.is_empty() {
        return Vec::new();
    }
    if candidates.len() == 1 {
        return candidates.to_vec();
    }
    let mid = candidates.len() / 2;
    let (u1, u2) = candidates.split_at(mid);

    let mut bg_plus_u1 = Vec::with_capacity(background.len() + u1.len());
    bg_plus_u1.extend_from_slice(background);
    bg_plus_u1.extend_from_slice(u1);

    let conflict_in_u2 = if is_consistent(&bg_plus_u1) {
        quick_xplain(&bg_plus_u1, u2, is_consistent)
    } else {
        Vec::new()
    };

    let mut bg_plus_c2 = Vec::with_capacity(background.len() + conflict_in_u2.len());
    bg_plus_c2.extend_from_slice(background);
    bg_plus_c2.extend_from_slice(&conflict_in_u2);

    let conflict_in_u1 = if is_consistent(&bg_plus_c2) {
        quick_xplain(&bg_plus_c2, u1, is_consistent)
    } else {
        Vec::new()
    };

    let mut result = conflict_in_u1;
    result.extend(conflict_in_u2);
    result.sort_unstable();
    result.dedup();
    result
}
