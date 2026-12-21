# Attach Alan to the launch document without submitting a prompt

## Why

A scripted design review needs to read the selected face and propose an edit in the same desktop document. The current mount starts only on a natural-language submission. A separate headless session has no access to that selection.

## What Changes

Allow an explicit launch option to start the existing Alan worker with the initial document as its origin. Keep lazy startup by default and submit no prompt on attachment.

## Impact

The desktop uses its existing application SDK, namespace and command dispatch. Session ownership and revision checks remain in force. No geometry, document or provider changes are required.
