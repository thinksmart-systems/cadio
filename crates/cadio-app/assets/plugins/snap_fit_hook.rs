//! @cadio-feature
//! type_id: cadio.dsl/snap_fit_hook
//! version: 1.0.0
//! display_name: Snap-Fit Hook
//! category: fasteners
//! summary: Cantilever snap-fit retention latch with lead-in chamfer, root relief groove, and optional stiffening gusset.
//!
//! @param beam_length | Beam Length | length | min=12 | max=80 | default=28 | unit=mm | Cantilever beam length from mounting base along Z
//! @param beam_thickness | Beam Thickness | length | min=1.2 | max=8 | default=2.8 | unit=mm | Cantilever beam thickness along X
//! @param beam_width | Beam Width | length | min=4 | max=40 | default=10 | unit=mm | Latch extrusion width along Y
//! @param hook_overhang | Hook Overhang | length | min=0.8 | max=8 | default=2.5 | unit=mm | Retention catch barb overhang along +X
//! @param lead_in_angle | Lead-In Angle | angle | min=20 | max=55 | default=35 | unit=deg | Insertion bevel ramp angle from vertical
//! @param base_relief | Root Relief | bool | default=true | Cut a semicircular root stress-relief groove ahead of the beam base
//! @param stiffening_gusset | Stiffening Gusset | bool | default=true | Add a central triangular back-side root stiffening gusset
//!
//! @require beam_length - hook_overhang / tan(to_rad(lead_in_angle)) >= 6.0 | Beam length must leave at least 6 mm flex span below the catch barb

#[param(range = 12.0..=80.0)]
const beam_length: f64 = 28.0;
#[param(range = 1.2..=8.0)]
const beam_thickness: f64 = 2.8;
#[param(range = 4.0..=40.0)]
const beam_width: f64 = 10.0;
#[param(range = 0.8..=8.0)]
const hook_overhang: f64 = 2.5;
#[param(range = 20.0..=55.0)]
const lead_in_angle: f64 = 35.0;
const base_relief: bool = true;
const stiffening_gusset: bool = true;

pub fn snap_fit_hook() -> Part {
    let base_t = if beam_thickness > 3.5 {
        beam_thickness
    } else {
        3.5
    };
    let back_pad = if beam_thickness * 2.5 > 8.0 {
        beam_thickness * 2.5
    } else {
        8.0
    };
    let front_pad = beam_thickness + hook_overhang + 4.0;
    let lead_h = hook_overhang / lead_in_angle.to_radians().tan();
    let crest_h = 1.2;
    let z_top = base_t + beam_length;
    let z_crest_top = z_top - lead_h;
    let z_catch = z_crest_top - crest_h;

    // 1. Base pad + cantilever beam + retention barb on Plane::XZ (`u = x`, `v = -z`).
    let hook_profile = Sketch::on(Plane::XZ)
        .closed_loop(vec![
            [-back_pad, 0.0],
            [-back_pad, -base_t],
            [0.0, -base_t],
            [0.0, -z_top],
            [beam_thickness, -z_top],
            [beam_thickness + hook_overhang, -z_crest_top],
            [beam_thickness + hook_overhang, -z_catch],
            [beam_thickness, -z_catch],
            [beam_thickness, -base_t],
            [front_pad, -base_t],
            [front_pad, 0.0],
        ])
        .extrude_symmetric(mm(beam_width));

    let base_id = if !stiffening_gusset && !base_relief {
        "hook"
    } else {
        "hook_body"
    };
    let mut part = Part::new("snap_fit_hook").sketch(base_id, hook_profile);
    let mut current = base_id.to_string();

    // 2. Optional triangular stiffening gusset behind the beam root, embedded cleanly into beam and base.
    if stiffening_gusset {
        let gx = back_pad * 0.65;
        let raw_gz = beam_length * 0.32;
        let gz = if raw_gz < gx * 1.15 {
            raw_gz
        } else {
            gx * 1.15
        };
        let inset_x = beam_thickness * 0.5;
        let inset_z = base_t * 0.5;
        let raw_gt = beam_thickness * 0.8;
        let eff_gt = if raw_gt < beam_width - 1.6 {
            raw_gt
        } else {
            beam_width - 1.6
        };

        let gusset_profile = Sketch::on(Plane::XZ)
            .closed_loop(vec![
                [-gx, -inset_z],
                [-gx, -base_t],
                [0.0, -(base_t + gz)],
                [inset_x, -(base_t + gz)],
                [inset_x, -inset_z],
            ])
            .extrude_symmetric(mm(eff_gt));

        let next_id = if base_relief { "after_gusset" } else { "hook" };
        part = part
            .sketch("root_gusset", gusset_profile)
            .union(next_id, &current, "root_gusset");
        current = next_id.to_string();
    }

    // 3. Optional semicircular root stress-relief groove along the front base lip.
    if base_relief {
        let raw_r = base_t * 0.28;
        let relief_r = if raw_r < 1.4 { raw_r } else { 1.4 };
        let relief_x = beam_thickness + relief_r + 0.4;
        part = part
            .cylinder("relief_tool", relief_r, beam_width + 4.0)
            .place_feature(
                "relief_place",
                "relief_tool",
                Placement::at(mm(relief_x), mm(0.0), mm(base_t)).tilted(90.0),
            )
            .cut("hook", &current, "relief_tool");
    }

    part
}
