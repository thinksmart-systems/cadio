//! Integration tests for Phase 1 DSL ergonomics:
//! - Pure private helper functions with parameters + user structs + TrackedScalar propagation
//! - `if / else` expressions + comparison & short-circuit logical operators
//! - Typed `Angle` + `LengthExt` / `AngleExt` + `IntoMm` / `IntoDeg`
//! - `Material` enum, 1-arg `.material(mat)` / `.with_material(mat)`
//! - `Part::tube`, `Profile::circle` in `Part::sweep`, and `Part::build` with `BodyRef`

use std::f64::consts::PI;

use cadio_design::{
    AngleExt, LengthExt, Material, Part, Placement, Profile, SweepCurve, deg, eval_rust_dsl, mm,
};
use cadio_model::Unit;

#[test]
fn rust_api_units_angle_and_placement_accept_typed_and_bare_values() {
    let a = 72.0.deg();
    assert!((a.to_degrees() - 72.0).abs() < 1e-12);
    assert!((a.sin() - 72.0_f64.to_radians().sin()).abs() < 1e-12);
    assert!((a.cos() - 72.0_f64.to_radians().cos()).abs() < 1e-12);
    assert!((a.tan() - 72.0_f64.to_radians().tan()).abs() < 1e-12);
    assert_eq!(deg(72.0), a);
    assert_eq!(38.6.mm(), mm(38.6));

    let p_typed = Placement::at(10.0.mm(), 20.0.mm(), 5.0.mm())
        .turned(72.0.deg())
        .tilted(deg(15.0))
        .rolled(-5.0.deg());
    let p_bare = Placement::at(mm(10.0), mm(20.0), mm(5.0))
        .turned(72.0)
        .tilted(15.0)
        .rolled(-5.0);
    assert_eq!(p_typed, p_bare);

    let part_typed = Part::new("typed_cyl")
        .cylinder("c", 10.0.mm(), 20.0.mm())
        .with_material(Material::BrushedAluminum);
    let part_bare = Part::new("typed_cyl")
        .cylinder("c", 10.0, 20.0)
        .material("c", "brushed_aluminum");
    assert_eq!(
        part_typed
            .program(Unit::Millimetre)
            .program
            .iter()
            .map(|r| (&r.id, &r.command, &r.params))
            .collect::<Vec<_>>(),
        part_bare
            .program(Unit::Millimetre)
            .program
            .iter()
            .map(|r| (&r.id, &r.command, &r.params))
            .collect::<Vec<_>>(),
    );
    assert_eq!(part_typed.entity_materials(), part_bare.entity_materials());
}

#[test]
fn rust_api_tube_profile_circle_sweep_and_part_build() {
    let tube = Part::new("sleeve")
        .tube("body", 12.0.mm(), 8.0.mm(), 20.0.mm())
        .with_material(Material::ChromeSteel);
    let tube_body = tube.body().expect("tube body");
    let expected_vol = PI * (12.0_f64.powi(2) - 8.0_f64.powi(2)) * 20.0;
    let actual_vol = cadio_kernel::mass::volume(&tube_body);
    assert!(
        (actual_vol - expected_vol).abs() / expected_vol < 1e-3,
        "expected tube volume ~{expected_vol}, got {actual_vol}"
    );
    assert_eq!(
        tube.entity_materials()
            .get("sleeve/body")
            .map(String::as_str),
        Some("chrome_steel")
    );

    let runner = Part::new("runner")
        .sweep(
            "pipe",
            Profile::circle(3.8.mm()),
            SweepCurve::Nurbs {
                degree: 2,
                control: vec![[0.0, 0.0, 0.0], [10.0, 20.0, 0.0], [20.0, 40.0, 0.0]],
                weights: vec![1.0, 1.0, 1.0],
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            },
        )
        .with_material(Material::Copper);
    let runner_body = runner.body().expect("swept circle body");
    assert!(cadio_kernel::mass::volume(&runner_body) > 0.0);

    let built = Part::build("housing", |p| {
        let outer = p.box_("outer", 20.0.mm(), 20.0.mm(), 5.0.mm(), 5.0.mm());
        let inner = p.cylinder("inner", 4.0.mm(), 14.0.mm());
        let shell = p.subtract("shell", &outer, &inner);
        p.material(shell, Material::AnodizedBlack);
    });
    let fluent = Part::new("housing")
        .box_("outer", 20.0, 20.0, 5.0, 5.0)
        .cylinder("inner", 4.0, 14.0)
        .subtract("shell", "outer", "inner")
        .material("shell", Material::AnodizedBlack);
    assert_eq!(
        built
            .program(Unit::Millimetre)
            .program
            .iter()
            .map(|r| (&r.id, &r.command, &r.params))
            .collect::<Vec<_>>(),
        fluent
            .program(Unit::Millimetre)
            .program
            .iter()
            .map(|r| (&r.id, &r.command, &r.params))
            .collect::<Vec<_>>(),
    );
    assert_eq!(built.entity_materials(), fluent.entity_materials());
}

#[test]
fn eval_dsl_private_helpers_structs_if_else_and_param_propagation() {
    let source = r#"
use cadio_design::{Angle, AngleExt, Assembly, LengthExt, Material, Part, Placement, Profile, SweepCurve, deg, mm};

struct RodPoint {
    x: f64,
    y: f64,
}

fn crank_point(angle_deg: f64, radius: f64) -> RodPoint {
    let a = angle_deg.deg();
    let x = -radius * a.sin();
    let y = radius * a.cos();
    RodPoint { x, y }
}

fn choose_radius(large: bool) -> f64 {
    if large && !(1 > 2) {
        12.0
    } else if 2 <= 1 || 3 == 4 {
        1.0
    } else {
        6.0
    }
}

fn make_sleeve(name: &str, od: f64, id_inner: f64, h: f64) -> Part {
    Part::new(name)
        .tube("body", od.mm(), id_inner.mm(), h.mm())
        .material(Material::BrushedAluminum)
}

pub fn sleeve() -> Part {
    let r = choose_radius(true);
    make_sleeve("sleeve", r, 8.0, 20.0)
}

pub fn built_housing() -> Part {
    Part::build("built_housing", |p| {
        let outer = p.box_("outer", 24.0.mm(), 24.0.mm(), 4.0.mm(), 4.0.mm());
        let hole = p.cylinder("hole", 5.0.mm(), 12.0.mm());
        let shell = p.subtract("shell", outer, hole);
        p.material(shell, Material::CastIron);
    })
}

pub fn intake() -> Part {
    Part::new("intake")
        .sweep(
            "pipe",
            Profile::circle(3.8.mm()),
            SweepCurve::Nurbs {
                degree: 2,
                control: vec![[0.0, 0.0, 0.0], [10.0, 20.0, 0.0], [20.0, 40.0, 0.0]],
                weights: vec![1.0, 1.0, 1.0],
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            },
        )
        .material(Material::Copper)
}

pub fn engine() -> Assembly {
    let crank_deg = 30.0;
    let pt = crank_point(crank_deg, 13.0);
    Assembly::new("engine")
        .place(
            "sleeve",
            Placement::at(pt.x.mm(), pt.y.mm(), 0.0.mm()).turned(crank_deg.deg()),
            1,
        )
        .place("built_housing", Placement::at(mm(0.0), mm(0.0), mm(30.0)).tilted(deg(15.0)), 1)
}
"#;

    let eval = eval_rust_dsl(source).expect("evaluate phase 1 DSL");
    assert_eq!(eval.parts.len(), 3);
    assert_eq!(eval.assemblies.len(), 1);

    // Check sleeve material (1-arg `.material(Material::BrushedAluminum)`)
    assert_eq!(
        eval.document
            .entity_materials
            .get("sleeve/body")
            .map(String::as_str),
        Some("brushed_aluminum")
    );
    // Check Part::build material
    assert_eq!(
        eval.document
            .entity_materials
            .get("built_housing/shell")
            .map(String::as_str),
        Some("cast_iron")
    );
    // Check Profile::circle sweep material and body evaluation
    assert_eq!(
        eval.document
            .entity_materials
            .get("intake/pipe")
            .map(String::as_str),
        Some("copper")
    );
    eval.parts[0].body().expect("eval sleeve body");
    eval.parts[1].body().expect("eval built_housing body");
    eval.parts[2].body().expect("eval intake body");

    // Check TrackedScalar propagation through private helper function `crank_point(crank_deg, 13.0)`!
    let x_bind = eval
        .document
        .bindings
        .get("engine/sleeve#1.x")
        .expect("engine/sleeve#1.x should have propagated binding from crank_point helper");
    assert!(
        x_bind.contains("crank_deg"),
        "expected crank_deg in binding `{x_bind}`"
    );
    let y_bind = eval
        .document
        .bindings
        .get("engine/sleeve#1.y")
        .expect("engine/sleeve#1.y should have propagated binding from crank_point helper");
    assert!(
        y_bind.contains("crank_deg"),
        "expected crank_deg in binding `{y_bind}`"
    );
    let spin_bind = eval
        .document
        .bindings
        .get("engine/sleeve#1.spin")
        .expect("engine/sleeve#1.spin should bind to crank_deg");
    assert_eq!(spin_bind, "crank_deg");
}

#[test]
fn eval_dsl_rejects_public_entrypoint_with_parameters() {
    let source = r#"
use cadio_design::Part;
pub fn bad(r: f64) -> Part {
    Part::new("bad").cylinder("c", r, 10.0)
}
"#;
    let err = eval_rust_dsl(source).expect_err("pub fn with params must be rejected");
    assert!(
        err.message
            .contains("top-level design functions must take no parameters"),
        "unexpected error: {err}"
    );
}
