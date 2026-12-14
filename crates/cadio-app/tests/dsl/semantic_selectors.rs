//! End-to-end DSL parametric resize tests with semantic topology selectors.

use std::f64::consts::PI;

use cadio_app::session::program::replay;
use cadio_app::session::{ParamCheck, Registry, Session, builtin};
use cadio_design::eval_rust_dsl;

fn replay_dsl(source: &str) -> Session {
    let evaluated = eval_rust_dsl(source).expect("evaluate Rust DSL");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    replay(&registry, &evaluated.document).expect("replay evaluated document")
}

#[test]
fn parametric_box_resize_preserves_semantic_vertical_fillet() {
    let template = |width: f64| {
        format!(
            r#"
use cadio_design::{{Part, edges, mm}};

pub fn housing() -> Part {{
    let w = {width:.1};
    Part::new("housing")
        .box_("base", w, 10.0, 2.0, 2.0)
        .fillet("round", "base", edges().vertical().convex(), mm(2.0))
}}
"#
        )
    };

    for width in [20.0, 32.0] {
        let session = replay_dsl(&template(width));
        let feature = session
            .features()
            .iter()
            .find(|f| !f.suppressed && f.body.is_some())
            .expect("active solid feature");
        let body = feature.body.as_ref().expect("body");
        let expected = width * 10.0 * 4.0 - (4.0 - PI) * 2.0 * 2.0 * 4.0;
        let actual = cadio_kernel::mass::volume(body);
        assert!(
            (actual - expected).abs() < 1e-3,
            "width={width}: expected volume {expected}, got {actual}"
        );
    }
}

#[test]
fn parametric_plate_resize_preserves_seam_of_bore_fillet() {
    let template = |width: f64| {
        format!(
            r#"
use cadio_design::{{Part, edges, mm}};

pub fn flange() -> Part {{
    let w = {width:.1};
    Part::new("flange")
        .box_("plate", w, 16.0, 2.0, 2.0)
        .cylinder("bore", 3.0, 12.0)
        .cut("bored", "plate", "bore")
        .fillet("bore_rim", "bored", edges().seam_of("bore"), mm(0.5))
}}
"#
        )
    };

    let vol_24 = {
        let session = replay_dsl(&template(24.0));
        let body = session
            .features()
            .iter()
            .find(|f| !f.suppressed && f.body.is_some())
            .and_then(|f| f.body.as_ref())
            .expect("bored filleted plate at w=24");
        cadio_kernel::mass::volume(body)
    };

    let vol_34 = {
        let session = replay_dsl(&template(34.0));
        let body = session
            .features()
            .iter()
            .find(|f| !f.suppressed && f.body.is_some())
            .and_then(|f| f.body.as_ref())
            .expect("bored filleted plate at w=34");
        cadio_kernel::mass::volume(body)
    };

    // Increasing plate width by +10 mm adds exactly 10 * 16 * 4 = 640 mm^3 while preserving
    // the exact bore and both bore-rim fillets without any raw entity ID updates.
    let delta = vol_34 - vol_24;
    assert!(
        (delta - 640.0).abs() < 1e-2,
        "expected volume delta 640.0 after +10mm resize, got {delta} (v24={vol_24}, v34={vol_34})"
    );
}

#[test]
fn session_replay_registers_named_edit_origins_for_downstream_created_by() {
    let source = r#"
use cadio_design::{Part, edges, faces, mm};

pub fn bevel_part() -> Part {
    Part::new("bevel_part")
        .box_("plate", 24.0, 16.0, 2.0, 2.0)
        .chamfer("bevel", "plate", edges().vertical(), mm(1.5))
        .draft("taper", "plate", faces().created_by("bevel"), "xy", "z", 1.0)
}
"#;
    let session = replay_dsl(source);
    let body = session
        .features()
        .iter()
        .find(|f| !f.suppressed && f.body.is_some())
        .and_then(|f| f.body.as_ref())
        .expect("replayed beveled and drafted plate");
    assert!(cadio_kernel::mass::volume(body) > 0.0);
}
