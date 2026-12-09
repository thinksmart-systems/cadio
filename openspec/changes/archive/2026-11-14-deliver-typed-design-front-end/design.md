# Design

## A project

```text
ereader/
  Cadio.toml            inputs, policy, outputs
  src/lib.rs            the source: one function per part, one statement per feature
  src/bin/design.rs     the builder binary the shell invokes (scaffolded by `cadio init`)
```

`Cadio.toml` names what the tool must know and nothing else:

```toml
[project]
units  = "mm"
kernel = "cadio-kernel 0.4.1"

[design]
crate = "."
entry = ["back_cover", "frame", "product"]

[check]
tolerance = "1e-6"
fail_on   = ["rule_fail", "unallowed_refusal", "fit_out_of_band"]

[export]
dir = "out"
```

Geometry lives in the source; identity, history and window layout live in the document
program. The project file holds what a *policy* decision looks like — the unit every length
is recorded in, the kernel version the answers belong to, the tolerance a comparison uses,
and what counts as failure.

## Data flow

```text
lib.rs --syn--> syntax tree --lower--> Document Program --kernel--> model
                        |                        |
                        |                        +--> export (STEP, STL)
                        +--range edit<-- the shell
```

One direction for building, one direction for editing. The window never holds a second
model: it invokes the project's builder binary as a subprocess and opens the program that
prints.

```text
cargo run -q --bin design -- emit      # the document program
cargo run -q --bin design -- check     # rules, fits, clearances, refusals
```

The subprocess boundary keeps the shell independent of the user's crate: no dynamic linking,
no ABI, no second copy of the model. It also means the shell, a CI job and an agent run the
same two commands.

## Identity

A feature's identity is the id written in the source, qualified by its part:
`back_cover/shell`, `frame/usb`. The record renders it as its record id, and everything
downstream quotes the same string — the check's findings, a refusal, a pick, a patch.

- **The id is required**: `feature` takes it as its first argument, so a feature without one
  cannot be written. The window writes an id when it appends a statement; the id is in the
  diff, where a person can rename it.
- **The id is unique within its part**, checked while the statements are made: lowering refuses a
  duplicate and names both the line that had the id first and the line that repeats it, which is
  what also catches an id built at runtime (`format!("boss_{i}")` inside a loop) or a part
  assembled from helper functions. Reading the whole function before it runs is the `#[part]`
  macro's work and is not written yet (P6b, `docs/roadmap.md`); lowering is the contract, so a
  project that writes its parts without a macro stays correct. Two parts may each hold a
  `shell`, because the part qualifies the identity.
- **An id carries no `/`**, the character that separates the part from the feature.
- **Renaming declares a new identity**, recorded as a removal and an addition, so a review
  sees the identity change.
- Inserting a statement leaves every other identity untouched, which keeps an edit's diff to
  one statement and makes the retarget report in `deliver-document-program` meaningful
  rather than noisy.
- **A computed id derives from the design's values**: a loop names its items
  (`format!("boss_{name}")`) or counts them. `emit` twice produces identical bytes, and that
  gate is what keeps a clock or a random draw out of an identity — the same determinism the
  kernel already promises for topology.

## Lowering

One statement lowers to one record. The mapping follows the command vocabulary the registry
already speaks, so a design produces records a clicked part could have produced.

| Source | Record |
| --- | --- |
| `.feature("shell", Shell::new(mm(8.0))...)` | `doc.create_body` / `doc.create_profile` with the shell's parameters |
| `.feature("usb", Port::rect(...).on(Side::Left))` | the port's construction record plus the boolean that removes it |
| `.sketch(...).dimension(Length { segment, value })` | `doc.create_profile` plus `doc.dimension { id, segment, kind, value }` |
| `.fillet(Radius(mm(6.0)))` | `doc.fillet` |

A drawn outline follows `docs/adr/0021`: a loop of lines and arcs, and each dimension a
**pull** on one segment (`kind` is `length` for a straight segment and `radius` for a
half-turn arc). The design source expresses a pull as a value on the sketch, so a driven
outline arrives as the same dimension records the window writes.

Units convert at construction: a `Length<Inch>` becomes the project's unit once, and the
record carries the number in the document's unit. A length that would need a conversion this
stack cannot state is a compile error, which is where that decision belongs.

## Write-back

Three edits, each a range replacement on the parsed source:

| Edit | Anchor | Written |
| --- | --- | --- |
| add a feature | the part's last feature statement | one statement |
| change a value | the literal that carries it | that literal |
| remove a feature | the statement itself | its removal |

The criterion is **one statement changes, whatever its physical line count**. Measured on a
sample design (the change tasks): replace 1 line, append 1 line,
remove 1 line; a value that crosses rustfmt's width changes 4 lines and an over-wide appended
statement changes 6, and both remain inside the statement they belong to. Parse is
0.83–1.06 ms and a write-back 39–88 µs, so the interactive path is the cheap one.

**Formatting belongs to the repository.** The tool writes text that parses; `cargo fmt`, a
hook or an editor formats it. A formatted file plus one changed statement means formatting
can only touch that statement, so the invariant holds while the tool stays free of a
formatter and a rustfmt version.

**A feature authored inside a loop** is reported with the loop's location (`src/lib.rs:19`) and
the loop is offered as the edit target; every other statement of the part stays editable. The
rule is general: an edit names the statement that owns the change, and the tool offers only
statements it can render.

## The check

`design check` prints a header and one line per finding:

```text
# kernel=cadio-kernel 0.4.1  units=mm  tol=1e-6
rule   min_wall(1.20)         frame                    2.00  ok
rule   mass(<= 180 g)         product                 172 g  ok
fit    gap(0.20)              frame                   0.197  ok
clear  battery -> back_cover  back_cover               0.41  ok
refuse hole 1.6               frame                  closed  refused
```

The four columns after the kind are the subject, the entity, the measured value and the
outcome; a refusal carries its reason where the value would be, followed by the outcome.

- **Ordering is deterministic**: findings sort by part, then by rule, then by entity, so the
  same design at the same version and tolerance prints the same bytes.
- **The header carries what the numbers mean**: kernel version, unit, tolerance. A comparison
  is stated with its tolerance, so a reader knows the strength of the answer.
- **A rule that cannot be answered is reported** as `rule … refused: <the kernel's words>`,
  rather than silently passing.
- **Exit status distinguishes three outcomes**: all findings pass, a finding fails, or the
  run itself failed. A failing rule is data; a crash is not.

## Refusals

A refused feature is an outcome, reported with the capability, the entity, the location and
the reason the kernel gave. A source that intends to keep it confirms it:

```rust
.allow_refused(Hole, "this closure cuts round holes through plates; the port is a slot here")
```

An unconfirmed refusal fails the check. This is what keeps a design from quietly missing a
feature it asked for — the source keeps reading as a design either way.

## Document format version 2

Each program record gains `at: file:line`, the source location that produced it, so the
window can open the source at the statement and a finding can name its line. The format
moves to version 2 in place: a reader accepts version 2 and refuses a version-1 file, naming
both versions in the refusal. The existing rule in `deliver-document-program` already states
that an unimplemented version is refused with both versions reported; this change uses it.

## Ownership

- `cadio-model` owns the command vocabulary: record names, parameter types, validation and
  refusal words. The registry references it and so does `cadio-design`, which is what makes
  "one set of refusal words" true rather than aspirational.
- `cadio-design` owns lowering, the write-back edits, the rules and the check's output.
- `cadio-kernel` owns every geometric answer the check reports, and the words it refuses in.
- `cadio-app` owns the window: it invokes the builder binary, opens the program, and offers
  the three edits.
- No core crate depends on `cadio-design` or `cadio-app`.

## Slices

| Slice | Delivers | Demo that closes it |
| --- | --- | --- |
| **T0 Units and values** | `Length<U>`, `Profile<Open>`/`Profile<Closed>`, `Plate`, `Checked` | A length in another unit is a compile error; an open outline cannot extrude; only a checked design exports |
| **T1 Lowering** | one statement per feature, part-qualified identity, `Cadio.toml`, the builder binary | `design emit` prints the program for the sample design; identities match the source |
| **T2 Source location** | record `at: file:line`, format version 2 | A version-1 file is refused with both versions; a version-2 record names its line |
| **T3 Check** | rules, fits, clearances, refusals, deterministic ordering, exit status | A wall pulled to 2mm fails inside a second, naming entity, quantity and value |
| **T4 Confirmation** | `allow_refused` and the gate | An unconfirmed refusal fails; a confirmed one passes and keeps its line |
| **T5 Write-back** | the three edits, range replacement, loop reporting | An edit touches one statement; a loop feature reports its loop |
| **T6 In the window** | open a project, show findings, apply an edit | A person opens a project, sees the failing rule, changes the wall, sees it pass |

T0–T1 are the tracer: a real part, lowered and emitted, with no window involved. T6 is the
first slice a person can watch, and it needs T0–T5.
