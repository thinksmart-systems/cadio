use super::*;

impl Session {
    /// Resolve a feature ID or definition name to active, visible body features for clash checks.
    fn resolve_clash_targets(&self, name: &str) -> Result<Vec<&Feature>, String> {
        let computed = self.computed_features();
        let direct: Vec<&Feature> = computed
            .iter()
            .filter(|feature| {
                feature.id == name
                    && !feature.suppressed
                    && !feature.hidden
                    && feature.body.is_some()
            })
            .collect();
        if !direct.is_empty() {
            return Ok(direct);
        }
        let occurrences: Vec<&Feature> = computed
            .iter()
            .filter(|feature| {
                !feature.suppressed
                    && !feature.hidden
                    && feature.body.is_some()
                    && feature
                        .occurrence()
                        .is_some_and(|occ| occ.definition == name)
            })
            .collect();
        if !occurrences.is_empty() {
            return Ok(occurrences);
        }
        let Some(feature) = self.document.features.iter().find(|f| f.id == name) else {
            return Err(format!("no feature `{name}`"));
        };
        if !computed.iter().any(|f| f.id == name) {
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

    pub(super) fn visible_placements(&self) -> Vec<links::PlacedBody<'_>> {
        self.computed_features()
            .iter()
            .filter(|f| !f.suppressed && !f.hidden)
            .filter_map(|f| links::placed_body(self, f, |feature| feature.placement))
            .collect()
    }

    /// A fit can name a single occurrence or the part that supplies its
    /// geometry. Lint and viewport highlights use the same composed placement.
    pub(super) fn resolve_fit_targets<'a>(
        &self,
        placed: &'a [links::PlacedBody<'a>],
        name: &str,
    ) -> Vec<&'a links::PlacedBody<'a>> {
        let name = self.resolve_feature_alias(name);
        placed
            .iter()
            .filter(|p| p.feature.id == name || p.definition == name)
            .collect()
    }

    /// Evaluate pairwise geometric interference across specified or all active visible bodies.
    pub fn evaluate_clashes(
        &self,
        a: Option<&str>,
        b: Option<&str>,
    ) -> Result<ClashReport, String> {
        let active: Vec<&Feature> = self
            .computed_features()
            .iter()
            .filter(|feature| !feature.suppressed && !feature.hidden && feature.body.is_some())
            .collect();
        let mut pairs: Vec<(&Feature, &Feature)> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        fn push_unique<'a>(
            pairs: &mut Vec<(&'a Feature, &'a Feature)>,
            seen: &mut std::collections::BTreeSet<(String, String)>,
            fa: &'a Feature,
            fb: &'a Feature,
        ) {
            if fa.id == fb.id {
                return;
            }
            let key = if fa.id <= fb.id {
                (fa.id.clone(), fb.id.clone())
            } else {
                (fb.id.clone(), fa.id.clone())
            };
            if seen.insert(key) {
                pairs.push((fa, fb));
            }
        }
        match (a, b) {
            (Some(a_name), Some(b_name)) => {
                let left = self.resolve_clash_targets(a_name)?;
                let right = self.resolve_clash_targets(b_name)?;
                if left.len() == 1 && right.len() == 1 && left[0].id == right[0].id {
                    return Err("cannot check interference of a body against itself".to_owned());
                }
                for fa in &left {
                    for fb in &right {
                        push_unique(&mut pairs, &mut seen, fa, fb);
                    }
                }
            }
            (Some(name), None) | (None, Some(name)) => {
                let left = self.resolve_clash_targets(name)?;
                for fa in &left {
                    for fb in &active {
                        push_unique(&mut pairs, &mut seen, fa, fb);
                    }
                }
            }
            (None, None) => {
                for (i, fa) in active.iter().enumerate() {
                    for fb in active.iter().skip(i + 1) {
                        push_unique(&mut pairs, &mut seen, fa, fb);
                    }
                }
            }
        }

        let tolerance = cadio_model::Tolerance::default();
        // Pre-place each unique body once and share its BVH + separating hull across all pairs.
        let mut id_to_idx: std::collections::BTreeMap<&str, usize> =
            std::collections::BTreeMap::new();
        let mut unique_ids: Vec<&str> = Vec::new();
        let mut placed_bodies: Vec<std::borrow::Cow<'_, cadio_model::Body>> = Vec::new();
        let mut pair_indices: Vec<(usize, usize)> = Vec::with_capacity(pairs.len());
        for (fa, fb) in pairs {
            let (Some(body_a), Some(body_b)) = (fa.body.as_ref(), fb.body.as_ref()) else {
                continue;
            };
            let idx_a = *id_to_idx.entry(fa.id.as_str()).or_insert_with(|| {
                let idx = placed_bodies.len();
                unique_ids.push(fa.id.as_str());
                placed_bodies.push(fa.placement.apply_body(body_a));
                idx
            });
            let idx_b = *id_to_idx.entry(fb.id.as_str()).or_insert_with(|| {
                let idx = placed_bodies.len();
                unique_ids.push(fb.id.as_str());
                placed_bodies.push(fb.placement.apply_body(body_b));
                idx
            });
            pair_indices.push((idx_a, idx_b));
        }

        let mut clashes = Vec::new();
        let mut entities = std::collections::BTreeSet::new();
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

        let placed = self.visible_placements();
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
