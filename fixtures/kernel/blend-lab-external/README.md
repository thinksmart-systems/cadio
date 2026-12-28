# Blend Lab External STEP Fixtures & Recipes

Every STEP file in this directory is independently authored in Cadio (Apache-2.0, zero third-party
proprietary material; see `docs/provenance.md`) to serve as **held-out unseen transfer families**
for `openspec/changes/evaluate-blend-intent/`.

All digests are pinned in [sha256sums.txt](sha256sums.txt) and pre-registered in
[blend-lab-manifest.json](../blend-lab-manifest.json).

## 1. Unseen Family External STEP Recipes

| File | Family (`split: unseen`) | Sharp Stock Dimensions (mm) | Closed-Form Stock Volume (mm³) | Protected Interfaces | Reviewed Semantic Edge Selectors |
| --- | --- | --- | ---: | --- | --- |
| `unseen_stepped_pocket.step` | `unseen_stepped_pocket` | Base `46 × 32 × 5` (`z ∈ [0, 5]`); two unequal-height Y-ribs (`x ∈ [4, 8], h=6` and `x ∈ [13, 17], h=9`, `5.0 mm` channel centered at `x = 10.5`); offset boss at `(-13, 0)` `R = 7, h = 12`; through-bore `R = 3.5` | `10473.019810` | Mounting face `z = 0` (`1433.5155 mm²`), Bore `(-13, 0), R = 3.5, z ∈ [0, 17]` | `LineTrack` at `[8.0, 0, 5]` and `[13.0, 0, 5]`, axis `+Y`, tol `1e-3 mm` |
| `unseen_clevis_lug.step` | `unseen_clevis_lug` | Base `36 × 24 × 6` (`z ∈ [0, 6]`); two flush twin ears (`x ∈ [2, 6]` and `[11, 15]`, `h = 10`, `5.0 mm` Y-slot centered at `x = 8.5`); rear pad through-bore at `(-10, 0)` `R = 3.0` | `6934.353997` | Mounting face `z = 0` (`835.7257 mm²`), Bore `(-10, 0), R = 3.0, z ∈ [0, 6]` | `LineTrack` at `[6.0, 0, 6]` and `[11.0, 0, 6]`, axis `+Y`, tol `1e-3 mm`; negative ambiguous control `PlaneFilter(z = 6.0)` |
| `unseen_manifold_block.step` | `unseen_manifold_block` | Base `40 × 28 × 5` (`z ∈ [0, 5]`); two Y-rails (`x ∈ [0, 3.5]` and `[10.5, 14]`, `h = 7`, `7.0 mm` channel centered at `x = 7.0`); raised port collar at `(-12, 0)` `R = 6, h = 8`, bore `R = 3.0` | `7509.212344` | Mounting face `z = 0` (`1091.7257 mm²`), Bore `(-12, 0), R = 3.0, z ∈ [0, 13]` | `CircleTrack` collar rim `(-12, 0, 13), R = 6, +Z` + `LineTrack` rails `[3.5, 0, 5]` and `[10.5, 0, 5]`, axis `+Y` |
| `unseen_island_ribs.step` | `unseen_island_ribs` | Base `36 × 24 × 6` (`z ∈ [0, 6]`); two mid-face island ribs (`x ∈ [-9, 9]`, `y ∈ [-6.5, -2.5]` and `[2.5, 6.5]`, `h = 8`, `5.0 mm` channel) stopping mid-face on the flange top | `6336.000000` | Mounting face `z = 0` (`864.0000 mm²`) | `LineTrack` at `[0, -2.5, 6]` and `[0, 2.5, 6]`, axis `+X`, tol `1e-3 mm` (explicit stress probe for mid-face rib end caps) |

## 2. Development External Controls (NIST FTC AP203)

The six public-domain geometry-only NIST FTC STEP files remain pinned by SHA-256 in
[fixtures/exchange/nist-ftc.sha256](../../exchange/nist-ftc.sha256) and documented in
[fixtures/exchange/README.md](../../exchange/README.md#nist-geometry-controls). Per
`docs/kernel-roadmap.md`, they are classified strictly under `split: "dev"` (`nist_ftc_dev`) and
are never counted as unseen holdout families. The external archive stays outside Git.

## 3. Reproducing & Verifying External STEP Transfer

```sh
# Verify pinned SHA-256 digests
(cd fixtures/kernel/blend-lab-external && sha256sum -c sha256sums.txt)

# Run independent external STEP transfer & round-trip test suite
cargo test --offline --locked --profile ci -p cadio-exchange --test blend_lab_external

# Print detailed per-strategy imported-STEP transfer table
cargo run --quiet --offline --locked --profile ci -p cadio-exchange --example blend_lab_external -- \
  --eval fixtures/kernel/blend-lab-external
```
