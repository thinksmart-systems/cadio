//! Public STEP export uses the same evaluated parts and placements as a linked document.
use super::{
    CallCtx, CommandError, ExportStepParams, JsonSchema, Serialize, export_body,
    resolve_export_path,
};
use crate::session::links::LinkedPart;
use crate::session::links::{document_parts, is_assembly_definition};
use crate::session::placement::{compose_occurrence_placements, relative_to};
use cadio_exchange::step::{
    StepAssemblyChild as Child, StepAssemblyNode as Node, StepNestedAssembly,
};
use cadio_model::{AssemblyFrame, OccurrencePlacement as At};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum ExportStepResult {
    Part {
        path: String,
        id: String,
        faces: usize,
    },
    Assembly {
        path: String,
        definitions: usize,
        instances: usize,
    },
}

pub(super) fn run(
    ctx: &mut CallCtx<'_>,
    params: ExportStepParams,
) -> Result<ExportStepResult, CommandError> {
    let path = resolve_export_path(ctx, params.path, "step")?;
    if params.id.is_some()
        || !ctx
            .session
            .computed_features()
            .iter()
            .any(|f| f.occurrence().is_some() || is_assembly_definition(f))
    {
        let (id, body) = export_body(ctx, params.id.as_deref())?;
        cadio_exchange::write_step(Path::new(&path), &body, ctx.session.unit())
            .map_err(|e| CommandError::Refused(e.to_string()))?;
        return Ok(ExportStepResult::Part {
            path,
            id,
            faces: body.face_count(),
        });
    }

    let mut model = document_parts(ctx.session, "").map_err(CommandError::Refused)?;
    let mut products = Products::default();
    let mut instances = 0usize;
    for part in &mut model.parts {
        // STEP requires a separate usage record and frame for each physical copy.
        // Bound the expansion before allocating for a compact document quantity.
        const MAX_INSTANCES: usize = 100_000;
        let count = usize::try_from(part.quantity)
            .map_err(|_| CommandError::Refused("invalid assembly quantity".into()))?;
        if count > MAX_INSTANCES - instances {
            return Err(CommandError::Refused(format!(
                "STEP export supports up to {MAX_INSTANCES} placed instances"
            )));
        }
        instances += count;
        // Count physical leaves once, then emit the multiplicity at its owning level.
        for frame in &part.parents {
            if part.quantity < 1 || frame.quantity < 1 || part.quantity % frame.quantity != 0 {
                return Err(CommandError::Refused(
                    "invalid assembly mount quantity".into(),
                ));
            }
            part.quantity /= frame.quantity;
        }
    }
    let used: std::collections::BTreeSet<_> = model.parts.iter().map(|p| &p.definition).collect();
    for def in model.definitions {
        if used.contains(&def.id) {
            let name = if def.name.trim().is_empty() {
                def.id.clone()
            } else {
                def.name
            };
            products.parts.insert(
                def.id,
                Arc::new(Node::Part {
                    name,
                    body: Box::new(Arc::unwrap_or_clone(def.body)),
                    color_rgb: None,
                }),
            );
        }
    }
    let mut children =
        products.children(&model.parts.iter().collect::<Vec<_>>(), 0, At::at_origin())?;
    let mut name = ctx.session.name().to_owned();
    // A single imported root already defines the output coordinate system.
    if let [child] = children.as_slice()
        && child.placements == [At::at_origin()]
        && let Node::SubAssembly {
            name: root,
            children: content,
        } = child.node.as_ref()
    {
        name = root.clone();
        children = content.clone();
    }
    let assembly = StepNestedAssembly {
        name,
        unit: ctx.session.unit(),
        children,
    };
    cadio_exchange::step::write_step_nested_assembly(Path::new(&path), &assembly)
        .map_err(|e| CommandError::Refused(e.to_string()))?;
    Ok(ExportStepResult::Assembly {
        path,
        definitions: products.parts.len(),
        instances,
    })
}

#[derive(Default)]
struct Products {
    parts: BTreeMap<String, Arc<Node>>,
    assemblies: BTreeMap<String, Vec<Arc<Node>>>,
}

impl Products {
    fn children(
        &mut self,
        parts: &[&LinkedPart],
        depth: usize,
        parent: At,
    ) -> Result<Vec<Child>, CommandError> {
        let mut branches = BTreeMap::new();
        let mut leaves = BTreeMap::new();
        for &part in parts {
            if let Some(frame) = part.parents.get(depth) {
                branches
                    .entry((&frame.product, &frame.usage))
                    .or_insert_with(Vec::new)
                    .push(part);
            } else {
                let local = relative_to(parent, part.placement);
                leaves
                    .entry(&part.definition)
                    .or_insert_with(Vec::new)
                    .extend(std::iter::repeat_n(local, part.quantity as usize));
            }
        }
        let mut children = Vec::new();
        for (id, placements) in leaves {
            let node = self.parts.get(id).ok_or_else(|| {
                CommandError::Refused(format!("no evaluated STEP body for definition `{id}`"))
            })?;
            children.push(Child {
                node: node.clone(),
                placements,
            });
        }
        for group in branches.into_values() {
            let frame = &group[0].parents[depth];
            let world =
                compose_occurrence_placements(parent, frame.placement).to_occurrence_placement();
            let content = self.children(&group, depth + 1, world)?;
            let node = self.product(frame, content);
            children.push(Child {
                node,
                placements: vec![frame.placement; frame.quantity as usize],
            });
        }
        Ok(children)
    }

    // When a single occurrence has been edited or suppressed, split only the
    // affected product definition. Unchanged uses keep referencing the same node.
    fn product(&mut self, frame: &AssemblyFrame, children: Vec<Child>) -> Arc<Node> {
        let variants = self.assemblies.entry(frame.product.clone()).or_default();
        for node in variants.iter() {
            if let Node::SubAssembly {
                children: other, ..
            } = node.as_ref()
                && other.len() == children.len()
                && other.iter().zip(&children).all(|(a, b)| {
                    Arc::ptr_eq(&a.node, &b.node)
                        && a.placements.len() == b.placements.len()
                        && a.placements
                            .iter()
                            .zip(&b.placements)
                            .all(|(p, q)| same_placement(*p, *q))
                })
            {
                return node.clone();
            }
        }
        let name = if frame.name.trim().is_empty() {
            "Assembly".into()
        } else {
            frame.name.clone()
        };
        let node = Arc::new(Node::SubAssembly { name, children });
        variants.push(node.clone());
        node
    }
}

fn same_placement(a: At, b: At) -> bool {
    let delta = relative_to(a, b);
    [
        delta.x, delta.y, delta.z, delta.spin, delta.tilt, delta.roll,
    ]
    .into_iter()
    .all(|v| v.abs() < 1e-9)
}
