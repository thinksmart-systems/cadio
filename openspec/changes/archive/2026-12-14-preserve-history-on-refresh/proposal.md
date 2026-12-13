## Why

Refreshing a saved design unconditionally created an undo record, cleared redo, lost the authored Rust buffer and triggered an unsaved changes warning. Only adopt the worker's result as a new edit when the evaluated model or its authored inputs changed.
