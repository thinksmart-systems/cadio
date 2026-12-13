## Why
Rebuilding a saved assembly with relative component links discards its folder. A valid local parameter edit can therefore refuse or read an unrelated component.

## What Changes
Carry the source folder and project boundary when rebuilding, including queued work. Use the file location for comparison and explicit recovery. Keep the existing traversal and missing-file checks.
