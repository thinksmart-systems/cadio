# Week 2 Evidence: Verified PCB Enclosure Co-Edit

This record documents the verified end-to-end execution of the Week 2 PCB enclosure
co-editing workflow from [the product roadmap](../product/roadmap.md#week-2--demonstrate-one-enclosure-edit)
against `examples/verified-edits/pcb_enclosure.cadio`.

## Scope & Channels Exercised

- **Editable source**: `examples/verified-edits/pcb_enclosure.cadio` (100 × 65 mm vented housing,
  2.5 mm wall thickness, 90 × 55 × 1.6 mm PCB with four Ø3.20 mm mounting holes, four standoffs,
  four M3×7 fasteners, rounded 3 mm cover, 13 × 6 mm USB port opening with 0.5 mm clearance,
  and an A3 orthographic drawing sheet `PCB`).
- **Exercised channels**:
  1. Mounted NSH component tree (`tests/agent/window.rs::mounted` -> `support/native.rs::Mounted`
     over `Core<ApproxTextEngine>`, invoking `Workbench::call`) + live typed Agent Unix socket
     (`agent::channel`) sharing session state, selection, and document revision
     (`crates/cadio-app/tests/agent/agent_window_coedit.rs`,
     test `pcb_enclosure_week2_coedit_interrupt_checks_undo_and_replay`).
  2. Independent Open CASCADE STEP AP214/AP242 geometry & centroid readback
     (`crates/cadio-app/tests/modeling/step_transfer/pcb_enclosure.rs`).
  3. Headless `cadio eval` Studio RT (`oidn_gpu` 16 spp) and X=0 section visual inspection.
- **Not exercised in this automated run**:
  - Shipping platform-window native controls, OS compositor/pointer input, and accessibility-driven
    handoff (e.g., Skydive operating a live desktop window).
  - Live human voice dictation and a continuous 90-second raw desktop screen capture video.

## Verified Workflow Steps & Measured Outcomes

| Step | Action | Measured Outcome |
| --- | --- | --- |
| 1. Select & trace | Open `pcb_enclosure.cadio` in the mounted NSH component tree; select housing occurrence `f26` | Selection shared across component tree and `observe.document`; Inspector highlights driving parameter `H` (`30 mm`) and active configuration `Standard` |
| 2. Human interrupt & stale rejection | Agent reads `rev0`; human switches window to `OldCover` (`H=38, seat_gap=-8`, advancing revision to `rev1`); agent sends `doc.set_parameter` with `if_revision: Some(rev0)` | Refused with `error.kind = "stale_revision"` and zero document mutation; refusal recovery card surfaced in UI; `observe.lint` reports `intersecting` on `["f24", "f26"]` |
| 3. Floating cover check | Activate `Floating` (`H=38, seat_gap=2`) | `observe.lint` reports `fit_mismatch = 2.0 mm` on `["f24", "f26"]` even though aggregate BOM volume matches `Seated` identically |
| 4. Seated cover check | Activate `Seated` (`H=38, seat_gap=0`) | `observe.lint` returns `clean = true` with `66` contacts; USB port clearance `0.5 mm` and post alignments hold |
| 5. Replan, apply once & single-step undo | From `Standard` (`H=30`), agent refreshes revision via `observe.document`, applies `H = 38` with `if_revision`, verifies drawing/BOM, then executes single-step `doc.undo` and `doc.redo` | Drawing `PCB` updates `30.00 -> 38.00 -> 30.00 -> 38.00` while retaining `13.00`, `6.00`, and `Ø3.20`; BOM quantities `[1, 1, 1, 1, 4, 4]` and volume match exact analytical totals |
| 6. Replay & STEP readback | Save `.cadio`, export `.step`, reopen `.cadio`, re-export `.step` | Byte-identical STEP output across reopen; independent OCCT reader verifies all 89 faces, aggregate volume, and all 12 body centroids across all four configurations |

## Reproducible Commands

```bash
# 1. Mounted NSH component tree + live agent co-edit, stale-revision refusal, checks, undo & replay
cargo test --offline --profile ci -p cadio-app --test agent pcb_enclosure_week2 -- --test-threads=1

# 2. Independent OCCT STEP readback across Standard / OldCover / Floating / Seated
cargo test --offline --profile ci -p cadio-app --test modeling pcb_enclosure -- --test-threads=1

# 3. Studio RT (built-in oidn_gpu) & section visual verification
cargo run --release -p cadio-app --bin cadio -- eval examples/verified-edits/pcb_enclosure.cadio \
  --render-mode rt --spp 16 --width 1280 --height 800 --render /tmp/pcb_standard_rt.png \
  --section x=0:/tmp/pcb_section_x.png
```
