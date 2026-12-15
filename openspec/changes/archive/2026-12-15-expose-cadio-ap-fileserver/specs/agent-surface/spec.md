## ADDED Requirements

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
