//! Persist prism edits and regenerate the plate before reapplying its rounds.
use super::{Body, DirectEdit, EntityId, FaceChange, Feature, Session};
use crate::session::{Fillet, Recipe, TopFillet};
use cadio_kernel::direct::prism::{self, Shift};
use cadio_model::{Plane, commands::CREATE_BODY};

impl Recipe {
    pub(in crate::session) fn drill(&self, mut hole: cadio_kernel::Hole) -> cadio_kernel::Hole {
        for edit in &self.direct_edits {
            if let DirectEdit::Prism(shift) = edit {
                hole = shift.apply_to_drill(hole);
            }
        }
        hole
    }

    fn plate_shift(
        &self,
        session: &Session,
        body: &Body,
        ids: &[EntityId],
        change: FaceChange,
    ) -> Option<Shift> {
        match self.command.as_str() {
            CREATE_BODY | "doc.cut_hole" => {
                let frame = session
                    .resolve_plane_word(self.params["plane"].as_str())
                    .ok()?;
                Shift::capture_in(body, frame, ids, change)
            }
            _ => None,
        }
    }

    pub(in crate::session) fn rectangle(
        &self,
        plane: Plane,
        value: impl Fn(&str, f64) -> f64,
    ) -> Result<Body, String> {
        let mut shifts = Vec::new();
        for edit in &self.direct_edits {
            let DirectEdit::Prism(shift) = edit else {
                break;
            };
            shifts.push(*shift);
        }
        let mut body = prism::rectangle(
            plane,
            value("width", 2.),
            value("height", 3.),
            value("below", 1.),
            value("above", 1.),
            &shifts,
        )
        .map_err(|e| e.to_string())?;
        for edit in &self.direct_edits[shifts.len()..] {
            let DirectEdit::Chamfer {
                edges,
                bevel,
                round,
            } = edit
            else {
                return Err("cannot reconstruct this plate edit".into());
            };
            if self.command != CREATE_BODY {
                return Err("this operation cannot retain a chamfered plate".into());
            }
            body = Session::with_fillet(Ok(body), round.clone())?;
            body = bevel
                .apply(&body, edges)
                .map_err(|error| error.to_string())?
                .body;
        }
        Ok(body)
    }
}

impl Session {
    pub(in crate::session) fn rounded_body(
        &self,
        recipe: &Recipe,
        fillet: Option<Fillet>,
        top: Option<TopFillet>,
        four: Option<f64>,
    ) -> Result<Body, String> {
        let body = self.build_recipe(recipe)?;
        if recipe.command == "doc.cut_hole"
            && let Some(round) = &fillet
        {
            let plane = self.resolve_plane_word(recipe.params["plane"].as_str())?;
            let corners = prism::drilled_corners(&body, plane).map_err(|e| e.to_string())?;
            let chosen = match &round.edges {
                None => corners,
                Some(indices) => indices
                    .iter()
                    .map(|&i| {
                        corners
                            .get(i)
                            .copied()
                            .ok_or_else(|| format!("no plate corner {i}"))
                    })
                    .collect::<Result<_, _>>()?,
            };
            return cadio_kernel::blend::fillet_edges(&body, &chosen, round.radius, body.tolerance)
                .map(|result| result.body)
                .map_err(|error| error.to_string());
        }
        Self::with_four_edge(Self::with_top_fillet(Ok(body), fillet, top), recipe, four)
    }

    pub(in crate::session) fn finish_plate(
        &mut self,
        index: usize,
        mut recipe: Recipe,
        command: &str,
    ) -> Result<Feature, String> {
        let plate = &self.document.features[index];
        if plate.four_edge.is_some()
            || plate.top_fillet.is_some()
            || (command == "doc.union_rod" && plate.fillet.is_some())
        {
            return Err("this operation requires an unrounded plate".into());
        }
        recipe.command = command.into();
        let body = self.rounded_body(&recipe, plate.fillet.clone(), None, None)?;
        self.commit_body_edit(index, body, None, |feature| {
            feature.recipe = Some(recipe);
        })
    }

    pub(super) fn edit_faces(
        &mut self,
        index: usize,
        body: &Body,
        ids: &[EntityId],
        change: FaceChange,
        name: Option<&str>,
    ) -> Result<Feature, String> {
        let feature = &self.document.features[index];
        if feature.four_edge.is_none()
            && feature.top_fillet.is_none()
            && let Some(recipe) = &feature.recipe
            // A direct edit outside this recipe can change the plate itself.
            // Continue from the live boundary instead of redrawing the stock.
            && !recipe.direct_edits.contains(&DirectEdit::Untracked)
            && let Some(shift) = recipe.plate_shift(self, body, ids, change)
        {
            let mut recipe = recipe.clone();
            // Stock limits compose in edit order. The bevels depend on those
            // limits and keep their setbacks when the stock changes.
            let index_of_finish = recipe
                .direct_edits
                .partition_point(|edit| matches!(edit, DirectEdit::Prism(_)));
            recipe
                .direct_edits
                .insert(index_of_finish, DirectEdit::Prism(shift));
            let next = self.rounded_body(&recipe, feature.fillet.clone(), None, None)?;
            let size = Self::body_extent(&next) as f32;
            return self.commit_body_edit(index, next, None, |feature| {
                feature.recipe = Some(recipe);
                feature.update_after_edit(size, name);
            });
        }
        let (next, journal) = change.apply(body, ids).map_err(|error| error.to_string())?;
        self.commit_direct_edit(index, next, name, Some(&journal), Some((ids, change)))
    }
}
