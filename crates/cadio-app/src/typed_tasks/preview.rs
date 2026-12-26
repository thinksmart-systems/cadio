use serde_json::Value;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewTone {
    Additive,
    Modify,
    Subtractive,
}

pub(crate) fn preview_tone(command: &str, params: &Value) -> Option<PreviewTone> {
    match command {
        cadio_model::commands::CREATE_BODY
        | cadio_model::commands::EXTRUDE_TO_LIMIT
        | "doc.create_cylinder"
        | "doc.create_slot"
        | "doc.torus"
        | "doc.revolve"
        | "doc.union_rod"
        | "doc.place"
        | "doc.combine_union" => Some(PreviewTone::Additive),
        cadio_model::commands::FILLET
        | cadio_model::commands::FILLET_VARIABLE
        | cadio_model::commands::FILLET_TRITANGENT
        | cadio_model::commands::FILLET_FACE_TO_FACE
        | cadio_model::commands::FILLET_VERTEX_SETBACK
        | cadio_model::commands::PARTITION
        | cadio_model::commands::CHAMFER
        | cadio_model::commands::SHELL
        | cadio_model::commands::OFFSET_FACES
        | cadio_model::commands::MOVE_FACES
        | "doc.combine_intersection" => Some(PreviewTone::Modify),
        "doc.cut"
        | "doc.cut_hole"
        | "doc.combine_removal"
        | cadio_model::commands::DELETE_FACES => Some(PreviewTone::Subtractive),
        cadio_model::commands::BOOLEAN | "doc.combine" => {
            match params.get("operation").and_then(Value::as_str) {
                Some("difference" | "removal") => Some(PreviewTone::Subtractive),
                Some("intersection") => Some(PreviewTone::Modify),
                _ => Some(PreviewTone::Additive),
            }
        }
        _ => None,
    }
}
