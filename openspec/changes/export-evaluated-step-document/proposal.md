# Make implicit STEP export cover the evaluated document

## Why

A document with several independent solids and no occurrences silently writes only the selected or last feature. This loses three bodies from the stepped shaft and one from the L-bracket.

## What Changes

Route an unnamed export through the evaluated parts used for linked documents. Write one standalone part as a part and multiple parts as an assembly with their placements. Preserve explicitly named local part export. File creation alone does not certify assembly fit.
