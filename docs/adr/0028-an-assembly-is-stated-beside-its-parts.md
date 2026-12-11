# An assembly is stated beside its parts, as two records

A design source states geometry: five commands that build bodies, each named by its statement. Where
a part sits, how many of it there are, and how two parts fit is not geometry — it is a statement
about parts — and it had no place in the program. A part carried a placement and a fit as values in
the source, so the program said nothing about either: a window could not show where an instance sits,
a bill of materials could not count it, and a reviewer could not read the intent in the saved text.

## Decision

**An assembly is a value in the design source, and it lowers to two records beside the five.**

- `doc.occurrence` states one instance: the definition, the placement, the quantity. An assembly that
  places one definition twice writes two records, and each is its own identity — `product/lid#1`,
  `product/lid#2` — because a bill of materials, an edit and a diff all need to name one instance.
- `doc.fit` states a gap two definitions must land in, with the tolerance the comparison uses.
- The two names live in `cadio_model::commands::ASSEMBLY`, not in `NAMES`. `NAMES` is the
  vocabulary that builds bodies; an assembly record states no geometry at all. That is also why the
  verb table does not grow: a verb is a sentence a person types into the text pane, and an assembly
  is stated in the typed source, which is where the checks and the identity already live.

**The check measures the assembly as placed.** Each instance is its definition's body where the
assembly says, so the pairwise interference pass measures instance pairs, and a fit is measured
between the instances of the two definitions it names — one finding per pair, with both instance ids.
A single part with no assembly keeps measuring its own body where its own placement says, which is
what every earlier project does.

**The window shows instances and hides the definitions.** A definition an assembly places is hidden
in the viewport rather than suppressed: the instances stand for it, but it is still in the model, so
the bill of materials counts it. A suppression stays what a person means by it — "not in this
document" — and the bill honours that.

## What this costs

- **A fit belongs to the assembly now.** `Rule::Fit` still exists for a part that states its own
  placement, but two parts become one declaration in the assembly instead of two mirrored ones.
- **An instance is not a definition.** Editing a placement rewrites the assembly statement that
  states it (`product/lid#2`); editing the definition rewrites the part. The program keeps them
  apart, which is what makes "move one lid" one statement.
- **A part without an assembly is unchanged.** `Part::placed` still lowers nothing extra, so the
  fixtures that predate this keep their programs byte for byte.

**A nested assembly is expanded, not replayed.** An assembly that places another states a tree; the
program states its leaves. Each leaf's placement is its own inside every parent (`Placement::then`),
and its identity is the path it sits on. The check measures leaves, so a fit is answered once per
pair of instances of the definitions it names, and a finding's value carries the paths.

## What is not settled

- The check's report has no source column: a fit finding names the definitions in the entity and the
  instance paths in the value, and the window finds the declaring line by the two definitions the
  record names. A reader of the raw text still has to look the pair up in the source.
- A nested assembly is **measured per leaf**, not counted: `Assembly::leaves` expands the tree with
  each placement composed, the check measures those leaves for interference and for every declared
  fit, and a finding carries the instance paths it was measured between
  (`product/pair/lid#1` ↔ `product/base#1`). What a nested assembly still does not have is a report
  that groups its leaves by the sub-assembly they came from — the paths say it, the rows do not.
