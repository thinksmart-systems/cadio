## Why

A bore reconstructed the selected edges by sorting four corners in space. A through rod rejected the same rounds even when neither tool touched the selected edges. Position and output edge numbers cannot establish which edge survived.

## What Changes

Keep the selected stock edges in sketch order. Follow their incident faces through the cellular operation and require a unique resulting edge for each selection. Apply the round on that boundary or refuse the edit atomically. Remove the four-corner recovery path.

## Impact

- Affected specs: document-program
- Affected code: model topology journal, kernel adjacency and machining operations, app recipe replay
