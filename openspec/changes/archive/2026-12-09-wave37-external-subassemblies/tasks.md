# Tasks: Wave 37 Stage 1 Cross-File External Sub-Assemblies

- [x] 1.1 Add `SourcePath`, `ExternalLink`, `DocumentLink`, `SourceError`, `SourceFileKind`,
  `Occurrence.source`, `Document.links`, sorted `! link` emission (omitted when empty, so a document
  with no links keeps byte-identical `to_text()` and `digest()`), strict parsing, `content_digest`
  and `external_cycle` in `crates/cadio-model/src/{occurrence.rs, document.rs, lib.rs}`.
- [x] 2.1 Declare `LINK_COMPONENT` (`doc.link_component`) and `RELOAD_LINKS` (`doc.reload_links`)
  with closed `LinkComponentParams` / `ReloadLinksParams` and validation in
  `crates/cadio-model/src/commands.rs`.
- [x] 3.1 Read linked `.cadio` files recursively through `program::replay_in_project` and STEP parts
  through `cadio_exchange` in `crates/cadio-app/src/session/links.rs`, with a load stack that names
  a cycle, a project boundary that refuses an escaping path, and one definition per part plus one
  `LinkedPart` per placement.
- [x] 3.2 Register `doc.link_component` and `doc.reload_links` in
  `crates/cadio-app/src/session/builtin.rs`, wired to `Session::link_component` and
  `Session::reload_links` with one undo step each and closed result types.
- [x] 4.1 Reload changed links by identity, re-attach mate anchors through the geometry the anchor
  states, record `RebindRecord`s, re-solve mates, and report `failures` without corrupting state in
  `crates/cadio-app/src/session/{links.rs, mod.rs}`.
- [x] 4.2 Multiply quantities through link `parts` in `observe.bom` and report `source_path` /
  `part_label` per row in `crates/cadio-app/src/session/mod.rs`.
- [x] 5.1 Cover a three-level cross-file project, byte-identical legacy text and digest, recursive
  bill multiplication, a disk edit reloading into an `BRepScope` re-attachment, and cycle/escaping
  refusals in `crates/cadio-app/tests/modeling/wave37_external_subassemblies.rs`.
- [x] 5.2 Add `doc.link_component` / `doc.reload_links` contracts to
  `crates/cadio-app/tests/agent/command_contract_matrix.rs` and keep the reviewed
  path-scoped-command set exact.
- [x] 6.1 Author the `wave37-external-subassemblies` OpenSpec artifacts and pass `fmt-check`,
  `deterministic-collections`, `naming`, `test-layout`, `spec-check`, `clippy -D warnings`, the
  `cadio-model` / `cadio-design` suites, the `modeling` `wave37_external_subassemblies` slice, and
  `just test-agent`.
