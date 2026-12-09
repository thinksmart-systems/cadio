# A body already built is not built again

The source is the truth and the program is its projection, so a run that has not changed a
statement has no reason to build that statement's body again. That is P2: an edit late in a long
program does not re-evaluate the untouched prefix. This records the key, where the cache lives,
and what it deliberately does not cover.

## Decision

**The key is the whole invalidation rule.** A feature's body is cached under

```
cadio-body/2 · kernel VERSION · kernel BUILD · design VERSION · design BUILD · command · params ·
parent keys
```

`BUILD` is a hash of each crate's own sources, emitted by a `build.rs`: a version is bumped on
purpose and geometry code changes without one, so the key carries both. Without it a change to the
builder went unnoticed and a stale body was answered — which is how a fixture reported the volume
of the body it used to build.

where the parent keys are the keys of the bodies the command consumed — two for a boolean, one
for a fillet, none for a command that builds from its own parameters. So a boolean whose tool
changed misses because its parent missed, and one whose tool did not is answered without being
built. Nothing else is consulted: no timestamps, no file mtimes, no dependency graph.

**The cache is derived data and lives outside the source, and it is bounded.**
`$CADIO_BODY_CACHE`, else `$XDG_CACHE_HOME/cadio/bodies`, else `~/.cache/cadio/bodies`. The host names the directory for a
project it opens (`design.open` takes `cache`), so a test can isolate one and a shell can point
at a project's own directory. Nothing derived is committed, and `cadio init` writes none.

**A bad entry is a miss, not an answer.** Reading is `serde_json::from_str::<Body>` on a file
that names its key, and any failure — truncated, corrupt, built by another kernel — is treated as
absent. Writing goes to a temporary file and renames, so a reader never sees half a body.

**A placement is not part of the key.** Where a part sits is not how its body is built; moving a
part costs nothing and the body comes back placed.

## Why

- **The count is the claim.** A run prints `built 1 of 120 features`, which is the prefix
  argument in one line and is what a test can assert. Wall-clock time is a poor witness here: it
  is dominated by cargo recompiling the edited crate, not by geometry.
- **Parents, not output comparisons.** Comparing built bodies to decide whether to reuse them
  would build them, which is the work being avoided.
- **One entry per statement, keyed by what built it.** Two statements with identical parameters
  share an entry, which is correct and was observed: a 120-statement program with a repeated
  width builds 119 of them on a cold run.

**The cache has a size.** It keeps [`DEFAULT_ENTRIES`](../../crates/cadio-design/src/cache.rs) bodies, and a caller that opens a project
with its own directory may set another bound. Past the bound the bodies written longest ago go:
"oldest" is when the body was written, not when it was last read, so a body that keeps being used
but is never rewritten can be dropped. That costs one rebuild on the next run and never a wrong
answer — the key is still the whole invalidation rule. Pruning happens after a write, so the bound
holds after every write rather than only at the end.

## What it does not cover

- The hash is `DefaultHasher`: stable within one toolchain and one machine, and not promised
  across Rust versions. A cache directory carried between toolchains is a set of misses, not
  wrong answers, because the key carries both crate versions — but the guarantee rests on that,
  not on the hasher.
- Two processes writing one key at once rely on the rename, not on a lock.
- A parameter a command carries but its body does not read — `width` and `height` on
  `doc.create_profile`, which the design source leaves to the points — is in the key, so changing
  it misses and rebuilds the same body. That is a wasted rebuild, never a stale answer.
- Eviction is by write time rather than by use, so the bound is a FIFO rather than an LRU. A
  directory that is read far more than it is written can drop a body it is still using, and the
  next run rebuilds it.
