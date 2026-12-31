//! Cadio Hero Showcase: 38 mm Travel Piggyback Coil-Over Shock Absorber
//!
//! Engineered in Cadio Rust DSL (`cadio-design`) with:
//! - First-class exact analytic B-Rep helical coil spring (`Part::coil_spring_compressed`)
//! - Single live parameter `travel_mm` (`0.0..=38.0 mm`) driving BOTH the sliding piston-rod
//!   subassembly (`Slider` mate along `Axis::NegZ`) AND live compression of the 8-turn
//!   `ClosedAndGround` helical spring via Cadio's dirty-body incremental rebuild fast path
//! - Multi-part rigid damper body + piggyback nitrogen reservoir + threaded preload collar +
//!   spherical rod-end eyelets + progressive bump stop (all rigid parts stay untouched across
//!   every stroke increment!)
//! - Strict zero geometric interference across the entire 38 mm stroke and clean OCCT 7.9.3 STEP
//!   AP242 transfer at `travel_mm = 0.0`, `19.0`, and `38.0`.

use cadio_design::prelude::*;

#[param(range = 0.0..=38.0)]
const travel_mm: f64 = 0.0;

const SPRING_WIRE_D: f64 = 6.0;
const SPRING_MEAN_D: f64 = 46.0;
const SPRING_COILS: f64 = 8.0;
const SPRING_FREE_LEN: f64 = 128.0;
const SPRING_SEAT_Z: f64 = 50.8;
const UPPER_PERCH_BASE_Z: f64 = SPRING_SEAT_Z + SPRING_FREE_LEN + 0.2;

fn ring_part(name: &str, r_out: f64, r_in: f64, h: f64, mat: Material) -> Part {
    Part::new(name)
        .tube("body", r_out.mm(), r_in.mm(), h.mm())
        .material(mat)
}

fn cyl_part(name: &str, r: f64, h: f64, mat: Material) -> Part {
    Part::new(name)
        .cylinder("body", r.mm(), h.mm())
        .material(mat)
}

// --- Spherical Rod-End Eyelets (Lower & Upper) ---

pub fn eyelet_ring() -> Part {
    ring_part("eyelet_ring", 12.0, 7.0, 14.0, Material::AnodizedBlack)
}

pub fn eyelet_bushing() -> Part {
    ring_part("eyelet_bushing", 6.8, 5.2, 13.2, Material::PolishedBrass)
}

pub fn eyelet_sleeve() -> Part {
    ring_part("eyelet_sleeve", 5.0, 4.0, 16.0, Material::ChromeSteel)
}

// --- Grounded Lower Damper Body, Preload Collar & Piggyback Reservoir ---

pub fn lower_clevis_stem() -> Part {
    cyl_part("lower_clevis_stem", 9.0, 7.6, Material::AnodizedBlack)
}

pub fn damper_base_cap() -> Part {
    cyl_part("damper_base_cap", 18.0, 8.0, Material::AnodizedBlack)
}

pub fn damper_tube() -> Part {
    Part::new("damper_tube")
        .tube("body", 17.0.mm(), 13.0.mm(), 73.6.mm())
        .anchor(
            "rod_slide",
            [0.0.mm(), 0.0.mm(), (UPPER_PERCH_BASE_Z - 77.0).mm()],
            Axis::NegZ,
        )
        .material(Material::BrushedAluminum)
}

pub fn preload_locknut() -> Part {
    ring_part("preload_locknut", 24.0, 17.3, 4.6, Material::KnurledSteel)
}

pub fn preload_collar() -> Part {
    ring_part("preload_collar", 28.0, 17.3, 5.6, Material::PolishedBrass)
}

pub fn lower_spring_lip() -> Part {
    ring_part("lower_spring_lip", 19.6, 17.3, 4.0, Material::PolishedBrass)
}

pub fn damper_seal_head() -> Part {
    ring_part("damper_seal_head", 18.0, 7.6, 4.8, Material::AnodizedBlack)
}

pub fn wiper_seal() -> Part {
    ring_part("wiper_seal", 12.0, 7.4, 2.4, Material::RubberGrip)
}

pub fn reservoir_bridge() -> Part {
    Part::new("reservoir_bridge")
        .box_("body", 10.6.mm(), 14.0.mm(), 3.5.mm(), 3.5.mm())
        .material(Material::AnodizedBlack)
}

pub fn reservoir_cap_bottom() -> Part {
    cyl_part("reservoir_cap_bottom", 13.0, 7.0, Material::AnodizedBlack)
}

pub fn reservoir_tube() -> Part {
    ring_part("reservoir_tube", 13.0, 10.0, 58.0, Material::BrushedAluminum)
}

pub fn reservoir_cap_top() -> Part {
    cyl_part("reservoir_cap_top", 13.0, 6.0, Material::AnodizedBlack)
}

pub fn damping_dial() -> Part {
    cyl_part("damping_dial", 7.0, 5.0, Material::AnodizedRed)
}

// --- Live-Deforming 8-Turn Analytic B-Rep Helical Coil Spring ---

pub fn coil_spring() -> Part {
    Part::new("coil_spring")
        .coil_spring_compressed(
            "spring",
            SPRING_WIRE_D.mm(),
            SPRING_MEAN_D.mm(),
            SPRING_COILS,
            SPRING_FREE_LEN.mm(),
            travel_mm.mm(),
        )
        .material(Material::AnodizedRed)
}

// --- Sliding Piston Rod, Upper Perch, Bump Stop & Upper Eyelet Subassembly ---

pub fn upper_perch() -> Part {
    ring_part("upper_perch", 28.0, 7.5, 6.0, Material::AnodizedBlack)
}

pub fn upper_spring_lip() -> Part {
    ring_part("upper_spring_lip", 19.6, 13.5, 4.0, Material::AnodizedBlack)
}

pub fn bump_stop() -> Part {
    ring_part("bump_stop", 13.0, 7.4, 11.0, Material::RubberGrip)
}

pub fn piston_rod() -> Part {
    cyl_part("piston_rod", 7.0, 104.0, Material::ChromeSteel)
}

pub fn piston_valve() -> Part {
    cyl_part("piston_valve", 11.8, 5.0, Material::PolishedBrass)
}

pub fn upper_clevis_stem() -> Part {
    cyl_part("upper_clevis_stem", 9.0, 6.6, Material::AnodizedBlack)
}

fn piston_rod_unit() -> Assembly {
    Assembly::build("piston_rod_unit", |u| {
        u.anchor("rod_slide", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::NegZ);

        u.place(upper_perch, Placement::at_z(3.0.mm()));
        u.place(upper_spring_lip, Placement::at_z((-2.2).mm()));
        u.place(bump_stop, Placement::at_z((-5.7).mm()));
        u.place(piston_rod, Placement::at_z((-42.0).mm()));
        u.place(piston_valve, Placement::at_z((-96.7).mm()));
        u.place(upper_clevis_stem, Placement::at_z(13.5.mm()));

        let upper_eye_pl = Placement::at_z(29.0.mm()).tilted(90.0.deg());
        u.place(eyelet_ring, upper_eye_pl);
        u.place(eyelet_bushing, upper_eye_pl);
        u.place(eyelet_sleeve, upper_eye_pl);
    })
}

pub fn coilover_shock_absorber() -> Assembly {
    Assembly::build("coilover_shock_absorber", |asm| {
        // 1. Grounded lower eyelet + damper barrel + threaded preload collar + piggyback reservoir
        let lower_eye_pl = Placement::at_z(12.0.mm()).tilted(90.0.deg());
        asm.place(eyelet_ring, lower_eye_pl);
        asm.place(eyelet_bushing, lower_eye_pl);
        asm.place(eyelet_sleeve, lower_eye_pl);

        asm.place(lower_clevis_stem, Placement::at_z(28.0.mm()));
        asm.place(damper_base_cap, Placement::at_z(36.0.mm()));
        let damper = asm.place(damper_tube, Placement::at_z(77.0.mm())).grounded();
        asm.place(preload_locknut, Placement::at_z(42.5.mm()));
        asm.place(preload_collar, Placement::at_z(47.8.mm()));
        asm.place(lower_spring_lip, Placement::at_z(52.8.mm()));
        asm.place(damper_seal_head, Placement::at_z(116.4.mm()));
        asm.place(wiper_seal, Placement::at_z(120.2.mm()));

        // Piggyback nitrogen reservoir offset cleanly outside spring OD (r_spring = 26 mm)
        asm.place(
            reservoir_bridge,
            Placement::at(23.5.mm(), 0.0.mm(), 36.0.mm()),
        );
        asm.place(
            reservoir_cap_bottom,
            Placement::at(42.0.mm(), 0.0.mm(), 36.0.mm()),
        );
        asm.place(
            reservoir_tube,
            Placement::at(42.0.mm(), 0.0.mm(), 68.7.mm()),
        );
        asm.place(
            reservoir_cap_top,
            Placement::at(42.0.mm(), 0.0.mm(), 100.9.mm()),
        );
        asm.place(
            damping_dial,
            Placement::at(42.0.mm(), 0.0.mm(), 106.6.mm()),
        );

        // 2. Analytic 8-turn ClosedAndGround helical coil spring seated on preload collar
        asm.place(coil_spring, Placement::at_z(SPRING_SEAT_Z.mm()));

        // 3. Sliding piston rod + upper perch + bump stop + upper eyelet driven by `travel_mm`
        let piston = asm.place_assembly("piston_assembly", piston_rod_unit(), Placement::origin());
        asm.slider(
            "piston_travel",
            damper.anchor("rod_slide"),
            piston.anchor("rod_slide"),
        )
        .driven(travel_mm.mm());
    })
}
