# A document is chosen in the window, not by typing a path

Opening a file is the first thing a person does and the last thing this shell still
does badly: today the picker and the palette accept a typed path, which is fine for an
agent and wrong for a person.

## Context

Two ways to choose a file were on the table:

- **A native dialog.** The platform's own chooser, which brings recent places, network
  volumes, and the file-type filters people expect. In Rust on Linux that is a
  dependency (`rfd`, or GTK through `ashpd`/`zbus` for the portal), and on macOS and
  Windows another. This project builds with `--offline --locked` and has no
  platform-specific code in the shell; a dialog library is also a licence and packaging
  question, not only a code question.
- **An in-app browser.** A pane the shell draws: the recent list it already keeps, the
  folders those documents live in, and one name field. No dependency, the same code on
  every platform, and every control it draws is a named command like the rest of the
  shell — which is also what makes it operable by an agent.

## Decision

**Choosing a document is a pane the shell draws, not a native dialog.**

- The browser opens from the same places the picker does today (`ctrl-o` and the start
  card), and it lists what the shell already knows: the recents in their stored order,
  each document's folder, and a name field for anything else.
- It is a *view* over the same commands, not a new I/O path: a chosen row is opened by
  `doc.open`, so the unsaved-changes rule, the refusal wording and the recency write are
  the ones that already exist. A second way to open a file would be a second set of bugs.
- The typed-path entry stays. It is how an agent says "open exactly this", and removing
  it would trade a working machine surface for a mouse.
- **No new dependency.** The offline, locked build is a hard constraint, and a dialog
  library would also be a licence and packaging decision that has to be taken
  deliberately rather than as a side effect of adding a button.

## What this costs, and when to revisit

- No OS integration: no portal-only sandboxed locations, no volumes the platform mounts
  for us, no "recent documents" the desktop shares with other applications.
- We own the keyboard model (arrows, enter, escape, and a filter that does not fight
  text entry) and the path validation, which the platform would otherwise do.
- The trigger to revisit is packaging: the day Cadio ships as a sandboxed desktop
  package, the platform's portal is the only way to reach files outside the sandbox, and
  that ADR will have to weigh the dependency against the restriction. Until then the
  browser is the cheaper correct answer, and the constraint it respects is the one this
  project actually has.

## Consequences

- The start card, the picker and the browser share one recent list and one open path, so
  a document cannot be "recent" in one surface and missing in another.
- A test can operate the browser through the command surface, which a native dialog
  could not offer at all.
- Nothing in the core crates learns about files as the platform sees them; the exchange
  layer keeps reading and writing paths it is given.
