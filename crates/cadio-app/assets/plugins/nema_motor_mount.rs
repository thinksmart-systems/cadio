//! @cadio-feature
//! type_id: cadio.dsl/nema_motor_mount
//! version: 1.0.0
//! display_name: NEMA Motor Mount
//! category: electromechanical
//! summary: Parametric NEMA 14/17/23/34 stepper motor L-bracket with pilot bore, 4-bolt pattern, optional side stiffening ribs, and slotted base.
//!
//! @param faceplate_size | Faceplate Width | length | min=35 | max=90 | default=42.3 | unit=mm | Square NEMA motor faceplate size (42.3 mm NEMA 17, 56.4 mm NEMA 23)
//! @param bolt_spacing | Bolt Pattern Pitch | length | min=24 | max=72 | default=31 | unit=mm | Center-to-center NEMA 4-bolt square spacing (31 mm NEMA 17, 47.14 mm NEMA 23)
//! @param pilot_diameter | Pilot Bore Dia | length | min=16 | max=75 | default=22.4 | unit=mm | Central motor boss pilot register clearance diameter
//! @param bolt_diameter | Motor Bolt Dia | length | min=2.8 | max=7 | default=3.4 | unit=mm | Motor mounting screw clearance diameter (3.4 mm M3, 4.5 mm M4, 5.5 mm M5)
//! @param plate_thickness | Plate Thickness | length | min=3 | max=12 | default=5 | unit=mm | Vertical faceplate and horizontal base thickness
//! @param base_depth | Base Foot Depth | length | min=28 | max=90 | default=44 | unit=mm | Horizontal mounting foot depth along +X
//! @param side_ribs | Side Stiffening Ribs | bool | default=true | Add twin triangular side stiffening gussets clear of motor bolts
//! @param slotted_base | Slotted Base Mount | bool | default=true | Cut twin elongated tensioning slots in the base foot (disable for round M4 holes)
//!
//! @require faceplate_size - bolt_spacing - bolt_diameter >= 3.0 | Motor bolt pattern must sit cleanly inside the faceplate width
//! @require bolt_spacing * 1.41421356 - pilot_diameter - bolt_diameter >= 3.5 | Motor bolt holes intersect or crowd the central pilot bore
//! @require base_depth - plate_thickness >= 18.0 | Base foot depth must leave at least 18 mm clear mounting landing
//! @require if side_ribs: faceplate_size - bolt_spacing - bolt_diameter >= 7.0 | Faceplate width must leave >= 3.5 mm edge margin per side for stiffening ribs

#[param(range = 35.0..=90.0)]
const faceplate_size: f64 = 42.3;
#[param(range = 24.0..=72.0)]
const bolt_spacing: f64 = 31.0;
#[param(range = 16.0..=75.0)]
const pilot_diameter: f64 = 22.4;
#[param(range = 2.8..=7.0)]
const bolt_diameter: f64 = 3.4;
#[param(range = 3.0..=12.0)]
const plate_thickness: f64 = 5.0;
#[param(range = 28.0..=90.0)]
const base_depth: f64 = 44.0;
const side_ribs: bool = true;
const slotted_base: bool = true;

pub fn nema_motor_mount() -> Part {
    // 1. Right-angle L-bracket on Plane::XZ (`u = x`, `v = -z`):
    //    base on z = 0..plate_thickness, vertical faceplate on z = 0..plate_thickness + faceplate_size.
    let wall_top = plate_thickness + faceplate_size;
    let l_profile = Sketch::on(Plane::XZ)
        .closed_loop(vec![
            [0.0, -wall_top],
            [plate_thickness, -wall_top],
            [plate_thickness, -plate_thickness],
            [base_depth, -plate_thickness],
            [base_depth, 0.0],
            [0.0, 0.0],
        ])
        .extrude_symmetric(mm(faceplate_size));

    let mut part = Part::new("nema_motor_mount").sketch("l_frame", l_profile);
    let mut current = "l_frame".to_string();

    // 2. Optional twin side stiffening ribs inset 0.5 mm from outer edges (100% clear of motor bolts).
    if side_ribs {
        let rib_t = 2.5;
        let rib_y = faceplate_size * 0.5 - 0.5 - rib_t * 0.5;
        let rib_x = base_depth - plate_thickness - 6.0;
        let rib_z = faceplate_size * 0.72;
        let inset = plate_thickness * 0.5;
        let rib_pts = vec![
            [inset, -(plate_thickness + rib_z)],
            [plate_thickness, -(plate_thickness + rib_z)],
            [plate_thickness + rib_x, -plate_thickness],
            [plate_thickness + rib_x, -inset],
            [inset, -inset],
        ];
        let rib_profile_pos = Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [inset, -(plate_thickness + rib_z)],
                [plate_thickness, -(plate_thickness + rib_z)],
                [plate_thickness + rib_x, -plate_thickness],
                [plate_thickness + rib_x, -inset],
                [inset, -inset],
            ])
            .extrude_symmetric(mm(rib_t));
        let rib_profile_neg = Sketch::on(Plane::XZ)
            .closed_loop(rib_pts)
            .extrude_symmetric(mm(rib_t));

        part = part
            .sketch("rib_pos", rib_profile_pos)
            .place_feature(
                "rib_pos_place",
                "rib_pos",
                Placement::at(mm(0.0), mm(rib_y), mm(0.0)),
            )
            .union("after_rib_pos", &current, "rib_pos")
            .sketch("rib_neg", rib_profile_neg)
            .place_feature(
                "rib_neg_place",
                "rib_neg",
                Placement::at(mm(0.0), mm(-rib_y), mm(0.0)),
            )
            .union("after_ribs", "after_rib_pos", "rib_neg");
        current = "after_ribs".to_string();
    }

    // 3. Central motor pilot bore centered on the vertical faceplate.
    let center_z = plate_thickness + faceplate_size * 0.5;
    let wall_cut_h = plate_thickness + 4.0;
    let wall_cut_x = plate_thickness * 0.5;
    part = part
        .cylinder("pilot_bore", pilot_diameter * 0.5, wall_cut_h)
        .place_feature(
            "pilot_place",
            "pilot_bore",
            Placement::at(mm(wall_cut_x), mm(0.0), mm(center_z)).rolled(90.0),
        )
        .cut("after_pilot", &current, "pilot_bore");
    current = "after_pilot".to_string();

    // 4. Four NEMA square pattern motor mounting holes.
    let half_pitch = bolt_spacing * 0.5;
    let bolt_r = bolt_diameter * 0.5;
    let bolts = [
        (-half_pitch, center_z - half_pitch),
        (half_pitch, center_z - half_pitch),
        (half_pitch, center_z + half_pitch),
        (-half_pitch, center_z + half_pitch),
    ];
    for (idx, pos) in bolts.iter().enumerate() {
        let tool_id = format!("motor_bolt_{idx}");
        let place_id = format!("motor_bolt_place_{idx}");
        let cut_id = format!("after_motor_bolt_{idx}");
        part = part
            .cylinder(&tool_id, bolt_r, wall_cut_h)
            .place_feature(
                &place_id,
                &tool_id,
                Placement::at(mm(wall_cut_x), mm(pos.0), mm(pos.1)).rolled(90.0),
            )
            .cut(&cut_id, &current, &tool_id);
        current = cut_id;
    }

    // 5. Base foot mounting channels (twin elongated adjustment slots or twin M4 holes).
    let base_x = plate_thickness + (base_depth - plate_thickness) * 0.55;
    let base_y = faceplate_size * 0.28;
    let base_cut_h = plate_thickness + 4.0;
    let base_cut_z = plate_thickness * 0.5;
    let slot_len = (base_depth - plate_thickness) * 0.45;

    if slotted_base {
        part = part
            .slot("base_slot_pos", mm(slot_len), mm(4.5), mm(base_cut_h))
            .place_feature(
                "base_slot_pos_place",
                "base_slot_pos",
                Placement::at(mm(base_x), mm(base_y), mm(base_cut_z)),
            )
            .subtract("after_base_slot_pos", &current, "base_slot_pos")
            .slot("base_slot_neg", mm(slot_len), mm(4.5), mm(base_cut_h))
            .place_feature(
                "base_slot_neg_place",
                "base_slot_neg",
                Placement::at(mm(base_x), mm(-base_y), mm(base_cut_z)),
            )
            .subtract("nema_motor_mount", "after_base_slot_pos", "base_slot_neg");
    } else {
        part = part
            .cylinder("base_hole_pos", 2.25, base_cut_h)
            .place_feature(
                "base_hole_pos_place",
                "base_hole_pos",
                Placement::at(mm(base_x), mm(base_y), mm(base_cut_z)),
            )
            .cut("after_base_hole_pos", &current, "base_hole_pos")
            .cylinder("base_hole_neg", 2.25, base_cut_h)
            .place_feature(
                "base_hole_neg_place",
                "base_hole_neg",
                Placement::at(mm(base_x), mm(-base_y), mm(base_cut_z)),
            )
            .cut("nema_motor_mount", "after_base_hole_pos", "base_hole_neg");
    }

    part
}
