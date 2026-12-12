//! Lifted from document `document` (mm, 2 record(s)).

use cadio_design::Part;

/// Part `document`.
pub fn document() -> Part {
    let bore: f64 = 22.4;
    Part::new("document")
        .box_named("f1", "Plate", 46.0, 46.0, 3.0, 3.0)
        .cut_hole("h2", "f1", bore / 2.0)
}
