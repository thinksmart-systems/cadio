# Change: Wave 37 Stage 1 Cross-File External Sub-Assemblies

## Why

Stage 1's remaining assembly gap is composition across files. `doc.import_subassembly` copies a
foreign `.cadio`/STEP file's geometry once, and there is no way to keep a definition *linked* to the
file it comes from: a document cannot state that a part is read from `parts/bracket.cadio`, cannot
name a configuration of that file, and cannot notice that the file changed on disk. Engineers
therefore re-import a sub-assembly by hand whenever a leaf part moves, and a mate recorded against a
face of the old import has nothing to re-attach to.

This change adds read-only cross-file links with a deterministic document contract, atomic reloading
with `BRepScope` re-attachment, and a bill of materials that names the file each part is read from.

## What Changes

- **External link contract in `cadio-model`**: `ExternalLink { path, configuration?, digest? }`,
  `SourcePath` (a relative path with one spelling per file), `DocumentLink`
  (`definition` + `source`), `external_cycle` graph refusal, and `content_digest` (SHA-256 of a
  file's bytes). `Occurrence` carries an optional `source` and the document carries `links`,
  emitted as sorted `! link <definition> {json}` lines only when non-empty — so a document with no
  links keeps byte-identical `to_text()` and `digest()`, and `SCHEMA` stays 2.
- **Commands**: `doc.link_component` (link a relative `.cadio`/`.step`/`.stp` file as a read-only
  definition, optionally placing an occurrence) and `doc.reload_links` (re-read every changed link,
  re-solve mates, and report auditable `rebinds`), both with closed schemas, undo/redo steps.
- **Session**: nested `.cadio` files are replayed with `program::replay` and STEP parts are read with
  `cadio_exchange`, recursively, with a load stack that refuses `A -> B -> A` by naming the cycle
  and a project boundary that refuses a path which lands outside the folder the project allows.
- **BOM**: `observe.bom` walks links as it walks nested assemblies, multiplying quantities and
  reporting `source_path` and `part_label` for each linked part.
- **Tests**: `crates/cadio-app/tests/modeling/wave37_external_subassemblies.rs` covers a
  three-level cross-file project, byte-identical legacy text and digest, quantity multiplication,
  disk-edit reload with `BRepScope` re-attachment, and cycle/escaping-path refusals.

## Impact

- Affected specs: `cadio-architecture`.
- Affected crates: `cadio-model`, `cadio-app`.
- Preserves dependency direction, `BTreeMap`/`BTreeSet` determinism, domain-native naming,
  zero `unsafe`, zero `#[ignore]`, and `docs/provenance.md` isolation: every fixture is written to a
  temporary directory at run time, never tracked.
