//! Reuse only the local result of an independent creation command.
//! Placement, identity, later edits and dependent operations still run in order.
use super::{Feature, Placement, Recipe, Session, projection};
use cadio_model::Body;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

// Never hold an obsolete solid alive on behalf of a cache.
pub(super) type PrimitiveBodies = BTreeMap<String, Weak<Body>>;

impl Session {
    fn primitive_body(&mut self, recipe: &mut Recipe) -> Result<Arc<Body>, String> {
        // A named plane can have new geometry under the same name. Projected
        // sketches likewise depend on edges outside the creation parameters.
        if recipe.params["plane"].is_string() || projection::has_projections(recipe) {
            return self.build_recipe(recipe, None).map(Arc::new);
        }
        let key = serde_json::to_string(recipe).map_err(|err| err.to_string())?;
        if let Some(body) = self.primitives.get(&key).and_then(Weak::upgrade) {
            return Ok(body);
        }
        let body = Arc::new(self.build_recipe(recipe, None)?);
        let entries = &mut self.primitives;
        if entries.len() < cadio_design::cache::DEFAULT_ENTRIES {
            entries.insert(key, Arc::downgrade(&body));
        }
        Ok(body)
    }

    /// The part every creation shares: build, place beside what is there, and commit as
    /// one undo step.
    pub(super) fn create_from(
        &mut self,
        recipe: Recipe,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let mut recipe = recipe;
        let index = self.computed_features().len();
        self.resolve_profile_projections(&mut recipe, index, Placement::default())?;
        if projection::has_projections(&recipe) {
            recipe = Self::solve_profile_constraints("new outline", recipe, &[])?;
        }
        let body = self.primitive_body(&mut recipe)?;
        self.checkpoint();
        let id = self.push_feature(recipe, body, name);
        self.document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the body vanished".to_owned())
    }
}
