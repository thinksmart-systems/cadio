# Driving Cadio as an agent

This is the worked example the `skills/cadio` skill points at. Every command below was run against a
real channel on this machine; the numbers are what it answered. The block marked `demo:begin` is
executed verbatim by `just agent-demo`, so a command that stops working here fails the gate rather
than quietly rotting.

## What you are talking to

A running window, or a session of the bridge's own. Either way the verbs are the same registry, and
`tools/list` is that registry — **296 tools**, each with the parameter schema it was declared with. A
refusal comes back as a value with its `kind` and the sentence a person would read, and the document
does not move.

Two boundaries you must work inside:

- **Paths are absolute and inside `allow_paths`.** The CLI sends the directory it was started in; a
  bridge client sends its own. A relative path is refused with a sentence saying why, and so is a path
  that lands outside — including through a symlink.
- **A file command with no `allow_paths` is refused**, not run unscoped. There is no unscoped default.

## The example: a 20 × 10 × 10 plate with a Ø6 hole

```text
demo:begin
cadio agent call doc.create_body '{"width":20,"height":10,"below":5,"above":5}'
cadio agent call doc.cut_hole '{"id":"f1","radius":3}'
cadio agent call observe.report '{}'
cadio agent call view.capture '{"width":320,"height":240}'
cadio agent call doc.export_stl '{"id":"f1","path":"ABSOLUTE_PATH/part.stl"}'
cadio agent call plan.run '{"steps":[{"id":"observe.document","params":{}}],"if_revision":2}'
cadio agent call doc.save '{"path":"/etc/cadio-demo-escape.cadio"}'
cadio agent call agent.journal '{}'

demo:end
```

What each step answers, and what it means:

| Step | Answer | What to check |
| --- | --- | --- |
| `doc.create_body` | `{"ok": true, "result": {"id": "f1", …}}` | the id is `f1`; every creating command answers what it created |
| `doc.cut_hole` | `{"ok": true}` | the hole is through the body: 7 faces, 15 edges |
| `observe.report` | `"volume": 1717.2567…` | the closed form: `2000 − 90π` |
| `view.capture` | `{"data": "iVBOR…", "mime": "image/png", "width": 320, "height": 240}` | a base64 PNG of exactly the size asked for |
| `doc.export_stl` | `{"ok": true, "path": "…/part.stl"}` | the file exists and is not empty |
| `plan.run` | `{"ok": true, "rolled_back": false, "steps": [{"ok": true, …}]}` | a sequence whose steps are pinned to revisions; on failure, the runner undoes only frames above the rollback floor. Intervening human edits become that floor. `rolled_back: true` means at least one frame was undone, not that the original document was restored |
| `doc.save` to `/etc/…` | `{"ok": false, "error": {"kind": "path_refused", …}}`, exit **1** | nothing was written; the document did not move |
| `agent.journal` | entries with `command`, `digest`, `target`, `ok`, `elapsed_ms`, `revision_before`, `revision_after` | one entry per call before it, newest first — the journal cannot contain the read that asks for it |

## Ordering: a person's edit wins

A call may state the revision it was planned against:

```json
{"id": "doc.create_body", "params": {"width": 40}, "if_revision": 3}
```

If the document has moved on, the answer is `stale_revision` with the current revision and nothing is
applied. For a sequence, do not send calls one after another — send one `plan.run`:

```json
{"steps": [{"id": "doc.create_body", "params": {"width": 10}},
           {"id": "observe.document", "params": {}}], "if_revision": 0}
```

Each step is sent with the revision the plan expects, so a step that would straddle someone's edit is
refused by the same gate a single call goes through.

## The refusal vocabulary

A client does not need to parse sentences; it needs to branch on `kind` (and read optional `remediation` for `targets`, `locate`, `reduce_50`, or `suggested_parameter`):

| `kind` | Means | What to do |
| --- | --- | --- |
| `path_refused` | the path is relative, outside `allow_paths`, or escapes it | send an absolute path inside a folder you were given |
| `stale_revision` | the document moved since you planned | re-read `observe.document`, then retry |
| `stopped` | an operator stopped the channel before this command started | nothing was applied; ask before continuing |
| `unsupported` | the kernel cannot do this and says so in its own words | read the sentence: it names the limit |
| `refused` | the command refused the current model or state | read `message` and any `remediation` (`targets`, `locate`, `reduce_50`) |
| `unknown_command` | there is no such command | read `tools/list`; do not guess |
| `unknown_parameter` | strict parameter check rejected an undeclared key | fix the key name (see `remediation.suggested_parameter`) |
| `invalid_params` | a parameter is missing, mistyped, or out of range | the answer names the parameter |

## Seeing what you did

`view.capture` is the renderer's own frame, not a screen capture: the same camera and size give the
same bytes, and no other window or pointer can be in the picture. `observe.handles` gives every
control's name and rectangle; `system.press {name}` presses one by name, which is how a client operates
the interface without owning the mouse.

An authenticated window request that saves to the document’s existing path or undoes a project source edit must include that directory in its `allow_paths`. A parameter-free undo can still write files. In-memory document undo needs no file scope.

## Placing an imported assembly again

Call `doc.import_subassembly` with the source path and the placement of the complete set. The result lists the distinct leaf feature IDs in `definitions` and the placed feature IDs in `occurrences`. The `subassembly.id` field identifies the source for provenance.

To place the whole set a second time, call `doc.import_subassembly` with the same path and the new placement. To place one part separately, pass its ID from `definitions` to `doc.occurrence`.
