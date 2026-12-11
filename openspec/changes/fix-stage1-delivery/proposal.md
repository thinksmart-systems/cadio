# Correct Stage 1 part exchange, assembly placement and drawing delivery

## Why

A STEP single part can contain a solid that an independent reader cannot reach from a product. Placing a linked sub-assembly can count a child twice and lose its parent's placement. A drawing can publish a diameter measured on a straight edge. Tapered parts can transfer as open shells when a reader mishandles signed cone angles, and drawing commands were omitted from the saved document program.

## What Changes

- Associate the single-part STEP product with its B-Rep shape representation, including for an unannotated part. Apply the same association to every assembly product so an independent reader can reach and place its children.
- Apply a linked occurrence's quantity and rigid placement once per level, including after replay and reload.
- Write cone axes and their trimming curves in a STEP parametrization with positive semi-angles.
- Persist authored drawing operations through the document program.
- Measure an associative diameter only on eligible circular geometry and refuse incompatible targets before updating the drawing.

## Impact

The public command parameters stay unchanged. Linked and imported STEP occurrences retain their source product identity and complete placement. Regression tests exercise public export, linking and drawing operations. A separate test program reads exported STEP files with Open CASCADE. Cadio itself has no dependency on that reader.
