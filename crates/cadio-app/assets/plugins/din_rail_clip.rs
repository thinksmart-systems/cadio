//! @cadio-feature
//! type_id: cadio.dsl/din_rail_clip
//! version: 1.0.0
//! display_name: DIN Rail Clip
//! category: enclosures
//! summary: EN 60715 top-hat 35 mm DIN rail snap-on mounting clip with fixed upper jaw, retention catch, optional release tab, and M3/M4 holes.
//!
//! @param rail_width | DIN Rail Width | length | min=15 | max=45 | default=35 | unit=mm | Nominal DIN rail outer flange width (35 mm standard EN 60715)
//! @param rail_lip_thickness | Rail Lip Clearance | length | min=1 | max=3 | default=1.6 | unit=mm | Groove height for the top-hat DIN rail edge lip
//! @param clip_width | Clip Extrusion Width | length | min=10 | max=60 | default=18 | unit=mm | Clip body width along the rail axis Y
//! @param back_thickness | Backplane Thickness | length | min=3 | max=10 | default=5 | unit=mm | Flat component mounting backplane thickness along Z
//! @param release_tab | Release Lever Tab | bool | default=true | Extend a lower thumb/screwdriver release tab below the snap catch
//! @param mounting_holes | Mounting Holes | bool | default=true | Drill two clearance holes through the flat mounting backplane
//! @param hole_diameter | Mounting Hole Dia | length | min=2.6 | max=6.6 | default=3.4 | unit=mm | Backplane screw clearance diameter (3.4 mm M3, 4.4 mm M4)
//!
//! @require if mounting_holes: clip_width - hole_diameter >= 4.0 | Clip width must exceed mounting hole diameter by at least 4 mm
//! @require if mounting_holes: rail_width - 2.0 * hole_diameter >= 6.0 | Rail width must leave adequate spacing for two mounting holes

#[param(range = 15.0..=45.0)]
const rail_width: f64 = 35.0;
#[param(range = 1.0..=3.0)]
const rail_lip_thickness: f64 = 1.6;
#[param(range = 10.0..=60.0)]
const clip_width: f64 = 18.0;
#[param(range = 3.0..=10.0)]
const back_thickness: f64 = 5.0;
const release_tab: bool = true;
const mounting_holes: bool = true;
#[param(range = 2.6..=6.6)]
const hole_diameter: f64 = 3.4;

pub fn din_rail_clip() -> Part {
    // 1. Single closed 2D cross-section on Plane::XZ (`u = x`, `v = -z`):
    //    - Flat component mounting face on z = +back_thickness (v = -back_thickness)
    //    - DIN rail mating pocket below z = 0 extending down to -jaw_depth along -Z (v > 0).
    let half_r = rail_width * 0.5;
    let jaw_wall = 4.5;
    let lip_hook = 3.2;
    let lower_catch = 1.8;
    let hook_t = 3.0;
    let groove_z = rail_lip_thickness;
    let jaw_bottom = groove_z + hook_t;
    let tab_ext = if release_tab { 10.0 } else { 0.0 };

    // Trace clockwise in (x, v = -z): top face is v = -back_thickness, rail seat is v = 0,
    // jaw hooks extend toward +v (negative Z).
    let pts = if release_tab {
        vec![
            [-(half_r + jaw_wall + tab_ext), -back_thickness],
            [half_r + jaw_wall, -back_thickness],
            [half_r + jaw_wall, jaw_bottom],
            [half_r - lip_hook, jaw_bottom],
            [half_r - lip_hook, groove_z],
            [half_r, groove_z],
            [half_r, 0.0],
            [-half_r, 0.0],
            [-half_r, groove_z],
            [-(half_r - lower_catch), groove_z],
            [-(half_r - lower_catch), jaw_bottom],
            [-(half_r + jaw_wall), jaw_bottom],
            [-(half_r + jaw_wall), 0.0],
            [-(half_r + jaw_wall + tab_ext), 0.0],
        ]
    } else {
        vec![
            [-(half_r + jaw_wall), -back_thickness],
            [half_r + jaw_wall, -back_thickness],
            [half_r + jaw_wall, jaw_bottom],
            [half_r - lip_hook, jaw_bottom],
            [half_r - lip_hook, groove_z],
            [half_r, groove_z],
            [half_r, 0.0],
            [-half_r, 0.0],
            [-half_r, groove_z],
            [-(half_r - lower_catch), groove_z],
            [-(half_r - lower_catch), jaw_bottom],
            [-(half_r + jaw_wall), jaw_bottom],
        ]
    };

    let clip_profile = Sketch::on(Plane::XZ)
        .closed_loop(pts)
        .extrude_symmetric(mm(clip_width));

    let base_id = if mounting_holes {
        "clip_body"
    } else {
        "din_rail_clip"
    };
    let mut part = Part::new("din_rail_clip").sketch(base_id, clip_profile);

    // 2. Optional twin mounting holes through the flat backplane (clear of jaw hooks).
    if mounting_holes {
        let hole_r = hole_diameter * 0.5;
        let hole_x = half_r * 0.48;
        let cut_h = back_thickness + 4.0;
        let cut_z = back_thickness * 0.5;
        part = part
            .cylinder("hole_pos", hole_r, cut_h)
            .place_feature(
                "hole_pos_place",
                "hole_pos",
                Placement::at(mm(hole_x), mm(0.0), mm(cut_z)),
            )
            .cut("after_hole_pos", "clip_body", "hole_pos")
            .cylinder("hole_neg", hole_r, cut_h)
            .place_feature(
                "hole_neg_place",
                "hole_neg",
                Placement::at(mm(-hole_x), mm(0.0), mm(cut_z)),
            )
            .cut("din_rail_clip", "after_hole_pos", "hole_neg");
    }

    part
}
