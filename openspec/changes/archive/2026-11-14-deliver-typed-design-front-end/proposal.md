# Proposal

## Why

The document program exists: a document saves as records, replays to the same
identities, diffs by identity and arrives as a reviewable patch. What authors those
records today is a window, a click at a time. That produces a part nobody can review
before it exists, and it leaves the two properties a mechanical design needs — a rule
that can be stated and an answer that can be checked — with no home.

The verb surface (`docs/adr/0007`) made a part writable as text and proved the pattern:
written text lowers to the same records a click produces. It also reached its own limit.
Its references are `f1`, `f2`, so inserting one statement renumbers every statement after
it, and that renumbering is precisely what a window writing back cannot afford.

This change gives the program a typed author: a Rust crate, one statement per feature, a
rule stated beside the geometry it constrains, and an edit that lands on one statement.

## What Changes

- **A design source is a Rust crate.** Parts are functions, features are statements, and
  every feature carries the identity it declares (`back_cover/shell`, `frame/usb`).
  Lowering produces the document program records the rest of the stack already consumes.
- **Units are types and typestate carries the preconditions.** A length cannot be added to
  a length in another unit; only a closed profile extrudes; only a plate is cut; only a
  checked design exports.
- **A rule is a value in the source, and a check answers it.** Minimum wall, mass bound,
  fit and clearance are declared beside the geometry, and `design check` reports one line
  per finding under a header naming the kernel, the unit and the tolerance.
- **A refusal is data the source confirms.** A feature the kernel refuses is reported with
  its capability, entity, location and reason; a source that means to keep it says so with
  a reason, and an unconfirmed refusal fails the gate.
- **A write-back writes one statement.** Adding a feature, changing a value and removing a
  feature are range replacements on the parsed source, and each touches exactly one
  statement however many physical lines it occupies. A feature authored inside a loop is
  reported with the loop's location and edited there.
- **The document format gains a record-level source location.** The format moves to
  version 2 in place: a reader accepts version 2, and a version-1 file is refused with both
  versions named.
- **`cadio-model` owns the shared command vocabulary.** Record names, parameter types,
  validation and refusal words live beside the model, so the registry and the design front
  end quote one set rather than two.
- **A project file declares the inputs, the policy and the outputs.** `Cadio.toml` names
  the source crate and its entry points, the document unit, the kernel version, the check
  policy and the exports. It carries no geometry and no state.

## Impact

- New crate `cadio-design` at host level: it depends on Model, Kernel and Exchange (its export
  entry reaches the writers), and no core crate depends on it. `cadio-model` gains the command vocabulary, record provenance and format
  version 2. `cadio-app` references the model's vocabulary, and its text pane becomes a
  reader of the program (`docs/adr/0024`).
- The change builds on the document program and the kernel that exist today. Where the
  kernel refuses a capability, the design reports the refusal and the corresponding rule
  reports that it could not be answered — both are outcomes this change demonstrates.
- No derived artifact enters the repository: the check's answer is a call's output, and the
  tool's cache lives under the user's cache directory.
