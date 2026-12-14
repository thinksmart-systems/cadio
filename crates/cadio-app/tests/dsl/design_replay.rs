//! Every command a design source writes is one the window can replay.
//!
//! The table is the gate: one minimal valid record per command, emitted by a design source and
//! replayed through the application's own path, with the record's identity becoming the
//! entity's identity.

use cadio_app::session::program::replay;
use cadio_app::session::{Registry, builtin};
use cadio_design::{Manifest, Part, body_command, emit};
use cadio_model::Document;
use cadio_model::commands::{
    BooleanParams, Command, CreateProfileParams, DimensionParams, FilletParams, PartitionKeepMode,
    PartitionParams, ShellParams,
};

fn manifest() -> Manifest {
    Manifest::parse("[project]\nname = \"ereader\"\nunits = \"mm\"\n").expect("a project")
}

fn square(offset: f64) -> CreateProfileParams {
    CreateProfileParams {
        projections: Vec::new(),
        points: vec![
            [offset, offset],
            [offset + 20.0, offset],
            [offset + 20.0, offset + 20.0],
            [offset, offset + 20.0],
        ],
        arcs: Vec::new(),
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below: 1.0,
        above: 1.0,
        plane: None,
        at: 0.0,
        name: None,
    }
}

/// A circle of `radius` about the origin, swept from `below` to `above` the mid-plane.
fn disc(radius: f64, below: f64, above: f64) -> CreateProfileParams {
    CreateProfileParams {
        projections: Vec::new(),
        points: vec![[radius, 0.0], [-radius, 0.0]],
        arcs: vec![
            cadio_model::commands::ProfileArc {
                after: 0,
                through: [0.0, radius],
            },
            cadio_model::commands::ProfileArc {
                after: 1,
                through: [0.0, -radius],
            },
        ],
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below,
        above,
        plane: Some("xy".to_owned()),
        at: 0.0,
        name: None,
    }
}

/// A flat bicubic-free NURBS patch: degree (1, 1) over a unit square in `z = 0`.
fn flat_patch() -> cadio_model::NurbsSurface {
    use cadio_model::Point3;
    cadio_model::NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 10.0, 0.0)],
            vec![Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 10.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a planar patch")
}

/// A straight NURBS curve from `from` to `to`.
fn line_curve(from: [f64; 3], to: [f64; 3]) -> cadio_model::NurbsCurve {
    use cadio_model::Point3;
    cadio_model::NurbsCurve::new(
        1,
        vec![
            Point3::new(from[0], from[1], from[2]),
            Point3::new(to[0], to[1], to[2]),
        ],
        vec![1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a straight curve")
}

/// One part per command, each with the smallest parameters that build.
fn cases() -> Vec<(&'static str, Part)> {
    vec![
        (
            "create_body",
            Part::new("body_part")
                .feature("wall", body_command(20.0, 20.0, 1.0, 1.0))
                .expect("a body"),
        ),
        (
            "create_profile",
            Part::new("profile_part")
                .feature("outline", Command::CreateProfile(square(0.0)))
                .expect("a profile"),
        ),
        (
            // A cylinder standing on a plate: the pair the kernel's boolean of two solids
            // combines, so the record is one the design could build as well as write.
            "boolean",
            Part::new("boolean_part")
                .feature("plate", body_command(20.0, 20.0, 1.0, 1.0))
                .expect("the plate")
                .feature("boss", Command::CreateProfile(disc(4.0, 0.5, 6.0)))
                .expect("the boss")
                .feature(
                    "both",
                    Command::Boolean(BooleanParams {
                        a: "boolean_part/plate".to_owned(),
                        b: "boolean_part/boss".to_owned(),
                        operation: "union".to_owned(),
                        fuzzy_tolerance: None,
                        tools: Vec::new(),
                    }),
                )
                .expect("the combination"),
        ),
        (
            "cut",
            Part::new("cut_part")
                .box_("plate", 20., 20., 1., 1.)
                .feature("tool", Command::CreateProfile(disc(4., 5., 5.)))
                .expect("the cutter")
                .cut("drilled", "plate", "tool"),
        ),
        (
            "partition",
            Part::new("partition_part")
                .feature("plate", body_command(20.0, 20.0, 1.0, 1.0))
                .expect("the plate")
                .feature("boss", Command::CreateProfile(disc(4.0, 0.5, 6.0)))
                .expect("the boss")
                .feature(
                    "cells",
                    Command::Partition(PartitionParams {
                        bodies: vec![
                            "partition_part/plate".to_owned(),
                            "partition_part/boss".to_owned(),
                        ],
                        keep: PartitionKeepMode::AllVolumes,
                        fuzzy_tolerance: None,
                        split_cells: false,
                    }),
                )
                .expect("the partition"),
        ),
        (
            // A box hollowed to a wall: the record an assembly's pan writes.
            "shell",
            Part::new("shell_part")
                .feature("wall", body_command(30.0, 30.0, 10.0, 10.0))
                .expect("a body")
                .feature(
                    "hollow",
                    Command::Shell(ShellParams {
                        id: "shell_part/wall".to_owned(),
                        wall: 2.0,
                        open: Some("top".to_owned()),
                        ..Default::default()
                    }),
                )
                .expect("a shell"),
        ),
        (
            "fillet",
            Part::new("fillet_part")
                .feature("wall", body_command(20.0, 20.0, 1.0, 1.0))
                .expect("a body")
                .feature(
                    "rounded",
                    Command::Fillet(FilletParams::new("fillet_part/wall", None, 2.0)),
                )
                .expect("a fillet"),
        ),
        (
            // Two flat NURBS patches joined along `u`: the record a Class-A ribbon writes.
            "concatenate_surfaces",
            Part::new("surface_part").concatenate_surfaces("joined", &[flat_patch()], "G1"),
        ),
        (
            // A triangular hole filled with G1 patches: the record a patch fill writes.
            "fill_n_sided",
            Part::new("fill_part").fill_n_sided(
                "patch",
                &[
                    line_curve([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                    line_curve([10.0, 0.0, 0.0], [0.0, 10.0, 0.0]),
                    line_curve([0.0, 10.0, 0.0], [0.0, 0.0, 0.0]),
                ],
                &[[0.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, 0.0, 0.0]],
            ),
        ),
        (
            "dimension",
            Part::new("dimension_part")
                .feature("outline", Command::CreateProfile(square(0.0)))
                .expect("a profile")
                .feature(
                    "width",
                    Command::Dimension(DimensionParams {
                        id: "dimension_part/outline".to_owned(),
                        segment: 0,
                        kind: "length".to_owned(),
                        value: 25.0,
                    }),
                )
                .expect("a dimension"),
        ),
    ]
}

#[test]
fn every_command_a_design_writes_replays_with_its_identity() {
    let registry = Registry::new(builtin());
    let manifest = manifest();
    for (command, part) in cases() {
        let document: Document = emit(std::slice::from_ref(&part), &manifest);
        let replayed = replay(&registry, &document)
            .unwrap_or_else(|error| panic!("`{command}` does not replay: {error}"));
        let ids: Vec<&str> = replayed.features().iter().map(|f| f.id.as_str()).collect();
        let creating: Vec<&str> = document
            .program
            .iter()
            .filter(|record| !record.resolved.contains_key("target"))
            .map(|record| record.id.as_str())
            .collect();
        assert_eq!(
            ids, creating,
            "`{command}` keeps the identities its creating records name"
        );
        for record in document
            .program
            .iter()
            .filter(|record| record.resolved.contains_key("target"))
        {
            let target = &record.resolved["target"][0];
            assert!(
                replayed
                    .features()
                    .iter()
                    .any(|feature| feature.id == *target),
                "`{command}` edits `{target}`, which the replay holds"
            );
        }
    }
}

/// The reverse gate: a parameter the model refuses never reaches a program, so a design cannot
/// emit a record the window would refuse to replay.
#[test]
fn a_parameter_the_model_refuses_never_becomes_a_record() {
    let out_of_range = Part::new("frame").feature("wall", body_command(0.0, 20.0, 1.0, 1.0));
    assert!(out_of_range.is_err(), "a zero width is refused");

    let unknown_plane = Part::new("frame").feature(
        "wall",
        Command::CreateBody(cadio_model::commands::CreateBodyParams {
            width: 20.0,
            height: 20.0,
            below: 1.0,
            above: 1.0,
            name: None,
            plane: Some("ab".to_owned()),
        }),
    );
    assert!(unknown_plane.is_err(), "an unknown plane is refused");

    let unknown_kind = Part::new("frame")
        .feature("outline", Command::CreateProfile(square(0.0)))
        .expect("a profile")
        .feature(
            "width",
            Command::Dimension(DimensionParams {
                id: "frame/outline".to_owned(),
                segment: 0,
                kind: "angle".to_owned(),
                value: 25.0,
            }),
        );
    assert!(
        unknown_kind.is_err(),
        "an unknown dimension kind is refused"
    );

    let bad_operation = Part::new("frame")
        .feature("first", Command::CreateProfile(square(0.0)))
        .expect("the first")
        .feature("second", Command::CreateProfile(square(10.0)))
        .expect("the second")
        .feature(
            "both",
            Command::Boolean(BooleanParams {
                a: "frame/first".to_owned(),
                b: "frame/second".to_owned(),
                operation: "merge".to_owned(),
                fuzzy_tolerance: None,
                tools: Vec::new(),
            }),
        );
    assert!(bad_operation.is_err(), "an unknown operation is refused");
}

/// The table is the gate: a command with no case fails it, so the coverage cannot shrink.
#[test]
fn the_table_covers_every_command_in_the_vocabulary() {
    let manifest = manifest();
    let mut covered: Vec<String> = Vec::new();
    for (_, part) in cases() {
        let document = emit(std::slice::from_ref(&part), &manifest);
        for record in &document.program {
            if !covered.contains(&record.command) {
                covered.push(record.command.clone());
            }
        }
    }
    covered.sort();
    let mut expected: Vec<String> = cadio_model::commands::NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    expected.sort();
    assert_eq!(
        covered, expected,
        "every command in the vocabulary has a case"
    );
}
