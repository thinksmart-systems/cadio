# Keep replay out of undo

Replaying a document with recording disabled still captured undo snapshots. Those snapshots contained evaluated features and an empty program. Undo immediately after Open could leave geometry on screen while the next save wrote zero records. Use the same recording boundary for undo checkpoints and authored commands. Preserve the live edit group and the single undo step for replacing an existing document.
