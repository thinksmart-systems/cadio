use super::{Placement, mate_solver, pattern_mat_mul, pattern_mat_vec};
use cadio_model::OccurrencePlacement;

pub(super) fn compose_occurrence_placements(
    parent: cadio_model::OccurrencePlacement,
    local: cadio_model::OccurrencePlacement,
) -> Placement {
    let rp = mate_solver::euler_to_rotation_matrix(parent.spin, parent.tilt, parent.roll);
    let rl = mate_solver::euler_to_rotation_matrix(local.spin, local.tilt, local.roll);
    let rc = pattern_mat_mul(rp, rl);
    let (spin, tilt, roll) = mate_solver::rotation_matrix_to_euler(rc);
    let offset = pattern_mat_vec(rp, [local.x, local.y, local.z]);
    Placement::from_degrees(
        parent.x + offset[0],
        parent.y + offset[1],
        parent.z + offset[2],
        spin,
        tilt,
        roll,
    )
}

/// Express an evaluated world placement in the immediate parent's frame.
pub(super) fn relative_to(
    parent: OccurrencePlacement,
    world: OccurrencePlacement,
) -> OccurrencePlacement {
    let r = mate_solver::euler_to_rotation_matrix(parent.spin, parent.tilt, parent.roll);
    let inverse = std::array::from_fn(|i| std::array::from_fn(|j| r[j][i]));
    let rw = mate_solver::euler_to_rotation_matrix(world.spin, world.tilt, world.roll);
    let (spin, tilt, roll) = mate_solver::rotation_matrix_to_euler(pattern_mat_mul(inverse, rw));
    let [x, y, z] = pattern_mat_vec(
        inverse,
        [world.x - parent.x, world.y - parent.y, world.z - parent.z],
    );
    OccurrencePlacement {
        x,
        y,
        z,
        spin,
        tilt,
        roll,
    }
}
