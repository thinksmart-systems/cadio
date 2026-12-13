//! Numeric ownership for placement calls.
use super::*;
impl TrackedPlacement {
    pub(super) fn origin_at(line: usize, active_loop: Option<usize>) -> Self {
        Self {
            placement: Placement::origin(),
            x: TrackedScalar::implicit(0.0, "Placement::origin() (implicit x)", line, active_loop),
            y: TrackedScalar::implicit(0.0, "Placement::origin() (implicit y)", line, active_loop),
            z: TrackedScalar::implicit(0.0, "Placement::origin() (implicit z)", line, active_loop),
            spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
            tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
            roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
        }
    }

    pub(super) fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
        [
            ("x", &self.x),
            ("y", &self.y),
            ("z", &self.z),
            ("spin", &self.spin),
            ("tilt", &self.tilt),
            ("roll", &self.roll),
        ]
        .into_iter()
        .map(|(key, scalar)| FieldRecordEntry {
            json_key: key.to_owned(),
            ownership: scalar.to_ownership(active_loop, key),
            binding_expr: scalar.as_binding_expr(),
        })
        .collect()
    }
}
