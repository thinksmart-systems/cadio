//! @cadio-feature
//! type_id: cadio.dsl/cable_clip
//! version: 1.0.0
//! display_name: Cable Clip
//! category: fasteners
//! summary: Screw-mounted saddle clip for routing cables and wire harnesses with retention entry gap and mounting tab.
//!
//! @param cable_diameter | Cable Diameter | length | min=4 | max=32 | default=10 | unit=mm | Nominal outer diameter of retained cable or conduit
//! @param wall_thickness | Wall Thickness | length | min=1.5 | max=6 | default=2.5 | unit=mm | Clip saddle and flange wall thickness
//! @param clip_width | Clip Width | length | min=6 | max=36 | default=12 | unit=mm | Saddle extrusion width along Y
//! @param flange_length | Mounting Tab | length | min=8 | max=30 | default=14 | unit=mm | Screw mounting tab projection length along +X
//! @param bolt_diameter | Screw Hole Dia | length | min=2.4 | max=8.5 | default=4.2 | unit=mm | Mounting screw clearance hole diameter (e.g. 3.4 M3, 4.2 M4)
//! @param open_saddle | Open Snap-In Gap | bool | default=true | Cut a top retention entry gap (disable for closed P-clip loop)
//! @param retention_gap | Entry Gap | length | min=1.5 | max=24 | default=6.5 | unit=mm | Top snap-in cable retention gap width when Open Snap-In Gap is enabled
//! @param dual_flange | Dual Mounting Tabs | bool | default=false | Add a symmetric second mounting tab on the opposite side (U-saddle clamp)
//!
//! @require if open_saddle: cable_diameter - retention_gap >= 1.5 | Entry gap must be at least 1.5 mm narrower than cable diameter for retention
//! @require clip_width - bolt_diameter >= 3.0 | Clip width must exceed screw hole diameter by at least 3 mm
//! @require flange_length - bolt_diameter >= 4.0 | Mounting tab length must exceed screw hole diameter by at least 4 mm

#[param(range = 4.0..=32.0)]
const cable_diameter: f64 = 10.0;
#[param(range = 1.5..=6.0)]
const wall_thickness: f64 = 2.5;
#[param(range = 6.0..=36.0)]
const clip_width: f64 = 12.0;
#[param(range = 8.0..=30.0)]
const flange_length: f64 = 14.0;
#[param(range = 2.4..=8.5)]
const bolt_diameter: f64 = 4.2;
const open_saddle: bool = true;
#[param(range = 1.5..=24.0)]
const retention_gap: f64 = 6.5;
const dual_flange: bool = false;

pub fn cable_clip() -> Part {
    let r_in = cable_diameter * 0.5;
    let r_out = r_in + wall_thickness;
    let z_c = wall_thickness + r_in;

    // 1. Single-piece outer arch + mounting flange(s) on Plane::XZ (`u = x`, `v = -z`).
    let outer_profile = if dual_flange {
        Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [-(r_out + flange_length), 0.0],
                [-(r_out + flange_length), -wall_thickness],
                [-r_out, -wall_thickness],
                [-r_out, -z_c],
                [r_out, -z_c],
                [r_out, -wall_thickness],
                [r_out + flange_length, -wall_thickness],
                [r_out + flange_length, 0.0],
            ])
            .arc(3, [0.0, -(z_c + r_out)])
            .extrude_symmetric(mm(clip_width))
    } else {
        Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [-r_out, 0.0],
                [-r_out, -z_c],
                [r_out, -z_c],
                [r_out, -wall_thickness],
                [r_out + flange_length, -wall_thickness],
                [r_out + flange_length, 0.0],
            ])
            .arc(1, [0.0, -(z_c + r_out)])
            .extrude_symmetric(mm(clip_width))
    };

    // 2. Cut circular cable routing bore along Y centered at `(0, 0, z_c)`.
    let mut part = Part::new("cable_clip")
        .sketch("clip_outer", outer_profile)
        .cylinder("cable_bore", r_in, clip_width + 4.0)
        .place_feature(
            "bore_place",
            "cable_bore",
            Placement::at(mm(0.0), mm(0.0), mm(z_c)).tilted(90.0),
        )
        .cut("after_bore", "clip_outer", "cable_bore");
    let mut current = "after_bore".to_string();

    // 3. Optional top retention entry slot for snap-in wire insertion.
    if open_saddle {
        let slot_h = r_out + 4.0;
        let half_h = slot_h * 0.5;
        part = part
            .box_(
                "entry_slot",
                mm(retention_gap),
                mm(clip_width + 4.0),
                mm(half_h),
                mm(half_h),
            )
            .place_feature(
                "slot_place",
                "entry_slot",
                Placement::at(mm(0.0), mm(0.0), mm(z_c + half_h)),
            )
            .cut("after_gap", &current, "entry_slot");
        current = "after_gap".to_string();
    }

    // 4. Right mounting flange screw clearance hole.
    let bolt_r = bolt_diameter * 0.5;
    let bolt_h = wall_thickness + 4.0;
    let bolt_x = r_out + flange_length * 0.5;
    let right_cut_id = if dual_flange {
        "after_right_bolt"
    } else {
        "cable_clip"
    };
    part = part
        .cylinder("right_bolt", bolt_r, bolt_h)
        .place_feature(
            "right_bolt_place",
            "right_bolt",
            Placement::at(mm(bolt_x), mm(0.0), mm(wall_thickness * 0.5)),
        )
        .cut(right_cut_id, &current, "right_bolt");

    // 5. Optional symmetric left mounting flange screw clearance hole.
    if dual_flange {
        part = part
            .cylinder("left_bolt", bolt_r, bolt_h)
            .place_feature(
                "left_bolt_place",
                "left_bolt",
                Placement::at(mm(-bolt_x), mm(0.0), mm(wall_thickness * 0.5)),
            )
            .cut("cable_clip", right_cut_id, "left_bolt");
    }

    part
}
