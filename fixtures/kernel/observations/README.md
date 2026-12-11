# Analytic reference observations

Frozen numeric reference records derived from closed-form analytic geometry
formulas. They are the evidence each kernel capability is compared against by
`crates/cadio-kernel/tests/observations.rs`.

## Rules

- **Numbers only.** Structure counts, curve and surface classifications, volumes,
  areas, tolerances, and refusal reasons.
- **Provenance is mandatory.** An observation without `source.family`,
  `source.version`, and `source.operation` is rejected by the harness so a
  placeholder number cannot be mistaken for evidence.
- **A case is one input and one result**, so a failure names the exact input
  that failed.
- **Tolerances travel with the case** as an absolute and a relative part, because
  a comparison that works at one scale is not a comparison at another.

## Shape

```json
{
  "schema": "cadio.kernel.observation/1",
  "capability": "extrude-rectangle",
  "input": { "profile": "rectangle", "width": 2.0, "height": 3.0, "below": 4.0, "above": 4.0 },
  "reference": {
    "source": {
      "family": "analytic-closed-form",
      "version": "1.0",
      "operation": "Closed rectangular prism extrusion: V = w * d * h, A = 2*(w*d + w*h + d*h)",
      "recorded": "2026-12-09"
    },
    "structure": { "shells": 1, "faces": 6, "edges": 12, "vertices": 8 },
    "numbers": { "volume": 48.0, "area": 92.0 },
    "tolerance": { "absolute": 1e-9, "relative": 1e-12, "unit": "mm" }
  }
}
```

An extrusion runs `below` against the profile normal and `above` along it, so the
extruded length is their sum.
