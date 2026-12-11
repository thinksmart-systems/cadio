## ADDED Requirements

### Requirement: Direct B-Rep push-pull modeling, feature recognition/defeaturing, and explicit healing contracts in the shared Engineering Model

`cadio-model` SHALL define the shared typed commands (`cadio_model::commands::{OFFSET_FACES, MOVE_FACES, REPLACE_FACE, DELETE_FACES, DEFEATURE, HEAL}`), `validate_record` rules, and `.cadio` persistence for direct modeling, defeaturing, and healing, while all geometric evaluation executes strictly in `cadio-kernel::{direct, recognition, heal}` with zero viewer, exchange, or cloud dependencies.

#### Scenario: Persist and validate direct modeling, defeaturing, and healing commands across model and kernel boundaries

- **WHEN** a `.cadio` Document Program records `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, `doc.defeature`, or `doc.heal` commands and replays them deterministically
- **THEN** `cadio-model` validates and persists each command canonically without geometric evaluation logic, `cadio-kernel::{direct, recognition, heal}` executes all B-Rep topology and analytic surface computations deterministically, and edits outside the direct or defeaturing closure refuse explicitly by name without silent approximation

### Requirement: Strict separation between diagnostic STEP import and explicit B-Rep healing

Per `docs/provenance.md` and `docs/product/roadmap.md`, `cadio-exchange::step` and `doc.import_step` SHALL report post-import sewing diagnostics (`closed`, `open_edges`, `warnings`) without silently inflating tolerances or repairing geometry, and `doc.heal` SHALL invoke `cadio_kernel::heal::heal_body` explicitly returning full `HealReport` counts and `closed_after`.

#### Scenario: Keep STEP import non-mutating and require explicit heal for open boundaries

- **WHEN** an imperfect STEP body with unpaired boundary edges is imported via `doc.import_step` and subsequently repaired via explicit `doc.heal`
- **THEN** `doc.import_step` preserves the exact imported topology with `closed: false`, accurate `open_edges`, and zero tolerance inflation
- **AND** `doc.heal` invokes `cadio_kernel::heal::heal_body` explicitly, reports `sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`, and `closed_after`, and leaves gaps wider than `sew_tolerance` unsewn and named in `notes`
