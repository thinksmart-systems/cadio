## Why

A patch can import a different solid at acceptance when the STEP file changes but its path and the authored commands stay the same. The reviewed volume and the delivered part then disagree.

## What Changes

- Bind patch review digests to the bytes consumed by imports, including nested inputs. Preserve the authored document and its content digest.
- Let STEP readers parse a supplied snapshot so the caller can identify exactly what produced the geometry.

## Impact

- Affected specs: document-program
- Affected code: cadio-exchange STEP reading, cadio-app import, review and patch acceptance
