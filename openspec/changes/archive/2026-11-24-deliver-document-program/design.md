# Design

## Shape of the artifact

One file, one document, three sections, line-oriented and canonical:

```text
# cadio-document 1
! documents fx "Fixture document"
! units mm
+ f1 create_body {"profile":"ring","size":100} -> {}
+ f2 set_feature {"id":"f1","size":120} -> {}
-- report
= stamp kernel 0.1.0 closure 3f9a1c
= body f1 faces 192 edges 4 vertices 0 volume 823400.0 area 19100.0
= refusal f3 boolean {"capability":"free-form-boolean","reason":"intersection curve is not representable"}
```

- `#` is the format line: name and schema version. A reader that does not know
  the version refuses the file.
- `!` is document metadata: identity, name, units.
- `+` is one program record: command id, command name, parameters, resolved
  entities.
- `--` starts the report section; `=` records are derived and never authored.
- Parameters are JSON objects rather than a new syntax. The registry already
  derives a schema per command and the driver already speaks JSON; a second
  grammar would be a second parser and a second way to be wrong. The readable
  language in P6 replaces this, and it replaces it by parsing to the same
  program.

Records are canonical: the same document always produces the same bytes, so a
document digest is meaningful and a patch can be bound to a version.

## Program records

A program record is `id`, `command`, `params`, `resolved`.

- `id` is stable for the life of that command in the document. It is what a diff
  compares by, what a review comment attaches to, and what a later command uses
  to refer to an earlier one.
- `command` is a registry name. An unknown name is a load error, not a skip.
- `params` is the command's typed parameters in JSON, exactly as the driver
  already accepts them.
- `resolved` is the result of the selection the command performed, as entity
  identities: `{"edges":["e17","e23","e41","e52"]}`. A command whose parameters
  name a filter, and whose record does not also name what the filter hit, is
  incomplete: an agent could not check it and a rebuild could not report drift.

Commands with no identity payload — `view.fit`, any session action — never enter
a program. The document is not a session log.

## Report records

The report is derived. It exists so that a reader sees intent and result
together, and so an agent can verify its own change without rendering.

- Every report record is computed from the program plus the model.
- The section is regenerated on load. It is never hand-edited: a load discards
  whatever the file said and re-derives it.
- The stamp names the kernel version and the capability closure digest that
  produced it. A report whose stamp no longer matches is regenerated, and a
  regeneration that changes the report is a reviewable event, not a silent
  update.
- A refusal appears in the report with the capability and reason a refused call
  returns, so the text, the ribbon and the agent quote one sentence.

## Identity-level diff

A diff compares two documents by identity, in this vocabulary:

| Change | Meaning |
| --- | --- |
| `ParameterChanged { command, key, from, to }` | A typed value changed |
| `CommandAdded` / `CommandRemoved` | A command exists in one version only |
| `ResolutionChanged { command, kind, from, to }` | The same intent now selects different entities |
| `CapabilityRefused` | A command that evaluated before is refused now, or the reverse |
| `ReportChanged { subject, field, from, to }` | A computed value changed: volume, face count |

`ResolutionChanged` is the one that matters most: it is how a parametric model
breaks when an upstream change moves a fillet's target, and it is invisible in a
line diff.

## Patch

```text
Patch { base: DocumentDigest, document: <full new text>, changes: [Change] }
```

- The patch carries the whole new text, not a line diff. A line diff of a
  structured document hides identity-level meaning in line numbers, which is the
  problem this ADR set exists to avoid. The `changes` list is what a reviewer
  reads; the text is what is applied.
- `base` names the digest the patch was computed from. Applying against a
  different digest is refused, with the two digests reported. Merging concurrent
  patches is out of scope; a refusal is the correct first behaviour.
- Applying is atomic: either every record is in the new document or none is. A
  patch whose program contains a refused capability is refused as a whole.
- Applying is idempotent: applying the same patch twice produces one change,
  because the second application sees its own digest as the base.

## Sessions, not documents

Connection and view state — camera, selection, hover, panel widths, pending
preview — never enter the document. `docs/adr/0005` crossing rule 3 is the test:
if it cannot be replayed from text alone, it is not state. The document therefore
never needs to know which pane was open, and a load never restores someone else's
camera.

## Refusals at the boundary

Loading is a trust boundary. Four things are refused with a located error rather
than repaired, dropped or guessed:

1. an unknown schema version;
2. an unknown command name;
3. parameters that do not satisfy the command's schema;
4. a program record whose resolved identities do not exist in the document.

Silent tolerance here would make a corrupt document look like a smaller valid
one, which is the failure mode that makes a format untrustworthy.

## Verification

- Round-trip: parse(serialise(d)) == d, and serialise is canonical (stable bytes).
- Replay: a program replays to the same identities, so a reload preserves review
  anchors.
- Report: regeneration from the same program and kernel version is identical; a
  changed stamp triggers regeneration; a hand-edited report record is overwritten.
- Patch: version mismatch is refused; double application is one change; a patch
  containing a refusal applies nothing.
- Diff: changing one parameter yields exactly one `ParameterChanged`; a rebuild
  that changes a resolved set yields exactly one `ResolutionChanged`.
- Boundary: each of the four refusals has a case and a located error message.

## Alternatives rejected

- **A line diff as the patch.** Cheap, and it makes the review vocabulary
  positional, which is exactly what breaks when a command is inserted at the top.
- **A binary document with a text view.** Two representations, one of which is
  authoritative only by convention.
- **Storing the session in the document.** Camera and selection would be
  replayed, so opening a file would move someone else's view; and a document
  would differ because of where the mouse was.
- **Reading an existing format as the document.** A source file's structure
  reflects its origin's design, not our document's; the reader stays in Exchange.
