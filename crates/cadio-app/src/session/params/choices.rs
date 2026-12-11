//! Closed argument vocabularies and their defaults for task controls.
use super::AXES;

const COMBINE_OPERATIONS: &[&str] = &["union", "removal", "intersection"];
const BOOLEAN_OPERATIONS: &[&str] = &["union", "difference", "intersection"];
const PLANES: &[&str] = &["xy", "xz", "yz"];
const DIMENSION_KINDS: &[&str] = &["length", "radius"];
const UNITS: &[&str] = &["mm", "cm", "m", "in"];
const NAMED_VIEWS: &[&str] = &["front", "top", "right", "iso"];
const DISPLAY_STYLES: &[&str] = &["shaded", "shaded_edges", "wireframe", "see_through"];
const PICK_FILTERS: &[&str] = &["faces", "edges", "both"];

pub(super) fn closed_choices(command_id: &str, key: &str) -> Option<&'static [&'static str]> {
    match (command_id, key) {
        (_, "open") => Some(cadio_model::commands::OPEN_FACES),
        ("doc.combine", "operation") => Some(COMBINE_OPERATIONS),
        (_, "operation") => Some(BOOLEAN_OPERATIONS),
        (_, "axis") => Some(AXES),
        (_, "plane") => Some(PLANES),
        (_, "kind") => Some(DIMENSION_KINDS),
        (_, "unit") => Some(UNITS),
        ("doc.extrude_to_limit", "limit") => {
            Some(&["offset", "next", "through_all", "last", "until_geometry"])
        }
        ("doc.fillet", "overflow_mode") => {
            Some(&["none", "trim_at_keep_edge", "roll_over_keep_edge"])
        }
        ("view.named", "name") => Some(NAMED_VIEWS),
        ("view.style", "style") => Some(DISPLAY_STYLES),
        (_, "filter") => Some(PICK_FILTERS),
        _ => None,
    }
}

pub(super) fn default_choice_word(
    command_id: &str,
    key: &str,
    choices: &'static [&'static str],
) -> &'static str {
    match (command_id, key) {
        (_, "open") => "top",
        ("doc.combine", "operation") => "removal",
        (_, "operation") => "difference",
        (_, "axis") => "z",
        (_, "plane") => "xy",
        (_, "kind") => "length",
        (_, "unit") => "mm",
        ("view.named", "name") => "front",
        ("view.style", "style") => "shaded_edges",
        (_, "filter") => "both",
        _ => choices[0],
    }
}
