//! @cadio-feature
//! type_id: cadio.dsl/mounting_lug
//! version: 1.0.0
//! display_name: Mounting Lug
//! category: brackets
//! summary: Heavy-duty rounded mounting ear lug with configurable bore, stem reach, base foot, and optional counterbore recess.
//!
//! @param bore_diameter | Bore Diameter | length | min=3 | max=32 | default=8.4 | unit=mm | Through-bore clearance diameter (e.g. 6.6 M6, 8.4 M8, 10.5 M10)
//! @param ear_radius | Ear Radius | length | min=6 | max=45 | default=14 | unit=mm | Outer radius of the rounded lug head
//! @param stem_length | Stem Length | length | min=10 | max=80 | default=24 | unit=mm | Reach from mounting base plane to bore center along +X
//! @param thickness | Lug Thickness | length | min=3 | max=30 | default=10 | unit=mm | Lug plate extrusion thickness along Z
//! @param base_flange | Base Foot | bool | default=true | Add an integral weld/bolt mounting base pad at X = 0
//! @param counterbore | Counterbore Recess | bool | default=true | Add a concentric socket-head cap screw counterbore on the top face
//! @param counterbore_depth | Counterbore Depth | length | min=1 | max=18 | default=4 | unit=mm | Depth of the top counterbore recess when Counterbore Recess is enabled
//!
//! @require 2.0 * ear_radius - bore_diameter >= 6.0 | Ear outer diameter (2 * ear_radius) must exceed bore diameter by at least 6 mm
//! @require stem_length - bore_diameter * 0.5 >= 5.0 | Stem length must place bore cleanly clear of the base plane
//! @require if counterbore: thickness - counterbore_depth >= 2.5 | Counterbore depth must leave at least 2.5 mm remaining lug thickness
//! @require if counterbore: 2.0 * ear_radius - bore_diameter * 1.55 >= 3.0 | Ear radius is too small for the socket-head counterbore diameter
//! @require if counterbore: stem_length - bore_diameter * 0.775 >= 4.0 | Stem length must place counterbore cleanly clear of the base plane

#[param(range = 3.0..=32.0)]
const bore_diameter: f64 = 8.4;
#[param(range = 6.0..=45.0)]
const ear_radius: f64 = 14.0;
#[param(range = 10.0..=80.0)]
const stem_length: f64 = 24.0;
#[param(range = 3.0..=30.0)]
const thickness: f64 = 10.0;
const base_flange: bool = true;
const counterbore: bool = true;
#[param(range = 1.0..=18.0)]
const counterbore_depth: f64 = 4.0;

pub fn mounting_lug() -> Part {
    // 1. Rounded ear lug plate on Plane::XY extruded symmetrically along Z (`-thickness/2..+thickness/2`).
    let ear_profile = Sketch::on(Plane::XY)
        .closed_loop(vec![
            [0.0, -ear_radius],
            [stem_length, -ear_radius],
            [stem_length, ear_radius],
            [0.0, ear_radius],
        ])
        .arc(1, [stem_length + ear_radius, 0.0])
        .extrude_symmetric(mm(thickness));

    let mut part = Part::new("mounting_lug").sketch("ear_body", ear_profile);
    let mut current = "ear_body".to_string();

    // 2. Optional integral T-flange mounting base foot overlapped cleanly into the stem root.
    if base_flange {
        let base_t = if thickness * 0.6 > 4.0 {
            thickness * 0.6
        } else {
            4.0
        };
        let overlap = 2.0;
        let pad_len = base_t + overlap;
        let pad_w = 2.0 * ear_radius + 10.0;
        let pad_h = thickness + 8.0;
        let pad_x = overlap - pad_len * 0.5;
        part = part
            .box_(
                "base_pad",
                mm(pad_len),
                mm(pad_w),
                mm(pad_h * 0.5),
                mm(pad_h * 0.5),
            )
            .place_feature(
                "base_pad_place",
                "base_pad",
                Placement::at(mm(pad_x), mm(0.0), mm(0.0)),
            )
            .union("lug_with_base", &current, "base_pad");
        current = "lug_with_base".to_string();
    }

    // 3. Concentric through-bore at `(stem_length, 0, 0)`.
    let bore_r = bore_diameter * 0.5;
    let bore_cut_id = if counterbore {
        "after_bore"
    } else {
        "mounting_lug"
    };
    part = part
        .cylinder("lug_bore", bore_r, thickness + 4.0)
        .place_feature(
            "bore_place",
            "lug_bore",
            Placement::at(mm(stem_length), mm(0.0), mm(0.0)),
        )
        .cut(bore_cut_id, &current, "lug_bore");

    // 4. Optional top-face socket-head cap screw counterbore recess.
    if counterbore {
        let cb_r = bore_diameter * 0.775;
        let cb_h = counterbore_depth + 2.0;
        let cb_z = thickness * 0.5 - counterbore_depth + cb_h * 0.5;
        part = part
            .cylinder("cbore_tool", cb_r, cb_h)
            .place_feature(
                "cbore_place",
                "cbore_tool",
                Placement::at(mm(stem_length), mm(0.0), mm(cb_z)),
            )
            .cut("mounting_lug", bore_cut_id, "cbore_tool");
    }

    part
}
