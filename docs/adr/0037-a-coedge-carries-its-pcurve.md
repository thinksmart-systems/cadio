# 0037 — A coedge carries its pcurve

Status: accepted (2026-11-25)

## Context

`Coedge::uv` is a `Vec<(f64, f64)>` — the rim **sampled** in the face's own parameter domain. It was the
right datum at the time: a face's side could not be read from the order its rims were built in, and the
lens's mesher needed `(θ, h)` pairs before any surface knew its own extent (ADR 0034). It is a
discretisation of a curve, and everything downstream now depends on it as if it were the curve:

- `tessellate` reads the pairs and, to make them usable, has to unwrap the angle itself, one pair at a
  time, whenever the step across the seam exceeds `π`.
- The pairs carry a step that is a tessellation decision, so two faces sharing one rim can disagree about
  where the rim runs, and the disagreement surfaces as an open edge.
- A trim, a march seed and a `PCurve`-against-3D-curve check have nothing to evaluate: they can only
  interpolate between samples the builder happened to emit.

Every one of those is the same missing thing: **the rim as geometry in the plane it is trimmed in**. The
kernel roadmap's M1 line names it — "first-class `PCurve` definitions … replacing discrete `Coedge::uv`
point lists" — and this ADR writes down the shape before the code, because a field on `Coedge` is a
contract every construction in the workspace has to take a position on (34 sites today, beside 4 readers).

## The decision

**`Coedge` gains `pcurve: Option<PCurve>`: the rim stated as a curve in its face's parameter plane, beside
the 3D curve its edge already states.**

```rust
pub enum PCurve {
    Line2   { from: Point2, to: Point2 },
    Circle2 { centre: Point2, radius: f64, start: f64, span: f64 },
    Ellipse2 { centre: Point2, x_axis: Vector2, major: f64, minor: f64, start: f64, span: f64 },
    Nurbs2(NurbsCurve2),
}
```

- **`Line2` is `from`/`to`, not `origin`/`direction`/`length`.** A pcurve is a *trimmed* run: its ends are
  what a trim, a vertex map and a shared edge all agree on, and a direction-and-length pair is derived data
  that can disagree with them (`CurveDef::line` already falls back to `+x` for a zero-length line — a
  silent answer where a refusal belongs). Two points cannot contradict themselves.
- **No interval field.** Every variant is read over the normalised parameter `t: 0 -> 1`, exactly as
  `CurveDef::point_at` reads its own curves. `Nurbs2` remaps `[0, 1]` onto its knot domain the way
  `CurveDef::Nurbs` already does, so a spline stated on `[2.0, 5.0]` answers `t = 0.5` at knot `3.5`. The
  coedge *is* the trim; a second interval inside the trim would be a way to say the same thing twice, and
  two statements of an extent is exactly what the roadmap is trying to remove.
- **Periodic surfaces store unwrapped coordinates.** The rim of a cylinder that crosses the seam runs from
  `u = 0.75·τ` to `u = 1.25·τ`; nothing wraps it back to `0.0`. A wrapped coordinate makes a span's sign
  ambiguous, and unwrapping is a one-line identity (`u + 2πk`) that the reader can apply when it has a
  reason to. `(θ, h)`, `(u, v)` are the same pair `Face::domain` states (ADR 0034), so the pcurve and the
  box it lives in are written in one coordinate system by construction.
- **Orientation is the coedge's, and it applies to both curves.** `pcurve` always runs in the same
  direction as the edge's curve: `t: 0 -> 1` matches `edge.curve.point_at(t)`. `Coedge::sense == Reversed`
  flips **both** — the 3D curve and the pcurve read `1.0 - t`. One rule, stated in
  `Coedge::pcurve_at`, so no caller can reverse one curve and not the other, which would trim the face in
  one plane and build it in the other.
- **`Option`, not a default curve.** `None` is the honest answer for topology built from 3D curves alone,
  and it is the answer every construction gives today. A face whose rim states no pcurve is refused by any
  operation that needs one, rather than having a line guessed between its vertices.

## `Loop::split` stays, and is not retired by this slice

`Loop::split` — the coedge index at which a band's loop starts running back along its other rim — is
written in exactly one place (`zone.rs:401`) and read in three (`tessellate.rs:1740` reads the turn;
`assemble.rs:412` carries it through; `tests/steinmetz.rs:106` asserts a band states it). It is *not*
geometry: a pcurve says where one rim runs, and no collection of pcurves says "this face is a band whose
two rims are two halves of one loop". A reader would have to infer that from a pcurve crossing the seam —
a guess about topology dressed as a derivation, and the same class of mistake that made a rebuilt face
look like a different face. The pcurve removes the *sampling* from `uv`; it does not make the turn
computable from geometry, so the datum stays where the construction already knows it.

**What would prove this wrong.** If, once every reader takes the pcurve, the turn is derivable from the
loop's pcurves alone and `zone.rs` no longer needs to state it, then `split` is a second statement of the
same fact and is deleted in the same slice that finds the derivation. Measured by: construction sites of
`Loop::split` (one today) and readers that keep working with it set to `None` (zero today — the band
mesher returns `None` when the turn is missing).

`Coedge::uv` is **retired in the same change, not later.** The four readers that took the sample list —
the band mesher (`tessellate`), the sampler that makes its points (`zone`), the patch coverage polygon
(`nurbs`) and the face copier (`assemble`) — take `pcurve` instead, and `uv` is deleted once they do.
Keeping both would be two statements of one rim, and the model roadmaps out exactly that; a datum that
exists and is nobody's source of truth is a datum that will drift. Two readers were checked and found to
have no `uv` use at all: the lens test now asserts a band loop **states a pcurve** where it used to assert
the sample list had two entries.

## What must answer for one, and what may refuse

| Consumer | Position in this slice |
| --- | --- |
| `cadio-model` | **Answer.** The type, its validation, its evaluation and the orientation rule. |
| every producer | **Answer where it can, `None` where it cannot.** `cadio_kernel::pcurve::fill_pcurves` states the rim of every coedge whose image in the face's parameters is a line, an arc, an ellipse or a spline, and leaves `None` where it is not — the quartic where a blend's cylinder meets a corner's sphere is the standing example. A construction that knows the run itself (a sampled crossing) states it directly. |
| `cadio-kernel` readers | **Answer, from `pcurve`.** The four that read `uv` state and read the rim as geometry; `Loop::split` is untouched for the reason below. |
| STEP `PCURVE` | **Not in this slice.** The reader and writer keep ignoring pcurve data (docs/exchange/step-subset.md) until M5, and the capability matrix keeps saying so. |

## Evidence this slice owes

- The pcurve and the edge are the same run in two planes: for each variant, `point_at(0.0)`,
  `point_at(0.5)` and `point_at(1.0)` land on the stated ends and middle to `1e-12`, including a negative
  `span` and a major axis rotated off the parameter axis (`crates/cadio-model/tests/pcurve.rs`).
- The remap is real: a `Nurbs2` on the knot domain `[2.0, 5.0]` answers `t = 0.5` at the knot-domain
  midpoint, so a caller that forwards `t` raw fails the test rather than returning a plausible wrong point.
- The backward compatibility is real: a body written before this field loads with `pcurve: None`, and a
  coedge that states one round-trips through JSON.
- The orientation rule is real: a `Reversed` coedge's `pcurve_at(t)` is its `Forward` value at `1.0 - t`.
- The producers agree with their bodies: every rim of a plate, a cylinder, an elliptical prism, a washer, a
  bored plate and a four-edge fillet is judged as `|edge.curve.point_at(t) - S(pcurve.point_at(t))|` over
  five parameters, and the judge is falsified by moving one pcurve a thousandth
  (`crates/cadio-kernel/tests/pcurve_sync.rs`, `crates/cadio-kernel/tests/elliptical_prism.rs`).
- `ValidationError::Sync3d2d` names a body whose pcurve and 3D curve disagree, on a body that is otherwise
  valid, so the refusal is that check's and not another one's.

## What would prove this wrong

If a first consumer ever needs the pcurve's own knot domain, or a sub-interval of it, then a normalised
`t` is the wrong parameter and a stored `[t0, t1]` was the right shape after all. The way to find out is
the first trim: `intersect` and `assemble` both hand a march a parameter range today. If they cannot
express it as `[0, 1]` of a pcurve, this decision is reopened with that measurement, not with an
argument.

## Consequences

- `Coedge` gains a field and loses one. A construction states `None` where this build cannot describe the
  rim — the quartic where a blend's cylinder meets a corner's sphere is the standing example — and the
  operations that need a pcurve refuse rather than guessing. Serialized bodies still load
  (`#[serde(default)]`).
- `cadio-kernel::pcurve` owns the three questions a rim asks of a surface: a point at a parameter pair, the
  pair a point stands at, and the pcurve that describes a stated 3D curve on a surface. Every producer
  reaches them through `fill_pcurves`, which states what it can and leaves the rest `None`.
- `cadio-model` gains `Vector2` beside `Point2`: a plane's curve states a direction, and a direction is
  not a position.
- `NurbsCurve2` is evaluated by the same rational de Boor routine as `NurbsCurve` rather than by a second
  copy of it, so a plane spline and a space spline cannot drift apart. Its `point_at` lifts the curve into
  `z = 0` for the query; that is a heap allocation per call and is marked as the shortcut it is.
- The next consumer — paired pcurves on a shared rim, then a UV-space trim — arrives without a format or
  a topology change, which is the point of settling the shape first.
