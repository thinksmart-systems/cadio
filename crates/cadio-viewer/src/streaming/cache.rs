//! Pure-safe-Rust content-addressed on-disk mesh cache with deterministic `BTreeMap` LRU eviction.
//!
//! Zero `unsafe`, zero `mmap`, zero third-party dependencies. Uses `std::fs::File` + `BufReader` /
//! `BufWriter` with atomic temp-file writes and SHA-256 checksum verification on readback.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use crate::instancing::{DefinitionId, DefinitionMesh, LodTier};

use super::codec::{
    ContentDigest, decode_definition_mesh, encode_definition_mesh, mesh_resident_bytes,
};

/// Canonical key identifying one cached `(DefinitionId, ContentDigest, LodTier)` mesh entry.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MeshCacheKey {
    pub definition_id: DefinitionId,
    pub digest: ContentDigest,
    pub lod: LodTier,
}

impl MeshCacheKey {
    pub fn new(definition_id: DefinitionId, digest: ContentDigest, lod: LodTier) -> Self {
        Self {
            definition_id,
            digest,
            lod,
        }
    }
}

/// Deterministic telemetry counters for [`DiskMeshCache`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskMeshCacheStats {
    pub resident_entries: usize,
    pub resident_bytes: usize,
    pub peak_resident_bytes: usize,
    pub max_resident_bytes: usize,
    pub eviction_count: u64,
    pub disk_read_count: u64,
    pub disk_write_count: u64,
    pub cache_hit_ram_count: u64,
    pub cache_hit_disk_count: u64,
    pub corrupt_recovery_count: u64,
    pub regeneration_count: u64,
}

/// Errors returned by [`DiskMeshCache`] I/O or configuration operations.
#[derive(Debug)]
pub enum CacheError {
    InvalidBudget,
    Io { path: PathBuf, source: io::Error },
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CacheError::InvalidBudget => {
                write!(f, "DiskMeshCache max_resident_bytes must be greater than 0")
            }
            CacheError::Io { path, source } => {
                write!(
                    f,
                    "DiskMeshCache I/O error at `{}`: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for CacheError {}

struct ResidentEntry {
    mesh: DefinitionMesh,
    bytes: usize,
    last_used_tick: u64,
    pinned: bool,
}

/// Content-addressed on-disk mesh cache with a deterministic `BTreeMap`-backed LRU resident budget.
pub struct DiskMeshCache {
    cache_dir: PathBuf,
    max_resident_bytes: usize,
    resident: BTreeMap<MeshCacheKey, ResidentEntry>,
    lru_order: BTreeMap<(u64, MeshCacheKey), ()>,
    clock: u64,
    stats: DiskMeshCacheStats,
}

impl DiskMeshCache {
    /// Create or open a content-addressed mesh cache in `cache_dir` bounded to `max_resident_bytes`.
    pub fn new(
        cache_dir: impl Into<PathBuf>,
        max_resident_bytes: usize,
    ) -> Result<Self, CacheError> {
        if max_resident_bytes == 0 {
            return Err(CacheError::InvalidBudget);
        }
        let cache_dir = cache_dir.into();
        fs::create_dir_all(&cache_dir).map_err(|source| CacheError::Io {
            path: cache_dir.clone(),
            source,
        })?;
        Ok(Self {
            cache_dir,
            max_resident_bytes,
            resident: BTreeMap::new(),
            lru_order: BTreeMap::new(),
            clock: 0,
            stats: DiskMeshCacheStats {
                max_resident_bytes,
                ..DiskMeshCacheStats::default()
            },
        })
    }

    /// Directory where `.cadm` cache files are stored.
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Configured resident RAM byte budget.
    pub fn max_resident_bytes(&self) -> usize {
        self.max_resident_bytes
    }

    /// Update the resident byte budget and immediately evict unpinned LRU entries if needed.
    pub fn set_max_resident_bytes(&mut self, max_resident_bytes: usize) -> Result<(), CacheError> {
        if max_resident_bytes == 0 {
            return Err(CacheError::InvalidBudget);
        }
        self.max_resident_bytes = max_resident_bytes;
        self.stats.max_resident_bytes = max_resident_bytes;
        self.evict_for_additional_bytes(0, None);
        Ok(())
    }

    /// Deterministic on-disk path for `(digest, lod)`.
    pub fn disk_path(&self, digest: ContentDigest, lod: LodTier) -> PathBuf {
        let lod_tag = match lod {
            LodTier::Coarse => "coarse",
            LodTier::Medium => "medium",
            LodTier::Fine => "fine",
        };
        self.cache_dir
            .join(format!("{}_{}.cadm", digest.to_hex(), lod_tag))
    }

    /// Current deterministic cache telemetry snapshot.
    pub fn stats(&self) -> DiskMeshCacheStats {
        self.stats
    }

    /// Deterministic sorted list of currently resident cache keys.
    pub fn resident_keys(&self) -> Vec<MeshCacheKey> {
        self.resident.keys().cloned().collect()
    }

    /// Check whether `key` is currently resident in RAM (does not update LRU recency).
    pub fn contains_resident(&self, key: &MeshCacheKey) -> bool {
        self.resident.contains_key(key)
    }

    /// Pin a resident entry so LRU eviction skips it until unpinned.
    pub fn pin(&mut self, key: &MeshCacheKey) {
        if let Some(entry) = self.resident.get_mut(key) {
            entry.pinned = true;
        }
    }

    /// Unpin a resident entry so it becomes eligible for LRU eviction again.
    pub fn unpin(&mut self, key: &MeshCacheKey) {
        if let Some(entry) = self.resident.get_mut(key) {
            entry.pinned = false;
        }
    }

    /// Unpin every resident entry (e.g., at the end of a rendered frame).
    pub fn unpin_all(&mut self) {
        for entry in self.resident.values_mut() {
            entry.pinned = false;
        }
    }

    /// Evict every unpinned resident entry from RAM while retaining on-disk `.cadm` files.
    pub fn evict_all_unpinned(&mut self) {
        let keys: Vec<MeshCacheKey> = self
            .resident
            .iter()
            .filter(|(_, entry)| !entry.pinned)
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            self.remove_resident(&key);
        }
    }

    /// Evict least-recently-used unpinned entries until `resident_bytes <= target_bytes`
    /// (retaining on-disk `.cadm` files for fast deterministic reload).
    pub fn shrink_resident_to(&mut self, target_bytes: usize) {
        while self.stats.resident_bytes > target_bytes {
            let victim = self
                .lru_order
                .keys()
                .find(|(_, candidate)| {
                    self.resident
                        .get(candidate)
                        .is_some_and(|entry| !entry.pinned)
                })
                .map(|(_, k)| k.clone());
            let Some(victim_key) = victim else {
                break;
            };
            self.remove_resident(&victim_key);
        }
    }

    /// Return a resident mesh if present; otherwise load from disk (verifying its SHA-256 checksum)
    /// or invoke `build_fn` deterministically and persist atomically to disk.
    pub fn get_or_load<F>(
        &mut self,
        key: &MeshCacheKey,
        build_fn: F,
    ) -> Result<&DefinitionMesh, CacheError>
    where
        F: FnOnce() -> DefinitionMesh,
    {
        if self.resident.contains_key(key) {
            self.touch(key);
            self.stats.cache_hit_ram_count += 1;
            return self
                .resident
                .get(key)
                .map(|entry| &entry.mesh)
                .ok_or(CacheError::InvalidBudget);
        }

        let path = self.disk_path(key.digest, key.lod);
        if path.exists() {
            match read_and_verify_mesh(&path, key) {
                Ok(mesh) => {
                    self.stats.disk_read_count += 1;
                    self.stats.cache_hit_disk_count += 1;
                    self.insert_resident(key.clone(), mesh);
                    return self
                        .resident
                        .get(key)
                        .map(|entry| &entry.mesh)
                        .ok_or(CacheError::InvalidBudget);
                }
                Err(_) => {
                    // Corrupt, truncated, or mismatched cache entry: clean up and regenerate.
                    self.stats.corrupt_recovery_count += 1;
                    let _ = fs::remove_file(&path);
                }
            }
        }

        let mesh = build_fn();
        self.stats.regeneration_count += 1;
        self.write_atomic(&path, &mesh)?;
        self.stats.disk_write_count += 1;
        self.insert_resident(key.clone(), mesh);
        self.resident
            .get(key)
            .map(|entry| &entry.mesh)
            .ok_or(CacheError::InvalidBudget)
    }

    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }

    fn touch(&mut self, key: &MeshCacheKey) {
        let tick = self.next_tick();
        if let Some(entry) = self.resident.get_mut(key) {
            let old_tick = entry.last_used_tick;
            self.lru_order.remove(&(old_tick, key.clone()));
            entry.last_used_tick = tick;
            self.lru_order.insert((tick, key.clone()), ());
        }
    }

    fn insert_resident(&mut self, key: MeshCacheKey, mesh: DefinitionMesh) {
        let bytes = mesh_resident_bytes(&mesh);
        self.evict_for_additional_bytes(bytes, Some(&key));
        let tick = self.next_tick();
        if let Some(prev) = self.resident.remove(&key) {
            self.lru_order.remove(&(prev.last_used_tick, key.clone()));
            self.stats.resident_bytes = self.stats.resident_bytes.saturating_sub(prev.bytes);
        }
        self.lru_order.insert((tick, key.clone()), ());
        self.resident.insert(
            key,
            ResidentEntry {
                mesh,
                bytes,
                last_used_tick: tick,
                pinned: false,
            },
        );
        self.stats.resident_bytes = self.stats.resident_bytes.saturating_add(bytes);
        self.stats.resident_entries = self.resident.len();
        if self.stats.resident_bytes > self.stats.peak_resident_bytes {
            self.stats.peak_resident_bytes = self.stats.resident_bytes;
        }
    }

    fn evict_for_additional_bytes(
        &mut self,
        additional_bytes: usize,
        protect: Option<&MeshCacheKey>,
    ) {
        while self.stats.resident_bytes.saturating_add(additional_bytes) > self.max_resident_bytes {
            let victim = self
                .lru_order
                .keys()
                .find(|(_, candidate)| {
                    if protect.is_some_and(|p| p == candidate) {
                        return false;
                    }
                    self.resident
                        .get(candidate)
                        .is_some_and(|entry| !entry.pinned)
                })
                .map(|(_, k)| k.clone());
            let Some(victim_key) = victim else {
                break;
            };
            self.remove_resident(&victim_key);
        }
    }

    fn remove_resident(&mut self, key: &MeshCacheKey) {
        if let Some(removed) = self.resident.remove(key) {
            self.lru_order
                .remove(&(removed.last_used_tick, key.clone()));
            self.stats.resident_bytes = self.stats.resident_bytes.saturating_sub(removed.bytes);
            self.stats.resident_entries = self.resident.len();
            self.stats.eviction_count += 1;
        }
    }

    fn write_atomic(&mut self, final_path: &Path, mesh: &DefinitionMesh) -> Result<(), CacheError> {
        let encoded = encode_definition_mesh(mesh);
        let tick = self.next_tick();
        let pid = std::process::id();
        let tmp_name = format!(
            ".{}.{}.{}.tmp",
            final_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("mesh"),
            pid,
            tick
        );
        let tmp_path = self.cache_dir.join(tmp_name);
        {
            let file = File::create(&tmp_path).map_err(|source| CacheError::Io {
                path: tmp_path.clone(),
                source,
            })?;
            let mut writer = BufWriter::new(file);
            writer
                .write_all(&encoded)
                .and_then(|()| writer.flush())
                .map_err(|source| CacheError::Io {
                    path: tmp_path.clone(),
                    source,
                })?;
        }
        fs::rename(&tmp_path, final_path).map_err(|source| {
            let _ = fs::remove_file(&tmp_path);
            CacheError::Io {
                path: final_path.to_path_buf(),
                source,
            }
        })?;
        Ok(())
    }
}

fn read_and_verify_mesh(
    path: &Path,
    expected_key: &MeshCacheKey,
) -> Result<DefinitionMesh, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let mesh = decode_definition_mesh(&buf).map_err(|e| e.to_string())?;
    if mesh.definition_id != expected_key.definition_id || mesh.lod != expected_key.lod {
        return Err("cached mesh metadata does not match requested key".to_owned());
    }
    Ok(mesh)
}
