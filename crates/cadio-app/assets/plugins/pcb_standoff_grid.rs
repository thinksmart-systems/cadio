//! @cadio-feature
//! type_id: cadio.dsl/pcb_standoff_grid
//! version: 1.0.0
//! display_name: PCB Standoff Grid
//! category: electromechanical
//! summary: Parametric electronics PCB carrier tray with 4-corner standoffs (defaults to 58x49 mm SBC pattern), pilot bores, airflow window, and mounting ears.
//!
//! @param pitch_x | Hole Pitch X | length | min=22 | max=160 | default=58 | unit=mm | PCB corner mounting hole center-to-center pitch along X (58 mm for SBC)
//! @param pitch_y | Hole Pitch Y | length | min=22 | max=140 | default=49 | unit=mm | PCB corner mounting hole center-to-center pitch along Y (49 mm for SBC)
//! @param base_thickness | Tray Thickness | length | min=2 | max=10 | default=3 | unit=mm | Carrier base plate thickness along Z
//! @param standoff_height | Standoff Height | length | min=4 | max=30 | default=8 | unit=mm | Cylindrical standoff height above base plate along +Z
//! @param standoff_od | Standoff Outer Dia | length | min=5 | max=14 | default=7 | unit=mm | Cylindrical PCB boss outer diameter
//! @param screw_bore | Pilot Bore Dia | length | min=2 | max=5 | default=2.7 | unit=mm | Self-tapping or clearance screw bore diameter (e.g. 2.7 mm M3 tap / M2.5 clear)
//! @param center_cutout | SMD Airflow Window | bool | default=true | Cut a central rectangular clearance window for bottom SMD parts and cooling
//! @param mounting_ears | Outer Mounting Ears | bool | default=false | Add twin lateral M4 chassis mounting tabs on the +/-X edges
//!
//! @require standoff_od - screw_bore >= 2.2 | Standoff outer diameter must exceed pilot bore by at least 2.2 mm
//! @require pitch_x - standoff_od >= 12.0 | X pitch must leave at least 12 mm clearance between opposite standoffs
//! @require pitch_y - standoff_od >= 12.0 | Y pitch must leave at least 12 mm clearance between opposite standoffs

#[param(range = 22.0..=160.0)]
const pitch_x: f64 = 58.0;
#[param(range = 22.0..=140.0)]
const pitch_y: f64 = 49.0;
#[param(range = 2.0..=10.0)]
const base_thickness: f64 = 3.0;
#[param(range = 4.0..=30.0)]
const standoff_height: f64 = 8.0;
#[param(range = 5.0..=14.0)]
const standoff_od: f64 = 7.0;
#[param(range = 2.0..=5.0)]
const screw_bore: f64 = 2.7;
const center_cutout: bool = true;
const mounting_ears: bool = false;

pub fn pcb_standoff_grid() -> Part {
    // 1. Carrier base plate (with integrated +/-X chassis mounting ears in a single XY sketch
    //    when enabled, avoiding coplanar box-on-box unions) spanning z = 0..base_thickness.
    let plate_l = pitch_x + standoff_od + 6.0;
    let plate_w = pitch_y + standoff_od + 6.0;
    let half_t = base_thickness * 0.5;
    let mut part = if mounting_ears {
        let px = plate_l * 0.5;
        let py = plate_w * 0.5;
        let ex = px + 11.0;
        let ey = 7.0;
        let tray_profile = Sketch::on(Plane::XY)
            .closed_loop(vec![
                [-px, -py],
                [px, -py],
                [px, -ey],
                [ex, -ey],
                [ex, ey],
                [px, ey],
                [px, py],
                [-px, py],
                [-px, ey],
                [-ex, ey],
                [-ex, -ey],
                [-px, -ey],
            ])
            .extrude_symmetric(mm(base_thickness));
        Part::new("pcb_standoff_grid")
            .sketch("base_plate", tray_profile)
            .place_feature(
                "base_place",
                "base_plate",
                Placement::at(mm(0.0), mm(0.0), mm(half_t)),
            )
    } else {
        Part::new("pcb_standoff_grid")
            .box_(
                "base_plate",
                mm(plate_l),
                mm(plate_w),
                mm(half_t),
                mm(half_t),
            )
            .place_feature(
                "base_place",
                "base_plate",
                Placement::at(mm(0.0), mm(0.0), mm(half_t)),
            )
    };
    let mut current = "base_plate".to_string();

    // 3. Four corner cylindrical standoffs embedded halfway into the base plate.
    let hx = pitch_x * 0.5;
    let hy = pitch_y * 0.5;
    let boss_r = standoff_od * 0.5;
    let boss_h = standoff_height + half_t;
    let boss_z = half_t + boss_h * 0.5;
    let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)];

    for (idx, pos) in corners.iter().enumerate() {
        let boss_id = format!("standoff_{idx}");
        let place_id = format!("standoff_place_{idx}");
        let union_id = format!("after_standoff_{idx}");
        part = part
            .cylinder(&boss_id, boss_r, boss_h)
            .place_feature(
                &place_id,
                &boss_id,
                Placement::at(mm(pos.0), mm(pos.1), mm(boss_z)),
            )
            .union(&union_id, &current, &boss_id);
        current = union_id;
    }

    // 4. Concentric pilot/clearance bores through all 4 standoffs and base plate.
    let bore_r = screw_bore * 0.5;
    let total_h = base_thickness + standoff_height;
    let bore_h = total_h + 4.0;
    let bore_z = total_h * 0.5;
    for (idx, pos) in corners.iter().enumerate() {
        let tool_id = format!("pilot_{idx}");
        let place_id = format!("pilot_place_{idx}");
        let cut_id = if idx == 3 && !center_cutout && !mounting_ears {
            "pcb_standoff_grid".to_string()
        } else {
            format!("after_pilot_{idx}")
        };
        part = part
            .cylinder(&tool_id, bore_r, bore_h)
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(pos.0), mm(pos.1), mm(bore_z)),
            )
            .cut(&cut_id, &current, &tool_id);
        current = cut_id;
    }

    // 5. Optional central rectangular SMD clearance / airflow cutout.
    if center_cutout {
        let win_l = pitch_x - standoff_od - 6.0;
        let win_w = pitch_y - standoff_od - 6.0;
        let win_h = base_thickness + 4.0;
        let next_id = if mounting_ears {
            "after_cutout"
        } else {
            "pcb_standoff_grid"
        };
        part = part
            .box_(
                "center_window",
                mm(win_l),
                mm(win_w),
                mm(win_h * 0.5),
                mm(win_h * 0.5),
            )
            .place_feature(
                "window_place",
                "center_window",
                Placement::at(mm(0.0), mm(0.0), mm(half_t)),
            )
            .cut(next_id, &current, "center_window");
        current = next_id.to_string();
    }

    // 6. Optional M4 chassis bolt holes through the outer mounting ears.
    if mounting_ears {
        let hole_x = plate_l * 0.5 + 5.5;
        let hole_h = base_thickness + 4.0;
        part = part
            .cylinder("ear_hole_pos", 2.1, hole_h)
            .place_feature(
                "ear_hole_pos_place",
                "ear_hole_pos",
                Placement::at(mm(hole_x), mm(0.0), mm(half_t)),
            )
            .cut("after_ear_hole_pos", &current, "ear_hole_pos")
            .cylinder("ear_hole_neg", 2.1, hole_h)
            .place_feature(
                "ear_hole_neg_place",
                "ear_hole_neg",
                Placement::at(mm(-hole_x), mm(0.0), mm(half_t)),
            )
            .cut("pcb_standoff_grid", "after_ear_hole_pos", "ear_hole_neg");
    }

    part
}
