# Agent surface — the evidence, slice by slice

Each slice names what was run and what the numbers were. A claim without a run does not go here.

## S1 — The channel

Run: `cargo test -p cadio-app --test agent_channel` (**16 tests**), then the CLI against a real
`cadio agent serve`.

| What | Measured |
| --- | --- |
| File modes | `agent.sock` and `agent.token` both read back **0600** |
| A wrong token | `unauthorized`, and the call after it with the launch's token applies (`revision 0 → 1`) |
| A path outside the policy | `doc.save {path: /etc/…}` answers `path_refused` naming the allowed folder, writes **no file**, leaves the revision at **0**; the same call inside the folder writes the file |
| A relative path | refused with a sentence that says the channel takes absolute paths, because its working directory is not the caller's |
| A call with no `allow_paths` | refused, naming `allow_paths`: there is no unscoped default |
| An unknown command | `unknown_command` **as a value**, revision unchanged |
| An oversized line | 1 MiB + 8 bytes answers `too_large` and closes |
| The journal | two calls, two entries: the applied one `revision_before 0 → revision_after 1` with a 16-character digest; the refused one with its kind and no revision change |
| The scoped set | **14** commands carry a schema-marked path, and they equal the reviewed list; `doc.sweep` is correctly absent because its `path` is a polyline |
| A symlink out of the folder | `allowed/escape → outside`, `doc.save {path: allowed/escape/escaped.cadio}` → `path_refused`, **no file** in `outside`, revision **0**; `allowed/kept.cadio` still writes. The path is resolved where it lands (`realpath` of the deepest existing ancestor), not lexically |
| A line over the cap that ends | a valid request padded with spaces to `MAX_LINE + 8` and closed with `\n` → `too_large`. The cap counts the line, not the buffer; JSON allows trailing whitespace, so a padded request is a valid one |
| A headless host | a 20 × 10 × 10 body through the channel reads **2000.0 mm³** from `observe.report` |

CLI transcript (real binary, `CADIO_AGENT_DIR` in a scratch folder):

```text
$ cadio agent serve
listening on …/agent.sock (token …/agent.token)
$ cadio agent call doc.create_body '{"width":20,"height":10,"below":5,"above":5}'
{ "ok": true, "result": { "id": "f1", … "faces": 6, … } }
$ cadio agent call observe.report '{}'      → volume 2000.0, bodies 1
$ cadio agent call doc.save '{"path":"/etc/cadio-escape.cadio"}'
{ "ok": false, "error": { "kind": "path_refused", "message": "`/etc/cadio-escape.cadio` is outside
  the folders this call allowed (…/cadio); nothing was written" } }      exit 1, no file created
```

What the slice did **not** do: there is no window-hosted channel yet (S4 drains the queue on the
window's thread), no MCP bridge (S2), and no capture (S3).

## S2 — The MCP bridge

Run: `cargo test -p cadio-app --test agent_mcp` (**10 tests**), then a real bridge against a real
`cadio agent serve`.

| What | Measured |
| --- | --- |
| `initialize` | `serverInfo {"name": "cadio", "version": "0.1.0"}`, a protocol version, the tools capability |
| `tools/list` | **119 tools** in the real bridge at the time of that run — the registry's own count, which grew to **123** once the presence verbs and the pane toggle landed. The *set* is what a test compares, so a missing or invented tool fails; the *count* a document states is
asserted against the registry on every `just agent-demo`, which is how these figures stay true |
| `tools/call` → `doc.create_body` | `isError false`, volume **2000.0**, `id f1` |
| `tools/call` → `observe.report` | volume **2000.0**, one body |
| `tools/call` → `doc.save` at `/etc/…` | `isError true`, `structuredContent.kind` **path_refused**, `observe.document` still at revision **0**, no file |
| An unknown tool | JSON-RPC **-32602**, naming the tool |
| An unknown method | JSON-RPC **-32601** |
| A notification | two messages in, **one** answer out |
| Every id answers | all **125** registry ids called through the bridge with `{}`: each answers a `result` (a refusal is a value), and **none** is a protocol error |
| The kernel's own words | `doc.shell {wall: 6.0}` on a 20 × 10 × 10 body → `isError`, text "the wall is thicker than the body …", written by `cadio-kernel/src/shell.rs`, not paraphrased by the bridge |
| No window, no `--headless` | the sentence names the socket it looked for and exits **2** |

Transcript (real binary, live channel):

```text
$ cadio agent serve &          # listening on …/agent.sock
$ printf '{"jsonrpc":"2.0","id":1,"method":"initialize",…}\n{"id":2,"method":"tools/list"}\n' | cadio mcp
{"result":{"serverInfo":{"name":"cadio","version":"0.1.0"},…}}      → 119 tools
```

What the slice did **not** do: no image content yet (S3 gives `view.capture`), no window-hosted channel
and no presence (S4), and the multi-step revision policy for `plan::run` is S5.

## S3 — Eyes

Run: `cargo test -p cadio-app --test capture` (**6 tests**), then a real capture through the CLI.

| What | Measured |
| --- | --- |
| Size | `view.capture {width: 400, height: 300}` → a PNG that decodes at **400 × 300**, `mime image/png` |
| The model, not the desk | the body fills **>10 %** of the frame — the test counts pixels that differ from the ground, so a picture of the background with grid lines on it fails |
| Read-only | `observe.document` reads the same revision either side; two captures of the same camera are **byte-identical** |
| An MCP client | `tools/call view.capture` returns an **image** content block, decoded at 200 × 150 |
| `scale` | `{width: 200, height: 150, scale: 2.0}` → a PNG decoding at **400 × 300** |
| `background` | `{background: [200, 30, 30]}` → the corner pixel is `(200, 30, 30, 255)`: opaque, the caller's colour |
| Where the body is | the painted bounds of the picture and the face bounds of `Frame::build` agree within **2 % of the width** on all four edges (the frame's rectangle clipped to the picture, since a picture cannot show what falls outside it) |
| The picture | `docs/evidence/agent-capture.png` — **480 × 360**, a 20 × 10 × 10 box with a Ø6 hole, rendered by the same `Renderer` the window paints with |

The first version of this slice produced a picture of the background: a host with no window has a
default camera *inside* the body, so every face sat behind the eye. The capture now frames the model
when the session states no painted viewport — and only then, so a windowed capture is exactly what the
viewport shows.

## S4 — Presence, and the window as the host

Run: `cargo test -p cadio-app --test agent_presence` (**5 tests**) and the lib's own test for the in-progress
state, then a **live window** driven entirely over the socket.

| What | Measured |
| --- | --- |
| A stop | `agent.stop`, then `doc.create_body` → refused `stopped`, "nothing was applied", revision **0**; the call after it runs, so a stop is a boundary and not a lock |
| The journal | the stopped call is an entry with its kind and `revision_before == revision_after` |
| Default | a fresh session reports `listening: false`, no socket, **0** calls |
| `agent.listen` in a headless session | records the wish and answers the truth (not listening): only a window has a socket |
| The live window | `CADIO_AGENT=1 cadio` created `agent.sock` and `agent.token`, both **0600**; `cadio agent status` reached in and reported `listening: true` |
| Driving it | `doc.create_body` → `doc.cut_hole {r 3}` → `observe.report` **1717.2567 mm³** (2000 − 90π) → `view.capture` 320 × 240 — **no pointer, no keyboard** |
| The bar | `agent · view.capture · 36.9 ms · 5 calls`; with a call that names an entity, `agent · doc.cut_hole · f1 · 26.7 ms · 2 calls`; while a command runs, `agent · <command> · running`; with nothing to report, `agent: closed` (and `agent: listening` when open) | (a capture names no entity, so it has no target; a call that names one reads `agent · doc.cut_hole · f1 · 12.0 ms · 3 calls`) |
| The journal pane | `ui.toggle_agent` draws the same rows `agent.journal` answers with — command, target, verdict, ms, `rev a → b` — under a header naming the channel's state |
| Clients | the window publishes the listener's own count, refreshed every frame, so `agent.status` in a window is not a permanent zero |

Testing the window in process, which is what P2 added: a gpui **test** window hangs when a frame asks
for the next one (`request_animation_frame` in the harness), because the harness runs a requested frame
immediately and the window asks again inside it. The window now lets a test own the frame clock
(`set_frame_pump(false)`), and `tests/agent_window.rs` proves the closed → listening → closed cycle with
a client on its own thread in **0.3 s**; how to see the hang again is recorded at the end of this file.

## S5 — Ordering

| What | Measured |
| --- | --- |
| A stale call | the document at revision **1**, a call written against **0** → `stale_revision`, "nothing was applied", the document keeps the person's one body; retried against **1**, it applies (revision 2) |
| A plan | `if_revision: Some(7)` on a fresh session → `ok: false`, `failed_at: 0`, kind `stale_revision`; `Some(0)` runs |
| The revision is *sent* | a plan step is an `agent::Request` carrying `if_revision`, answered by the same `AgentCore` gate as a channel call — not a local comparison on the side. `plan.run` is a command, so a client reaches a multi-step run as one tool whose steps are pinned one by one |
| A plan straddling an edit | two steps, a person's body made between them: `failed_at: 1`, `stale_revision`, "nothing further was applied", and the document holds the first step and the person's body — **not** the straddling one |

## Two protocol defects, found by audit and fixed

Both were in the channel and neither had a test, which is why they were found by reading rather than by
running:

- **A pipelined client lost its second request.** `next_request` built a fresh `BufReader` per call, so
  bytes buffered after the first line were discarded. The reader is now held by the connection. Test:
  two request lines in one write, **two** answers, and the second call really applied (revision 1).
- **A line that was not JSON got no answer at all.** The refusal was constructed, then the connection
  was closed before writing it. `Next::{Request, Refused, Closed}` now distinguishes "answer and carry
  on" (a bad line was consumed) from "answer and close" (an oversized line, a wrong token). Test: a bad
  line answered `bad_request`, the next line on the same connection served.

## What the second audit found, and what closed it

Six findings, all real, all fixed with a test that fails without the fix.

1. **Path scoping could be escaped through a symlink.** `allowed/escape → outside` passed a lexical
   prefix test and wrote outside the policy. A path is now resolved where it lands — `realpath` of the
   deepest existing ancestor, with the missing tail appended — for both the allowed folders and the
   requested path. Test: refused, no file, revision unmoved, and a plain file in the same folder still
   writes.
2. **`view.capture` did not implement its own signature.** `scale` and `background` are there now, with
   tests (`400 × 300` from `200 × 150` at `scale: 2`, and a caller's ground colour in the corner).
3. **The revision was compared, not sent.** `plan::run_steps` sends each step as an `agent::Request`
   with `if_revision`, through `AgentCore` — the gate the channel uses — and `plan.run` is a command,
   so a multi-step run is one tool whose steps are pinned one by one.
4. **The 1 MiB cap only counted a line that had not ended.** The newline is now counted before the line
   is accepted; a padded, valid request is refused.
5. **Three clauses were ticked without their check.** Every registry id is now *called* through the
   bridge (not merely listed), the capture's body is compared with the CPU frame's own bounds, and a
   kernel refusal is asserted in the kernel's words. The status surface names a running command (the
   state is set before the command runs, cleared after — a test asserts both), and says `agent: closed`
   when it is closed.
6. **The counts in this file were stale.** They are corrected here and the numbers are stated as
   "measured at the time" wherever they grow.

One defect the new tests found that no audit named: the bridge asked the *session* for its tool list,
so a client that had just sent `agent.stop` spent the stop on the bridge's own `system.commands`
lookup and the next tool looked missing. The tool list is read from this build's registry: same set,
no round trip, and no stop consumed by bookkeeping.

## Reproducing the gpui test-window hang, for whoever meets it again

The hang P2 fixed is worth being able to see, because it looks like a test that simply never finishes:

1. In `crates/cadio-app/tests/agent/agent_window.rs`, delete `shell.set_frame_pump(false)`.
2. Run `cargo test -p cadio-app --test agent agent_window`. `render_frame` never returns: the harness runs a
   requested frame **immediately**, and a window that asks for the next frame from inside `render` asks
   again inside the frame it was just given. No timeout, no message — the process sits there.
3. Put the call back and the same test finishes in **0.3 s**.

That is why the window host was proven by live runs before this: the only way to observe it in process
was to stop the window from driving its own clock.

## Prompt-free Alan attachment

Launch a document with `CADIO_ALAN=1` and an unused private `ALAN_INSTANCE_RUNTIME_DIR` shared by the window and the local Alan CLI. Use `alan ns cat /mnt/cadio/doc/revision` to read its revision. The mount is read-write. Send typed requests with `if_revision` through `/mnt/cadio/ctl`. The host belongs to the window and starts without a model request. By default it starts lazily on the first prompt.

Run `python3 scripts/tests/native-agent.py /path/to/cadio --alan` with Alan on PATH. On macOS arm64 with Alan beta.20261216.195 this read the selected face through Alan, the CLI and MCP. A stale write failed, a different tab was inaccessible, returning to the launch tab restored access and replacing the document revoked access. The same test without `--alan` checked lazy startup. The scripted checks exercise transport and document ownership. They do not assess generated plans.
