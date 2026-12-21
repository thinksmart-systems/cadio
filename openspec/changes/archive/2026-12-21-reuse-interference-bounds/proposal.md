## Why

Checking 40 placed parts measures 780 pairs. Building the same face bounds twice per pair repeats the broad phase 1,560 times and makes the 40,080-face workflow exceed its time limit.

## What Changes

The kernel offers a batch iterator with one face index per placed body and tolerance for the duration of a check. Design rules consume every result in the original order. Individual checks and batches use the same gap, intersection and fallback logic.
