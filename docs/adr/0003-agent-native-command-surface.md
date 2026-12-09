# Agent-native command surface

## Status

Proposed. Applies to the first command Cadio ever registers, and to every
command after it.

## Context

Cadio wants to be operable by agents as a first-class consumer, not by a
bolted-on API: one command registry behind multiple transports, observation
verbs separated from mutation verbs, stable entity identity, batch transactions
with rollback, a visible agent cursor, and a token-and-path-scoped local
channel.

Its one instructive failure: typed parameter contracts were added as an
*optional* field on the command record, and after the project's whole life 3 of
414 commands have one. Retrofitting a schema onto a command that was written
without one never competes with feature work.

The temptation to defer this is strong, because the UI tracer could ship without
it. The cost of deferring is a rewrite of every command signature, every dialog,
and every caller, plus a permanently second-rate agent experience.

## Decision

### 1. Schema is part of the declaration

Every command declares typed parameters and a typed result. The registry derives
its JSON Schema from those types, so there is one source of truth and no
hand-maintained schema.

```rust
pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    pub placement: Placement,
    pub shortcut: Option<&'static str>,
    pub params: fn() -> Schema,     // derived from the Params type at registration
    pub result: fn() -> Schema,
    pub enabled: fn(&Session) -> bool,
    pub run: fn(&mut Session, Value) -> Result<Value, CommandError>,
}
```

A test enumerates the registry and fails if any command's schema is missing,
empty, or not a closed object. Unknown parameter keys are rejected with a
"did you mean" suggestion in strict mode, and reported in warn mode.

Alternative rejected: typed `run` with a `serde` façade added later. It looks
cleaner in Rust, but quickly leads to an incomplete façade where most commands
never gain serializable schemas.

### 2. Two verb classes: `doc.*` mutates, `observe.*` cannot

```
doc.create / doc.extrude / doc.delete        -> mutates, undoable, transactional
observe.document / observe.ui / observe.handles -> read-only
system.describe / system.commands            -> registry introspection
```

`observe.*` is proven read-only by test: the harness snapshots document
revision, undo depth and dirty state around every observation verb and fails if
any changed.

### 3. Identity is a contract

Every command that creates something returns what it created, with stable ids
that are never reused (undo may roll numbering back with the document). Ids
accepted as parameters are the same ids returned. This lets a plan chain calls
without an intervening query, and lets a plan survive edits.

### 4. Every control has a name

Each interactive control publishes a stable handle (`toolbar:doc.extrude`,
`panel:height`, `timeline:feature:3`, `palette:item:view.fit`). `observe.handles`
returns their names, rectangles, and — for a control that does something — the
command it runs and the parameters it sends. `system.press(name)` therefore
presses the control exactly as a click would, including a control whose click
carries a value, such as a timeline chip that rolls the model back to a
particular feature.

A named control without a command is furniture, and pressing it is refused by
name with the reason. There is no third state: a control either runs a command
or is not drivable, so a caller never gets a silent nothing.

Alternative rejected: pixel coordinates or screenshot-and-vision as the driving
interface. Both are brittle, both are slow, and both make an agent's action
unreviewable in a transcript.

### 5. Presence is the trust mechanism

While an agent drives, the application shows it: which command is running, on
what, and a Stop control that answers `stopped` with "nothing was applied".
Bulk operations are refused while a visible cursor is acting, because a visible
cursor and an invisible batch cannot both be honest.

Presence also means the human can take over: the human's edit wins, the agent's
command is re-evaluated against the edited document and lands after it or fails
with an explicit reason, never in the middle of it.

### 6. One transaction vocabulary

A single command is one undo step. A batch is one transaction with rollback and
a precise failure index. Progress and cancellation are properties of the
transaction, not of the transport, so a script, a human and an agent get the
same guarantees.

### 7. Transport is an adapter, not an architecture

The core exposes a request/response driver over the registry. Transports are
thin adapters: a stdio/JSON-lines CLI, a localhost JSON-lines channel with a
per-launch token, and later an MCP server. No transport may add capability that
the registry does not have.

The localhost channel ships **off by default** until the token file, the
per-request path allowlist, and the request size bound are all implemented and
tested. When enabled it listens on loopback only, and every request is scoped
to an explicit set of allowed folders or is refused.

Alternative rejected: MCP first. MCP is a protocol adapter; writing it before
the verbs are introspectable bakes the protocol's shape into the product.

### 8. Replayable session log

Every accepted command is appended to a session log with its parameters and the
ids it created. The log reproduces the document. It is the bug report, the
regression test, and the agent transcript, in one format.

## Consequences

- Command declarations are longer than they would be otherwise. This is the
  price of the entire agent story, and it is paid once per command instead of
  per command forever.
- Dialogs cannot own their own state; they must be views over a pending command
  with parameters that the same schema describes. That is already the shell
  design (preview + commit), so the two decisions reinforce each other.
- The UI must publish handles, which means the widget layer needs a handle
  concept from the first component. `gpui-kit` does not have one; Cadio adds a
  small `NodeId`-style attribute and a registry that is populated during paint.
- Read-only observation requires the session to expose a cheap revision counter
  and a stable snapshot, which the rebuild generation counter already provides.
- Agent operations appear in the same undo stack as human operations, so the
  human can undo the agent. That is the correct default and it constrains the
  command design: nothing an agent does may be un-undoable.
- Off-thread execution and cancellation must exist from the first command; a
  synchronous kernel cannot host a responsive agent session later.

## Open questions

- Whether the in-application assistant panel (a chat that acts) belongs to this
  tracer or to a follow-up. Leaning follow-up: the verbs and presence are the
  foundation, the panel is a product surface.
- How much of the path allowlist can be shared between the localhost channel and
  a future MCP server before it needs its own crate.
- Whether `observe.handles` should return only the current frame's handles or a
  stable catalogue. Returning the current frame keeps the answer honest about
  what is clickable right now.
