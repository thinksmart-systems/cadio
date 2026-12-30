//! @cadio-feature
//! type_id: cadio.dsl/bearing_boss
//! version: 1.0.0
//! display_name: Bearing Boss
//! category: mechanical
//! summary: Flanged precision bearing housing with bore seat, retention shoulder step, and optional mounting bolt circle.
//!
//! @param bore_diameter | Bearing Bore | length | min=8 | max=62 | default=22 | unit=mm | Bearing outer-race seat diameter (e.g. 22 mm for 608, 28 mm for 6001, 35 mm for 6202)
//! @param boss_od | Boss Outer Dia | length | min=16 | max=90 | default=34 | unit=mm | Cylindrical bearing housing outer diameter
//! @param boss_height | Boss Height | length | min=8 | max=60 | default=16 | unit=mm | Overall housing height including base flange along Z
//! @param shoulder_depth | Seat Depth | length | min=3 | max=45 | default=7 | unit=mm | Bearing counterbore seat depth from top face
//! @param flange_diameter | Flange Diameter | length | min=30 | max=130 | default=56 | unit=mm | Base mounting flange outer diameter
//! @param flange_thickness | Flange Thickness | length | min=2.5 | max=20 | default=6 | unit=mm | Base mounting flange thickness along Z
//! @param bolt_circle | Mounting Bolt Circle | bool | default=true | Drill equally spaced M4 mounting flange clearance holes
//! @param bolt_count | Bolt Hole Count | count | min=3 | max=6 | default=4 | unit=ea | Number of mounting flange holes on the bolt circle
//!
//! @require boss_od - bore_diameter >= 6.0 | Boss outer diameter must exceed bearing bore by at least 6 mm
//! @require flange_diameter - boss_od >= 14.0 | Flange diameter must exceed boss outer diameter by at least 14 mm
//! @require boss_height - flange_thickness >= 3.0 | Boss height must exceed flange thickness by at least 3 mm
//! @require boss_height - shoulder_depth >= 3.0 | Bearing seat depth must leave at least 3 mm retention shoulder

#[param(range = 8.0..=62.0)]
const bore_diameter: f64 = 22.0;
#[param(range = 16.0..=90.0)]
const boss_od: f64 = 34.0;
#[param(range = 8.0..=60.0)]
const boss_height: f64 = 16.0;
#[param(range = 3.0..=45.0)]
const shoulder_depth: f64 = 7.0;
#[param(range = 30.0..=130.0)]
const flange_diameter: f64 = 56.0;
#[param(range = 2.5..=20.0)]
const flange_thickness: f64 = 6.0;
const bolt_circle: bool = true;
#[param(range = 3..=6)]
const bolt_count: i64 = 4;

pub fn bearing_boss() -> Part {
    // 1. Base flange seated on `z = 0..flange_thickness` unioned with overlapped cylindrical boss.
    let flange_r = flange_diameter * 0.5;
    let boss_r = boss_od * 0.5;
    let upper_h = boss_height - flange_thickness * 0.5;
    let upper_z = flange_thickness * 0.5 + upper_h * 0.5;

    let mut part = Part::new("bearing_boss")
        .cylinder("flange", flange_r, flange_thickness)
        .place_feature(
            "flange_place",
            "flange",
            Placement::at(mm(0.0), mm(0.0), mm(flange_thickness * 0.5)),
        )
        .cylinder("boss_cyl", boss_r, upper_h)
        .place_feature(
            "boss_place",
            "boss_cyl",
            Placement::at(mm(0.0), mm(0.0), mm(upper_z)),
        )
        .union("housing_solid", "flange", "boss_cyl");

    // 2. Through shaft clearance bore leaving a 2.0 mm radial bearing retention shoulder lip.
    let through_r = bore_diameter * 0.5 - 2.0;
    let bore_r = bore_diameter * 0.5;
    let seat_h = shoulder_depth + 2.0;
    let seat_z = boss_height - shoulder_depth + seat_h * 0.5;
    let seat_cut_id = if bolt_circle {
        "after_seat"
    } else {
        "bearing_boss"
    };

    part = part
        .cylinder("through_bore", through_r, boss_height + 4.0)
        .place_feature(
            "through_place",
            "through_bore",
            Placement::at(mm(0.0), mm(0.0), mm(boss_height * 0.5)),
        )
        .cut("after_through", "housing_solid", "through_bore")
        .cylinder("bearing_seat", bore_r, seat_h)
        .place_feature(
            "seat_place",
            "bearing_seat",
            Placement::at(mm(0.0), mm(0.0), mm(seat_z)),
        )
        .cut(seat_cut_id, "after_through", "bearing_seat");

    // 3. Optional flange bolt circle of M4 clearance holes (`r = 2.1 mm`).
    if bolt_circle {
        let bcd_r = 0.25 * (boss_od + flange_diameter);
        let bolt_r = 2.1;
        let bolt_h = flange_thickness + 4.0;
        let bolt_z = flange_thickness * 0.5;
        let mut current = seat_cut_id.to_string();

        for i in 0..bolt_count {
            let theta = (i as f64) * 2.0 * PI / (bolt_count as f64);
            let bx = bcd_r * theta.cos();
            let by = bcd_r * theta.sin();
            let tool_id = format!("bolt_{i}");
            let place_id = format!("bolt_place_{i}");
            let cut_id = if i == bolt_count - 1 {
                "bearing_boss".to_string()
            } else {
                format!("after_bolt_{i}")
            };
            part = part
                .cylinder(&tool_id, bolt_r, bolt_h)
                .place_feature(
                    &place_id,
                    &tool_id,
                    Placement::at(mm(bx), mm(by), mm(bolt_z)),
                )
                .cut(&cut_id, &current, &tool_id);
            current = cut_id;
        }
    }

    part
}
