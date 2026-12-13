use super::Placement;
use cadio_model::OccurrencePlacement;

pub(super) fn compose_occurrence_placements(
    parent: OccurrencePlacement,
    local: OccurrencePlacement,
) -> Placement {
    let p = parent.compose(local);
    Placement::from_degrees(p.x, p.y, p.z, p.spin, p.tilt, p.roll)
}
