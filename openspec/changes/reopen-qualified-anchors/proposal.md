## Why

The typed design path emits qualified feature identities. Saving a replayed slider assembly succeeds, yet opening the resulting document refuses its first anchor on the part-qualified stock. Stripping the anchor would lose the reference needed to identify geometry after an edit.

## What Changes

Accept qualified feature paths and indexed occurrences in signature anchors. Validate each path segment. Preserve the exact identifier, the entity signature and all existing duplicate checks.

## Impact

This fixes the reader for identities that the writer already emits. It needs no migration, schema change or alternate representation.

Use the same document component check for typed feature and assembly names. A name containing whitespace used to split a saved record into extra fields. Reject it before applying the source.
