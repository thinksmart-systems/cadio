# A boolean of two prisms is a boolean of their outlines

The kernel gained its first booleans that need no surface intersection: two prisms on one
plane, swept along one axis, combined by combining their outlines. This records why that is
exact, where it stops, and what a document keeps of it.

## Decision

**`combine(first, second, operation)` works on the arrangement of two outlines.**

- Every edge is split where it crosses an edge of the other loop, each piece is classified
  by which region it lies in, the pieces each operation wants are kept, and the kept pieces
  are stitched back into loops. A loop inside another is a hole and is written the other
  way round; the outer loop comes first, because that is what a profile means.
- The result is swept again, so the solid's mass properties stay exact: the operation never
  meets a surface, and nothing is tessellated on the way.
- The operation is `Union`, `Removal` (the first minus the second) and `Intersection`,
  which are the capability's own names — the closure text for each now names this route
  beside the cylinder-in-a-box one.
- `doc.boolean { a, b, operation }` builds the combined body, **suppresses** the two
  sources rather than deleting them, and the window fills `a` and `b` from the selection.
  `subtract on: f1 with: f2` is the written form.

## Where it stops, and why each stop is a refusal rather than a guess

- **Outlines that touch without crossing** — a shared edge, a shared vertex, a vertex on the
  other loop — are refused by name. Those are exactly the cases where a tolerance decides
  the answer, and a wrong answer silently changes the solid; the split-and-classify loop
  cannot state a coincident edge.
- **An arc in an outline** is refused: it would need an arc-to-line intersection.
- **A profile with holes** is refused as an *input* to a combination: two outlines are two
  boundaries, and a boundary with a hole inside it is a third. A **result** with a hole is
  kept: the recorded outline carries its holes, so subtracting an island out of the middle
  of a plate is a pocket, not a refusal.
- **Two bodies on different planes or at different depths** are refused: their outlines say
  nothing about each other.

## What the document keeps, and what it does not

The result records the outline it produced, as a `doc.create_profile` recipe, so it reopens
and rebuilds exactly. What it does **not** record is the operation: editing a source body
afterwards does not recombine the result. A live boolean feature — one whose recipe names its
two inputs and rebuilds when either changes — is deferred, and it is the next step here, not
a hidden behaviour. Until then the honest statement is: the sources are suppressed, the
result is a new body, and the history shows what was combined.

## Exchange, and where it stops

`tessellate` meshes planar faces and cylinder/cone bands, and `cadio-exchange` writes ASCII
STL with the unit in the solid's name. The rule that makes the mesh watertight is the same
rule that makes the counts agree: two faces sharing an edge sample it the same way.

- **A face with a hole is meshed by bridging it.** The hole is walked into the outer ring
  along the shortest pair of points that crosses neither boundary, both rings are oriented
  so the merged outline is simple rather than wrapping the hole twice, and the result is ear
  clipped. That is what makes a plate with a hole, a pocket, and a revolved tube (annuli
  plus bands) exportable — and it is why **cones are reachable**: a tapered revolve was
  refused at its annulus caps before, and is meshed now.
- The refusal that remains is a hole whose every bridge crosses a boundary — a hole that is
  not actually inside the face. Nothing a person can draw produces one; the guard stays so
  the mesher cannot emit a self-overlapping mesh if something ever does.
- **STL has no units**, so the unit is written twice: in the solid's name (`solid cadio
  mm`), which is where a parser looks, and in a `// unit: mm` comment, which a person reads.
  `//` is not STL grammar, so the comment is a line a reader must skip — ours does, and the
  name is the copy a strict parser keeps.
- A partial answer is worse than a refusal here: a mesh that closes but encloses the wrong
  volume is a file someone will manufacture from. The tessellator earned that sentence — a
  twisted band still closes and still has the right counts while enclosing −209 instead of
  +628, which is how the ring orientation was found.
