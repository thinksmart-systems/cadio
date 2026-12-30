## Why

A valid solid can violate a dimension. On the 2 mm stock in
[Blend Lab](../../../../docs/product/blend-lab.md), a requested 2.5 mm rollover
produces a 1 mm full round. This may be a useful design choice. An agent
needs to distinguish that choice from satisfying a specified tool radius.

## What changes

Define how to evaluate a proposed blend against an independently stated
intent, starting with an original gearbox housing. Compare native operations,
bounded search and a solver written for the part under identical requirements.
Use external STEP cases to test transfer to unfamiliar geometry.

This proposal leaves existing fillet semantics and saved documents intact.
It does not introduce a plugin runtime, public ABI, automatic execution of
design code, or a release threshold. A host experiment with Rust compiled to
WebAssembly requires a separate sandbox and replay decision before shipping.
