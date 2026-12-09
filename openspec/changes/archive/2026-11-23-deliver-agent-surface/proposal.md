# Proposal

## Why

Cadio's whole claim is that it is agent-native by construction: every persisting action is a typed
command with a schema, a stable identity and a stated refusal. That claim is currently true *inside*
the process and false *outside* it. An agent that is not this process has exactly one door —
`cadio run plan.json`, a file, a wait, and a report — and nothing to look at. Every demonstration so
far has paid for that gap with `grim` screenshots and synthetic pointer clicks, which is both slow and
dishonest: the picture and the click are not the application's own account of itself, and a refusal
looks the same as a mis-aimed click.

The agent-native architecture follows a single principle: a CAD application that makes the
other choice, and records its traps: 3 typed parameter schemas across 414 commands, a default-on
localhost channel with a residual "a token holder can do what the user can", and bridged calls that
skip the parameter checking the in-app path performs. This change takes the mechanism and refuses the
traps.

## What changes

A running Cadio window opens an **agent channel**: a Unix domain socket, same-user only, carrying the
same `Request`/outcome JSON the internal driver already speaks. `cadio mcp` bridges a client's MCP
(stdio, JSON-RPC 2.0) onto that channel, or onto a headless session when no window is running.

Three things follow from that, and they are the point:

- **The tool surface is the registry, mechanically.** `tools/list` *is* `system.commands`; a command
  registered today is an MCP tool today, with the parameter schema it was declared with. There is no
  second vocabulary to drift.
- **The agent gets eyes.** `view.capture` returns the viewport as a PNG image block — rendered by
  the same GPU path a person sees, at a requested size, deterministically. Together with
  `observe.handles` (every control's name and rect) and `system.press` (a control by name), an agent
  can see and operate the interface without owning the pointer.
- **Observation is visible.** Every agent call appears in the window and in a journal: which command,
  what it changed, how long it took, which revision it moved. Presence is the trust mechanism.

## Impact

- New capability spec: `agent-surface`.
- `cadio-app`: a channel module (no windowing dependency), the commands `view.capture`,
  `agent.status`, `agent.stop`, `agent.journal` (and later `agent.listen`/`agent.close`), and a
  presence surface in the status bar and a journal pane.
- `cadio-app`'s binary gains `cadio mcp` and `cadio agent` subcommands beside the existing `cadio run`.
- No core crate changes and no new dependency for the protocol: JSON-RPC 2.0 over stdio and over a
  Unix socket is `serde_json` and `std::os::unix::net`.
- The shell change's task 4.4 ("a loopback channel, off by default, with a token, path allowlist and
  a refusal before any change") is **delivered here**, as a Unix socket rather than a port, and its
  off-by-default posture is kept. That task is ticked in `deliver-gpui-cad-shell` and points back here
  for the code, so the two documents state one fact rather than two versions of it.
