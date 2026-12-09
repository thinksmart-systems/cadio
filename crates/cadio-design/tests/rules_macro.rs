//! The rule vocabulary's sugar: it spells the constructors' own values and nothing more.

use cadio_design::rules::Rule;
use cadio_design::unit::mm;
use cadio_design::{rule, rules};

#[test]
fn the_macro_spells_the_same_values_the_constructors_do() {
    let written = rules![
        min_wall(1.05, 0.005),
        min_wall(2.0),
        mass(28.0),
        mass(28.0, 0.0027),
        envelope(120.0, 80.0, 20.0),
        clearance("base", 0.2),
        fit("base", 22.0, 0.1),
    ];
    let spelled = vec![
        Rule::min_wall(mm(1.05), mm(0.005)),
        Rule::MinWall(mm(2.0)),
        Rule::Mass {
            max_grams: 28.0,
            density: None,
        },
        Rule::Mass {
            max_grams: 28.0,
            density: Some(0.0027),
        },
        Rule::envelope(mm(120.0), mm(80.0), mm(20.0)),
        Rule::Clearance {
            with: "base",
            least: mm(0.2),
        },
        Rule::Fit {
            with: "base",
            declared: mm(22.0),
            tolerance: mm(0.1),
        },
    ];
    assert_eq!(written, spelled);
}

#[test]
fn one_rule_spells_one_value() {
    let one = rule![min_wall(1.05, 0.005)];
    assert_eq!(one, Rule::min_wall(mm(1.05), mm(0.005)));
    let none = rules![];
    assert!(none.is_empty());
}
