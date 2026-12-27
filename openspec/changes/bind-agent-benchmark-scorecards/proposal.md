## Why

The offline benchmark accepts a GUI label for a headless command run. Rescoring can replace a different manifest digest with the current one, yet cannot read the scorecard written by the live runner. Pooling the best attempt from several channels hides failures.

## What Changes

Use one versioned scorecard for recording and rescoring the frozen benchmark. Verify the manifest, run mode and channel before counting trials. Count attempts separately for each task and channel. Preserve each attempt in the human-readable report.

## Impact

This changes the Python benchmark CLI and its JSON format. Unversioned and older scores require a fresh run. Recounting recorded outcomes does not remeasure CAD artifacts or demonstrate native GUI automation. Fair comparison across products still requires controlled inputs, model and budget.
