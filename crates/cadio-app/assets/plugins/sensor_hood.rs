//! @cadio-feature
//! type_id: cadio.dsl/sensor_hood
//! version: 1.0.0
//! display_name: Sensor Hood
//! category: enclosures
//! summary: Protective optical, camera, or LiDAR sensor shroud with flanged base, glare-shield visor bevel, lens aperture, and M3 corner holes.
//!
//! @param hood_width | Shroud Outer Width | length | min=22 | max=110 | default=42 | unit=mm | Outer protective shroud width along X
//! @param hood_height | Shroud Outer Height | length | min=18 | max=90 | default=34 | unit=mm | Outer protective shroud height along Y
//! @param hood_depth | Shroud Depth | length | min=12 | max=65 | default=26 | unit=mm | Protective cowl projection depth along +Z from base backplane
//! @param wall_thickness | Wall Thickness | length | min=2 | max=8 | default=3 | unit=mm | Shroud wall and mounting flange thickness
//! @param aperture_diameter | Sensor Aperture | length | min=8 | max=60 | default=18 | unit=mm | Central circular optical/sensor lens bore through the backplane
//! @param flange_width | Flange Margin | length | min=5 | max=20 | default=9 | unit=mm | Perimeter mounting flange overhang beyond the shroud walls
//! @param angled_visor | Angled Glare Visor | bool | default=true | Rake the front opening so the upper visor overhangs the sensor aperture
//! @param mounting_holes | Corner M3 Holes | bool | default=true | Drill four M3 corner mounting clearance holes in the perimeter flange
//!
//! @require hood_width - 2.0 * wall_thickness - aperture_diameter >= 4.0 | Shroud inner width must exceed sensor aperture by at least 4 mm
//! @require hood_height - 2.0 * wall_thickness - aperture_diameter >= 4.0 | Shroud inner height must exceed sensor aperture by at least 4 mm
//! @require hood_depth - wall_thickness >= 8.0 | Shroud depth must leave at least 8 mm clear hood projection ahead of the backplane

#[param(range = 22.0..=110.0)]
const hood_width: f64 = 42.0;
#[param(range = 18.0..=90.0)]
const hood_height: f64 = 34.0;
#[param(range = 12.0..=65.0)]
const hood_depth: f64 = 26.0;
#[param(range = 2.0..=8.0)]
const wall_thickness: f64 = 3.0;
#[param(range = 8.0..=60.0)]
const aperture_diameter: f64 = 18.0;
#[param(range = 5.0..=20.0)]
const flange_width: f64 = 9.0;
const angled_visor: bool = true;
const mounting_holes: bool = true;

pub fn sensor_hood() -> Part {
    // 1. Perimeter mounting flange on z = 0..wall_thickness unioned with outer rectangular cowl.
    let flange_w = hood_width + 2.0 * flange_width;
    let flange_h = hood_height + 2.0 * flange_width;
    let half_t = wall_thickness * 0.5;
    let cowl_h = hood_depth - half_t;
    let cowl_z = half_t + cowl_h * 0.5;

    let mut part = Part::new("sensor_hood")
        .box_(
            "flange",
            mm(flange_w),
            mm(flange_h),
            mm(half_t),
            mm(half_t),
        )
        .place_feature(
            "flange_place",
            "flange",
            Placement::at(mm(0.0), mm(0.0), mm(half_t)),
        )
        .box_(
            "cowl_outer",
            mm(hood_width),
            mm(hood_height),
            mm(cowl_h * 0.5),
            mm(cowl_h * 0.5),
        )
        .place_feature(
            "cowl_place",
            "cowl_outer",
            Placement::at(mm(0.0), mm(0.0), mm(cowl_z)),
        )
        .union("hood_solid", "flange", "cowl_outer");

    // 2. Hollow inner sensor cavity extending from z = wall_thickness past the front rim.
    let inner_w = hood_width - 2.0 * wall_thickness;
    let inner_h = hood_height - 2.0 * wall_thickness;
    let cav_depth = hood_depth - wall_thickness + 4.0;
    let cav_z = wall_thickness + cav_depth * 0.5;
    part = part
        .box_(
            "cavity_tool",
            mm(inner_w),
            mm(inner_h),
            mm(cav_depth * 0.5),
            mm(cav_depth * 0.5),
        )
        .place_feature(
            "cavity_place",
            "cavity_tool",
            Placement::at(mm(0.0), mm(0.0), mm(cav_z)),
        )
        .cut("after_cavity", "hood_solid", "cavity_tool");
    let mut current = "after_cavity".to_string();

    // 3. Optional angled glare-visor cut trimming the lower front rim so +Y top visor overhangs.
    //    Plane::YZ wedge? Build cleanly on Plane::XZ rotated 90 deg around Z so (u -> y, -v -> z)!
    if angled_visor {
        let trim_z0 = wall_thickness + (hood_depth - wall_thickness) * 0.45;
        let trim_z1 = hood_depth + 2.0;
        let y_min = -(hood_height * 0.5 + 3.0);
        let y_max = hood_height * 0.5 - wall_thickness - 1.0;
        let visor_cut = Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [y_min, -trim_z1],
                [y_max, -trim_z1],
                [y_min, -trim_z0],
            ])
            .extrude_symmetric(mm(hood_width + 6.0));
        part = part
            .sketch("visor_tool", visor_cut)
            .place_feature(
                "visor_place",
                "visor_tool",
                Placement::at(mm(0.0), mm(0.0), mm(0.0)).turned(90.0),
            )
            .cut("after_visor", &current, "visor_tool");
        current = "after_visor".to_string();
    }

    // 4. Central circular sensor lens aperture through the backplane.
    let aperture_cut_id = if mounting_holes {
        "after_aperture"
    } else {
        "sensor_hood"
    };
    part = part
        .cylinder("aperture_tool", aperture_diameter * 0.5, wall_thickness + 4.0)
        .place_feature(
            "aperture_place",
            "aperture_tool",
            Placement::at(mm(0.0), mm(0.0), mm(half_t)),
        )
        .cut(aperture_cut_id, &current, "aperture_tool");
    current = aperture_cut_id.to_string();

    // 5. Optional 4 corner M3 flange mounting clearance holes (`r = 1.7 mm`).
    if mounting_holes {
        let hx = hood_width * 0.5 + flange_width * 0.5;
        let hy = hood_height * 0.5 + flange_width * 0.5;
        let hole_h = wall_thickness + 4.0;
        let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)];
        for (idx, pos) in corners.iter().enumerate() {
            let tool_id = format!("mount_{idx}");
            let place_id = format!("mount_place_{idx}");
            let cut_id = if idx == 3 {
                "sensor_hood".to_string()
            } else {
                format!("after_mount_{idx}")
            };
            part = part
                .cylinder(&tool_id, 1.7, hole_h)
                .place_feature(
                    &place_id,
                    &tool_id,
                    Placement::at(mm(pos.0), mm(pos.1), mm(half_t)),
                )
                .cut(&cut_id, &current, &tool_id);
            current = cut_id;
        }
    }

    part
}
