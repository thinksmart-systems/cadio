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
        let first_round = recipe.direct_edits.iter().find_map(|edit| match edit {
            DirectEdit::Chamfer { round, .. } => Some(round.clone()),
            _ => None,
        });
        let mut body = if let Some(round) = first_round {
            self.finished_body(recipe, round, None, None)?
        } else {
            self.finished_body(recipe, fillet.clone(), top, four)?
        };
        let mut beveled = false;
        for edit in &mut recipe.direct_edits {
            match edit {
                DirectEdit::Local { targets, change } => {
                    let ids = targets
                        .iter_mut()
                        .map(|anchor| anchor.resolve_local(&body, changing_finish))
                        .collect::<Result<Vec<_>, _>>()?;
                    body = change.apply(&body, &ids).map_err(|e| e.to_string())?.0;
                }
                DirectEdit::Chamfer {
                    edges,
                    bevel,
                    round,
                    ..
                } => {
                    if beveled {
                        body = Self::with_fillet(Ok(body), round.clone())?;
                    }
                    body = bevel.apply(&body, edges).map_err(|e| e.to_string())?.body;
                    beveled = true;
                }
                _ => return Err("cannot rebuild without losing an unsupported direct edit".into()),
            }
        }
        if beveled {
            Self::with_four_edge(Self::with_top_fillet(Ok(body), fillet, top), recipe, four)
        } else {
            Ok(body)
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
            // A face must exist before it can move. Rebuild only the finishes
            // downstream of its creation, preserving their original setbacks.
            let edits = &recipe.direct_edits;
            let start = edits
                .iter()
                .rposition(|edit| {
                    matches!(edit,
                        DirectEdit::Chamfer { generated_faces, .. }
                            if ids.iter().any(|id| generated_faces.contains(id))
                    )
                })
                .map_or(0, |i| i + 1);
            let at = (start..edits.len())
                .find(|&i| matches!(edits[i], DirectEdit::Chamfer { .. }))
                .unwrap_or(edits.len());
            let bevel = at < edits.len();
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
