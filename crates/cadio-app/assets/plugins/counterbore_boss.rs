//! @cadio-feature
//! type_id: cadio.dsl/counterbore_boss
//! version: 1.0.0
//! display_name: Counterbore Boss
//! category: fasteners
//! summary: Socket-head cap screw mounting boss with hexagonal or round anti-rotation base flange, optional radial gussets, and SHCS counterbore.
//!
//! @param boss_od | Boss Outer Dia | length | min=12 | max=64 | default=22 | unit=mm | Cylindrical boss outer diameter
//! @param boss_height | Boss Height | length | min=10 | max=60 | default=20 | unit=mm | Overall boss height along Z including base flange
//! @param bore_diameter | Bolt Bore Dia | length | min=3 | max=20 | default=5.5 | unit=mm | Through-bolt shank clearance diameter (e.g. 5.5 mm for M5)
//! @param counterbore_diameter | Counterbore Dia | length | min=6 | max=36 | default=10 | unit=mm | Socket-head cap screw head counterbore diameter
//! @param counterbore_depth | Counterbore Depth | length | min=2 | max=24 | default=5.5 | unit=mm | Counterbore recess depth from the top face
//! @param flange_thickness | Flange Thickness | length | min=2.5 | max=14 | default=4 | unit=mm | Base flange thickness along Z
//! @param hex_base | Hex Anti-Rotation Base | bool | default=true | Use a hexagonal base flange (disable for round circular flange)
//! @param gusset_count | Stiffening Gussets | count | min=0 | max=4 | default=2 | unit=ea | Number of radial stiffening gusset ribs between boss and base
//!
//! @require boss_od - counterbore_diameter >= 4.0 | Boss outer diameter must exceed counterbore diameter by at least 4 mm
//! @require counterbore_diameter - bore_diameter >= 2.0 | Counterbore diameter must exceed bolt bore diameter by at least 2 mm
//! @require boss_height - counterbore_depth >= 3.0 | Counterbore depth must leave at least 3 mm floor thickness
//! @require boss_height - flange_thickness >= 4.0 | Boss height must exceed base flange thickness by at least 4 mm

#[param(range = 12.0..=64.0)]
const boss_od: f64 = 22.0;
#[param(range = 10.0..=60.0)]
const boss_height: f64 = 20.0;
#[param(range = 3.0..=20.0)]
const bore_diameter: f64 = 5.5;
#[param(range = 6.0..=36.0)]
const counterbore_diameter: f64 = 10.0;
#[param(range = 2.0..=24.0)]
const counterbore_depth: f64 = 5.5;
#[param(range = 2.5..=14.0)]
const flange_thickness: f64 = 4.0;
const hex_base: bool = true;
#[param(range = 0..=4)]
const gusset_count: i64 = 2;

pub fn counterbore_boss() -> Part {
    let boss_r = boss_od * 0.5;
    let base_flat_r = boss_r + 6.0;

    // 1. Hexagonal anti-rotation or round base flange on z = 0..flange_thickness.
    let mut part = if hex_base {
        let hex_r = base_flat_r / 0.8660254037844386;
        let hx = hex_r * 0.5;
        let hy = hex_r * 0.8660254037844386;
        let hex_profile = Sketch::on(Plane::XY)
            .closed_loop(vec![
                [hex_r, 0.0],
                [hx, hy],
                [-hx, hy],
                [-hex_r, 0.0],
                [-hx, -hy],
                [hx, -hy],
            ])
            .extrude_symmetric(mm(flange_thickness));
        Part::new("counterbore_boss")
            .sketch("base_flange", hex_profile)
            .place_feature(
                "base_flange_place",
                "base_flange",
                Placement::at(mm(0.0), mm(0.0), mm(flange_thickness * 0.5)),
            )
    } else {
        Part::new("counterbore_boss")
            .cylinder("base_flange", base_flat_r, flange_thickness)
            .place_feature(
                "base_flange_place",
                "base_flange",
                Placement::at(mm(0.0), mm(0.0), mm(flange_thickness * 0.5)),
            )
    };

    // 2. Overlapped cylindrical boss rising from flange midpoint to boss_height.
    let upper_h = boss_height - flange_thickness * 0.5;
    let upper_z = flange_thickness * 0.5 + upper_h * 0.5;
    part = part
        .cylinder("boss_cyl", boss_r, upper_h)
        .place_feature(
            "boss_place",
            "boss_cyl",
            Placement::at(mm(0.0), mm(0.0), mm(upper_z)),
        )
        .union("boss_with_base", "base_flange", "boss_cyl");
    let mut current = "boss_with_base".to_string();

    // 3. Optional radial rectangular stiffening gussets embedded cleanly into boss and base.
    if gusset_count > 0 {
        let rib_t = 3.0;
        let rib_r_inner = boss_r - 2.0;
        let rib_r_outer = base_flat_r - 1.5;
        let rib_len = rib_r_outer - rib_r_inner;
        let rib_r_mid = 0.5 * (rib_r_inner + rib_r_outer);
        let raw_rib_h = (boss_height - flange_thickness) * 0.6;
        let rib_h = if raw_rib_h > 3.0 { raw_rib_h } else { 3.0 };
        let total_h = rib_h + flange_thickness * 0.5;
        let rib_z = flange_thickness * 0.5 + total_h * 0.5;

        for i in 0..gusset_count {
            let angle_deg = (i as f64) * 360.0 / (gusset_count as f64);
            let angle_rad = angle_deg * PI / 180.0;
            let rx = rib_r_mid * angle_rad.cos();
            let ry = rib_r_mid * angle_rad.sin();
            let tool_id = format!("gusset_{i}");
            let place_id = format!("gusset_place_{i}");
            let union_id = format!("after_gusset_{i}");
            part = part
                .box_(
                    &tool_id,
                    mm(rib_len),
                    mm(rib_t),
                    mm(total_h * 0.5),
                    mm(total_h * 0.5),
                )
                .place_feature(
                    &place_id,
                    &tool_id,
                    Placement::at(mm(rx), mm(ry), mm(rib_z)).turned(angle_deg),
                )
                .union(&union_id, &current, &tool_id);
            current = union_id;
        }
    }

    // 4. Concentric through-bolt clearance bore and top SHCS counterbore pocket.
    let bore_r = bore_diameter * 0.5;
    let cb_r = counterbore_diameter * 0.5;
    let cb_h = counterbore_depth + 2.0;
    let cb_z = boss_height - counterbore_depth + cb_h * 0.5;

    part = part
        .cylinder("through_bore", bore_r, boss_height + 4.0)
        .place_feature(
            "through_place",
            "through_bore",
            Placement::at(mm(0.0), mm(0.0), mm(boss_height * 0.5)),
        )
        .cut("after_bore", &current, "through_bore")
        .cylinder("cbore_tool", cb_r, cb_h)
        .place_feature(
            "cbore_place",
            "cbore_tool",
            Placement::at(mm(0.0), mm(0.0), mm(cb_z)),
        )
        .cut("counterbore_boss", "after_bore", "cbore_tool");

    part
}
