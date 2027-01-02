//! The Part 21 entity graph separates shape dependencies from ancillary records.
use std::collections::{BTreeMap, BTreeSet};

use super::{
    ParsedInstance, Part21, StepError, StepSewingDiagnostic, diagnose_body, instance_of, named,
    statements,
};
use cadio_model::Body;

impl Part21 {
    pub(super) fn read(text: &str) -> Result<Self, StepError> {
        let mut part = Self::default();
        let mut entities = Vec::new();
        for (line, statement) in statements(text) {
            if statement.starts_with('#') {
                entities.push((line, instance_of(&statement, line)?));
            } else if !statement.is_empty() {
                part.header(&statement, line)?;
            }
        }
        let by_number: BTreeMap<_, _> = entities
            .iter()
            .map(|(_, entity)| (entity.number(), entity))
            .collect();
        let required = shape_dependencies(&by_number);
        let scoped_units = required.iter().any(|id| {
            by_number
                .get(id)
                .is_some_and(|entity| entity.has_kind("GLOBAL_UNIT_ASSIGNED_CONTEXT"))
        });
        let mut omitted = BTreeSet::new();
        for (line, entity) in entities {
            let used = required.is_empty() || required.contains(&entity.number());
            // A unit used only by a presentation record can still be looked up by number.
            // Its declaration must not become the geometry's default unit.
            let saved_units = (scoped_units && !used && entity.is_unit())
                .then(|| (part.si_unit.take(), part.conversion, part.angle_conversion));
            let number = entity.number();
            let result = part.entity(entity, line);
            if let Some((si, length, angle)) = saved_units {
                part.si_unit = si;
                part.conversion = length;
                part.angle_conversion = angle;
            }
            if let Err(error) = result {
                if used {
                    return Err(error);
                }
                omitted.insert(format!("STEP entity #{number} outside the shape: {error}"));
            }
        }
        part.omitted = omitted.into_iter().collect();
        Ok(part)
    }

    pub(super) fn diagnose(&self, body: &Body) -> StepSewingDiagnostic {
        let mut diagnostic = diagnose_body(body);
        diagnostic.warnings.extend(self.omitted.iter().cloned());
        diagnostic
    }
}

fn shape_dependencies(entities: &BTreeMap<u64, &ParsedInstance>) -> BTreeSet<u64> {
    let carries_solid = entities.values().any(|entity| entity.is_brep_solid());
    // Representations explicitly bound to a product shape definition remain shape roots even if
    // combined with `DRAUGHTING_MODEL`; unbound `DRAUGHTING_MODEL` complex views (e.g. AP242
    // presentation wrappers that mix in `TESSELLATED_SHAPE_REPRESENTATION`) are ancillary.
    let bound_shape_reps: BTreeSet<u64> = entities
        .values()
        .filter_map(|instance| {
            let ParsedInstance::Simple {
                entity, arguments, ..
            } = instance
            else {
                return None;
            };
            if entity != "SHAPE_DEFINITION_REPRESENTATION" {
                return None;
            }
            entity_refs(arguments).nth(1)
        })
        .collect();
    let mut pending: Vec<_> = entities
        .values()
        .filter(|entity| {
            !(entity.has_kind("DRAUGHTING_MODEL") && !bound_shape_reps.contains(&entity.number()))
                && entity.is_shape_root(carries_solid)
        })
        .map(|e| e.number())
        .collect();
    pending.extend(entities.values().filter_map(|instance| {
        let ParsedInstance::Simple {
            number,
            entity,
            arguments,
        } = instance
        else {
            return None;
        };
        if entity != "SHAPE_REPRESENTATION" {
            return None;
        }
        let items = named(arguments, 2).ok()?;
        // A placement-only representation may be a parent assembly or a drawing.
        // Its frame is reached through the actual transformation when used by a shape.
        entity_refs(items[0])
            .any(|id| {
                entities.get(&id).is_none_or(|item| {
                    !item.is_presentation_item() && !item.has_kind("AXIS2_PLACEMENT_3D")
                })
            })
            .then_some(*number)
    }));
    let mut required = BTreeSet::new();
    while let Some(number) = pending.pop() {
        if required.insert(number)
            && let Some(instance) = entities.get(&number)
        {
            match instance {
                ParsedInstance::Simple {
                    entity, arguments, ..
                } if entity == "SHAPE_REPRESENTATION" => {
                    if let Ok(items) = named(arguments, 2) {
                        pending.extend(entity_refs(items[0]).filter(|id| {
                            entities
                                .get(id)
                                .is_none_or(|item| !item.is_presentation_item())
                        }));
                        pending.extend(entity_refs(items[1]));
                    }
                }
                ParsedInstance::Simple {
                    entity, arguments, ..
                } if entity == "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION" => {
                    pending.extend(entity_refs(arguments).last());
                }
                ParsedInstance::Simple { arguments, .. } => pending.extend(entity_refs(arguments)),
                ParsedInstance::Complex { parts, .. } => {
                    // The occurrence uses the transform, not the presentation items in its
                    // two representations. Their shape payloads have their own roots.
                    pending.extend(
                        parts
                            .iter()
                            .filter(|(kind, _)| {
                                !matches!(
                                    kind.as_str(),
                                    "REPRESENTATION_RELATIONSHIP"
                                        | "SHAPE_REPRESENTATION_RELATIONSHIP"
                                )
                            })
                            .flat_map(|(_, args)| entity_refs(args)),
                    );
                }
            }
        }
    }
    required
}

fn entity_refs(arguments: &str) -> impl Iterator<Item = u64> + '_ {
    // Quoted STEP strings use doubled apostrophes for a literal apostrophe.
    arguments.split('\'').step_by(2).flat_map(|unquoted| {
        unquoted.split('#').skip(1).filter_map(|tail| {
            let end = tail
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(tail.len());
            tail[..end].parse().ok()
        })
    })
}

impl ParsedInstance {
    fn number(&self) -> u64 {
        match self {
            Self::Simple { number, .. } | Self::Complex { number, .. } => *number,
        }
    }

    fn has_kind(&self, kind: &str) -> bool {
        match self {
            Self::Simple { entity, .. } => entity == kind,
            Self::Complex { parts, .. } => parts.iter().any(|(name, _)| name == kind),
        }
    }

    fn is_presentation_item(&self) -> bool {
        let is_presentation = |kind: &str| {
            matches!(
                kind,
                "COMPOSITE_TEXT"
                    | "COMPOSITE_TEXT_WITH_EXTENT"
                    | "TEXT_LITERAL"
                    | "TEXT_LITERAL_WITH_EXTENT"
                    | "DRAUGHTING_CALLOUT"
                    | "LEADER_DIRECTED_CALLOUT"
                    | "ANNOTATION_CURVE_OCCURRENCE"
                    | "ANNOTATION_TEXT_OCCURRENCE"
                    | "ANNOTATION_FILL_AREA_OCCURRENCE"
            )
        };
        match self {
            Self::Simple { entity, .. } => is_presentation(entity),
            Self::Complex { parts, .. } => parts.iter().any(|(kind, _)| is_presentation(kind)),
        }
    }

    fn is_unit(&self) -> bool {
        self.has_kind("SI_UNIT") || self.has_kind("CONVERSION_BASED_UNIT")
    }

    // A solid is a geometry dependency even when the reader cannot build it.
    // Otherwise a supported sibling turns an incomplete import into a success.
    fn is_brep_solid(&self) -> bool {
        self.has_kind("MANIFOLD_SOLID_BREP")
            || self.has_kind("BREP_WITH_VOIDS")
            || self.has_kind("FACETED_BREP")
    }

    fn is_shape_root(&self, carries_solid: bool) -> bool {
        if self.is_brep_solid() || (!carries_solid && self.has_kind("GEOMETRIC_CURVE_SET")) {
            return true;
        }
        [
            "ADVANCED_BREP_SHAPE_REPRESENTATION",
            "FACETED_BREP_SHAPE_REPRESENTATION",
            "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
            "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
            "GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION",
            "TESSELLATED_SHAPE_REPRESENTATION",
            "SHELL_BASED_SURFACE_MODEL",
            "TESSELLATED_SOLID",
            "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION",
        ]
        .iter()
        .any(|kind| self.has_kind(kind))
    }
}
