# Design

## The shape, in one paragraph

A command is a value: an id, a typed parameter object, a typed result, a refusal sentence. Everything
in Cadio already goes through one registry of those (`Registry::call`), which is what makes the ribbon,
the palette, the key map, the text form, `plan::run` and the tests agree. This change adds nothing to
that list except two more callers — a **socket** inside the window and an **MCP bridge** outside it —
and the one capability the list was missing: a command that returns pixels.

```text
 MCP client (Claude, Codex, an editor, a script)
        │  stdio, JSON-RPC 2.0, MCP methods
 ┌──────▼──────────┐        ┌──────────────────────────────┐
 │  cadio mcp      │───────▶│ agent channel (Unix socket)  │
 │  bridge         │  same  │  in the running window       │
 └─────────────────┘ Request└──────────────┬───────────────┘
        │ no window, --headless              │ Registry::call
        ▼                                    ▼
 ┌─────────────────┐              ┌───────────────────────┐
 │ session of its  │              │ the session a person  │
 │ own, no window  │              │ is looking at         │
 └─────────────────┘              └───────────────────────┘
```

## Why a Unix socket, and not a localhost port

A localhost TCP port with a per-launch token That works, and it has a
cost that is easy to state: a listening TCP port is reachable by every process on the machine and by
anything that can forward a port, so the token becomes the whole boundary, and the residual risk is
"a token holder can do what the user can".

A Unix domain socket in `$XDG_RUNTIME_DIR/cadio/` with mode `0600` is enforced by the kernel's socket
permissions and by the filesystem's; there is no port to scan, no address to forward, and no
cross-user path at all. We keep a per-launch 256-bit token on top (constant-time compare), because
"same UID" is not the same claim as "this client", and because it gives a clean way to invalidate
every client by restarting the window. The cost is that a client on another machine cannot connect —
which we do not want, and which this document states as a deliberate exclusion rather than an
oversight.

`$XDG_RUNTIME_DIR` is per-login-session and wiped at logout, which is the correct lifetime for a
channel into a window that is also per-session. Falls back to `$XDG_CACHE_HOME/cadio/run` when unset
(tests), never to `/tmp`.

## Two processes, because MCP clients launch servers

An MCP client starts a server itself and speaks to it over stdio. So the window cannot be the MCP
server; it is the thing being driven. The bridge is a small program with no state of its own:

- `cadio mcp` — finds the running window's socket and forwards. If none is listening, it says so in
  one sentence and exits non-zero; it does not silently start a headless session, because a client
  that thinks it is driving the window a person is watching must not be driving an invisible document.
- `cadio mcp --headless --document <path>` — owns a `Session` of its own, builds it from the document,
  and serves the same tools. This is the CI and batch mode: no window, no GPU, no pointer.
- `--socket <path>` and `CADIO_AGENT_SOCKET` override discovery (tests, and two windows at once).

## The tool surface is the registry, mechanically

`tools/list` is generated from `system.commands`, one entry per record:

| MCP field | Source |
| --- | --- |
| `name` | the command id (`doc.cut_hole`) |
| `title` | the command's label |
| `description` | the command's description, which already says what it refuses |
| `inputSchema` | the command's parameter JSON Schema, which `schemars` already derives |

`tools/call {name, arguments}` becomes `{"id": name, "params": arguments}` and goes to the same
`Registry::call` the ribbon uses; the command's `result` is the tool's structured content, returned as
`{"content": [{"type": "text", "text": <json>}]}` with `structuredContent` alongside for clients that
read it.

Three consequences worth stating as rules, because they are what keeps this from rotting into a second
vocabulary:

1. **No hand-written tool wrapper, ever.** If a tool needs different arguments from its command, the
   command's parameters are wrong, and the fix is in the command.
2. **A refusal is a successful call with `isError: true`.** MCP distinguishes protocol errors from
   tool failures; a refusal is not a protocol error, and its JSON (`kind`, `message`) is exactly what
   the panel would show a person. `unknown tool` *is* a protocol error, because no command exists.
3. **Every registry id is a tool, and every tool is a registry id** — a test compares both directions,
   so a command added to the ribbon cannot be invisible to agents and a tool cannot describe a command
   that does not exist.

A hundred-odd tools is a lot for a client's context. That is a property of the surface, not of the transport, and
the answer is not to hide commands: `observe.handles` and the group tags let a client narrow, and the
documented workflow (see `skills/` later) is "read `system.commands` once, then act". A future
`tools/list?group=Document` filter is a transport convenience, not a new surface.

## Eyes: `view.capture`

The one capability the command surface was missing. It is a command — `view.capture { width, height,
scale, background }` — returning an image, and it is the reason an agent no longer needs a screen
grabber.

- **Live window**: the shell renders one frame at the requested size through the same `Renderer` the
  paint pass uses, reads the target back, and encodes PNG. It does not capture the screen: no
  compositor, no window manager, no other window can be in the picture, and the image is exactly what
  the model projects to.
- **Headless**: the same renderer with no window, so a CI run has the same eyes as a demo.
- **Deterministic**: the camera, the mode and the size are the inputs; the same inputs give the same
  bytes, which makes a capture usable as a fixture.
- **Delivered as an image block** (`{"type": "image", "mimeType": "image/png", "data": <base64>}`), so
  a client sees it without a file.

The session stays gpui-free: the pixels come from a `capture` hook the shell puts in the command
context, exactly as `handles` already do. `just ui-layering` must keep passing.

`view.capture` is **read-only**: it does not bump the revision, and a test asserts it.

## Presence: an agent call is visible while it happens

The core principle for an agent-operable CAD surface: observation is the default.

- **The status bar names the channel.** `agent · doc.cut_hole · f1 · 12 ms` while a call runs, then
  the outcome (ok/refused) for a few seconds. A person watching the window sees the model move and
  knows why.
- **A journal pane** (last 50 calls): id, a hash of the parameters, ok/refused with the refusal kind,
  elapsed ms, revision before → after. `agent.journal` returns the same list, so the agent can read
  what the human can.
- **Stop**: `agent.stop` sets a flag; the next command boundary refuses with
  `"stopped: …; nothing was applied"` and the journal records it. Off-thread cancellation is not
  claimed: today an evaluation that is already inside the kernel finishes (see "What this does not
  do").
- **`agent.status`** returns listening state, socket path, token path, client count, call count, and
  whether the channel is on. Every one of those is a fact a person can check.

## Ordering: the person's edit wins, and says so

The core control-protocol rule, written as a Cadio spec scenario rather than a comment:

- A mutating call **may** carry `if_revision`. The channel compares it on the window thread,
  immediately before applying, not when the request was parsed.
- If it does not match, the call refuses with `stale_revision` and the current revision, applying
  **nothing**. The client re-reads (`observe.document`) and decides.
- A call without `if_revision` is a call that accepts the document as it is — the honest default for
  interactive use, and the dangerous one for a plan, which is why `plan::run` (and therefore the
  bridge's multi-step path) always sends it.
- Auto re-planning is **not** in this change. A stale step is refused and named; re-planning needs a
  stated alternative to be meaningful, and that is the P5 change.

## Least privilege, stated with its residual risk

- Socket `0600` under `$XDG_RUNTIME_DIR`; token file `0600`, 256 bits from the OS, regenerated per
  launch; constant-time comparison; the token is required on every request.
- One request is one line, capped at 1 MiB (no batch yet; a capture response is not capped by this —
  it is our own encoding, and its size is `width × height × 4` before PNG).
- **`allow_paths`**: every command that touches a file (`doc.save`, `doc.open`, `doc.recover`,
  `doc.compare`, `doc.patch`? no — that takes text, `doc.export_stl`, `doc.export_step`,
  `doc.import_step`, `design.open`, `design.open_source`) must resolve each path inside the allowed
  directories, or the call is refused **before** anything is applied. The bridge sends its policy on
  every call; the default policy is the open document's folder plus the export folder, never "no
  paths".
- The residual risk, stated once and repeated in the ADR: a client holding the token can do what the
  user can *within* the allowed folders, and a command that takes a path and is not in the list above
  is a hole. A test enumerates the commands whose parameters mention a path and compares that list
  with the scoped set, so adding one without scoping fails.
- Off by default: the window opens the channel only with `--agent` (or `CADIO_AGENT=1`), and
  `agent.listen`/`agent.close` let a person turn it on and off inside the session, with the status
  bar naming the state. The shell change's task 4.4 asked for exactly this posture; we keep it, and
  record that "on" is one visible action rather than a hidden flag.

## What this does not do, and why

- **No dialogs, no pixel coordinates in the surface.** A tool that needs a dialog is a command that
  was not designed; a tool that needs a pixel is `observe.handles` + `system.press` by name. Handles
  carry rects so a *human* and a *test* can point, never an agent.
- **No HTTP/SSE transport.** stdio is what clients speak; a socket bridge covers the rest. Revisit
  when a client needs to be remote, which today we explicitly do not support.
- **No cancellation inside a running kernel operation.** A long boolean freezes the window for its
  duration in v1; the journal records the elapsed time so it is visible, and the fix (evaluation off
  the UI thread, with a generation counter) is the shell change's 3.7/5.7 — not smuggled in here.
- **No model proxying, no keys, no chat.** The agent is the client's business; Cadio supplies the
  verbs, the eyes and the audit trail.
- **No second parameter validation path.** The bridge sends parameters; the registry validates them
  with `ParamCheck::Advisory` and the refusal comes back with "did you mean"; there is no bridge-side
  schema check to disagree with the app's.

## Slices and their gates

| Slice | What lands | Gate that fails without it |
| --- | --- | --- |
| **S1 Channel** | Unix socket + token + one-line framing + `Request`/outcome + `allow_paths` + journal, in `cadio-app`; `cadio agent` CLI to talk to it by hand | A wrong token, a path outside the allowlist, an unknown command and an oversized line each refuse before anything changes; a refused call leaves the revision where it was |
| **S2 MCP bridge** | `cadio mcp` (stdio JSON-RPC: `initialize`, `tools/list`, `tools/call`, refusal ⇒ `isError`), live and headless modes | Every registry id appears in `tools/list` and round-trips; a refusal returns `isError: true` with its JSON; a client that cannot find a window is told so |
| **S3 Eyes** | `view.capture` in both modes + the MCP image block | A capture at 400×300 is a PNG of 400×300 whose body pixels are in the same place the CPU frame says; the call does not move the revision |
| **S4 Presence** | Status bar channel line, journal pane, `agent.journal`, `agent.stop`, `agent.listen`/`agent.close` | The journal records a call with its revision before → after; a stop between steps refuses with "nothing was applied"; the channel is closed in the default configuration |
| **S5 Ordering** | `if_revision` preconditions; human-wins tests; `plan::run` sending it | A call whose revision is stale refuses with `stale_revision` and applies nothing; a person's edit landing first is the edit that survives |

## Alternatives considered

- **A port with a token** (localhost TCP shape): rejected for the residual risk above; a socket costs
  nothing and closes it.
- **MCP directly on the socket** (skip the bridge): MCP over a Unix socket is not a transport clients
  support; the bridge is 300 lines and keeps the choice reversible.
- **A `plan`-file-only surface** (today's door): rejected because it has no observation, which is half
  of what an agent needs and all of what a person watching needs.
- **A hand-written tool list curated for agents**: rejected; curating a separate tool subset
  creates immediate drift from the command registry.
- **Letting the bridge own the validation**: rejected; two validation paths inevitably diverge.
