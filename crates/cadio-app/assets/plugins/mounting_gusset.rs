//! @cadio-feature
//! type_id: cadio.dsl/mounting_gusset
//! version: 1.0.0
//! display_name: Mounting Gusset
//! category: structural
//! summary: Parametric right-angle structural gusset bracket with angled stiffening rib and mounting holes.
//!
//! @param base_length | Base Length | length | min=25 | max=200 | default=52 | unit=mm | Overall horizontal base length along X
//! @param base_width | Base Width | length | min=16 | max=150 | default=32 | unit=mm | Bracket extrusion width along Y
//! @param flange_thickness | Flange Thickness | length | min=2 | max=20 | default=6 | unit=mm | Wall and base plate thickness
//! @param wall_height | Wall Height | length | min=20 | max=180 | default=44 | unit=mm | Vertical mounting wall height along Z
//! @param rib_thickness | Rib Thickness | length | min=2 | max=24 | default=6 | unit=mm | Central triangular gusset rib thickness along Y
//! @param rib_angle | Rib Bevel Angle | angle | min=25 | max=65 | default=45 | unit=deg | Gusset diagonal slope angle from horizontal
//! @param bolt_count | Base Bolt Holes | count | min=1 | max=4 | default=2 | unit=ea | Number of M4 base mounting holes along Y
//! @param lightening_hole | Wall Bolt Hole | bool | default=true | Include upper vertical wall clearance mounting hole

#[param(range = 25.0..=200.0)]
const base_length: f64 = 52.0;
#[param(range = 16.0..=150.0)]
const base_width: f64 = 32.0;
#[param(range = 2.0..=20.0)]
const flange_thickness: f64 = 6.0;
#[param(range = 20.0..=180.0)]
const wall_height: f64 = 44.0;
#[param(range = 2.0..=24.0)]
const rib_thickness: f64 = 6.0;
#[param(range = 25.0..=65.0)]
const rib_angle: f64 = 45.0;
#[param(range = 1..=4)]
const bolt_count: i64 = 2;
const lightening_hole: bool = true;

pub fn mounting_gusset() -> Part {
    // 1. Right-angle L-bracket extrusion on XZ (`v = -z` so base sits at z = 0 and wall rises along +Z).
    let l_profile = Sketch::on(Plane::XZ)
        .closed_loop(vec![
            [0.0, -wall_height],
            [flange_thickness, -wall_height],
            [flange_thickness, -flange_thickness],
            [base_length, -flange_thickness],
            [base_length, 0.0],
            [0.0, 0.0],
        ])
        .extrude_symmetric(mm(base_width));

    // 2. Central triangular stiffening rib driven by `rib_angle`, overlapped cleanly into the inner L-corner.
    let inner_h = wall_height - flange_thickness;
    let max_rib_x = base_length - flange_thickness - 10.0;
    let raw_rib_z = inner_h * 0.72;
    let tan_a = rib_angle.to_radians().tan();
    let rib_x_from_z = raw_rib_z / tan_a;
    let rib_x = if rib_x_from_z < max_rib_x {
        rib_x_from_z
    } else {
        max_rib_x
    };
    let rib_z = rib_x * tan_a;
    let inset = flange_thickness * 0.5;
    let eff_rib_t = if rib_thickness < base_width - 2.0 {
        rib_thickness
    } else {
        base_width - 2.0
    };

    let rib_profile = Sketch::on(Plane::XZ)
        .closed_loop(vec![
            [inset, -(flange_thickness + rib_z)],
            [flange_thickness, -(flange_thickness + rib_z)],
            [flange_thickness + rib_x, -flange_thickness],
            [flange_thickness + rib_x, -inset],
            [inset, -inset],
        ])
        .extrude_symmetric(mm(eff_rib_t));

    let core_id = if bolt_count == 0 && !lightening_hole {
        "gusset"
    } else {
        "gusset_core"
    };
    let mut part = Part::new("mounting_gusset")
        .sketch("l_bracket", l_profile)
        .sketch("rib", rib_profile)
        .union(core_id, "l_bracket", "rib");

    // 3. Base flange M4 clearance bolt holes (`bolt_count` spaced cleanly along Y on the front pad).
    let hole_r = 2.1;
    let hole_x = base_length - 5.0;
    let hole_h = flange_thickness + 4.0;
    let hole_z = flange_thickness * 0.5;
    let mut current = core_id.to_string();

    for i in 0..bolt_count {
        let hole_y = if bolt_count == 1 {
            0.0
        } else {
            let margin = 4.5;
            let span = base_width - 2.0 * margin;
            let frac = (i as f64) / ((bolt_count - 1) as f64);
            -0.5 * span + frac * span
        };
        let tool_id = format!("base_bolt_{i}");
        let place_id = format!("base_bolt_place_{i}");
        let cut_id = if i == bolt_count - 1 && !lightening_hole {
            "gusset".to_string()
        } else {
            format!("after_bolt_{i}")
        };
        part = part
            .cylinder(&tool_id, hole_r, hole_h)
            .place_feature(&place_id, &tool_id, Placement::at(mm(hole_x), mm(hole_y), mm(hole_z)))
            .cut(&cut_id, &current, &tool_id);
        current = cut_id;
    }

    // 4. Optional horizontal clearance bolt hole through the upper vertical mounting wall.
    if lightening_hole {
        let wall_hole_z = wall_height - 5.5;
        part = part
            .cylinder("wall_bolt", 2.5, flange_thickness + 4.0)
            .place_feature(
                "wall_bolt_place",
                "wall_bolt",
                Placement::at(mm(flange_thickness * 0.5), mm(0.0), mm(wall_hole_z)).rolled(90.0),
            )
            .cut("gusset", &current, "wall_bolt");
    }

    part
}
