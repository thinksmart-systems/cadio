//! Assembly fit, mate, DOF drag, sub-assembly import, and external link command parameters.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::validation::{validate_finite_vec3, validate_nonzero_vec3, validate_optional_name};
use super::{default_fit_tolerance, is_false, one};
use crate::mate::{AssemblyMate, MateKind, TopologyAnchor};

/// A fit declared between two parts.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FitParams {
    /// One of the two parts.
    pub a: String,
    /// The other part.
    pub b: String,
    /// The gap the fit must land in, in the document's unit.
    #[schemars(title = "Declared gap", range(min = 0.0, max = 200.0))]
    pub declared: f64,
    /// The tolerance the comparison uses.
    #[serde(default = "default_fit_tolerance")]
    #[schemars(title = "Tolerance", range(min = 0.001, max = 10.0))]
    pub tolerance: f64,
}

/// A parametric mate connecting two occurrence topology anchors.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MateParams {
    /// Unique mate identifier.
    pub id: String,
    /// Anchor on the parent occurrence.
    pub parent: TopologyAnchor,
    /// Anchor on the child occurrence.
    pub child: TopologyAnchor,
    /// Constraint kind and parameters.
    pub kind: MateKind,
}

impl MateParams {
    /// Convert these parameters into an [`AssemblyMate`] contract.
    pub fn to_mate(&self) -> AssemblyMate {
        AssemblyMate {
            id: self.id.clone(),
            parent: self.parent.clone(),
            child: self.child.clone(),
            kind: self.kind.clone(),
        }
    }
}

/// Removal of a declared assembly mate by identity.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RemoveMateParams {
    /// Identity of the mate to remove.
    pub id: String,
}

/// Scalar update on an existing assembly mate (`distance`, `angle`, `revolute`, or `slider`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetMateValueParams {
    /// Identity of the mate to update.
    pub id: String,
    /// Updated scalar value (distance, angle in degrees, or slider offset).
    pub value: f64,
}

/// Interactive or committed drag of an assembly degree of freedom (`doc.drag_dof`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DragDofParams {
    /// Target occurrence or mate identity.
    pub target: String,
    /// Optional world-space displacement delta `[dx, dy, dz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<[f64; 3]>,
    /// Optional scalar DOF value (angle in degrees or translation offset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// Optional joint or drag axis direction `[ax, ay, az]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f64; 3]>,
    /// Whether to commit the solved pose to the document program as an undoable step.
    #[serde(default, skip_serializing_if = "is_false")]
    pub commit: bool,
}

impl DragDofParams {
    /// Validate that the drag request names a target, carries a finite movement spec, and has finite vectors.
    pub fn validate(&self) -> Result<(), String> {
        if self.target.trim().is_empty() {
            return Err("drag_dof names no target occurrence or mate identity".to_owned());
        }
        if self.delta.is_none() && self.value.is_none() {
            return Err("drag_dof requires at least one of `delta` or `value`".to_owned());
        }
        if let Some(delta) = self.delta {
            validate_finite_vec3("drag_dof delta", delta)?;
        }
        if let Some(value) = self.value
            && !value.is_finite()
        {
            return Err("drag_dof `value` must be finite".to_owned());
        }
        if let Some(axis) = self.axis {
            validate_nonzero_vec3("drag_dof axis", axis)?;
        }
        Ok(())
    }
}

/// Place the leaves of a `.cadio` or STEP sub-assembly at the given parent frame (`doc.import_subassembly`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ImportSubassemblyParams {
    /// Path to the external `.cadio` or `.step`/`.stp` sub-assembly file.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Optional display name for the imported sub-assembly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where the placed sub-assembly sits, along x.
    #[serde(default)]
    pub x: f64,
    /// Where the placed sub-assembly sits, along y.
    #[serde(default)]
    pub y: f64,
    /// Where the placed sub-assembly sits, along z.
    #[serde(default)]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    pub roll: f64,
    /// When `true`, promote internal sub-assembly mates into the parent coupled solver.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flexible: bool,
}

impl ImportSubassemblyParams {
    /// Convert placement fields into an [`crate::OccurrencePlacement`].
    pub fn placement(&self) -> crate::OccurrencePlacement {
        crate::OccurrencePlacement {
            x: self.x,
            y: self.y,
            z: self.z,
            spin: self.spin,
            tilt: self.tilt,
            roll: self.roll,
        }
    }

    /// Validate that the path is non-empty, optional name is non-empty, and placement floats are finite.
    pub fn validate(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("import_subassembly requires a non-empty `path`".to_owned());
        }
        validate_optional_name("import_subassembly", self.name.as_deref())?;
        for (what, value) in [
            ("x", self.x),
            ("y", self.y),
            ("z", self.z),
            ("spin", self.spin),
            ("tilt", self.tilt),
            ("roll", self.roll),
        ] {
            if !value.is_finite() {
                return Err(format!(
                    "`{what}` is not a finite number: a placement is a finite position and turn"
                ));
            }
        }
        Ok(())
    }
}

/// A read-only link to an external `.cadio` or STEP component, plus an optional first occurrence.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LinkComponentParams {
    /// The file, written relative to the document that declares the link: `parts/pin.step`.
    ///
    /// Deliberately not a filesystem-path schema field. A link is a document-relative reference
    /// rather than a file the caller picks: it is refused when absolute and enforced to land inside
    /// the project, and the channel's folder allow-list governs files a caller names, not files a
    /// document points at.
    pub path: String,
    /// The definition identity this link creates. Absent means the file's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The named configuration of the linked document to read, when it reads one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<String>,
    /// Whether to place one occurrence of the linked definition as well.
    #[serde(default)]
    pub place: bool,
    /// Where that occurrence sits, along x.
    #[serde(default)]
    pub x: f64,
    /// Where that occurrence sits, along y.
    #[serde(default)]
    pub y: f64,
    /// Where that occurrence sits, along z.
    #[serde(default)]
    pub z: f64,
    /// Degrees about z, applied first.
    #[serde(default)]
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    #[serde(default)]
    pub tilt: f64,
    /// Degrees about y, applied last.
    #[serde(default)]
    pub roll: f64,
    /// How many of the linked definition are placed: one or more.
    #[serde(default = "one")]
    pub quantity: i64,
}

impl LinkComponentParams {
    /// The occurrence placement this link states, when it places one.
    pub fn placement(&self) -> crate::OccurrencePlacement {
        crate::OccurrencePlacement {
            x: self.x,
            y: self.y,
            z: self.z,
            spin: self.spin,
            tilt: self.tilt,
            roll: self.roll,
        }
    }

    /// Validate the path, the optional identities, the placement and the quantity.
    pub fn validate(&self) -> Result<(), String> {
        let path = &self.path;
        if path.trim().is_empty() {
            return Err("link_component requires a non-empty `path`".to_owned());
        }
        // A link is a document-relative reference: an absolute path describes one machine's disk,
        // and a document has to survive being moved, so it is refused rather than shortened.
        let declared = crate::SourcePath::parse(path.clone()).map_err(|error| error.to_string())?;
        let link =
            crate::ExternalLink::new(declared).with_configuration(self.configuration.as_deref());
        link.file_kind().map_err(|error| error.to_string())?;
        link.validate().map_err(|error| error.to_string())?;
        if let Some(definition) = &self.definition {
            crate::DocumentLink::validate_definition(definition)
                .map_err(|error| error.to_string())?;
        }
        if !(1..=9999).contains(&self.quantity) {
            return Err(crate::OccurrenceError::BadQuantity {
                quantity: self.quantity,
            }
            .to_string());
        }
        for (what, value) in [
            ("x", self.x),
            ("y", self.y),
            ("z", self.z),
            ("spin", self.spin),
            ("tilt", self.tilt),
            ("roll", self.roll),
        ] {
            if !value.is_finite() {
                return Err(format!(
                    "`{what}` is not a finite number: a placement is a finite position and turn"
                ));
            }
        }
        Ok(())
    }
}

/// Reload every external link whose file changed (`doc.reload_links`), and report what happened.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReloadLinksParams {
    /// Optional single link definition to reload; absent reloads every link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

impl ReloadLinksParams {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(definition) = &self.definition
            && definition.trim().is_empty()
        {
            return Err("reload_links `definition` is present and names nothing".to_owned());
        }
        Ok(())
    }
}
