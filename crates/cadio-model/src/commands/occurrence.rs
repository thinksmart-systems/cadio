use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A part seen in a position: a definition's body, placed, this many times.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OccurrenceParams {
    /// The part this one shows: a feature that has a body.
    pub definition: String,
    #[serde(default)]
    #[schemars(title = "X", range(min = -1000.0, max = 1000.0))]
    pub x: f64,
    #[serde(default)]
    #[schemars(title = "Y", range(min = -1000.0, max = 1000.0))]
    pub y: f64,
    #[serde(default)]
    #[schemars(title = "Z", range(min = -1000.0, max = 1000.0))]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    #[schemars(title = "Spin", range(min = -180.0, max = 180.0))]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    #[schemars(title = "Tilt", range(min = -180.0, max = 180.0))]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    #[schemars(title = "Roll", range(min = -180.0, max = 180.0))]
    pub roll: f64,
    /// How many of the part sit here; at least one.
    #[serde(default = "super::one")]
    #[schemars(title = "Quantity", range(min = 1))]
    pub quantity: i64,
    /// The unit the placement is written in; absent means the document's own. A record
    /// from a document in another unit is refused rather than quietly moved.
    #[serde(default)]
    pub unit: Option<String>,
    /// Parent-local frames, from the product root to the immediate mount.
    /// The six placement fields are relative to that mount.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assembly_path: Vec<crate::AssemblyFrame>,
    /// Whether this occurrence is explicitly grounded as a fixed kinematic root.
    #[serde(default, skip_serializing_if = "is_false")]
    pub grounded: bool,
    /// Whether this occurrence belongs to a flexible sub-assembly promoted into the parent solver.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flexible: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl OccurrenceParams {
    /// Compose the resolved fields after parameter evaluation.
    pub fn world_placement(&self) -> crate::OccurrencePlacement {
        let local = crate::OccurrencePlacement {
            x: self.x,
            y: self.y,
            z: self.z,
            spin: self.spin,
            tilt: self.tilt,
            roll: self.roll,
        };
        if self.assembly_path.is_empty() {
            local
        } else {
            crate::AssemblyFrame::parent_pose(&self.assembly_path).compose(local)
        }
    }

    /// Validate the hierarchy before a command can place geometry or advance history.
    pub fn validate_path(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for frame in &self.assembly_path {
            if frame.product.trim().is_empty()
                || frame.usage.trim().is_empty()
                || frame.quantity < 1
                || !frame.placement.is_finite()
            {
                return Err(format!("invalid assembly mount for `{}`", frame.name));
            }
            if !seen.insert(&frame.product) {
                return Err(format!("assembly cycle at `{}`", frame.name));
            }
        }
        Ok(())
    }
}
