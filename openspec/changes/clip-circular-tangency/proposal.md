## Why

A ring touching a plate along a circle can have a narrow exposed contact
beside a cutout. With the operands reversed the same union can fail during
imprinting or succeed with a zero-thickness connection. Sampling the middle
of an arc can miss both ends of that arc.

## What Changes

- Express supported analytic circular tangencies in the public surface relation
  and bounded surface intersection results.
- Clip the contact against both domains and the trims of retained faces.
- Use the same test for exposed circular pinches in pairwise and many-body operations.

## Impact

The cad-kernel spec and ADR 0039 describe the supported domain. Exhaustive Rust
matches on `SurfaceRelation` and `SsiOutcome` need a `TangentCircle` arm.
The change leaves document storage and command formats unchanged.
