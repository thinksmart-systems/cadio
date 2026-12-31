//! @cadio-feature
//! type_id: cadio.dsl/coil_spring
//! version: 1.0.0
//! display_name: Helical Coil Spring
//! category: springs
//! summary: Parametric analytic helical compression coil spring with coil-bind refusal and open or closed-and-ground ends.
//!
//! @param wire_diameter | Wire Diameter | length | min=0.5 | max=25 | default=4 | unit=mm | Circular spring wire diameter
//! @param mean_diameter | Mean Coil Diameter | length | min=4 | max=250 | default=28 | unit=mm | Helix centerline coil diameter
//! @param active_coils | Active Coils | count | min=1 | max=30 | default=6 | unit=coils | Number of active working helical turns
//! @param free_length | Free Length | length | min=8 | max=600 | default=72 | unit=mm | Unloaded spring height along +Z
//! @param travel | Compression Travel | length | min=0 | max=400 | default=0 | unit=mm | Axial compression stroke subtracted from free length
//! @param right_handed | Right-Handed | bool | default=true | Wind helix right-handed about +Z
//! @param closed_and_ground | Closed & Ground Ends | bool | default=true | Add closed dead end coils ground flat onto horizontal planes
//!
//! @require mean_diameter - wire_diameter >= 2.0 | Mean coil diameter must exceed wire diameter by at least 2 mm
//! @require free_length - travel >= 2.0 | Working length (free_length - travel) must stay positive
//! @require if closed_and_ground: free_length - travel > (active_coils + 2.0) * wire_diameter * 1.06 | Coil bind: working length must exceed closed-and-ground solid height with clearance
//! @require if !closed_and_ground: free_length - travel > (active_coils + 1.0) * wire_diameter * 1.06 | Coil bind: working length must exceed open-end solid height with clearance

#[param(range = 0.5..=25.0)]
const wire_diameter: f64 = 4.0;
#[param(range = 4.0..=250.0)]
const mean_diameter: f64 = 28.0;
#[param(range = 1..=30)]
const active_coils: i64 = 6;
#[param(range = 8.0..=600.0)]
const free_length: f64 = 72.0;
#[param(range = 0.0..=400.0)]
const travel: f64 = 0.0;
const right_handed: bool = true;
const closed_and_ground: bool = true;

pub fn coil_spring() -> Part {
    let end_style = if closed_and_ground {
        SpringEndStyle::ClosedAndGround
    } else {
        SpringEndStyle::Open
    };
    Part::new("coil_spring").coil_spring_full(
        "coil_spring",
        mm(wire_diameter),
        mm(mean_diameter),
        active_coils as f64,
        mm(free_length),
        None,
        mm(travel),
        right_handed,
        end_style,
        None,
    )
}
