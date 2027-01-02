//! @cadio-feature
//! type_id: cadio.dsl/wire_grommet_channel
//! version: 1.0.0
//! display_name: Wire Grommet Channel
//! category: enclosures
//! summary: Bulkhead panel pass-through wire grommet with front/rear retaining flanges, rounded cable bore, and optional mounting screw ears.
//!
//! @param channel_width | Pass-Through Width | length | min=10 | max=60 | default=22 | unit=mm | Inner rounded cable channel length along X
//! @param channel_height | Pass-Through Height | length | min=6 | max=32 | default=10 | unit=mm | Inner rounded cable channel height along Y
//! @param wall_thickness | Neck Wall Thickness | length | min=1.5 | max=8 | default=3 | unit=mm | Radial wall thickness of the panel feedthrough neck
//! @param panel_thickness | Panel Slot Gap | length | min=1.5 | max=12 | default=3 | unit=mm | Panel wall thickness clamped between front and rear flanges
//! @param flange_overhang | Flange Overhang | length | min=3 | max=14 | default=5 | unit=mm | Retaining lip overhang beyond the neck outer perimeter
//! @param flange_thickness | Flange Thickness | length | min=1.5 | max=6 | default=2.5 | unit=mm | Axial thickness of front and rear retaining flanges
//! @param mounting_ears | Screw Mounting Ears | bool | default=true | Extend lateral M3 screw mounting ears on the front flange
//!
//! @require channel_width - channel_height >= 2.0 | Pass-through width must exceed pass-through height by at least 2 mm

#[param(range = 10.0..=60.0)]
const channel_width: f64 = 22.0;
#[param(range = 6.0..=32.0)]
const channel_height: f64 = 10.0;
#[param(range = 1.5..=8.0)]
const wall_thickness: f64 = 3.0;
#[param(range = 1.5..=12.0)]
const panel_thickness: f64 = 3.0;
#[param(range = 3.0..=14.0)]
const flange_overhang: f64 = 5.0;
#[param(range = 1.5..=6.0)]
const flange_thickness: f64 = 2.5;
const mounting_ears: bool = true;

pub fn wire_grommet_channel() -> Part {
    // 1. Central stadium feedthrough neck spanning the full height so flanges overlap cleanly.
    let neck_w = channel_width + 2.0 * wall_thickness;
    let neck_h = channel_height + 2.0 * wall_thickness;
    let total_h = panel_thickness + 2.0 * flange_thickness;
    let flange_w = neck_w + 2.0 * flange_overhang;
    let flange_h = neck_h + 2.0 * flange_overhang;
    let front_z = 0.5 * (panel_thickness + flange_thickness);
    let rear_z = -front_z;

    let front_flange_w = if mounting_ears {
        flange_w + 16.0
    } else {
        flange_w
    };

    // 1. Rectangular panel feedthrough neck embedded cleanly into front and rear bulkhead flanges
    //    (zero coplanar faces or tangent cylindrical seams; inner cable passage is a smooth stadium).
    let neck_h_z = total_h - 0.8;
    let half_ft = flange_thickness * 0.5;
    let mut part = Part::new("wire_grommet_channel")
        .box_(
            "neck",
            mm(neck_w),
            mm(neck_h),
            mm(neck_h_z * 0.5),
            mm(neck_h_z * 0.5),
        )
        .box_(
            "front_flange",
            mm(front_flange_w),
            mm(flange_h),
            mm(half_ft),
            mm(half_ft),
        )
        .place_feature(
            "front_place",
            "front_flange",
            Placement::at(mm(0.0), mm(0.0), mm(front_z)),
        )
        .union("with_front", "neck", "front_flange")
        .box_(
            "rear_flange",
            mm(flange_w),
            mm(flange_h),
            mm(half_ft),
            mm(half_ft),
        )
        .place_feature(
            "rear_place",
            "rear_flange",
            Placement::at(mm(0.0), mm(0.0), mm(rear_z)),
        )
        .union("grommet_solid", "with_front", "rear_flange");

    // 2. Central rounded stadium cable pass-through bore.
    let bore_cut_id = if mounting_ears {
        "after_bore"
    } else {
        "wire_grommet_channel"
    };
    part = part
        .slot(
            "cable_bore",
            mm(channel_width),
            mm(channel_height),
            mm(total_h + 6.0),
        )
        .subtract(bore_cut_id, "grommet_solid", "cable_bore");

    // 3. Optional front-flange M3 screw mounting ear holes (`r = 1.7 mm`).
    if mounting_ears {
        let ear_x = flange_w * 0.5 + 4.0;
        let hole_h = flange_thickness + 4.0;
        part = part
            .cylinder("ear_hole_pos", 1.7, hole_h)
            .place_feature(
                "ear_pos_place",
                "ear_hole_pos",
                Placement::at(mm(ear_x), mm(0.0), mm(front_z)),
            )
            .cut("after_ear_pos", bore_cut_id, "ear_hole_pos")
            .cylinder("ear_hole_neg", 1.7, hole_h)
            .place_feature(
                "ear_neg_place",
                "ear_hole_neg",
                Placement::at(mm(-ear_x), mm(0.0), mm(front_z)),
            )
            .cut("wire_grommet_channel", "after_ear_pos", "ear_hole_neg");
    }

    part
}
