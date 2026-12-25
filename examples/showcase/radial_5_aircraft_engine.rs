//! Five-cylinder radial aircraft engine with mechanically continuous B-Rep geometry.
//!
//! Inspired by the Forest Edwards 5-Cylinder Radial Aircraft Engine (~252 mm diameter):
//! - Declarative closed-loop kinematics (`Assembly::build`, rigid sub-assemblies, `revolute`, `slider`)
//! - Reusable `crankshaft_unit`, `cam_idler_unit`, `cam_ring_unit`, `master_rod_unit`,
//!   `link_rod_unit`, `piston_unit`, `tappet_pushrod_unit`, `valve_unit`, and `cylinder_unit`
//!   sub-assemblies with zero manual initial guesses
//! - Hollowed cast aluminum cam housing (`nose_case`) with 10 bored tappet passages, toothed
//!   1:6 compound reduction gear train (`cam_drive_pinion` -> `cam_idler_unit` -> internal
//!   36-tooth `cam_ring_gear`), concentric counter-rotating dual-track 3-lobe G1-smooth cam drum
//!   (`-crank_deg / 6.0`), reciprocating roller tappets, fulcrum-pinned rocker arms, and 5 routed
//!   high-tension NURBS ignition wires with brass ferrules & 90-degree rubber spark plug boots
//! - Verify zero-clash motion sweep:
//!   `cadio eval examples/showcase/radial_5_aircraft_engine.rs --check-motion crank_deg=0..360:30 --strict-interference`

use cadio_design::prelude::*;

#[param(range = 0.0..720.0)]
const crank_deg: f64 = 0.0;

const CRANK_THROW: f64 = 13.0;
const MASTER_ROD_LEN: f64 = 64.0;
const KNUCKLE_RADIUS: f64 = 18.0;
const LINK_ROD_LEN: f64 = 46.0;
const VALVE_MAX_LIFT: f64 = 1.4;

// --- Shared Geometry, Gear & Cam Helpers ---

fn polar2(r: f64, deg: f64) -> [f64; 2] {
    [r * deg.to_radians().cos(), r * deg.to_radians().sin()]
}

fn rot2(x: f64, y: f64, deg: f64) -> [f64; 2] {
    [
        x * deg.to_radians().cos() - y * deg.to_radians().sin(),
        x * deg.to_radians().sin() + y * deg.to_radians().cos(),
    ]
}

fn spur_gear_12(name: &str, bore_r: f64, h: f64, p: f64, mat: Material) -> Part {
    // 12-tooth external spur gear (m = 1.75 mm, pitch r = 10.50 mm, root 9.15, tip 11.50).
    spur_gear_12_impl(name, bore_r, h, p, 9.15, 11.50, 6.4, 3.5, mat)
}

fn spur_gear_12_impl(
    name: &str,
    bore_r: f64,
    h: f64,
    p: f64,
    rr: f64,
    rt: f64,
    dr: f64,
    dt: f64,
    mat: Material,
) -> Part {
    Part::build(name, |b| {
        let blank = b.sketch(
            "blank",
            Sketch::on(Plane::XY)
                .closed_loop([
                    polar2(rr, p + 0.0 - dr), polar2(rt, p + 0.0 - dt), polar2(rt, p + 0.0 + dt), polar2(rr, p + 0.0 + dr),
                    polar2(rr, p + 30.0 - dr), polar2(rt, p + 30.0 - dt), polar2(rt, p + 30.0 + dt), polar2(rr, p + 30.0 + dr),
                    polar2(rr, p + 60.0 - dr), polar2(rt, p + 60.0 - dt), polar2(rt, p + 60.0 + dt), polar2(rr, p + 60.0 + dr),
                    polar2(rr, p + 90.0 - dr), polar2(rt, p + 90.0 - dt), polar2(rt, p + 90.0 + dt), polar2(rr, p + 90.0 + dr),
                    polar2(rr, p + 120.0 - dr), polar2(rt, p + 120.0 - dt), polar2(rt, p + 120.0 + dt), polar2(rr, p + 120.0 + dr),
                    polar2(rr, p + 150.0 - dr), polar2(rt, p + 150.0 - dt), polar2(rt, p + 150.0 + dt), polar2(rr, p + 150.0 + dr),
                    polar2(rr, p + 180.0 - dr), polar2(rt, p + 180.0 - dt), polar2(rt, p + 180.0 + dt), polar2(rr, p + 180.0 + dr),
                    polar2(rr, p + 210.0 - dr), polar2(rt, p + 210.0 - dt), polar2(rt, p + 210.0 + dt), polar2(rr, p + 210.0 + dr),
                    polar2(rr, p + 240.0 - dr), polar2(rt, p + 240.0 - dt), polar2(rt, p + 240.0 + dt), polar2(rr, p + 240.0 + dr),
                    polar2(rr, p + 270.0 - dr), polar2(rt, p + 270.0 - dt), polar2(rt, p + 270.0 + dt), polar2(rr, p + 270.0 + dr),
                    polar2(rr, p + 300.0 - dr), polar2(rt, p + 300.0 - dt), polar2(rt, p + 300.0 + dt), polar2(rr, p + 300.0 + dr),
                    polar2(rr, p + 330.0 - dr), polar2(rt, p + 330.0 - dt), polar2(rt, p + 330.0 + dt), polar2(rr, p + 330.0 + dr),
                ])
                .extrude_symmetric(h.mm()),
        );
        let bore = b.cylinder("bore", bore_r.mm(), (h + 2.0).mm());
        let gear = b.subtract("body", blank, bore);
        b.material(gear, mat);
    })
}

fn cam_flank_rf(r_base: f64, r_peak: f64, r_nose: f64, psi_deg: f64) -> f64 {
    (r_nose * r_nose - r_base * r_base - (r_peak - r_nose) * (r_peak - r_nose)
        + 2.0 * (r_peak - r_nose) * r_base * psi_deg.to_radians().cos())
        / (2.0 * (r_base - r_nose - (r_peak - r_nose) * psi_deg.to_radians().cos()))
}

fn cam_flank_points(
    r_base: f64,
    r_peak: f64,
    r_nose: f64,
    psi_deg: f64,
    sign: f64,
) -> ((f64, f64), (f64, f64), (f64, f64)) {
    cam_flank_eval(
        r_base,
        r_peak - r_nose,
        r_nose,
        cam_flank_rf(r_base, r_peak, r_nose, psi_deg),
        psi_deg.to_radians().cos(),
        psi_deg.to_radians().sin(),
        sign,
    )
}

fn cam_flank_eval(
    r_base: f64,
    e: f64,
    r_nose: f64,
    rf: f64,
    c: f64,
    s: f64,
    sign: f64,
) -> ((f64, f64), (f64, f64), (f64, f64)) {
    cam_flank_mid(
        r_base * c,
        r_base * s,
        e + (r_nose / (r_nose + rf)) * ((r_base + rf) * c - e),
        (r_nose / (r_nose + rf)) * ((r_base + rf) * s),
        (r_base + rf) * c,
        (r_base + rf) * s,
        rf,
        sign,
    )
}

fn cam_flank_mid(
    bx: f64,
    by: f64,
    tx: f64,
    ty: f64,
    fx: f64,
    fy: f64,
    rf: f64,
    sign: f64,
) -> ((f64, f64), (f64, f64), (f64, f64)) {
    (
        (bx, sign * by),
        (tx, sign * ty),
        (
            fx + rf * (0.5 * ((by - fy).atan2(bx - fx) + (ty - fy).atan2(tx - fx))).cos(),
            sign * (fy + rf * (0.5 * ((by - fy).atan2(bx - fx) + (ty - fy).atan2(tx - fx))).sin()),
        ),
    )
}

fn cam_lobe_track(
    name: &str,
    a0: f64,
    psi_pos: f64,
    psi_neg: f64,
    bore_r: f64,
    h: f64,
    mat: Material,
) -> Part {
    // Concentric 3-lobe G1-smooth circular-arc S-curve cam track (12 exact arcs, 0 polygons).
    // Base r = 21.23258561 (hypot(10.5, 20.5) - 1.8), peak r = 22.48703358 (+1.4 mm valve lift).
    cam_lobe_track_impl(
        name,
        a0,
        a0 + 120.0,
        a0 + 240.0,
        60.0 + 0.5 * (psi_pos - psi_neg),
        21.23258561,
        22.48703358,
        cam_flank_points(21.23258561, 22.48703358, 6.0, psi_neg, -1.0),
        cam_flank_points(21.23258561, 22.48703358, 6.0, psi_pos, 1.0),
        bore_r,
        h,
        mat,
    )
}

fn cam_lobe_track_impl(
    name: &str,
    a0: f64,
    a1: f64,
    a2: f64,
    base_mid_off: f64,
    r_base: f64,
    r_peak: f64,
    ((bnx, bny), (tnx, tny), (mnx, mny)): ((f64, f64), (f64, f64), (f64, f64)),
    ((bpx, bpy), (tpx, tpy), (mpx, mpy)): ((f64, f64), (f64, f64), (f64, f64)),
    bore_r: f64,
    h: f64,
    mat: Material,
) -> Part {
    Part::build(name, |p| {
        let outer = p.sketch(
            "outer",
            Sketch::on(Plane::XY)
                .closed_loop([
                    rot2(bnx, bny, a0),
                    rot2(tnx, tny, a0),
                    rot2(tpx, tpy, a0),
                    rot2(bpx, bpy, a0),
                    rot2(bnx, bny, a1),
                    rot2(tnx, tny, a1),
                    rot2(tpx, tpy, a1),
                    rot2(bpx, bpy, a1),
                    rot2(bnx, bny, a2),
                    rot2(tnx, tny, a2),
                    rot2(tpx, tpy, a2),
                    rot2(bpx, bpy, a2),
                ])
                .arc(0, rot2(mnx, mny, a0))
                .arc(1, polar2(r_peak, a0))
                .arc(2, rot2(mpx, mpy, a0))
                .arc(3, polar2(r_base, a0 + base_mid_off))
                .arc(4, rot2(mnx, mny, a1))
                .arc(5, polar2(r_peak, a1))
                .arc(6, rot2(mpx, mpy, a1))
                .arc(7, polar2(r_base, a1 + base_mid_off))
                .arc(8, rot2(mnx, mny, a2))
                .arc(9, polar2(r_peak, a2))
                .arc(10, rot2(mpx, mpy, a2))
                .arc(11, polar2(r_base, a2 + base_mid_off))
                .extrude_symmetric(h.mm()),
        );
        let bore = p.cylinder("bore", bore_r.mm(), (h + 2.0).mm());
        let body = p.subtract("body", outer, bore);
        p.material(body, mat);
    })
}

fn tube_part(name: &str, od: f64, id: f64, h: f64, mat: Material) -> Part {
    Part::new(name).tube("body", od.mm(), id.mm(), h.mm()).material(mat)
}

fn cyl_part(name: &str, r: f64, h: f64, mat: Material) -> Part {
    Part::new(name).cylinder("body", r.mm(), h.mm()).material(mat)
}

fn box_part(name: &str, w: f64, d: f64, half_h: f64, mat: Material) -> Part {
    Part::new(name)
        .box_("body", w.mm(), d.mm(), half_h.mm(), half_h.mm())
        .material(mat)
}

fn valve_lift(phase_deg: f64) -> f64 {
    // Realistic 4-stroke cam lobe (~240° crank / 120° cam window), strictly closed (0.0)
    // throughout the compression and power strokes.
    let c = (0.5 * crank_deg - phase_deg).to_radians().cos();
    let w = ((c - 0.5) / 0.5).max(0.0);
    VALVE_MAX_LIFT * w * w
}

// --- Crankcase, Bearing Bulkheads, Nose, Rear Diffuser & Carburetor ---

pub fn crankcase_half() -> Part {
    Part::build("crankcase_half", |p| {
        p.tube("case_body", 38.6.mm(), 31.2.mm(), 14.0.mm());
        p.material(Material::BrushedAluminum);
        p.anchor("main_axis", [0.0.mm(), 0.0.mm(), -11.0.mm()], Axis::Z);
    })
}

pub fn crankcase_skirt() -> Part {
    // 24° cylindrical crankcase wall segment closing the z ∈ [-4.0, +4.0] circumferential band
    // between adjacent cylinder barrels (id = 36.2 clears the 35.8 mm link-rod big-end sweep,
    // and ±24° cylinder port windows clear the articulated link-rod swing across all 360°).
    Part::new("crankcase_skirt")
        .revolve_about("body", "z", 24.0.deg(), 36.2.mm(), 38.6.mm(), 38.6.mm(), 8.0.mm(), None)
        .material(Material::BrushedAluminum)
}

pub fn bearing_bulkhead() -> Part {
    tube_part("bearing_bulkhead", 31.2, 19.5, 5.0, Material::BrushedAluminum)
}

pub fn case_flange() -> Part {
    tube_part("case_flange", 44.2, 38.6, 2.2, Material::BrushedAluminum)
}

pub fn flange_bolt() -> Part {
    cyl_part("flange_bolt", 1.8, 1.8, Material::ChromeSteel)
}

pub fn flange_washer() -> Part {
    tube_part("flange_washer", 2.3, 1.2, 0.5, Material::PolishedBrass)
}

pub fn flange_nut() -> Part {
    cyl_part("flange_nut", 2.0, 1.8, Material::ChromeSteel)
}

pub fn bearing_outer_race() -> Part {
    tube_part("bearing_outer_race", 19.5, 16.4, 5.0, Material::ChromeSteel)
}

pub fn bearing_inner_race() -> Part {
    tube_part("bearing_inner_race", 11.6, 8.0, 5.0, Material::ChromeSteel)
}

pub fn bearing_roller() -> Part {
    cyl_part("bearing_roller", 2.4, 4.2, Material::ChromeSteel)
}

pub fn nose_case() -> Part {
    // Front tapered nose cone (z_world ∈ [31.5, 46.0]) carrying the ignition mount ring,
    // nose retainer, and internal bronze cam bearing hub.
    Part::new("nose_case")
        .revolve("nose", 13.5.mm(), 29.873214.mm(), 20.5.mm(), 14.5.mm())
        .material(Material::BrushedAluminum)
}

pub fn nose_case_gear_shell() -> Part {
    // Rear hollow cam-gear housing drum (z_world ∈ [18.0, 22.0], id = 33.2 clears idler gear).
    Part::new("nose_case_gear_shell")
        .revolve("body", 33.2.mm(), 38.6.mm(), 36.014286.mm(), 4.0.mm())
        .material(Material::BrushedAluminum)
}

pub fn nose_case_cam_skirt() -> Part {
    // Mid tapered cam housing ring (z_world ∈ [22.0, 25.6], seats all 10 brass tappet bosses).
    Part::new("nose_case_cam_skirt")
        .revolve("body", 30.2.mm(), 36.014286.mm(), 33.687143.mm(), 3.6.mm())
        .material(Material::BrushedAluminum)
}

pub fn nose_case_rib_center() -> Part {
    // 26° tapered cam-housing wall pillar between each cylinder's intake & exhaust tappet ports.
    Part::new("nose_case_rib_center")
        .revolve_about(
            "body",
            "z",
            26.0.deg(),
            27.6.mm(),
            33.687143.mm(),
            29.873214.mm(),
            5.9.mm(),
            None,
        )
        .material(Material::BrushedAluminum)
}

pub fn nose_case_rib_gap() -> Part {
    // 16° tapered cam-housing wall pillar between adjacent cylinders' tappet ports.
    Part::new("nose_case_rib_gap")
        .revolve_about(
            "body",
            "z",
            16.0.deg(),
            27.6.mm(),
            33.687143.mm(),
            29.873214.mm(),
            5.9.mm(),
            None,
        )
        .material(Material::BrushedAluminum)
}

pub fn nose_retainer() -> Part {
    tube_part("nose_retainer", 19.8, 9.6, 3.6, Material::AnodizedBlack)
}

pub fn nose_bolt() -> Part {
    cyl_part("nose_bolt", 1.6, 2.0, Material::ChromeSteel)
}

pub fn prop_shaft() -> Part {
    cyl_part("prop_shaft", 8.0, 48.8, Material::ChromeSteel)
}

pub fn prop_thrust_collar() -> Part {
    tube_part("prop_thrust_collar", 13.8, 8.0, 2.6, Material::PolishedBrass)
}

pub fn prop_hub_flange() -> Part {
    tube_part("prop_hub_flange", 21.5, 8.0, 5.8, Material::BrushedAluminum)
}

pub fn prop_spinner() -> Part {
    Part::new("prop_spinner")
        .revolve("cone", 0.0.mm(), 19.5.mm(), 0.0.mm(), 29.0.mm())
        .material(Material::BrushedAluminum)
}

pub fn spinner_bolt() -> Part {
    cyl_part("spinner_bolt", 1.5, 1.8, Material::ChromeSteel)
}

pub fn rear_diffuser() -> Part {
    Part::new("rear_diffuser")
        .revolve("diff", 11.5.mm(), 38.6.mm(), 28.0.mm(), 22.0.mm())
        .material(Material::CastIron)
}

pub fn rear_cover_plate() -> Part {
    tube_part("rear_cover_plate", 28.5, 10.5, 3.2, Material::AnodizedBlack)
}

pub fn mount_arm() -> Part {
    box_part("mount_arm", 9.3, 7.0, 1.6, Material::BrushedAluminum)
}

pub fn mount_lug() -> Part {
    tube_part("mount_lug", 6.2, 3.4, 3.2, Material::BrushedAluminum)
}

pub fn mount_bushing() -> Part {
    tube_part("mount_bushing", 3.4, 1.8, 3.8, Material::RubberGrip)
}

pub fn rear_bolt() -> Part {
    cyl_part("rear_bolt", 1.6, 1.8, Material::ChromeSteel)
}

pub fn carb_body() -> Part {
    tube_part("carb_body", 11.5, 7.2, 13.4, Material::AnodizedBlack)
}

pub fn carb_venturi() -> Part {
    Part::new("carb_venturi")
        .revolve("v", 6.2.mm(), 11.0.mm(), 14.5.mm(), 8.0.mm())
        .material(Material::PolishedBrass)
}

pub fn throttle_arm() -> Part {
    box_part("throttle_arm", 9.0, 3.2, 1.4, Material::PolishedBrass)
}

// --- Crankshaft, Master Rod & Articulated Link Rods ---

pub fn crank_rear_journal() -> Part {
    cyl_part("crank_rear_journal", 8.0, 6.8, Material::ChromeSteel)
}

pub fn crank_web() -> Part {
    cyl_part("crank_web", 21.5, 4.8, Material::KnurledSteel)
}

pub fn crankpin() -> Part {
    tube_part("crankpin", 5.6, 2.4, 11.6, Material::ChromeSteel)
}

pub fn master_rod_hub() -> Part {
    tube_part("master_rod_hub", 12.6, 8.4, 7.6, Material::KnurledSteel)
}

pub fn master_rod_flange() -> Part {
    tube_part("master_rod_flange", 20.6, 12.6, 1.1, Material::KnurledSteel)
}

pub fn master_rod_bushing() -> Part {
    tube_part("master_rod_bushing", 8.4, 5.6, 7.2, Material::PolishedBrass)
}

pub fn master_rod_shank() -> Part {
    box_part("master_rod_shank", 6.2, 45.6, 2.4, Material::KnurledSteel)
}

pub fn knuckle_pin() -> Part {
    cyl_part("knuckle_pin", 2.3, 5.4, Material::ChromeSteel)
}

pub fn knuckle_bushing() -> Part {
    tube_part("knuckle_bushing", 3.4, 2.3, 5.2, Material::PolishedBrass)
}

pub fn link_rod_big_end() -> Part {
    tube_part("link_rod_big_end", 4.8, 3.4, 4.8, Material::KnurledSteel)
}

pub fn link_rod_shank() -> Part {
    box_part("link_rod_shank", 4.4, 35.4, 2.0, Material::KnurledSteel)
}

pub fn rod_small_end() -> Part {
    tube_part("rod_small_end", 5.8, 3.4, 6.2, Material::KnurledSteel)
}

// --- 1:6 Compound Cam Reduction Gear Train & Dual-Track 3-Lobe Cam Ring ---

pub fn cam_bearing_hub() -> Part {
    Part::build("cam_bearing_hub", |p| {
        p.tube("hub", 15.0.mm(), 11.0.mm(), 6.7.mm());
        p.material(Material::PolishedBrass);
        p.anchor("cam_axis", [0.0.mm(), 0.0.mm(), -28.15.mm()], Axis::Z);
    })
}

pub fn cam_idler_shaft() -> Part {
    Part::build("cam_idler_shaft", |p| {
        p.cylinder("shaft", 1.4.mm(), 7.9.mm());
        p.material(Material::ChromeSteel);
        p.anchor("idler_axis", [0.0.mm(), 0.0.mm(), -20.65.mm()], Axis::Z);
    })
}

pub fn cam_drive_pinion() -> Part {
    spur_gear_12("cam_drive_pinion", 8.0, 2.8, -90.0, Material::PolishedBrass)
}

pub fn cam_idler_gear() -> Part {
    spur_gear_12("cam_idler_gear", 1.4, 2.8, 105.0, Material::PolishedBrass)
}

pub fn cam_idler_spacer() -> Part {
    tube_part("cam_idler_spacer", 3.2, 1.4, 0.3, Material::PolishedBrass)
}

fn spur_gear_6_impl(
    name: &str,
    bore_r: f64,
    h: f64,
    p: f64,
    rr: f64,
    rt: f64,
    dr: f64,
    dt: f64,
    mat: Material,
) -> Part {
    Part::build(name, |b| {
        let blank = b.sketch(
            "blank",
            Sketch::on(Plane::XY)
                .closed_loop([
                    polar2(rr, p + 0.0 - dr), polar2(rt, p + 0.0 - dt), polar2(rt, p + 0.0 + dt), polar2(rr, p + 0.0 + dr),
                    polar2(rr, p + 60.0 - dr), polar2(rt, p + 60.0 - dt), polar2(rt, p + 60.0 + dt), polar2(rr, p + 60.0 + dr),
                    polar2(rr, p + 120.0 - dr), polar2(rt, p + 120.0 - dt), polar2(rt, p + 120.0 + dt), polar2(rr, p + 120.0 + dr),
                    polar2(rr, p + 180.0 - dr), polar2(rt, p + 180.0 - dt), polar2(rt, p + 180.0 + dt), polar2(rr, p + 180.0 + dr),
                    polar2(rr, p + 240.0 - dr), polar2(rt, p + 240.0 - dt), polar2(rt, p + 240.0 + dt), polar2(rr, p + 240.0 + dr),
                    polar2(rr, p + 300.0 - dr), polar2(rt, p + 300.0 - dt), polar2(rt, p + 300.0 + dt), polar2(rr, p + 300.0 + dr),
                ])
                .extrude_symmetric(h.mm()),
        );
        let bore = b.cylinder("bore", bore_r.mm(), (h + 2.0).mm());
        let gear = b.subtract("body", blank, bore);
        b.material(gear, mat);
    })
}

pub fn cam_idler_pinion() -> Part {
    // 6-tooth stage-2 drive pinion (m = 1.40 mm, pitch r = 4.20, root 2.95, tip 5.15).
    spur_gear_6_impl("cam_idler_pinion", 1.4, 2.4, -90.0, 2.95, 5.15, 15.0, 6.2, Material::ChromeSteel)
}

fn internal_gear_36_impl(
    name: &str,
    ro: f64,
    d: f64,
    rt: f64,
    rr: f64,
    dt: f64,
    dr: f64,
    p: f64,
    h: f64,
    mat: Material,
) -> Part {
    Part::new(name)
        .sketch(
            "gear",
            Sketch::on(Plane::XY)
                .closed_loop([[ro, 0.0], [0.0, ro], [-ro, 0.0], [0.0, -ro]])
                .arc(0, [d, d])
                .arc(1, [-d, d])
                .arc(2, [-d, -d])
                .arc(3, [d, -d])
                .hole([
                    polar2(rr, p + 350.0 + dr), polar2(rt, p + 350.0 + dt), polar2(rt, p + 350.0 - dt), polar2(rr, p + 350.0 - dr),
                    polar2(rr, p + 340.0 + dr), polar2(rt, p + 340.0 + dt), polar2(rt, p + 340.0 - dt), polar2(rr, p + 340.0 - dr),
                    polar2(rr, p + 330.0 + dr), polar2(rt, p + 330.0 + dt), polar2(rt, p + 330.0 - dt), polar2(rr, p + 330.0 - dr),
                    polar2(rr, p + 320.0 + dr), polar2(rt, p + 320.0 + dt), polar2(rt, p + 320.0 - dt), polar2(rr, p + 320.0 - dr),
                    polar2(rr, p + 310.0 + dr), polar2(rt, p + 310.0 + dt), polar2(rt, p + 310.0 - dt), polar2(rr, p + 310.0 - dr),
                    polar2(rr, p + 300.0 + dr), polar2(rt, p + 300.0 + dt), polar2(rt, p + 300.0 - dt), polar2(rr, p + 300.0 - dr),
                    polar2(rr, p + 290.0 + dr), polar2(rt, p + 290.0 + dt), polar2(rt, p + 290.0 - dt), polar2(rr, p + 290.0 - dr),
                    polar2(rr, p + 280.0 + dr), polar2(rt, p + 280.0 + dt), polar2(rt, p + 280.0 - dt), polar2(rr, p + 280.0 - dr),
                    polar2(rr, p + 270.0 + dr), polar2(rt, p + 270.0 + dt), polar2(rt, p + 270.0 - dt), polar2(rr, p + 270.0 - dr),
                    polar2(rr, p + 260.0 + dr), polar2(rt, p + 260.0 + dt), polar2(rt, p + 260.0 - dt), polar2(rr, p + 260.0 - dr),
                    polar2(rr, p + 250.0 + dr), polar2(rt, p + 250.0 + dt), polar2(rt, p + 250.0 - dt), polar2(rr, p + 250.0 - dr),
                    polar2(rr, p + 240.0 + dr), polar2(rt, p + 240.0 + dt), polar2(rt, p + 240.0 - dt), polar2(rr, p + 240.0 - dr),
                    polar2(rr, p + 230.0 + dr), polar2(rt, p + 230.0 + dt), polar2(rt, p + 230.0 - dt), polar2(rr, p + 230.0 - dr),
                    polar2(rr, p + 220.0 + dr), polar2(rt, p + 220.0 + dt), polar2(rt, p + 220.0 - dt), polar2(rr, p + 220.0 - dr),
                    polar2(rr, p + 210.0 + dr), polar2(rt, p + 210.0 + dt), polar2(rt, p + 210.0 - dt), polar2(rr, p + 210.0 - dr),
                    polar2(rr, p + 200.0 + dr), polar2(rt, p + 200.0 + dt), polar2(rt, p + 200.0 - dt), polar2(rr, p + 200.0 - dr),
                    polar2(rr, p + 190.0 + dr), polar2(rt, p + 190.0 + dt), polar2(rt, p + 190.0 - dt), polar2(rr, p + 190.0 - dr),
                    polar2(rr, p + 180.0 + dr), polar2(rt, p + 180.0 + dt), polar2(rt, p + 180.0 - dt), polar2(rr, p + 180.0 - dr),
                    polar2(rr, p + 170.0 + dr), polar2(rt, p + 170.0 + dt), polar2(rt, p + 170.0 - dt), polar2(rr, p + 170.0 - dr),
                    polar2(rr, p + 160.0 + dr), polar2(rt, p + 160.0 + dt), polar2(rt, p + 160.0 - dt), polar2(rr, p + 160.0 - dr),
                    polar2(rr, p + 150.0 + dr), polar2(rt, p + 150.0 + dt), polar2(rt, p + 150.0 - dt), polar2(rr, p + 150.0 - dr),
                    polar2(rr, p + 140.0 + dr), polar2(rt, p + 140.0 + dt), polar2(rt, p + 140.0 - dt), polar2(rr, p + 140.0 - dr),
                    polar2(rr, p + 130.0 + dr), polar2(rt, p + 130.0 + dt), polar2(rt, p + 130.0 - dt), polar2(rr, p + 130.0 - dr),
                    polar2(rr, p + 120.0 + dr), polar2(rt, p + 120.0 + dt), polar2(rt, p + 120.0 - dt), polar2(rr, p + 120.0 - dr),
                    polar2(rr, p + 110.0 + dr), polar2(rt, p + 110.0 + dt), polar2(rt, p + 110.0 - dt), polar2(rr, p + 110.0 - dr),
                    polar2(rr, p + 100.0 + dr), polar2(rt, p + 100.0 + dt), polar2(rt, p + 100.0 - dt), polar2(rr, p + 100.0 - dr),
                    polar2(rr, p + 90.0 + dr), polar2(rt, p + 90.0 + dt), polar2(rt, p + 90.0 - dt), polar2(rr, p + 90.0 - dr),
                    polar2(rr, p + 80.0 + dr), polar2(rt, p + 80.0 + dt), polar2(rt, p + 80.0 - dt), polar2(rr, p + 80.0 - dr),
                    polar2(rr, p + 70.0 + dr), polar2(rt, p + 70.0 + dt), polar2(rt, p + 70.0 - dt), polar2(rr, p + 70.0 - dr),
                    polar2(rr, p + 60.0 + dr), polar2(rt, p + 60.0 + dt), polar2(rt, p + 60.0 - dt), polar2(rr, p + 60.0 - dr),
                    polar2(rr, p + 50.0 + dr), polar2(rt, p + 50.0 + dt), polar2(rt, p + 50.0 - dt), polar2(rr, p + 50.0 - dr),
                    polar2(rr, p + 40.0 + dr), polar2(rt, p + 40.0 + dt), polar2(rt, p + 40.0 - dt), polar2(rr, p + 40.0 - dr),
                    polar2(rr, p + 30.0 + dr), polar2(rt, p + 30.0 + dt), polar2(rt, p + 30.0 - dt), polar2(rr, p + 30.0 - dr),
                    polar2(rr, p + 20.0 + dr), polar2(rt, p + 20.0 + dt), polar2(rt, p + 20.0 - dt), polar2(rr, p + 20.0 - dr),
                    polar2(rr, p + 10.0 + dr), polar2(rt, p + 10.0 + dt), polar2(rt, p + 10.0 - dt), polar2(rr, p + 10.0 - dr),
                    polar2(rr, p + 0.0 + dr), polar2(rt, p + 0.0 + dt), polar2(rt, p + 0.0 - dt), polar2(rr, p + 0.0 - dr),
                ])
                .extrude_symmetric(h.mm()),
        )
        .material(mat)
}

pub fn cam_ring_gear() -> Part {
    // Unified 36-tooth internal brass ring gear (OD 28.4, m = 1.40 mm, pitch r = 25.20,
    // inner tip r = 24.25, outer root r = 26.45, phase = -85 deg -> space at -90 deg).
    internal_gear_36_impl(
        "cam_ring_gear",
        28.4,
        28.4 * 0.7071067811865476,
        24.25,
        26.45,
        1.35,
        1.80,
        -85.0,
        2.9,
        Material::PolishedBrass,
    )
}

pub fn cam_ring_web() -> Part {
    tube_part("cam_ring_web", 28.4, 15.0, 0.7, Material::ChromeSteel)
}

pub fn cam_lobe_exhaust() -> Part {
    cam_lobe_track("cam_lobe_exhaust", 40.61548432, 21.0, 18.0, 15.0, 2.6, Material::CastIron)
}

pub fn cam_track_spacer() -> Part {
    tube_part("cam_track_spacer", 19.6, 15.0, 0.8, Material::ChromeSteel)
}

pub fn cam_lobe_intake() -> Part {
    cam_lobe_track("cam_lobe_intake", 19.38451568, 18.0, 21.0, 15.0, 2.4, Material::CastIron)
}

pub fn tappet_roller() -> Part {
    cyl_part("tappet_roller", 1.8, 2.0, Material::PolishedBrass)
}

pub fn tappet_foot() -> Part {
    box_part("tappet_foot", 1.8, 1.2, 1.4, Material::KnurledSteel)
}

pub fn tappet_stem() -> Part {
    cyl_part("tappet_stem", 1.85, 12.0, Material::ChromeSteel)
}

pub fn ignition_mount_ring() -> Part {
    tube_part("ignition_mount_ring", 30.0, 28.580357, 1.0, Material::AnodizedBlack)
}

pub fn ignition_ring() -> Part {
    Part::new("ignition_ring")
        .torus("ir", 28.750401.mm(), 1.5.mm())
        .material(Material::AnodizedBlack)
}

pub fn ignition_boot() -> Part {
    cyl_part("ignition_boot", 2.1, 4.6, Material::RubberGrip)
}

pub fn ignition_ferrule() -> Part {
    cyl_part("ignition_ferrule", 1.65, 1.4, Material::PolishedBrass)
}

pub fn spark_plug_boot() -> Part {
    // 90-degree molded rubber aviation spark plug boot seated flush on spark_plug_tip (y = 119.4)
    // with a flat +Z cable entry socket at (0.0, 121.1, 9.5) in cylinder coordinates.
    Part::build("spark_plug_boot", |p| {
        let cap = p.cylinder("cap", 2.2.mm(), 3.4.mm());
        let elbow_raw = p.cylinder("elbow_raw", 1.7.mm(), 3.0.mm());
        let elbow = p.place_feature(
            "elbow",
            elbow_raw,
            Placement::at_y(-1.5.mm()).tilted(90.0.deg()),
        );
        let body = p.union("body", cap, elbow);
        p.material(body, Material::RubberGrip);
    })
}

pub fn ignition_wire_swept() -> Part {
    // Insulated high-tension ignition cable routed cleanly from the distributor ferrule
    // (0.0, 36.250401, 36.0) up the front center between pushrod tubes into the 90-degree
    // spark plug boot socket (0.0, 121.1, 9.5).
    Part::new("ignition_wire_swept")
        .sweep(
            "lead",
            Profile::circle(1.25.mm()),
            SweepCurve::nurbs(
                2,
                vec![
                    [0.0, 36.250401, 36.0],
                    [0.0, 45.0, 36.0],
                    [0.0, 74.0, 34.0],
                    [0.0, 108.0, 33.0],
                    [0.0, 121.1, 26.0],
                    [0.0, 121.1, 15.0],
                    [0.0, 121.1, 9.5],
                ],
            ),
        )
        .material(Material::RubberGrip)
}

// --- Pistons, Rings & Wrist Pins ---

pub fn piston_skirt() -> Part {
    tube_part("piston_skirt", 13.4, 10.4, 13.0, Material::BrushedAluminum)
}

pub fn piston_crown() -> Part {
    cyl_part("piston_crown", 13.4, 3.6, Material::BrushedAluminum)
}

pub fn piston_ring() -> Part {
    tube_part("piston_ring", 14.3, 13.4, 1.0, Material::CastIron)
}

pub fn wrist_pin() -> Part {
    tube_part("wrist_pin", 3.4, 1.8, 18.057058, Material::ChromeSteel)
}

pub fn wrist_circlip() -> Part {
    tube_part("wrist_circlip", 3.4, 2.4, 0.8, Material::Copper)
}

// --- Finned Cylinders, Hollowed Heads, Valvetrain, Intake & Exhaust ---

pub fn cyl_crankcase_pad() -> Part {
    box_part("cyl_crankcase_pad", 3.4, 10.0, 3.0, Material::BrushedAluminum)
}

pub fn cyl_base_flange() -> Part {
    tube_part("cyl_base_flange", 22.5, 14.3, 2.6, Material::CastIron)
}

pub fn cyl_barrel() -> Part {
    tube_part("cyl_barrel", 17.4, 14.3, 44.0, Material::KnurledSteel)
}

pub fn cyl_fin_sm() -> Part {
    tube_part("cyl_fin_sm", 22.0, 17.4, 1.6, Material::BrushedAluminum)
}

pub fn cyl_fin_md() -> Part {
    tube_part("cyl_fin_md", 24.0, 17.4, 1.6, Material::BrushedAluminum)
}

pub fn cyl_fin_lg() -> Part {
    tube_part("cyl_fin_lg", 26.0, 17.4, 1.6, Material::BrushedAluminum)
}

pub fn base_flange_bolt() -> Part {
    cyl_part("base_flange_bolt", 1.8, 1.8, Material::ChromeSteel)
}

pub fn cyl_stud_nut() -> Part {
    cyl_part("cyl_stud_nut", 2.2, 2.2, Material::ChromeSteel)
}

pub fn cyl_head_dome() -> Part {
    Part::build("cyl_head_dome", |p| {
        let outer = p.revolve("outer", 0.0.mm(), 22.5.mm(), 17.5.mm(), 14.0.mm());
        // Integral cast aluminum intake (+X) and exhaust (-X) port bosses extending from the
        // head wall out to z = -26.1 mm (local y = +26.1 mm under tilted(-90°)).
        let boss_raw = p.cylinder("boss_raw", 5.0.mm(), 15.4.mm());
        let in_boss = p.place_feature(
            "in_boss",
            boss_raw,
            Placement::at(10.5.mm(), 18.8.mm(), 7.0.mm()).tilted(90.0.deg()),
        );
        let ex_boss = p.place_feature(
            "ex_boss",
            boss_raw,
            Placement::at(-10.5.mm(), 18.8.mm(), 7.0.mm()).tilted(90.0.deg()),
        );
        let u1 = p.union("u1", outer, in_boss);
        let u2 = p.union("u2", u1, ex_boss);
        let chamber_raw = p.revolve("chamber_raw", 0.0.mm(), 15.2.mm(), 13.5.mm(), 11.5.mm());
        let chamber = p.place_feature("chamber", chamber_raw, Placement::at_z(-0.5.mm()));
        let h1 = p.subtract("h1", u2, chamber);
        // Bore true hollow intake (r=2.8) and exhaust (r=3.0) passages into the combustion chamber.
        let in_bore_raw = p.cylinder("in_bore_raw", 2.8.mm(), 20.0.mm());
        let in_bore = p.place_feature(
            "in_bore",
            in_bore_raw,
            Placement::at(10.5.mm(), 18.0.mm(), 7.0.mm()).tilted(90.0.deg()),
        );
        let ex_bore_raw = p.cylinder("ex_bore_raw", 3.0.mm(), 20.0.mm());
        let ex_bore = p.place_feature(
            "ex_bore",
            ex_bore_raw,
            Placement::at(-10.5.mm(), 18.0.mm(), 7.0.mm()).tilted(90.0.deg()),
        );
        let h2 = p.subtract("h2", h1, in_bore);
        let h3 = p.subtract("h3", h2, ex_bore);
        // Drill intake (+X) and exhaust (-X) valve guide bores through the head roof into the chamber.
        let in_vg_raw = p.cylinder("in_vg_raw", 1.2.mm(), 6.0.mm());
        let in_vg = p.place_feature("in_vg", in_vg_raw, Placement::at(10.5.mm(), 1.5.mm(), 12.5.mm()));
        let ex_vg_raw = p.cylinder("ex_vg_raw", 1.2.mm(), 6.0.mm());
        let ex_vg = p.place_feature("ex_vg", ex_vg_raw, Placement::at(-10.5.mm(), 1.5.mm(), 12.5.mm()));
        let h4 = p.subtract("h4", h3, in_vg);
        let hd = p.subtract("hd", h4, ex_vg);
        p.material(hd, Material::BrushedAluminum);
    })
}

pub fn head_fin_lo() -> Part {
    tube_part("head_fin_lo", 26.4, 22.411, 1.5, Material::BrushedAluminum)
}

pub fn head_fin_hi() -> Part {
    tube_part("head_fin_hi", 26.4, 18.125, 1.5, Material::BrushedAluminum)
}

pub fn rocker_box() -> Part {
    Part::build("rocker_box", |p| {
        let od = p.box_("od", 18.0.mm(), 11.2.mm(), 5.45.mm(), 5.45.mm());
        let id = p.box_("id", 14.4.mm(), 7.6.mm(), 7.0.mm(), 7.0.mm());
        let shell = p.subtract("shell", od, id);
        let slot_raw = p.box_("slot_raw", 3.0.mm(), 3.6.mm(), 2.0.mm(), 2.0.mm());
        let slot = p.place_feature("slot", slot_raw, Placement::at(-8.1.mm(), 0.0.mm(), 4.2.mm()));
        let rb = p.subtract("rb", shell, slot);
        p.material(rb, Material::BrushedAluminum);
    })
}

pub fn rocker_cover() -> Part {
    box_part("rocker_cover", 18.2, 11.4, 1.2, Material::AnodizedBlack)
}

pub fn rocker_bolt() -> Part {
    cyl_part("rocker_bolt", 1.3, 1.4, Material::ChromeSteel)
}

pub fn rocker_arm() -> Part {
    Part::build("rocker_arm", |p| {
        let arm = p.box_("arm", 2.6.mm(), 1.7.mm(), 15.8.mm(), 15.8.mm());
        let hub_raw = p.cylinder("hub_raw", 1.25.mm(), 2.6.mm());
        let hub = p.place_feature("hub", hub_raw, Placement::origin().rolled(90.0.deg()));
        let joined = p.union("joined", arm, hub);
        let bore_raw = p.cylinder("bore_raw", 0.65.mm(), 4.0.mm());
        let bore = p.place_feature("bore", bore_raw, Placement::origin().rolled(90.0.deg()));
        let body = p.subtract("body", joined, bore);
        p.material(body, Material::PolishedBrass);
    })
}

pub fn rocker_pedestal() -> Part {
    Part::build("rocker_pedestal", |p| {
        let blk = p.box_("blk", 1.3.mm(), 2.2.mm(), 1.1.mm(), 1.1.mm());
        let bore_raw = p.cylinder("bore_raw", 0.65.mm(), 3.0.mm());
        let bore = p.place_feature("bore", bore_raw, Placement::at_y(0.2.mm()).rolled(90.0.deg()));
        let body = p.subtract("body", blk, bore);
        p.material(body, Material::BrushedAluminum);
    })
}

pub fn rocker_pivot_pin() -> Part {
    cyl_part("rocker_pivot_pin", 0.65, 5.4, Material::ChromeSteel)
}

pub fn valve_stem() -> Part {
    cyl_part("valve_stem", 1.2, 10.2, Material::ChromeSteel)
}

pub fn valve_head() -> Part {
    cyl_part("valve_head", 2.7, 1.2, Material::ChromeSteel)
}

pub fn valve_retainer() -> Part {
    cyl_part("valve_retainer", 2.8, 1.0, Material::PolishedBrass)
}

pub fn valve_spring_coil() -> Part {
    tube_part("valve_spring_coil", 2.8, 1.7, 0.8, Material::KnurledSteel)
}

pub fn tappet_boss() -> Part {
    tube_part("tappet_boss", 3.4, 1.85, 4.4, Material::PolishedBrass)
}

pub fn pushrod_head_socket() -> Part {
    cyl_part("pushrod_head_socket", 3.4, 4.4, Material::PolishedBrass)
}

pub fn rocker_pushrod_bridge() -> Part {
    box_part("rocker_pushrod_bridge", 14.1, 6.2, 3.0, Material::BrushedAluminum)
}

pub fn pushrod_tube() -> Part {
    tube_part("pushrod_tube", 2.2, 1.55, 71.431, Material::ChromeSteel)
}

pub fn pushrod_inner() -> Part {
    cyl_part("pushrod_inner", 1.1, 71.184465, Material::KnurledSteel)
}

pub fn spark_plug_hex() -> Part {
    cyl_part("spark_plug_hex", 3.0, 4.4, Material::ChromeSteel)
}

pub fn spark_plug_ceramic() -> Part {
    cyl_part("spark_plug_ceramic", 2.2, 7.4, Material::MatteAbs)
}

pub fn spark_plug_tip() -> Part {
    cyl_part("spark_plug_tip", 1.2, 2.4, Material::PolishedBrass)
}

pub fn intake_runner_swept() -> Part {
    Part::new("intake_runner_swept")
        .sweep(
            "runner",
            Profile::annulus(3.8.mm(), 2.8.mm()),
            SweepCurve::nurbs(
                2,
                vec![
                    [6.0, 32.955695, -32.6],
                    [6.0, 48.0, -32.6],
                    [9.5, 82.0, -33.5],
                    [10.5, 98.2, -33.5],
                    [10.5, 98.2, -27.9],
                ],
            ),
        )
        .material(Material::BrushedAluminum)
}

pub fn intake_port_flange() -> Part {
    tube_part("intake_port_flange", 6.8, 2.8, 1.4, Material::BrushedAluminum)
}

pub fn exhaust_header_swept() -> Part {
    Part::new("exhaust_header_swept")
        .sweep(
            "header",
            Profile::annulus(4.0.mm(), 3.0.mm()),
            SweepCurve::nurbs(
                2,
                vec![
                    [-10.5, 98.2, -27.9],
                    [-10.5, 98.2, -36.0],
                    [-11.555016, 91.271452, -44.0],
                    [-10.801441, 85.319065, -44.0],
                ],
            ),
        )
        .material(Material::Copper)
}

pub fn exhaust_port_flange() -> Part {
    tube_part("exhaust_port_flange", 7.0, 3.0, 1.4, Material::PolishedBrass)
}

fn collector_arc_part(name: &str, start_deg: f64, span_deg: f64) -> Part {
    Part::new(name)
        .sweep(
            "tube",
            Profile::annulus(5.6.mm(), 4.2.mm()),
            SweepCurve::arc_xy(
                [0.0, 0.0, 0.0],
                78.0,
                start_deg.to_radians(),
                span_deg.to_radians(),
            ),
        )
        .material(Material::Copper)
}

pub fn exhaust_collector_arc_long() -> Part {
    // 72.0° sector between adjacent header tees, trimmed 2.6° inside each brass tee sleeve
    // so the open copper ends seat cleanly inside the sleeve without blocking the 3.0 mm radial port.
    collector_arc_part("exhaust_collector_arc_long", 2.6, 66.8)
}

pub fn exhaust_collector_arc_outlet_left() -> Part {
    // Sector from header 3 (241.2153°) to the bottom outlet tee (270.0°), leaving both tee bores open.
    collector_arc_part("exhaust_collector_arc_outlet_left", 241.2153 + 2.6, 28.7847 - 2.6 - 3.6)
}

pub fn exhaust_collector_arc_outlet_right() -> Part {
    // Sector from the bottom outlet tee (270.0°) to header 2 (313.2153°), leaving both tee bores open.
    collector_arc_part("exhaust_collector_arc_outlet_right", 270.0 + 3.6, 43.2153 - 3.6 - 2.6)
}

pub fn exhaust_outlet_tee() -> Part {
    // Machined brass saddle outlet tee seated on the collector ring at (0, -78, -44),
    // presenting a full-360° flat angled socket face along 35.4378° at distance 8.0 mm for the tailpipe,
    // with both the 4.0 mm outlet passage and 5.885 mm sleeve bore drilled cleanly through.
    Part::build("exhaust_outlet_tee", |p| {
        let sleeve_raw = p.cylinder("sleeve_raw", 7.1.mm(), 13.0.mm());
        let sleeve = p.place_feature("sleeve", sleeve_raw, Placement::origin().rolled(90.0.deg()));
        let boss_raw = p.cylinder("boss_raw", 5.4.mm(), 3.0.mm());
        let boss = p.place_feature(
            "boss",
            boss_raw,
            Placement::at(0.0.mm(), -3.768823.mm(), -5.295842.mm())
                .tilted(35.4378.deg())
                .rolled(180.0.deg()),
        );
        let raw = p.union("raw", sleeve, boss);
        let branch_bore_raw = p.cylinder("branch_bore_raw", 4.0.mm(), 10.0.mm());
        let branch_bore = p.place_feature(
            "branch_bore",
            branch_bore_raw,
            Placement::at(0.0.mm(), -2.899095.mm(), -4.073725.mm())
                .tilted(35.4378.deg())
                .rolled(180.0.deg()),
        );
        let with_branch = p.subtract("with_branch", raw, branch_bore);
        let sleeve_bore_raw = p.cylinder("sleeve_bore_raw", 5.885.mm(), 15.0.mm());
        let sleeve_bore =
            p.place_feature("sleeve_bore", sleeve_bore_raw, Placement::origin().rolled(90.0.deg()));
        let body = p.subtract("body", with_branch, sleeve_bore);
        p.material(body, Material::PolishedBrass);
    })
}

pub fn exhaust_tailpipe() -> Part {
    tube_part("exhaust_tailpipe", 5.2, 4.0, 19.6, Material::Copper)
}

pub fn exhaust_header_tee() -> Part {
    // Machined brass saddle tee collar seated around the collector ring at each header junction,
    // sleeve along local X (tangent to torus) and hollow radial socket boss along local +Y to r = 86.0 mm,
    // with both the 3.0 mm radial header passage and 5.80 mm sleeve bore drilled cleanly through.
    Part::build("exhaust_header_tee", |p| {
        let sleeve_raw = p.cylinder("sleeve_raw", 7.1.mm(), 11.0.mm());
        let sleeve = p.place_feature("sleeve", sleeve_raw, Placement::origin().rolled(90.0.deg()));
        let boss_raw = p.cylinder("boss_raw", 4.6.mm(), 2.4.mm());
        let boss = p.place_feature(
            "boss",
            boss_raw,
            Placement::at(0.0.mm(), 6.8.mm(), 0.0.mm()).tilted(-90.0.deg()),
        );
        let raw = p.union("raw", sleeve, boss);
        let branch_bore_raw = p.cylinder("branch_bore_raw", 3.0.mm(), 10.0.mm());
        let branch_bore = p.place_feature(
            "branch_bore",
            branch_bore_raw,
            Placement::at(0.0.mm(), 5.0.mm(), 0.0.mm()).tilted(-90.0.deg()),
        );
        let with_branch = p.subtract("with_branch", raw, branch_bore);
        let sleeve_bore_raw = p.cylinder("sleeve_bore_raw", 5.80.mm(), 13.0.mm());
        let sleeve_bore =
            p.place_feature("sleeve_bore", sleeve_bore_raw, Placement::origin().rolled(90.0.deg()));
        let body = p.subtract("body", with_branch, sleeve_bore);
        p.material(body, Material::PolishedBrass);
    })
}

pub fn exhaust_ring_clamp() -> Part {
    tube_part("exhaust_ring_clamp", 7.1, 5.6305, 4.2, Material::PolishedBrass)
}

pub fn exhaust_tail_tip() -> Part {
    tube_part("exhaust_tail_tip", 6.4, 4.0, 4.0, Material::PolishedBrass)
}

// --- Rigid Mechanical Sub-Assemblies ---

fn crankshaft_unit() -> Assembly {
    Assembly::build("crankshaft_unit", |u| {
        u.place(prop_shaft, Placement::at_z(35.0.mm()));
        u.place(prop_thrust_collar, Placement::at_z(52.3.mm()));
        u.place(prop_hub_flange, Placement::at_z(56.5.mm()));
        u.place(prop_spinner, Placement::at_z(59.4.mm()));
        u.place(crank_rear_journal, Placement::at_z(-14.0.mm()));
        u.place(crank_web, Placement::at_z(8.2.mm()));
        u.place(crank_web, Placement::at_z(-8.2.mm()));
        u.place(crankpin, Placement::at_y(CRANK_THROW.mm()));
        u.place(cam_drive_pinion, Placement::at_z(20.2.mm()));
        u.pattern_circular(spinner_bolt, Placement::at(16.5.mm(), 0.0.mm(), 52.7.mm()), Axis::Z, 6);
        u.anchor("main_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        u.anchor("crankpin", [0.0.mm(), CRANK_THROW.mm(), 0.0.mm()], Axis::Z);
    })
}

fn cam_idler_unit() -> Assembly {
    Assembly::build("cam_idler_unit", |u| {
        u.place(cam_idler_gear, Placement::at_z(20.2.mm()));
        u.place(cam_idler_spacer, Placement::at_z(21.75.mm()));
        u.place(cam_idler_pinion, Placement::at_z(23.1.mm()));
        u.anchor("idler_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    })
}

fn cam_ring_unit() -> Assembly {
    Assembly::build("cam_ring_unit", |u| {
        u.place(cam_ring_web, Placement::at_z(25.15.mm()));
        u.place(cam_ring_gear, Placement::at_z(23.35.mm()));
        u.place(cam_lobe_exhaust, Placement::at_z(26.8.mm()));
        u.place(cam_track_spacer, Placement::at_z(28.5.mm()));
        u.place(cam_lobe_intake, Placement::at_z(30.1.mm()));
        u.anchor("cam_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    })
}

fn tappet_pushrod_unit(name: &str, track_dz: f64, foot_z: f64) -> Assembly {
    Assembly::build(name, |u| {
        u.place(tappet_stem, Placement::at(0.0.mm(), 29.5.mm(), 28.5.mm()).tilted(-90.0.deg()));
        u.place(tappet_foot, Placement::at(0.0.mm(), 22.9.mm(), foot_z.mm()));
        u.place(tappet_roller, Placement::at(0.0.mm(), 20.5.mm(), (28.5 + track_dz).mm()));
        u.place(pushrod_inner, Placement::at(0.0.mm(), 71.0922325.mm(), 28.5.mm()).tilted(-90.0.deg()));
        u.anchor("slide", [0.0.mm(), 72.684465.mm(), 28.5.mm()], Axis::Y);
    })
}

fn master_rod_unit() -> Assembly {
    Assembly::build("master_rod_unit", |u| {
        u.add(master_rod_hub);
        u.place(master_rod_flange, Placement::at_z(3.25.mm()));
        u.place(master_rod_flange, Placement::at_z(-3.25.mm()));
        u.add(master_rod_bushing);
        u.place(master_rod_shank, Placement::at_y(35.4.mm()));
        u.place(rod_small_end, Placement::at_y(MASTER_ROD_LEN.mm()));
        for i in 1..5 {
            let ka = (90.0 - 72.0 * (i as f64)).deg();
            u.place(knuckle_pin, Placement::polar(KNUCKLE_RADIUS.mm(), ka, 0.0.mm()));
            u.place(knuckle_bushing, Placement::polar(KNUCKLE_RADIUS.mm(), ka, 0.0.mm()));
            u.anchor(
                format!("knuckle_{i}"),
                [(KNUCKLE_RADIUS * ka.cos()).mm(), (KNUCKLE_RADIUS * ka.sin()).mm(), 0.0.mm()],
                Axis::Z,
            );
        }
        u.anchor("big_end", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        u.anchor("small_end", [0.0.mm(), MASTER_ROD_LEN.mm(), 0.0.mm()], Axis::Z);
    })
}

fn link_rod_unit() -> Assembly {
    Assembly::build("link_rod_unit", |u| {
        u.add(link_rod_big_end);
        u.place(link_rod_shank, Placement::at_y(22.5.mm()));
        u.place(rod_small_end, Placement::at_y(LINK_ROD_LEN.mm()));
        u.anchor("big_end", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        u.anchor("small_end", [0.0.mm(), LINK_ROD_LEN.mm(), 0.0.mm()], Axis::Z);
    })
}

fn piston_unit() -> Assembly {
    Assembly::build("piston_unit", |u| {
        u.add(wrist_pin);
        u.place(piston_skirt, Placement::origin().tilted(-90.0.deg()));
        u.place(piston_crown, Placement::at_y(8.3.mm()).tilted(-90.0.deg()));
        for k in 0..3 {
            u.place(piston_ring, Placement::at_y((6.2 + 1.4 * (k as f64)).mm()).tilted(-90.0.deg()));
        }
        u.place(wrist_circlip, Placement::at_z(-9.428529.mm()));
        u.place(wrist_circlip, Placement::at_z(9.428529.mm()));
        u.anchor("wrist_pin", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        u.anchor("bore_slide", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Y);
    })
}

fn valve_unit() -> Assembly {
    Assembly::build("valve_unit", |u| {
        u.place(valve_stem, Placement::at_z(-2.3.mm()));
        u.place(valve_head, Placement::at_z(-8.0.mm()));
        u.place(valve_retainer, Placement::at_z(3.3.mm()));
        u.anchor("guide", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::NegZ);
    })
}

fn bore_orient(y: f64) -> Placement {
    Placement::at_y(y.mm()).tilted(-90.0.deg()).rolled(90.0.deg())
}

fn cylinder_unit() -> Assembly {
    Assembly::build("cylinder_unit", |u| {
        for sz in [-16.0, 16.0] {
            u.place(
                cyl_crankcase_pad,
                Placement::at(0.0.mm(), 41.6.mm(), sz.mm()).tilted(-90.0.deg()).rolled(90.0.deg()),
            );
        }
        u.place(cyl_base_flange, bore_orient(45.9));
        u.place(cyl_barrel, bore_orient(69.2));
        for k in 0..3 {
            u.place(cyl_fin_sm, bore_orient(50.5 + 4.5 * (k as f64)));
        }
        for k in 0..3 {
            u.place(cyl_fin_md, bore_orient(64.0 + 4.5 * (k as f64)));
        }
        for k in 0..3 {
            u.place(cyl_fin_lg, bore_orient(77.5 + 4.5 * (k as f64)));
        }
        for sx in [1.0, -1.0] {
            for sz in [-1.0, 1.0] {
                u.place(
                    base_flange_bolt,
                    Placement::at((14.5 * sx).mm(), 48.1.mm(), (14.5 * sz).mm()).tilted(-90.0.deg()),
                );
            }
            for bz in [-12.0, 13.5] {
                u.place(
                    cyl_stud_nut,
                    Placement::at((3.5 * sx).mm(), 106.3.mm(), bz.mm()).tilted(-90.0.deg()),
                );
            }
        }
        u.place(cyl_head_dome, Placement::at_y(91.2.mm()).tilted(-90.0.deg()));
        u.place(head_fin_lo, bore_orient(92.2));
        u.place(head_fin_hi, bore_orient(104.2));

        // Dual overhead rocker boxes, valve springs & pushrod tubes (intake +X, exhaust -X)
        for side in [1.0, -1.0] {
            let x = 10.5 * side;
            u.place(rocker_box, Placement::at(x.mm(), 110.65.mm(), 2.0.mm()).tilted(-90.0.deg()).rolled(90.0.deg()));
            u.place(rocker_cover, Placement::at(x.mm(), 117.3.mm(), 2.0.mm()).tilted(-90.0.deg()).rolled(90.0.deg()));
            for bz in [-4.8, 8.8] {
                u.place(rocker_bolt, Placement::at(x.mm(), 119.2.mm(), bz.mm()).tilted(-90.0.deg()).rolled(90.0.deg()));
            }
            for k in 0..3 {
                u.place(
                    valve_spring_coil,
                    Placement::at(x.mm(), (105.6 + 0.8 * (k as f64)).mm(), -1.5.mm())
                        .tilted(-90.0.deg())
                        .rolled(90.0.deg()),
                );
            }
            u.place(tappet_boss, Placement::at(x.mm(), 34.768929.mm(), 28.5.mm()).tilted(-90.0.deg()));
            u.place(pushrod_tube, Placement::at(x.mm(), 72.6844645.mm(), 28.5.mm()).tilted(-90.0.deg()));
            u.place(pushrod_head_socket, Placement::at(x.mm(), 110.6.mm(), 28.5.mm()).tilted(-90.0.deg()));
            u.place(rocker_pushrod_bridge, Placement::at(x.mm(), 110.6.mm(), 18.05.mm()).tilted(-90.0.deg()).rolled(90.0.deg()));
            u.place(rocker_pedestal, Placement::at((x - 2.05).mm(), 114.7.mm(), 13.5.mm()));
            u.place(rocker_pedestal, Placement::at((x + 2.05).mm(), 114.7.mm(), 13.5.mm()));
            u.place(rocker_pivot_pin, Placement::at(x.mm(), 114.9.mm(), 13.5.mm()).rolled(90.0.deg()));
        }

        // Seated spark plug, 90-degree boot, ignition ferrule & routed wire, intake & exhaust
        u.place(spark_plug_hex, Placement::at(0.0.mm(), 107.4.mm(), 6.5.mm()).tilted(-90.0.deg()));
        u.place(spark_plug_ceramic, Placement::at(0.0.mm(), 113.3.mm(), 6.5.mm()).tilted(-90.0.deg()));
        u.place(spark_plug_tip, Placement::at(0.0.mm(), 118.2.mm(), 6.5.mm()).tilted(-90.0.deg()));
        u.place(spark_plug_boot, Placement::at(0.0.mm(), 121.1.mm(), 6.5.mm()).tilted(-90.0.deg()));
        u.place(ignition_boot, Placement::at(0.0.mm(), 32.550401.mm(), 36.0.mm()).tilted(-90.0.deg()));
        u.place(ignition_ferrule, Placement::at(0.0.mm(), 35.550401.mm(), 36.0.mm()).tilted(-90.0.deg()));
        u.add(ignition_wire_swept);
        u.add(intake_runner_swept);
        u.place(intake_port_flange, Placement::at(10.5.mm(), 98.2.mm(), -27.2.mm()));
        u.add(exhaust_header_swept);
        u.place(exhaust_port_flange, Placement::at(-10.5.mm(), 98.2.mm(), -27.2.mm()));

        // Mechanical anchors for piston bore sliding and intake/exhaust valve, rocker & pushrod guides
        u.anchor("bore_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Y);
        u.anchor("in_valve", [10.5.mm(), 109.6.mm(), -1.5.mm()], Axis::NegY);
        u.anchor("ex_valve", [-10.5.mm(), 109.6.mm(), -1.5.mm()], Axis::NegY);
        u.anchor("in_rocker", [10.5.mm(), 114.9.mm(), 13.5.mm()], Axis::X);
        u.anchor("ex_rocker", [-10.5.mm(), 114.9.mm(), 13.5.mm()], Axis::X);
        u.anchor("in_pushrod", [10.5.mm(), 72.684465.mm(), 28.5.mm()], Axis::Y);
        u.anchor("ex_pushrod", [-10.5.mm(), 72.684465.mm(), 28.5.mm()], Axis::Y);
    })
}

// --- Complete 5-Cylinder Radial Engine Assembly ---

pub fn assembly() -> Assembly {
    let cyl_template = cylinder_unit();
    let piston_template = piston_unit();
    let link_template = link_rod_unit();
    let valve_template = valve_unit();
    let in_tappet_template = tappet_pushrod_unit("in_tappet_unit", 1.6, 28.9);
    let ex_tappet_template = tappet_pushrod_unit("ex_tappet_unit", -1.6, 28.1);

    Assembly::build("radial5", |asm| {
        // 1. Grounded crankcase, bearing bulkheads, flange, roller bearings, nose & rear diffuser
        let case = asm.place(crankcase_half, Placement::at_z(11.0.mm())).grounded();
        asm.place(crankcase_half, Placement::at_z(-11.0.mm()));
        asm.pattern_circular(
            crankcase_skirt,
            Placement::at_z(-4.0.mm()).turned(42.0.deg()),
            Axis::Z,
            5,
        );
        asm.place(case_flange, Placement::at_z(5.1.mm()));
        asm.place(case_flange, Placement::at_z(-5.1.mm()));
        asm.pattern_circular(flange_washer, Placement::polar(41.8.mm(), 18.0.deg(), 6.45.mm()), Axis::Z, 10);
        asm.pattern_circular(flange_bolt, Placement::polar(41.8.mm(), 18.0.deg(), 7.6.mm()), Axis::Z, 10);
        asm.pattern_circular(flange_nut, Placement::polar(41.8.mm(), 18.0.deg(), -7.1.mm()), Axis::Z, 10);

        for bz in [14.2, -14.2] {
            asm.place(bearing_bulkhead, Placement::at_z(bz.mm()));
            asm.place(bearing_outer_race, Placement::at_z(bz.mm()));
            asm.place(bearing_inner_race, Placement::at_z(bz.mm()));
            asm.pattern_circular(bearing_roller, Placement::at(14.0.mm(), 0.0.mm(), bz.mm()), Axis::Z, 10);
        }

        asm.place(nose_case_gear_shell, Placement::at_z(18.0.mm()));
        asm.place(nose_case_cam_skirt, Placement::at_z(22.0.mm()));
        asm.pattern_circular(
            nose_case_rib_center,
            Placement::at_z(25.6.mm()).turned(77.0.deg()),
            Axis::Z,
            5,
        );
        asm.pattern_circular(
            nose_case_rib_gap,
            Placement::at_z(25.6.mm()).turned(46.0.deg()),
            Axis::Z,
            5,
        );
        asm.place(nose_case, Placement::at_z(31.5.mm()));
        let cam_hub = asm.place(cam_bearing_hub, Placement::at_z(28.15.mm())).grounded();
        let idler_shaft = asm
            .place(cam_idler_shaft, Placement::at(0.0.mm(), -21.0.mm(), 20.65.mm()))
            .grounded();
        asm.place(nose_retainer, Placement::at_z(47.8.mm()));
        asm.pattern_circular(nose_bolt, Placement::polar(16.5.mm(), 54.0.deg(), 50.6.mm()), Axis::Z, 5);

        asm.place(rear_diffuser, Placement::at_z(-18.0.mm()).tilted(180.0.deg()));
        asm.place(rear_cover_plate, Placement::at_z(-41.6.mm()));
        asm.pattern_circular(
            mount_arm,
            Placement::polar(33.15.mm(), 54.0.deg(), -41.6.mm()).turned(54.0.deg()),
            Axis::Z,
            5,
        );
        asm.pattern_circular(mount_lug, Placement::polar(44.0.mm(), 54.0.deg(), -41.6.mm()), Axis::Z, 5);
        asm.pattern_circular(mount_bushing, Placement::polar(44.0.mm(), 54.0.deg(), -41.6.mm()), Axis::Z, 5);
        asm.pattern_circular(rear_bolt, Placement::at(24.5.mm(), 0.0.mm(), -44.1.mm()), Axis::Z, 8);
        asm.place(carb_body, Placement::at_z(-49.9.mm()));
        asm.place(carb_venturi, Placement::at_z(-56.6.mm()).tilted(180.0.deg()));
        asm.place(throttle_arm, Placement::at(16.0.mm(), 0.0.mm(), -49.9.mm()));
        asm.place(ignition_mount_ring, Placement::at_z(34.0.mm()));
        asm.place(ignition_ring, Placement::at_z(36.0.mm()));
        for start_deg in [25.2153, 97.2153, 169.2153, 313.2153] {
            asm.place(
                exhaust_collector_arc_long,
                Placement::at_z(-44.0.mm()).turned(start_deg.deg()),
            );
        }
        asm.place(exhaust_collector_arc_outlet_left, Placement::at_z(-44.0.mm()));
        asm.place(exhaust_collector_arc_outlet_right, Placement::at_z(-44.0.mm()));
        asm.pattern_circular(
            exhaust_header_tee,
            Placement::polar(78.0.mm(), 97.2153.deg(), -44.0.mm()).turned(7.2153.deg()),
            Axis::Z,
            5,
        );
        asm.pattern_circular(
            exhaust_ring_clamp,
            Placement::at(0.0.mm(), 78.0.mm(), -44.0.mm()).rolled(90.0.deg()),
            Axis::Z,
            5,
        );
        asm.place(
            exhaust_outlet_tee,
            Placement::at(0.0.mm(), -78.0.mm(), -44.0.mm()),
        );
        asm.place(
            exhaust_tailpipe,
            Placement::at(0.0.mm(), -88.320807.mm(), -58.502502.mm())
                .tilted(35.4378.deg())
                .rolled(180.0.deg()),
        );
        asm.place(
            exhaust_tail_tip,
            Placement::at(0.0.mm(), -95.162695.mm(), -68.116546.mm())
                .tilted(35.4378.deg())
                .rolled(180.0.deg()),
        );

        // 2. Driven crankshaft, 1:6 cam reduction train & master connecting rod sub-assemblies
        let crank = asm.place_assembly("crankshaft", crankshaft_unit(), Placement::origin());
        asm.revolute("crank_drive", case.anchor("main_axis"), crank.anchor("main_axis"))
            .driven(crank_deg);

        let cam_idler = asm.place_assembly("cam_idler", cam_idler_unit(), Placement::origin());
        asm.revolute(
            "cam_idler_drive",
            idler_shaft.anchor("idler_axis"),
            cam_idler.anchor("idler_axis"),
        )
        .driven((-crank_deg).deg());

        let cam_ring = asm.place_assembly("cam_ring", cam_ring_unit(), Placement::origin());
        asm.revolute("cam_ring_drive", cam_hub.anchor("cam_axis"), cam_ring.anchor("cam_axis"))
            .driven((-crank_deg / 6.0).deg());

        let master = asm.place_assembly("master_rod", master_rod_unit(), Placement::origin());
        asm.revolute("master_big_end", crank.anchor("crankpin"), master.anchor("big_end")).free();

        // 3. Five radial cylinders, pistons, articulated link rods & live-bound 4-stroke valvetrain
        for i in 0..5 {
            let cyl_turn = -72.0 * (i as f64);
            let cyl = asm
                .place_assembly(format!("cyl_{i}"), &cyl_template, Placement::origin().turned(cyl_turn.deg()))
                .grounded();

            let piston = asm.place_assembly(format!("piston_{i}"), &piston_template, Placement::origin());
            asm.slider(format!("piston_{i}_bore"), cyl.anchor("bore_axis"), piston.anchor("bore_slide")).free();

            if i == 0 {
                asm.revolute("master_small_end", master.anchor("small_end"), piston.anchor("wrist_pin")).free();
            } else {
                let link = asm.place_assembly(format!("link_{i}"), &link_template, Placement::origin());
                asm.revolute(format!("link_{i}_big"), master.anchor(format!("knuckle_{i}")), link.anchor("big_end")).free();
                asm.revolute(format!("link_{i}_small"), link.anchor("small_end"), piston.anchor("wrist_pin")).free();
            }

            // 4-stroke firing order 1-3-5-2-4 intake & exhaust valves, pivoting rockers & pushrods
            let in_phase = 225.0 + (((i * 3) % 5) as f64) * 72.0;
            let ex_phase = in_phase - 90.0;
            let in_lift = valve_lift(in_phase);
            let ex_lift = valve_lift(ex_phase);

            let v_in = asm.place_assembly(format!("valve_in_{i}"), &valve_template, Placement::origin());
            let r_in = asm.add(rocker_arm);
            let pr_in = asm.place_assembly(format!("tappet_in_{i}"), &in_tappet_template, Placement::origin());
            asm.slider(format!("cyl_{i}_in_valve"), cyl.anchor("in_valve"), v_in.anchor("guide")).driven(in_lift);
            asm.revolute(format!("cyl_{i}_in_rocker"), cyl.anchor("in_rocker"), r_in.origin_axis(Axis::X))
                .driven((-(in_lift * 3.82)).deg());
            asm.slider(format!("cyl_{i}_in_pushrod"), cyl.anchor("in_pushrod"), pr_in.anchor("slide")).driven(in_lift);

            let v_ex = asm.place_assembly(format!("valve_ex_{i}"), &valve_template, Placement::origin());
            let r_ex = asm.add(rocker_arm);
            let pr_ex = asm.place_assembly(format!("tappet_ex_{i}"), &ex_tappet_template, Placement::origin());
            asm.slider(format!("cyl_{i}_ex_valve"), cyl.anchor("ex_valve"), v_ex.anchor("guide")).driven(ex_lift);
            asm.revolute(format!("cyl_{i}_ex_rocker"), cyl.anchor("ex_rocker"), r_ex.origin_axis(Axis::X))
                .driven((-(ex_lift * 3.82)).deg());
            asm.slider(format!("cyl_{i}_ex_pushrod"), cyl.anchor("ex_pushrod"), pr_ex.anchor("slide")).driven(ex_lift);
        }
    })
}
