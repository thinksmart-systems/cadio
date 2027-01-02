//! @cadio-feature
//! type_id: cadio.dsl/dovetail_slide
//! version: 1.0.0
//! display_name: Dovetail Slide
//! category: mechanical
//! summary: Precision linear dovetail guideway rail or mating female carriage block with configurable dovetail angle, mounting holes, and gib lock bore.
//!
//! @param base_width | Base Width | length | min=20 | max=110 | default=44 | unit=mm | Overall base or carriage block width along X
//! @param dovetail_width | Dovetail Width | length | min=10 | max=64 | default=22 | unit=mm | Wide-edge width of the trapezoidal dovetail tongue or slot
//! @param dovetail_height | Dovetail Height | length | min=4 | max=24 | default=8 | unit=mm | Axial depth of the dovetail profile along Z
//! @param base_thickness | Base Thickness | length | min=4 | max=24 | default=7 | unit=mm | Solid backing thickness beneath the dovetail along Z
//! @param dovetail_angle | Dovetail Angle | angle | min=45 | max=75 | default=60 | unit=deg | Included flank angle of the dovetail undercut from horizontal
//! @param slide_length | Slide Length | length | min=20 | max=160 | default=60 | unit=mm | Extruded linear travel length along Y
//! @param female_carriage | Female Carriage | bool | default=false | Generate mating female dovetail carriage saddle instead of male rail
//! @param mounting_holes | Mounting Holes | bool | default=true | Drill evenly spaced M4 center mounting clearance holes along the slide
//! @param hole_count | Mounting Hole Count | count | min=2 | max=4 | default=2 | unit=ea | Number of linear M4 mounting holes when Mounting Holes is enabled
//! @param lock_bore | Gib Lock Bore | bool | default=true | Drill a transverse M4 locking screw bore through the side cheek
//!
//! @require base_width - dovetail_width >= 10.0 | Base width must exceed dovetail width by at least 10 mm for cheek walls
//! @require dovetail_width - 2.0 * dovetail_height / tan(to_rad(dovetail_angle)) >= 4.0 | Dovetail neck width must stay at least 4 mm wide
//! @require if mounting_holes: slide_length >= hole_count * 12.0 | Slide length is too short for the requested mounting hole count
//! @require if lock_bore: base_thickness >= 5.0 | Base thickness must be at least 5 mm when transverse lock bore is enabled

#[param(range = 20.0..=110.0)]
const base_width: f64 = 44.0;
#[param(range = 10.0..=64.0)]
const dovetail_width: f64 = 22.0;
#[param(range = 4.0..=24.0)]
const dovetail_height: f64 = 8.0;
#[param(range = 4.0..=24.0)]
const base_thickness: f64 = 7.0;
#[param(range = 45.0..=75.0)]
const dovetail_angle: f64 = 60.0;
#[param(range = 20.0..=160.0)]
const slide_length: f64 = 60.0;
const female_carriage: bool = false;
const mounting_holes: bool = true;
#[param(range = 2..=4)]
const hole_count: i64 = 2;
const lock_bore: bool = true;

pub fn dovetail_slide() -> Part {
    // 1. Single closed 2D dovetail cross-section on Plane::XZ (`u = x`, `v = -z`).
    let half_base = base_width * 0.5;
    let half_dt = dovetail_width * 0.5;
    let dx = dovetail_height / dovetail_angle.to_radians().tan();
    let half_neck = half_dt - dx;
    let total_h = base_thickness + dovetail_height;

    let pts = if female_carriage {
        // Female saddle block: solid back on z = 0..base_thickness with recessed dovetail channel opening upward (+Z).
        vec![
            [-half_base, -total_h],
            [-half_neck, -total_h],
            [-half_dt, -base_thickness],
            [half_dt, -base_thickness],
            [half_neck, -total_h],
            [half_base, -total_h],
            [half_base, 0.0],
            [-half_base, 0.0],
        ]
    } else {
        // Male rail: base flange on z = 0..base_thickness with proud dovetail tongue rising to total_h.
        vec![
            [-half_base, -base_thickness],
            [-half_neck, -base_thickness],
            [-half_dt, -total_h],
            [half_dt, -total_h],
            [half_neck, -base_thickness],
            [half_base, -base_thickness],
            [half_base, 0.0],
            [-half_base, 0.0],
        ]
    };

    let slide_profile = Sketch::on(Plane::XZ)
        .closed_loop(pts)
        .extrude_symmetric(mm(slide_length));

    let base_id = if !mounting_holes && !lock_bore {
        "dovetail_slide"
    } else {
        "slide_body"
    };
    let mut part = Part::new("dovetail_slide").sketch(base_id, slide_profile);
    let mut current = base_id.to_string();

    // 2. Optional linear array of centered M4 mounting clearance holes (`r = 2.1 mm`).
    if mounting_holes {
        let hole_h = total_h + 4.0;
        let hole_z = total_h * 0.5;
        let margin = 9.0;
        let span = slide_length - 2.0 * margin;

        for i in 0..hole_count {
            let frac = (i as f64) / ((hole_count - 1) as f64);
            let hy = -0.5 * span + frac * span;
            let tool_id = format!("mount_{i}");
            let place_id = format!("mount_place_{i}");
            let cut_id = if i == hole_count - 1 && !lock_bore {
                "dovetail_slide".to_string()
            } else {
                format!("after_mount_{i}")
            };
            part = part
                .cylinder(&tool_id, 2.1, hole_h)
                .place_feature(
                    &place_id,
                    &tool_id,
                    Placement::at(mm(0.0), mm(hy), mm(hole_z)),
                )
                .cut(&cut_id, &current, &tool_id);
            current = cut_id;
        }
    }

    // 3. Optional transverse M4 gib-lock / stop-pin bore through the +X side wall
    //    (positioned strictly in the solid +X base cheek so it never collides with x = 0 holes
    //    and enters orthogonally through the flat vertical side wall).
    if lock_bore {
        let lock_z = base_thickness * 0.5;
        let wall_x = half_base;
        let tool_len = (half_base - half_dt) * 1.1;
        part = part
            .cylinder("lock_tool", 2.0, tool_len)
            .place_feature(
                "lock_place",
                "lock_tool",
                Placement::at(mm(wall_x), mm(0.0), mm(lock_z)).rolled(90.0),
            )
            .cut("dovetail_slide", &current, "lock_tool");
    }

    part
}
