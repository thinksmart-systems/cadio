# The agent reaches the registry over a socket, and gets eyes

Cadio has said since its first ADR that it is agent-native by construction: every persisting action is a
typed command with a schema, a stable identity and a stated refusal. All of that was true inside the
process and false outside it. The only door for another process was `cadio run plan.json`: write a
file, wait, read a report, and guess what the model looks like from numbers. Every demonstration paid
for that with a screen grabber and synthetic pointer clicks — which is also why a person could not tell
a refusal from a mis-aimed click.

This records how the local agent socket opens and how it enforces clean
boundaries between observation and mutation.

## Decision

**One surface: the registry.** The agent's tools *are* the commands. The tool list is generated from
`system.commands` — id, label, description, parameter schema — and a tool call is
`{"id": …, "params": …}` into the same `Registry::call` the ribbon, the palette, the keys, the text
form and the tests use. No hand-written wrappers, no curated subset, no bridge-side validation. Two
tests hold it: every registry id is a tool, and every tool is a registry id.

**A refusal is an outcome, not an error.** A command that refuses answers with its own JSON and an
error flag; only a request naming no command is a protocol error. This is the same distinction the
window makes between "this control refuses" and "there is no such control".

**A Unix socket, not a port.** `$XDG_RUNTIME_DIR/cadio/agent.sock`, mode `0600`, one request per line,
a per-launch 256-bit token in a `0600` file, constant-time compare. The reference binds localhost and
keeps only the token as its boundary, and says the price out loud: "a client holding the token can do
what the user can". A socket has no port to scan and no cross-user path at all; the token stays
because "same UID" is not "this client", and because a restart must invalidate every client.

**A bridge, because clients launch servers.** `cadio mcp` speaks JSON-RPC to the client over stdio and
forwards to the window's socket; `--headless --document` serves a session of its own with the same
tools. The window is never the MCP server: it is the thing being driven, and an MCP client must not
silently drive an invisible document while believing it drives the one a person is watching.

**Eyes are a command.** `view.capture` returns the viewport as a PNG rendered by the same `Renderer`
the window paints with — not a screen capture, so no compositor, no other window and no pointer can be
in the picture, and the same camera and size give the same bytes. The pixels arrive through a `capture`
hook in the command context, exactly as `handles` already do, so the session stays gpui-free.

**Off by default, and visible when on.** The channel opens with a flag or with `agent.listen` inside
the session, `agent.status` states whether it is listening, and every call lands in a journal (command,
parameter digest, applied or refused, elapsed ms, revision before → after) that both the window and the
journal command read. Observation is the default; we keep full
observability while declining a default-open network port.

**The person's edit wins, and the stale caller is told.** A mutating call may carry `if_revision`,
compared on the window thread immediately before applying. A mismatch refuses with the current
revision and applies nothing. Auto re-planning is not here: a stale step is named, not silently
reinterpreted.

## Consequences

`cadio mcp` makes an external client productive with no bespoke integration, and the capture makes a
demonstration legible without a screen grabber. The shell change's unstarted task 4.4 — a loopback
channel, off by default, token, path allowlist, refusal before any change — is delivered as this
socket, and P5 (an agent loop whose refusals degrade to stated alternatives) now has the transport it
needs.

The costs are real. A socket is one more thing to secure, so path scoping is per request and the set of
file-touching commands is pinned by a test rather than by memory. A long kernel operation still runs on
the window thread, so a heavy boolean freezes the picture for its duration; the journal says how long,
and fixing it is evaluation off the UI thread (the shell change's 3.7 and 5.7), not something this
decision implies. And a hundred-odd tools is a large list for a client's context; filtering belongs in the
transport, not in a smaller surface.

## Residual risk, stated plainly

A client holding the token can do what the user can **inside the allowed folders**. A command that
takes a path and is not in the scoped set is a hole, which is why the scoped set is derived and tested
rather than listed in prose. Nothing here defends against a hostile process already running as this
user; that process does not need our socket.

## What would prove this wrong

If a client cannot use the surface without per-command prompt engineering — because the tools are too
many, or the descriptions do not say what is refused — then "the registry is the tool list" is a claim
about our schemas and not about agents, and the answer would be an authored, smaller surface with its
own maintenance cost. The end-to-end record (an MCP client that builds, cuts, sees, measures and
exports with no pointer automation) is what decides it.
