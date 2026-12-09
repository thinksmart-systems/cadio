## ADDED Requirements

### Requirement: Command results carry structured diagnostics

Every command whose work the kernel can diagnose SHALL report that diagnosis as structured data in its
result, not only as prose in a refusal: which constraints conflict, which rules ran, which entities a
blend would not touch. Adding these fields SHALL NOT change an existing command's error format or drop a
field an existing caller reads.

#### Scenario: Read a sketch solve's conflicting subset and a heal pass's rules

- **WHEN** an agent calls `sketch.solve` on an inconsistent constraint system, or `doc.heal` on a body
- **THEN** `sketch.solve` answers `conflicting_constraints` as an array of constraint indices with the
  same `status`, `dof`, `rank`, `residual` and `iterations` keys it always answered, and `doc.heal`
  answers `rule_stats` keyed by rule name with `checked`, `fixed` and `remaining`, alongside the counts
  and `closed_after` it always answered
- **AND** `system.commands` declares both keys in the commands' result schemas, so a client reads them
  from the schema rather than from a probe

### Requirement: The command registry covers every command a design source writes

Every command in `cadio_model::commands::NAMES` — the vocabulary a design source states as a statement —
SHALL be registered by the host, so a document a source emits replays through the same registry an agent
calls.

#### Scenario: Replay a design that joins surfaces or fills an N-sided hole

- **WHEN** a design source emits `doc.concatenate_surfaces` or `doc.fill_n_sided` and the host replays
  the document
- **THEN** `system.commands` lists both ids with closed parameter and result schemas, `program::replay`
  builds the sheet body each record describes, and the design-replay coverage table has a case for each,
  so the gate fails if a name in the vocabulary has no case

### Requirement: Refusals name the entity they refused

A refusal that the kernel can attribute to an entity SHALL name that entity's identifier, so a caller can
retry with a different one rather than re-derive which part of the request failed.

#### Scenario: A blend refusal names the edge it would not blend

- **WHEN** `doc.fillet`, `doc.chamfer`, `doc.fillet_tritangent` or `doc.fillet_variable` is refused
- **THEN** the refusal's `message` carries the kernel's own sentence followed by the identifiers of the
  entities the command was asked to blend, while the error's `kind` stays `refused` and the document does
  not move
