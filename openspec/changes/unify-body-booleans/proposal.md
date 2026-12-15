## Why

A pair of placed solids could yield different face boundaries, provenance and downstream edits depending on whether a tolerance was written, even when no geometry moved. A design rebuild and an interactive command selected different algorithms.

## What Changes

Evaluate validated body Boolean commands through one cellular operation with the resolved bodies in record order. Preserve the resulting topology journal. Remove the separate prism reconstruction and the caller-side planar dispatch. Keep 2D profile operations and the admission checks for machining commands.

## Impact

- Affected specs: document-program
- Affected code: cadio-model operand order, cadio-kernel fusion, cadio-design rebuild and cadio-app evaluation
