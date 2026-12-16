# Show the current assembly check in the native inspector

## Why

A collision highlight alone cannot show a lid sitting above its seat. A result from an earlier configuration can also be mistaken for a check on the current assembly.

## What Changes

Provide an explicit Check assembly action for documents with active fit declarations. Display the findings returned by the shared command for the current tab and revision. Keep editing available for drafts and keep geometric queries out of the paint path.

## Impact

The native inspector uses the existing command and report state. No new file format, solver, or command is required.
