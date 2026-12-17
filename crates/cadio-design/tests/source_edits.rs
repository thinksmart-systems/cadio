//! An edit from the window writes one statement, and the result still parses.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_design::{
    EditError, append_feature, locate, remove_feature, rename_identity, replace_literal,
};

const SOURCE: &str = r#"use cadio_design::Part;

pub fn back_cover() -> Part {
    Part::new("back_cover")
        .feature("shell", body_command(120.0, 160.0, 0.6, 0.6))
        .feature("usb", body_command(9.0, 9.0, 0.6, 0.6))
        .feature("rim", body_command(120.0, 160.0, 0.2, 0.2))
}

pub fn bosses() -> Part {
    let mut part = Part::new("bosses");
    for _i in 0..4 {
        part = part.feature("boss", body_command(3.0, 3.0, 1.0, 1.0));
    }
    part
}
"#;

fn parses(source: &str) -> bool {
    syn::parse_file(source).is_ok()
}

#[test]
fn a_fixture_parses_and_its_features_are_found() {
    assert!(parses(SOURCE));
    let shell = locate(SOURCE, "back_cover", "shell").expect("the shell");
    assert_eq!(shell.loop_line, None);
    assert!(SOURCE[shell.start..shell.end].starts_with(".feature(\"shell\""));
}

#[test]
fn changing_a_value_replaces_that_literal_and_no_line_elsewhere() {
    let edited = replace_literal(SOURCE, "back_cover", "usb", "9.0", "11.0").expect("the edit");
    assert!(parses(&edited));
    assert!(
        edited.contains("body_command(11.0, 9.0, 0.6, 0.6)"),
        "{edited}"
    );
    let changed: Vec<&str> = edited
        .lines()
        .zip(SOURCE.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a)
        .collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(edited.lines().count(), SOURCE.lines().count());
}

#[test]
fn adding_a_feature_adds_one_statement_at_the_part_s_indent() {
    let edited = append_feature(
        SOURCE,
        "back_cover",
        "hole_7",
        "body_command(1.6, 1.6, 0.6, 0.6)",
    )
    .expect("the edit");
    assert!(parses(&edited));
    let added: Vec<&str> = edited
        .lines()
        .filter(|line| !SOURCE.lines().any(|old| old == *line))
        .collect();
    assert_eq!(added.len(), 1, "{added:?}");
    assert!(added[0].starts_with("        .feature(\"hole_7\""));
}

#[test]
fn removing_a_feature_removes_one_statement() {
    let edited = remove_feature(SOURCE, "back_cover", "rim").expect("the edit");
    assert!(parses(&edited));
    assert!(!edited.contains("\"rim\""));
    assert_eq!(edited.lines().count() + 1, SOURCE.lines().count());
}

/// The statement sits inside the loop; the loop's own line is what an editor reports as the
/// place to change, because one statement builds one feature per iteration.
#[test]
fn a_feature_written_in_a_loop_is_located_at_the_loop_line() {
    let placement = locate(SOURCE, "bosses", "boss").expect("the loop's feature");
    assert_eq!(placement.loop_line, Some(12));
}

#[test]
fn a_feature_written_in_a_loop_is_edited_at_the_loop() {
    let refused = remove_feature(SOURCE, "bosses", "boss").expect_err("a loop feature");
    match refused {
        EditError::InLoop { line, .. } => assert_eq!(line, 12),
        other => panic!("expected a loop refusal, got {other:?}"),
    }
}

#[test]
fn an_unknown_feature_is_refused_by_name() {
    let refused = locate(SOURCE, "back_cover", "nope").expect_err("no such feature");
    assert!(refused.to_string().contains("back_cover/nope"), "{refused}");
}

#[test]
fn a_literal_that_is_not_there_is_refused_by_value() {
    let refused =
        replace_literal(SOURCE, "back_cover", "usb", "42.0", "43.0").expect_err("no such literal");
    assert!(refused.to_string().contains("42.0"), "{refused}");
}

/// The write-back against the repository's own fixture project, with the formatter doing what
/// a repository's formatter does: after an edit and a `cargo fmt`, exactly one statement moved.
#[test]
fn editing_the_fixture_project_changes_one_statement_after_formatting() {
    // The repository's fixture project is a crate, so this is the source it compiles.
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/design/ereader/src/lib.rs");
    let before = std::fs::read_to_string(&fixture).expect("the fixture source");
    let edited = replace_literal(&before, "frame", "wall", "0.6", "0.75").expect("the edit");

    let dir = std::env::temp_dir().join(format!("cadio-fmt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch dir");
    let original = dir.join("before.rs");
    let changed = dir.join("after.rs");
    std::fs::write(&original, &before).expect("the original");
    std::fs::write(&changed, &edited).expect("the edited source");
    for file in [&original, &changed] {
        let status = std::process::Command::new("rustfmt")
            .arg("--edition")
            .arg("2021")
            .arg(file)
            .status()
            .expect("rustfmt runs");
        assert!(status.success(), "rustfmt formats {file:?}");
    }
    let formatted_before = std::fs::read_to_string(&original).expect("the formatted original");
    let formatted_after = std::fs::read_to_string(&changed).expect("the formatted edit");
    let changed_lines: Vec<(&str, &str)> = formatted_after
        .lines()
        .zip(formatted_before.lines())
        .filter(|(after, before)| after != before)
        .collect();
    assert_eq!(
        changed_lines.len(),
        1,
        "one statement changed: {changed_lines:?}"
    );
    assert!(changed_lines[0].0.contains("0.75"), "{changed_lines:?}");
}

/// Appending to and removing from the repository's fixture: one statement each, after the
/// repository's own formatter has run.
#[test]
fn appending_and_removing_on_the_fixture_moves_one_statement_each() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/design/ereader/src/lib.rs");
    let before = std::fs::read_to_string(&fixture).expect("the fixture source");

    let appended = append_feature(
        &before,
        "frame",
        "rib",
        "cadio_design::body_command(2.0, 2.0, 0.3, 0.3)",
    )
    .expect("the append");
    assert!(parses(&appended));
    let removed = remove_feature(&appended, "frame", "rib").expect("the removal");
    assert!(parses(&removed));

    let dir = std::env::temp_dir().join(format!("cadio-fmt-more-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch dir");
    let paths = [
        ("before.rs", before.clone()),
        ("appended.rs", appended),
        ("removed.rs", removed),
    ];
    for (name, contents) in &paths {
        let path = dir.join(name);
        std::fs::write(&path, contents).expect("a source");
        let status = std::process::Command::new("rustfmt")
            .arg("--edition")
            .arg("2021")
            .arg(&path)
            .status()
            .expect("rustfmt runs");
        assert!(status.success(), "rustfmt formats {name}");
    }
    let formatted =
        |name: &str| std::fs::read_to_string(dir.join(name)).expect("a formatted source");
    let (before, appended, removed) = (
        formatted("before.rs"),
        formatted("appended.rs"),
        formatted("removed.rs"),
    );
    assert!(
        appended.lines().count() > before.lines().count(),
        "one statement added"
    );
    // The formatter may wrap the added statement, so the check is that every changed line
    // belongs to it rather than that exactly one line moved.
    for line in appended.lines() {
        if before.lines().any(|old| old == line) {
            continue;
        }
        let trimmed = line.trim_start();
        assert!(
            line.contains("rib")
                || trimmed.starts_with(".feature(")
                || trimmed.starts_with(".expect(")
                || trimmed.ends_with(','),
            "only the added statement moves: {line:?}"
        );
    }
    assert_eq!(
        removed.lines().count(),
        before.lines().count(),
        "the removal puts the source back"
    );
}

/// A rename is not a string replacement in one place: the declaration, the placements that point at
/// it, the fit between it and another part, and every qualified reference move together.
#[test]
fn renaming_an_identity_takes_every_reference_with_it() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/design/product/src/lib.rs");
    let before = std::fs::read_to_string(&fixture).expect("the fixture source");
    let renamed = rename_identity(&before, "lid", "cover").expect("the rename");

    assert!(parses(&renamed), "the renamed source parses");
    assert!(
        renamed.contains("Part::new(\"cover\")"),
        "the definition moved: {renamed}"
    );
    assert!(
        renamed.matches(".place(\"cover\"").count() == 2,
        "both placements moved: {renamed}"
    );
    assert!(
        renamed.contains(".fit(\"cover\", \"base\""),
        "the fit moved: {renamed}"
    );
    assert!(
        !renamed.contains("\"lid\"") && !renamed.contains("\"lid/"),
        "no unrenamed reference is left: {renamed}"
    );
    // Nothing else changed: the same lines, in the same order, one word apart.
    assert_eq!(
        renamed.lines().count(),
        before.lines().count(),
        "a rename adds no lines"
    );
    // Comments are prose, not references: a line is either untouched or the rename and nothing else.
    for (old, new) in before.lines().zip(renamed.lines()) {
        assert!(
            old == new || old.replace("lid", "cover") == new,
            "line changed beyond the rename: {old:?} -> {new:?}"
        );
    }
}

/// Renaming onto a name the source already uses would make every reference to it ambiguous.
#[test]
fn renaming_onto_a_name_that_is_taken_is_refused() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/design/product/src/lib.rs");
    let before = std::fs::read_to_string(&fixture).expect("the fixture source");
    let refused = rename_identity(&before, "lid", "base").expect_err("the name is taken");
    assert!(refused.to_string().contains("base"), "{refused}");
    assert!(refused.to_string().contains("ambiguous"), "{refused}");
}

/// A rule describes the body the features built, so a feature added by the window goes **before**
/// the rules, not after them: the source reads in the order a person would write it.
#[test]
fn an_added_feature_goes_before_the_rules() {
    const WITH_RULES: &str = r#"use cadio_design::Part;

pub fn back_cover() -> Part {
    Part::new("back_cover")
        .feature("shell", body_command(120.0, 160.0, 0.6, 0.6))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 180.0,
            density: Some(0.00124),
        })
}
"#;
    let edited = append_feature(
        WITH_RULES,
        "back_cover",
        "rib",
        "body_command(2.0, 2.0, 0.3, 0.3)",
    )
    .expect("the append");
    assert!(parses(&edited), "{edited}");
    let added_at = edited.find(".feature(\"rib\"").expect("the added feature");
    let rule_at = edited.find(".rule(").expect("the first rule");
    assert!(
        added_at < rule_at,
        "the feature is written before the rules:\n{edited}"
    );
    // And the rules are neither moved nor rewritten.
    assert_eq!(
        edited.matches(".rule(").count(),
        WITH_RULES.matches(".rule(").count()
    );
    let added: Vec<&str> = edited
        .lines()
        .filter(|line| !WITH_RULES.lines().any(|old| old == *line))
        .collect();
    assert_eq!(added.len(), 1, "one statement added: {added:?}");
}
