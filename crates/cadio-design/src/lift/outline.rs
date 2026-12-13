//! Emit sketch vertices together with their projected edge references.
use super::*;

pub(super) fn emit(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    part_name: &str,
    record: &Record,
    p: &CreateProfileParams,
) {
    w.push_str("                .closed_loop([");
    for (idx, pt) in p.points.iter().enumerate() {
        if idx > 0 {
            w.push_str(", ");
        }
        w.push_str("[");
        w.push_coord(pt[0], record, &format!("points[{idx}][0]"), bindings);
        w.push_str(", ");
        w.push_coord(pt[1], record, &format!("points[{idx}][1]"), bindings);
        w.push_str("]");
    }
    w.push_line("])");

    for link in &p.projections {
        let [start, end] = link.vertices;
        w.push_line(&format!(
            "                .project_edge({}, {}, {start:?}, {end:?})",
            rust_str(strip_part_prefix(part_name, &link.entity)),
            link.edge
        ));
    }
}
