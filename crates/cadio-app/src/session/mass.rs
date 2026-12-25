//! A missing measurement invalidates a total, never the imported geometry.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use super::{Feature, Session};
use cadio_kernel::mass;
use cadio_model::SolidBoundary;

type BodyMoments = ([f64; 3], [[f64; 3]; 3]);

/// Cached body-local mass properties for one immutable `Arc<cadio_model::Body>`.
#[derive(Clone, Debug)]
struct CachedBodyMass {
    body: Weak<cadio_model::Body>,
    volume: Option<Result<f64, String>>,
    area: Option<Option<f64>>,
    moments: Option<Option<BodyMoments>>,
}

/// Per-session cache of body-local mass properties keyed by `Arc<Body>` identity.
///
/// Occurrences share their definition's `Arc<Body>` and apply rigid placements separately, so
/// caching by `Weak<Body>` avoids recomputing identical boundary integrals across repeated
/// instances, repeated `observe.document` calls, and placement-only motion updates.
#[derive(Default)]
pub(super) struct BodyMassCache {
    entries: RefCell<BTreeMap<usize, CachedBodyMass>>,
}

impl BodyMassCache {
    pub(super) fn prune(&self) {
        self.entries
            .borrow_mut()
            .retain(|_, entry| entry.body.strong_count() > 0);
    }

    pub(super) fn clone_live(&self) -> Self {
        let live = self
            .entries
            .borrow()
            .iter()
            .filter(|(_, entry)| entry.body.strong_count() > 0)
            .map(|(&k, entry)| (k, entry.clone()))
            .collect();
        Self {
            entries: RefCell::new(live),
        }
    }

    pub(super) fn adopt(&self, other: &Self) {
        let mut dst = self.entries.borrow_mut();
        dst.retain(|_, entry| entry.body.strong_count() > 0);
        for (&key, entry) in other.entries.borrow().iter() {
            if entry.body.strong_count() == 0 {
                continue;
            }
            dst.insert(key, entry.clone());
        }
    }

    fn get_or_compute<T: Clone>(
        &self,
        body: &Arc<cadio_model::Body>,
        read: impl Fn(&CachedBodyMass) -> Option<T>,
        write: impl Fn(&mut CachedBodyMass, T),
        compute: impl FnOnce(&cadio_model::Body) -> T,
    ) -> T {
        let key = Arc::as_ptr(body) as usize;
        if let Some(hit) = self.entries.borrow().get(&key).and_then(|entry| {
            entry
                .body
                .upgrade()
                .is_some_and(|live| Arc::ptr_eq(&live, body))
                .then(|| read(entry))
                .flatten()
        }) {
            return hit;
        }
        let value = compute(body.as_ref());
        let mut entries = self.entries.borrow_mut();
        let entry = entries.entry(key).or_insert_with(|| CachedBodyMass {
            body: Arc::downgrade(body),
            volume: None,
            area: None,
            moments: None,
        });
        if !entry
            .body
            .upgrade()
            .is_some_and(|live| Arc::ptr_eq(&live, body))
        {
            *entry = CachedBodyMass {
                body: Arc::downgrade(body),
                volume: None,
                area: None,
                moments: None,
            };
        }
        write(entry, value.clone());
        if entries.len() > 256 {
            entries.retain(|_, item| item.body.strong_count() > 0);
        }
        value
    }
}

fn measure_body_volume(body: &cadio_model::Body) -> Result<f64, String> {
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

fn measure_body_area(body: &cadio_model::Body) -> Option<f64> {
    mass::try_area(body)
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.)
}

fn measure_body_moments(body: &cadio_model::Body) -> Option<([f64; 3], [[f64; 3]; 3])> {
    let measured = mass::moments(body).ok()?;
    Some((
        [
            measured.centroid.x,
            measured.centroid.y,
            measured.centroid.z,
        ],
        measured.inertia,
    ))
}

impl Session {
    /// Cached physical solid volume of `feature`'s body (identical to [`Feature::measured_volume`]).
    pub(crate) fn feature_measured_volume(&self, feature: &Feature) -> Result<f64, String> {
        let body = feature.body.as_ref().ok_or("no body to measure")?;
        self.mass_cache.get_or_compute(
            body,
            |entry| entry.volume.clone(),
            |entry, val| entry.volume = Some(val),
            measure_body_volume,
        )
    }

    /// Cached physical solid volume of `feature`'s body, when valid.
    pub fn feature_volume(&self, feature: &Feature) -> Option<f64> {
        self.feature_measured_volume(feature).ok()
    }

    /// Cached surface area of `feature`'s body (identical to [`Feature::area`]).
    pub fn feature_area(&self, feature: &Feature) -> Option<f64> {
        let body = feature.body.as_ref()?;
        self.mass_cache.get_or_compute(
            body,
            |entry| entry.area,
            |entry, val| entry.area = Some(val),
            measure_body_area,
        )
    }

    /// Cached centroid and unit-density inertia tensor of `feature`'s body
    /// (identical to [`Feature::moments`]).
    pub fn feature_moments(&self, feature: &Feature) -> Option<([f64; 3], [[f64; 3]; 3])> {
        let body = feature.body.as_ref()?;
        self.mass_cache.get_or_compute(
            body,
            |entry| entry.moments,
            |entry, val| entry.moments = Some(val),
            measure_body_moments,
        )
    }
}

impl Feature {
    pub(super) fn measured_volume(&self) -> Result<f64, String> {
        let body = self.body.as_deref().ok_or("no body to measure")?;
        measure_body_volume(body)
    }

    pub fn volume(&self) -> Option<f64> {
        self.measured_volume().ok()
    }

    pub fn area(&self) -> Option<f64> {
        measure_body_area(self.body.as_deref()?)
    }
}

#[derive(Default)]
pub(super) struct VolumeTotal {
    sum: f64,
    pub unavailable: BTreeMap<String, String>,
}

impl VolumeTotal {
    pub fn add(&mut self, session: &Session, feature: &Feature, quantity: i64) {
        match session.feature_measured_volume(feature) {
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
            totals.volume.add(session, f, q);
            totals.area = totals
                .area
                .zip(session.feature_area(f))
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
    pub(super) fn of(
        session: &Session,
        part: &Feature,
        quantity: i64,
        unit: cadio_model::Unit,
    ) -> Self {
        let volume = session.feature_measured_volume(part);
        let link = super::links::link_of(part);
        let label = part.name.trim();
        Self {
            definition: part.id.clone(),
            name: part.name.clone(),
            quantity,
            unit: unit.as_str().to_owned(),
            volume: volume.as_ref().ok().map(|v| v * quantity as f64),
            area: session.feature_area(part).map(|v| v * quantity as f64),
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
