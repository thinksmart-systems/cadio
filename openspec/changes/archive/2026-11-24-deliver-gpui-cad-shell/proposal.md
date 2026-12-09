# Proposal

## Why

Cadio owns an architecture, not an interface. Nothing yet shows an engineering
model on screen, receives a user command, or reports what a user can and cannot
do. The other pillars can be built against that gap, but a CAD product is judged
by its shell: how a feature is started, previewed, committed, selected, edited,
rolled back and undone.

Cadio also intends to be operable by agents as a first-class consumer. That
intent is cheap only if the very first command declares its parameters, its
result, its stable identity and its observable effects; it becomes a rewrite of
every command, dialog and caller once hundreds of commands exist. The precedent
for an agent-operable CAD surface shows both outcomes in one
project: the shared registry survived, the retrofitted parameter schemas did not
(3 of 414 commands).

This change delivers the shell and the command surface together, so the agent
path is a property of the architecture rather than a later integration.

## What Changes

- Add `cadio-app`, a GPUI host crate outside the core dependency graph, plus
  its `cadio` binary. It composes Model, Kernel and Viewer and owns no CAD
  meaning.
- Add the host-neutral presentation slice in `cadio-viewer`: camera,
  projection, a backend-neutral frame, picking and selection state. Pure data
  and pure functions, testable without a window.
- Add one command registry where **every** command declares typed parameters,
  a typed result, placement, enablement and undoability, with JSON schema
  derived from those types. Ribbon, keymap, palette, the pending-feature panel,
  a script runner and the agent driver all dispatch the same commands, and a
  programmatic call never opens a dialog.
- Separate `doc.*` mutation verbs from `observe.*` read-only verbs, prove
  read-only-ness by test, and give every interactive control a stable handle so
  an agent can drive the interface by name.
- Return created entity ids from every mutating command, with ids that are never
  reused and that are accepted as parameters by later commands.
- Add one request/response driver over the registry, with a headless script
  runner and a loopback JSON-lines channel that is off by default, token
  authenticated and path-scoped per request.
- Add agent presence: the running command, its target, and a Stop control whose
  answer is "nothing was applied"; a human edit wins over an in-flight agent
  operation and the agent's operation is re-evaluated or refused explicitly.
- Add the docked workspace: application bar, command bar, model tree, feature
  timeline, docked property panel, status bar, and a full-bleed viewport with a
  view triad and navigation.
- Add the pending-feature transaction: live preview, commit or cancel, one undo
  step, keyboard-only completion.
- Add selection semantics: hover preselect, click, shift add, filter, escape,
  synchronised across tree, timeline and viewport.
- Add a declared fixture scene so the shell has real geometry to draw before a
  reader or modelling operator exists, labelled as fixture geometry wherever it
  can be observed.
- Add the design-token layer and the checks that keep feature code out of raw
  colours and off-size geometry.

This is a shell tracer, not CAD capability. No file format is read, no modelling
operator is implemented, no kernel computation is claimed, and no platform is
advertised without executed evidence.

## Capabilities

### New Capabilities

- `cad-desktop-shell`: the desktop application surface, command dispatch,
  viewport presentation, selection, pending-feature transactions, timeline, and
  honest reporting of what it does not compute.
- `agent-operable-surface`: introspection, stable identity, read-only
  observation verbs, named controls, transactional batches, presence, and
  scoped access for a non-human caller.

### Modified Capabilities

None. `cadio-architecture` keeps ownership and dependency direction
(`docs/architecture.md`); this change adds a host consumer and one host-neutral
presentation slice inside the existing Viewer ownership.

## Impact

- New crate `cadio-app` (GPUI, `gpui-kit`), new binary `cadio`, new
  `cadio-viewer` presentation modules, new workspace dependencies pinned to
  `gpui-pre 0.3.9` / `gpui-kit 0.8`.
- Command declarations become the largest single surface in the application and
  the contract every later capability is added through.
- `justfile` gains shell and agent checks; the existing `--offline --locked`
  policy is preserved after one `cargo fetch`.
- Two ADRs (`docs/adr/0002-gpui-desktop-shell.md`,
  `docs/adr/0003-agent-native-command-surface.md`) and two reference notes
  (desktop shell and agent surface design).
- The viewport's GPU path is a separate spike; this change commits only to the
  stage-1 vector viewport and to a seam that a GPU surface can replace.
