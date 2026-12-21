## Why

A failed inversion currently counts as complete coverage of a spline patch. On a regular sheet this can double the reported area of a solid. A narrow knot interval and a long winding patch both expose the error.

## What changes

Project the spatial boundary using seeds in each knot span and account for its fit under the existing exchange tolerance limits. Measure the covered part of an open parameter chart by integrating signed strips bounded by the projected trim. Keep periodic charts and polar caps on their own integration paths.
