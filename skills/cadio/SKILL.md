---
name: cadio
description: Drive Cadio — an independent CAD kernel and desktop app — as an agent through its command registry, and operate its window without the mouse. Use when asked to model a part in Cadio, cut or join geometry, measure volume or area, capture what the viewport shows, export STL or STEP, or inspect and drive the running Cadio window. Triggers: cadio, model a part, cut a hole, fillet, shell, measure volume, export STL, export STEP, capture the viewport, drive the CAD window.
---

# Driving Cadio

Every action in Cadio is a typed command with a schema, a stable id and a refusal that says why. An
agent reaches those commands over a Unix socket; the tools are the registry itself, and the picture a
capture returns is the renderer's own frame, not a screen grab. Read this once, then work; the numbers
and the exact sequence live in `docs/agent-workflow.md`.

## 1. Attach to a session

Two doors, the same verbs:

- **MCP client** — `cadio mcp` speaks JSON-RPC on stdio and forwards to the running window; with
  `--headless --document <path>` it serves a session of its own. By default, `cadio mcp` exposes
  a compact O(1) progressive-disclosure facade (`cmd_catalog`, `cmd_exec`, `cadio_eval`,
  `cadio_inspect`) backed directly by the authoritative command registry; pass `--raw-tools` to
  enumerate every registered command 1:1 as an individual MCP tool.
- **Shell** — `cadio agent serve` opens a channel for a headless session; `cadio agent call [--if-revision <n>] [--allow <dir>] <id> '<json>'`
  sends one command, `cadio agent status` and `cadio agent journal` read the channel.
- **File-native `aP` (`/mnt/cadio`)** — `cadio agent ap [--document <path>] [--socket <path>] [--allow <dir>]`
  exports the live session as a read/write `aP` FileServer (`/doc/revision`, `/doc/tree.json`,
  `/doc/report.json`, `/view/capture.png`, `/plan/run`, `/ctl`, `/journal`).
- **One-shot evaluator** — `cadio eval` compiles and evaluates a Rust DSL or step batch headlessly
  with atomic exports (`--out`) and JSON diagnostics.

**Done when** `agent.status` answers `listening: true` and `cmd_catalog` (or `tools/list` in
`--raw-tools` mode) answers with the registry's live command catalog. A bridge that cannot find a
window says so in one sentence and exits 2; read the socket path it names rather than starting a
second session.

## 2. Read the surface before planning

In default compact MCP mode, call `cmd_catalog {}` for domain counts, `cmd_catalog {query}` to
search, and `cmd_catalog {ids: [...]}` to fetch exact parameter schemas on demand; execute steps via
`cmd_exec`, fuse build + export + PNG preview in one turn via `cadio_eval`, and check delta
observations + `sync:` artifact staleness via `cadio_inspect`. In `--raw-tools` mode or over the
Unix socket, `tools/list` / `system.commands` enumerates the full registry 1:1. Command ids are the
same authoritative vocabulary — `doc.create_body`, `doc.cut_hole`, `doc.fillet_four`, `doc.shell`,
`observe.report`, `doc.export_stl`, `plan.run`, and the drawing pair `doc.create_drawing_sheet` +
`doc.add_drawing_view`/`doc.add_drawing_annotation` beside `doc.export_drawing_sheet`.

**Done when** every action you intend to take is named by an id you found there. Do not invent an id;
`unknown_command` is a wasted turn.

## 3. Build, then measure

Creating commands answer what they created (`{"id": "f1"}`) — chain on that id. Measure with
`observe.report` (compact `source`, `bodies`, `faces`, `edges`, `vertices`, `volume`, `area`) and
`observe.document` (features, revision). Use `observe.topology {body_id, kind?, offset?, limit?}`
to inspect stable face/edge/vertex IDs and geometry before `doc.fillet`, `doc.chamfer`, `doc.draft`,
or `doc.offset_faces`. Query `observe.capabilities` once when you need the static kernel capability
matrix (`evidence`, `claims`, `refusals`).

**Done when** `observe.report` answers a volume and you can state the closed form it should equal. On a
20 × 10 × 10 plate with a Ø6 hole that is **1717.2567 mm³** (`2000 − 90π`).

## 4. See what you did

- `view.capture {width, height}` → a base64 PNG rendered by the app's own renderer at the size asked
  for; `scale` multiplies both sides, `background` sets the ground colour. Read-only.
- `observe.handles` → every control's name and rectangle; `system.press {name}` presses one by name.
  For live NSH desktop semantic controls (`nsh-agent/0.3`), use `ui.sdk_snapshot` to inspect controls
  and `ui.sdk_act` to invoke typed actions without the mouse.

**Done when** the capture is the size you asked for and you can name the entity or the control you
meant to see. Two captures from one camera are byte-identical, so they are usable as fixtures.

## 5. Export

`doc.export_stl {id, path}` and `doc.export_step {id, path}` write beside the document. The path must be
**absolute** and inside the folders the call allows. In an assembly, omit `id` from `doc.export_step` to write
all placed instances. Use `doc.import_assembly` to read their definitions and placements.

**Done when** the file exists and its volume is the one `observe.report` answered. A file written
somewhere else is not the part you measured.

## 6. Sequence with a revision

A call may carry `if_revision`; a mismatch answers `stale_revision` and applies nothing. For more than
one step, send `plan.run {steps, if_revision}`: each step is sent with the revision the plan expects, so
a step that would straddle a person's edit is refused by the same gate as a single call.

**Done when** every step reports `ok`, or one reports `stale_revision` and nothing after it applied.

## Reference

**A refusal is a value.** `{"ok": false, "error": {"kind": …, "message": …, "remediation"?: …}}`, and the document does
not move. Branch on `kind` (and read optional `remediation` for `targets`, `locate`, `reduce_50`, or `suggested_parameter`):

| `kind` | What it means | What to do next |
| --- | --- | --- |
| `path_refused` | relative, outside `allow_paths`, or escaping it through a symlink | send an absolute path inside a folder you were given |
| `stale_revision` | the document moved since you planned | re-read `observe.document`, then re-send |
| `stopped` | an operator stopped the channel before this command started | nothing was applied; ask before continuing |
| `unsupported` | the kernel cannot do this; its sentence names the limit | read the sentence — it is the kernel's own words |
| `refused` | the command refused the current model or state | read `message` and any `remediation` (`targets`, `locate`, `reduce_50`) |
| `unknown_command` | no such id | read `tools/list` |
| `unknown_parameter` | strict parameter check rejected an undeclared key | fix the key name (see `remediation.suggested_parameter`) |
| `invalid_params` | missing, mistyped, or out-of-range parameter | the answer names it |

**Boundaries.** Paths are absolute and inside `allow_paths`; the shell CLI sends its working directory
and a bridge client sends its own. A file command with no `allow_paths` is refused rather than run
unscoped. The channel is off unless a window was started with `CADIO_AGENT=1` or the operator ran
`agent.listen`.

**Where the numbers live.** `docs/agent-workflow.md` is the worked example that `just agent-demo`
executes verbatim, so its commands and figures cannot drift from the app. `docs/architecture.md`
carries the measured claims about the viewport, the frame and the atlas.
