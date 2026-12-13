//! Build STEP products from evaluated occurrences and their parent-local frames.
use super::{StepAssemblyChild as Child, StepAssemblyNode as Node, StepError, StepNestedAssembly};
use cadio_model::{AssemblyFrame, Body, OccurrencePlacement as At, Unit};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// A solved world placement, including copies at all parent mounts.
pub struct StepOccurrence {
    pub definition: String,
    pub placement: At,
    pub quantity: i64,
    pub parents: Vec<AssemblyFrame>,
}

/// The hierarchy to serialize and the physical counts it represents.
pub struct StepProducts {
    pub assembly: StepNestedAssembly,
    pub definitions: usize,
    pub instances: usize,
}

/// Resolve used definitions by ID. Share bodies and unchanged subassemblies across mounts.
pub fn step_products(
    mut name: String,
    unit: Unit,
    parts: &[StepOccurrence],
    definitions: impl IntoIterator<Item = (String, String, Arc<Body>)>,
) -> Result<StepProducts, StepError> {
    let mut products = Products::default();
    let mut uses = Vec::new();
    for part in parts {
        // STEP requires a separate usage record and frame for each physical copy.
        // Bound the expansion before allocating for a compact document quantity.
        const MAX_INSTANCES: usize = 100_000;
        let count = usize::try_from(part.quantity)
            .map_err(|_| StepError::Unsupported("invalid assembly quantity".into()))?;
        if count == 0 {
            return Err(StepError::Unsupported("invalid assembly quantity".into()));
        }
        if count > MAX_INSTANCES - uses.len() {
            return Err(StepError::Unsupported(format!(
                "STEP export supports up to {MAX_INSTANCES} placed instances"
            )));
        }
        uses.extend((0..part.quantity).map(|i| (part, i)));
    }
    let instances = uses.len();
    let used: BTreeSet<_> = parts.iter().map(|p| &p.definition).collect();
    for (id, label, body) in definitions {
        if used.contains(&id) {
            let name = if label.trim().is_empty() {
                id.clone()
            } else {
                label
            };
            products.parts.insert(
                id,
                Arc::new(Node::Part {
                    name,
                    body: Box::new(Arc::unwrap_or_clone(body)),
                    color_rgb: None,
                }),
            );
        }
    }
    let mut children = products.children(uses, 0, At::at_origin())?;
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
    Ok(StepProducts {
        assembly: StepNestedAssembly {
            name,
            unit,
            children,
        },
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
        parts: Vec<(&StepOccurrence, i64)>,
        depth: usize,
        parent: At,
    ) -> Result<Vec<Child>, StepError> {
        let mut branches = BTreeMap::new();
        let mut leaves = BTreeMap::new();
        for (part, copy) in parts {
            if let Some(frame) = part.parents.get(depth) {
                // Spread each edited leaf count over its mounts in order. Only
                // mounts with different contents need separate product definitions.
                let n = frame.quantity;
                if n < 1 {
                    return Err(StepError::Unsupported(
                        "invalid assembly mount quantity".into(),
                    ));
                }
                branches
                    .entry((&frame.product, &frame.usage, copy % n))
                    .or_insert_with(|| (frame, Vec::new()))
                    .1
                    .push((part, copy / n));
            } else {
                let local = part.placement.relative_to(parent);
                leaves
                    .entry(&part.definition)
                    .or_insert_with(Vec::new)
                    .push(local);
            }
        }
        let mut children = Vec::new();
        for (id, placements) in leaves {
            let node = self.parts.get(id).ok_or_else(|| {
                StepError::Unsupported(format!("no evaluated STEP body for definition `{id}`"))
            })?;
            children.push(Child {
                node: node.clone(),
                placements,
            });
        }
        for (frame, group) in branches.into_values() {
            let world = parent.compose(frame.placement);
            let content = self.children(group, depth + 1, world)?;
            let node = self.product(frame, content);
            children.push(Child {
                node,
                placements: vec![frame.placement],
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
    let delta = b.relative_to(a);
    [
        delta.x, delta.y, delta.z, delta.spin, delta.tilt, delta.roll,
    ]
    .into_iter()
    .all(|v| v.abs() < 1e-9)
}
