use super::*;

impl Session {
    fn resolve_clash_targets(
        &self,
        placed: &[links::PlacedBody<'_>],
        name: &str,
    ) -> Result<Vec<usize>, String> {
        let targets = self.placement_indices(placed, name);
        if !targets.is_empty() {
            return Ok(targets);
        }
        let Some(feature) = self.document_feature(name) else {
            return Err(format!("no feature `{name}`"));
        };
        if !self.computed_features().iter().any(|f| f.id == name) {
            return Err(format!("`{name}` is rolled back"));
        }
        if feature.suppressed {
            return Err(format!("`{name}` is suppressed"));
        }
        if feature.hidden {
            return Err(format!("`{name}` is hidden"));
        }
        Err(format!("`{name}` has no body to check for interference"))
    }

    pub(super) fn visible_placements(&self) -> Result<Vec<links::PlacedBody<'_>>, String> {
        self.visible_placements_at(|f| f.placement)
    }

    pub(super) fn visible_placements_at(
        &self,
        placement: impl Fn(&Feature) -> Placement,
    ) -> Result<Vec<links::PlacedBody<'_>>, String> {
        self.computed_features()
            .iter()
            .filter(|f| !f.suppressed && !f.hidden)
            .filter_map(|f| {
                links::try_placed_body(self, f, &placement)
                    .map_err(|e| format!("cannot resolve placement of `{}`: {e}", f.id))
                    .transpose()
            })
            .collect()
    }

    fn placement_indices(&self, placed: &[links::PlacedBody<'_>], name: &str) -> Vec<usize> {
        let name = self.resolve_feature_alias(name);
        placed
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                // A named definition can itself be a mounted subassembly.
                if p.definition == name {
                    return Some(i);
                }
                let mut f = p.feature;
                while f.id != name && f.id != p.definition {
                    f = self.document_feature(f.occurrence_definition()?)?;
                }
                (f.id == name).then_some(i)
            })
            .collect()
    }

    /// A fit can name a single occurrence or the part that supplies its
    /// geometry. Lint and viewport highlights use the same composed placement.
    pub(super) fn resolve_fit_targets<'a>(
        &self,
        placed: &'a [links::PlacedBody<'a>],
        name: &str,
    ) -> Vec<&'a links::PlacedBody<'a>> {
        self.placement_indices(placed, name)
            .into_iter()
            .map(|i| &placed[i])
            .collect()
    }

    /// Evaluate pairwise geometric interference across specified or all active visible bodies.
    pub fn evaluate_clashes(
        &self,
        a: Option<&str>,
        b: Option<&str>,
    ) -> Result<ClashReport, String> {
        let active = self.visible_placements()?;
        let tolerance = cadio_model::Tolerance::default();
        let mut clashes = Vec::new();
        let mut entities = std::collections::BTreeSet::new();

        if a.is_none() && b.is_none() {
            let unique_ids: Vec<&str> = active.iter().map(|p| p.feature.id.as_str()).collect();
            let placed_bodies: Vec<_> = active
                .iter()
                .map(|p| p.placement.apply_body(p.body))
                .collect();
            for (i, j, result) in cadio_kernel::interference::exact_interference_all_pairs(
                placed_bodies.iter().map(std::ops::Deref::deref),
                tolerance,
            ) {
                let hit = result.map_err(|error| {
                    format!(
                        "cannot verify interference between `{}` and `{}`: {error}",
                        unique_ids[i], unique_ids[j]
                    )
                })?;
                if hit.overlap_volume > 0.0 {
                    let id_a = unique_ids[i].to_owned();
                    let id_b = unique_ids[j].to_owned();
                    entities.insert(id_a.clone());
                    entities.insert(id_b.clone());
                    clashes.push(ClashPair {
                        a: id_a,
                        b: id_b,
                        overlap: hit.overlap_volume,
                        resolution: hit.resolution.unwrap_or(tolerance.linear()),
                        samples: 0,
                        overlap_volume: hit.overlap_volume,
                        fallback_used: hit.fallback_used,
                    });
                }
            }
            return Ok(ClashReport {
                clashes,
                entities: entities.into_iter().collect(),
            });
        }

        let mut pair_indices = Vec::new();
        if let Some(name) = a.or(b) {
            let left = self.resolve_clash_targets(&active, name)?;
            let right = if let Some(target) = a.and(b) {
                let targets = self.resolve_clash_targets(&active, target)?;
                if left.len() == 1 && left == targets {
                    return Err("cannot check interference of a body against itself".to_owned());
                }
                targets
            } else {
                (0..active.len()).collect()
            };
            let mut seen = std::collections::BTreeSet::new();
            for i in left {
                for &j in &right {
                    if i != j && seen.insert((i.min(j), i.max(j))) {
                        pair_indices.push((i, j));
                    }
                }
            }
        }

        // Transform only the occurrences requested by this query.
        let mut slots = vec![None; active.len()];
        let mut unique_ids = Vec::new();
        let mut placed_bodies = Vec::new();
        let mut slot = |i: usize| {
            *slots[i].get_or_insert_with(|| {
                let p = &active[i];
                unique_ids.push(p.feature.id.as_str());
                placed_bodies.push(p.placement.apply_body(p.body));
                placed_bodies.len() - 1
            })
        };
        for (i, j) in &mut pair_indices {
            *i = slot(*i);
            *j = slot(*j);
        }

        for (i, j, result) in cadio_kernel::interference::exact_interference_selected_pairs(
            placed_bodies.iter().map(std::ops::Deref::deref),
            pair_indices,
            tolerance,
        ) {
            let result = result.map_err(|error| {
                format!(
                    "cannot verify interference between `{}` and `{}`: {error}",
                    unique_ids[i], unique_ids[j]
                )
            })?;
            if let Some(hit) = result
                && hit.overlap_volume > 0.0
            {
                let id_a = unique_ids[i].to_owned();
                let id_b = unique_ids[j].to_owned();
                entities.insert(id_a.clone());
                entities.insert(id_b.clone());
                clashes.push(ClashPair {
                    a: id_a,
                    b: id_b,
                    overlap: hit.overlap_volume,
                    resolution: hit.resolution.unwrap_or(tolerance.linear()),
                    samples: 0,
                    overlap_volume: hit.overlap_volume,
                    fallback_used: hit.fallback_used,
                });
            }
        }
        Ok(ClashReport {
            clashes,
            entities: entities.into_iter().collect(),
        })
    }

    /// Record clash highlight entities and scope from `observe.clash`.
    pub fn apply_clash_highlight(
        &mut self,
        entities: Vec<String>,
        a: Option<String>,
        b: Option<String>,
    ) {
        self.view.set_clash_highlight(true);
        self.view.set_clash_entities(entities);
        self.clash_eval = Some((self.clash_model_key(), a, b));
        *self.clash_cache.borrow_mut() = None;
    }

    /// All entity IDs currently interfering from unsuppressed `doc.fit` pairs and active
    /// `observe.clash` highlights, cached against `scene_key` and clash highlight state.
    pub fn interfering_entities(&self) -> Vec<String> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.scene_key().hash(&mut hasher);
        self.view.clash_highlight.hash(&mut hasher);
        self.view.clash_entities.hash(&mut hasher);
        self.clash_eval.hash(&mut hasher);
        let cache_key = hasher.finish();
        if let Some((cached_key, cached)) = self.clash_cache.borrow().as_ref()
            && *cached_key == cache_key
        {
            return cached.clone();
        }

        let placed = self.visible_placements().unwrap_or_default();
        let mut interfering = std::collections::BTreeSet::new();
        let tolerance = cadio_model::Tolerance::default();
        for feature in self.computed_features() {
            if feature.suppressed {
                continue;
            }
            let Some(recipe) = feature.recipe.as_ref() else {
                continue;
            };
            if recipe.command != cadio_model::commands::FIT {
                continue;
            }
            let (Some(a_name), Some(b_name)) = (
                recipe.params.get("a").and_then(serde_json::Value::as_str),
                recipe.params.get("b").and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            let targets_a = self.resolve_fit_targets(&placed, a_name);
            let targets_b = self.resolve_fit_targets(&placed, b_name);
            for fa in &targets_a {
                for fb in &targets_b {
                    if fa.feature.id == fb.feature.id {
                        continue;
                    }
                    let placed_a = fa.placement.apply_body(fa.body);
                    let placed_b = fb.placement.apply_body(fb.body);
                    if let Ok(Some(hit)) = cadio_kernel::interference::exact_interference(
                        &placed_a, &placed_b, tolerance,
                    ) && hit.overlap_volume > 0.0
                    {
                        interfering.insert(fa.feature.id.clone());
                        interfering.insert(fb.feature.id.clone());
                    }
                }
            }
        }

        if self.view.clash_highlight {
            if let Some((eval_key, scope_a, scope_b)) = self.clash_eval.as_ref() {
                if *eval_key == self.clash_model_key() {
                    for id in &self.view.clash_entities {
                        if self
                            .computed_features()
                            .iter()
                            .any(|f| f.id == *id && !f.suppressed && !f.hidden && f.body.is_some())
                        {
                            interfering.insert(id.clone());
                        }
                    }
                } else if let Ok(report) =
                    self.evaluate_clashes(scope_a.as_deref(), scope_b.as_deref())
                {
                    for id in report.entities {
                        interfering.insert(id);
                    }
                }
            } else {
                for id in &self.view.clash_entities {
                    interfering.insert(id.clone());
                }
            }
        }

        let result: Vec<String> = interfering.into_iter().collect();
        *self.clash_cache.borrow_mut() = Some((cache_key, result.clone()));
        result
    }
}
