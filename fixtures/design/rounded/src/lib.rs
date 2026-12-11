//! The fixture project's design: one panel, its outline rounded at the corners and notched.
//!
//! The outline is one closed loop of lines and arcs, extruded once: there is no boolean here, so
//! the whole part is the profile. Its export is the case the mesh closure work is about — a cap
//! bounded by arcs, and a wall that is a strip of a cylinder.

use cadio_design::{Part, Rule, mm};
use cadio_model::commands::{Command, CreateProfileParams, ProfileArc};

/// One segment of a drawn outline: where it starts, and, for an arc, a point it passes through.
type Step = ([f64; 2], Option<[f64; 2]>);

fn line(x: f64, y: f64) -> Step {
    ([x, y], None)
}

/// An arc that starts at (`from_x`, `from_y`) and bulges toward (`toward_x`, `toward_y`) by
/// `radius` in each direction: the point it passes through is the corner of that box.
fn arc(from_x: f64, from_y: f64, toward_x: f64, toward_y: f64, radius: f64) -> Step {
    let corner = radius * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
    (
        [from_x, from_y],
        Some([
            toward_x - corner * toward_x.signum(),
            toward_y - corner * toward_y.signum(),
        ]),
    )
}

/// A 100 x 60 panel, its four corners rounded by `radius`, with a slot-shaped notch cut into the
/// middle of the top edge: 20 wide and 8 deep, its two inner corners rounded by their own radius.
fn outline(radius: f64) -> Vec<Step> {
    let (half_width, half_height) = (50.0, 30.0);
    let (inner_x, inner_y) = (half_width - radius, half_height - radius);
    let (notch_half, notch_depth, inner) = (10.0, 8.0, 3.0);
    let floor = half_height - notch_depth;
    // A concave corner's arc passes through the point halfway round it from its own centre.
    let bulge = inner * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
    vec![
        // Bottom edge, then the bottom right corner.
        line(-inner_x, -half_height),
        arc(inner_x, -half_height, half_width, -half_height, radius),
        // Right edge, then the top right corner.
        line(half_width, -inner_y),
        arc(half_width, inner_y, half_width, half_height, radius),
        // Top edge to the notch's lip, down its right wall, and its right inner corner.
        line(inner_x, half_height),
        line(notch_half, half_height),
        // The notch's right wall is the segment from the lip to here, and this point is where its
        // inner corner's arc begins.
        (
            [notch_half, floor + inner],
            Some([notch_half - inner + bulge, floor + inner - bulge]),
        ),
        // Its floor, and its left inner corner.
        line(notch_half - inner, floor),
        (
            [-notch_half + inner, floor],
            Some([-notch_half + inner - bulge, floor + inner - bulge]),
        ),
        // Up the left wall, out to the top edge, and the top left corner.
        line(-notch_half, floor + inner),
        line(-notch_half, half_height),
        arc(-inner_x, half_height, -half_width, half_height, radius),
        // Left edge and the bottom left corner.
        line(-half_width, inner_y),
        arc(-half_width, -inner_y, -half_width, -half_height, radius),
    ]
}

fn profile(radius: f64) -> Command {
    let steps = outline(radius);
    Command::CreateProfile(CreateProfileParams {
        projections: Vec::new(),
        points: steps.iter().map(|(start, _)| *start).collect(),
        arcs: steps
            .iter()
            .enumerate()
            .filter_map(|(after, (_, through))| {
                through.map(|through| ProfileArc { after, through })
            })
            .collect(),
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below: 2.0,
        above: 2.0,
        plane: Some("xy".to_owned()),
        at: 0.0,
        name: None,
    })
}

/// The panel. The corner radius is the number an edit moves: at 8 the outline closes, and past a
/// quarter of the shorter side two rounded corners run into each other and the outline is refused.
pub fn rounded() -> Part {
    Part::new("rounded")
        .feature("panel", profile(8.0))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 60.0,
            density: Some(0.00124),
        })
}
