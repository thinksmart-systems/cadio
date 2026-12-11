# Document program

## Purpose

Define the persisted form of an engineering document: an ordered program of typed
commands with their resolved identities, a derived model report, an identity-level
diff, and a patch that can be reviewed before it is applied.

## ADDED Requirements

### Requirement: The document is canonical text

A document SHALL serialise to one canonical, versioned text form containing
document metadata, an ordered program of commands, and a derived model report.
Serialising the same document twice SHALL produce identical bytes.

#### Scenario: Save and reopen

- **WHEN** a document is saved and reopened
- **THEN** the reopened document equals the saved document
- **AND** re-serialising it produces identical bytes

#### Scenario: A reader needs no session

- **WHEN** a person or an agent reads a document file without running the
  application
- **THEN** the file states what the document contains, what it evaluates to, and
  what was refused

### Requirement: The program records intent and resolution

Every program record SHALL name its command, its typed parameters, and the entity
identities its selection resolved to. Session state SHALL NOT be recorded.

#### Scenario: A selection is resolved in the record

- **WHEN** a command selects entities by a filter and succeeds
- **THEN** its record lists the identities of the entities it selected
- **AND** a reader can determine what the command acted on without re-evaluating
  it

#### Scenario: Session actions are not program records

- **WHEN** a camera, selection or preview action is performed
- **THEN** the document is unchanged
- **AND** no program record is created

### Requirement: The model report is derived and stamped

The report SHALL be regenerated from the program on load, SHALL NOT be accepted
from the file, and SHALL be stamped with the kernel version and capability closure
digest that produced it.

#### Scenario: A hand-edited report is discarded

- **WHEN** a file contains a report record that the program does not produce
- **THEN** loading discards it and writes the correct value back

#### Scenario: The producing kernel changed

- **WHEN** a file's stamp does not match the current kernel version or capability
  closure
- **THEN** the report is regenerated
- **AND** any difference from the previous report is reported as a change

### Requirement: Replay reproduces identities

Replaying a program SHALL produce the same entity identities as the load that
saved it, for the same kernel version and capability closure.

#### Scenario: Identity survives a reload

- **WHEN** a document is saved, closed and reopened
- **THEN** the entities referenced by review data keep the same identities
- **AND** a command that addresses them by identity still succeeds

### Requirement: Diff is by identity, not by position

Two documents SHALL be comparable by command and entity identity, reporting
changed parameters, added and removed commands, changed resolutions, recorded
refusals and changed computed values.

#### Scenario: One parameter changes

- **WHEN** one parameter of one command changes
- **THEN** the diff reports exactly one parameter change naming the command, the
  key, and both values

#### Scenario: A rebuild resolves differently

- **WHEN** a rebuild resolves a command's selection to a different entity set
- **THEN** the diff reports one resolution change naming both sets
- **AND** the change is not reported as an added and a removed command

### Requirement: A patch is reviewable and atomic

An agent-initiated change SHALL be delivered as a patch containing the whole new
document text and an identity-level change list, bound to the digest it was
computed from. Applying SHALL be atomic, version-checked and idempotent.

#### Scenario: The base does not match

- **WHEN** a patch computed from one digest is applied to a document with a
  different digest
- **THEN** the application is refused and both digests are reported
- **AND** the document is unchanged

#### Scenario: A patch is applied twice

- **WHEN** the same patch is applied twice in succession
- **THEN** the document reflects one change
- **AND** no duplicate command is created

#### Scenario: A patch contains a refused capability

- **WHEN** a patch's program includes a command that the kernel refuses
- **THEN** the whole patch is refused
- **AND** the document is unchanged

### Requirement: Loading refuses what it cannot understand

Loading SHALL refuse an unknown schema version, an unknown command, parameters
that violate a command's schema, and a resolved identity that does not exist,
reporting the location of each.

#### Scenario: A document from a newer schema

- **WHEN** a file declares a schema version the reader does not implement
- **THEN** loading is refused with the declared and supported versions
- **AND** no partial document is produced

### Requirement: The declarative text is a source, not a log

The shell SHALL present the document's declarative text beside the model, and
running it SHALL rebuild the document from that text rather than append to the
existing one. Re-running the same text twice SHALL leave the same document.

#### Scenario: Run text twice

- **WHEN** a person runs the same program text twice
- **THEN** the document contains one body per statement, not two
- **AND** the resulting document equals the one produced by the first run

#### Scenario: A bad statement names its line

- **WHEN** a statement in the text is unknown, malformed or refused
- **THEN** the answer names the line number and the reason
- **AND** the document keeps the state it had before the run

### Requirement: A run reports identity drift

A run SHALL record what entity each line produced or changed, and SHALL report a
statement whose target differs from the previous run as a retarget.

#### Scenario: An inserted line moves what a later line addresses

- **WHEN** a body is inserted above a statement that addresses a body by identity
- **THEN** the run reports the line, the identity it addressed before, and the
  identity it addresses now
- **AND** the interface shows that report as a visible change, not a silent edit

#### Scenario: The same identity now names another kind of feature

- **WHEN** a statement addresses an identity that a later run resolves to a
  feature built by a different command
- **THEN** the run reports the identity and both kinds
- **AND** every program record names the entity it acted on, resolved at call
  time, so a reader can tell what a command edited without re-evaluating it
