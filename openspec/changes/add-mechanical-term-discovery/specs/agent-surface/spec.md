## ADDED Requirements

### Requirement: Discover mechanical terms through the command registry

The registry SHALL expose `observe.find_terms` as a read-only query over a
nonblank string. It SHALL return a match, clarification or no-match outcome
and ordered candidates with concept key, name, distinction, example reference,
applicable recognition kinds and construction references or unavailability
reasons. Discovery SHALL preserve revision, selection and undo history.

#### Scenario: Find a custom feature through compact MCP
- **WHEN** an agent searches `cmd_catalog` with default filters for a supported term or phrase, including `counterbore`, “hide the screw head” and “把螺丝头藏进去”
- **THEN** a summary for `observe.find_terms` is present
- **AND** invoking it through `cmd_exec` with `{"query":"counterbore"}` in a stock session identifies `cadio.std/counterbore_hole`, `doc.list_custom_features` and `doc.apply_custom_feature`
- **AND** socket and raw MCP calls return the same candidates without a window or a modeling action

#### Scenario: Distinguish invalid input from an unknown phrase
- **WHEN** the query to `observe.find_terms` is blank
- **THEN** parameter validation refuses the call and identifies `query`

#### Scenario: Accept an unfamiliar description
- **WHEN** the phrase is nonblank and unknown
- **THEN** lookup succeeds with a no-match outcome and zero candidates

#### Scenario: Link a recognition result
- **WHEN** an agent queries the exact recognition kind `hole_counterbore`
- **THEN** it receives the same concept key as a counterbore name search without claiming that any specific body contains one

#### Scenario: Preserve catalog compatibility
- **WHEN** a client searches, enumerates commands or requests schemas by ID
- **THEN** only registered command IDs appear as commands, with each search hit listed once
- **AND** term hints respect exact command priority, domain filters, limits and truncation
- **AND** overview counts, ordered schema lookup, unknown IDs and raw enumeration follow the registry
- **AND** compact `tools/list` retains its four tools within 8,000 serialized bytes
