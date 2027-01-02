//! @cadio-feature
//! type_id: cadio.dsl/tslot_rail_bracket
//! version: 1.0.0
//! display_name: T-Slot Rail Bracket
//! category: brackets
//! summary: Cast-style 90-degree corner gusset bracket for 2020/3030/4040 aluminum T-slot extrusions with alignment keying tongues and mounting slots.
//!
//! @param extrusion_size | Extrusion Width | length | min=18 | max=50 | default=20 | unit=mm | Nominal T-slot extrusion profile width along Y (e.g. 20, 30, 40 mm)
//! @param leg_length | Leg Length | length | min=24 | max=100 | default=40 | unit=mm | Bracket leg length along X and Z
//! @param wall_thickness | Wall Thickness | length | min=3 | max=12 | default=5 | unit=mm | Horizontal and vertical leg plate thickness
//! @param slot_width | Bolt Slot Width | length | min=4.2 | max=9 | default=5.5 | unit=mm | T-nut bolt slot width (e.g. 5.5 mm for M5, 6.6 mm for M6)
//! @param slot_length | Bolt Slot Length | length | min=8 | max=36 | default=14 | unit=mm | Elongated mounting slot end-to-end length
//! @param alignment_tabs | Alignment Key Tabs | bool | default=true | Add centered keying tongues on both outer faces to engage the extrusion slot
//! @param dual_gussets | Side Gusset Walls | bool | default=true | Add twin side triangular stiffening walls around the corner pocket
//!
//! @require leg_length - wall_thickness - slot_length >= 6.0 | Leg length must exceed wall thickness + slot length by at least 6 mm
//! @require extrusion_size - slot_width >= 8.0 | Extrusion width must leave at least 4 mm cheek on each side of the bolt slot
//! @require slot_length - slot_width >= 2.0 | Slot length must exceed slot width by at least 2 mm

#[param(range = 18.0..=50.0)]
const extrusion_size: f64 = 20.0;
#[param(range = 24.0..=100.0)]
const leg_length: f64 = 40.0;
#[param(range = 3.0..=12.0)]
const wall_thickness: f64 = 5.0;
#[param(range = 4.2..=9.0)]
const slot_width: f64 = 5.5;
#[param(range = 8.0..=36.0)]
const slot_length: f64 = 14.0;
const alignment_tabs: bool = true;
const dual_gussets: bool = true;

pub fn tslot_rail_bracket() -> Part {
    // 1. Main corner bracket body on Plane::XZ (`u = x`, `v = -z`).
    //    When `dual_gussets` is enabled, extrude the full triangular gusseted prism and cut the
    //    central inner pocket cleanly so the twin side walls are 100% flush with zero coplanar unions.
    let mut part = if dual_gussets {
        let outer_profile = Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [0.0, -leg_length],
                [wall_thickness, -leg_length],
                [leg_length, -wall_thickness],
                [leg_length, 0.0],
                [0.0, 0.0],
            ])
            .extrude_symmetric(mm(extrusion_size));
        let rib_wall = 3.0;
        let pocket_w = extrusion_size - 2.0 * rib_wall;
        let pocket_profile = Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [wall_thickness, -(leg_length + 4.0)],
                [leg_length + 4.0, -(leg_length + 4.0)],
                [leg_length + 4.0, -wall_thickness],
                [wall_thickness, -wall_thickness],
            ])
            .extrude_symmetric(mm(pocket_w));
        Part::new("tslot_rail_bracket")
            .sketch("outer_prism", outer_profile)
            .sketch("inner_pocket", pocket_profile)
            .cut("bracket_core", "outer_prism", "inner_pocket")
    } else {
        let l_profile = Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [0.0, -leg_length],
                [wall_thickness, -leg_length],
                [wall_thickness, -wall_thickness],
                [leg_length, -wall_thickness],
                [leg_length, 0.0],
                [0.0, 0.0],
            ])
            .extrude_symmetric(mm(extrusion_size));
        Part::new("tslot_rail_bracket").sketch("bracket_core", l_profile)
    };
    let mut current = "bracket_core".to_string();

    // 2. Optional centered alignment keying tongues protruding 2 mm into the mating T-slots.
    if alignment_tabs {
        let tab_w = if slot_width < 6.0 { slot_width } else { 6.0 };
        let tab_h = 2.0;
        let embed = 1.5;
        let total_t = tab_h + embed;
        let tab_len = 8.0;
        let tab_pos = leg_length - 6.0;

        part = part
            .box_(
                "bottom_tab",
                mm(tab_len),
                mm(tab_w),
                mm(total_t * 0.5),
                mm(total_t * 0.5),
            )
            .place_feature(
                "bottom_tab_place",
                "bottom_tab",
                Placement::at(mm(tab_pos), mm(0.0), mm(embed - total_t * 0.5)),
            )
            .union("after_bottom_tab", &current, "bottom_tab")
            .box_(
                "back_tab",
                mm(total_t),
                mm(tab_w),
                mm(tab_len * 0.5),
                mm(tab_len * 0.5),
            )
            .place_feature(
                "back_tab_place",
                "back_tab",
                Placement::at(mm(embed - total_t * 0.5), mm(0.0), mm(tab_pos)),
            )
            .union("after_tabs", "after_bottom_tab", "back_tab");
        current = "after_tabs".to_string();
    }

    // 3. Elongated mounting slots through the horizontal base leg (along X) and vertical wall leg (along Z).
    let slot_center = wall_thickness + (leg_length - wall_thickness) * 0.5;
    let cut_depth = wall_thickness + 8.0;
    part = part
        .slot("base_slot", mm(slot_length), mm(slot_width), mm(cut_depth))
        .place_feature(
            "base_slot_place",
            "base_slot",
            Placement::at(mm(slot_center), mm(0.0), mm(wall_thickness * 0.5)),
        )
        .subtract("after_base_slot", &current, "base_slot")
        .slot("wall_slot", mm(slot_length), mm(slot_width), mm(cut_depth))
        .place_feature(
            "wall_slot_place",
            "wall_slot",
            Placement::at(mm(wall_thickness * 0.5), mm(0.0), mm(slot_center)).rolled(90.0),
        )
        .subtract("tslot_rail_bracket", "after_base_slot", "wall_slot");

    part
}
