# Design: Wave 37 Stage 1 Cross-File External Sub-Assemblies

## 1. What a link is, in the model

- **`SourcePath`**: a relative path with one spelling per file. Trailing separators and `./` are
  dropped and `a/../b` collapses to `b`. A path may step *up* (`../parts/pin.cadio`) because a
  sub-assembly beside its parts has to be able to name them; a path that is nothing but steps up
  names no file and is refused. Absolute paths are refused at parse time: a document is a file
  someone shares, and `/home/someone/...` describes one machine's disk.
- **`ExternalLink`**: `path`, optional `configuration` (a named configuration of the linked
  `.cadio`), optional `digest` (the SHA-256 lowercase hex of the file's bytes as last read).
  `file_kind()` names the two formats a link can read.
- **`DocumentLink`**: `definition` (the identity the link creates inside this document) plus the
  `source`. A document holds `links`, emitted as `! link <definition> {json}` lines sorted by
  definition and **omitted entirely when there are none**. That omission is the compatibility
  contract: a document with no links writes the same bytes, and therefore the same digest, it wrote
  before links existed. `SCHEMA` stays 2.
- **`Occurrence.source`**: an occurrence of a linked part states where the part is read from, so a
  placement carries its own provenance in a program record rather than depending on a table lookup.
- **`external_cycle`**: a deterministic DFS over a `BTreeMap` link graph returning the first cycle
  as `[a, b, a]`. The session also keeps a runtime load stack, because the graph is only known by
  reading files.

## 2. Linking (`doc.link_component`)

- **Resolution**: the path resolves against the folder the document lives in (or the folder a
  caller named, or the data directory for a never-saved document). What a link may *read* is the
  project root: by default the document's own folder, widened by `set_link_root` when the document
  is one file of a project whose parts live beside it. A file that exists is asked where it really
  is (`canonicalize`) so a symbolic link cannot talk its way out; a file that is not there yet is
  compared where it would land.
- **Caller paths**: a channel names absolute paths because its working directory is not the
  document's. `link_component` accepts such a path and stores the path *relative to the document*,
  refusing one that lands outside the project.
- **Reading `.cadio`**: the file is parsed with `Document::parse` (no tolerance for malformed text),
  its unit checked against the document's (a link across units is refused, never scaled), its named
  configuration checked for existence, and then replayed with `program::replay_in_project` so its own
  links are resolved recursively. The definitions it contributed are namespaced by the link's file
  stem, `spacer/f1`, and each occurrence the file itself made becomes a part of the link:
  `LinkedPart { definition, quantity, placement }`.
- **Reading STEP**: `read_assembly_with_report`, falling back to `read_step_with_report` for a
  single-part file. One definition carries the body; a multi-instance assembly becomes one
  definition with one part per instance at the file's own position, so three plates are one row of
  three rather than three rows to add up.
- **Creation**: definitions become hidden read-only features (their recipe is the link, so no edit
  command has their numbers to change), the link's own definition states the `parts` it holds, and
  one occurrence per part is placed as the file placed it. Placing the link (`place: true`) adds an
  occurrence of the link's definition, or, for a grouping, multiplies the parts' quantities.
- **Atomicity**: the file is read and every refusal raised *before* `checkpoint()`, so a refused
  link leaves the document and its undo history untouched.

## 3. Reloading (`doc.reload_links`)

- **Change detection**: the digest stored on the link's recipe is compared with the file's current
  SHA-256. Unchanged links are reported as `unchanged` and cost nothing.
- **Refresh**: a changed file is re-read with the same reader and applied to the definitions the
  link already has, by identity. A definition the file still states keeps its feature identity and
  takes new geometry, which is exactly what lets downstream references survive: replacing the
  feature would leave every occurrence, mate and anchor pointing at something that no longer exists.
- **Re-attachment**: before the body is replaced, each linked definition's face ids are recorded.
  Afterwards, every mate anchor on those definitions is found again on the new body by the geometry
  the anchor states (its facing normal), the anchor is restated from where the face now is, and a
  `RebindRecord` (`direct_identity` when the face id survived, `signature_fallback` when it was
  found by geometry) is recorded. The records are what `doc.reload_links` reports as `rebinds` and
  what `observe.brep_scope` shows.
- **Refusal**: a link whose file no longer parses, no longer closes, or changed unit is reported in
  `failures` and left exactly as it was — replacing a part with nothing would destroy the assembly
  around it — and the command refuses overall, naming each broken link.
- **One undo step**: the first refreshed file opens the undo step and the rest join it, so
  refreshing five links is one step in the history.

## 4. Bill of materials

`observe.bom` already multiplies a quantity down an occurrence chain. A link definition's `parts`
extend that chain by one kind of edge: a link states how many of each part the file holds, so the
walk multiplies through it exactly as it multiplies through a nested assembly. Each row reports
`source_path` (the file the part is read from, relative to the document) and `part_label` (the name
the part has where it is defined) so a row still says which file a part came from after the link
chain is several files deep.

## 5. Refusals

| Condition | Refusal |
| --- | --- |
| Absolute path | `` `<path>` is an absolute path: a document names an external component relative to the file that declares it `` |
| Path that leaves the project | `` `<path>` climbs out of the project with `..` `` |
| Unsupported extension | `` `<path>` has unsupported extension `<ext>`; a linked component is a .cadio, .step or .stp file `` |
| `A -> B -> A` | `` the external component links form a cycle: a.cadio -> b.cadio -> a.cadio `` |
| Unknown configuration | `` `<path>` states no configuration `<name>` `` |
| Unit mismatch | `` `<path>` is in `cm` and this document is in `mm` `` |
| Malformed document | `DocumentError` from `Document::parse`, with the line number |
| Broken on reload | reported in `failures`, definitions left as they were |

## 6. Limits

- A linked file is read, never written: editing it happens in its own document, which is what
  "read-only definition" means here.
- A linked file that gains or loses a definition between reloads keeps the definitions the document
  already has; new definitions and removed ones are not added or deleted by a reload, because those
  would change the document's structure under the references that use it. Re-linking is the explicit
  way to do that.
