//! The journal is the identities' history: what was made, split, merged and deleted, in order.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::{Builder, EntityId, TopologyChange};

fn build() -> Builder {
    let mut builder = Builder::new().journalled();
    for _ in 0..3 {
        builder.id();
    }
    builder
}

#[test]
fn a_journalled_builder_records_what_it_hands_out_in_order() {
    let builder = build();
    let journal = builder.journal().expect("a journal");
    assert_eq!(journal.len(), 3);
    assert_eq!(
        journal.changes(),
        &[
            TopologyChange::Created {
                id: EntityId::new(1)
            },
            TopologyChange::Created {
                id: EntityId::new(2)
            },
            TopologyChange::Created {
                id: EntityId::new(3)
            },
        ]
    );
}

#[test]
fn a_builder_that_is_not_asked_pays_nothing() {
    let mut plain = Builder::new();
    plain.id();
    assert!(plain.journal().is_none(), "evidence is opt-in");
}

#[test]
fn the_same_construction_journals_the_same_way_twice() {
    // Determinism is a contract (K0): a journal is how a construction says *how* it got its identities, and two
    // runs of one construction must not disagree about that any more than about the ids.
    assert_eq!(
        build().journal().cloned().unwrap_or_default(),
        build().journal().cloned().unwrap_or_default()
    );
}

#[test]
fn splits_merges_and_deletions_say_what_they_did() {
    let mut builder = Builder::new().journalled();
    let face = builder.id();
    let left = builder.id();
    let right = builder.id();
    let journal = builder.take_journal().expect("a journal");
    let mut journal = journal;
    journal.split(face, vec![left, right]);
    journal.merged(vec![left, right], face);
    journal.deleted(left);
    assert_eq!(
        &journal.changes()[3..],
        &[
            TopologyChange::Split {
                from: face,
                into: vec![left, right]
            },
            TopologyChange::Merged {
                from: vec![left, right],
                into: face
            },
            TopologyChange::Deleted { id: left },
        ]
    );
    // It is a value that travels: the document can carry it and a reader can compare it.
    let text = serde_json::to_string(&journal).expect("a journal serialises");
    let back: cadio_model::TopologyJournal = serde_json::from_str(&text).expect("and reads back");
    assert_eq!(back, journal);
}
