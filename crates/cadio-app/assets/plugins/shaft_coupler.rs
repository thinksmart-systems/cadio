//! @cadio-feature
//! type_id: cadio.dsl/shaft_coupler
//! version: 1.0.0
//! display_name: Shaft Coupler
//! category: mechanical
//! summary: Stepped rigid split-clamp shaft coupler joining coaxial motor and leadscrew shafts with axial pinch slot and transverse clamp bolts.
//!
//! @param outer_diameter | Coupler Outer Dia | length | min=14 | max=60 | default=22 | unit=mm | Cylindrical coupler outer diameter
//! @param length | Coupler Length | length | min=18 | max=80 | default=30 | unit=mm | Overall axial length along Z
//! @param bore_a | Lower Bore Dia | length | min=3 | max=25 | default=5 | unit=mm | Lower coaxial shaft bore diameter (e.g. 5 mm NEMA 17 shaft)
//! @param bore_b | Upper Bore Dia | length | min=3 | max=25 | default=8 | unit=mm | Upper coaxial shaft bore diameter (e.g. 8 mm leadscrew shaft)
//! @param split_clamp | Axial Split Slot | bool | default=true | Cut a radial +X split clamping kerf from the center bores to the rim
//! @param clamp_bolts | Pinch Clamp Bolts | bool | default=true | Drill twin transverse clamp bolt clearance bores across the +X split lug
//! @param bolt_diameter | Clamp Bolt Dia | length | min=2.5 | max=6.5 | default=3.4 | unit=mm | Transverse pinch-clamp screw clearance diameter (3.4 mm M3, 4.4 mm M4)
//!
//! @require outer_diameter - max(bore_a, bore_b) >= 8.0 | Coupler outer diameter must exceed the larger shaft bore by at least 8 mm
//! @require if clamp_bolts: outer_diameter - max(bore_a, bore_b) >= 2.0 * bolt_diameter + 4.0 | Coupler radial wall is too thin for transverse clamp bolts
//! @require if clamp_bolts: length >= 4.0 * bolt_diameter + 6.0 | Coupler length is too short for twin clamp bolts

#[param(range = 14.0..=60.0)]
const outer_diameter: f64 = 22.0;
#[param(range = 18.0..=80.0)]
const length: f64 = 30.0;
#[param(range = 3.0..=25.0)]
const bore_a: f64 = 5.0;
#[param(range = 3.0..=25.0)]
const bore_b: f64 = 8.0;
const split_clamp: bool = true;
const clamp_bolts: bool = true;
#[param(range = 2.5..=6.5)]
const bolt_diameter: f64 = 3.4;

pub fn shaft_coupler() -> Part {
    // 1. Outer cylinder spanning z = 0..length.
    let od_r = outer_diameter * 0.5;
    let half_l = length * 0.5;
    let ra = bore_a * 0.5;
    let rb = bore_b * 0.5;

    // 2. Stepped coaxial bores: lower half (`z = 0..half_l`), upper half (`z = half_l..length`).
    //    Cut the smaller diameter all the way through first, then cut the larger half-depth
    //    counterbore so the internal step sits cleanly at `z = half_l` with zero coplanar seams.
    let mut part = Part::new("shaft_coupler")
        .cylinder("coupler_body", od_r, length)
        .place_feature(
            "body_place",
            "coupler_body",
            Placement::at(mm(0.0), mm(0.0), mm(half_l)),
        );

    let bores_done_id = if !split_clamp && !clamp_bolts {
        "shaft_coupler"
    } else {
        "after_bores"
    };

    if (ra - rb).abs() < 1e-6 {
        part = part
            .cylinder("bore_through", ra, length + 4.0)
            .place_feature(
                "bore_through_place",
                "bore_through",
                Placement::at(mm(0.0), mm(0.0), mm(half_l)),
            )
            .cut(bores_done_id, "coupler_body", "bore_through");
    } else if ra < rb {
        let upper_h = half_l + 2.0;
        let upper_z = half_l + upper_h * 0.5;
        part = part
            .cylinder("bore_through", ra, length + 4.0)
            .place_feature(
                "bore_through_place",
                "bore_through",
                Placement::at(mm(0.0), mm(0.0), mm(half_l)),
            )
            .cut("after_bore_a", "coupler_body", "bore_through")
            .cylinder("bore_upper", rb, upper_h)
            .place_feature(
                "bore_upper_place",
                "bore_upper",
                Placement::at(mm(0.0), mm(0.0), mm(upper_z)),
            )
            .cut(bores_done_id, "after_bore_a", "bore_upper");
    } else {
        let lower_h = half_l + 2.0;
        let lower_z = half_l - lower_h * 0.5;
        part = part
            .cylinder("bore_through", rb, length + 4.0)
            .place_feature(
                "bore_through_place",
                "bore_through",
                Placement::at(mm(0.0), mm(0.0), mm(half_l)),
            )
            .cut("after_bore_b", "coupler_body", "bore_through")
            .cylinder("bore_lower", ra, lower_h)
            .place_feature(
                "bore_lower_place",
                "bore_lower",
                Placement::at(mm(0.0), mm(0.0), mm(lower_z)),
            )
            .cut(bores_done_id, "after_bore_b", "bore_lower");
    }
    let mut current = bores_done_id.to_string();

    // 3. Optional axial +X split clamping slot (`kerf = 1.6 mm`).
    if split_clamp {
        let kerf = 1.6;
        let slot_len = od_r + 3.0;
        let slot_h = length + 4.0;
        let next_id = if clamp_bolts {
            "after_split"
        } else {
            "shaft_coupler"
        };
        part = part
            .box_(
                "split_slot",
                mm(slot_len),
                mm(kerf),
                mm(slot_h * 0.5),
                mm(slot_h * 0.5),
            )
            .place_feature(
                "split_place",
                "split_slot",
                Placement::at(mm(slot_len * 0.5), mm(0.0), mm(half_l)),
            )
            .cut(next_id, &current, "split_slot");
        current = next_id.to_string();
    }

    // 4. Optional twin transverse pinch-clamp bolt bores along Y through the +X wall.
    if clamp_bolts {
        let max_bore_r = if ra > rb { ra } else { rb };
        let bolt_x = 0.5 * (max_bore_r + od_r);
        let bolt_r = bolt_diameter * 0.5;
        let bolt_len = outer_diameter + 4.0;
        let z_lo = length * 0.25;
        let z_hi = length * 0.75;

        part = part
            .cylinder("clamp_bolt_lo", bolt_r, bolt_len)
            .place_feature(
                "clamp_bolt_lo_place",
                "clamp_bolt_lo",
                Placement::at(mm(bolt_x), mm(0.0), mm(z_lo)).tilted(90.0),
            )
            .cut("after_bolt_lo", &current, "clamp_bolt_lo")
            .cylinder("clamp_bolt_hi", bolt_r, bolt_len)
            .place_feature(
                "clamp_bolt_hi_place",
                "clamp_bolt_hi",
                Placement::at(mm(bolt_x), mm(0.0), mm(z_hi)).tilted(90.0),
            )
            .cut("shaft_coupler", "after_bolt_lo", "clamp_bolt_hi");
    }

    part
}
