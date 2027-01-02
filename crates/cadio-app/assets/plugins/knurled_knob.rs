//! @cadio-feature
//! type_id: cadio.dsl/knurled_knob
//! version: 1.0.0
//! display_name: Knurled Knob
//! category: electromechanical
//! summary: Scalloped rotary encoder and potentiometer control knob with finger-grip flutes, dial skirt, shaft bore, set screw, and top pointer notch.
//!
//! @param knob_diameter | Knob Outer Dia | length | min=14 | max=64 | default=26 | unit=mm | Cylindrical fluted grip outer diameter
//! @param knob_height | Knob Height | length | min=10 | max=45 | default=18 | unit=mm | Overall axial knob height along Z
//! @param shaft_diameter | Shaft Bore Dia | length | min=3 | max=16 | default=6.2 | unit=mm | Blind shaft bore diameter (e.g. 6.2 mm for 6 mm encoder shaft)
//! @param bore_depth | Shaft Bore Depth | length | min=5 | max=38 | default=12 | unit=mm | Blind shaft bore depth from the bottom face
//! @param flute_count | Grip Flutes | count | min=4 | max=12 | default=8 | unit=ea | Number of evenly spaced scalloped finger-grip flutes around the rim
//! @param skirt_flange | Dial Skirt Flange | bool | default=true | Add a stepped lower dial skirt flange at the base of the knob
//! @param pointer_notch | Top Pointer Notch | bool | default=true | Cut a radial index indicator notch along +X on the top face
//! @param set_screw | Radial Set Screw | bool | default=true | Drill a radial M3 set-screw bore along -X into the shaft bore
//!
//! @require knob_diameter - shaft_diameter >= 8.0 | Knob diameter must exceed shaft bore by at least 8 mm for flute and wall clearance
//! @require knob_height - bore_depth >= 3.0 | Knob height must leave at least 3 mm solid crown above the shaft bore
//! @require if set_screw: bore_depth >= 7.0 | Shaft bore depth must be at least 7 mm when radial set screw is enabled

#[param(range = 14.0..=64.0)]
const knob_diameter: f64 = 26.0;
#[param(range = 10.0..=45.0)]
const knob_height: f64 = 18.0;
#[param(range = 3.0..=16.0)]
const shaft_diameter: f64 = 6.2;
#[param(range = 5.0..=38.0)]
const bore_depth: f64 = 12.0;
#[param(range = 4..=12)]
const flute_count: i64 = 8;
const skirt_flange: bool = true;
const pointer_notch: bool = true;
const set_screw: bool = true;

pub fn knurled_knob() -> Part {
    // 1. Main cylindrical grip core on z = 0..knob_height with optional stepped lower dial skirt.
    //    Overlapped at z = skirt_h * 0.5 so there are zero coplanar bottom faces.
    let knob_r = knob_diameter * 0.5;
    let raw_rib = knob_r * 0.10;
    let rib_h_rad = if raw_rib < 1.4 { raw_rib } else { 1.4 };
    let core_r = knob_r - rib_h_rad;
    let skirt_h = 3.5;

    let mut part = if skirt_flange {
        let skirt_r = knob_r + 3.0;
        let grip_h = knob_height - skirt_h * 0.5;
        let grip_z = skirt_h * 0.5 + grip_h * 0.5;
        Part::new("knurled_knob")
            .cylinder("skirt", skirt_r, skirt_h)
            .place_feature(
                "skirt_place",
                "skirt",
                Placement::at(mm(0.0), mm(0.0), mm(skirt_h * 0.5)),
            )
            .cylinder("grip_cyl", core_r, grip_h)
            .place_feature(
                "grip_place",
                "grip_cyl",
                Placement::at(mm(0.0), mm(0.0), mm(grip_z)),
            )
            .union("grip_body", "skirt", "grip_cyl")
    } else {
        Part::new("knurled_knob")
            .cylinder("grip_body", core_r, knob_height)
            .place_feature(
                "grip_place",
                "grip_body",
                Placement::at(mm(0.0), mm(0.0), mm(knob_height * 0.5)),
            )
    };
    let mut current = "grip_body".to_string();

    // 2. Raised axial CNC finger-grip ribs evenly spaced around the barrel (strictly between
    //    skirt/base and top crown ring so top and bottom circular rims stay clean).
    let chord = 2.0 * core_r * (PI / (flute_count as f64)).sin();
    let raw_w = chord * 0.34;
    let rib_w = if raw_w < 2.4 { raw_w } else { 2.4 };
    let embed = 1.6;
    let rib_radial = rib_h_rad + embed;
    let rib_center_r = core_r - embed + rib_radial * 0.5;
    let rib_z0 = if skirt_flange { skirt_h + 1.0 } else { 1.2 };
    let rib_z1 = knob_height - 1.2;
    let rib_len_z = rib_z1 - rib_z0;
    let rib_z = rib_z0 + rib_len_z * 0.5;

    // Choose phase so ribs stay strictly clear of the cardinal cylinder seams (0/90/180/270 deg),
    // the +X top pointer notch, and the -X radial set screw for every flute_count in 4..=12.
    let phase = if flute_count % 4 == 0 {
        0.5
    } else if flute_count % 2 == 0 {
        0.25
    } else {
        0.375
    };

    for i in 0..flute_count {
        let angle_deg = ((i as f64) + phase) * 360.0 / (flute_count as f64);
        let theta = angle_deg * PI / 180.0;
        let fx = rib_center_r * theta.cos();
        let fy = rib_center_r * theta.sin();
        let tool_id = format!("flute_{i}");
        let place_id = format!("flute_place_{i}");
        let union_id = format!("after_flute_{i}");
        part = part
            .box_(
                &tool_id,
                mm(rib_radial),
                mm(rib_w),
                mm(rib_len_z * 0.5),
                mm(rib_len_z * 0.5),
            )
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(fx), mm(fy), mm(rib_z)).turned(angle_deg),
            )
            .union(&union_id, &current, &tool_id);
        current = union_id;
    }

    // 4. Concentric blind shaft bore from the bottom face (z = -2 .. bore_depth).
    let bore_r = shaft_diameter * 0.5;
    let bore_h = bore_depth + 2.0;
    let bore_z = bore_depth - bore_h * 0.5;
    let bore_cut_id = if !pointer_notch && !set_screw {
        "knurled_knob"
    } else {
        "after_bore"
    };
    part = part
        .cylinder("shaft_bore", bore_r, bore_h)
        .place_feature(
            "bore_place",
            "shaft_bore",
            Placement::at(mm(0.0), mm(0.0), mm(bore_z)),
        )
        .cut(bore_cut_id, &current, "shaft_bore");
    current = bore_cut_id.to_string();

    // 5. Optional top radial pointer indicator groove along +X.
    if pointer_notch {
        let notch_len = knob_r * 0.65 + 2.0;
        let notch_w = 2.0;
        let notch_d = 1.6;
        let notch_h = notch_d + 2.0;
        let notch_x = knob_r * 0.35 + notch_len * 0.5;
        let notch_z = knob_height - notch_d + notch_h * 0.5;
        let next_id = if set_screw {
            "after_pointer"
        } else {
            "knurled_knob"
        };
        part = part
            .box_(
                "pointer_tool",
                mm(notch_len),
                mm(notch_w),
                mm(notch_h * 0.5),
                mm(notch_h * 0.5),
            )
            .place_feature(
                "pointer_place",
                "pointer_tool",
                Placement::at(mm(notch_x), mm(0.0), mm(notch_z)),
            )
            .cut(next_id, &current, "pointer_tool");
        current = next_id.to_string();
    }

    // 6. Optional radial M3 set-screw bore along -X into the shaft bore (above skirt).
    if set_screw {
        let wall = knob_r - bore_r;
        let tool_len = wall + 4.0;
        let tool_x = -(bore_r + wall * 0.5);
        let screw_z = if skirt_flange {
            skirt_h + (bore_depth - skirt_h) * 0.55
        } else {
            bore_depth * 0.5
        };
        part = part
            .cylinder("set_screw_tool", 1.5, tool_len)
            .place_feature(
                "set_screw_place",
                "set_screw_tool",
                Placement::at(mm(tool_x), mm(0.0), mm(screw_z)).rolled(90.0),
            )
            .cut("knurled_knob", &current, "set_screw_tool");
    }

    part
}
