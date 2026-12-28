## Why

A comparison checkpoint can retain a pass after deleting the only files that
would let a second reviewer reproduce it. Repeating generation can consume
budget and yield a different design.

## What changes

Keep the issued input, submitted files, fresh native export and requirements
beside local comparison checkpoints. Verify these files before resume, report
publication and offline regrading. Preserve known usage if capture fails.

## Impact

Only the comparison runner and its local evidence format change. Retained
designs use local disk and can be private. Existing checkpoints lack the
required evidence and cannot be resumed. Product files and APIs are unchanged.
