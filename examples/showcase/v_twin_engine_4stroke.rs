//! Cadio Hero Showcase: 236-Part Zero-Clash Working 60-Degree 4-Stroke V-Twin Engine
//!
//! Engineered in Cadio Rust DSL (`cadio-design`) with:
//! - Declarative closed-loop kinematics (`Assembly::build`, rigid sub-assemblies, `revolute`, `slider`)
//! - Reusable `crankshaft_unit`, `camshaft_unit`, `conrod_unit`, `piston_unit`, `valve_unit`,
//!   and `cylinder_bank` sub-assemblies with zero manual initial guesses
//! - Strict zero geometric interference across all 27,730 body pairs:
//!   `cadio eval examples/showcase/v_twin_engine_4stroke.rs --check-motion crank_deg=0..360:4 --strict-interference`
//! - True multi-piece rotating & reciprocating internals: split CNC crankcase, main roller bearings,
//!   counterweighted crank webs, offset crankpin, side-by-side articulating connecting rods with bronze
//!   bushings, 3-ring hollow pistons, 1:2 meshed brass timing gears, camshaft + lobes, pushrods,
//!   anodized-red rocker arms, and 4 poppet valves with springs & retainers.

use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 0.0;

const CRANK_THROW: f64 = 12.0;
const CONROD_LEN: f64 = 44.0;
const BANK_Z: f64 = 5.8;

// --- Shared Geometry & Valvetrain Helpers ---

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

fn filleted_box(name: &str, w: f64, d: f64, half_h: f64, r: f64, mat: Material) -> Part {
    Part::new(name)
        .box_("raw", w.mm(), d.mm(), half_h.mm(), half_h.mm())
        .fillet("body", "raw", edges().vertical().convex(), r.mm())
        .material(mat)
}

fn filleted_box_bore(
    name: &str,
    w: f64,
    d: f64,
    half_h: f64,
    r: f64,
    bore_r: f64,
    mat: Material,
) -> Part {
    Part::new(name)
        .box_("raw", w.mm(), d.mm(), half_h.mm(), half_h.mm())
        .fillet("f", "raw", edges().vertical().convex(), r.mm())
        .cylinder("bore", bore_r.mm(), (half_h * 2.0 + 6.0).mm())
        .cut("body", "f", "bore")
        .material(mat)
}

fn valve_lift(phase_deg: f64) -> f64 {
    1.0 + (0.5 * crank_deg - phase_deg).to_radians().sin()
}

// --- Base, Sump, Crankcase & Main Roller Bearings ---

pub fn mount_pad() -> Part {
    filleted_box("mount_pad", 114.0, 106.0, 2.5, 6.0, Material::RubberGrip)
}

pub fn mount_foot() -> Part {
    filleted_box("mount_foot", 12.0, 12.0, 3.0, 2.0, Material::BrushedAluminum)
}

pub fn oil_sump() -> Part {
    filleted_box_bore("oil_sump", 80.0, 78.0, 4.5, 5.0, 4.5, Material::CastIron)
}

pub fn sump_rib() -> Part {
    box_part("sump_rib", 2.2, 68.0, 1.4, Material::CastIron)
}

pub fn drain_plug() -> Part {
    cyl_part("drain_plug", 4.1, 3.2, Material::PolishedBrass)
}

pub fn sump_gasket() -> Part {
    filleted_box("sump_gasket", 70.0, 72.0, 0.35, 4.0, Material::Copper)
}

pub fn crankcase_half() -> Part {
    Part::new("crankcase_half")
        .datum_plane_frame(
            "case_pl",
            cadio_model::Plane::new(
                cadio_model::Point3::new(0.0, -8.5, 0.0),
                cadio_model::Vector3::new(0.0, 0.0, 1.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .box_on("blk_raw", "crankcase_half/case_pl", 72.0.mm(), 43.0.mm(), 18.5.mm(), 18.5.mm())
        .fillet("blk_f", "blk_raw", edges().vertical().convex(), 6.0.mm())
        .cylinder("chamber_bore", 27.5.mm(), 44.0.mm())
        .cut("case_out", "blk_f", "chamber_bore")
        .material(Material::AnodizedBlack)
        .anchor("main_axis", [0.0.mm(), 0.0.mm(), 18.8.mm()], Axis::Z)
        .anchor("cam_axis", [0.0.mm(), 35.0.mm(), 60.8.mm()], Axis::Z)
}

pub fn bearing_bulkhead() -> Part {
    tube_part("bearing_bulkhead", 27.2, 16.4, 6.0, Material::BrushedAluminum)
}

pub fn bearing_outer_race() -> Part {
    tube_part("bearing_outer_race", 16.0, 13.8, 6.0, Material::ChromeSteel)
}

pub fn bearing_inner_race() -> Part {
    tube_part("bearing_inner_race", 10.8, 8.6, 6.0, Material::ChromeSteel)
}

pub fn bearing_roller() -> Part {
    cyl_part("bearing_roller", 1.35, 5.2, Material::ChromeSteel)
}

// --- Crankshaft, Flywheel, Front Pulley & Connecting Rods ---

pub fn crank_journal() -> Part {
    cyl_part("crank_journal", 8.3, 44.0, Material::ChromeSteel)
}

pub fn crank_web() -> Part {
    Part::new("crank_web")
        .cylinder("disc", 22.5.mm(), 6.2.mm())
        .datum_plane_frame(
            "top_cut_pl",
            cadio_model::Plane::new(
                cadio_model::Point3::new(0.0, 20.0, 0.0),
                cadio_model::Vector3::new(0.0, 1.0, 0.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .box_on("trim_top", "crank_web/top_cut_pl", 50.0.mm(), 12.0.mm(), 2.0.mm(), 2.0.mm())
        .cut("web", "disc", "trim_top")
        .material(Material::KnurledSteel)
}

pub fn crankpin() -> Part {
    tube_part("crankpin", 5.4, 2.2, 23.0, Material::ChromeSteel)
}

pub fn flywheel() -> Part {
    tube_part("flywheel", 33.8, 8.5, 10.0, Material::CastIron)
}

pub fn flywheel_rim() -> Part {
    tube_part("flywheel_rim", 36.2, 34.1, 4.0, Material::PolishedBrass)
}

pub fn front_pulley() -> Part {
    tube_part("front_pulley", 19.5, 8.5, 9.0, Material::PolishedBrass)
}

pub fn pulley_flange() -> Part {
    tube_part("pulley_flange", 21.5, 8.5, 1.6, Material::AnodizedBlack)
}

pub fn pulley_cap() -> Part {
    cyl_part("pulley_cap", 7.2, 4.0, Material::AnodizedRed)
}

pub fn conrod_shank() -> Part {
    Part::new("conrod_shank")
        .datum_plane_frame(
            "shank_pl",
            cadio_model::Plane::new(
                cadio_model::Point3::new(0.0, 24.5, 0.0),
                cadio_model::Vector3::new(0.0, 0.0, 1.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .box_on("beam", "conrod_shank/shank_pl", 6.2.mm(), 26.0.mm(), 2.2.mm(), 2.2.mm())
        .material(Material::BrushedAluminum)
}

pub fn conrod_big_end() -> Part {
    tube_part("conrod_big_end", 10.6, 7.3, 6.6, Material::BrushedAluminum)
}

pub fn conrod_big_bushing() -> Part {
    tube_part("conrod_big_bushing", 7.1, 5.6, 6.4, Material::PolishedBrass)
}

pub fn conrod_small_end() -> Part {
    tube_part("conrod_small_end", 6.4, 4.3, 6.0, Material::BrushedAluminum)
}

pub fn conrod_small_bushing() -> Part {
    tube_part("conrod_small_bushing", 4.15, 3.35, 5.8, Material::PolishedBrass)
}

pub fn conrod_cap_lug() -> Part {
    box_part("conrod_cap_lug", 4.0, 7.0, 2.8, Material::ChromeSteel)
}

// --- Pistons, Rings & Wrist Pins ---

pub fn piston_crown() -> Part {
    cyl_part("piston_crown", 16.8, 8.0, Material::BrushedAluminum)
}

pub fn piston_skirt() -> Part {
    tube_part("piston_skirt", 16.8, 13.0, 10.0, Material::BrushedAluminum)
}

pub fn piston_ring() -> Part {
    tube_part("piston_ring", 17.2, 16.95, 1.0, Material::ChromeSteel)
}

pub fn wrist_pin() -> Part {
    tube_part("wrist_pin", 3.15, 1.6, 20.6, Material::ChromeSteel)
}

pub fn wrist_circlip() -> Part {
    tube_part("wrist_circlip", 3.4, 2.2, 0.8, Material::Copper)
}

// --- Cylinders, Heads, Spark Plugs & Timing Chest ---

pub fn cyl_gasket() -> Part {
    tube_part("cyl_gasket", 24.5, 18.0, 0.7, Material::Copper)
}

pub fn cylinder_liner() -> Part {
    tube_part("cylinder_liner", 20.4, 17.5, 43.0, Material::ChromeSteel)
}

pub fn cooling_fin() -> Part {
    filleted_box_bore("cooling_fin", 50.0, 48.0, 0.9, 8.0, 20.6, Material::BrushedAluminum)
}

pub fn cylinder_head() -> Part {
    filleted_box_bore("cylinder_head", 52.0, 50.0, 7.2, 6.0, 6.2, Material::BrushedAluminum)
}

pub fn valve_cover_gasket() -> Part {
    filleted_box_bore("valve_cover_gasket", 46.0, 44.0, 0.5, 5.0, 6.5, Material::RubberGrip)
}

pub fn valve_cover() -> Part {
    filleted_box_bore("valve_cover", 46.0, 44.0, 3.8, 5.0, 6.5, Material::CarbonFiber)
}

pub fn spark_plug_shell() -> Part {
    cyl_part("spark_plug_shell", 5.2, 10.0, Material::ChromeSteel)
}

pub fn spark_plug_ceramic() -> Part {
    cyl_part("spark_plug_ceramic", 3.8, 12.0, Material::MatteAbs)
}

pub fn spark_plug_terminal() -> Part {
    cyl_part("spark_plug_terminal", 2.0, 4.0, Material::PolishedBrass)
}

pub fn timing_gear_crank() -> Part {
    tube_part("timing_gear_crank", 10.2, 8.5, 5.0, Material::PolishedBrass)
}

pub fn timing_gear_cam() -> Part {
    tube_part("timing_gear_cam", 19.6, 5.2, 5.0, Material::PolishedBrass)
}

pub fn gear_tooth() -> Part {
    box_part("gear_tooth", 2.0, 2.2, 2.4, Material::PolishedBrass)
}

pub fn timing_cover() -> Part {
    Part::new("timing_cover")
        .datum_plane_frame(
            "tc_pl",
            cadio_model::Plane::new(
                cadio_model::Point3::new(0.0, 14.0, 0.0),
                cadio_model::Vector3::new(0.0, 0.0, 1.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .box_on("tc_raw", "timing_cover/tc_pl", 52.0.mm(), 82.0.mm(), 2.2.mm(), 2.2.mm())
        .fillet("tc_f", "tc_raw", edges().vertical().convex(), 12.0.mm())
        .cylinder("tc_bore", 9.0.mm(), 10.0.mm())
        .cut("tc", "tc_f", "tc_bore")
        .material(Material::AnodizedBlack)
}

pub fn camshaft() -> Part {
    cyl_part("camshaft", 4.9, 8.0, Material::ChromeSteel)
}

pub fn cam_lobe() -> Part {
    tube_part("cam_lobe", 7.8, 5.1, 0.7, Material::KnurledSteel)
}

// --- Valvetrain, Intake, Exhaust & Fasteners ---

pub fn pushrod_tube() -> Part {
    tube_part("pushrod_tube", 3.6, 2.6, 40.0, Material::ChromeSteel)
}

pub fn pushrod() -> Part {
    cyl_part("pushrod", 2.0, 42.0, Material::BrushedAluminum)
}

pub fn valve_stem() -> Part {
    cyl_part("valve_stem", 2.1, 9.0, Material::ChromeSteel)
}

pub fn valve_head_disc() -> Part {
    cyl_part("valve_head_disc", 4.8, 2.0, Material::ChromeSteel)
}

pub fn valve_spring_coil() -> Part {
    tube_part("valve_spring_coil", 5.8, 4.2, 1.2, Material::KnurledSteel)
}

pub fn valve_retainer() -> Part {
    tube_part("valve_retainer", 6.0, 2.4, 1.6, Material::PolishedBrass)
}

pub fn rocker_pillar() -> Part {
    box_part("rocker_pillar", 4.8, 4.8, 4.0, Material::ChromeSteel)
}

pub fn rocker_arm() -> Part {
    filleted_box("rocker_arm", 11.5, 4.8, 1.8, 1.2, Material::AnodizedRed)
}

pub fn intake_plenum() -> Part {
    filleted_box("intake_plenum", 22.0, 26.0, 7.0, 4.0, Material::CastIron)
}

pub fn throttle_body() -> Part {
    tube_part("throttle_body", 10.5, 7.8, 12.0, Material::AnodizedBlack)
}

pub fn velocity_stack() -> Part {
    tube_part("velocity_stack", 13.5, 8.2, 9.0, Material::PolishedBrass)
}

pub fn exhaust_flange() -> Part {
    filleted_box_bore("exhaust_flange", 18.0, 14.0, 2.0, 3.0, 5.8, Material::PolishedBrass)
}

pub fn exhaust_pipe() -> Part {
    tube_part("exhaust_pipe", 6.8, 5.4, 22.0, Material::Copper)
}

pub fn muffler_can() -> Part {
    tube_part("muffler_can", 11.5, 6.5, 30.0, Material::CarbonFiber)
}

pub fn muffler_cap() -> Part {
    tube_part("muffler_cap", 11.5, 6.2, 3.5, Material::PolishedBrass)
}

pub fn socket_bolt() -> Part {
    tube_part("socket_bolt", 2.4, 1.1, 3.2, Material::ChromeSteel)
}

pub fn head_stud_nut() -> Part {
    cyl_part("head_stud_nut", 3.4, 4.8, Material::ChromeSteel)
}

// --- Rigid Mechanical Sub-Assemblies ---

fn crankshaft_unit() -> Assembly {
    Assembly::build("crankshaft_unit", |u| {
        u.place(crank_journal, Placement::at_z(-41.5.mm()));
        u.place(crank_journal, Placement::at_z(41.5.mm()));
        u.place(crank_web, Placement::at_z(-15.5.mm()));
        u.place(crank_web, Placement::at_z(15.5.mm()));
        u.place(crankpin, Placement::at_y(CRANK_THROW.mm()));
        u.place(flywheel, Placement::at_z(-48.0.mm()));
        u.place(flywheel_rim, Placement::at_z(-48.0.mm()));
        u.place(pulley_flange, Placement::at_z(54.0.mm()));
        u.place(front_pulley, Placement::at_z(59.5.mm()));
        u.place(pulley_flange, Placement::at_z(65.0.mm()));
        u.place(pulley_cap, Placement::at_z(68.0.mm()));
        u.place(timing_gear_crank, Placement::at_z(44.0.mm()));
        u.pattern_circular(socket_bolt, Placement::at(15.5.mm(), 0.0.mm(), -55.0.mm()), Axis::Z, 6);
        u.pattern_circular(gear_tooth, Placement::at(11.6.mm(), 0.0.mm(), 44.0.mm()), Axis::Z, 8);
        u.anchor("main_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        u.anchor("crankpin_r", [0.0.mm(), CRANK_THROW.mm(), BANK_Z.mm()], Axis::Z);
        u.anchor("crankpin_l", [0.0.mm(), CRANK_THROW.mm(), -BANK_Z.mm()], Axis::Z);
    })
}

fn camshaft_unit() -> Assembly {
    Assembly::build("camshaft_unit", |u| {
        u.add(camshaft);
        u.place(timing_gear_cam, Placement::at_z(2.0.mm()));
        for i in 0..4 {
            u.place(cam_lobe, Placement::at_z((-4.1 + i as f64).mm()));
        }
        u.pattern_circular(gear_tooth, Placement::at(21.0.mm(), 0.0.mm(), 2.0.mm()), Axis::Z, 12);
    })
}

fn conrod_unit() -> Assembly {
    Assembly::build("conrod_unit", |u| {
        u.add(conrod_big_end);
        u.add(conrod_big_bushing);
        u.add(conrod_shank);
        u.place(conrod_small_end, Placement::at_y(CONROD_LEN.mm()));
        u.place(conrod_small_bushing, Placement::at_y(CONROD_LEN.mm()));
        u.place(conrod_cap_lug, Placement::at_x(13.0.mm()));
        u.place(conrod_cap_lug, Placement::at_x(-13.0.mm()));
        u.anchor("big_end", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        u.anchor("small_end", [0.0.mm(), CONROD_LEN.mm(), 0.0.mm()], Axis::Z);
    })
}

fn piston_unit() -> Assembly {
    Assembly::build("piston_unit", |u| {
        u.add(wrist_pin);
        u.place(piston_skirt, Placement::origin().tilted(-90.0.deg()));
        u.place(piston_crown, Placement::at_y(11.4.mm()).tilted(-90.0.deg()));
        for k in 0..3 {
            u.place(piston_ring, Placement::at_y((8.6 + 2.2 * (k as f64)).mm()).tilted(-90.0.deg()));
        }
        u.place(wrist_circlip, Placement::at_z(-11.4.mm()));
        u.place(wrist_circlip, Placement::at_z(11.4.mm()));
        u.anchor("wrist_pin", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        u.anchor("bore_slide", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Y);
    })
}

fn valve_unit() -> Assembly {
    Assembly::build("valve_unit", |u| {
        u.add(valve_stem);
        u.place(valve_head_disc, Placement::at_z(-23.8.mm()));
        u.place(valve_retainer, Placement::at_z(4.6.mm()));
        u.anchor("guide", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::NegZ);
    })
}

fn bore_at(x: f64, y: f64, z: f64, side: f64) -> Placement {
    Placement::at(x.mm(), y.mm(), z.mm())
        .tilted(-90.0.deg())
        .rolled((90.0 * side).deg())
}

fn cylinder_bank(side: f64) -> Assembly {
    Assembly::build("cylinder_bank", |u| {
        u.place(cyl_gasket, bore_at(0.0, 38.4, 0.0, side));
        u.place(cylinder_liner, bore_at(0.0, 60.8, 0.0, side));
        u.place(cyl_gasket, bore_at(0.0, 83.2, 0.0, side));
        for k in 0..8 {
            u.place(cooling_fin, bore_at(0.0, 42.5 + 5.2 * (k as f64), 0.0, side));
        }
        u.place(cylinder_head, bore_at(0.0, 91.5, 0.0, side));
        u.place(valve_cover_gasket, bore_at(0.0, 119.0, 0.0, side));
        u.place(valve_cover, bore_at(0.0, 123.6, 0.0, side));
        u.place(spark_plug_shell, bore_at(0.0, 105.0, 0.0, side));
        u.place(spark_plug_ceramic, bore_at(0.0, 117.5, 0.0, side));
        u.place(spark_plug_terminal, bore_at(0.0, 126.0, 0.0, side));

        for sz in [-1.0, 1.0] {
            for sx in [-1.0, 1.0] {
                u.place(head_stud_nut, bore_at(18.5 * sx, 101.6, 17.5 * sz, side));
                u.place(socket_bolt, bore_at(15.725 * sx, 129.2, 14.875 * sz, side));
            }
        }

        // Static valve springs & rocker pillars for intake (-11.2 * side) and exhaust (+11.2 * side)
        for v_side in [-1.0, 1.0] {
            u.place(rocker_pillar, bore_at(10.08 * v_side * side, 104.5, 11.5, side));
            for k in 0..3 {
                u.place(
                    valve_spring_coil,
                    bore_at(11.2 * v_side * side, 100.2 + 2.4 * (k as f64), 0.0, side),
                );
            }
        }

        // Front-mounted pushrod tube & pushrod (world z = +35.5)
        let pr_z = 35.5 - BANK_Z * side;
        u.place(pushrod_tube, bore_at(-6.0 * side, 61.0, pr_z, side));
        u.place(pushrod, bore_at(-6.0 * side, 61.0, pr_z, side));

        // Outboard exhaust header & carbon muffler
        let ex_roll = (90.0 * side).deg();
        u.place(exhaust_flange, Placement::at_xy((28.5 * side).mm(), 91.5.mm()).rolled(ex_roll));
        u.place(exhaust_pipe, Placement::at_xy((42.0 * side).mm(), 91.5.mm()).rolled(ex_roll));
        u.place(muffler_can, Placement::at_xy((68.5 * side).mm(), 91.5.mm()).rolled(ex_roll));
        u.place(muffler_cap, Placement::at_xy((86.0 * side).mm(), 91.5.mm()).rolled(ex_roll));

        // Mechanical anchors for piston sliding, valve guides, and rocker pivots
        let rocker_axis = if side > 0.0 { Axis::NegZ } else { Axis::Z };
        u.anchor("bore_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Y);
        u.anchor("in_valve", [(-11.2 * side).mm(), 106.2.mm(), 0.0.mm()], Axis::NegY);
        u.anchor("ex_valve", [(11.2 * side).mm(), 106.2.mm(), 0.0.mm()], Axis::NegY);
        u.anchor("in_rocker", [(-10.08 * side).mm(), 114.6.mm(), 4.5.mm()], rocker_axis);
        u.anchor("ex_rocker", [(10.08 * side).mm(), 114.6.mm(), 4.5.mm()], rocker_axis);
    })
}

// --- Complete 60-Degree 4-Stroke V-Twin Engine Assembly (236 instances, 62 parts) ---

pub fn hero_vtwin_engine() -> Assembly {
    let bank_r_tpl = cylinder_bank(1.0);
    let bank_l_tpl = cylinder_bank(-1.0);
    let conrod_tpl = conrod_unit();
    let piston_tpl = piston_unit();
    let valve_tpl = valve_unit();

    Assembly::build("hero_vtwin", |asm| {
        // 1. Grounded base, oil sump, split crankcase, main roller bearings, timing cover & intake
        asm.place(mount_pad, Placement::at_y(-49.5.mm()).tilted(-90.0.deg()));
        asm.place(oil_sump, Placement::at_y(-35.8.mm()).tilted(-90.0.deg()));
        asm.place(drain_plug, Placement::at_y(-42.5.mm()).tilted(-90.0.deg()));
        asm.place(sump_gasket, Placement::at_y(-30.6.mm()).tilted(-90.0.deg()));

        for sz in [-42.5, 42.5] {
            for sx in [-46.5, 46.5] {
                asm.place(mount_foot, Placement::at(sx.mm(), -43.5.mm(), sz.mm()).tilted(-90.0.deg()));
                asm.place(socket_bolt, Placement::at(sx.mm(), -38.5.mm(), sz.mm()).tilted(-90.0.deg()));
            }
        }
        for rx in [-27.0, -18.0, -9.5, 9.5, 18.0, 27.0] {
            asm.place(sump_rib, Placement::at_xy(rx.mm(), -42.2.mm()).tilted(-90.0.deg()));
        }
        for sx in [-37.8, 37.8] {
            for sz in [-28.0, -9.0, 9.0, 28.0] {
                asm.place(socket_bolt, Placement::at(sx.mm(), -29.2.mm(), sz.mm()).tilted(-90.0.deg()));
            }
        }

        let case = asm.place(crankcase_half, Placement::at_z(-18.8.mm())).grounded();
        asm.place(crankcase_half, Placement::at_z(18.8.mm()));
        for bz in [-33.5, 33.5] {
            asm.place(bearing_bulkhead, Placement::at_z(bz.mm()));
            asm.place(bearing_outer_race, Placement::at_z(bz.mm()));
            asm.place(bearing_inner_race, Placement::at_z(bz.mm()));
            asm.pattern_circular(bearing_roller, Placement::at(12.3.mm(), 0.0.mm(), bz.mm()), Axis::Z, 8);
        }
        for cy in [-22.0, 10.0] {
            for cx in [-29.0, 29.0] {
                for cz in [-39.2, 39.2] {
                    asm.place(socket_bolt, Placement::at(cx.mm(), cy.mm(), cz.mm()));
                }
            }
        }

        asm.place(timing_cover, Placement::at_z(49.5.mm()));
        for (bx, by) in [
            (-21.0, -21.0),
            (21.0, -21.0),
            (-22.0, 14.0),
            (22.0, 14.0),
            (-19.0, 46.0),
            (19.0, 46.0),
        ] {
            asm.place(socket_bolt, Placement::at(bx.mm(), by.mm(), 53.4.mm()));
        }

        asm.place(intake_plenum, Placement::at_y(96.0.mm()).tilted(-90.0.deg()));
        asm.place(throttle_body, Placement::at_y(110.5.mm()).tilted(-90.0.deg()));
        asm.place(velocity_stack, Placement::at_y(122.5.mm()).tilted(-90.0.deg()));

        // 2. Driven crankshaft & 1:2 counter-rotating camshaft rigid sub-assemblies
        let crank = asm.place_assembly("crankshaft", crankshaft_unit(), Placement::origin());
        asm.revolute("crank_drive", case.anchor("main_axis"), crank.anchor("main_axis"))
            .driven(crank_deg);

        let cam = asm.place_assembly("camshaft", camshaft_unit(), Placement::origin());
        asm.revolute("cam_drive", case.anchor("cam_axis"), cam.origin())
            .driven(-0.5 * crank_deg);

        // 3. Both 60-degree V-twin cylinder banks, closed-loop slider-cranks & live-bound valvetrains
        let banks = [
            ("right", 1.0, &bank_r_tpl, "crankpin_r", 0.0, 270.0),
            ("left", -1.0, &bank_l_tpl, "crankpin_l", 300.0, 570.0),
        ];
        for (tag, side, tpl, pin_anchor, in_phase, ex_phase) in banks {
            let cyl = asm
                .place_assembly(
                    format!("bank_{tag}"),
                    tpl,
                    Placement::at_z((BANK_Z * side).mm()).turned((-30.0 * side).deg()),
                )
                .grounded();

            let rod = asm.place_assembly(format!("conrod_{tag}"), &conrod_tpl, Placement::origin());
            let piston = asm.place_assembly(format!("piston_{tag}"), &piston_tpl, Placement::origin());

            asm.revolute(format!("rod_{tag}_big"), crank.anchor(pin_anchor), rod.anchor("big_end")).free();
            asm.slider(format!("piston_{tag}_bore"), cyl.anchor("bore_axis"), piston.anchor("bore_slide")).free();
            asm.revolute(format!("rod_{tag}_small"), rod.anchor("small_end"), piston.anchor("wrist_pin")).free();

            // Intake & exhaust poppet valves and oscillating rocker arms
            for (vtag, v_anchor, r_anchor, phase) in [
                ("in", "in_valve", "in_rocker", in_phase),
                ("ex", "ex_valve", "ex_rocker", ex_phase),
            ] {
                let lift = valve_lift(phase);
                let v = asm.place_assembly(format!("{tag}_{vtag}_valve_unit"), &valve_tpl, Placement::origin());
                let ra = asm.add(rocker_arm);

                asm.slider(format!("{tag}_{vtag}_valve"), cyl.anchor(v_anchor), v.anchor("guide"))
                    .driven(lift.mm());
                asm.revolute(format!("{tag}_{vtag}_rocker"), cyl.anchor(r_anchor), ra.origin_axis(Axis::X))
                    .driven(((lift - 1.0) * 3.0).deg());
            }
        }
    })
}
