## ADDED Requirements

### Requirement: Cross-file external component links in the engineering model

`cadio-model` SHALL declare a read-only external link as a relative source path with an optional
named configuration and an optional content digest (`SourcePath`, `ExternalLink`, `DocumentLink`),
carry a link on `Occurrence` and the document's links on `Document`, and serialize them as sorted
`! link` lines omitted entirely when no link exists. A document with no links SHALL therefore keep
byte-identical canonical text and SHA-256 digest at `SCHEMA = 2`.

#### Scenario: Link, save, and replay a nested cross-file project

- **WHEN** a root `.cadio` document links an external sub-assembly `.cadio` that links an external
  part `.cadio` and an external `.step` part, and the root is saved and opened again
- **THEN** the definitions the files state are read once each under namespaced identities, the
  occurrences keep the placements the files made, the saved text names every file relatively with
  no absolute path, and replaying the saved text rebuilds the same features at the same volumes
- **AND** a document with no links writes the bytes and digest it wrote before links existed

#### Scenario: Refuse an absolute path, an escaping path, and a cyclic link graph

- **WHEN** `doc.link_component` names an absolute path, a path that lands outside the project, or a
  file whose link graph returns to a document already being read
- **THEN** the command refuses by name — absolute path, escaping path, or the cycle as
  `a.cadio -> b.cadio -> a.cadio` — and creates no feature and no undo step

### Requirement: Atomic external link reload with BRepScope re-attachment

`cadio-app::session` SHALL link a relative `.cadio`, `.step`, or `.stp` file as read-only
definitions, and `doc.reload_links` SHALL refresh a link whose file changed. A changed definition
SHALL keep the identity it has and take the new geometry, every mate anchor on it SHALL be found
again on the rebuilt body and restated, and each re-attachment SHALL be recorded as a rebind. Mates
SHALL be re-solved, and a link whose file no longer reads SHALL be reported and left as it was.

#### Scenario: Edit a leaf part on disk and reload the document that links it

- **WHEN** a leaf `.cadio` part is edited on disk and `doc.reload_links` runs in a document that
  links it and mates it to a local body
- **THEN** the link is refreshed in one undo step, the mated face is re-attached on the rebuilt body
  with a recorded rebind (`direct_identity` or `signature_fallback`), the assembly still solves, the
  bill measures the edited part, and a second reload with unchanged files reports it as `unchanged`
- **AND** a link whose file no longer parses is reported in `failures` while the definitions it had
  are left in place

### Requirement: Recursive bill of materials across external links

`observe.bom` SHALL expand a linked component's stated parts as it expands a nested assembly,
multiplying quantities down the chain, so three sub-assemblies that each hold two plates are one row
of six, and SHALL report the source path and part label each linked row was read from.

#### Scenario: Count a part three link levels deep

- **WHEN** a root document places three instances of a linked sub-assembly whose own link places one
  leaf part
- **THEN** the bill reports one row of three for that leaf, naming the file the part is read from and
  the label it carries where it is defined
