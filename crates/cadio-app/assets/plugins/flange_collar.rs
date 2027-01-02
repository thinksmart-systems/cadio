//! @cadio-feature
//! type_id: cadio.dsl/flange_collar
//! version: 1.0.0
//! display_name: Flange Collar
//! category: mechanical
//! summary: Bolted shaft mounting flange collar with hub, concentric bore, optional DIN keyway slot, and radial set-screw bore.
//!
//! @param shaft_diameter | Shaft Bore | length | min=6 | max=60 | default=12 | unit=mm | Concentric shaft bore diameter
//! @param collar_od | Hub Outer Dia | length | min=14 | max=100 | default=28 | unit=mm | Axial cylindrical hub outer diameter
//! @param collar_length | Overall Length | length | min=10 | max=60 | default=18 | unit=mm | Total axial collar height including flange along Z
//! @param flange_od | Flange Outer Dia | length | min=30 | max=150 | default=52 | unit=mm | Base mounting flange outer diameter
//! @param flange_thickness | Flange Thickness | length | min=3 | max=18 | default=6 | unit=mm | Base mounting flange thickness along Z
//! @param bolt_count | Flange Bolts | count | min=3 | max=6 | default=4 | unit=ea | Equally spaced M4 flange bolt holes on bolt circle
//! @param keyway | Shaft Keyway | bool | default=true | Cut a 4 mm x 2 mm axial keyway slot along +X inside the bore
//! @param set_screw | Radial Set Screw | bool | default=true | Drill a radial M3 set-screw bore through the -X hub wall
//!
//! @require collar_od - shaft_diameter >= 8.0 | Hub outer diameter must exceed shaft bore by at least 8 mm
//! @require flange_od - collar_od >= 14.0 | Flange outer diameter must exceed hub outer diameter by at least 14 mm
//! @require collar_length - flange_thickness >= 6.0 | Collar length must exceed flange thickness by at least 6 mm
//! @require if keyway: shaft_diameter >= 8.0 | Shaft bore must be at least 8 mm when axial keyway is enabled
//! @require if set_screw: collar_length - flange_thickness >= 8.0 | Exposed hub height must be at least 8 mm for the radial set-screw bore

#[param(range = 6.0..=60.0)]
const shaft_diameter: f64 = 12.0;
#[param(range = 14.0..=100.0)]
const collar_od: f64 = 28.0;
#[param(range = 10.0..=60.0)]
const collar_length: f64 = 18.0;
#[param(range = 30.0..=150.0)]
const flange_od: f64 = 52.0;
#[param(range = 3.0..=18.0)]
const flange_thickness: f64 = 6.0;
#[param(range = 3..=6)]
const bolt_count: i64 = 4;
const keyway: bool = true;
const set_screw: bool = true;

pub fn flange_collar() -> Part {
    // 1. Base flange on z = 0..flange_thickness unioned with overlapped cylindrical hub.
    let flange_r = flange_od * 0.5;
    let hub_r = collar_od * 0.5;
    let shaft_r = shaft_diameter * 0.5;
    let hub_h = collar_length - flange_thickness * 0.5;
    let hub_z = flange_thickness * 0.5 + hub_h * 0.5;

    let mut part = Part::new("flange_collar")
        .cylinder("flange", flange_r, flange_thickness)
        .place_feature(
            "flange_place",
            "flange",
            Placement::at(mm(0.0), mm(0.0), mm(flange_thickness * 0.5)),
        )
        .cylinder("hub", hub_r, hub_h)
        .place_feature(
            "hub_place",
            "hub",
            Placement::at(mm(0.0), mm(0.0), mm(hub_z)),
        )
        .union("collar_solid", "flange", "hub");

    // 2. Concentric through-shaft bore.
    part = part
        .cylinder("shaft_bore", shaft_r, collar_length + 4.0)
        .place_feature(
            "shaft_bore_place",
            "shaft_bore",
            Placement::at(mm(0.0), mm(0.0), mm(collar_length * 0.5)),
        )
        .cut("after_bore", "collar_solid", "shaft_bore");
    let mut current = "after_bore".to_string();

    // 3. Optional axial keyway slot (4 mm wide, 2 mm deep past bore wall along +X).
    if keyway {
        let kw = 4.0;
        let kd = 2.0;
        let slot_len = shaft_r + kd;
        let half_h = (collar_length + 4.0) * 0.5;
        part = part
            .box_("keyway_tool", mm(slot_len), mm(kw), mm(half_h), mm(half_h))
            .place_feature(
                "keyway_place",
                "keyway_tool",
                Placement::at(mm(slot_len * 0.5), mm(0.0), mm(collar_length * 0.5)),
            )
            .cut("after_keyway", &current, "keyway_tool");
        current = "after_keyway".to_string();
    }

    // 4. Optional radial M3 set-screw cross-bore through the -X hub wall (opposite keyway).
    if set_screw {
        let wall = hub_r - shaft_r;
        let tool_len = wall + 4.0;
        let tool_x = -(shaft_r + wall * 0.5);
        let tool_z = flange_thickness + (collar_length - flange_thickness) * 0.5;
        part = part
            .cylinder("set_screw_tool", 1.7, tool_len)
            .place_feature(
                "set_screw_place",
                "set_screw_tool",
                Placement::at(mm(tool_x), mm(0.0), mm(tool_z)).rolled(90.0),
            )
            .cut("after_set_screw", &current, "set_screw_tool");
        current = "after_set_screw".to_string();
    }

    // 5. Flange mounting bolt circle (`bolt_count` M4 clearance holes, r = 2.1 mm).
    let bcd_r = 0.25 * (collar_od + flange_od);
    let bolt_h = flange_thickness + 4.0;
    let bolt_z = flange_thickness * 0.5;
    for i in 0..bolt_count {
        let theta = (i as f64) * 2.0 * PI / (bolt_count as f64);
        let bx = bcd_r * theta.cos();
        let by = bcd_r * theta.sin();
        let tool_id = format!("bolt_{i}");
        let place_id = format!("bolt_place_{i}");
        let cut_id = if i == bolt_count - 1 {
            "flange_collar".to_string()
        } else {
            format!("after_bolt_{i}")
        };
        part = part
            .cylinder(&tool_id, 2.1, bolt_h)
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(bx), mm(by), mm(bolt_z)),
            )
            .cut(&cut_id, &current, &tool_id);
        current = cut_id;
    }

    part
}
