## ADDED Requirements

### Requirement: Core modeling crates compile cleanly to `wasm32-unknown-unknown`

`cadio-model`, `cadio-kernel`, and `cadio-design` SHALL compile cleanly for `--target wasm32-unknown-unknown` without windowing, GPU, or mandatory host-OS filesystem dependencies, enabling deterministic browser-side evaluation and interactive parameter-slider previews while preserving the native desktop shell as the primary workstation.

#### Scenario: Core crates pass offline wasm32 check

- **WHEN** `cargo check --target wasm32-unknown-unknown -p cadio-model -p cadio-kernel -p cadio-design --no-default-features` is executed
- **THEN** compilation succeeds with zero errors and zero `unsafe` blocks
