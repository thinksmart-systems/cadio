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
    let definition = definition(
        entities,
        "part",
        "part",
        "design",
        product_context,
        definition_context,
    );

    let context = representation_context(entities, length_unit);
    let representation = entities.add(
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        format!("'part',{},#{context}", references(solids)),
    );
    bind(entities, definition, representation)
}

/// Emit the definition chain. The identifier is not the human-readable, STEP-escaped name.
pub(super) fn definition(
    entities: &mut Entities,
    id: &str,
    escaped_name: &str,
    definition_id: &str,
    product_context: u64,
    definition_context: u64,
) -> u64 {
    let product = entities.add(
        "PRODUCT",
        format!("'{id}','{escaped_name}','',(#{product_context})"),
    );
    let formation = entities.add("PRODUCT_DEFINITION_FORMATION", format!("'','',#{product}"));
    entities.add(
        "PRODUCT_DEFINITION",
        format!("'{definition_id}','',#{formation},#{definition_context}"),
    )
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

/// Encode the display text independently of the product's stable identifier.
pub(super) fn encode_label(label: &str) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for c in label.chars() {
        match c {
            '\'' => text.push_str("''"),
            '\\' => text.push_str(r"\\"),
            ' '..='~' => text.push(c),
            _ if (c as u32) <= 0xffff => write!(text, "\\X2\\{:04X}\\X0\\", c as u32)
                .expect("writing to a String cannot fail"),
            _ => write!(text, "\\X4\\{:08X}\\X0\\", c as u32)
                .expect("writing to a String cannot fail"),
        }
    }
    text
}

/// Decode Part 21 display strings once. Preserve unknown directives verbatim.
pub(super) fn label(field: &str) -> String {
    let field = field.trim();
    let Some(raw) = field.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) else {
        return field.to_owned();
    };
    let flat = raw.replace(['\r', '\n'], "");
    let mut s = flat.as_str();
    let mut label = String::new();
    while let Some(c) = s.chars().next() {
        if let Some(rest) = s.strip_prefix("''") {
            label.push('\'');
            s = rest;
        } else if let Some(rest) = s.strip_prefix(r"\\") {
            label.push('\\');
            s = rest;
        } else if c == '\\'
            && let Some((chars, rest)) = directive(s)
        {
            label.push_str(&chars);
            s = rest;
        } else {
            label.push(c);
            s = &s[c.len_utf8()..];
        }
    }
    label
}

fn directive(s: &str) -> Option<(String, &str)> {
    if let Some(rest) = s.strip_prefix(r"\X\") {
        let (digits, tail) = rest.split_at_checked(2)?;
        return Some((
            char::from(u8::from_str_radix(digits, 16).ok()?).to_string(),
            tail,
        ));
    }
    let (width, rest) = if let Some(rest) = s.strip_prefix(r"\X2\") {
        (4, rest)
    } else {
        (8, s.strip_prefix(r"\X4\")?)
    };
    let (hex, tail) = rest.split_once(r"\X0\")?;
    if !hex.len().is_multiple_of(width) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut chars = String::new();
    for i in (0..hex.len()).step_by(width) {
        chars.push(char::from_u32(
            u32::from_str_radix(&hex[i..i + width], 16).ok()?,
        )?);
    }
    Some((chars, tail))
}
