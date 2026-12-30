# Cadio Blend Lab

Can a designer keep the shape they want by changing the solver for one part?
The experiment starts with two analytical sections and now extends to the full
parametric gearbox housing, frozen tolerances and budget, family-level unseen
holdouts, three comparative strategies, external STEP transfer, and an out-of-product
Rust vs. WebAssembly solver comparison. See the
[archived proposal](../../openspec/changes/archive/2026-12-31-evaluate-blend-intent/proposal.md),
[evaluation requirements](../../openspec/changes/archive/2026-12-31-evaluate-blend-intent/specs/cad-kernel/spec.md),
[completed tasks](../../openspec/changes/archive/2026-12-31-evaluate-blend-intent/tasks.md),
[frozen manifest](../../fixtures/kernel/blend-lab-manifest.json), and
[Gearbox Blend Lab evidence report](../evidence/gearbox-blend-lab.md).

## What the experiment tells us

**A solid can pass validation and still miss the dimension the designer
asked for.** Try rounding one top corner of a bar that is 2 mm wide.

- At R1.99 the quarter circle leaves 0.01 mm of flat top. The returned
  cylinder has a radius of 1.99 mm.
- At R2.00 the flat runs out. With rollover enabled, the kernel switches to
  a curve tangent to the top and both sides. The two sides are 2 mm apart,
  so the circle between them has a diameter of 2 mm. Its radius is 1 mm.
  The sampled sections agree with that prediction.

Both bodies pass solid validation and have closed meshes. If the drawing
requires R2.00, the second result fails that requirement. If the designer
permits the top to disappear and the radius to change, it may be a useful
candidate. Report the adjustment and check the remaining constraints before
acceptance. The current scorer tests the strict radius requirement.

The second section asks whether two rounds fit between ribs. Each can have
the requested radius even when their contact points cross. Together these
cases explain why Cadio needs separate checks for body validity, dimensions
and the relationships between features. They establish no ranking of solvers
and leave the full housing untested.

## Why the distinction matters

In [Nick Kallen's experiment](https://x.com/nk/status/2132542324978966948)
([interactive housing](https://www.plasticity.xyz/experiments/gearbox.html)),
the author reports 4/92 circular fillets versus 92/92 blended solids. The new
solver could move contacts and change width. Parasolid still assembled and
checked the B-Rep. A smooth field can also silently add material to a rib or
move the underside of a flange. A valid solid, a pleasing transition and a
machining requirement answer three different questions.

On eight NIST models at nine sizes the author improved from 18/72 to 63/72
after working on the same set. The scripted comparison gave 60/72. On 369
unequal-radius cases the respective build rates were 88% and 99%. These
self-reported results motivate separate contracts and unseen families.
They establish neither a NIST fillet standard nor a Cadio performance target.

## Reproduce the baseline and full Blend Lab suite

Run `just kernel-eval` from the repository root with dependencies cached.
By default, the [Rust example](../../crates/cadio-kernel/examples/blend_lab.rs)
runs the frozen `blend-lab-v2` suite (32 cases × 3 strategies = 96 evaluations
across `dev` and `unseen` families) and pipes observations to the
[independent scorer](../../scripts/kernel_eval.py) checked against
[blend-lab-manifest.json](../../fixtures/kernel/blend-lab-manifest.json).
Pass `--v1` to reproduce the original 31-attempt section sweep. To inspect or
rescore observations separately, use a temporary directory.

```sh
out=$(mktemp -d)
cargo run --offline --locked --profile ci -p cadio-kernel --example blend_lab > "$out/observations-v2.jsonl"
python3 scripts/kernel_eval.py < "$out/observations-v2.jsonl" > "$out/report-v2.json"

# Legacy 31-attempt section sweep (blend-sections-v1)
cargo run --offline --locked --profile ci -p cadio-kernel --example blend_lab -- --v1 > "$out/observations-v1.jsonl"
python3 scripts/kernel_eval.py < "$out/observations-v1.jsonl" > "$out/report-v1.json"
```

For full comparative tables, external unseen STEP recipes
([fixtures/kernel/blend-lab-external](../../fixtures/kernel/blend-lab-external/README.md)),
failure breakdown, and the out-of-product native Rust vs. `wasm32-unknown-unknown`
solver benchmark ([tools/blend-solver-lab](../../tools/blend-solver-lab/)), see
[docs/evidence/gearbox-blend-lab.md](../evidence/gearbox-blend-lab.md).

The JSON report groups results by section, strategy and control type.
`met` means all listed checks hold for this section. `mismatch` has a measured
contradiction, even if another value is unknown. `unmeasured` means evidence
is incomplete, including agreement at sampled points alone. `refused` records
an explicit unsupported operation. Selection errors and other construction
errors are `failed`. An incomplete stream emits `missing` rows and exits
nonzero. Duplicate or unexpected keys invalidate the run. A zero process exit
indicates a complete run, including any geometric failures.

Only the two-rib cases with `2r > 6` form the negative cohort. A refusal there
is consistent with the geometric bound. Check its reason before calling it
justified. A successful build there contradicts the independent-quarter
construction. The rollover comparison always asks whether the nominal radius
survived. These checks do not certify global contact, continuity or replay.
Keep raw observations with the build revision and platform for comparison.

Observations on kernel `a7f0189c` (macOS arm64, Rust 1.99.1, mm) give two
useful regression targets. These observations describe that revision only.

| Stock | Request | Observed result | Independent question |
| --- | --- | --- | --- |
| 2 mm wide bar | R1.99 then R2.00, rollover enabled | Section radius jumps from 1.99 to 1.00. All ten solids validate and mesh closed. | Does the delivered section keep the requested radius? |
| Gearbox flange with 6 mm between rib walls | Both roots at R2.99, R3.00, R3.01 | Signed land goes from +0.02 to 0 to −0.02. The simultaneous result still validates at R3.01. Both sequential orders refuse it. | Do the two contacts still occur in wall order? |

The [rollover path](../../crates/cadio-kernel/src/blend/overflow.rs) can replace
the top face with a three-face solution whose radius follows from the supports.
Read analytic cylinder radii directly. On this NURBS ribbon sample five
longitudinal stations and three circumcircles per station. A discrepancy
falsifies a strict radius claim. Agreement at the samples cannot certify the
whole surface. The radius comparison uses 0.000001 mm.

The independently drawn rib section has a 24 × 4 base, two 4 × 8 ribs and
10 mm depth. Label each cylinder by the wall it contacts, then subtract the
left floor contact's x from the right one's. Two independent tangent quarters
need a land of `6 − 2r`. While this is nonnegative the expected volume in mm³
is `10 × (24 × 4 + 2 × 4 × 8 + 2r² × (1 − π/4))` within 0.00001 mm³.
Beyond contact this formula no longer applies. A refusal can be correct.
Reversing the contacts does not resolve the collision.

On the original build, 12 of the 21 attempts satisfy the volume and contact
checks, three reverse the contacts and six refuse. Those checks cannot detect
a zero-width face at contact. With the shared-boundary fix, all three orders
meet the 12 feasible requests and refuse all nine over-limit requests.
At R3 the strips share one edge and the floor between them disappears.
The exported solid has 15 faces and volume 1638.62833059 mm³. Reproduce the
save, reopen and STEP check with
`cargo test -p cadio-app --test modeling opposing_rib_fillets`.
Of the ten rollovers, six still miss the nominal radius. Keep these two
denominators separate.

## Build the gearbox in stages

1. Extend the section into an original housing with a bolt boss, bore,
   mounting flange and crossing ribs. Freeze reference sections and selectors.
   Vary rib pitch, wall thickness and boss distance on both sides of contact.
   Track the disappearing flat, the rib flowing onto a convex boss and the
   transition crossing the flange edge. Protect the bore and mounting plane.
2. Freeze two briefs. A strict fillet specifies the rolling ball, support faces
   and tolerance. A design blend specifies target width, allowed contact
   intervals, minimum wall and seam continuity. Both protect interfaces.
   Report adjusted widths and displacement. Let a person judge highlight
   flow with sections and zebra stripes after the hard checks.
3. Compare a fixed operation sequence, bounded search over equivalent orders
   and a solver written for the housing. The current [multi-ribbon path](../../crates/cadio-kernel/src/blend/variable.rs)
   groups by shared vertices. Try grouping by overlapping trim regions, even
   across disjoint edges. Solve each interacting patch network together and
   remove a consumed face only when the brief permits it.
4. Give each strategy the same budget. Keep the attempts and time separately
   from the winning recipe. Break ties deterministically. Rebuild the selected
   result without search, compare geometry, identities and downstream
   references across every declared configuration, then review a patch.

## What counts as evidence

Pre-register the input hashes, family split, selector, operation, tolerance,
oracle, budget and kernel revision. Record platform, build profile and seed.
Report construction, topology, self-intersection, edge and pcurve agreement,
contact, normal and curvature residuals, protected-face deviation, wall
thickness, replay and export separately. Include extrema and sampling coverage.
Probe either side of topology changes. Preserve minimal failing cases.

For each contract report **all hard checks met / scheduled cases** and a
breakdown of refused, mismatched, unmeasured, timed out and crashed cases.
Count a search once per case. Report false acceptance and justified refusal
against known negative controls separately. Group by part family before
aggregating so a dense sweep on one part cannot dominate the result.

Start with analytical sections, then the housing, then [NIST STEP controls](../../fixtures/exchange/README.md#nist-geometry-controls).
Keep all revisions and parameter variants of one geometry in the same split.
A held-out family used for tuning becomes development data. For fillet trials
publish the sharp stock reconstruction, reviewed edge mapping, dimensions
and expected properties. Keep exchange failures visible upstream. Imported
geometry alone does not establish the original feature history.

## When to test a field

Keep the precise B-Rep authoritative for topology, contact and seams, mating
faces, tolerances, entity references and STEP. If the Rust solver leaves an
unresolved junction away from those interfaces, try a local voxel or signed
distance field under the same brief and budget. This is a proposed experiment.
[PicoGK's discussion of voxel size](https://picogk.org/coding-for-engineers/8-first-steps-in-picogk.html)
motivates a resolution check before trying the full housing.

Start with the 6 mm gap. For R2.99, R3.00 and R3.01 the expected signed land
is +0.02, 0 and −0.02 mm respectively. Refine the grid and shift its origin
by half a cell. Record pitch, origin, domain bounds and error introduced by
each conversion. Can the method distinguish a remaining flat, first contact
and infeasible independent rounds? If the error interval spans zero, leave
the sign unmeasured and use the analytical check to decide contact.

For the housing, measure changes to wall thickness and protected surfaces
after conversion back to B-Rep. Reject a proposal that cannot be verified
and replayed. Pursue field support only if it meets more briefs than the
native approach under the same limits. A mesh alone cannot certify a precise
interface.

## A solver that belongs to the design

First write the algorithm as Rust beside a single design. Compare the same
algorithm compiled to Wasm in a separate host experiment. A useful first
guest would propose contact curves and spline patches for the two ribs.
Pass a versioned, bounded description of local geometry, entity references,
units, tolerances and allowed movement. Batch inputs and outputs. Compare
marshalling cost, numerical deviation and total solve time with native Rust.

The guest proposes geometry. Cadio owns identity, trimming, sewing, validation,
rule evaluation and review. Reject stale references, nonfinite values,
oversized answers, invalid joins and edits outside the permitted region.
Test traps, memory and execution limits, denied ambient I/O and reproducibility
across supported hosts. Opening a document must never execute a guest.
[Wasmtime's isolation model](https://docs.wasmtime.dev/security.html) is one
candidate to evaluate. No runtime or ABI has been selected.

Record source and module digests, toolchain, interface version and parameters.
For the first experiment accept only proposals expressible as existing typed
records that replay without the plugin. Keep novel patches in the lab until
their representation and replay have a reviewed contract. Promote a solver
into the kernel only when a general geometric rule survives new families.
