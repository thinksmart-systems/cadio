use std::collections::BTreeSet;

use cadio_model::{Body, EntityId};

use crate::error::KernelError;
use crate::validate::{ValidationError, validate};

pub(super) fn validate_body(body: &Body) -> Result<(), KernelError> {
    validate(body).map_err(|err| match err {
        ValidationError::PositiveVolume | ValidationError::DegenerateEdge => {
            KernelError::Degenerate { what: err.check() }
        }
        other => KernelError::InvalidTopology {
            check: other.check(),
        },
    })
}

pub(super) fn validate_edit(body: &Body, affected: &BTreeSet<EntityId>) -> Result<(), KernelError> {
    validate_body(body)?;
    crate::classify::validate_openings(body, |id| affected.contains(&id))
}
