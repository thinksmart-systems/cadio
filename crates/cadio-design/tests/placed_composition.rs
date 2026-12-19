#![allow(clippy::expect_used, reason = "test fixtures")]

use cadio_design::{
    Assembly, BomRow, Manifest, Part, Placement, emit_with_assemblies, eval_rust_dsl, mm,
};
use cadio_model::commands::{OCCURRENCE, OccurrenceParams};

const SAMPLE_POINTS: [[f64; 3]; 5] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [3.5, -2.25, 7.75],
];

fn assert_point_close(actual: [f64; 3], expected: [f64; 3], context: &str) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() <= 1e-9,
            "{context}: axis {axis}: {} vs {}",
            actual[axis],
            expected[axis]
        );
    }
}

fn assert_placement_matches(actual: Placement, expected: Placement, context: &str) {
    for point in SAMPLE_POINTS {
        assert_point_close(
            actual.transform_point(point),
            expected.transform_point(point),
            context,
        );
    }
}

#[test]
#[allow(clippy::needless_borrows_for_generic_args)]
fn placement_compose_matches_sequential_transform_points() {
    let angles = [-123.0, -45.0, 0.0, 30.5, 90.0, 179.0];
    let offsets = [[0.0, 0.0, 0.0], [12.0, -7.5, 3.25], [-40.0, 18.0, -9.0]];
    for (i, offset) in offsets.iter().enumerate() {
        for (j, &turn) in angles.iter().enumerate() {
            for &tilt in &angles {
                for &roll in &angles {
                    let local = Placement::at(
                        mm(offset[0]),
                        mm((j as f64) * 1.5 - 4.0),
                        mm(offset[2] * 0.5),
                    )
                    .turned(turn)
                    .tilted(tilt)
                    .rolled(roll);
                    let parent =
                        Placement::at(mm((i as f64) * 11.0), mm(offset[1]), mm(offset[0] * -0.25))
                            .turned(angles[(j + 2) % angles.len()])
                            .tilted(angles[(j + 3) % angles.len()])
                            .rolled(angles[(j + 4) % angles.len()]);

                    let composed = Placement::compose(&parent, &local);
                    let by_value = Placement::compose(parent, local);
                    let through_then = local.then(&parent);
                    for point in SAMPLE_POINTS {
                        let expected = parent.transform_point(local.transform_point(point));
                        let actual = composed.transform_point(point);
                        assert_point_close(actual, expected, "compose");
                        assert_point_close(
                            by_value.transform_point(point),
                            expected,
                            "compose values",
                        );
                        assert_point_close(through_then.transform_point(point), expected, "then");
                    }
                }
            }
        }
    }
}

#[test]
fn placed_part_composes_with_assembly_place_in_emitted_document() {
    let local = Placement::at(mm(5.0), mm(-3.0), mm(2.0))
        .turned(35.0)
        .tilted(20.0)
        .rolled(-10.0);
    let instance = Placement::at(mm(40.0), mm(7.0), mm(11.0))
        .turned(-50.0)
        .tilted(15.0)
        .rolled(25.0);
    let part = Part::new("block")
        .box_("body", 10.0, 8.0, 2.0, 3.0)
        .placed(local);
    let asm = Assembly::new("rig")
        .place("block", instance, 1)
        .expect("place block");
    let manifest =
        Manifest::parse("[project]\nname = \"placed\"\nunits = \"mm\"\n").expect("manifest");
    let document = emit_with_assemblies(&[part], &[asm], &manifest).expect("emit assembly");
    let record = document
        .program
        .iter()
        .find(|record| record.command == OCCURRENCE)
        .expect("occurrence record");
    let params: OccurrenceParams =
        serde_json::from_value(record.params.clone()).expect("occurrence params");
    let actual = Placement::from_occurrence_placement(params.world_placement());
    let expected = Placement::compose(instance, local);
    assert_placement_matches(actual, expected, "placed part occurrence");
}

#[test]
fn placed_part_composes_with_assembly_place_in_dsl_document() {
    let source = r#"use cadio_design::{Assembly, Part, Placement, mm};

pub fn block() -> Part {
    Part::new("block")
        .box_("body", 10.0, 8.0, 2.0, 3.0)
        .placed(Placement::at(mm(5.0), mm(-3.0), mm(2.0)).turned(35.0).tilted(20.0).rolled(-10.0))
}

pub fn rig() -> Result<Assembly, String> {
    let mut assembly = Assembly::new("rig");
    assembly = assembly.place(
        "block",
        Placement::at(mm(40.0), mm(7.0), mm(11.0)).turned(-50.0).tilted(15.0).rolled(25.0),
        1,
    )?;
    Ok(assembly)
}
"#;
    let evaluated = eval_rust_dsl(source).expect("evaluate placed part assembly");
    let record_index = evaluated
        .document
        .program
        .iter()
        .position(|record| record.command == OCCURRENCE)
        .expect("occurrence record");
    let record = &evaluated.document.program[record_index];
    let params: OccurrenceParams =
        serde_json::from_value(record.params.clone()).expect("occurrence params");
    let actual = Placement::from_occurrence_placement(params.world_placement());
    let local = Placement::at(mm(5.0), mm(-3.0), mm(2.0))
        .turned(35.0)
        .tilted(20.0)
        .rolled(-10.0);
    let instance = Placement::at(mm(40.0), mm(7.0), mm(11.0))
        .turned(-50.0)
        .tilted(15.0)
        .rolled(25.0);
    let expected = Placement::compose(instance, local);
    assert_placement_matches(actual, expected, "dsl placed part occurrence");
    for key in ["x", "y", "z", "spin", "tilt", "roll"] {
        let emitted = record.params[key].as_f64().expect("numeric field");
        let ownership = evaluated
            .binding(record_index, key)
            .expect("binding classification");
        assert!(
            (ownership.value() - emitted).abs() <= 1e-9,
            "{key}: {} vs {emitted}",
            ownership.value()
        );
    }
}

#[test]
fn place_assembly_flattens_child_occurrences_with_composed_transforms() {
    let child_local = Placement::at(mm(12.0), mm(-4.0), mm(8.0))
        .turned(25.0)
        .tilted(-15.0)
        .rolled(40.0);
    let unit = Assembly::new("cylinder_unit")
        .place("barrel", child_local, 2)
        .expect("place barrel");
    let first_parent = Placement::at(mm(100.0), mm(0.0), mm(20.0))
        .turned(65.0)
        .tilted(10.0)
        .rolled(-20.0);
    let second_parent = Placement::at(mm(0.0), mm(80.0), mm(-5.0))
        .turned(-30.0)
        .tilted(-25.0)
        .rolled(15.0);
    let engine = Assembly::new("engine")
        .place_assembly(&unit, first_parent)
        .expect("place first unit")
        .place_assembly(&unit, second_parent)
        .expect("place second unit");

    assert_eq!(engine.occurrences().len(), 2);
    assert_placement_matches(
        engine.occurrences()[0].placement,
        Placement::compose(first_parent, child_local),
        "first flattened occurrence",
    );
    assert_placement_matches(
        engine.occurrences()[1].placement,
        Placement::compose(second_parent, child_local),
        "second flattened occurrence",
    );
    assert_eq!(
        engine.bom().expect("bom"),
        vec![BomRow {
            definition: "barrel".to_owned(),
            quantity: 4,
        }]
    );

    let leaves = Assembly::try_leaves(std::slice::from_ref(&engine)).expect("solve leaves");
    assert_eq!(leaves.len(), 2);
    assert_placement_matches(
        leaves[0].placement,
        Placement::compose(first_parent, child_local),
        "first leaf",
    );
    assert_placement_matches(
        leaves[1].placement,
        Placement::compose(second_parent, child_local),
        "second leaf",
    );
}

#[test]
fn dsl_place_assembly_instances_a_reusable_local_subassembly() {
    let source = r#"use cadio_design::{Assembly, Placement, mm};

pub fn engine() -> Result<Assembly, String> {
    let mut unit = Assembly::new("cylinder_unit");
    unit = unit.place(
        "barrel",
        Placement::at(mm(12.0), mm(-4.0), mm(8.0)).turned(25.0).tilted(-15.0).rolled(40.0),
        2,
    )?;
    let mut engine = Assembly::new("engine");
    engine = engine.place_assembly(
        &unit,
        Placement::at(mm(100.0), mm(0.0), mm(20.0)).turned(65.0).tilted(10.0).rolled(-20.0),
    )?;
    engine = engine.place_assembly(
        &unit,
        Placement::at(mm(0.0), mm(80.0), mm(-5.0)).turned(-30.0).tilted(-25.0).rolled(15.0),
    )?;
    Ok(engine)
}
"#;
    let evaluated = eval_rust_dsl(source).expect("evaluate place_assembly");
    assert_eq!(evaluated.assemblies.len(), 1);
    let occurrences = evaluated.assemblies[0].occurrences();
    assert_eq!(occurrences.len(), 2);

    let child_local = Placement::at(mm(12.0), mm(-4.0), mm(8.0))
        .turned(25.0)
        .tilted(-15.0)
        .rolled(40.0);
    let first_parent = Placement::at(mm(100.0), mm(0.0), mm(20.0))
        .turned(65.0)
        .tilted(10.0)
        .rolled(-20.0);
    let second_parent = Placement::at(mm(0.0), mm(80.0), mm(-5.0))
        .turned(-30.0)
        .tilted(-25.0)
        .rolled(15.0);
    assert_placement_matches(
        occurrences[0].placement,
        Placement::compose(first_parent, child_local),
        "dsl first flattened occurrence",
    );
    assert_placement_matches(
        occurrences[1].placement,
        Placement::compose(second_parent, child_local),
        "dsl second flattened occurrence",
    );

    let indices: Vec<_> = evaluated
        .document
        .program
        .iter()
        .enumerate()
        .filter(|(_, record)| record.command == OCCURRENCE)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(indices.len(), 2);
    for (index, expected) in indices.into_iter().zip([first_parent, second_parent]) {
        let record = &evaluated.document.program[index];
        let params: OccurrenceParams =
            serde_json::from_value(record.params.clone()).expect("occurrence params");
        let actual = Placement::from_occurrence_placement(params.world_placement());
        assert_placement_matches(
            actual,
            Placement::compose(expected, child_local),
            "dsl emitted occurrence",
        );
        for key in ["x", "y", "z", "spin", "tilt", "roll"] {
            let emitted = record.params[key].as_f64().expect("numeric field");
            let ownership = evaluated
                .binding(index, key)
                .expect("binding classification");
            assert!(
                (ownership.value() - emitted).abs() <= 1e-9,
                "{key}: {} vs {emitted}",
                ownership.value()
            );
        }
    }
}
