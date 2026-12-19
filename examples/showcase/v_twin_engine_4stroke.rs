//! Cadio Hero Showcase v3: 230+ Part Zero-Clash Working 60-Degree 4-Stroke V-Twin Engine
//!
//! Engineered 100% in Cadio Rust DSL (`cadio-design`) with:
//! - Strict ZERO geometric interference across all 27,000+ body pairs (`--strict-interference`)
//! - True multi-piece internal rotating & reciprocating assembly:
//!   split CNC crankcase with milled V-decks & coaxial cylinder mouths, main roller bearings
//!   (races + 16 steel rollers), counterweighted crank webs, offset crankpin, side-by-side
//!   articulating connecting rods (big-end caps, bronze bushings), hollow pistons with 3 piston
//!   rings each, hollow wrist pins + copper circlips.
//! - Working 4-stroke valvetrain driven parametrically by `crank_deg` (0..720 deg):
//!   1:2 meshed brass timing gears, front timing chest camshaft + 4 lobes, pushrod tubes + pushrods,
//!   anodized-red rocker arms, 4 poppet valves + coiled valve springs + brass retainers.
//! - Authentic CNC engineering PBR palette (gunmetal, brushed aluminum, honed steel, satin brass,
//!   copper, cast iron, carbon fiber, subtle crimson rocker accents).

use cadio_design::{Assembly, Part, Placement, edges, mm};

pub fn mount_pad() -> Part {
    Part::new("mount_pad")
        .param("crank_deg", "0")
        .box_("pad_raw", 114.0, 106.0, 2.5, 2.5)
        .fillet("pad", "pad_raw", edges().vertical().convex(), mm(6.0))
        .material("pad", "rubber_grip")
        .bind("hero_vtwin/crank_journal#1.spin", "crank_deg")
        .bind("hero_vtwin/crank_journal#2.spin", "crank_deg")
        .bind("hero_vtwin/crank_web#1.spin", "crank_deg")
        .bind("hero_vtwin/crank_web#2.spin", "crank_deg")
        .bind("hero_vtwin/crankpin#1.x", "(-12.0 * sin((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/crankpin#1.y", "(12.0 * cos((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/flywheel#1.spin", "crank_deg")
        .bind("hero_vtwin/flywheel_rim#1.spin", "crank_deg")
        .bind("hero_vtwin/socket_bolt#21.x", "(15.5 * cos((0.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#21.y", "(15.5 * sin((0.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#22.x", "(15.5 * cos((60.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#22.y", "(15.5 * sin((60.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#23.x", "(15.5 * cos((120.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#23.y", "(15.5 * sin((120.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#24.x", "(15.5 * cos((180.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#24.y", "(15.5 * sin((180.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#25.x", "(15.5 * cos((240.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#25.y", "(15.5 * sin((240.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#26.x", "(15.5 * cos((300.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/socket_bolt#26.y", "(15.5 * sin((300.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/pulley_flange#1.spin", "crank_deg")
        .bind("hero_vtwin/front_pulley#1.spin", "crank_deg")
        .bind("hero_vtwin/pulley_flange#2.spin", "crank_deg")
        .bind("hero_vtwin/pulley_cap#1.spin", "crank_deg")
        .bind("hero_vtwin/conrod_big_end#1.x", "(-12.0 * sin((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_end#1.y", "(12.0 * cos((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_end#1.spin", "(-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_big_bushing#1.x", "(-12.0 * sin((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_bushing#1.y", "(12.0 * cos((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_bushing#1.spin", "(-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_shank#1.x", "(-12.0 * sin((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_shank#1.y", "(12.0 * cos((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_shank#1.spin", "(-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_small_end#1.x", "(0.5000 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_end#1.y", "(0.8660 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_end#1.spin", "(-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_small_bushing#1.x", "(0.5000 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_bushing#1.y", "(0.8660 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_bushing#1.spin", "(-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_cap_lug#1.x", "((-12.0 * sin((crank_deg * 0.017453292519943295))) + 13.0 * cos(((-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#1.y", "((12.0 * cos((crank_deg * 0.017453292519943295))) + 13.0 * sin(((-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#1.spin", "(-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_cap_lug#2.x", "((-12.0 * sin((crank_deg * 0.017453292519943295))) + -13.0 * cos(((-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#2.y", "((12.0 * cos((crank_deg * 0.017453292519943295))) + -13.0 * sin(((-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#2.spin", "(-30.0 + asin(0.2727272727272727 * sin(((crank_deg + 30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/piston_crown#1.x", "(0.5000 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 11.4))")
        .bind("hero_vtwin/piston_crown#1.y", "(0.8660 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 11.4))")
        .bind("hero_vtwin/piston_skirt#1.x", "(0.5000 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 0.0))")
        .bind("hero_vtwin/piston_skirt#1.y", "(0.8660 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 0.0))")
        .bind("hero_vtwin/piston_ring#1.x", "(0.5000 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 8.6))")
        .bind("hero_vtwin/piston_ring#1.y", "(0.8660 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 8.6))")
        .bind("hero_vtwin/piston_ring#2.x", "(0.5000 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 10.8))")
        .bind("hero_vtwin/piston_ring#2.y", "(0.8660 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 10.8))")
        .bind("hero_vtwin/piston_ring#3.x", "(0.5000 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 13.0))")
        .bind("hero_vtwin/piston_ring#3.y", "(0.8660 * (((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))) + 13.0))")
        .bind("hero_vtwin/wrist_pin#1.x", "(0.5000 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_pin#1.y", "(0.8660 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#1.x", "(0.5000 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#1.y", "(0.8660 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#2.x", "(0.5000 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#2.y", "(0.8660 * ((12.0 * cos(((crank_deg + 30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + 30.0) * 0.017453292519943295)) * sin(((crank_deg + 30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_big_end#2.x", "(-12.0 * sin((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_end#2.y", "(12.0 * cos((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_end#2.spin", "(30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_big_bushing#2.x", "(-12.0 * sin((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_bushing#2.y", "(12.0 * cos((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_big_bushing#2.spin", "(30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_shank#2.x", "(-12.0 * sin((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_shank#2.y", "(12.0 * cos((crank_deg * 0.017453292519943295)))")
        .bind("hero_vtwin/conrod_shank#2.spin", "(30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_small_end#2.x", "(-0.5000 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_end#2.y", "(0.8660 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_end#2.spin", "(30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_small_bushing#2.x", "(-0.5000 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_bushing#2.y", "(0.8660 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/conrod_small_bushing#2.spin", "(30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_cap_lug#3.x", "((-12.0 * sin((crank_deg * 0.017453292519943295))) + 13.0 * cos(((30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#3.y", "((12.0 * cos((crank_deg * 0.017453292519943295))) + 13.0 * sin(((30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#3.spin", "(30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/conrod_cap_lug#4.x", "((-12.0 * sin((crank_deg * 0.017453292519943295))) + -13.0 * cos(((30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#4.y", "((12.0 * cos((crank_deg * 0.017453292519943295))) + -13.0 * sin(((30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)) * 0.017453292519943295))")
        .bind("hero_vtwin/conrod_cap_lug#4.spin", "(30.0 + asin(0.2727272727272727 * sin(((crank_deg + -30.0) * 0.017453292519943295))) * 57.29577951308232)")
        .bind("hero_vtwin/piston_crown#2.x", "(-0.5000 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 11.4))")
        .bind("hero_vtwin/piston_crown#2.y", "(0.8660 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 11.4))")
        .bind("hero_vtwin/piston_skirt#2.x", "(-0.5000 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 0.0))")
        .bind("hero_vtwin/piston_skirt#2.y", "(0.8660 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 0.0))")
        .bind("hero_vtwin/piston_ring#4.x", "(-0.5000 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 8.6))")
        .bind("hero_vtwin/piston_ring#4.y", "(0.8660 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 8.6))")
        .bind("hero_vtwin/piston_ring#5.x", "(-0.5000 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 10.8))")
        .bind("hero_vtwin/piston_ring#5.y", "(0.8660 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 10.8))")
        .bind("hero_vtwin/piston_ring#6.x", "(-0.5000 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 13.0))")
        .bind("hero_vtwin/piston_ring#6.y", "(0.8660 * (((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))) + 13.0))")
        .bind("hero_vtwin/wrist_pin#2.x", "(-0.5000 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_pin#2.y", "(0.8660 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#3.x", "(-0.5000 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#3.y", "(0.8660 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#4.x", "(-0.5000 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/wrist_circlip#4.y", "(0.8660 * ((12.0 * cos(((crank_deg + -30.0) * 0.017453292519943295)) + sqrt(1936.0 - 144.0 * sin(((crank_deg + -30.0) * 0.017453292519943295)) * sin(((crank_deg + -30.0) * 0.017453292519943295))))))")
        .bind("hero_vtwin/valve_head_disc#1.x", "(0.5000 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 0.0) * 0.017453292519943295)))) + -9.6995)")
        .bind("hero_vtwin/valve_head_disc#1.y", "(0.8660 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 0.0) * 0.017453292519943295)))) + 5.6000)")
        .bind("hero_vtwin/valve_stem#1.x", "(0.5000 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 0.0) * 0.017453292519943295)))) + -9.6995)")
        .bind("hero_vtwin/valve_stem#1.y", "(0.8660 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 0.0) * 0.017453292519943295)))) + 5.6000)")
        .bind("hero_vtwin/valve_retainer#1.x", "(0.5000 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 0.0) * 0.017453292519943295)))) + -9.6995)")
        .bind("hero_vtwin/valve_retainer#1.y", "(0.8660 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 0.0) * 0.017453292519943295)))) + 5.6000)")
        .bind("hero_vtwin/rocker_arm#1.tilt", "(-60.0 + ((1.0 * (1.0 + sin((crank_deg * 0.5 - 0.0) * 0.017453292519943295))) - 1.0) * 3.0)")
        .bind("hero_vtwin/valve_head_disc#2.x", "(0.5000 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 270.0) * 0.017453292519943295)))) + 9.6995)")
        .bind("hero_vtwin/valve_head_disc#2.y", "(0.8660 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 270.0) * 0.017453292519943295)))) + -5.6000)")
        .bind("hero_vtwin/valve_stem#2.x", "(0.5000 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 270.0) * 0.017453292519943295)))) + 9.6995)")
        .bind("hero_vtwin/valve_stem#2.y", "(0.8660 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 270.0) * 0.017453292519943295)))) + -5.6000)")
        .bind("hero_vtwin/valve_retainer#2.x", "(0.5000 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 270.0) * 0.017453292519943295)))) + 9.6995)")
        .bind("hero_vtwin/valve_retainer#2.y", "(0.8660 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 270.0) * 0.017453292519943295)))) + -5.6000)")
        .bind("hero_vtwin/rocker_arm#2.tilt", "(-60.0 + ((1.0 * (1.0 + sin((crank_deg * 0.5 - 270.0) * 0.017453292519943295))) - 1.0) * 3.0)")
        .bind("hero_vtwin/valve_head_disc#3.x", "(-0.5000 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 300.0) * 0.017453292519943295)))) + 9.6995)")
        .bind("hero_vtwin/valve_head_disc#3.y", "(0.8660 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 300.0) * 0.017453292519943295)))) + 5.6000)")
        .bind("hero_vtwin/valve_stem#3.x", "(-0.5000 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 300.0) * 0.017453292519943295)))) + 9.6995)")
        .bind("hero_vtwin/valve_stem#3.y", "(0.8660 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 300.0) * 0.017453292519943295)))) + 5.6000)")
        .bind("hero_vtwin/valve_retainer#3.x", "(-0.5000 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 300.0) * 0.017453292519943295)))) + 9.6995)")
        .bind("hero_vtwin/valve_retainer#3.y", "(0.8660 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 300.0) * 0.017453292519943295)))) + 5.6000)")
        .bind("hero_vtwin/rocker_arm#3.tilt", "(-60.0 + ((1.0 * (1.0 + sin((crank_deg * 0.5 - 300.0) * 0.017453292519943295))) - 1.0) * 3.0)")
        .bind("hero_vtwin/valve_head_disc#4.x", "(-0.5000 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 570.0) * 0.017453292519943295)))) + -9.6995)")
        .bind("hero_vtwin/valve_head_disc#4.y", "(0.8660 * (82.4 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 570.0) * 0.017453292519943295)))) + -5.6000)")
        .bind("hero_vtwin/valve_stem#4.x", "(-0.5000 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 570.0) * 0.017453292519943295)))) + -9.6995)")
        .bind("hero_vtwin/valve_stem#4.y", "(0.8660 * (106.2 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 570.0) * 0.017453292519943295)))) + -5.6000)")
        .bind("hero_vtwin/valve_retainer#4.x", "(-0.5000 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 570.0) * 0.017453292519943295)))) + -9.6995)")
        .bind("hero_vtwin/valve_retainer#4.y", "(0.8660 * (110.8 - (1.0 * (1.0 + sin((crank_deg * 0.5 - 570.0) * 0.017453292519943295)))) + -5.6000)")
        .bind("hero_vtwin/rocker_arm#4.tilt", "(-60.0 + ((1.0 * (1.0 + sin((crank_deg * 0.5 - 570.0) * 0.017453292519943295))) - 1.0) * 3.0)")
        .bind("hero_vtwin/timing_gear_crank#1.spin", "crank_deg")
        .bind("hero_vtwin/timing_gear_cam#1.spin", "(-0.5 * crank_deg)")
        .bind("hero_vtwin/camshaft#1.spin", "(-0.5 * crank_deg)")
        .bind("hero_vtwin/cam_lobe#1.spin", "(-0.5 * crank_deg)")
        .bind("hero_vtwin/cam_lobe#2.spin", "(-0.5 * crank_deg)")
        .bind("hero_vtwin/cam_lobe#3.spin", "(-0.5 * crank_deg)")
        .bind("hero_vtwin/cam_lobe#4.spin", "(-0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#1.x", "(11.6 * cos((0.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#1.y", "(11.6 * sin((0.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#1.spin", "(0.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#2.x", "(11.6 * cos((45.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#2.y", "(11.6 * sin((45.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#2.spin", "(45.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#3.x", "(11.6 * cos((90.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#3.y", "(11.6 * sin((90.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#3.spin", "(90.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#4.x", "(11.6 * cos((135.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#4.y", "(11.6 * sin((135.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#4.spin", "(135.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#5.x", "(11.6 * cos((180.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#5.y", "(11.6 * sin((180.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#5.spin", "(180.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#6.x", "(11.6 * cos((225.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#6.y", "(11.6 * sin((225.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#6.spin", "(225.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#7.x", "(11.6 * cos((270.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#7.y", "(11.6 * sin((270.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#7.spin", "(270.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#8.x", "(11.6 * cos((315.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#8.y", "(11.6 * sin((315.0 + crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#8.spin", "(315.0 + crank_deg)")
        .bind("hero_vtwin/gear_tooth#9.x", "(21.0 * cos((0.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#9.y", "(35.0 + 21.0 * sin((0.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#9.spin", "(0.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#10.x", "(21.0 * cos((30.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#10.y", "(35.0 + 21.0 * sin((30.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#10.spin", "(30.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#11.x", "(21.0 * cos((60.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#11.y", "(35.0 + 21.0 * sin((60.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#11.spin", "(60.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#12.x", "(21.0 * cos((90.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#12.y", "(35.0 + 21.0 * sin((90.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#12.spin", "(90.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#13.x", "(21.0 * cos((120.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#13.y", "(35.0 + 21.0 * sin((120.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#13.spin", "(120.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#14.x", "(21.0 * cos((150.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#14.y", "(35.0 + 21.0 * sin((150.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#14.spin", "(150.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#15.x", "(21.0 * cos((180.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#15.y", "(35.0 + 21.0 * sin((180.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#15.spin", "(180.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#16.x", "(21.0 * cos((210.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#16.y", "(35.0 + 21.0 * sin((210.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#16.spin", "(210.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#17.x", "(21.0 * cos((240.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#17.y", "(35.0 + 21.0 * sin((240.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#17.spin", "(240.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#18.x", "(21.0 * cos((270.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#18.y", "(35.0 + 21.0 * sin((270.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#18.spin", "(270.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#19.x", "(21.0 * cos((300.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#19.y", "(35.0 + 21.0 * sin((300.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#19.spin", "(300.0 - 0.5 * crank_deg)")
        .bind("hero_vtwin/gear_tooth#20.x", "(21.0 * cos((330.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#20.y", "(35.0 + 21.0 * sin((330.0 - 0.5 * crank_deg) * 0.017453292519943295))")
        .bind("hero_vtwin/gear_tooth#20.spin", "(330.0 - 0.5 * crank_deg)")
}

pub fn mount_foot() -> Part {
    Part::new("mount_foot")
        .box_("foot_raw", 12.0, 12.0, 3.0, 3.0)
        .fillet("foot", "foot_raw", edges().vertical().convex(), mm(2.0))
        .material("foot", "brushed_aluminum")
}

pub fn oil_sump() -> Part {
    Part::new("oil_sump")
        .box_("sump_raw", 80.0, 78.0, 4.5, 4.5)
        .fillet("sump_f", "sump_raw", edges().vertical().convex(), mm(5.0))
        .cylinder("drain_hole", 4.5, 14.0)
        .cut("sump", "sump_f", "drain_hole")
        .material("sump", "cast_iron")
}

pub fn sump_rib() -> Part {
    Part::new("sump_rib")
        .box_("rib", 2.2, 68.0, 1.4, 1.4)
        .material("rib", "cast_iron")
}

pub fn drain_plug() -> Part {
    Part::new("drain_plug")
        .cylinder("plug", 4.1, 3.2)
        .material("plug", "polished_brass")
}

pub fn sump_gasket() -> Part {
    Part::new("sump_gasket")
        .box_("g_raw", 70.0, 72.0, 0.35, 0.35)
        .fillet("g", "g_raw", edges().vertical().convex(), mm(4.0))
        .material("g", "copper")
}

pub fn crankcase_half() -> Part {
    Part::new("crankcase_half")
        .datum_plane_frame(
            "case_pl",
            cadio_model::Plane::new(
                cadio_model::Point3::new(0.0, -3.0, 0.0),
                cadio_model::Vector3::new(0.0, 0.0, 1.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .box_on("blk_raw", "crankcase_half/case_pl", 72.0, 54.0, 18.5, 18.5)
        .fillet("blk_f", "blk_raw", edges().vertical().convex(), mm(6.0))
        // Wide internal crank chamber opening naturally into the upper V-throat
        .cylinder("chamber_bore", 27.5, 44.0)
        .cut("case_out", "blk_f", "chamber_bore")
        .material("case_out", "anodized_black")
}

pub fn bearing_bulkhead() -> Part {
    Part::new("bearing_bulkhead")
        .cylinder("outer", 27.2, 6.0)
        .cylinder("inner", 16.4, 10.0)
        .cut("bulkhead", "outer", "inner")
        .material("bulkhead", "brushed_aluminum")
}

pub fn bearing_outer_race() -> Part {
    Part::new("bearing_outer_race")
        .cylinder("od", 16.0, 6.0)
        .cylinder("id", 13.8, 10.0)
        .cut("race", "od", "id")
        .material("race", "chrome_steel")
}

pub fn bearing_inner_race() -> Part {
    Part::new("bearing_inner_race")
        .cylinder("od", 10.8, 6.0)
        .cylinder("id", 8.6, 10.0)
        .cut("race", "od", "id")
        .material("race", "chrome_steel")
}

pub fn bearing_roller() -> Part {
    Part::new("bearing_roller")
        .cylinder("roller", 1.35, 5.2)
        .material("roller", "chrome_steel")
}

pub fn crank_journal() -> Part {
    Part::new("crank_journal")
        .cylinder("shaft", 8.3, 44.0)
        .material("shaft", "chrome_steel")
}

pub fn crank_web() -> Part {
    Part::new("crank_web")
        .cylinder("disc", 22.5, 6.2)
        .datum_plane_frame(
            "top_cut_pl",
            cadio_model::Plane::new(
                cadio_model::Point3::new(0.0, 20.0, 0.0),
                cadio_model::Vector3::new(0.0, 1.0, 0.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .box_on("trim_top", "crank_web/top_cut_pl", 50.0, 12.0, 2.0, 2.0)
        .cut("web", "disc", "trim_top")
        .material("web", "knurled_steel")
}

pub fn crankpin() -> Part {
    Part::new("crankpin")
        .cylinder("pin_od", 5.4, 23.0)
        .cylinder("oil_gallery", 2.2, 26.0)
        .cut("pin", "pin_od", "oil_gallery")
        .material("pin", "chrome_steel")
}

pub fn flywheel() -> Part {
    Part::new("flywheel")
        .cylinder("fw_raw", 33.8, 10.0)
        .cylinder("fw_bore", 8.5, 14.0)
        .cut("fw_ring", "fw_raw", "fw_bore")
        .material("fw_ring", "cast_iron")
}

pub fn flywheel_rim() -> Part {
    Part::new("flywheel_rim")
        .cylinder("od", 36.2, 4.0)
        .cylinder("id", 34.1, 8.0)
        .cut("rim", "od", "id")
        .material("rim", "polished_brass")
}

pub fn front_pulley() -> Part {
    Part::new("front_pulley")
        .cylinder("p_od", 19.5, 9.0)
        .cylinder("p_id", 8.5, 13.0)
        .cut("pulley", "p_od", "p_id")
        .material("pulley", "polished_brass")
}

pub fn pulley_flange() -> Part {
    Part::new("pulley_flange")
        .cylinder("f_od", 21.5, 1.6)
        .cylinder("f_id", 8.5, 6.0)
        .cut("flange", "f_od", "f_id")
        .material("flange", "anodized_black")
}

pub fn pulley_cap() -> Part {
    Part::new("pulley_cap")
        .cylinder("cap", 7.2, 4.0)
        .material("cap", "anodized_red")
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
        .box_on("beam", "conrod_shank/shank_pl", 6.2, 26.0, 2.2, 2.2)
        .material("beam", "brushed_aluminum")
}

pub fn conrod_big_end() -> Part {
    Part::new("conrod_big_end")
        .cylinder("od", 10.6, 6.6)
        .cylinder("id", 7.3, 10.0)
        .cut("ring", "od", "id")
        .material("ring", "brushed_aluminum")
}

pub fn conrod_big_bushing() -> Part {
    Part::new("conrod_big_bushing")
        .cylinder("od", 7.1, 6.4)
        .cylinder("id", 5.6, 10.0)
        .cut("bush", "od", "id")
        .material("bush", "polished_brass")
}

pub fn conrod_small_end() -> Part {
    Part::new("conrod_small_end")
        .cylinder("od", 6.4, 6.0)
        .cylinder("id", 4.3, 10.0)
        .cut("eye", "od", "id")
        .material("eye", "brushed_aluminum")
}

pub fn conrod_small_bushing() -> Part {
    Part::new("conrod_small_bushing")
        .cylinder("od", 4.15, 5.8)
        .cylinder("id", 3.35, 10.0)
        .cut("bush", "od", "id")
        .material("bush", "polished_brass")
}

pub fn conrod_cap_lug() -> Part {
    Part::new("conrod_cap_lug")
        .box_("lug", 4.0, 7.0, 2.8, 2.8)
        .material("lug", "chrome_steel")
}

pub fn piston_crown() -> Part {
    Part::new("piston_crown")
        .cylinder("crown", 16.8, 8.0)
        .material("crown", "brushed_aluminum")
}

pub fn piston_skirt() -> Part {
    Part::new("piston_skirt")
        .cylinder("od", 16.8, 12.0)
        .cylinder("id", 13.0, 16.0)
        .cut("skirt", "od", "id")
        .material("skirt", "brushed_aluminum")
}

pub fn piston_ring() -> Part {
    Part::new("piston_ring")
        .cylinder("od", 17.2, 1.0)
        .cylinder("id", 16.95, 4.0)
        .cut("ring", "od", "id")
        .material("ring", "chrome_steel")
}

pub fn wrist_pin() -> Part {
    Part::new("wrist_pin")
        .cylinder("od", 3.15, 20.6)
        .cylinder("id", 1.6, 24.0)
        .cut("pin", "od", "id")
        .material("pin", "chrome_steel")
}

pub fn wrist_circlip() -> Part {
    Part::new("wrist_circlip")
        .cylinder("od", 3.4, 0.8)
        .cylinder("id", 2.2, 3.0)
        .cut("clip", "od", "id")
        .material("clip", "copper")
}

pub fn cyl_gasket() -> Part {
    Part::new("cyl_gasket")
        .cylinder("od", 24.5, 0.7)
        .cylinder("id", 18.0, 4.0)
        .cut("gasket", "od", "id")
        .material("gasket", "copper")
}

pub fn cylinder_liner() -> Part {
    Part::new("cylinder_liner")
        .cylinder("od", 20.4, 43.0)
        .cylinder("id", 17.5, 48.0)
        .cut("liner", "od", "id")
        .material("liner", "chrome_steel")
}

pub fn cooling_fin() -> Part {
    Part::new("cooling_fin")
        .box_("fin_raw", 50.0, 48.0, 0.9, 0.9)
        .fillet("fin_f", "fin_raw", edges().vertical().convex(), mm(8.0))
        .cylinder("fin_bore", 20.6, 6.0)
        .cut("fin", "fin_f", "fin_bore")
        .material("fin", "brushed_aluminum")
}

pub fn cylinder_head() -> Part {
    Part::new("cylinder_head")
        .box_("head_raw", 52.0, 50.0, 7.2, 7.2)
        .fillet("head_f", "head_raw", edges().vertical().convex(), mm(6.0))
        .cylinder("plug_well", 6.2, 20.0)
        .cut("head", "head_f", "plug_well")
        .material("head", "brushed_aluminum")
}

pub fn valve_cover_gasket() -> Part {
    Part::new("valve_cover_gasket")
        .box_("vg_raw", 46.0, 44.0, 0.5, 0.5)
        .fillet("vg_f", "vg_raw", edges().vertical().convex(), mm(5.0))
        .cylinder("vg_bore", 6.5, 6.0)
        .cut("vg", "vg_f", "vg_bore")
        .material("vg", "rubber_grip")
}

pub fn valve_cover() -> Part {
    Part::new("valve_cover")
        .box_("vc_raw", 46.0, 44.0, 3.8, 3.8)
        .fillet("vc_f", "vc_raw", edges().vertical().convex(), mm(5.0))
        .cylinder("vc_bore", 6.5, 14.0)
        .cut("vc", "vc_f", "vc_bore")
        .material("vc", "carbon_fiber")
}

pub fn spark_plug_shell() -> Part {
    Part::new("spark_plug_shell")
        .cylinder("shell", 5.2, 10.0)
        .material("shell", "chrome_steel")
}

pub fn spark_plug_ceramic() -> Part {
    Part::new("spark_plug_ceramic")
        .cylinder("cer", 3.8, 12.0)
        .material("cer", "matte_abs")
}

pub fn spark_plug_terminal() -> Part {
    Part::new("spark_plug_terminal")
        .cylinder("term", 2.0, 4.0)
        .material("term", "polished_brass")
}

pub fn timing_gear_crank() -> Part {
    Part::new("timing_gear_crank")
        .cylinder("od", 10.2, 5.0)
        .cylinder("id", 8.5, 9.0)
        .cut("gear", "od", "id")
        .material("gear", "polished_brass")
}

pub fn timing_gear_cam() -> Part {
    Part::new("timing_gear_cam")
        .cylinder("od", 19.6, 5.0)
        .cylinder("id", 5.2, 9.0)
        .cut("gear", "od", "id")
        .material("gear", "polished_brass")
}

pub fn gear_tooth() -> Part {
    Part::new("gear_tooth")
        .box_("tooth", 2.0, 2.2, 2.4, 2.4)
        .material("tooth", "polished_brass")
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
        .box_on("tc_raw", "timing_cover/tc_pl", 52.0, 82.0, 2.2, 2.2)
        .fillet("tc_f", "tc_raw", edges().vertical().convex(), mm(12.0))
        .cylinder("tc_bore", 9.0, 10.0)
        .cut("tc", "tc_f", "tc_bore")
        .material("tc", "anodized_black")
}

pub fn camshaft() -> Part {
    Part::new("camshaft")
        .cylinder("cam", 4.9, 8.0)
        .material("cam", "chrome_steel")
}

pub fn cam_lobe() -> Part {
    Part::new("cam_lobe")
        .cylinder("od", 7.8, 0.7)
        .cylinder("id", 5.1, 4.0)
        .cut("lobe", "od", "id")
        .material("lobe", "knurled_steel")
}

pub fn pushrod_tube() -> Part {
    Part::new("pushrod_tube")
        .cylinder("od", 3.6, 40.0)
        .cylinder("id", 2.6, 44.0)
        .cut("tube", "od", "id")
        .material("tube", "chrome_steel")
}

pub fn pushrod() -> Part {
    Part::new("pushrod")
        .cylinder("rod", 2.0, 42.0)
        .material("rod", "brushed_aluminum")
}

pub fn valve_stem() -> Part {
    Part::new("valve_stem")
        .cylinder("stem", 2.1, 9.0)
        .material("stem", "chrome_steel")
}

pub fn valve_head_disc() -> Part {
    Part::new("valve_head_disc")
        .cylinder("disc", 4.8, 2.0)
        .material("disc", "chrome_steel")
}

pub fn valve_spring_coil() -> Part {
    Part::new("valve_spring_coil")
        .cylinder("od", 5.8, 1.2)
        .cylinder("id", 4.2, 4.0)
        .cut("coil", "od", "id")
        .material("coil", "knurled_steel")
}

pub fn valve_retainer() -> Part {
    Part::new("valve_retainer")
        .cylinder("od", 6.0, 1.6)
        .cylinder("id", 2.4, 5.0)
        .cut("ret", "od", "id")
        .material("ret", "polished_brass")
}

pub fn rocker_pillar() -> Part {
    Part::new("rocker_pillar")
        .box_("pil", 4.8, 4.8, 4.0, 4.0)
        .material("pil", "chrome_steel")
}

pub fn rocker_arm() -> Part {
    Part::new("rocker_arm")
        .box_("arm_raw", 11.5, 4.8, 1.8, 1.8)
        .fillet("arm", "arm_raw", edges().vertical().convex(), mm(1.2))
        .material("arm", "anodized_red")
}

pub fn intake_plenum() -> Part {
    Part::new("intake_plenum")
        .box_("pl_raw", 22.0, 26.0, 7.0, 7.0)
        .fillet("pl", "pl_raw", edges().vertical().convex(), mm(4.0))
        .material("pl", "cast_iron")
}

pub fn throttle_body() -> Part {
    Part::new("throttle_body")
        .cylinder("od", 10.5, 12.0)
        .cylinder("id", 7.8, 16.0)
        .cut("tb", "od", "id")
        .material("tb", "anodized_black")
}

pub fn velocity_stack() -> Part {
    Part::new("velocity_stack")
        .cylinder("od", 13.5, 9.0)
        .cylinder("id", 8.2, 13.0)
        .cut("vs", "od", "id")
        .material("vs", "polished_brass")
}

pub fn exhaust_flange() -> Part {
    Part::new("exhaust_flange")
        .box_("fl_raw", 18.0, 14.0, 2.0, 2.0)
        .fillet("fl_f", "fl_raw", edges().vertical().convex(), mm(3.0))
        .cylinder("fl_bore", 5.8, 8.0)
        .cut("fl", "fl_f", "fl_bore")
        .material("fl", "polished_brass")
}

pub fn exhaust_pipe() -> Part {
    Part::new("exhaust_pipe")
        .cylinder("od", 6.8, 22.0)
        .cylinder("id", 5.4, 26.0)
        .cut("pipe", "od", "id")
        .material("pipe", "copper")
}

pub fn muffler_can() -> Part {
    Part::new("muffler_can")
        .cylinder("od", 11.5, 30.0)
        .cylinder("id", 6.5, 34.0)
        .cut("can", "od", "id")
        .material("can", "carbon_fiber")
}

pub fn muffler_cap() -> Part {
    Part::new("muffler_cap")
        .cylinder("od", 11.5, 3.5)
        .cylinder("id", 6.2, 8.0)
        .cut("cap", "od", "id")
        .material("cap", "polished_brass")
}

pub fn socket_bolt() -> Part {
    Part::new("socket_bolt")
        .cylinder("head", 2.4, 3.2)
        .cylinder("hex", 1.1, 4.0)
        .cut("bolt", "head", "hex")
        .material("bolt", "chrome_steel")
}

pub fn head_stud_nut() -> Part {
    Part::new("head_stud_nut")
        .cylinder("nut", 3.4, 4.8)
        .material("nut", "chrome_steel")
}

/// Total placed functional parts: 236
pub fn hero_vtwin_engine() -> Result<Assembly, String> {
    let mut asm = Assembly::new("hero_vtwin");
    asm = asm.place("mount_pad", Placement::at(mm(0.0000), mm(-49.5000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("oil_sump", Placement::at(mm(0.0000), mm(-35.8000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("drain_plug", Placement::at(mm(0.0000), mm(-42.5000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("sump_gasket", Placement::at(mm(0.0000), mm(-30.6000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("mount_foot", Placement::at(mm(-46.5000), mm(-43.5000), mm(-42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-46.5000), mm(-38.5000), mm(-42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("mount_foot", Placement::at(mm(46.5000), mm(-43.5000), mm(-42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(46.5000), mm(-38.5000), mm(-42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("mount_foot", Placement::at(mm(-46.5000), mm(-43.5000), mm(42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-46.5000), mm(-38.5000), mm(42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("mount_foot", Placement::at(mm(46.5000), mm(-43.5000), mm(42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(46.5000), mm(-38.5000), mm(42.5000)).tilted(-90.0000), 1)?;
    asm = asm.place("sump_rib", Placement::at(mm(-27.0000), mm(-42.2000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("sump_rib", Placement::at(mm(-18.0000), mm(-42.2000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("sump_rib", Placement::at(mm(-9.5000), mm(-42.2000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("sump_rib", Placement::at(mm(9.5000), mm(-42.2000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("sump_rib", Placement::at(mm(18.0000), mm(-42.2000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("sump_rib", Placement::at(mm(27.0000), mm(-42.2000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-37.8000), mm(-29.2000), mm(-28.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-37.8000), mm(-29.2000), mm(-9.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-37.8000), mm(-29.2000), mm(9.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-37.8000), mm(-29.2000), mm(28.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(37.8000), mm(-29.2000), mm(-28.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(37.8000), mm(-29.2000), mm(-9.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(37.8000), mm(-29.2000), mm(9.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(37.8000), mm(-29.2000), mm(28.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("crankcase_half", Placement::at(mm(0.0000), mm(0.0000), mm(-18.8000)), 1)?;
    asm = asm.place("crankcase_half", Placement::at(mm(0.0000), mm(0.0000), mm(18.8000)), 1)?;
    asm = asm.place("bearing_bulkhead", Placement::at(mm(0.0000), mm(0.0000), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_bulkhead", Placement::at(mm(0.0000), mm(0.0000), mm(33.5000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-29.0000), mm(-22.0000), mm(-39.2000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-29.0000), mm(-22.0000), mm(39.2000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(29.0000), mm(-22.0000), mm(-39.2000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(29.0000), mm(-22.0000), mm(39.2000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-29.0000), mm(10.0000), mm(-39.2000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-29.0000), mm(10.0000), mm(39.2000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(29.0000), mm(10.0000), mm(-39.2000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(29.0000), mm(10.0000), mm(39.2000)), 1)?;
    asm = asm.place("bearing_outer_race", Placement::at(mm(0.0000), mm(0.0000), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_inner_race", Placement::at(mm(0.0000), mm(0.0000), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(12.3000), mm(0.0000), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(8.6974), mm(8.6974), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(0.0000), mm(12.3000), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-8.6974), mm(8.6974), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-12.3000), mm(0.0000), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-8.6974), mm(-8.6974), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-0.0000), mm(-12.3000), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(8.6974), mm(-8.6974), mm(-33.5000)), 1)?;
    asm = asm.place("bearing_outer_race", Placement::at(mm(0.0000), mm(0.0000), mm(33.5000)), 1)?;
    asm = asm.place("bearing_inner_race", Placement::at(mm(0.0000), mm(0.0000), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(12.3000), mm(0.0000), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(8.6974), mm(8.6974), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(0.0000), mm(12.3000), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-8.6974), mm(8.6974), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-12.3000), mm(0.0000), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-8.6974), mm(-8.6974), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(-0.0000), mm(-12.3000), mm(33.5000)), 1)?;
    asm = asm.place("bearing_roller", Placement::at(mm(8.6974), mm(-8.6974), mm(33.5000)), 1)?;
    asm = asm.place("crank_journal", Placement::at(mm(0.0000), mm(0.0000), mm(-41.5000)), 1)?;
    asm = asm.place("crank_journal", Placement::at(mm(0.0000), mm(0.0000), mm(41.5000)), 1)?;
    asm = asm.place("crank_web", Placement::at(mm(0.0000), mm(0.0000), mm(-15.5000)), 1)?;
    asm = asm.place("crank_web", Placement::at(mm(0.0000), mm(0.0000), mm(15.5000)), 1)?;
    asm = asm.place("crankpin", Placement::at(mm(0.0000), mm(12.0000), mm(0.0000)), 1)?;
    asm = asm.place("flywheel", Placement::at(mm(0.0000), mm(0.0000), mm(-48.0000)), 1)?;
    asm = asm.place("flywheel_rim", Placement::at(mm(0.0000), mm(0.0000), mm(-48.0000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(15.5000), mm(0.0000), mm(-55.0000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(7.7500), mm(13.4234), mm(-55.0000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-7.7500), mm(13.4234), mm(-55.0000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-15.5000), mm(0.0000), mm(-55.0000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-7.7500), mm(-13.4234), mm(-55.0000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(7.7500), mm(-13.4234), mm(-55.0000)), 1)?;
    asm = asm.place("pulley_flange", Placement::at(mm(0.0000), mm(0.0000), mm(54.0000)), 1)?;
    asm = asm.place("front_pulley", Placement::at(mm(0.0000), mm(0.0000), mm(59.5000)), 1)?;
    asm = asm.place("pulley_flange", Placement::at(mm(0.0000), mm(0.0000), mm(65.0000)), 1)?;
    asm = asm.place("pulley_cap", Placement::at(mm(0.0000), mm(0.0000), mm(68.0000)), 1)?;
    asm = asm.place("conrod_big_end", Placement::at(mm(0.0000), mm(12.0000), mm(5.8000)).turned(-22.1625), 1)?;
    asm = asm.place("conrod_big_bushing", Placement::at(mm(0.0000), mm(12.0000), mm(5.8000)).turned(-22.1625), 1)?;
    asm = asm.place("conrod_shank", Placement::at(mm(0.0000), mm(12.0000), mm(5.8000)).turned(-22.1625), 1)?;
    asm = asm.place("conrod_small_end", Placement::at(mm(26.9906), mm(46.7492), mm(5.8000)).turned(-22.1625), 1)?;
    asm = asm.place("conrod_small_bushing", Placement::at(mm(26.9906), mm(46.7492), mm(5.8000)).turned(-22.1625), 1)?;
    asm = asm.place("conrod_cap_lug", Placement::at(mm(12.0395), mm(7.0959), mm(5.8000)).turned(-22.1625), 1)?;
    asm = asm.place("conrod_cap_lug", Placement::at(mm(-12.0395), mm(16.9041), mm(5.8000)).turned(-22.1625), 1)?;
    asm = asm.place("piston_crown", Placement::at(mm(32.6906), mm(56.6219), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("piston_skirt", Placement::at(mm(26.9906), mm(46.7492), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("piston_ring", Placement::at(mm(31.2906), mm(54.1970), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("piston_ring", Placement::at(mm(32.3906), mm(56.1022), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("piston_ring", Placement::at(mm(33.4906), mm(58.0075), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("wrist_pin", Placement::at(mm(26.9906), mm(46.7492), mm(5.8000)), 1)?;
    asm = asm.place("wrist_circlip", Placement::at(mm(26.9906), mm(46.7492), mm(-5.6000)), 1)?;
    asm = asm.place("wrist_circlip", Placement::at(mm(26.9906), mm(46.7492), mm(17.2000)), 1)?;
    asm = asm.place("conrod_big_end", Placement::at(mm(0.0000), mm(12.0000), mm(-5.8000)).turned(22.1625), 1)?;
    asm = asm.place("conrod_big_bushing", Placement::at(mm(0.0000), mm(12.0000), mm(-5.8000)).turned(22.1625), 1)?;
    asm = asm.place("conrod_shank", Placement::at(mm(0.0000), mm(12.0000), mm(-5.8000)).turned(22.1625), 1)?;
    asm = asm.place("conrod_small_end", Placement::at(mm(-26.9906), mm(46.7492), mm(-5.8000)).turned(22.1625), 1)?;
    asm = asm.place("conrod_small_bushing", Placement::at(mm(-26.9906), mm(46.7492), mm(-5.8000)).turned(22.1625), 1)?;
    asm = asm.place("conrod_cap_lug", Placement::at(mm(12.0395), mm(16.9041), mm(-5.8000)).turned(22.1625), 1)?;
    asm = asm.place("conrod_cap_lug", Placement::at(mm(-12.0395), mm(7.0959), mm(-5.8000)).turned(22.1625), 1)?;
    asm = asm.place("piston_crown", Placement::at(mm(-32.6906), mm(56.6219), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("piston_skirt", Placement::at(mm(-26.9906), mm(46.7492), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("piston_ring", Placement::at(mm(-31.2906), mm(54.1970), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("piston_ring", Placement::at(mm(-32.3906), mm(56.1022), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("piston_ring", Placement::at(mm(-33.4906), mm(58.0075), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("wrist_pin", Placement::at(mm(-26.9906), mm(46.7492), mm(-5.8000)), 1)?;
    asm = asm.place("wrist_circlip", Placement::at(mm(-26.9906), mm(46.7492), mm(-17.2000)), 1)?;
    asm = asm.place("wrist_circlip", Placement::at(mm(-26.9906), mm(46.7492), mm(5.6000)), 1)?;
    asm = asm.place("cyl_gasket", Placement::at(mm(19.2000), mm(33.2554), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cylinder_liner", Placement::at(mm(30.4000), mm(52.6543), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cyl_gasket", Placement::at(mm(41.6000), mm(72.0533), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(21.2500), mm(36.8061), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(23.8500), mm(41.3094), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(26.4500), mm(45.8127), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(29.0500), mm(50.3161), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(31.6500), mm(54.8194), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(34.2500), mm(59.3227), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(36.8500), mm(63.8261), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(39.4500), mm(68.3294), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cylinder_head", Placement::at(mm(45.7500), mm(79.2413), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_cover_gasket", Placement::at(mm(59.5000), mm(103.0570), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_cover", Placement::at(mm(61.8000), mm(107.0407), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("spark_plug_shell", Placement::at(mm(52.5000), mm(90.9327), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("spark_plug_ceramic", Placement::at(mm(58.7500), mm(101.7580), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("spark_plug_terminal", Placement::at(mm(63.0000), mm(109.1192), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(34.7785), mm(97.2382), mm(-11.7000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(50.9818), mm(119.7530), mm(-9.0750)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(66.8215), mm(78.7382), mm(-11.7000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(78.2182), mm(104.0280), mm(-9.0750)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(34.7785), mm(97.2382), mm(23.3000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(50.9818), mm(119.7530), mm(20.6750)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(66.8215), mm(78.7382), mm(23.3000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(78.2182), mm(104.0280), mm(20.6750)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_head_disc", Placement::at(mm(31.5005), mm(76.9605), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_stem", Placement::at(mm(43.4005), mm(97.5719), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_retainer", Placement::at(mm(45.7005), mm(101.5556), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("rocker_pillar", Placement::at(mm(43.5205), mm(95.5397), mm(17.3000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("rocker_arm", Placement::at(mm(48.5705), mm(104.2865), mm(10.3000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(40.4005), mm(92.3757), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(41.6005), mm(94.4542), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(42.8005), mm(96.5327), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_head_disc", Placement::at(mm(50.8995), mm(65.7605), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_stem", Placement::at(mm(62.7995), mm(86.3719), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_retainer", Placement::at(mm(65.0995), mm(90.3556), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("rocker_pillar", Placement::at(mm(60.9795), mm(85.4597), mm(17.3000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("rocker_arm", Placement::at(mm(66.0295), mm(94.2065), mm(10.3000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(59.7995), mm(81.1757), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(60.9995), mm(83.2542), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(62.1995), mm(85.3327), mm(5.8000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("pushrod_tube", Placement::at(mm(25.3038), mm(55.8275), mm(35.5000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("pushrod", Placement::at(mm(25.3038), mm(55.8275), mm(35.5000)).tilted(-60.0000).rolled(90.0000), 1)?;
    asm = asm.place("cyl_gasket", Placement::at(mm(-19.2000), mm(33.2554), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cylinder_liner", Placement::at(mm(-30.4000), mm(52.6543), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cyl_gasket", Placement::at(mm(-41.6000), mm(72.0533), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-21.2500), mm(36.8061), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-23.8500), mm(41.3094), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-26.4500), mm(45.8127), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-29.0500), mm(50.3161), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-31.6500), mm(54.8194), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-34.2500), mm(59.3227), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-36.8500), mm(63.8261), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cooling_fin", Placement::at(mm(-39.4500), mm(68.3294), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("cylinder_head", Placement::at(mm(-45.7500), mm(79.2413), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_cover_gasket", Placement::at(mm(-59.5000), mm(103.0570), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_cover", Placement::at(mm(-61.8000), mm(107.0407), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("spark_plug_shell", Placement::at(mm(-52.5000), mm(90.9327), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("spark_plug_ceramic", Placement::at(mm(-58.7500), mm(101.7580), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("spark_plug_terminal", Placement::at(mm(-63.0000), mm(109.1192), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(-34.7785), mm(97.2382), mm(-23.3000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-50.9818), mm(119.7530), mm(-20.6750)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(-66.8215), mm(78.7382), mm(-23.3000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-78.2182), mm(104.0280), mm(-20.6750)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(-34.7785), mm(97.2382), mm(11.7000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-50.9818), mm(119.7530), mm(9.0750)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("head_stud_nut", Placement::at(mm(-66.8215), mm(78.7382), mm(11.7000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-78.2182), mm(104.0280), mm(9.0750)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_head_disc", Placement::at(mm(-31.5005), mm(76.9605), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_stem", Placement::at(mm(-43.4005), mm(97.5719), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_retainer", Placement::at(mm(-45.7005), mm(101.5556), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("rocker_pillar", Placement::at(mm(-43.5205), mm(95.5397), mm(5.7000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("rocker_arm", Placement::at(mm(-48.5705), mm(104.2865), mm(-1.3000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(-40.4005), mm(92.3757), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(-41.6005), mm(94.4542), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(-42.8005), mm(96.5327), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_head_disc", Placement::at(mm(-50.8995), mm(65.7605), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_stem", Placement::at(mm(-62.7995), mm(86.3719), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_retainer", Placement::at(mm(-65.0995), mm(90.3556), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("rocker_pillar", Placement::at(mm(-60.9795), mm(85.4597), mm(5.7000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("rocker_arm", Placement::at(mm(-66.0295), mm(94.2065), mm(-1.3000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(-59.7995), mm(81.1757), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(-60.9995), mm(83.2542), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("valve_spring_coil", Placement::at(mm(-62.1995), mm(85.3327), mm(-5.8000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("pushrod_tube", Placement::at(mm(-25.3038), mm(55.8275), mm(35.5000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("pushrod", Placement::at(mm(-25.3038), mm(55.8275), mm(35.5000)).tilted(-60.0000).rolled(-90.0000), 1)?;
    asm = asm.place("timing_gear_crank", Placement::at(mm(0.0000), mm(0.0000), mm(44.0000)), 1)?;
    asm = asm.place("timing_gear_cam", Placement::at(mm(0.0000), mm(35.0000), mm(44.0000)), 1)?;
    asm = asm.place("camshaft", Placement::at(mm(0.0000), mm(35.0000), mm(42.0000)), 1)?;
    asm = asm.place("cam_lobe", Placement::at(mm(0.0000), mm(35.0000), mm(37.9000)), 1)?;
    asm = asm.place("cam_lobe", Placement::at(mm(0.0000), mm(35.0000), mm(38.9000)), 1)?;
    asm = asm.place("cam_lobe", Placement::at(mm(0.0000), mm(35.0000), mm(39.9000)), 1)?;
    asm = asm.place("cam_lobe", Placement::at(mm(0.0000), mm(35.0000), mm(40.9000)), 1)?;
    asm = asm.place("timing_cover", Placement::at(mm(0.0000), mm(0.0000), mm(49.5000)), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(11.6000), mm(0.0000), mm(44.0000)), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(8.2024), mm(8.2024), mm(44.0000)).turned(45.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(0.0000), mm(11.6000), mm(44.0000)).turned(90.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-8.2024), mm(8.2024), mm(44.0000)).turned(135.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-11.6000), mm(0.0000), mm(44.0000)).turned(180.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-8.2024), mm(-8.2024), mm(44.0000)).turned(225.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-0.0000), mm(-11.6000), mm(44.0000)).turned(270.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(8.2024), mm(-8.2024), mm(44.0000)).turned(315.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(21.0000), mm(35.0000), mm(44.0000)), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(18.1865), mm(45.5000), mm(44.0000)).turned(30.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(10.5000), mm(53.1865), mm(44.0000)).turned(60.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(0.0000), mm(56.0000), mm(44.0000)).turned(90.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-10.5000), mm(53.1865), mm(44.0000)).turned(120.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-18.1865), mm(45.5000), mm(44.0000)).turned(150.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-21.0000), mm(35.0000), mm(44.0000)).turned(180.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-18.1865), mm(24.5000), mm(44.0000)).turned(210.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-10.5000), mm(16.8135), mm(44.0000)).turned(240.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(-0.0000), mm(14.0000), mm(44.0000)).turned(270.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(10.5000), mm(16.8135), mm(44.0000)).turned(300.0000), 1)?;
    asm = asm.place("gear_tooth", Placement::at(mm(18.1865), mm(24.5000), mm(44.0000)).turned(330.0000), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-21.0000), mm(-21.0000), mm(53.4000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(21.0000), mm(-21.0000), mm(53.4000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-22.0000), mm(14.0000), mm(53.4000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(22.0000), mm(14.0000), mm(53.4000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(-19.0000), mm(46.0000), mm(53.4000)), 1)?;
    asm = asm.place("socket_bolt", Placement::at(mm(19.0000), mm(46.0000), mm(53.4000)), 1)?;
    asm = asm.place("intake_plenum", Placement::at(mm(0.0000), mm(96.0000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("throttle_body", Placement::at(mm(0.0000), mm(110.5000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("velocity_stack", Placement::at(mm(0.0000), mm(122.5000), mm(0.0000)).tilted(-90.0000), 1)?;
    asm = asm.place("exhaust_flange", Placement::at(mm(70.4317), mm(64.9913), mm(5.8000)).tilted(30.0000).rolled(90.0000), 1)?;
    asm = asm.place("exhaust_pipe", Placement::at(mm(82.1231), mm(58.2413), mm(5.8000)).tilted(30.0000).rolled(90.0000), 1)?;
    asm = asm.place("muffler_can", Placement::at(mm(105.0727), mm(44.9913), mm(5.8000)).tilted(30.0000).rolled(90.0000), 1)?;
    asm = asm.place("muffler_cap", Placement::at(mm(120.2282), mm(36.2413), mm(5.8000)).tilted(30.0000).rolled(90.0000), 1)?;
    asm = asm.place("exhaust_flange", Placement::at(mm(-70.4317), mm(64.9913), mm(-5.8000)).tilted(30.0000).rolled(-90.0000), 1)?;
    asm = asm.place("exhaust_pipe", Placement::at(mm(-82.1231), mm(58.2413), mm(-5.8000)).tilted(30.0000).rolled(-90.0000), 1)?;
    asm = asm.place("muffler_can", Placement::at(mm(-105.0727), mm(44.9913), mm(-5.8000)).tilted(30.0000).rolled(-90.0000), 1)?;
    asm = asm.place("muffler_cap", Placement::at(mm(-120.2282), mm(36.2413), mm(-5.8000)).tilted(30.0000).rolled(-90.0000), 1)?;
    Ok(asm)
}
