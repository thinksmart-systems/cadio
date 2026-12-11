# What a boolean returns: one shell per piece, and no merged faces

`combine_bodies` unions, subtracts and intersects solids whose faces are planes, by subdividing them
into cells and classifying each cell by a ray cast. Two questions about its *result* had no decision
written down, and the code answered one of them by refusing.

## Decision

**A result is one closed shell per connected piece.** A removal whose tool crosses the kept body
leaves two solids, and a union of two solids that do not touch is two solids: each is a shell, the
body's volume is the sum of theirs, and the Euler check counts a shell's characteristic rather than a
body's. Refusing them made the closure smaller than the model: `Body` already holds a list of shells,
the mesher, the mass properties and the gap measurement all walk every shell, and only the validator
and one line of the boolean said otherwise. The pieces are split by which faces share an edge, which
is what "connected" means for a closed surface.

**A result is cells, and a reader joins them into faces.** The decomposition leaves coplanar
neighbours as separate cells, so a plate's top face with a hole in it is sixteen cells where a person
sees one face with a hole. `merge_faces` joins two cells that lie on one surface and share one seam:
the seam stops being an edge, the two rings become one, and each cell's inner loops come along. The
join is offered to a *reader* — the design check, the viewport, an exporter — and not applied inside
`combine_bodies`, because the cells are what a later boolean is decomposed from: joining them first
changed what the next boolean saw and a chain of cuts that had worked refused instead. A pair that
shares a second seam as well stays two faces: their join would be a face whose ring walks that seam
twice, and a ring here is simple.

**A coincident face is decided by which way it faces; a tangent contact is not decided at all.**
A cell lying on the other body's surface has no side to be on, and the classification needs a policy:
for a union, a cell is kept when the other surface faces the same way — both are the outer boundary
there — and dropped when the two face each other, because the seam is inside the result. That is what
makes two boxes sharing a face one solid of their summed volume, and it is what `fixtures/design/refused`
used to demonstrate; the fixture now states a *cut* whose tool meets the kept body face to face, which
still has no side to keep and is refused in those words. A *tangent* contact — two boxes meeting along
an edge, enclosing nothing — is refused with the edge that does not close named, so a reader can go and
look at it instead of reading "not a manifold".

**An oblique axis is outside the round-feature closure.** `combine_cylinder` builds a rim as a circle
on a plane parallel to the plate's, so a tool that leans cannot meet it; a cut at any angle is a
different closure (`cadio_kernel::cut`), and the refusal says which one to use.

## What this costs

- **A caller must count shells.** Anything that assumed one shell now has to sum over them; the
  mesher, the mass properties and the gap measurement already did.
- **Face counts are cell counts.** A face count read off a boolean result is not the count a merged
  modeller would report, and the roadmap says so beside the numbers.
