//! Public STEP export uses the same evaluated parts and placements as a linked document.
use super::{
    CallCtx, CommandError, ExportStepParams, JsonSchema, Serialize, export_body,
    resolve_export_path,
};
use crate::session::links::document_parts;
use cadio_exchange::step::{StepOccurrence, step_products};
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
    let write_part = |id: String, body: &cadio_model::Body| {
        let pmi = ctx.session.pmi_model_for_body(&id);
        if pmi.is_empty() {
            cadio_exchange::write_step(Path::new(&path), body, ctx.session.unit())
                .map_err(|e| CommandError::Refused(e.to_string()))?;
        } else {
            cadio_exchange::write_step_with_semantic_pmi_for_body(
                Path::new(&path),
                body,
                &id,
                ctx.session.unit(),
                cadio_model::Unit::Millimetre,
                &pmi,
            )
            .map_err(|e| CommandError::Refused(e.to_string()))?;
        }
        Ok(ExportStepResult::Part {
            path: path.clone(),
            id,
            faces: body.face_count(),
        })
    };
    if let Some(id) = params.id {
        let (id, body) = export_body(ctx, Some(&id))?;
        return write_part(id, &body);
    }

    let model = document_parts(ctx.session, "").map_err(CommandError::Refused)?;
    if model.parts.is_empty() {
        return Err(CommandError::Refused(
            "there is no body to write out".to_owned(),
        ));
    }
    // Only a standalone member names its own definition. Consumed tool instances
    // are history and cannot carry the finished part's placement.
    if let [part] = model.parts.as_slice()
        && part.member.as_slice() == std::slice::from_ref(&part.definition)
    {
        let body = ctx
            .session
            .operand(&part.definition)
            .map_err(CommandError::Refused)?;
        return write_part(part.definition.clone(), &body);
    }
    if !ctx.session.pmi_model().is_empty() {
        return Err(CommandError::Refused(
            "assembly STEP export does not yet preserve semantic MBD/PMI annotations; pass `id` \
             to export a single annotated part with STEP AP242 PMI"
                .to_owned(),
        ));
    }
    let parts: Vec<_> = model
        .parts
        .into_iter()
        .map(|p| StepOccurrence {
            definition: p.definition,
            placement: p.placement,
            quantity: p.quantity,
            parents: p.parents,
        })
        .collect();
    let products = step_products(
        ctx.session.name().to_owned(),
        ctx.session.unit(),
        &parts,
        model
            .definitions
            .into_iter()
            .map(|def| (def.id, def.name, def.body)),
    )
    .map_err(|err| CommandError::Refused(err.to_string()))?;
    cadio_exchange::step::write_step_nested_assembly(Path::new(&path), &products.assembly)
        .map_err(|e| CommandError::Refused(e.to_string()))?;
    Ok(ExportStepResult::Assembly {
        path,
        definitions: products.definitions,
        instances: products.instances,
    })
}
