# Cadio Agent Benchmark Harness

- **Offline CI gate (zero live LLM API calls)**: `crates/cadio-app/tests/agent/headless_diagnostics.rs` (`just test-agent`) replays deterministic MCP sessions against `nema17_bracket`, `flanged_coupling`, `enclosure_shell`, and `bolted_flange`, asserting exact closed-form volume, valid topology, `observe.facts`, `observe.lint`, zero-GPU `view.capture`, and MCP turn/byte budgets.
- **Opt-in live-LLM driver (manual / non-CI)**: `scripts/agent-bench/eval_live.py` drives `cadio mcp --headless` with a live LLM provider to measure Pass@1, Pass@3, tool turns, and token cost against the same closed-form verifier. Never invoked by CI.
