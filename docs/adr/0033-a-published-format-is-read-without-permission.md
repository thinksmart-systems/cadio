# 0033 — A published format is read directly from its specification

## Context

**STEP is a published standard** (ISO 10303, Part 21 for its exchange text). The
format is public; reading and writing it is implementing an open interchange
standard directly against its documented schema.

## Decision

1. **Implement published standards directly.** STEP, STL, OBJ, 3MF, DXF, SVG,
   and PDF support are written directly against their published specifications
   with zero proprietary SDK dependencies.
2. **Gate repository fixtures by provenance.** Any third-party sample file
   committed under `fixtures/` must have compatible licensing recorded in its
   `README.md` (`docs/provenance.md`). Self-authored and self-authored synthetic
   fixtures belong to the repository.
3. **Verify against semantic invariants.** Readers and writers are verified
   against geometric validity, volume/topology conservation, and explicit typed
   refusals for unsupported entity subsets.

## Consequences

- `cadio-exchange` implements AP203/AP214/AP242 STEP and mesh/drawing exchange
  directly in pure Rust, verified by repository-owned fixtures and independent
  synthetic corpus tests.
