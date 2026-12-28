## Why

A cutter ending exactly on a plate cap can remove the same material as a longer
cutter. A pristine plate rejects that cut before cell classification. Drilling a
separate hole first or using set difference already gives the intended pocket.

## What Changes

- Let cellular cut selection determine whether a flush tool removes material.
- Keep the existing drilling limits and reject contact without removal.
- Check the same result through document replay and STEP transfer.

## Impact

- Affected spec: cad-kernel.
- Affected code: cadio-kernel drilling admission and cadio-app command tests.
