## Why

The typed task panel updated the model draft only on Return. Typing 2 mm and pressing Apply could silently commit the previous 1 mm distance.

## What Changes

Validate edits when the native text changes. Use the same task state for the preview and Apply, and block both while a field is incomplete.
