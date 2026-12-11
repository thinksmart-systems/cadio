## ADDED Requirements

### Requirement: The inspector reads the kernel's structured diagnostics

The desktop shell's inspector SHALL present the diagnostics the kernel states — a heal pass's per-rule
counts and a sketch's conflicting constraints — beside the readout it already shows, keeping every
existing control name and count.

#### Scenario: Show a heal pass's rules and a sketch's conflicts

- **WHEN** `doc.heal` succeeds on the selected body, or the active sketch's constraint system is
  inconsistent
- **THEN** the heal report block adds a line stating how many rules ran, how much they fixed and how much
  they left behind (naming the rules that left something), the sketch status line reads the conflicting
  constraint indices beside its own status word, `inspector:heal:report` keeps its name and its existing
  counts, and the fixed `112 px` / `66 px` chrome and the theme-token and type-scale rules still hold

### Requirement: Boolean, fillet-law and heal-preset controls reach the new kernel routes

The window's command surface SHALL reach the kernel routes its own records already declare: a boolean's
fuzzy tolerance and tool bodies, a variable-radius fillet's law, and a heal pass's preset.

#### Scenario: Drive a fuzzy tool-body boolean, a smooth fillet and an industrial heal from the shell

- **WHEN** a person or an agent runs `doc.boolean` with a fuzzy tolerance and tool bodies, `doc.fillet_variable`
  with a `smooth` or `table` law, and `doc.heal` with `preset: "industrial"` in the desktop shell
- **THEN** each call reaches the kernel route the record names, the result carries the diagnostics above,
  the inspector shows the heal rules it ran, and each is one undoable step whose refusal leaves the
  document and the undo history untouched
