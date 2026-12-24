//! A missing measurement invalidates a total, never the imported geometry.
use std::collections::BTreeMap;

use super::Feature;
use cadio_kernel::mass;
use cadio_model::SolidBoundary;

impl Feature {
    pub(super) fn measured_volume(&self) -> Result<f64, String> {
        let body = self.body.as_deref().ok_or("no body to measure")?;
        // The kernel integral is signed (also used for orientation tests).
        // A physical volume needs a solid and a positive, finite result.
        if body.kind != cadio_model::BodyKind::Solid {
            return Err("volume requires a closed solid".into());
        }
        let signed = mass::try_shell_volumes(body).map_err(|error| error.to_string())?;
        let mut solids = BTreeMap::new();
        let mut volume = 0.;
        for (shell, amount) in body.shells.iter().zip(signed) {
            match shell.boundary {
                Some(SolidBoundary::Outer(id) | SolidBoundary::Void(id)) => {
                    if (amount < 0.) != matches!(shell.boundary, Some(SolidBoundary::Void(_)))
                        || amount == 0.
                    {
                        return Err("boundary integral has the wrong sign for its shell".into());
                    }
                    *solids.entry(id).or_insert(0.) += amount;
                }
                None => volume += amount,
            }
        }
        for net in solids.into_values() {
            if net <= 0. {
                return Err("solid has no positive volume after subtracting its voids".into());
            }
            volume += net;
        }
        if !volume.is_finite() || volume <= 0.0 {
            return Err("the signed boundary integral is not a positive finite volume".into());
        }
        Ok(volume)
    }

    pub fn volume(&self) -> Option<f64> {
        self.measured_volume().ok()
    }

    pub fn area(&self) -> Option<f64> {
        mass::try_area(self.body.as_deref()?)
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.)
    }
}

#[derive(Default)]
pub(super) struct VolumeTotal {
    sum: f64,
    pub unavailable: BTreeMap<String, String>,
}

impl VolumeTotal {
    pub fn add(&mut self, feature: &Feature, quantity: i64) {
        match feature.measured_volume() {
            Ok(value) => self.sum += value * quantity as f64,
            Err(reason) => {
                self.unavailable.insert(feature.id.clone(), reason);
            }
        }
    }

    pub fn value(&self) -> Option<f64> {
        self.unavailable.is_empty().then_some(self.sum)
    }
}

/// Sum finished parts with the same placement multiplicities used by STEP.
/// Visibility is a view setting. Suppression and rollback change the product.
pub(super) struct ProductMetrics {
    pub bodies: usize,
    pub faces: usize,
    pub edges: usize,
    pub vertices: usize,
    pub volume: VolumeTotal,
    pub area: Option<f64>,
}

impl ProductMetrics {
    pub fn measure(session: &super::Session) -> Result<Self, String> {
        let mut quantities = BTreeMap::<String, i64>::new();
        for part in super::links::document_parts(session, "")?.parts {
            let count = quantities.entry(part.definition).or_default();
            *count = count
                .checked_add(part.quantity)
                .ok_or("too many instances to measure")?;
        }
        let mut totals = Self {
            bodies: 0,
            faces: 0,
            edges: 0,
            vertices: 0,
            volume: VolumeTotal::default(),
            area: Some(0.),
        };
        for f in session.computed_features() {
            let Some(q) = quantities.remove(&f.id) else {
                continue;
            };
            totals.volume.add(f, q);
            totals.area = totals
                .area
                .zip(f.area())
                .map(|(sum, area)| sum + area * q as f64);
            for (total, n) in [
                (&mut totals.bodies, 1),
                (&mut totals.faces, f.face_count().unwrap_or_default()),
                (&mut totals.edges, f.edge_count().unwrap_or_default()),
                (&mut totals.vertices, f.vertex_count().unwrap_or_default()),
            ] {
                *total = usize::try_from(q)
                    .ok()
                    .and_then(|count| count.checked_mul(n))
                    .and_then(|amount| total.checked_add(amount))
                    .ok_or("product count overflow")?;
            }
        }
        if let Some(id) = quantities.keys().next() {
            return Err(format!("missing product definition `{id}`"));
        }
        Ok(totals)
    }
}

impl super::BomRow {
    /// Measure once per distinct definition, after counting its placements.
    pub(super) fn of(part: &Feature, quantity: i64, unit: cadio_model::Unit) -> Self {
        let volume = part.measured_volume();
        let link = super::links::link_of(part);
        let label = part.name.trim();
        Self {
            definition: part.id.clone(),
            name: part.name.clone(),
            quantity,
            unit: unit.as_str().to_owned(),
            volume: volume.as_ref().ok().map(|v| v * quantity as f64),
            area: part.area().map(|v| v * quantity as f64),
            mass_unavailable: volume.err(),
            source_path: link.as_ref().map(|link| link.path.as_str().to_owned()),
            source_configuration: link.and_then(|link| link.configuration),
            part_label: (!label.is_empty() && label.rsplit('/').next() != Some(part.id.as_str()))
                .then(|| part.name.clone()),
            profile: None,
            cut_length_mm: None,
            start_treatment: None,
            end_treatment: None,
            mass_g: None,
        }
    }
}
