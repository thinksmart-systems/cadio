//! @cadio-feature
//! type_id: cadio.dsl/living_hinge_tab
//! version: 1.0.0
//! display_name: Living Hinge Tab
//! category: enclosures
//! summary: Compliant polymer living-hinge strap connecting two mounting leaves across a thinned flexure web with optional relief cutouts and M3 holes.
//!
//! @param leaf_length | Leaf Length | length | min=10 | max=50 | default=20 | unit=mm | Mounting leaf length along X on each side of the hinge bridge
//! @param leaf_thickness | Leaf Thickness | length | min=2 | max=10 | default=4 | unit=mm | Rigid mounting leaf thickness along Z
//! @param hinge_width | Hinge Width | length | min=14 | max=80 | default=32 | unit=mm | Overall strap extrusion width along Y
//! @param hinge_gap | Flex Bridge Span | length | min=2 | max=16 | default=5 | unit=mm | Thinned central flexure bridge length along X
//! @param web_thickness | Flex Web Thickness | length | min=0.6 | max=2.5 | default=1 | unit=mm | Compliant hinge web thickness along Z
//! @param relief_slots | Flex Relief Slots | bool | default=true | Cut twin central cutouts through the flex web to lower bending stiffness
//! @param mounting_holes | Leaf M3 Holes | bool | default=true | Drill two M3 mounting holes in each rigid leaf (4 total)
//!
//! @require leaf_thickness - web_thickness >= 1.0 | Leaf thickness must exceed flex web thickness by at least 1 mm
//! @require if relief_slots: hinge_width >= 20.0 | Hinge width must be at least 20 mm when flex relief slots are enabled

#[param(range = 10.0..=50.0)]
const leaf_length: f64 = 20.0;
#[param(range = 2.0..=10.0)]
const leaf_thickness: f64 = 4.0;
#[param(range = 14.0..=80.0)]
const hinge_width: f64 = 32.0;
#[param(range = 2.0..=16.0)]
const hinge_gap: f64 = 5.0;
#[param(range = 0.6..=2.5)]
const web_thickness: f64 = 1.0;
const relief_slots: bool = true;
const mounting_holes: bool = true;

pub fn living_hinge_tab() -> Part {
    // 1. Single stepped 2D profile on Plane::XZ (`u = x`, `v = -z`):
    //    flush bottom plane at z = 0 with a recessed top channel leaving `web_thickness` in the center.
    let half_gap = hinge_gap * 0.5;
    let outer_x = half_gap + leaf_length;
    let hinge_profile = Sketch::on(Plane::XZ)
        .closed_loop(vec![
            [-outer_x, -leaf_thickness],
            [-half_gap, -leaf_thickness],
            [-half_gap, -web_thickness],
            [half_gap, -web_thickness],
            [half_gap, -leaf_thickness],
            [outer_x, -leaf_thickness],
            [outer_x, 0.0],
            [-outer_x, 0.0],
        ])
        .extrude_symmetric(mm(hinge_width));

    let base_id = if !relief_slots && !mounting_holes {
        "living_hinge_tab"
    } else {
        "hinge_body"
    };
    let mut part = Part::new("living_hinge_tab").sketch(base_id, hinge_profile);
    let mut current = base_id.to_string();

    // 2. Optional twin flexure relief cutouts splitting the bridge into three compliant straps.
    if relief_slots {
        let cut_w = hinge_width * 0.18;
        let cut_y = hinge_width * 0.19;
        let cut_x = hinge_gap + 1.2;
        let cut_h = leaf_thickness + 4.0;
        let pos_id = "after_relief_pos";
        let neg_id = if mounting_holes {
            "after_relief_neg"
        } else {
            "living_hinge_tab"
        };
        part = part
            .box_(
                "relief_pos",
                mm(cut_x),
                mm(cut_w),
                mm(cut_h * 0.5),
                mm(cut_h * 0.5),
            )
            .place_feature(
                "relief_pos_place",
                "relief_pos",
                Placement::at(mm(0.0), mm(cut_y), mm(leaf_thickness * 0.5)),
            )
            .cut(pos_id, &current, "relief_pos")
            .box_(
                "relief_neg",
                mm(cut_x),
                mm(cut_w),
                mm(cut_h * 0.5),
                mm(cut_h * 0.5),
            )
            .place_feature(
                "relief_neg_place",
                "relief_neg",
                Placement::at(mm(0.0), mm(-cut_y), mm(leaf_thickness * 0.5)),
            )
            .cut(neg_id, pos_id, "relief_neg");
        current = neg_id.to_string();
    }

    // 3. Optional four M3 leaf mounting clearance holes (`r = 1.7 mm`).
    if mounting_holes {
        let hx = half_gap + leaf_length * 0.5;
        let hy = hinge_width * 0.5 - 5.0;
        let hole_h = leaf_thickness + 4.0;
        let hole_z = leaf_thickness * 0.5;
        let pts = [(-hx, -hy), (-hx, hy), (hx, -hy), (hx, hy)];
        for (idx, pos) in pts.iter().enumerate() {
            let tool_id = format!("leaf_hole_{idx}");
            let place_id = format!("leaf_hole_place_{idx}");
            let cut_id = if idx == 3 {
                "living_hinge_tab".to_string()
            } else {
                format!("after_leaf_hole_{idx}")
            };
            part = part
                .cylinder(&tool_id, 1.7, hole_h)
                .place_feature(
                    &place_id,
                    &tool_id,
                    Placement::at(mm(pos.0), mm(pos.1), mm(hole_z)),
                )
                .cut(&cut_id, &current, &tool_id);
            current = cut_id;
        }
    }

    part
}
