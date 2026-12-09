//! The fixture project's design: one plate, a lid placed twice above it, and the gap it keeps.
//!
//! The placements are statements of the assembly, not of the parts: the program says where each
//! instance sits, the check measures the gap twice — once per instance — and the bill of
//! materials counts the definition twice without a second definition in the source.

use cadio_design::{Assembly, Part, Placement, Rule, mm};

/// The plate both lids sit above: 180 x 60 x 4.
pub fn base() -> Part {
    Part::new("base")
        .feature("wall", cadio_design::body_command(180.0, 60.0, 2.0, 2.0))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 60.0,
            density: Some(0.00124),
        })
}

/// One lid: 60 x 60 x 4.
pub fn lid() -> Part {
    Part::new("lid")
        .feature("wall", cadio_design::body_command(60.0, 60.0, 2.0, 2.0))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 25.0,
            density: Some(0.00124),
        })
}

/// One lid on each side of the plate: an assembly of its own, placed as a whole.
pub fn pair() -> Result<Assembly, String> {
    Assembly::new("pair")
        .place("lid", Placement::at(mm(-60.0), mm(0.0), mm(26.0)), 1)?
        .place("lid", Placement::at(mm(60.0), mm(0.0), mm(26.0)), 1)
}

/// The product: the plate once, the pair of lids once, and the gap the lid must keep.
pub fn product() -> Result<Assembly, String> {
    Assembly::new("product")
        .place("base", Placement::origin(), 1)?
        .place("pair", Placement::origin(), 1)?
        .fit("lid", "base", mm(22.0), mm(0.1))
}
