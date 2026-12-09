# Tasks

Every slice ends in something a person or a client can do, and each carries the check that fails
without it. No slice adds a tool that is not a command.

## 1. The channel

- [x] 1.1 `cadio-app/src/agent/channel.rs`: a `UnixListener` at `$XDG_RUNTIME_DIR/cadio/agent.sock`
  (mode `0600`, `$XDG_CACHE_HOME/cadio/run` when unset), a per-launch 256-bit token in `agent.token`
  (`0600`), a constant-time compare, one request per line capped at 1 MiB. Verify: no socket exists
  without the flag; a wrong token refuses before any command; a 2 MiB line refuses and closes.
  **Done**: `Channel::open_in` creates `agent.sock` and `agent.token` and sets **0600** on both (the
  test reads the mode back); a wrong token answers `unauthorized` before a handler sees it; a line past
  `MAX_LINE` answers `too_large` and the connection closes. The cap counts the **line**, not the
  buffer: a valid request padded with spaces to `MAX_LINE + 8` and closed with a newline is refused
  too, because JSON allows trailing whitespace and a padded request is a valid one. The channel takes no flag by itself — it
  is opened by whoever serves (`cadio agent serve`, and in S4 the window).
- [x] 1.2 The request is the driver's own: `{"id", "params", "token", "if_revision", "allow_paths"}`
  answered by `{"ok", "result"}` or `{"ok": false, "error"}`. Verify: a call through the channel and
  the same call through `Registry::call` produce the same result JSON.
  **Done**: `Host::call` is that path; `a_headless_host_runs_the_commands_a_window_does` builds a
  20 × 10 × 10 body through the channel's own host and reads `observe.report` **2000.0**, and
  `a_call_leaves_one_journal_entry_with_both_revisions` compares the answer's shape, not a copy of it.
- [x] 1.3 Path scoping: every command whose parameters mention a path resolves inside `allow_paths`.
  A test derives that set from the registry's schemas and compares it with the scoped set, so a new
  file command cannot arrive unscoped. Verify: writing outside the policy refuses, writes no file and
  leaves the revision where it was.
  **Done, and the derivation is what made it right**: a parameter is a path when its **schema** says
  `"format": "path"`, never because its name looks like one. The name rule tried to confine
  `doc.sweep`'s geometric polyline to a folder within the hour. Fourteen commands carry a marked path
  and the reviewed list equals the derived set; a relative path and a call with no `allow_paths` are
  both refused by name, and nothing is written (the test asserts the file is absent and the revision
  unmoved). A **symlink** inside an allowed folder that points outside it is not a way out either: a
  path is resolved where it lands (`realpath` of the deepest existing ancestor), so
  `allowed/escape → outside` refuses and writes nothing, while a plain file in the same folder still
  writes.
- [x] 1.4 The journal: an in-memory ring of the last 50 calls (command, parameter digest, ok/refused
  with kind, elapsed ms, revision before → after), appended by the channel, never by the command.
  Verify: an applied call and a refused call each leave exactly one entry with the right kind.
  **Done**: `agent.journal` reads the ring through the same `UiSnapshot` a window fills, so an agent
  and a person read one record. The test asserts two calls give two entries, the refusal's kind
  `unknown_command` with `revision_before == revision_after`, and the applied call `0 → 1` with a
  16-character parameter digest.
- [x] 1.5 `cadio agent` CLI: `status`, `call <id> <json>`, `journal` — enough to drive the window from
  a shell with no MCP client. Verify: a scripted `doc.create_body` then `observe.report` reads the
  body's volume.
  **Done, measured through the real binary**: `cadio agent serve` prints the socket and the token
  path; `status` reports the same state the command returns; `call doc.create_body` then
  `call observe.report` answers **2000.0** with one body; `journal` lists both calls with their
  digests and revisions; `call doc.save '{"path":"/etc/…"}'` refuses `path_refused` naming the folder
  it was allowed, exits **1**, and the file does not exist.

## 2. The MCP bridge

- [x] 2.1 `cadio mcp` (stdio, JSON-RPC 2.0): `initialize` (protocol version, server name, `tools`
  capability), `tools/list`, `tools/call`, `ping`, and a protocol error for an unknown method. Verify:
  an unknown method answers JSON-RPC error `-32601` and nothing runs.
  **Done**: one JSON-RPC message per line; `initialize` names the protocol, `cadio` and the tools
  capability; `-32601` for an unknown method, `-32602` for a tool that is not a command, `-32700` for a
  line that is not JSON; a notification is never answered (tested: two messages, one answer).
- [x] 2.2 `tools/list` is generated from `system.commands`; `tools/call` is `{"id", "params"}` to the
  channel. Verify: every registry id appears exactly once and round-trips through a call; a registry
  id removed makes the list shorter without a second edit.
  **Done**: the bridge asks the session it is attached to (`system.commands`) and maps `id` → `name`,
  `label` → `title`, `params` → `inputSchema`. Measured against a real bridge: **119 tools**, the
  registry's own count; the test compares the two sets for equality, not for containment — and a
  second test **calls every registry id** through the bridge with `{}` and asserts each answers a
  `result` (a refusal is a value) rather than a protocol error, so "callable" is demonstrated and not
  only "listed".
- [x] 2.3 A refusal answers `isError: true` with the refusal JSON as text; an unknown tool answers a
  protocol error. Verify: a call to `doc.thickness`-style unsupported request returns `isError` with
  the kernel's own sentence, and the revision does not move.
  **Done**: the refusal's JSON is the `structuredContent`, its pretty text is the content block, and
  `isError` is true. Measured: `doc.save` outside the policy → `path_refused`, `observe.document`
  after it still reads revision **0**, and the file does not exist.
- [x] 2.4 Discovery and modes: `cadio mcp` forwards to the running window and says so in one sentence
  when none is listening; `--headless --document <path>` serves a session of its own. Verify: with no
  window and no `--headless`, the bridge exits non-zero naming the socket it looked for.
  **Done**: `Backend::live_in(&dir)` is the testable form of discovery; with nothing listening it
  answers "no Cadio window is listening on `<socket>`: start one with the agent channel open, or run
  `cadio mcp --headless --document <path>`" and `run` exits 2. `--headless --document` opens the file
  through `doc.open` with the document's folder as its policy.
- [x] 2.5 `tools/call` carries the two control keys, and they are not command parameters.
  **Done, and the earlier wording was wrong**: the bridge does **not** pin a revision — it cannot know
  one for a command it has never seen. It takes `if_revision` and `allow_paths` from the call's
  arguments, removes them from the parameters it forwards, and sends them beside them; a stale value
  refuses and applies nothing (S1/S5 tests). A *sequence* that must not straddle an edit is a plan, and
  the plan is where the revision is remembered — 5.2.`

## 3. Eyes

- [x] 3.1 `view.capture { width, height, scale?, background? }` as a command whose pixels come from a
  `capture` hook in the command context — the shell renders one frame with the same `Renderer`, the
  headless mode does the same with no window. The session stays gpui-free: `just ui-layering` passes.
  Verify: a 400×300 capture is a 400×300 PNG; the body's pixels are where the CPU frame says.
  **Done, with the whole signature**: `scale` multiplies both sides (`200 × 150` at `2.0` gives a
  `400 × 300` PNG) and `background` is the caller's ground colour (the corner pixel is `(200, 30, 30,
  255)`). The picture is checked against the CPU frame's own rectangle — the painted bounds and
  `Frame::build`'s face bounds agree within **2 % of the width** on all four edges, with the frame's
  rectangle clipped to the picture. And one thing the first version got wrong: the session's camera in a host no window has
  painted is a default one *inside* a twenty-millimetre body, so every face was behind the eye and the
  first picture was the background with a few anti-aliased lines on it. The capture now frames the
  model when the session states no painted viewport (and only then), and lays the frame on an opaque
  ground because a client has no canvas under it. Measured: 400 × 300 PNG, the body filling **>10 %**
  of the frame, `docs/evidence/agent-capture.png`.
- [x] 3.2 It is read-only: the call does not bump the revision, and the same camera returns the same
  bytes twice. Verify: two captures are byte-identical and the revision is unchanged.
  **Done**: `observe.document` reads the same revision either side of a capture, and two captures from
  the same camera compare equal byte for byte.
- [x] 3.3 MCP delivers it as an image content block (`type: image`, `mimeType: image/png`). Verify: a
  client's `tools/call` for `view.capture` returns a block whose decoded PNG has the requested size.
  **Done, as a rule rather than a list**: a result whose `mime` starts with `image/` and which carries
  `data` becomes an image content block, so a command that answers with a picture reaches a client as
  a picture the day it exists — no per-tool wrapper. Tested: 200 × 150 decodes out of the block.

## 4. Presence

- [x] 4.1 The status surface names the channel: `agent · doc.cut_hole · f1 · 12 ms`, then the
  outcome. Verify: a headless UI test drives a call and reads the status text.
  **Done and measured in the running window**: while a command runs the bar reads
  `agent · <command> · running` (the state is set before the command runs and cleared after, and a test
  asserts both), and with nothing to report it says `agent: closed` rather than saying nothing. When
  there is a call to name, the bar reads
  `agent · <command> · <target> · <ms|kind> · N calls` — the target is taken from the call's own
  `id`/`on`/`target`, so `doc.cut_hole` on `f1` reads `agent · doc.cut_hole · f1 · 12.0 ms · 3 calls`.
  Measured live with five calls: `agent · view.capture · 36.9 ms · 5 calls` (a capture names no
  entity, so it has no target). The **refusal** sentence is asserted from the two fields the surfaces
  draw — `last_outcome` for the status bar and `panel_refusal` for the properties header — so a refusal
  whose wording changes fails (`a_pair_of_curved_bodies_is_built_and_both_readers_see_the_same_body`).
  What no test asserts is the rest of the bar's text: a count or an elapsed time is read from the
  journal, where a number is compared rather than a sentence.
- [x] 4.2 `agent.journal` returns the ring; a journal pane shows the same rows, newest first. Verify:
  both read one entry for one call, with the same revision before → after.
  **Done, pane and verb included**: `ui.toggle_agent` opens a journal pane beside the model that draws
  the same rows `agent.journal` answers with — command, target, verdict, elapsed ms and
  `rev a → b`, newest first, with the channel's state in its header — and `agent.journal` reads that
  ring through the same `UiSnapshot` a window fills. Tests: one entry per call with its kind and both
  revisions; the entity a call names is on the record (`doc.cut_hole · f1`), and a call that names
  none carries no target.
- [x] 4.3 `agent.stop` sets a flag checked between commands; the next call refuses with "stopped: …
  nothing was applied". Verify: stop, then a call, refuses; the document is unchanged.
  **Done**: the stop lives on the session, `AgentCore` consumes it at the boundary, the refusal says
  "stopped before this command started; nothing was applied", the revision does not move, and the next
  call runs — a stop is a boundary, not a lock.
- [x] 4.4 `agent.listen` / `agent.close` open and close the channel inside a session, and
  `agent.status` reports listening, socket path, token path, clients and calls. Verify: closed by
  default; `agent.listen` makes a socket exist; `agent.close` removes it and refuses further calls.
  **Done, with the window as the only thing that can listen, and with its own client count**: the
  listener's counter is the one the window publishes, refreshed on every frame, so `agent.status`
  answers the clients actually attached rather than a number the window never set. The verbs state a
  wish on the session; the window acts on it before its next frame, and a headless host reports the
  truth (not listening) rather than pretending. Measured live: `CADIO_AGENT=1 cadio` opened `agent.sock` and `agent.token`
  both `0600`, and a client created a body, cut a Ø6 hole, read **1717.257 mm³** and captured a picture
  — with no pointer and no keyboard. Since P2 the window host is also tested **in process**:
  `tests/agent_window.rs` takes the frame clock (`set_frame_pump(false)`, because the harness runs a
  requested frame immediately and a window that keeps asking would loop inside one `render_frame`) and
  proves the closed-then-listening-then-closed cycle with a client on its own thread in 0.3 s.

## 5. Ordering

- [x] 5.1 `if_revision` on every mutating request, compared on the window thread immediately before
  applying. Verify: a stale revision refuses with the current one and applies nothing; a person's edit
  landing first is the edit that survives.
  **Done**: an agent body at revision 1, a call written against revision 0 refuses `stale_revision`
  with "nothing was applied", the document keeps the person's one body, and the same call retried
  against revision 1 applies.
- [x] 5.2 `plan::run` remembers the revision it expects, and refuses to straddle a change.
  **Done, and the earlier version was vacuous**: a step is now an `agent::Request` carrying
  `if_revision`, sent through the same `AgentCore` gate the channel uses — the revision is **sent**, not
  compared on the side — and `plan.run` is a command, so a client's multi-step run is one tool whose
  steps are pinned one by one. The first attempt compared the plan's revision with a
  brand-new driver's zero and called it a promise. `plan::run_with` now takes the driver the plan runs
  on and a hook between steps; it remembers the revision each step must find, and a change made between
  two steps refuses the next one with `stale_revision` and "nothing further was applied". Tested with
  exactly that: two steps, a person's edit between them, `failed_at: 1`, and the document holding the
  first step and the person's body — not the straddling one.

## 6. Evidence

- [x] 6.1 An end-to-end record: an MCP client with no pointer automation lists tools, builds a body,
  cuts a hole, captures an image, reads the volume and exports an STL into an allowed folder. Recorded
  in `docs/evidence/agent-surface.md` with the image and the numbers.
  **Done**: `docs/evidence/agent-surface.md` carries the transcript and the numbers, and
  `docs/evidence/agent-live-capture.png` / `agent-capture.png` are the pictures that run produced.
- [x] 6.2 The manual smoke: with the channel closed (the default) nothing listens; with it open, the
  window shows the agent's calls in the status bar and the journal.
  **Done**: a launch with no flag creates **no directory and no socket** and `agent status` answers
  `listening: false`; a launch with `CADIO_AGENT=1` opens both files `0600` and the bar names each call
  (`agent · view.capture · 36.9 ms · 5 calls`).
- [x] 6.3 `just ui-check` gains the channel's tests; `just ui-layering` still passes, so no core crate
  and no session module names a socket.
  **Done**: the channel's tests run in the app suite — `cargo test -p cadio-app` **54 test binaries**
  green; `just ui-tokens`, `just ui-type`, `just ui-layering` clean, so the session still names no
  socket and no graphics API (the capture travels through a function pointer in the snapshot).
