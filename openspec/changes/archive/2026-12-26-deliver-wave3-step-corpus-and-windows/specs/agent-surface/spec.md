## ADDED Requirements

### Requirement: Cross-platform local IPC transport provides safe-Rust Windows loopback parity without relaxing security boundaries

`crates/cadio-app/src/agent/transport.rs` SHALL abstract local IPC for `agent` and `shell_nsh` in pure safe Rust (zero `unsafe`). Unix SHALL preserve `0600` Unix sockets and `0700` dir checks; Windows SHALL bind `127.0.0.1` ephemeral loopback TCP, refuse symlink/reparse paths, enforce per-session bearer-token auth on every request, and preserve line-length and path-confinement rules.

#### Scenario: Windows local IPC authenticates valid loopback requests and rejects unauthorized or non-loopback endpoints

- **WHEN** `Channel::open_in` starts on Windows, writes the private loopback endpoint descriptor and fresh bearer token, and receives (a) an authenticated `observe.design` request, (b) an unauthenticated or wrong-token request, and (c) a client connect attempt against a non-loopback endpoint string (such as `0.0.0.0:12345` or `192.168.1.5:12345`)
- **THEN** (a) succeeds with identical JSON-line framing to Unix, (b) is rejected before any command handler executes, and (c) is refused immediately by `LocalStream::connect` without opening a network socket

#### Scenario: Unix local IPC security guarantees remain unchanged after transport abstraction

- **WHEN** `just test-agent` runs on Linux and macOS after refactoring `channel.rs`, `ap_server.rs`, `shell_nsh/agent.rs`, and `shell_nsh/alan_bar.rs` onto `agent/transport.rs`
- **THEN** all existing Unix socket `0600` / `0700` permission checks, `uid` checks, symlink-escape rejections, concurrent client wakeups, and `aP FileServer` wire tests pass with zero regressions
