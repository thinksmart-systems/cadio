//! Public STEP export uses the same evaluated parts and placements as a linked document.
use super::{
    CallCtx, CommandError, ExportStepParams, JsonSchema, Serialize, export_body,
    resolve_export_path,
};
use crate::session::links::{document_parts, is_assembly_definition};
use cadio_exchange::{StepExportAssembly, StepPartSpec};
use std::collections::BTreeMap;
use std::path::Path;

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

    let model = document_parts(ctx.session, "").map_err(CommandError::Refused)?;
    let mut by_definition = BTreeMap::new();
    let mut instances = 0usize;
    for part in model.parts {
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
        by_definition
            .entry(part.definition)
            .or_insert_with(Vec::new)
            .extend(std::iter::repeat_n(part.placement, count));
        instances += count;
    }
    let mut parts = Vec::new();
    for def in model.definitions {
        if let Some(placements) = by_definition.remove(&def.id) {
            parts.push(StepPartSpec {
                name: if def.name.trim().is_empty() {
                    def.id
                } else {
                    def.name
                },
                body: (*def.body).clone(),
                color_rgb: None,
                placements,
            });
        }
    }
    if let Some((id, _)) = by_definition.first_key_value() {
        return Err(CommandError::Refused(format!(
            "no evaluated STEP body for definition `{id}`"
        )));
    }
    let definitions = parts.len();
    let assembly = StepExportAssembly {
        name: ctx.session.name().to_owned(),
        unit: ctx.session.unit(),
        parts,
    };
    cadio_exchange::write_step_assembly(Path::new(&path), &assembly)
        .map_err(|e| CommandError::Refused(e.to_string()))?;
    Ok(ExportStepResult::Assembly {
        path,
        definitions,
        instances,
    })
}
