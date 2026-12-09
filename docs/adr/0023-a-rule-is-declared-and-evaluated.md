# A rule is declared in the design source, and evaluation answers it

A part is not finished when it builds: the wall has to be thick enough, the display has to
clear the frame, the battery has to keep its distance, the mass has to fit the budget. Those
are facts about the geometry that comes out, so they belong in the design source as
declarations and come back as evaluated answers.

`docs/adr/0006-text-for-state-calls-for-actions.md` states the pattern already: *declare,
evaluate, report*. This ADR names where each of the three lives now that the authored form is
a Rust crate.

## Decision

**A rule is a value in the design source. Its answer is a call's output.**

```rust
Part::new("frame")
    .feature("wall", body_command(120.0, 160.0, 1.5, 1.5))
    .expect("one distinct id")
    .rule(Rule::MinWall(mm(1.2)))
    .rule(Rule::Mass {
        max_grams: 180.0,
        density: Some(0.00124),
    })
```

A rule names a quantity, the bound it must hold and the tolerance the comparison uses. It is
a value in the source, so a reviewer reads it beside the geometry it constrains and a change
to a rule is one line in the diff.

The answer arrives from `cargo run --bin design -- check`, one line per finding, header first.
The lines below are the check's own output for `fixtures/design/stand`, then the refusal
`fixtures/design/refused` prints:

```text
# kernel=cadio-kernel 0.4.1  units=mm  tol=0.000001
clear  interference           assembly              1 pairs  ok
rule   min_wall(1.3)          frame                6.00 at 26/27  ok
fit    clearance(>= 5.00)     lid ↔ frame          20.00 at lid:22/22:frame  ok
fit    gap(20.00 ±0.10)       lid ↔ frame          20.00 at lid:22/22:frame  ok
```

```text
refuse doc.boolean            lid                  unsupported capability `boolean union`: a cell lies on the other body's surface: coincident faces are outside this closure @ src/lib.rs:13  refused
```

The header states the kernel version, the unit and the tolerance, because those are what the
numbers mean. The same source, the same version and the same tolerance produce the same bytes,
which is the determinism contract the kernel already carries, extended to the answer.

## Three tiers, each with the claim it can keep

| Tier | Mechanism | What it proves | Cost |
| --- | --- | --- | --- |
| **Type** | units as types, `Profile<Closed>`, `Plate`, `Checked` | the structure is legal: a length carries one unit, an open outline is not extruded, a plate is what a cut accepts, nothing exports before it is checked | free |
| **`const`** | interval arithmetic in `const fn` | the arithmetic holds: a tolerance stack's worst case, an axis-aligned overlap | free |
| **Check** | the kernel, on the evaluated model | the geometry of *this* build holds: walls, fits, clearances, mass | milliseconds per feature |

The tiers are ordered by strength, and each says what it proves. A type proves that an
illegal combination is not written down. A `const` proves a number. A check proves a shape on
this machine, at this version, within this tolerance — and its output says which machine,
version and tolerance, so a reader knows exactly how strong the answer is.

## A refusal is data the source confirms

The kernel refuses, by name, what its closure does not cover. In a design source a refusal is
an outcome of a feature, so it is reported as one:

```text
refused  hole 1.6 at (12, 40) on back_cover: this closure cuts a round hole through a plate
```

A source that means to keep that feature says so, with a reason, and the gate accepts it:

```rust
.allow_refused("hole", "this closure cuts round holes through plates; the port is a slot here")
```

An unconfirmed refusal fails the check, so a design cannot quietly be missing a feature it
asked for. This is the same shape as `#[allow(dead_code)]`: the language lets you accept the
limit, and it makes you say why.

## Nothing derived is committed

A rule's answer is output. It is not written back into the source, and no generated report or
digest is kept in the repository. Two reasons, both practical:

- an answer stored beside the input can be stale, and a stale answer is worse than a fresh
  calculation;
- an answer that is calculated is never stale, and the calculation is fast enough to repeat
  (the kernel evaluates a boolean in 1–9 ms, and `cargo check` of a warm crate in 0.31 s).

Where the answer must travel — a review, a supplier, a release — the artifact is the export
(STEP, STL) and the check output attached by the pipeline that ran it. Both state the version
and the tolerance that produced them.

## What this costs

- **A rule needs a meaning.** "Minimum wall" is a measurement over a surface, so the kernel
  has to define where it is measured and to what tolerance. A rule whose meaning is vague is
  a rule nobody dares leave on, which is why each rule ships with its definition and its
  measured value.
- **A rule can be refused.** A rule that needs geometry the closure does not evaluate is
  reported as refused, with the reason, rather than skipped. `min_wall` over a free-form face
  is such a case today.
- **The answer costs a build.** The check runs the project's binary, so the first run pays
  the compile. The measurement above is a warm crate.

## Consequences

- `openspec/changes/deliver-typed-design-front-end` carries the requirements: the check
  states its kernel, unit and tolerance; identical input gives identical bytes; a refusal is
  reported and must be confirmed.
- The roadmap's design-rule decision is answered for the authored form: a rule is a value in
  the source, and the report is a call.
- The capability matrix gains a second reader: a rule names the capability it needs, so a
  refusal quotes the same words the matrix and the ribbon quote.
