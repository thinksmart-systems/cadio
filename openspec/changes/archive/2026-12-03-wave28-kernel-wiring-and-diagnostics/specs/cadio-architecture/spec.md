## ADDED Requirements

### Requirement: Exact interference measurement in the host's clash and fit reports

`cadio-app` SHALL measure every interference pair — `observe.clash`, `doc.fit` and the interference
highlight — through `cadio_kernel::interference::exact_interference`, and its `ClashPair` result SHALL
carry the exact shared volume and whether the grid answered instead, alongside the fields an older
reader already reads.

#### Scenario: Report an overlapping pair with its exact shared volume and no fallback

- **WHEN** two solid bodies overlap and `observe.clash` (or `doc.fit`) evaluates the pair
- **THEN** the reported pair carries `overlap_volume` equal to the shared volume the B-Rep intersection
  measured, `overlap` equal to it in the same units, `fallback_used` false, and `samples` zero
- **AND** the pair names the two bodies in `a` and `b`, and `entities` names exactly the bodies that
  actually interfere

#### Scenario: Say so when the exact route fell back to the grid estimate

- **WHEN** `general_fuse` refuses a pair that has genuine interior overlap and the ray-grid estimate
  answers instead
- **THEN** the pair reports `fallback_used` true with the `resolution` the estimate was measured at,
  rather than presenting an estimate as an exact volume

### Requirement: One radius law from the record to the kernel blend

`cadio-app`'s variable-radius fillet SHALL evaluate `FilletVariableParams.law` through
`cadio_kernel::blend::fillet_edges_variable`, mapping `FilletRadiusLaw::{Linear, Smooth, Table}` onto
`cadio_kernel::blend::RadiusLaw`, and SHALL read a record that states no law as the linear law its own
`r0`/`r1` state, matching the reading `cadio-design` makes of the same record.

#### Scenario: Blend with a smooth or table law, and with the record's own radii

- **WHEN** `doc.fillet_variable` runs with `law` stating a `linear`, `smooth` or `table` radius, and
  again with `r0`/`r1` and no `law`
- **THEN** each blend builds the body the law describes in one undoable step, the same edge at the same
  two radii produces the same volume whether stated as `r0`/`r1` or as a `linear` law, and a law that
  states no valid radius refuses without moving the body

#### Scenario: Name the entity a blend refused

- **WHEN** a blend command (`doc.fillet`, `doc.chamfer`, `doc.fillet_tritangent`,
  `doc.fillet_variable`) is refused by the kernel
- **THEN** the refusal sentence carries the kernel's own words and the identifiers of the entities it
  was asked to blend

### Requirement: Fuzzy alignment and multi-body booleans through `doc.boolean`

`doc.boolean` SHALL pass `BooleanParams.fuzzy_tolerance` to
`cadio_kernel::fuse::general_fuse_with_options` and `BooleanParams.tools` to
`cadio_kernel::fuse::general_fuse_many`, and the `doc.combine` record it writes SHALL carry both so the
document replays to the same body without a session.

#### Scenario: Combine with a fuzzy tolerance and with tool bodies, then replay

- **WHEN** `doc.boolean` runs with a stated `fuzzy_tolerance` and/or a list of extra `tools`
- **THEN** the stated tolerance reaches the general decomposition, the named tools combine in the same
  one undoable step, every combined source is suppressed so one body survives, the written record
  carries the tolerance and the tools' own recipes, and `program::replay` rebuilds the same body
- **AND** a fuzzy tolerance that states no positive distance is refused by the model rather than
  silently ignored

### Requirement: The heal preset and its per-rule statistics reach the caller

`doc.heal` SHALL start from `HealOptions::industrial()` when `HealParams.preset` is `"industrial"` and
`HealOptions::default()` otherwise, SHALL let a parameter the record states itself override the preset,
and SHALL report `HealReport.rule_stats` in its `HealResult`.

#### Scenario: Heal under a preset and read which rules ran

- **WHEN** `doc.heal` runs with `preset: "industrial"` and again with `preset: "default"` or no preset
- **THEN** each pass runs that preset's rules in one undoable step, `HealResult.rule_stats` states for
  every rule how many candidates it `checked`, how many defects it `fixed` and how many it `remaining`
  left, and the result round-trips through JSON with its statistics intact
- **AND** a preset the model does not state (`"cosmetic"`) is refused with the preset named

### Requirement: Kernel diagnostics reach the agent payload and the inspector

The host SHALL propagate the kernel's own diagnostics into structured payloads: the minimal conflicting
constraint subset QuickXplain names for an inconsistent sketch or assembly system, and the per-rule heal
statistics, while keeping the existing command error formats unchanged.

#### Scenario: Read the conflicting constraints of an over-constrained sketch

- **WHEN** a sketch's constraint system is inconsistent and `sketch.solve` or `observe.sketch` reports it
- **THEN** the result carries `conflicting_constraints` with the indices the kernel's minimal conflicting
  subset named, `sketch.close` refuses before mutating the document and names those indices in its
  sentence, and the sketch status reads the indices beside its own status word

#### Scenario: Read the heal rules in the desktop inspector

- **WHEN** a `doc.heal` call succeeds in the desktop shell
- **THEN** the inspector's heal report block adds a line stating how many rules ran, how much they fixed
  and how much they left behind, naming the rules that left something behind, while the existing
  `inspector:heal:report` control keeps its name and the counts it showed

### Requirement: NURBS surface concatenation and N-sided patch fill as commands

The registry SHALL expose `doc.concatenate_surfaces` (`CONCATENATE_SURFACES`) and `doc.fill_n_sided`
(`FILL_N_SIDED`) as path-free `.off_tile()` recorded commands calling
`cadio_kernel::nurbs_ops::{concatenate_surfaces_u, fill_n_sided_patch}`, building their result through
`cadio_kernel::shell::sheet_body_from_surfaces`, and both names SHALL be part of the vocabulary a design
source writes.

#### Scenario: Join two patches, fill a three-sided hole, undo and replay

- **WHEN** `doc.concatenate_surfaces` runs with two coplanar patches at `G1` and `doc.fill_n_sided` runs
  with a closed three-curve loop and its inward tangents
- **THEN** the concatenation builds one `BodyKind::Sheet` face whose area is the sum of the patches',
  the fill builds a three-face sheet, both validate at the kernel's own `validate`, one `doc.undo`
  removes the last one, and `program::replay` rebuilds the remaining sheet from its record
- **AND** a record stating no patch is refused by the model, and a boundary that does not close is
  refused in the kernel's words rather than approximated
- **AND** both commands declare closed parameter schemas with `additionalProperties: false`, take no
  path, and `the_scoped_commands_are_the_reviewed_ones` is unchanged

### Requirement: Sheet construction belongs to the kernel

Building a `BodyKind::Sheet` from NURBS surface patches — faces, boundary loops, domain and pcurves —
SHALL live in `cadio-kernel`, and `cadio-design` SHALL reach it rather than carrying its own copy,
preserving the dependency direction in `docs/architecture.md`.

#### Scenario: One sheet builder serves the design front end and the host

- **WHEN** a design source's `Part::concatenate_surfaces` / `Part::fill_n_sided` builds a sheet body, and
  when the host's `doc.concatenate_surfaces` / `doc.fill_n_sided` builds one
- **THEN** both call `cadio_kernel::shell::sheet_body_from_surfaces` and produce the same topology for
  the same patches, and `cadio-design` names no body-construction algorithm of its own
