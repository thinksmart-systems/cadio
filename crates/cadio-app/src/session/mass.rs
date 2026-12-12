//! A missing measurement invalidates a total, never the imported geometry.
use std::collections::BTreeMap;

use super::Feature;
use cadio_kernel::mass;

impl Feature {
    pub(super) fn measured_volume(&self) -> Result<f64, String> {
        let body = self.body.as_deref().ok_or("no body to measure")?;
        // The kernel integral is signed (also used for orientation tests).
        // A physical volume needs a solid and a positive, finite result.
        if body.kind != cadio_model::BodyKind::Solid {
            return Err("volume requires a closed solid".into());
        }
        let volume = mass::try_volume(body).map_err(|error| error.to_string())?;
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
