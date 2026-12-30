//! @cadio-feature
//! type_id: cadio.dsl/rib_web
//! version: 1.0.0
//! display_name: Rib Web
//! category: structural
//! summary: Stiffened structural plate with configurable longitudinal and cross ribs plus optional central lightening bore.
//!
//! @param plate_length | Plate Length | length | min=40 | max=200 | default=90 | unit=mm | Base plate length along X
//! @param plate_width | Plate Width | length | min=30 | max=180 | default=60 | unit=mm | Base plate width along Y
//! @param base_thickness | Base Thickness | length | min=2 | max=16 | default=4 | unit=mm | Base plate thickness along Z
//! @param rib_height | Rib Height | length | min=4 | max=40 | default=12 | unit=mm | Stiffening rib height above base plate along +Z
//! @param rib_thickness | Rib Thickness | length | min=1.5 | max=10 | default=3 | unit=mm | Individual stiffening rib wall thickness
//! @param x_rib_count | Longitudinal Ribs | count | min=1 | max=4 | default=2 | unit=ea | Number of stiffening ribs spanning along X
//! @param y_rib_count | Cross Ribs | count | min=0 | max=4 | default=2 | unit=ea | Number of transverse cross-ribs spanning along Y
//! @param center_bore | Lightening Bore | bool | default=true | Cut a central circular weight-reduction bore through the plate
//!
//! @require plate_width - x_rib_count * rib_thickness >= 12.0 | Longitudinal ribs leave insufficient clear width on the base plate
//! @require plate_length - y_rib_count * rib_thickness >= 12.0 | Cross ribs leave insufficient clear length on the base plate
//! @require if center_bore: plate_length >= 44.0 | Plate length must be at least 44 mm when lightening bore is enabled
//! @require if center_bore: plate_width >= 34.0 | Plate width must be at least 34 mm when lightening bore is enabled

#[param(range = 40.0..=200.0)]
const plate_length: f64 = 90.0;
#[param(range = 30.0..=180.0)]
const plate_width: f64 = 60.0;
#[param(range = 2.0..=16.0)]
const base_thickness: f64 = 4.0;
#[param(range = 4.0..=40.0)]
const rib_height: f64 = 12.0;
#[param(range = 1.5..=10.0)]
const rib_thickness: f64 = 3.0;
#[param(range = 1..=4)]
const x_rib_count: i64 = 2;
#[param(range = 0..=4)]
const y_rib_count: i64 = 2;
const center_bore: bool = true;

pub fn rib_web() -> Part {
    // 1. Symmetric structural base plate centered at `z = 0` (`-base_thickness/2 .. +base_thickness/2`).
    let half_t = base_thickness * 0.5;
    let mut part = Part::new("rib_web").box_(
        "plate_base",
        mm(plate_length),
        mm(plate_width),
        mm(half_t),
        mm(half_t),
    );
    let mut current = "plate_base".to_string();

    // 2. Longitudinal ribs spanning along X, inset 2 mm from outer edges and embedded cleanly into base plate.
    let rib_x_len = plate_length - 4.0;
    let rib_y_len = plate_width - 4.0;
    let rib_total_h = rib_height + half_t;
    let rib_half_h = rib_total_h * 0.5;
    let rib_z = rib_half_h;

    let margin_y = 3.5 + rib_thickness * 0.5;
    let span_y = plate_width - 2.0 * margin_y;
    for i in 0..x_rib_count {
        let ry = if x_rib_count == 1 {
            0.0
        } else {
            let frac = (i as f64) / ((x_rib_count - 1) as f64);
            -0.5 * span_y + frac * span_y
        };
        let tool_id = format!("x_rib_{i}");
        let place_id = format!("x_rib_place_{i}");
        let union_id = if i == x_rib_count - 1 && y_rib_count == 0 && !center_bore {
            "rib_web".to_string()
        } else {
            format!("after_x_rib_{i}")
        };
        part = part
            .box_(
                &tool_id,
                mm(rib_x_len),
                mm(rib_thickness),
                mm(rib_half_h),
                mm(rib_half_h),
            )
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(0.0), mm(ry), mm(rib_z)),
            )
            .union(&union_id, &current, &tool_id);
        current = union_id;
    }

    // 3. Optional transverse cross-ribs spanning along Y.
    let margin_x = 3.5 + rib_thickness * 0.5;
    let span_x = plate_length - 2.0 * margin_x;
    for j in 0..y_rib_count {
        let rx = if y_rib_count == 1 {
            0.0
        } else {
            let frac = (j as f64) / ((y_rib_count - 1) as f64);
            -0.5 * span_x + frac * span_x
        };
        let tool_id = format!("y_rib_{j}");
        let place_id = format!("y_rib_place_{j}");
        let union_id = if j == y_rib_count - 1 && !center_bore {
            "rib_web".to_string()
        } else {
            format!("after_y_rib_{j}")
        };
        part = part
            .box_(
                &tool_id,
                mm(rib_thickness),
                mm(rib_y_len),
                mm(rib_half_h),
                mm(rib_half_h),
            )
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(rx), mm(0.0), mm(rib_z)),
            )
            .union(&union_id, &current, &tool_id);
        current = union_id;
    }

    // 4. Optional central weight-reduction through-bore.
    if center_bore {
        let min_dim = if plate_length < plate_width {
            plate_length
        } else {
            plate_width
        };
        let raw_r = min_dim * 0.11;
        let bore_r = if raw_r < 8.0 { raw_r } else { 8.0 };
        let cut_h = base_thickness + rib_height + 6.0;
        let cut_z = rib_height * 0.5;
        part = part
            .cylinder("lightening_bore", bore_r, cut_h)
            .place_feature(
                "lightening_bore_place",
                "lightening_bore",
                Placement::at(mm(0.0), mm(0.0), mm(cut_z)),
            )
            .cut("rib_web", &current, "lightening_bore");
    }

    part
}
