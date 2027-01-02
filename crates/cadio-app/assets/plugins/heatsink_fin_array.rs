//! @cadio-feature
//! type_id: cadio.dsl/heatsink_fin_array
//! version: 1.0.0
//! display_name: Heatsink Fin Array
//! category: thermal
//! summary: Open-source extruded thermal heatsink with single-profile fin array, optional cross-flow pin-fin channel, and M3 flange holes.
//!
//! @param base_length | Base Length | length | min=32 | max=180 | default=72 | unit=mm | Overall heatsink length along X
//! @param base_width | Base Width | length | min=24 | max=150 | default=50 | unit=mm | Overall heatsink width along Y
//! @param base_thickness | Base Thickness | length | min=2.5 | max=16 | default=5 | unit=mm | Thermal spreader base plate thickness along Z
//! @param fin_height | Fin Height | length | min=6 | max=60 | default=18 | unit=mm | Cooling fin height above base plate along +Z
//! @param fin_thickness | Fin Thickness | length | min=1.2 | max=8 | default=2.4 | unit=mm | Individual extruded fin thickness along X
//! @param fin_count | Fin Count | count | min=3 | max=14 | default=7 | unit=ea | Number of evenly spaced parallel cooling fins
//! @param cross_channel | Cross-Flow Channel | bool | default=false | Cut a transverse airflow channel across the center of the fins
//! @param mounting_holes | Corner M3 Holes | bool | default=true | Leave side base flanges with four M3 corner mounting holes
//!
//! @require if mounting_holes: base_length - 16.0 - fin_count * fin_thickness >= (fin_count - 1) * 2.0 | Fins are too crowded inside the flanged base length (leave >= 2 mm air gap per fin)
//! @require if !mounting_holes: base_length - fin_count * fin_thickness >= (fin_count - 1) * 2.0 | Fins are too crowded for base length (leave >= 2 mm air gap per fin)

#[param(range = 32.0..=180.0)]
const base_length: f64 = 72.0;
#[param(range = 24.0..=150.0)]
const base_width: f64 = 50.0;
#[param(range = 2.5..=16.0)]
const base_thickness: f64 = 5.0;
#[param(range = 6.0..=60.0)]
const fin_height: f64 = 18.0;
#[param(range = 1.2..=8.0)]
const fin_thickness: f64 = 2.4;
#[param(range = 3..=14)]
const fin_count: i64 = 7;
const cross_channel: bool = false;
const mounting_holes: bool = true;

pub fn heatsink_fin_array() -> Part {
    // 1. Thermal spreader base plate on z = 0..base_thickness, then union evenly spaced fins
    //    embedded 0.5 * base_thickness into the spreader so every fin root avoids coplanar seams.
    let half_l = base_length * 0.5;
    let margin = if mounting_holes { 8.0 } else { 0.0 };
    let fin_span = base_length - 2.0 * margin;
    let gap = (fin_span - (fin_count as f64) * fin_thickness) / ((fin_count - 1) as f64);
    let embed = base_thickness * 0.5;
    let fin_total_h = fin_height + embed;
    let fin_center_z = base_thickness - embed + fin_total_h * 0.5;

    let mut part = Part::new("heatsink_fin_array")
        .box_(
            "base_plate",
            mm(base_length),
            mm(base_width),
            mm(base_thickness * 0.5),
            mm(base_thickness * 0.5),
        )
        .place_feature(
            "base_place",
            "base_plate",
            Placement::at(mm(0.0), mm(0.0), mm(base_thickness * 0.5)),
        );
    let mut current = "base_plate".to_string();

    for idx in 0..fin_count {
        let fin_x = -half_l + margin + (idx as f64) * (fin_thickness + gap) + fin_thickness * 0.5;
        let tool_id = format!("fin_{idx}");
        let place_id = format!("fin_place_{idx}");
        let union_id = if idx + 1 == fin_count && !cross_channel && !mounting_holes {
            "heatsink_fin_array".to_string()
        } else {
            format!("after_fin_{idx}")
        };
        part = part
            .box_(
                &tool_id,
                mm(fin_thickness),
                mm(base_width),
                mm(fin_total_h * 0.5),
                mm(fin_total_h * 0.5),
            )
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(fin_x), mm(0.0), mm(fin_center_z)),
            )
            .union(&union_id, &current, &tool_id);
        current = union_id;
    }

    // 2. Optional transverse cross-flow channel splitting fins cleanly above the base plate.
    if cross_channel {
        let chan_w = 6.0;
        let chan_h = fin_height + 4.0;
        let chan_z = base_thickness + 1.0 + chan_h * 0.5;
        let next_id = if mounting_holes {
            "after_channel"
        } else {
            "heatsink_fin_array"
        };
        part = part
            .box_(
                "channel_tool",
                mm(base_length + 4.0),
                mm(chan_w),
                mm(chan_h * 0.5),
                mm(chan_h * 0.5),
            )
            .place_feature(
                "channel_place",
                "channel_tool",
                Placement::at(mm(0.0), mm(0.0), mm(chan_z)),
            )
            .cut(next_id, &current, "channel_tool");
        current = next_id.to_string();
    }

    // 3. Optional 4 corner M3 mounting holes (`r = 1.7 mm`) through the left/right base flanges.
    if mounting_holes {
        let hx = half_l - 4.0;
        let hy = base_width * 0.5 - 5.0;
        let hole_h = base_thickness + 4.0;
        let hole_z = base_thickness * 0.5;
        let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)];
        for (idx, corner) in corners.iter().enumerate() {
            let tool_id = format!("mount_hole_{idx}");
            let place_id = format!("mount_place_{idx}");
            let cut_id = if idx == 3 {
                "heatsink_fin_array".to_string()
            } else {
                format!("after_hole_{idx}")
            };
            part = part
                .cylinder(&tool_id, 1.7, hole_h)
                .place_feature(
                    &place_id,
                    &tool_id,
                    Placement::at(mm(corner.0), mm(corner.1), mm(hole_z)),
                )
                .cut(&cut_id, &current, &tool_id);
            current = cut_id;
        }
    }

    part
}
