//! Cadio Showcase: Welded Tubular Robot Chassis (`Weldment::build`)
//!
//! Demonstrates structural weldment modeling in Cadio Rust DSL:
//! - 40x40x3 mm SHS square-tube perimeter frame with 45-degree mitered corners
//! - 30x30x2.5 mm SHS butt-joined internal cross-members
//! - 28x2.5 mm CHS roll-bar uprights with end caps, 24x2.5 mm CHS saddle-coped crossbar,
//!   and 22x2.5 mm CHS oblique-coped diagonal stays
//! - 4 triangular corner gussets and 2 motor-mount base plates
//! - Semantic AWS A2.4 weld callouts persisted in `.cadio` and surfaced in `observe.facts`
//!
//! Verified with:
//! `cadio eval examples/showcase/robot_chassis_weldment.rs --strict-interference --strict-connectivity`

use cadio_design::prelude::*;

pub fn robot_chassis_weldment() -> Weldment {
    Weldment::build("robot_chassis", |w| {
        w.material(Material::CastIron);

        let perimeter_tube = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let cross_tube = Profile::square_tube(30.0.mm(), 2.5.mm(), 0.0.mm());
        let post_tube = Profile::round_tube(30.0.mm(), 2.5.mm());
        let front_post_tube = Profile::square_tube(24.0.mm(), 2.5.mm(), 0.0.mm());
        let crossbar_tube = Profile::round_tube(20.0.mm(), 2.0.mm());
        let stay_tube = Profile::round_tube(18.0.mm(), 2.0.mm());

        // 1. 40x40x3 SHS perimeter rails with 45-degree mitered corners
        let front_rail = w.member("front_rail", &perimeter_tube, [0.0, 0.0, 0.0], [440.0, 0.0, 0.0]);
        let rear_rail = w.member("rear_rail", &perimeter_tube, [0.0, 320.0, 0.0], [440.0, 320.0, 0.0]);
        let left_rail = w.member("left_rail", &perimeter_tube, [0.0, 0.0, 0.0], [0.0, 320.0, 0.0]);
        let right_rail = w.member("right_rail", &perimeter_tube, [440.0, 0.0, 0.0], [440.0, 320.0, 0.0]);

        w.trim(&front_rail, &left_rail, JointKind::Miter);
        w.trim(&front_rail, &right_rail, JointKind::Miter);
        w.trim(&rear_rail, &left_rail, JointKind::Miter);
        w.trim(&rear_rail, &right_rail, JointKind::Miter);

        // 2. Butt-joined 30x30x2.5 SHS cross-members
        let cross_front = w.member("cross_front", &cross_tube, [0.0, 110.0, 0.0], [440.0, 110.0, 0.0]);
        let cross_rear = w.member("cross_rear", &cross_tube, [0.0, 210.0, 0.0], [440.0, 210.0, 0.0]);

        w.trim(&cross_front, &left_rail, JointKind::Butt);
        w.trim(&cross_front, &right_rail, JointKind::Butt);
        w.trim(&cross_rear, &left_rail, JointKind::Butt);
        w.trim(&cross_rear, &right_rail, JointKind::Butt);

        // 3. Roll-bar uprights (CHS 30x2.5) with top end caps
        let post_left = w.member("post_left", &post_tube, [0.0, 210.0, 20.0], [0.0, 210.0, 220.0]);
        let post_right = w.member_rolled("post_right", &post_tube, [440.0, 210.0, 20.0], [440.0, 210.0, 220.0], 180.0.deg());
        let _cap_left = w.end_cap("cap_left", [0.0, 210.0, 220.0], [0.0, 0.0, 1.0], 30.0.mm(), 30.0.mm(), 4.0.mm());
        let _cap_right = w.end_cap("cap_right", [440.0, 210.0, 220.0], [0.0, 0.0, 1.0], 30.0.mm(), 30.0.mm(), 4.0.mm());

        // 4. Saddle-coped roll-bar crossbars (CHS 20x2) and side bumper stays (CHS 18x2)
        let crossbar_left = w.member("crossbar_left", &crossbar_tube, [0.0, 210.0, 195.0], [220.0, 210.0, 195.0]);
        w.trim(&crossbar_left, &post_left, JointKind::Cope);

        let crossbar_right = w.member("crossbar_right", &crossbar_tube, [440.0, 210.0, 195.0], [220.0, 210.0, 195.0]);
        w.trim(&crossbar_right, &post_right, JointKind::Cope);

        let front_post_left = w.member("front_post_left", &front_post_tube, [0.0, 60.0, 20.0], [0.0, 60.0, 125.0]);
        let front_post_right = w.member("front_post_right", &front_post_tube, [440.0, 60.0, 20.0], [440.0, 60.0, 125.0]);

        let stay_left = w.member("stay_left", &stay_tube, [0.0, 210.0, 105.0], [0.0, 60.0, 105.0]);
        w.trim(&stay_left, &front_post_left, JointKind::Butt);
        w.trim(&stay_left, &post_left, JointKind::Cope);

        let stay_right = w.member("stay_right", &stay_tube, [440.0, 210.0, 105.0], [440.0, 60.0, 105.0]);
        w.trim(&stay_right, &front_post_right, JointKind::Butt);
        w.trim(&stay_right, &post_right, JointKind::Cope);

        // 5. Four triangular corner gussets
        let gusset_fl = w.gusset("gusset_fl", [20.0, 20.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 45.0.mm(), 45.0.mm(), 5.0.mm());
        let _gusset_fr = w.gusset("gusset_fr", [420.0, 20.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 45.0.mm(), 45.0.mm(), 5.0.mm());
        let _gusset_rl = w.gusset("gusset_rl", [20.0, 300.0, 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], 45.0.mm(), 45.0.mm(), 5.0.mm());
        let _gusset_rr = w.gusset("gusset_rr", [420.0, 300.0, 0.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], 45.0.mm(), 45.0.mm(), 5.0.mm());

        // 6. Two motor-mount base plates bridging the cross-members
        w.material(Material::Aluminum);
        let motor_plate_left = w.base_plate("motor_plate_left", [110.0, 160.0, 15.0], [0.0, 0.0, 1.0], 110.0.mm(), 130.0.mm(), 6.0.mm());
        let _motor_plate_right = w.base_plate("motor_plate_right", [330.0, 160.0, 15.0], [0.0, 0.0, 1.0], 110.0.mm(), 130.0.mm(), 6.0.mm());

        // 7. Semantic AWS A2.4 weld callouts
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Groove,
            size_mm: 4.0,
            pitch_mm: None,
            length_mm: None,
            all_around: true,
            field_weld: false,
            target_bodies: vec![front_rail.id().to_owned(), left_rail.id().to_owned()],
            anchor_edge: Some("miter_fl".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 3.0,
            pitch_mm: None,
            length_mm: None,
            all_around: true,
            field_weld: false,
            target_bodies: vec![cross_front.id().to_owned(), left_rail.id().to_owned()],
            anchor_edge: Some("butt_cross_fl".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 3.0,
            pitch_mm: None,
            length_mm: None,
            all_around: true,
            field_weld: false,
            target_bodies: vec![crossbar_left.id().to_owned(), post_left.id().to_owned()],
            anchor_edge: Some("cope_crossbar_l".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 3.0,
            pitch_mm: Some(40.0),
            length_mm: Some(25.0),
            all_around: false,
            field_weld: false,
            target_bodies: vec![gusset_fl.id().to_owned(), front_rail.id().to_owned()],
            anchor_edge: Some("gusset_fl_seam".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 4.0,
            pitch_mm: None,
            length_mm: None,
            all_around: false,
            field_weld: false,
            target_bodies: vec![motor_plate_left.id().to_owned(), cross_front.id().to_owned()],
            anchor_edge: Some("motor_plate_l_front".to_owned()),
        });
    })
}
