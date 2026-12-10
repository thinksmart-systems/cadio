//! Product definitions and geometric representation contexts for transferable STEP shapes.
use super::{Entities, references};

/// Link the part's solids and its file units to a product definition. PMI describes this same part.
pub(super) fn part_shape(
    entities: &mut Entities,
    application: u64,
    product_context: u64,
    length_unit: u64,
    solids: &[u64],
) -> u64 {
    entities.add(
        "APPLICATION_PROTOCOL_DEFINITION",
        format!("'international standard','automotive_design',2000,#{application}"),
    );
    let definition_context = entities.add(
        "PRODUCT_DEFINITION_CONTEXT",
        format!("'part definition',#{application},'design'"),
    );
    let product = entities.add("PRODUCT", format!("'part','part','',(#{product_context})"));
    let formation = entities.add("PRODUCT_DEFINITION_FORMATION", format!("'','',#{product}"));
    let definition = entities.add(
        "PRODUCT_DEFINITION",
        format!("'design','',#{formation},#{definition_context}"),
    );

    let context = representation_context(entities, length_unit);
    let representation = entities.add(
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        format!("'part',{},#{context}", references(solids)),
    );
    bind(entities, definition, representation)
}

pub(super) fn representation_context(entities: &mut Entities, length_unit: u64) -> u64 {
    let angle = entities.add_complex("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");
    let solid_angle =
        entities.add_complex("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())");
    entities.add_complex(&format!(
        "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#{length_unit},#{angle},#{solid_angle}))REPRESENTATION_CONTEXT('',''))"
    ))
}

/// Associate one product definition (a part or assembly) with its representation.
pub(super) fn bind(entities: &mut Entities, definition: u64, representation: u64) -> u64 {
    let shape = entities.add("PRODUCT_DEFINITION_SHAPE", format!("'','',#{definition}"));
    entities.add(
        "SHAPE_DEFINITION_REPRESENTATION",
        format!("#{shape},#{representation}"),
    );
    shape
}
