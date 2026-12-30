//! @cadio-feature
//! type_id: cadio.dsl/vent_grille
//! version: 1.0.0
//! display_name: Vent Grille
//! category: enclosures
//! summary: Parametric enclosure ventilation plate with rounded airflow slots and optional corner mounting holes.
//!
//! @param plate_length | Plate Length | length | min=40 | max=200 | default=96 | unit=mm | Overall plate length along X
//! @param plate_width | Plate Width | length | min=30 | max=180 | default=64 | unit=mm | Overall plate width along Y
//! @param plate_thickness | Plate Thickness | length | min=1.5 | max=12 | default=3 | unit=mm | Wall plate thickness along Z
//! @param slot_count | Slot Count | count | min=2 | max=10 | default=5 | unit=ea | Number of parallel rounded ventilation slots
//! @param slot_length | Slot Length | length | min=12 | max=160 | default=40 | unit=mm | End-to-end length of each ventilation slot along Y
//! @param slot_width | Slot Width | length | min=2 | max=16 | default=5 | unit=mm | Width of each ventilation slot along X
//! @param slot_pitch | Slot Pitch | length | min=4 | max=32 | default=11 | unit=mm | Center-to-center spacing between adjacent slots along X
//! @param corner_holes | Corner Holes | bool | default=true | Drill four M3 corner mounting clearance holes
//!
//! @require slot_length - slot_width >= 2.0 | Slot length must exceed slot width by at least 2 mm
//! @require slot_pitch - slot_width >= 1.5 | Slot pitch must leave at least 1.5 mm web between adjacent slots
//! @require plate_length - ((slot_count - 1) * slot_pitch + slot_width) >= 18.0 | Ventilation slots exceed plate length margin (leave at least 9 mm per side)
//! @require plate_width - slot_length >= 16.0 | Slot length exceeds plate width margin (leave at least 8 mm per side)

#[param(range = 40.0..=200.0)]
const plate_length: f64 = 96.0;
#[param(range = 30.0..=180.0)]
const plate_width: f64 = 64.0;
#[param(range = 1.5..=12.0)]
const plate_thickness: f64 = 3.0;
#[param(range = 2..=10)]
const slot_count: i64 = 5;
#[param(range = 12.0..=160.0)]
const slot_length: f64 = 40.0;
#[param(range = 2.0..=16.0)]
const slot_width: f64 = 5.0;
#[param(range = 4.0..=32.0)]
const slot_pitch: f64 = 11.0;
const corner_holes: bool = true;

pub fn vent_grille() -> Part {
    // 1. Symmetric rectangular enclosure panel centered at origin.
    let half_t = plate_thickness * 0.5;
    let mut part = Part::new("vent_grille").box_(
        "plate_base",
        mm(plate_length),
        mm(plate_width),
        mm(half_t),
        mm(half_t),
    );
    let mut current = "plate_base".to_string();

    // 2. Parallel rounded ventilation slots oriented along Y and spaced evenly along X.
    let tool_h = plate_thickness + 4.0;
    let total_span = ((slot_count - 1) as f64) * slot_pitch;
    for i in 0..slot_count {
        let sx = -0.5 * total_span + (i as f64) * slot_pitch;
        let tool_id = format!("slot_{i}");
        let place_id = format!("slot_place_{i}");
        let cut_id = if i == slot_count - 1 && !corner_holes {
            "grille".to_string()
        } else {
            format!("after_slot_{i}")
        };
        part = part
            .slot(&tool_id, mm(slot_length), mm(slot_width), mm(tool_h))
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(sx), mm(0.0), mm(0.0)).turned(90.0),
            )
            .subtract(&cut_id, &current, &tool_id);
        current = cut_id;
    }

    // 3. Optional M3 corner mounting clearance holes (`r = 1.7 mm`) inset 4.5 mm from plate edges.
    if corner_holes {
        let hx = plate_length * 0.5 - 4.5;
        let hy = plate_width * 0.5 - 4.5;
        let hole_r = 1.7;
        let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)];
        for (idx, corner) in corners.iter().enumerate() {
            let tool_id = format!("corner_hole_{idx}");
            let place_id = format!("corner_place_{idx}");
            let cut_id = if idx == 3 {
                "grille".to_string()
            } else {
                format!("after_corner_{idx}")
            };
            part = part
                .cylinder(&tool_id, hole_r, tool_h)
                .place_feature(
                    &place_id,
                    &tool_id,
                    Placement::at(mm(corner.0), mm(corner.1), mm(0.0)),
                )
                .cut(&cut_id, &current, &tool_id);
            current = cut_id;
        }
    }

    part
}
