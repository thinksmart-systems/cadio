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

fn cited(command: &str) -> BTreeSet<String> {
    // Every ledger, discovered rather than listed: a change added tomorrow is covered without anyone
    // remembering to extend this list, and an archived one keeps its citations checked.
    let mut names = BTreeSet::new();
    for ledger in ledgers(&root().join("openspec")) {
        let Ok(text) = std::fs::read_to_string(root().join(&ledger)) else {
            continue;
        };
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
            if looks_like_a_test {
                names.insert(token.to_owned());
            }
        }
    }
    let _ = command;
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
    let cited = cited("");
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
