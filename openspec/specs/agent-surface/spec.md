# agent-surface Specification

## Purpose
Define what an agent *outside* this process may do to a Cadio document and to the window showing it:
the verbs (the registry, unchanged), the eyes (a capture of the viewport), the safety boundary (who may
call, from where, touching which files) and the ordering rule when a person and an agent both edit.

## Requirements

### Requirement: The agent's verbs are the registry

The channel SHALL derive every exposed verb and parameter schema exclusively from the authoritative command registry without a second vocabulary. The Unix socket (`system.commands`) and `cadio mcp --raw-tools` SHALL enumerate every command 1:1; default `cadio mcp` compact mode SHALL expose the same registry through an O(1) progressive-disclosure facade (`cmd_catalog`, `cmd_exec`, `cadio_eval`, `cadio_inspect`).

#### Scenario: A command registered today is a tool today

- **WHEN** the tool list is requested via `system.commands` or `cadio mcp --raw-tools`
- **THEN** every id the command registry reports appears exactly once, with the parameter schema the command declared
- **AND** every listed tool names an id the registry has

#### Scenario: A tool call runs the command a person's click runs

- **WHEN** a tool is called with parameters (directly in raw mode or via `cmd_exec` in compact mode)
- **THEN** the same registry entry runs with those parameters
- **AND** the tool's result is that command's result, field for field

#### Scenario: Compact MCP mode keeps `tools/list` O(1) without losing registry access

- **WHEN** `tools/list` is requested from `cadio mcp` in default compact mode
- **THEN** `tools/list` returns `cmd_catalog`, `cmd_exec`, `cadio_eval`, and `cadio_inspect` within `<= 8,000` serialized JSON bytes
- **AND** calling `cmd_catalog` with any registered command id returns that command's exact parameter and result schema from the registry

### Requirement: A refusal is an outcome, not a protocol error

A command that refuses SHALL answer as a successful call carrying the refusal's own JSON and an error
flag, and SHALL leave the document exactly as it was. Only a request naming no command SHALL be a
protocol error.

#### Scenario: A refused command changes nothing

- **WHEN** a tool is called and the command refuses
- **THEN** the answer carries the refusal's `kind` and its sentence
- **AND** the document's revision is the one it had before the call

#### Scenario: An unknown tool

- **WHEN** a tool is called whose name is not a command
- **THEN** the request fails as a protocol error naming the tool
- **AND** nothing runs

### Requirement: The channel is same-user, opt-in, and says so

The channel SHALL be a Unix domain socket readable and writable only by its user, SHALL require a
per-launch token on every request, SHALL be closed in the default configuration, and SHALL report its
own state.

#### Scenario: Default configuration

- **WHEN** the window is started without the agent flag
- **THEN** no socket exists for it and nothing is listening
- **AND** the status surface says the channel is closed

#### Scenario: A request without the token

- **WHEN** a request arrives without the correct token
- **THEN** it is refused before any command runs
- **AND** the refusal does not disclose whether the socket has other clients

#### Scenario: Two launches

- **WHEN** the window is restarted
- **THEN** the previous token no longer opens the channel

### Requirement: A file path outside the allowed folders is refused before any change

Every command whose parameters name a file SHALL resolve each path inside the request's allowed
folders, and a path outside them SHALL be refused before the command runs.

#### Scenario: Writing outside the policy

- **WHEN** a command that writes a file is called with a path outside the allowed folders
- **THEN** it refuses naming the path and the folders it was allowed
- **AND** no file is written and the document is unchanged

#### Scenario: The scoped set cannot drift

- **WHEN** the set of commands whose parameters mention a path is computed from the registry
- **THEN** it equals the set the channel scopes, so a new file command cannot arrive unscoped

### Requirement: Every call is journaled

The channel SHALL record every call — its command, a digest of its parameters, whether it was applied
or refused, how long it took, and the revision before and after — and SHALL make that record readable
both by a person in the window and by a caller.

#### Scenario: A call leaves a record

- **WHEN** a mutating call is applied
- **THEN** the journal gains one entry naming the command, the revision before and the revision after
- **AND** the same entry is what the journal command returns

#### Scenario: A refusal is in the journal too

- **WHEN** a call is refused
- **THEN** the journal records the refusal's kind and no revision change

### Requirement: The agent has eyes

A capture command SHALL return the viewport as an image produced by the same renderer the window
paints with, at a requested size, without capturing the screen, and SHALL NOT change the document.

#### Scenario: A capture is the model, not the desktop

- **WHEN** a capture is requested at a stated size
- **THEN** the image has exactly that size
- **AND** every other window, the compositor and the pointer are absent from it
- **AND** the document's revision is unchanged

#### Scenario: The same inputs give the same bytes

- **WHEN** the same camera, mode and size are captured twice
- **THEN** the two images are identical

### Requirement: A person's edit wins, and the stale caller is told

A mutating call MAY state the revision it was planned against; if the document has moved on, the call
SHALL refuse applying nothing and name the current revision.

#### Scenario: A person edits first

- **WHEN** a call states a revision and the document has since changed
- **THEN** it refuses with the current revision
- **AND** nothing it asked for is applied
- **AND** the person's edit is the one that survives

#### Scenario: A current call is applied

- **WHEN** a call states the current revision
- **THEN** it is applied as any other command is, one undo step

### Requirement: An agent's call is visible while it happens

A call arriving on the channel SHALL be shown in the window while it runs and named in its outcome,
and a stop SHALL refuse the next step with nothing applied.

#### Scenario: Watching the agent work

- **WHEN** a call is running
- **THEN** the status surface names the command and its target
- **AND** after it, the journal entry appears without a refresh

#### Scenario: Stop between steps

- **WHEN** a stop is requested and the next command has not started
- **THEN** it refuses with a sentence stating that nothing was applied
- **AND** the document is where it was

### Requirement: The window and a headless session are the same surface

The tools, their schemas and the refusal sentences SHALL be identical whether the channel drives a
running window or a session with no window.

#### Scenario: The same call, two modes

- **WHEN** the same tool is called in the window and headless
- **THEN** both answer with the same result shape and the same refusals
- **AND** a capture works in both, with no window in the second

### Requirement: Single-turn fused evaluation (`cadio_eval`) is atomic and path-scoped

`cadio_eval` SHALL evaluate a Rust DSL source or typed step batch and execute any requested `out[]` exports or captures within one transactional turn, validating every `out[]` path against `allow_paths` before mutating the document and returning `.png` captures inline as MCP image blocks.

#### Scenario: Fused build, export, and inline PNG preview succeed in one turn

- **WHEN** `cadio_eval` is called with valid geometry steps and `out: ["<allowed>/part.step", "<allowed>/preview.png"]`
- **THEN** the document advances once, both files are written inside `allow_paths`, and the tool response includes a compact delta summary plus an inline `image/png` block

#### Scenario: Out-of-scope output path refuses before any mutation

- **WHEN** `cadio_eval` is called with valid geometry steps and an `out[]` path outside `allow_paths`
- **THEN** it refuses with `path_refused`, writes no files, and leaves the document revision unchanged

### Requirement: Compact inspection reports delta-first observations and `sync:` staleness

`cadio_inspect` SHALL return delta-first summaries that collapse unchanged healthy bodies on multi-body edits and SHALL report `sync:` staleness markers whenever the document revision exceeds the revision of a previously exported or captured artifact in the session.

#### Scenario: Editing a body after export flags the prior artifact as stale

- **WHEN** a session exports `part.step` at revision `r` and subsequently mutates the document to revision `r + 1`
- **THEN** `cadio_inspect` reports `sync:` staleness naming `part.step` and both revisions
- **AND** re-exporting `part.step` at revision `r + 1` clears that staleness marker

### Requirement: Cadio exports its live session as an aP FileServer at `/mnt/cadio`

Cadio SHALL expose an `aP` v1 wire-compatible `FileServer` over a same-user Unix domain socket (`cadio.ap.sock`, mode `0600` in a `0700` private directory) with the fixed tree `/doc/{revision,tree.json,report.json}`, `/view/capture.png`, `/plan/run`, `/ctl`, and `/journal`. All read-only observation files and all directories SHALL reject write opens at dial time with `ErrorCode::NoAccess`, and `create` and `remove` SHALL return `ErrorCode::Unsupported`.

#### Scenario: Walking and reading the `/mnt/cadio` tree

- **WHEN** an `aP` client walks from `Fid::ROOT` and reads `/`, `/doc`, `/view`, and `/plan`
- **THEN** `/` lists `ctl`, `doc`, `journal`, `plan`, and `view` in deterministic sorted order
- **AND** `/doc` lists `report.json`, `revision`, and `tree.json`
- **AND** `/view` lists `capture.png` and `/plan` lists `run`

#### Scenario: Read-only files reject writes structurally at open time

- **WHEN** an `aP` client attempts `open` with `Write`, `WriteExclusive`, or `ReadWrite` on `/doc/revision`, `/doc/tree.json`, `/doc/report.json`, `/view/capture.png`, `/journal`, or any directory
- **THEN** the server returns `ErrorCode::NoAccess`
- **AND** the document revision and state remain unchanged

#### Scenario: Observations do not mutate the document or pollute the journal

- **WHEN** an `aP` client reads `/doc/revision`, `/doc/tree.json`, `/doc/report.json`, and `/journal`
- **THEN** `/doc/revision` returns the decimal revision string, `/doc/tree.json` returns the `observe.document` payload, and `/doc/report.json` returns the `observe.report` Model Report
- **AND** the document revision does not advance and no journal entry is recorded for those reads

### Requirement: Control (`/ctl`) and plan (`/plan/run`) preserve optimistic concurrency, path confinement, and rollback

Writing a JSON command request to `/ctl` or a JSON plan to `/plan/run` SHALL dispatch through Cadio's `AgentCore` and `Registry::call`, preserving `if_revision` optimistic concurrency ("a person's edit wins"), `allow_paths` confinement with no unscoped default, transactional `plan.run` rollback on step failure, and refusal-as-outcome JSON responses. Malformed JSON payloads SHALL fail with `ErrorCode::BadRequest`.

#### Scenario: A single command through `/ctl` advances revision and journals the call

- **WHEN** an `aP` client opens `/ctl` with `ReadWrite`, writes `{"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5},"if_revision":0}`, and reads the response
- **THEN** the response JSON has `"ok": true` and names the created body id
- **AND** `/doc/revision` advances from `0` to `1`
- **AND** `/journal` contains a corresponding chronological JSONL entry with `revision_before: 0` and `revision_after: 1`

#### Scenario: Stale `if_revision` refuses without mutating the document

- **WHEN** the document is at revision `1` and an `aP` client writes a mutating command to `/ctl` or a plan to `/plan/run` with `"if_revision": 0`
- **THEN** the response JSON reports `"ok": false` with refusal kind `"stale_revision"` naming the current revision
- **AND** the document remains at revision `1` with no partial mutation applied

#### Scenario: A failing plan step rolls back earlier steps

- **WHEN** an `aP` client writes a two-step plan to `/plan/run` where step 0 creates a body and step 1 refuses
- **THEN** the response JSON reports `"ok": false` and `"rolled_back": true`
- **AND** the document contains no body from step 0

#### Scenario: File commands without `allow_paths` are refused

- **WHEN** an `aP` client writes `{"id":"doc.save","params":{"path":"/etc/cadio-ap-escape.cadio"}}` to `/ctl` without `allow_paths`
- **THEN** the response JSON reports `"ok": false` with refusal kind `"path_refused"`
- **AND** no file is written and the document revision is unchanged

#### Scenario: Malformed JSON is rejected as `BadRequest`

- **WHEN** an `aP` client writes invalid JSON to `/ctl` or `/plan/run`
- **THEN** the server returns `ErrorCode::BadRequest`
- **AND** the document revision is unchanged

### Requirement: Viewport capture (`/view/capture.png`) serves deterministic rendered PNG bytes

Reading `/view/capture.png` SHALL render the current session through Cadio's deterministic `view.capture` renderer without capturing the desktop screen and without advancing the document revision, returning raw PNG bytes (starting with the 8-byte PNG signature) when a rendering adapter is available or `ErrorCode::Unsupported` when no adapter can render.

#### Scenario: Reading `/view/capture.png` returns a valid PNG without mutating revision

- **WHEN** a document contains a body and an `aP` client opens and reads `/view/capture.png` on a host with a rendering adapter
- **THEN** the returned bytes begin with the PNG magic header `\x89PNG\r\n\x1a\n`
- **AND** the document revision is unchanged

### Requirement: Phase 2 in-app Alan attach uses a thin `⌘K` command bar without heavy Alan dependencies

When Phase 2 is implemented after `alan-app-sdk` lands, Cadio's desktop shell SHALL expose a lightweight `⌘K` floating command bar backed by `alan-app-sdk` spawning a lifecycle-bound `alan host serve` child process mounting `cadio.ap.sock` at `/mnt/cadio:rw`, and SHALL NOT link `alan-kernel`, `alan-agent-engine`, `alan-llm`, `alan-os-host`, or `alan-service-manager` into any Cadio crate.

#### Scenario: Phase 2 dependency boundary remains thin

- **WHEN** Phase 2 integrates `alan-app-sdk` into `cadio-app`
- **THEN** core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) remain free of Alan and windowing dependencies
- **AND** `cadio-app` links only `alan-app-sdk` (never `alan-kernel`, `alan-agent-engine`, `alan-llm`, `alan-os-host`, or `alan-service-manager`)

### Requirement: Explicit prompt-free desktop attach

The desktop SHALL allow users to opt into an Alan mount of the initial document with `CADIO_ALAN=1`. Startup SHALL submit no model request. Default startup SHALL remain lazy.

#### Scenario: Read and edit the launch document

- **WHEN** the user explicitly requests the mount and selects a face in the native window
- **THEN** Alan reads the same selection and document revision through the shared command registry
- **AND** an edit against a superseded revision is refused without changing the document

#### Scenario: Change the document

- **WHEN** another tab becomes active or the original document is replaced
- **THEN** the launch attachment cannot read the new document
- **AND** returning to the unmodified original tab restores access

#### Scenario: Default startup

- **WHEN** no launch attachment or prompt is requested
- **THEN** the desktop does not start an Alan host

### Requirement: Agents and the shell discover, apply, edit, and suppress custom features

`cadio-app` SHALL expose typed commands to list registered custom feature schemas (`doc.list_custom_features`), apply a custom feature (`doc.apply_custom_feature`), edit its parameters to regenerate its member records (`doc.edit_custom_feature`), and toggle suppression for the whole custom feature (`doc.set_custom_feature_suppressed`).

#### Scenario: Editing a custom feature regenerates its geometry in place
- **WHEN** a caller applies a custom feature and then invokes `doc.edit_custom_feature` with updated parameters
- **THEN** the instance keeps its identity, its lowered member records are replaced with the newly generated records, and the solid volume reflects the new parameters

#### Scenario: Suppressing a custom feature suppresses all of its member records
- **WHEN** a caller invokes `doc.set_custom_feature_suppressed` with `suppressed: true`
- **THEN** the custom feature instance is marked suppressed and all of its member records are suppressed together

### Requirement: Proposed agent patches render as a 3D Ghost Preview before acceptance

Whenever an agent submits a proposed `Patch` (`docs/adr/0029`) targeting the active document, the desktop shell SHALL evaluate the candidate in an isolated shadow session and render a 3D Ghost Preview directly in the viewport distinguishing added volume from removed volume alongside explicit `Accept`, `Reject`, and `Refine` controls. The live document SHALL NOT be mutated until the user clicks `Accept`, and clicking `Reject` SHALL discard the preview with zero impact on revision or undo history.

#### Scenario: Accepting a Ghost Preview applies the patch atomically in one undo step

- **WHEN** an agent proposes a patch that adds a boss and cuts a bore on a bracket, the user inspects the translucent green/red Ghost Preview in the viewport, and clicks `Accept`
- **THEN** the live document advances by one revision, records one atomic undo step, and clears the Ghost Preview overlay

#### Scenario: Rejecting a Ghost Preview leaves the live document untouched

- **WHEN** an agent proposes a patch and the user clicks `Reject` on the Ghost Preview bar
- **THEN** the Ghost Preview overlay is removed and the live document's geometry, revision, and undo stack remain byte-for-byte identical to before the proposal

#### Scenario: Refused patch surfaces a structured diagnostic without mutating state

- **WHEN** an agent proposes a patch whose shadow evaluation hits a kernel refusal
- **THEN** the shell displays the structured `RefusalCard` with remediation instead of a broken preview and leaves the live document untouched

### Requirement: Cross-platform local IPC transport provides safe-Rust Windows loopback parity without relaxing security boundaries

`crates/cadio-app/src/agent/transport.rs` SHALL abstract local IPC for `agent` and `shell_nsh` in pure safe Rust (zero `unsafe`). Unix SHALL preserve `0600` Unix sockets and `0700` dir checks; Windows SHALL bind `127.0.0.1` ephemeral loopback TCP, refuse symlink/reparse paths, enforce per-session bearer-token auth on every request, and preserve line-length and path-confinement rules.

#### Scenario: Windows local IPC authenticates valid loopback requests and rejects unauthorized or non-loopback endpoints

- **WHEN** `Channel::open_in` starts on Windows, writes the private loopback endpoint descriptor and fresh bearer token, and receives (a) an authenticated `observe.design` request, (b) an unauthenticated or wrong-token request, and (c) a client connect attempt against a non-loopback endpoint string (such as `0.0.0.0:12345` or `192.168.1.5:12345`)
- **THEN** (a) succeeds with identical JSON-line framing to Unix, (b) is rejected before any command handler executes, and (c) is refused immediately by `LocalStream::connect` without opening a network socket

#### Scenario: Unix local IPC security guarantees remain unchanged after transport abstraction

- **WHEN** `just test-agent` runs on Linux and macOS after refactoring `channel.rs`, `ap_server.rs`, `shell_nsh/agent.rs`, and `shell_nsh/alan_bar.rs` onto `agent/transport.rs`
- **THEN** all existing Unix socket `0600` / `0700` permission checks, `uid` checks, symlink-escape rejections, concurrent client wakeups, and `aP FileServer` wire tests pass with zero regressions
