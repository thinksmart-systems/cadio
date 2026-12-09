# Decision: should `just ui` run the release build?

*Historical decision record (measured 2026-11-14; **Decided & applied 2026-11-16: yes**). Today
`just ui` runs the release build and `just ui-debug` runs the debug build; the original pre-decision
comparison below is preserved verbatim for its benchmark numbers.*

## What it needs

`just ui` builds and launches the window in **debug**, and `just ui-release` builds and launches it in
release. Nothing else differs. The question is which one the recipe should be, given that the window is
the only place where a change to how the app *feels* can be judged — and a debug build is not the app
anyone will use.

## What it costs today

One body in the window, 60 frames after a warm-up, `CADIO_TRACE_FRAMES=1 CADIO_TRACE_BATCH=60`
(recorded in `docs/architecture.md` beside the other frame costs):

| | element tree (`render`) | whole pass (tree, layout, paint) | layout + paint |
|---|---|---|---|
| release | **3.68 ms** | **4.25 ms** | **0.57 ms** |
| debug | 6.83 ms | **27.56 ms** | **≈20.7 ms** |

Read the last column: the part a person actually feels — laying out and painting text and rows — is
**thirty-six times** slower in debug. At 27.56 ms a pass, the debug window cannot hold 40 frames a second
with one body on screen; release holds 235.

## What would satisfy it

Change `just ui` to run `cargo build --release` and launch the release binary, keeping `just ui-debug`
for the fast rebuild when someone is iterating on a compile error rather than on how the thing feels.
Then say so in `docs/agent-workflow.md` and the `justfile` preamble, so nobody judges the app by the
slow build again.

**Cost:** minutes per rebuild instead of seconds, which is why the debug recipe exists at all. A person
who is changing one colour pays for it; a person who is judging a new interaction does not.

**Recommendation:** yes — make `just ui` release, `just ui-debug` the fast one. A recipe named
`ui` should launch the thing being judged; a number measured on a build ten times slower than the
product is a number about a build nobody runs. The switch has been left to the operator because it
trades away the tightest loop in the repository, which is the operator's call and not the agent's.

**Decided by:** the operator, 2026-11-16 (approved switching `just ui` to release). Applied in the same change: `just ui`
runs `--release`, `just ui-debug` keeps the unoptimised loop.
