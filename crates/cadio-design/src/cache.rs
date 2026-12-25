//! Bodies already built, keyed by what built them.
//!
//! A design source is the truth and a program is its projection, so a run that has not changed
//! a statement has no reason to build that statement's body again. This keeps each body a
//! feature built under a key made of the command, its parameters, the kernel's version and the
//! keys of the bodies it consumed — so a boolean whose tool changed misses, and one whose tool
//! did not hits. A key is the whole invalidation rule: nothing else is consulted.
//!
//! The cache is derived data. It lives under `$XDG_CACHE_HOME`, is never committed, and a
//! truncated, corrupt or unreadable entry is a miss rather than an answer.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
#[cfg(feature = "std-fs")]
use std::path::{Path, PathBuf};

use cadio_model::Body;

/// What a build did: the body, and how much of it the cache already held.
#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub body: Body,
    /// Features answered from the cache.
    pub reused: usize,
    /// Features whose body was built this run.
    pub rebuilt: usize,
}

impl Build {
    /// The line a builder prints so a run says how much it rebuilt.
    pub fn words(&self) -> String {
        format!(
            "built {} of {} features",
            self.rebuilt,
            self.rebuilt + self.reused
        )
    }
}

/// Where built bodies are kept between runs.
#[cfg(feature = "std-fs")]
#[derive(Clone, Debug)]
pub struct Cache {
    root: PathBuf,
    /// How many bodies are kept. A directory that grows without a bound is a directory someone
    /// forgets about; past this many, the ones written longest ago go.
    entries: usize,
}

/// How many bodies a cache keeps unless a caller says otherwise.
#[cfg(feature = "std-fs")]
pub const DEFAULT_ENTRIES: usize = 512;

#[cfg(feature = "std-fs")]
impl Cache {
    /// A cache in a directory of its own, keeping [`DEFAULT_ENTRIES`] bodies.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::with_capacity(root, DEFAULT_ENTRIES)
    }

    /// A cache that keeps at most `entries` bodies.
    pub fn with_capacity(root: impl Into<PathBuf>, entries: usize) -> Self {
        Self {
            root: root.into(),
            entries: entries.max(1),
        }
    }

    /// The project's cache: `$CADIO_BODY_CACHE`, else `$XDG_CACHE_HOME/cadio/bodies`, else
    /// `$HOME/.cache/cadio/bodies`.
    pub fn default_location() -> Option<Self> {
        if let Some(path) = std::env::var_os("CADIO_BODY_CACHE") {
            return Some(Self::new(path));
        }
        if let Some(root) = std::env::var_os("XDG_CACHE_HOME") {
            return Some(Self::new(Path::new(&root).join("cadio").join("bodies")));
        }
        std::env::var_os("HOME")
            .map(|home| Self::new(Path::new(&home).join(".cache").join("cadio").join("bodies")))
    }

    /// The directory this cache keeps its bodies in, which is also where a builder can put its
    /// own build artifacts so a project directory stays a source directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path(&self, key: u64) -> PathBuf {
        self.root.join(format!("{key:016x}.json"))
    }

    /// The body a key built, if the cache still holds one.
    pub(crate) fn get(&self, key: u64) -> Option<Body> {
        let text = std::fs::read_to_string(self.path(key)).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Hold the key while its body is built, so two processes do not build the same one.
    ///
    /// The entry itself is written to a temporary file and renamed, so a reader never sees half a
    /// body and a duplicate write is harmless; what the guard saves is the work. It is a file
    /// created exclusively beside the entry, waited on for a bounded time: a lock left behind by a
    /// killed process costs one build, and a cache may cost a build.
    pub(crate) fn guard(&self, key: u64) -> Guard {
        let path = self.root.join(format!("{key:016x}.lock"));
        let _ = std::fs::create_dir_all(&self.root);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Guard { path: Some(path) },
                // Held by another process: wait for it, then answer from what it wrote.
                Err(_) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => return Guard { path: None },
            }
        }
    }

    /// Keep a body under its key.
    pub(crate) fn put(&self, key: u64, body: &Body) {
        // A cache that cannot be written is a slow run, not a failed one; and a body is only
        // visible once it is whole, so a reader never sees half of one.
        if std::fs::create_dir_all(&self.root).is_err() {
            return;
        }
        let Ok(text) = serde_json::to_string(body) else {
            return;
        };
        let path = self.path(key);
        let temporary = path.with_extension("json.tmp");
        if std::fs::write(&temporary, text).is_ok() {
            let _ = std::fs::rename(&temporary, &path);
        }
        self.prune();
    }

    /// Keep the cache to its size, oldest first.
    ///
    /// "Oldest" is the file's own modification time — when the body was written — rather than
    /// when it was last read, so a body that keeps being used but is never rewritten can be
    /// dropped. That costs a rebuild on the next run and never a wrong answer, which is the
    /// trade a derived cache makes.
    fn prune(&self) {
        let mut written: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
        let Ok(dir) = std::fs::read_dir(&self.root) else {
            return;
        };
        for entry in dir.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            written.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), path));
        }
        if written.len() <= self.entries {
            return;
        }
        written.sort_by_key(|(written, _)| *written);
        let remove = written.len() - self.entries;
        for (_, path) in written.into_iter().take(remove) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Whether the cache holds nothing, which is where it starts.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many bodies the cache holds now, which is what its size bound is about.
    pub fn len(&self) -> usize {
        std::fs::read_dir(&self.root)
            .map(|dir| {
                dir.flatten()
                    .filter(|entry| {
                        entry
                            .path()
                            .extension()
                            .is_some_and(|extension| extension == "json")
                    })
                    .count()
            })
            .unwrap_or(0)
    }
}

/// A hash of this crate's sources, so a change to the lowering invalidates a cache even when
/// nobody bumped the version.
const BUILD: &str = env!("CADIO_BUILD");

/// The key of one feature's body: the kernel and the front end that build it — their versions and
/// the fingerprints of their sources — the command, its parameters, and the keys of the bodies it
/// consumed.
pub(crate) fn key(kernel: &str, parents: &[u64], command: &str, params: &serde_json::Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    "cadio-body/2".hash(&mut hasher);
    kernel.hash(&mut hasher);
    cadio_kernel::BUILD.hash(&mut hasher);
    env!("CARGO_PKG_VERSION").hash(&mut hasher);
    BUILD.hash(&mut hasher);
    command.hash(&mut hasher);
    // A parameter is read as the JSON it is written as, which is the same text the record holds.
    serde_json::to_string(params)
        .unwrap_or_default()
        .hash(&mut hasher);
    parents.hash(&mut hasher);
    hasher.finish()
}

/// A held key: the lock file is removed when the body has been written.
#[cfg(feature = "std-fs")]
pub(crate) struct Guard {
    path: Option<PathBuf>,
}

#[cfg(feature = "std-fs")]
impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}
