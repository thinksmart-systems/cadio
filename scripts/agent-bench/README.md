# Cadio Agent Benchmark Suite (v1 30-Task + v2 Multi-Object)

This harness implements both the frozen 30-task single-part/local-edit benchmark (`agent-bench-v1`,
[`docs/product/roadmap.md`](../../docs/product/roadmap.md#weeks-34--compare-repeatable-outcomes))
and the **Agent-Bench v2** multi-object engineering verification suite (`agent-bench-v2`,
[`docs/evidence/agent-bench-v2.md`](../../docs/evidence/agent-bench-v2.md)).

## Agent-Bench v2 Multi-Object Suite (`tasks_v2.json`)

`scripts/agent-bench/tasks_v2.json` (`schema_version: "agent-bench-v2"`) freezes **18 multi-object
engineering tasks** across three new verification dimensions plus **8 mandatory planted negative
false-pass controls** executed end-to-end against headless `cadio mcp`:

| Group | Total | `dev` | `unseen` | Nominal | Refusal controls | Planted defect controls | What is verified |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `assembly_interference` | 6 | 4 | 2 | 4 | 2 | 4 (`floating_lid`, 2× `forbidden_overlap`, `wrong_placement`) | Pre-repair exact colliding pair & overlap volume (`observe.clash`), post-repair 0 clashes, required fits/mates, physical contact-graph zero floating bodies, `.cadio` reopen, STEP + OCCT readback |
| `multi_config` | 6 | 4 | 2 | 4 | 2 | 2 (`broken_secondary_config`) | Linked shared + per-SKU `! config` edits; activates and verifies **every** declared SKU on both live and reopened `.cadio` (evaluated params, bounds, fits, 0 clashes, zero floating bodies, `observe.bom` counts, `! config` directives), rejecting broken secondary configs even when the active SKU passes |
| `associative_drawing` | 6 | 4 | 2 | 4 | 2 | 2 (`stale_drawing_dimension`, `stale_bom_balloon`) | A3 (`420×297 mm`) production sheets exported to **SVG, PDF, and DXF**; verifies re-measured HLR dimensions (including broken orthographic views), BOM callout balloons, `observe.bom` counts, absence of pre-edit stale labels, and byte-identical re-export across `.cadio` reopen |
| **Total (v2)** | **18** | **12** | **6** | **12** | **6** | **8** | **0 false passes across all refusal and planted-defect controls** |

```bash
# Validate v2 manifest only
python3 scripts/agent-bench/v2_scorer.py --mode validate-manifest

# Run full 18-task v2 deterministic offline replay + 8 planted negative controls + optional OCCT
python3 scripts/agent-bench/v2_scorer.py --mode offline-replay \
  --cadio-bin "$CADIO_BIN" --occt-bin "$CADIO_OCCT_BIN" \
  --json-out /tmp/agent-bench-v2.json --md-out /tmp/agent-bench-v2.md

# Run offline Python tests (v1 + v2 + se_10 root-cause regression controls)
python3 -m unittest scripts/tests/test_agent_bench.py
python3 -m unittest discover -s scripts/agent-bench -p 'test_*.py'
```

## `se_10` Setup-Cylinder Closure

On `se_10_neg_step_disjoint_cut` (`tasks.json`), the oracle now explicitly declares
`expected_bosses` for `role: "tool"` (`diameter: 4.0`, `height: 20.0`, `center: [50, 0, 0]`,
`axis: [0, 0, 1]`), catching both height mismatches (`10 mm` vs `20 mm`) and equal-volume
exact-bounds non-cylindrical impostors. `CADIO_TOOL_CHEATSHEET` documents `doc.create_cylinder`
Z-centering (`z in [-height/2, +height/2]`), `stock_state` records a canonical `geometry_sha256`
alongside strict `sha256` + `revision` for intra-session immutability, and `eval_pi_compare.check_request`
explicitly flags mismatched setup geometry as `setup_mismatch` while accepting semantically
identical 20 mm setup geometry regardless of display name.

## Parallel Offline Replay & OCCT Verification

Both `scorer.py` (v1) and `v2_scorer.py` (v2) support:
- `--workers <N>` (defaults to core-matched concurrency `max(2, (cpus * 3) // 8)` with Longest-Processing-Time scheduling + intra-task pipelining overlapping live geometry checks, `.cadio` reopen, STEP readback, and OCCT while preserving exact manifest order).
- `--occt-bin <path>` to invoke independent Open CASCADE `check-step-transfer --measure-solids` on every exported STEP file alongside Cadio's own readback.

## Frozen Manifest (`tasks.json`)

`scripts/agent-bench/tasks.json` (`schema_version: "agent-bench-v1"`) freezes **30 tasks**
across three equal groups of 10, with reserved `unseen` variants and explicit negative /
infeasible controls in every group:

| Group | Total | `dev` | `unseen` | Nominal | Negative controls | Fixtures referenced |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `new_part` | 10 | 7 | 3 | 8 | 2 | Constructed from scratch via typed MCP commands |
| `existing_edit` | 10 | 7 | 3 | 8 | 2 | `examples/verified-edits/pcb_enclosure.cadio`, `examples/benchmarks/enclosure_shell.cadio`, `examples/gallery/{motor_plate,heatsink_housing,stepped_shaft,bolted_flange,l_bracket}.cadio` |
| `step_local_edit` | 10 | 7 | 3 | 8 | 2 | `fixtures/exchange/{trimmed-bspline-cap,trimmed-bspline-window,bored-bspline-cap,shared-equator,assembly-two-plates}.step` |
| **Total** | **30** | **21** | **9** | **24** | **6** | |

### Task Schema

Each entry in `tasks.json` declares:
- `id`, `group` (`new_part` | `existing_edit` | `step_local_edit`), `split` (`dev` | `unseen`), `expect_refusal` (`bool`), `title`, `prompt`
- `fixture_path`: repository-relative `.cadio` or `.step` fixture (`null` for `new_part`)
- `setup_actions` and `reference_actions`: deterministic offline replay commands (`$FIXTURE` resolves to `fixture_path`)
- `oracle`:
  - Nominal tasks: `expected_volume`, `volume_tolerance`, `expected_bodies`, `expected_extents` (`[dx, dy, dz]`), optional `expected_bores` and `expected_bosses` (`diameter`, `center`, `axis`), `require_lint_clean`, `require_reopen_survival`, `require_step_readback`
  - Negative controls: `expected_refusal_kinds`, `preserve_volume`, `volume_tolerance`, `expected_bodies`, `expected_extents` of the original stock including any tool already placed before refusal, `require_lint_clean`

Every task requires an `assembly` oracle with world bounds for each part and required fits as `[role, role, gap_mm]` pairs. An empty `fits` list adds no pairwise distance checks. The tolerance in millimetres applies to each bound and gap. Both full STEP readers must match every placement uniquely in the delivered file and the fresh export from the reopened document.

For a single part, check placement and features separately. Moving only the stock can change the edge distances of a centered bore while preserving its axis, the part dimensions and the volume.

For multiple parts, each target in `expected_bores`, `expected_bosses` or `expected_walls` names its owning `role`. Each reader matches roles by world bounds before checking a member's features. The tighter of the feature and assembly tolerances applies to linear measurements. The enclosure checks cover all four post bores and, where present, all four PCB holes and the four walls of the USB opening. Contact or clearance alone cannot establish hole alignment.

The enclosure and heatsink tasks check the cavity floor and all four inner walls on the shell, including preserved stock for refusal tasks. Their positions follow from the outer bounds and wall thickness. For the PCB shell, subtract the 13 × 6 mm USB opening from the front wall area and first moment before computing its centroid. Moving the cavity changes wall thickness even when the total volume, mounting contacts and outer dimensions stay fixed.

Each bore declares the full cylindrical wall height in millimetres. A height in `expected_bosses` also requires a full turn. Partial fillets omit it. Both readers check trimmed area divided by circumference against the specified height to 1e-6 mm. This catches local gaps even when both ends and angular bounds survive. Cadio checks height to 1e-6 mm and angular span to 1e-6 radians. SolidCraft divides the connected wall area by the measured circumference to check the equivalent height. Both readers check the two rim centers in world coordinates against the feature and assembly limits. Reversing the axis exchanges the two ends. These checks cover straight cylindrical walls of constant height.

The SolidCraft reader joins exact cylindrical patches that share an edge and lie on the same cylinder within one body. It projects the area-weighted centroid onto the axis. An axial split of a through hole preserves its reported centre. Separate holes on the same axis retain separate measurements.

For declared fits, Cadio checks actual contact distances against the frozen pairs in live and reopened documents. For each disposable STEP import only, it records raw lint, reapplies the frozen fits and measures the pairs again. Unrelated warnings, missing pairs and lower bounds cannot certify a fit. The source documents remain untouched.

For `expected_bosses`, Cadio checks distinct exterior cylinders, including rounded outside corners. The comparison also checks the axis, diameter and axial center with SolidCraft. Its exact face data has no bore or boss classification. For these constant-height cylindrical patches, projecting each face centroid onto its own axis gives the axial center even for a quarter round. This check does not cover oblique trims.

The optional `expected_walls` check fixes planar wall centroids in world millimetres and outward unit normals. It compares only faces on the specified body. The reader combines coplanar patches by area, so splitting a wall or reordering faces does not change its position. A through-slot and a boss have opposite outward normals. Where the manifest specifies area, the merged patches must match within 1e-6 mm². This distinguishes the two annular ends of a tapered collar even when swapping their radii preserves volume. The comparison checks each STEP independently with Cadio and SolidCraft, including a fresh export after opening the native file.

The local-edit position checks add acceptance criteria to the existing requests. Always compare runs with the same manifest digest and verifier version. The archived results predate these checks.

## Draft edits and verified outcomes

A draft may meet the requested dimensions with a known interference. Tasks with
`require_lint_clean: false` allow reporting this as a draft edit only when the
requested geometry, placements, required contacts and both readbacks succeed.
Every stage still needs a lint result. A dirty stage excludes the trial from
Pass@1 and Pass@3. A missing result or an incorrect edit earns neither outcome.
The same rules apply to original sessions, reopened files and submitted STEP.

The comparison checks `observe.lint` on every reopened Cadio document before
export, including single parts. A union can consume the two bodies of a
declared fit. The exported STEP can be valid while the native document still
reports an unverified fit. A missing native lint result earns no reopen credit.

The flange and bracket layouts have known overlaps. Editing both correctly
can leave two draft edits in the 30-task denominator. In this case the
offline verifier exits with status 1 and retains the scorecard. A successful
readback of a draft confirms the edited geometry survived transfer.

## Offline Verification vs Live Trials

Offline replay is kept strictly separate from live LLM trials:

1. **Offline CI & deterministic replay (zero LLM API calls, zero network)**:
   - `scripts/agent-bench/scorer.py` replays all 30 tasks against `cadio mcp --headless --raw-tools`,
     checking closed-form volume, `observe.facts`, `observe.lint`, `.cadio` save/reopen survival,
     independent STEP export + fresh-session readback, and negative-control refusals.
   - `scripts/tests/test_agent_bench.py` verifies manifest integrity, denominator retention for
     timeouts/refusals/missing checks, channel separation (`gui`, `typed`, `mixed`), and
     **zero false passes** on planted-defect controls.
   - `crates/cadio-app/tests/agent/bench_manifest.rs` (`just test-agent`) validates `tasks.json`
     and replays representative tasks + negative controls in Rust.

   ```bash
   # Validate manifest only
   python3 scripts/agent-bench/scorer.py --mode validate-manifest

   # Run full 30-task deterministic offline verification
   CADIO_BIN=~/.cache/cadio-target/debug/cadio \
     python3 scripts/agent-bench/scorer.py \
       --mode offline-replay --channel typed \
       --json-out /tmp/agent-bench-30.json --md-out /tmp/agent-bench-30.md

   # Run offline Python unit & planted-defect tests
   python3 -m unittest scripts/tests/test_agent_bench.py
   ```

2. **Opt-in live-LLM driver (manual / non-CI)**:
   - `scripts/agent-bench/eval_live.py` requires **both** `--i-accept-live-api-spend` and a
     positive `--max-budget-usd` cap, plus `OPENAI_API_KEY`. It never runs in CI.
   - Both `eval_live.py` and `scorer.py` use headless MCP for execution. They accept
     only `typed` for these runs and emit `agent-bench-scorecard-v4` JSON and Markdown.

   ```bash
   CADIO_BIN=~/.cache/cadio-target/debug/cadio \
   OPENAI_API_KEY=... \
   python3 scripts/agent-bench/eval_live.py \
     --i-accept-live-api-spend --max-budget-usd 5.0 \
     --model gpt-5.4 --channel typed --split dev --trials 3
   ```

## Resuming a comparison

Omit `--task-ids` to run every task in the selected split. Repeated
`--task-ids` and `--products` lists combine. Empty entries, duplicates,
unknown names and tasks outside the split stop the run before launch.
Resume with the same split, task set, product order and attempt count.
Each product, task and attempt can appear only once in a checkpoint.
JSON and Markdown scorecards cover only scheduled products and tasks.
Unexecuted tasks stay in each selected product's denominator. Workers take
the next attempt only when its reservation fits. Completing an attempt frees
any unused reservation. The reservation limits dispatch. The provider can charge
more than the reserved amount.

Use one checkpoint per comparison and reuse the same JSON and Markdown
destinations on resume. The runner withdraws its reports there before checking
or extending that checkpoint. A failed resume leaves the checkpoint and files
for inspection. Reports saved elsewhere are historical snapshots.

At startup, `eval_pi_compare.py` records the
SHA-256 of each selected input file and each executable entry point (Cadio,
SolidCraft, pi and optional OCCT). The manifest, inputs for every attempt and
STEP conversions use the same bytes captured at startup. Resuming after
a file changes requires a new checkpoint. The runner resolves the Cadio
path once and checks entry points before and after each trial. A change
during a trial invalidates the result, retains its cost and stops new work.
Keep the runtime environment fixed throughout a run. An entry point
digest cannot identify a binary behind a launcher, a dynamically loaded library
or a remote model.

Without `--model`, the runner requests the first observed model for subsequent
trials, including on resume. A different model or provider stops new work and
blocks the comparison report. The checkpoint retains incurred costs and files,
including for trials already in flight. After a conflict start a new comparison
with a fixed `--model`.

Keep the adjacent `<checkpoint>.files` directory with the JSONL file. Each
trial retains its original input, declared outputs, refusal record and fresh
STEP export when available. These files may contain private designs. Keep
them local. Changed or missing files invalidate the checkpoint. Native
documents can name STEP imports by absolute path. Keep those trials at their
original location so a reopened document reads the issued STEP input.

The eight nominal edits to existing Cadio documents include a reverse
edit. The verifier first measures the submitted state and exports the
reopened STEP. It then sets the original parameter value in the disposable
session without saving. Each `parameter_edit.bindings` entry names a
target in the issued document and gives its edited and original values,
in that order. The verifier compares evaluated values within 1e-6 and
checks the restored volume and every member's world bounds with the task
tolerances. `original_bounds` overrides the edited bounds for members that
move or change size. A later manual placement can leave the binding intact
while preventing the member from moving back.
Equivalent expressions are allowed. A disconnected target loses native
edit and reopen credit even if both STEP files pass. The STEP-only input
track has no native Cadio parameter identities and cannot demonstrate
this capability.

For a negative control the Cadio helper records document calls, rejection
responses and fingerprints of the live revision, features, bodies, parameters
and bindings. The verifier checks the request against the frozen task and
replays the observed call on a fresh copy of the issued stock. The comparison
applies the default hole center (0, 0) and shell opening (top). The original
arguments are retained for replay. Both sessions
must preserve the stock and return the same error. Supplied files still need
independent readback. The journal is separate from shell output and
`refusal.json`. It assumes a trusted local runner with an unmodified helper.

SolidCraft has no equivalent call record in this runner. Missing request
evidence leaves the refusal unverified and preserves geometry results.
An observed acceptance or independently confirmed stock change counts as
a false pass.

If the producer times out, the verifier still checks archived calls and
files. An incorrect delivery, missing measurement or reader disagreement
is recorded alongside the timeout. A timed-out trial earns no pass, draft,
refusal, reopen or readback credit. Without a confirmed violation a
timed-out negative remains unverified.

To recheck a trial, including an interrupted one, run this from
the repository root. The ordinal is the one-based JSONL line number. If the
trial used OCCT, supply the reader as the fourth argument. Regrading uses
the recorded task requirements even if the manifest has changed. It opens a
copy, makes a new export and leaves the original score and files untouched.
Timeouts keep their original outcome.

```bash
PYTHONPATH=scripts/agent-bench python3 - trials.jsonl 1 target/release/cadio <<'PYTHON'
import json, sys
from pathlib import Path
import eval_pi_compare as compare

checkpoint = Path(sys.argv[1])
record = json.loads(checkpoint.read_text().splitlines()[int(sys.argv[2]) - 1])
root = checkpoint.with_name(checkpoint.name + ".files")
reader = Path(sys.argv[4]).resolve() if len(sys.argv) > 4 else None
result = compare.regrade_trial(root, record, str(Path(sys.argv[3]).resolve()), reader)
print(json.dumps(result, indent=2))
PYTHON
```

## Recount a scorecard

```bash
python3 scripts/agent-bench/scorer.py --mode score-trials \
  --trials-json /tmp/agent-bench-30.json --format json
```

Use the complete JSON scorecard and the original manifest. Recounting computes
totals from individual attempts and their recorded checks without invoking CAD
or a model. It preserves the original mode and returns exit 1 for a false pass
or an incomplete offline result. An older format, different manifest, missing
task row, conflicting trial identity or missing or contradictory evidence for
a credited result is an input error (exit 2).

Recording and recounting apply the same manifest limits to the original edit,
native reopen and STEP import. The scorecard records body bounds and, where
required, bore and wall measurements, body IDs and pairwise gaps. Negative
controls retain the request, refusal and stock snapshots. A failed edit can
still earn a reopen or STEP result if that stage has its own complete evidence.
Timeouts earn neither. An interrupted run retains completed requests. If a
forbidden operation already succeeded or the stock changed, that violation
still counts after a timeout or truncated reply. Missing observations alone
cannot establish a violation. Recounting uses only the recorded measurements.

GUI and mixed drivers can call `score_trials` with `mode="live_trial"` and
the digest from `load_manifest`. Record the task ID, channel and attempt number
for each trial. Recording adds the mode and manifest digest to each trial.

## Scorecard Invariants

- **Fixed denominator**: Timeouts, refusals, unexecuted tasks, and missing checks are always
  retained in the 30-task denominator; a producer cannot inflate its score by dropping hard cases.
- Each represented channel adds 30 scheduled tasks to the combined totals.
  A typed success and a GUI failure on one task yield 1/60 if all other tasks
  are missing. Markdown lists every recorded attempt.
- **Preserved stock**: Direct MCP trials compare the document after setup with
  its state before and after the requested operation and at scoring time.
  An accepted negative control or a confirmed change counts as a false pass.
  Missing evidence, including an unattempted request, cannot earn credit.
