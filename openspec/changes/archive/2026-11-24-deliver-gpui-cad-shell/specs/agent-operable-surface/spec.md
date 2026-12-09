# Agent-operable surface

## Purpose

Define what makes Cadio operable by a non-human caller without a second,
degraded code path: introspection, identity, read-only observation, named
controls, transactions, presence and scoped access.

## ADDED Requirements

### Requirement: Every command describes itself

Each registered command SHALL declare typed parameters and a typed result, and
the registry SHALL derive its JSON schemas from those types. A command SHALL NOT
be registered without a closed-object parameter schema and a result schema.
Unknown parameter keys SHALL be reported with a suggestion in advisory mode and
refused in strict mode.

#### Scenario: Introspect the whole registry

- **WHEN** the registry is enumerated programmatically
- **THEN** every command reports id, label, placement, shortcut, enablement,
  parameter schema and result schema
- **AND** no command reports a missing, empty or non-closed parameter schema
- **AND** the enumeration is a regression test, not a manual audit

#### Scenario: Reject an unknown parameter

- **WHEN** a call supplies an unknown parameter key
- **THEN** advisory mode runs the call and reports the unknown key with the
  closest known key as a suggestion
- **AND** strict mode refuses the call and leaves the document unchanged

### Requirement: Stable entity identity

Every command that creates or modifies engineering entities SHALL report the
identities it created or affected, in creation order. Identities SHALL be
accepted as parameters by later commands and SHALL NOT be reused after deletion.

#### Scenario: Chain two calls without a query

- **WHEN** a command creates an entity and a second command references the
  identity the first command reported
- **THEN** the second command resolves that identity to the same entity
- **AND** no intervening observation call is required

#### Scenario: Identity survives deletion

- **WHEN** an entity is created, deleted, and another entity is created
- **THEN** the new entity does not reuse the deleted identity
- **AND** only undo may roll the numbering back, together with the document

### Requirement: Read-only observation verbs

The surface SHALL provide observation verbs for document state, interface state
and available controls, and these verbs SHALL NOT change the document, the
selection, the camera, the undo history or the dirty state.

#### Scenario: Observe without side effects

- **WHEN** every observation verb is called in sequence on a document
- **THEN** document revision, undo depth, selection, camera and dirty state are
  identical before and after
- **AND** an observation made while a rebuild is in flight reports the last
  evaluated state rather than blocking

#### Scenario: Handles describe what is clickable now

- **WHEN** the interface is observed
- **THEN** every interactive control that is currently drawn has a stable name
  and a rectangle
- **AND** a control that is hidden, disabled or scrolled out of view is not
  reported as actionable

### Requirement: Named controls instead of pixel driving

Interactive controls SHALL publish stable names that are part of the API, and a
caller SHALL be able to invoke a control by name. Uses of a name in tests and in
automation SHALL refer to the same control.

#### Scenario: Drive the interface by name

- **WHEN** a caller activates a control by its published name
- **THEN** the same action occurs as when a person activates it
- **AND** renaming or moving the control breaks a test rather than silently
  retargeting automation

### Requirement: Transactions with rollback

A single command SHALL be exactly one undo step. A batch of commands SHALL be
one transaction that either completes or leaves the document exactly as it was,
and SHALL report the index and error of the first failing step.

#### Scenario: Batch fails in the middle

- **WHEN** a batch fails at step n and rollback is requested
- **THEN** the document, selection and undo history equal the state before the
  batch
- **AND** the failure reports the step index, the command and its error
- **AND** per-step timings are available without applying the batch twice

### Requirement: Programmatic calls never block on interface

A caller that is not a person SHALL NOT be able to open a dialog, a modal or a
file picker. A command that requires a user decision SHALL report that it needs
input, with the schema of the missing input.

#### Scenario: Headless invocation of an interactive command

- **WHEN** an interactive command is invoked without parameters in a headless
  session
- **THEN** the call reports that user input is required and which parameters are
  missing
- **AND** the document is unchanged and no interface is created

### Requirement: Agent presence and human precedence

While a non-human caller is operating the application, the interface SHALL show
the command being run and its target, and SHALL offer a control that stops the
operation with the guarantee that nothing was applied. A person's concurrent
edit SHALL take precedence: the caller's operation SHALL be re-evaluated against
the edited document and applied after it, or refused with an explicit reason.

#### Scenario: Stop an in-flight operation

- **WHEN** the stop control is used while a command is running
- **THEN** the operation is cancelled and nothing is applied
- **AND** the interface returns to idle and later operations are unaffected

#### Scenario: Human edits during an agent operation

- **WHEN** a person edits the document while a caller's command is in flight
- **THEN** the person's edit is applied first
- **AND** the caller's operation is evaluated against the edited document and
  either lands after it or is refused with a stated reason, never interleaved
- **AND** if the document was replaced, the caller's operation is refused and
  nothing is applied

### Requirement: Scoped access for remote callers

A channel that accepts commands from outside the process SHALL listen on
loopback only, SHALL require a per-launch credential, SHALL bound request size,
and SHALL be disabled by default. Each request SHALL be scoped to an explicit
set of allowed folders, and a request that touches a file outside that set SHALL
be refused before it changes anything.

#### Scenario: Refuse an out-of-scope path

- **WHEN** a request names a file outside its allowed folders
- **THEN** the request is refused with a stated reason and no file is read,
  written or deleted
- **AND** the failure is reported to the caller, not only logged

#### Scenario: Disabled by default

- **WHEN** the application starts with the default configuration
- **THEN** no external channel is listening
- **AND** enabling it is an explicit action whose scope is stated in the
  interface

### Requirement: Replayable session log

Every accepted command SHALL be recorded with its parameters and the identities
it created, in a form that reproduces the document when replayed. The log SHALL
be the same artifact used for regression tests and for reporting a defect.

#### Scenario: Reproduce a defect from the log

- **WHEN** a session log is replayed headlessly from an empty document
- **THEN** the resulting document matches the recorded one
- **AND** the replay does not require a window, a GPU or network access
