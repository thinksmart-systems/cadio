//! The subset document and the reader's dispatch must be the same list.
//!
//! `docs/exchange/step-subset.md` states which entity types this reader implements. A statement like that
//! drifts the moment someone adds an entity and forgets the page, or deletes one and leaves the page
//! promising it — so the page's block is read here and compared with the arms of the reader's own
//! dispatch. Both directions, because either half can be the wrong one.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../")
}

/// The names in the page's fenced block: one entity type per line, nothing else.
fn documented() -> BTreeSet<String> {
    let text = std::fs::read_to_string(root().join("docs/exchange/step-subset.md"))
        .expect("the subset document");
    let block = text
        .split("```")
        .nth(1)
        .expect("a fenced block of entity names");
    let names: BTreeSet<String> = block
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    assert!(!names.is_empty(), "the block names no entity: {block}");
    names
}

/// The entity names the reader dispatches on, read from its arms rather than restated by hand.
fn implemented() -> BTreeSet<String> {
    let step_dir = root().join("crates/cadio-exchange/src/step");
    let mut text = String::new();
    for file in [
        "mod.rs",
        "syntax.rs",
        "part21_parse.rs",
        "part21_geom.rs",
        "part21_build.rs",
        "part21_shells.rs",
        "assembly.rs",
        "pmi.rs",
    ] {
        text.push_str(&std::fs::read_to_string(step_dir.join(file)).expect("the reader source"));
        text.push('\n');
    }
    let mut names = BTreeSet::new();
    for line in text.lines() {
        if !line.contains("=>") {
            continue;
        }
        // Quoted spans, taken in pairs of quotes on the line: a plain `split('"')` misaligns as soon as
        // a line holds an escaped quote or an odd count, and a name that goes missing reads as "the page
        // promises something the reader lacks" — the wrong verdict, from the checker's own bug.
        let mut open: Option<usize> = None;
        for (index, character) in line.char_indices() {
            if character != '"' {
                continue;
            }
            match open {
                None => open = Some(index),
                Some(start) => {
                    let token = &line[start + 1..index];
                    // Digits belong to entity names: `AXIS2_PLACEMENT_3D` is a type, and a filter that
                    // allowed only letters and underscores silently dropped it — the checker's own bug
                    // reported as "the page promises what the reader lacks".
                    let looks_like_an_entity = token.len() > 2
                        && token.chars().all(|character| {
                            character.is_ascii_uppercase()
                                || character.is_ascii_digit()
                                || character == '_'
                        });
                    if looks_like_an_entity {
                        names.insert(token.to_owned());
                    }
                    open = None;
                }
            }
        }
    }
    assert!(names.len() > 10, "the arms were not found: {names:?}");
    names
}

#[test]
fn the_document_and_the_dispatch_agree() {
    let documented = documented();
    let implemented = implemented();
    assert_eq!(
        documented, implemented,
        "the subset page and the reader disagree"
    );
}

#[test]
fn every_documented_refusal_is_a_type_the_reader_does_not_dispatch_on() {
    // The page names refusal examples in prose. Each must be a type the dispatch does not handle, or the
    // page is telling a reader it will be refused something it in fact reads.
    let text = std::fs::read_to_string(root().join("docs/exchange/step-subset.md"))
        .expect("the subset document");
    let implemented = implemented();
    let refused = ["SURFACE_OF_EXTRUSION"];
    for entity in refused {
        assert!(
            text.contains(entity),
            "the page no longer names {entity} among the gaps"
        );
        assert!(
            !implemented.contains(entity),
            "{entity} is listed as a gap and the reader reads it"
        );
    }
}
