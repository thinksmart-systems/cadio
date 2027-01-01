## Context

The [palette](../../../crates/cadio-app/src/shell_nsh/controls/palette.rs)
builds executable rows from command metadata. Compact MCP also projects the
registry, but its catalog adapter has no live view of feature packages.
Only the session can confirm a [registered feature type](../../../crates/cadio-app/src/session/builtin/custom_features.rs)
or inspect the current solid. ADR 0042 places that join in the application.

## Goals / Non-Goals

Let people and agents compare the same shapes, discover an existing operation
and inspect an example without editing the active document. Start with screw
seats and extend the same path to slots, bosses and fillets. Exclude free-form
command generation, automatic feature reconstruction, new kernel coverage and
a separate dictionary workspace.

## Decisions

### Keep words local and resolve actions late

Store a small set of stable concept keys, English and Simplified Chinese names,
short definitions, phrases, example references and optional links to command
IDs, feature type IDs and recognition kinds. Keep UI types out of the session.
Prefer exact names and curated phrases over token matches. Break ties by key.
Explicitly encode unresolved alternatives such as flat versus conical seats.
A missing implementation must never break a tie in favor of an available one.

Use one read-only registry command, `observe.find_terms`, for structured results.
A query can name a term, a phrase or an exact recognition kind. Keep the
answer small by referring to the existing schemas and examples. Resolve type
IDs from the same session data as `doc.list_custom_features`. Retain a reason
when a route is absent. The current selection, revision and parameters still
need validation at execution time.

A `cmd_catalog` text search can direct the caller to this observation using an
ordinary command summary. This keeps live feature details out of the static
adapter and avoids a fifth compact tool. The palette shows the same term
matches separately from its executable rows. Selecting a suggestion inspects
it. Applying a feature requires an explicit, separate action.

The [counterbore builder](../../../crates/cadio-design/src/custom_feature/builtins.rs)
positions the recess from half the supplied plate thickness. Scope the
handoff to stock centered on Z with its upper face normal to +Z. Check
placement and thickness against the target before proposing parameters.
An agent can inspect the same conditions through `observe.facts`.

### Make the distinction visible and measurable

Use independently authored Rust designs or document programs. Evaluate each
in a disposable session, identify the relevant faces on the resulting body
and derive the view and highlights there. Never reuse example entity IDs in
the live document. For a live selection, intersect the selected faces with
the current body's `observe.recognize_features` results. Resolve matching
kinds back to terms. Keep multiple matches visible and invalidate the result
when the document, body or revision changes.

| Family | Pilot contrast | Evidence |
| --- | --- | --- |
| Holes | Through, blind, counterbore, countersink | Exit or floor, annular shoulder or conical seat. A conical example alone grants no dedicated creation or recognition route. |
| Slots | Round-ended through slot and rectangular opening | Same overall length and width, different end walls. A swept tool alone leaves the stock uncut. |
| Bosses | Solid boss and hollow mounting boss | Material joined to the plate. The mounting bore stops at the plate. |
| Fillets | Convex top rim and concave root | Same radius on distinct edges of one boss. |

### Keep the benchmark comparable

Use a separate versioned pilot with independently written prompts, expected
measurements and tolerances. [The frozen task](../../../scripts/agent-bench/tasks.json)
`np_08_counterbored_block` cuts a single Ø10 through bore in 12 mm stock.
Its title cannot certify a shoulder. Retain the original task and use a
genuine stepped section in the pilot. Report offline replay and live agent
attempts separately under the [benchmark rules](../../../scripts/agent-bench/README.md).

## Risks / Trade-offs

Curated phrasing misses paraphrases. Record misses per language and exercise
held-out descriptions before expanding the index. A package may disappear
between lookup and use. Recheck its schema and refuse stale references.
A plausible preview can hide a wrong cut. Verify solids independently of
rendering and search rank.
