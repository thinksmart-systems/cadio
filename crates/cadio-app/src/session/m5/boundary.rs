//! Replay support changes on the generated boundary. Bevel setbacks belong
//! to their generating edges and are reapplied after their supports move.
use super::{Body, DirectEdit, EntityId, FaceChange, Feature, Session, replay::Support};
use crate::session::{Fillet, Recipe, TopFillet};
use cadio_kernel::direct::prism;
use cadio_model::Plane;

impl Recipe {
    pub(in crate::session) fn rectangle(
        plane: Plane,
        value: impl Fn(&str, f64) -> f64,
    ) -> Result<Body, String> {
        cadio_kernel::extrude_on(
            &cadio_model::Profile::rectangle(value("width", 2.), value("height", 3.)),
            plane,
            cadio_kernel::Limit::offset(value("below", 1.)),
            cadio_kernel::Limit::offset(value("above", 1.)),
            cadio_model::Tolerance::default(),
        )
        .map_err(|e| e.to_string())
    }
}

impl Session {
    fn finished_body(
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

    pub(in crate::session) fn rounded_body(
        &self,
        recipe: &mut Recipe,
        fillet: Option<Fillet>,
        top: Option<TopFillet>,
        four: Option<f64>,
        changing_finish: bool,
    ) -> Result<Body, String> {
        if recipe.is_boolean() || recipe.direct_edits.is_empty() {
            return self.finished_body(recipe, fillet, top, four);
        }
        let split = recipe
            .direct_edits
            .partition_point(|edit| matches!(edit, DirectEdit::Local { .. }));
        let mut body =
            if let Some(DirectEdit::Chamfer { round, .. }) = recipe.direct_edits.get(split) {
                self.finished_body(recipe, round.clone(), None, None)?
            } else {
                self.finished_body(recipe, fillet.clone(), top, four)?
            };
        let (moves, finishes) = recipe.direct_edits.split_at_mut(split);
        for edit in moves {
            let DirectEdit::Local { targets, change } = edit else {
                return Err("invalid support edit order".into());
            };
            let ids = targets
                .iter_mut()
                .map(|anchor| anchor.resolve_local(&body, changing_finish))
                .collect::<Result<Vec<_>, _>>()?;
            body = change.apply(&body, &ids).map_err(|e| e.to_string())?.0;
        }
        for (i, edit) in finishes.iter().enumerate() {
            let DirectEdit::Chamfer {
                edges,
                bevel,
                round,
            } = edit
            else {
                return Err("cannot rebuild without losing an unsupported direct edit".into());
            };
            if i > 0 {
                body = Self::with_fillet(Ok(body), round.clone())?;
            }
            body = bevel.apply(&body, edges).map_err(|e| e.to_string())?.body;
        }
        if finishes.is_empty() {
            Ok(body)
        } else {
            Self::with_four_edge(Self::with_top_fillet(Ok(body), fillet, top), recipe, four)
        }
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
        let body = self.rounded_body(&mut recipe, plate.fillet.clone(), None, None, true)?;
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
        if let Some(recipe) = &feature.recipe
            && !recipe.is_boolean()
            && !recipe.direct_edits.contains(&DirectEdit::Untracked)
            && let Some(targets) = ids
                .iter()
                .map(|id| Support::local(body, *id))
                .collect::<Option<Vec<_>>>()
        {
            let mut recipe = recipe.clone();
            let at = recipe
                .direct_edits
                .partition_point(|edit| matches!(edit, DirectEdit::Local { .. }));
            let bevel = at < recipe.direct_edits.len();
            recipe
                .direct_edits
                .insert(at, DirectEdit::Local { targets, change });
            let (next, journal) = if bevel {
                (
                    self.rounded_body(
                        &mut recipe,
                        feature.fillet.clone(),
                        feature.top_fillet,
                        feature.four_edge,
                        false,
                    )?,
                    None,
                )
            } else {
                let (next, journal) = change.apply(body, ids).map_err(|e| e.to_string())?;
                (next, Some(journal))
            };
            let size = Self::body_extent(&next) as f32;
            return self.commit_body_edit(index, next, journal.as_ref(), |feature| {
                feature.recipe = Some(recipe);
                feature.update_after_edit(size, name);
            });
        }
        let (next, journal) = change.apply(body, ids).map_err(|error| error.to_string())?;
        self.commit_direct_edit(index, next, name, Some(&journal), Some((ids, change)))
    }
}
