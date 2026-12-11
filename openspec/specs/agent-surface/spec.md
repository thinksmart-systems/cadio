# agent-surface Specification

## Purpose
Define what an agent *outside* this process may do to a Cadio document and to the window showing it:
the verbs (the registry, unchanged), the eyes (a capture of the viewport), the safety boundary (who may
call, from where, touching which files) and the ordering rule when a person and an agent both edit.

## Requirements

### Requirement: The agent's verbs are the registry

The channel SHALL expose exactly the registered commands as its tools, one tool per command id, with
that command's declared parameter schema, and SHALL NOT carry a second vocabulary, a hand-written
wrapper or a curated subset.

#### Scenario: A command registered today is a tool today

- **WHEN** the tool list is requested
- **THEN** every id the command registry reports appears exactly once, with the parameter schema the
  command declared
- **AND** every listed tool names an id the registry has

#### Scenario: A tool call runs the command a person's click runs

- **WHEN** a tool is called with parameters
- **THEN** the same registry entry runs with those parameters
- **AND** the tool's result is that command's result, field for field

### Requirement: A refusal is an outcome, not a protocol error

A command that refuses SHALL answer as a successful call carrying the refusal's own JSON and an error
flag, and SHALL leave the document exactly as it was. Only a request naming no command SHALL be a
protocol error.

#### Scenario: A refused command changes nothing

- **WHEN** a tool is called and the command refuses
- **THEN** the answer carries the refusal's `kind` and its sentence
- **AND** the document's revision is the one it had before the call

#### Scenario: An unknown tool

- **WHEN** a tool is called whose name is not a command
- **THEN** the request fails as a protocol error naming the tool
- **AND** nothing runs

### Requirement: The channel is same-user, opt-in, and says so

The channel SHALL be a Unix domain socket readable and writable only by its user, SHALL require a
per-launch token on every request, SHALL be closed in the default configuration, and SHALL report its
own state.

#### Scenario: Default configuration

- **WHEN** the window is started without the agent flag
- **THEN** no socket exists for it and nothing is listening
- **AND** the status surface says the channel is closed

#### Scenario: A request without the token

- **WHEN** a request arrives without the correct token
- **THEN** it is refused before any command runs
- **AND** the refusal does not disclose whether the socket has other clients

#### Scenario: Two launches

- **WHEN** the window is restarted
- **THEN** the previous token no longer opens the channel

### Requirement: A file path outside the allowed folders is refused before any change

Every command whose parameters name a file SHALL resolve each path inside the request's allowed
folders, and a path outside them SHALL be refused before the command runs.

#### Scenario: Writing outside the policy

- **WHEN** a command that writes a file is called with a path outside the allowed folders
- **THEN** it refuses naming the path and the folders it was allowed
- **AND** no file is written and the document is unchanged

#### Scenario: The scoped set cannot drift

- **WHEN** the set of commands whose parameters mention a path is computed from the registry
- **THEN** it equals the set the channel scopes, so a new file command cannot arrive unscoped

### Requirement: Every call is journaled

The channel SHALL record every call — its command, a digest of its parameters, whether it was applied
or refused, how long it took, and the revision before and after — and SHALL make that record readable
both by a person in the window and by a caller.

#### Scenario: A call leaves a record

- **WHEN** a mutating call is applied
- **THEN** the journal gains one entry naming the command, the revision before and the revision after
- **AND** the same entry is what the journal command returns

#### Scenario: A refusal is in the journal too

- **WHEN** a call is refused
- **THEN** the journal records the refusal's kind and no revision change

### Requirement: The agent has eyes

A capture command SHALL return the viewport as an image produced by the same renderer the window
paints with, at a requested size, without capturing the screen, and SHALL NOT change the document.

#### Scenario: A capture is the model, not the desktop

- **WHEN** a capture is requested at a stated size
- **THEN** the image has exactly that size
- **AND** every other window, the compositor and the pointer are absent from it
- **AND** the document's revision is unchanged

#### Scenario: The same inputs give the same bytes

- **WHEN** the same camera, mode and size are captured twice
- **THEN** the two images are identical

### Requirement: A person's edit wins, and the stale caller is told

A mutating call MAY state the revision it was planned against; if the document has moved on, the call
SHALL refuse applying nothing and name the current revision.

#### Scenario: A person edits first

- **WHEN** a call states a revision and the document has since changed
- **THEN** it refuses with the current revision
- **AND** nothing it asked for is applied
- **AND** the person's edit is the one that survives

#### Scenario: A current call is applied

- **WHEN** a call states the current revision
- **THEN** it is applied as any other command is, one undo step

### Requirement: An agent's call is visible while it happens

A call arriving on the channel SHALL be shown in the window while it runs and named in its outcome,
and a stop SHALL refuse the next step with nothing applied.

#### Scenario: Watching the agent work

- **WHEN** a call is running
- **THEN** the status surface names the command and its target
- **AND** after it, the journal entry appears without a refresh

#### Scenario: Stop between steps

- **WHEN** a stop is requested and the next command has not started
- **THEN** it refuses with a sentence stating that nothing was applied
- **AND** the document is where it was

### Requirement: The window and a headless session are the same surface

The tools, their schemas and the refusal sentences SHALL be identical whether the channel drives a
running window or a session with no window.

#### Scenario: The same call, two modes

- **WHEN** the same tool is called in the window and headless
- **THEN** both answer with the same result shape and the same refusals
- **AND** a capture works in both, with no window in the second
