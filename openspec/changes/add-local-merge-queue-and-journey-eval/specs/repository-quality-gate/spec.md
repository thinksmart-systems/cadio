## ADDED Requirements

### Requirement: Serialize linear landings through a local single-writer merge queue

Internal agent development in Cadio SHALL land on `main` linearly via a single-writer local Merge Queue without merge commits or force-pushes. The queue SHALL batch non-core changes up to three, run core changes solo with interleaved ABBA benchmarks, and gate exact SHAs with zero-work guards, diff-scoped fault injection, and deterministic `C1`–`C6` E2E checks.

#### Scenario: A batched merge queue run fails on one faulty change

- **WHEN** a batch of two or three candidate changes fails any Layer B merge gate
- **THEN** the queue fails closed without pushing `main`
- **AND** bisects the batch in `O(log N)` runs to bounce only the faulty change back to its author while landing clean changes linearly

#### Scenario: A path filter or test invocation silently executes zero tests

- **WHEN** a CI or Merge Queue test invocation executes zero tests, or a `push: main` diff receives an invalid, equal, non-ancestor, or empty commit range
- **THEN** `--no-tests=fail` or the fail-closed path classifier rejects the run or falls back to full verification rather than reporting a false pass
- **AND** external contributor pull requests remain supported via GitHub pull requests gated by `CI required`

### Requirement: Enforce flagship heterogeneous blind review before queue admission

Every internal change SHALL pass a local read-only blind review before entering the Merge Queue. The reviewer SHALL come from an explicit flagship allowlist with a different model family than the builder, receive only diff and contract context without builder history, and block only on reproducible bugs or broken `C1`–`C6` contracts for at most two rounds.

#### Scenario: Builder and reviewer share a model family or reviewer is non-flagship

- **WHEN** a review dispatch attempts to assign the same model family as the builder or a model outside the flagship reviewer allowlist
- **THEN** queue admission refuses the review configuration fail-closed and requires an eligible heterogeneous flagship reviewer

### Requirement: Separate local development binary from installed stable binary

The repository SHALL provide an isolated local installation target (`cadio-dev`) so maintainers can test newly landed `main` builds immediately without overwriting an installed signed `stable` `cadio` binary.

#### Scenario: Maintainer installs a fresh main build locally

- **WHEN** a maintainer runs `just install-dev` or the Merge Queue refreshes the local dev binary
- **THEN** `~/.local/bin/cadio-dev` is updated while the installed `stable` `cadio` binary remains untouched

### Requirement: Debounce Beta packaging and gate daily Stable promotion on exact-SHA Eval

`.github/workflows/release-beta.yml` SHALL package `main` on a non-cancelling hourly schedule (`0 * * * *`) plus `workflow_dispatch`, skipping idle or ignored-only hours before starting build runners. Daily Stable promotion SHALL verify cross-OS `push: main` CI and a passing exact-SHA `Eval Receipt` before promoting a channel-neutral beta to a contiguous auto-patch SemVer release.

#### Scenario: No new eligible commits landed since the last Beta or Stable release

- **WHEN** the hourly Beta schedule runs and `HEAD` matches `beta/beta-v2.json` (or only ignored docs/website paths changed outside `crates/`, `tools/cadio-installer/`, `skills/`, and `fixtures/`), OR daily promotion runs and the latest eligible `beta` SHA matches the current `stable` SHA
- **THEN** the workflow exits cleanly with zero macOS build quota spend, zero LLM evaluation spend, and no new tag or release

#### Scenario: Cross-OS CI is not green or Eval Receipt SHA drifts before Stable promotion

- **WHEN** `ci.yml` has no completed successful `push` run on `main` for `CANDIDATE_SHA`, OR the Eval Receipt fails integrity, catalog, or SHA verification against `beta/beta-v2.json`
- **THEN** daily promotion and `promote-stable.yml` (`workflow_call` with `require_eval_receipt=true`) fail closed and publish no tag or release
