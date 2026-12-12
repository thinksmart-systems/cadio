//! A push changes a side of the rectangle in its sketch frame. Build the
//! adjusted sweep before rounding so every adjacent tangent is regenerated.

use super::{Body, Change, DirectEdit, EntityId, Feature, Session, Vector3, replay::planes};
use crate::session::{Fillet, Recipe, TopFillet};
use cadio_kernel::Limit;
use cadio_model::{Plane, Profile, Tolerance, commands::CREATE_BODY};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(in crate::session) struct Shift {
    low: Vector3,
    high: Vector3,
}

impl Shift {
    fn capture(feature: &Feature, body: &Body, faces: &[EntityId], change: Change) -> Option<Self> {
        if feature.recipe.as_ref()?.command != CREATE_BODY
            || feature.four_edge.is_some()
            || feature.top_fillet.is_some()
        {
            return None;
        }
        let frame = body.sweep?.plane;
        let mut shift = Self::default();
        for &face in faces {
            let (_, plane) = planes(body).find(|(id, _)| *id == face)?;
            let n = plane.normal;
            let amount = match change {
                Change::Offset(d) => d,
                Change::Move(delta) => delta.dot(n),
            };
            let (axis, sign) = [frame.x_axis, frame.y_axis(), frame.normal]
                .into_iter()
                .enumerate()
                .find_map(|(i, axis)| {
                    let dot = n.dot(axis);
                    ((dot.abs() - 1.).abs() <= body.tolerance.angular).then_some((i, dot.signum()))
                })?;
            let side = if sign > 0. {
                &mut shift.high
            } else {
                &mut shift.low
            };
            match axis {
                0 => side.x += amount * sign,
                1 => side.y += amount * sign,
                _ => side.z += amount * sign,
            }
        }
        Some(shift)
    }
}

impl Recipe {
    pub(in crate::session) fn rectangle(
        &self,
        mut plane: Plane,
        value: impl Fn(&str, f64) -> f64,
    ) -> Result<Body, String> {
        let (width, height) = (value("width", 2.), value("height", 3.));
        let (below, above) = (value("below", 1.), value("above", 1.));
        let mut low = Vector3::new(-width / 2., -height / 2., -below);
        let mut high = Vector3::new(width / 2., height / 2., above);
        for edit in &self.direct_edits {
            let DirectEdit::Prism(shift) = edit else {
                return Err("cannot reconstruct this plate edit".into());
            };
            low = low + shift.low;
            high = high + shift.high;
            if high.x <= low.x || high.y <= low.y || high.z <= low.z {
                return Err("direct edit would collapse the plate".into());
            }
        }
        let centre = (high + low) * 0.5;
        let size = high - low;
        // Both limits are positive distances from the sweep plane. A cap
        // may move across that plane without collapsing the plate.
        let z = if low.z < 0. && high.z > 0. {
            0.
        } else {
            centre.z
        };
        plane.origin = plane.point_at(centre.x, centre.y, z);
        cadio_kernel::extrude_on(
            &Profile::rectangle(size.x, size.y),
            plane,
            Limit::offset(z - low.z),
            Limit::offset(high.z - z),
            Tolerance::default(),
        )
        .map_err(|e| e.to_string())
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
            // Drilling replaces the sweep. Only the columns shared by two
            // sides are corners of the plate. The bore seam has one owner.
            let corners: Vec<_> = body
                .edges
                .iter()
                .filter_map(|edge| {
                    let a = body.vertex(edge.vertices[0])?.point;
                    let b = body.vertex(edge.vertices[1])?.point;
                    (a.z != b.z && body.faces_of_edge(edge.id).len() == 2).then_some(edge.id)
                })
                .collect();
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
        change: Change,
        name: Option<&str>,
    ) -> Result<Feature, String> {
        let feature = &self.document.features[index];
        if let Some(shift) = Shift::capture(feature, body, ids, change)
            && let Some(mut recipe) = feature.recipe.clone()
        {
            recipe.direct_edits.push(DirectEdit::Prism(shift));
            let next = Self::with_fillet(self.build_recipe(&recipe), feature.fillet.clone())?;
            let size = Self::body_extent(&next) as f32;
            return self.commit_body_edit(index, next, None, |feature| {
                feature.recipe = Some(recipe);
                feature.update_after_edit(size, name);
            });
        }
        let (next, journal) = match change {
            Change::Offset(d) => cadio_kernel::direct::offset_faces_journalled(body, ids, d),
            Change::Move(delta) => cadio_kernel::direct::move_faces_journalled(body, ids, delta),
        }
        .map_err(|error| error.to_string())?;
        self.commit_direct_edit(index, next, name, Some(&journal), Some((ids, change)))
    }
}
