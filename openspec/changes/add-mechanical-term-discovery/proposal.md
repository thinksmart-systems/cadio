## Why

A person can describe a recess for a screw head without knowing its name.
Even an agent that knows the name can miss the custom feature behind a generic
command, or choose a flat shoulder where the design requires a cone.

## What Changes

The long-term goal is to move from a description to a usable feature and from
selected geometry back to an explanation. This pilot covers holes, slots,
bosses and fillets in English and Simplified Chinese.

- Share an offline term index between Focus and a registered read-only query.
  Surface ambiguous choices before offering a modeling action.
- Provide isolated, editable 3D examples with highlighted geometry. Explain
  existing selections only where recognition supplies evidence.
- Add a separate Agent-Bench pilot for retrieval, clarification and measured
  results. Keep the frozen 30-task benchmark and release scoring intact.

## Capabilities

### New Capabilities

- `mechanical-term-discovery` covers deterministic lookup, live feature
  references, disambiguation and evidence for reverse lookup.

### Modified Capabilities

- `agent-surface` adds a registry observation and compact catalog discovery.
- `cad-desktop-shell` adds term suggestions and example inspection in Focus.
- `headless-agent-diagnostics` defines independent scoring for the pilot.

## Impact

[ADR 0042](../../../docs/adr/0042-mechanical-terms-guide-feature-discovery.md) governs the design.
Implementation touches the application session, palette, MCP catalog adapter,
Cadio-owned examples and evaluation fixtures. The pilot adds no new modeling
verbs, persisted fields, kernel operations, external datasets or runtime
dependencies. A public gallery and broader language coverage remain future work.
