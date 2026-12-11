//! A ledger that cites a test by name is making a claim a reader can check. This is that check: every
//! test name a specification cites must exist, so a renamed or invented one fails here instead of
//! being discovered by an audit.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../")
}

/// Every `tasks.md` under `openspec/`, active change or archived, as a path from the repository root.
fn ledgers(openspec: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![openspec.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|name| name == "tasks.md")
                && let Ok(relative) = path.strip_prefix(root())
            {
                found.push(relative.to_path_buf());
            }
        }
    }
    found.sort();
    found
}

/// Only two byte-for-byte unchanged historical ledgers may cite a retired test.
/// Keep the check usable from source archives and shallow CI checkouts without network access.
fn unchanged_historical_ledger(ledger: &Path, text: &str) -> bool {
    let digest = match ledger.to_str() {
        Some("openspec/changes/archive/2026-11-24-deliver-gpui-cad-shell/tasks.md") => {
            "85344b22b59c77dea24ce5e314aa575d21ac69f3d2e3e816827f8f69452139a4"
        }
        Some("openspec/changes/archive/2026-12-09-wave28-appbar-multitab/tasks.md") => {
            "1ea22b547213cc2214a8f65112107274404c0d7c806f22e316dd2dede53a87ec"
        }
        _ => return false,
    };
    cadio_model::content_digest(text.as_bytes()) == digest
}

fn historical_test_names() -> BTreeSet<&'static str> {
    let index = include_str!("../../../../docs/evidence/historical-shell-tests.md");
    let links: Vec<&str> = index
        .lines()
        .filter(|line| line.starts_with("- [`"))
        .collect();
    // Seals names, commit IDs, file paths and line numbers checked against the Git objects.
    assert_eq!(
        cadio_model::content_digest(links.join("\n").as_bytes()),
        "0360daff3f3047534b676a125ee0e989efed22a4e1a5a87c72d8f097e8c7191f",
        "The pinned historical test definitions changed"
    );
    links
        .into_iter()
        .map(|line| line.split('`').nth(1).expect("a test name"))
        .collect()
}

fn cited() -> BTreeSet<String> {
    // Every ledger, discovered rather than listed: a change added tomorrow is covered without anyone
    // remembering to extend this list, and an archived one keeps its citations checked.
    let mut names = BTreeSet::new();
    let historical_names = historical_test_names();
    for ledger in ledgers(&root().join("openspec")) {
        let Ok(text) = std::fs::read_to_string(root().join(&ledger)) else {
            continue;
        };
        let historical = unchanged_historical_ledger(&ledger, &text);
        for (index, _) in text.match_indices('`') {
            let rest = &text[index + 1..];
            let Some(end) = rest.find('`') else { continue };
            let token = &rest[..end];
            let looks_like_a_test = token.len() > 14
                && token.chars().all(|character| {
                    character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
                })
                && ["a_", "the_", "every_", "one_", "two_", "an_"]
                    .iter()
                    .any(|prefix| token.starts_with(prefix));
            if looks_like_a_test && !(historical && historical_names.contains(token)) {
                names.insert(token.to_owned());
            }
        }
    }
    names
}

fn defined() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut stack = vec![root().join("crates")];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for line in text.lines() {
                    let line = line.trim_start();
                    if let Some(rest) = line.strip_prefix("fn ") {
                        let name: String = rest
                            .chars()
                            .take_while(|character| {
                                character.is_alphanumeric() || *character == '_'
                            })
                            .collect();
                        found.insert(name);
                    }
                }
            }
        }
    }
    found
}

#[test]
fn every_test_a_ledger_cites_exists() {
    let cited = cited();
    assert!(cited.len() > 20, "the ledgers cite {} names", cited.len());
    let defined = defined();
    let missing: Vec<&String> = cited
        .iter()
        .filter(|name| !defined.contains(*name))
        .collect();
    assert!(
        missing.is_empty(),
        "these are cited by a ledger and defined nowhere: {missing:?}"
    );
}

/// Every name a **document's own claim table** cites, read from the row's last cell.
///
/// The ledgers were covered and the reader-facing tables were not, which is how `docs/architecture.md` came to cite
/// a test that had been deleted for a behaviour that is now the opposite of what the row claimed. The claim column
/// is where a document says *what proves this*, so it is where a deleted test leaves a hole.
fn cited_in_documents() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for document in ["docs/architecture.md", "docs/roadmap.md"] {
        let Ok(text) = std::fs::read_to_string(root().join(document)) else {
            continue;
        };
        for line in text.lines() {
            let cells: Vec<&str> = line.split('|').collect();
            if cells.len() < 4 {
                continue;
            }
            let claim = cells[cells.len() - 2];
            let mut rest = claim;
            while let Some(open) = rest.find('`') {
                let after = &rest[open + 1..];
                let Some(close) = after.find('`') else { break };
                let name = &after[..close];
                let underscores = name.matches('_').count();
                let is_snake = name.chars().all(|character| {
                    character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
                });
                if underscores >= 3 && is_snake && name.len() >= 20 {
                    names.insert(name.to_owned());
                }
                rest = &after[close + 1..];
            }
        }
    }
    names
}

#[test]
fn every_test_a_document_cites_exists() {
    let cited = cited_in_documents();
    assert!(
        cited.len() > 20,
        "the documents cite {} test names",
        cited.len()
    );
    let defined = defined();
    let missing: Vec<&String> = cited
        .iter()
        .filter(|name| !defined.contains(*name))
        .collect();
    assert!(
        missing.is_empty(),
        "these are cited by a document's claim table and defined nowhere: {missing:?}"
    );
}
