# 0038 — A body states its kind

Status: accepted (2026-11-28)

## Context

`validate` has one contract, and it is the solid's: every edge is used once each way, the mesh encloses
a positive volume, and the Euler characteristic is the one the shell's genus implies. That contract is
correct for a closed body and **false for everything else the kernel can build**. A trimmed patch has
free rims, so each of them is an edge used once, and `EdgeUse` refuses it. A wire has no faces at all, so
`EmptyShell` refuses it before any check can look at its geometry.

The consequence is a shape nobody chose: every open body has to be validated by a *different* function,
or not at all, and whether a `Body` may be handed to `validate` is decided by a reader's recollection of
where it came from rather than by the body. Two callers disagreeing about that is the class of defect
ADR 0034 and ADR 0037 each closed for a different datum: the body was answering a question it had never
been asked.

The roadmap's M1.5 line names the missing datum — "a body's kind: solid, sheet, wire" — and the free-form
work needs it before an open patch can be a first-class result rather than a special case beside one.

## The decision

**One canonical enum, on the body.**

```rust
pub enum BodyKind {
    Solid,
    Sheet,
    Wire,
}

#[serde(default)]
pub kind: BodyKind,
```

- **The kind is on `Body`, not on `Shell`.** A body is the thing a caller holds, the thing a document
  names, and the thing a consumer asks "may I mesh this, may I weigh it, may I fillet it". A shell is one
  connected piece inside it, and a solid with two disjoint shells is two shells of one solid — the same
  kind. Putting the kind on `Shell` would let one body be half solid and half sheet, which is not a shape
  this kernel builds and not a shape a consumer could act on: every reader would have to fold the shells
  back into one answer anyway. `ShellKind` is **rejected as redundant**, not deferred: the fold would be
  the body's answer, so the body is where it belongs.
- **Three variants, and no more.** A "compound" or "mixed" kind would be the same mistake as `ShellKind`
  one level up. A body with no faces and no edges is refused by a check, not given a kind of its own;
  a body that is both a solid and a sheet is not a body.
- **`#[serde(default)]`, and the default is `Solid`.** Every body written before this field existed is
  one the kernel closed, so a document that omits `kind` loads as the thing it actually was. The
  alternative — refusing documents without the field — would break every fixture, probe output and
  saved document for a field whose correct value is already known. The default is stated once, on the
  enum (`#[default]`), so `BodyKind::default()` and a missing JSON field cannot answer differently.
- **The kind is a contract, not a hint.** `validate` dispatches on it and applies exactly the checks that
  contract makes true. A caller that states the wrong kind is refused by name rather than served a weaker
  check.

## What each kind must answer for

The geometric rules are shared — a corner stands on its curve, an edge's curve lies on its face's
surface, a pcurve describes the same run as its edge (ADR 0037), a loop is a chain, and
`tol(vertex) ≥ tol(edge) ≥ tol(face)`. What differs is what a body must *have*.

| Check | `Solid` | `Sheet` | `Wire` |
| --- | --- | --- | --- |
| `EmptyShell` (a shell with no face) | yes | yes | n/a — a wire has no shell |
| `FaceWithoutLoop`, `EmptyLoop`, `OpenLoop` | yes | yes | n/a |
| `DanglingVertex`, `DegenerateEdge`, `VertexOffCurve` | yes | yes | yes |
| `CurveOffSurface`, `Sync3d2d` | yes | yes | n/a — no face to be off |
| `ToleranceOrder` | yes | yes | `tol(vertex) ≥ tol(edge)` |
| `EdgeUse` | every edge **exactly twice**, once each way | every edge **at most twice**; twice must be one each way | n/a |
| `PositiveVolume` | yes | no — a sheet encloses nothing | no |
| `Euler` | yes, when no edge is closed | no | no |
| `EmptyWire` (a wire with no edge) | n/a | n/a | yes |
| `UnexpectedFaceInWire` | n/a | n/a | yes — a face in a wire is refused by name |

- **A sheet's free rim is an edge used once.** That is what makes it a sheet: the surface stops there.
  An edge used twice **the same way** is two faces on one side of one rim, which is not a surface at
  all, and it stays refused; so does an edge used three times.
- **A wire's contract is the edge's geometry, not the face's.** A corner stands on its curve, a run has
  length, and the corner is pinned no more tightly than the edge that ends in it. A wire that carries a
  face is refused as `UnexpectedFaceInWire` rather than silently treated as a sheet, because the two
  statements cannot both be true and guessing which one was meant is how a body becomes unreadable.
- **Nothing is checked twice.** `walk_faces` owns the shell/face/loop/coedge walk and the geometric
  checks beside it, and takes the edge-use rule as a parameter; `Solid` and `Sheet` differ in that
  argument and in the two closed-only checks that follow it. `Wire` is a separate walk because it has no
  faces to walk, and it shares the two helpers it can (`on_curve`, `check_tolerance_order`).

## What would prove this wrong

If a consumer ever needs a body that is genuinely both — a solid with an attached open flange, say —
then folding the shells into one kind is the wrong shape and the datum belongs on the shell after all.
The way to find that out is the first such body: a construction that returns one `Body` whose shells a
reader would act on differently. None asks for it today, and the `ShellKind` this rejects would have to
be introduced with that body in hand, not in advance.

If a stored document ever needs "I do not know what this is" — a reader that cannot tell whether a file's
shells are closed — then `Option<BodyKind>` was the right shape and a defaulted enum is a guess. The
measured way to find out is a reader that would have to guess: no format reader here is in that position,
because a reader that cannot close a shell refuses the body instead of labelling it.

## Consequences

- `cadio-model` gains `BodyKind`, exported from the crate root; `Body` gains `kind` with a serde default,
  so a document written before this field loads unchanged.
- `cadio-kernel::validate` stops being one contract. `validate` dispatches on `body.kind`; the solid's
  rules are unchanged, and the sheet's and the wire's are new. `ValidationError` gains `EmptyWire` and
  `UnexpectedFaceInWire`, both named by `check`.
- Every construction in the workspace states its kind: the kernel's extrusions, revolutions, booleans,
  fillets and shells build `Solid`, because every one of them closes its body. A construction that
  builds an open patch states `Sheet` when it exists.
- The next consumer — an open patch as a modelling result, and a wire as an input to a sweep — arrives
  without a format or a topology change.
