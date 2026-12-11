# A document remembers how its window was arranged

The shell's browser and properties panes can be dragged. Their widths used to be lost on
every start, which is the kind of friction that makes a tool feel like a demo.

## Context

Two places could hold the widths:

- **A file of the installation's own,** beside the recovery file and the recently-opened
  log. It is state about this window on this machine, and it keeps the document clean —
  ADR 0010 says a document is identity, units and the program, and nothing about how the
  window looked.
- **The document.** Opening a document restores the arrangement its author left, and a
  reader who reopens a part finds the panes where they were when they were thinking about
  it.

## Decision

**The widths are recorded in the document**, as one metadata line beside its identity and
units: `! layout <browser> <properties>`.

- It is metadata, not a record: it does not enter the program, so replay, undo of geometry
  and the command surface are untouched. Arranging the window is **not an edit** — the
  revision does not move and the document is not marked dirty, because a person who is
  only moving a divider has not changed the model. The widths travel with the next save
  because saving writes them from the session.
- The shell applies it when a document is opened or restored, once, and only when nothing
  is being dragged — an arrangement must not fight the hand that is arranging it.
- Reading it is forgiving. A line that is not two finite positive numbers is dropped and
  the defaults are used: an arrangement is a preference, and a corrupted preference should
  cost the preference, not the document.
- Dragging either split writes the widths back into the document, so the next save keeps
  them and the file a colleague opens is arranged the way its author left it.

## What this costs

- A document sent between two people carries one person's pane widths, and opening it
  rearranges the other person's window. That is the price of the requirement that a
  document remembers its own arrangement, and it is worth writing down rather than
  discovering.
- The installation-wide alternative — a `layout` file under the data directory — was
  considered and **rejected** because the requirement is that the arrangement travels with
  the document. If per-machine layout is ever wanted as well, it belongs in a second ADR
  and a second file, not in a redefinition of this one.

## Consequences

- A document is a little larger: one short line, which is nothing beside its program.
- `Document::to_text` gains the line only when a layout exists, so old documents and their
  digests are unchanged.
- The digest covers the layout, because it covers the text — but rearranging does not mark
  the document dirty, so the digest changes under a document that still reports itself
  saved. That is deliberate: the digest answers "is this the text I read", the dirty flag
  answers "did the model change", and a moved divider changes only the first.
