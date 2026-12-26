---
name: cadio
description: Operate Cadio via its mounted `/mnt/cadio` `aP` FileServer for deterministic B-Rep CAD modeling, inspection, viewport capture, and transactional plans.
---

# Cadio `/mnt/cadio` FileServer

Cadio mounts as a file-native `aP` FileServer at `/mnt/cadio`. When a Cadio desktop window is running, `cadiofs` proxies transparently to its live `cadio.ap.sock`; otherwise it opens a headless session (loading any `.cadio` file in `ALAN_FILESERVER_DATA_DIR` or starting empty).

## Synthetic Tree

| Path | Mode | Contents |
| --- | --- | --- |
| `/mnt/cadio/commands/catalog.json` | RO | Full authoritative command descriptors and JSON schemas |
| `/mnt/cadio/doc/revision` | RO | Current document revision integer + `\n` |
| `/mnt/cadio/doc/tree.json` | RO | Current feature tree (`observe.document`) |
| `/mnt/cadio/doc/report.json` | RO | Evaluated Model Report (`observe.report`: bodies, faces, volume, area) |
| `/mnt/cadio/view/capture.png` | RO | Deterministic renderer PNG capture (read-only; never bumps revision) |
| `/mnt/cadio/journal` | RO | Chronological JSONL audit log of every command carried |
| `/mnt/cadio/ctl` | RW | Write one `CtlRequest` JSON; read back `Response` JSON |
| `/mnt/cadio/plan/run` | RW | Write one transactional `Plan` JSON; read back `PlanReport` JSON |

## Workflow

1. **Discover schemas**: Read `/mnt/cadio/commands/catalog.json` before inventing command ids or parameter keys.
2. **Read current revision**: Read `/mnt/cadio/doc/revision` and pin every mutation with `"if_revision": <n>` so you never straddle a human edit.
3. **Single command (`/mnt/cadio/ctl`)**:
   ```json
   {"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5},"if_revision":0}
   ```
   Omit `allow_paths` to inherit the server ceiling, or pass an absolute subset to narrow it.
4. **Multi-step atomic plan (`/mnt/cadio/plan/run`)**:
   ```json
   {"if_revision":0,"steps":[{"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5}},{"id":"doc.cut_hole","params":{"id":"f1","radius":3}}]}
   ```
   A failing step rolls back automatically to the pre-plan revision; an intervening human edit preserves the human's work and returns `stale_revision`.
5. **Verify geometry**: Read `/mnt/cadio/doc/report.json` (and `/mnt/cadio/view/capture.png` when visual confirmation helps).
