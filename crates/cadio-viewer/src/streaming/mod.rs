//! Pure-safe-Rust out-of-core assembly mesh streaming, bounded LRU caching, and hierarchical
//! spatial BVH frustum + screen-size LOD culling.
//!
//! Zero workspace or third-party dependencies, zero `unsafe`, zero `mmap`, and K0 deterministic
//! (`BTreeMap`-backed LRU and fixed-order BVH partitioning).

pub mod bvh;
pub mod cache;
pub mod codec;

pub use bvh::{
    BvhOccurrence, BvhQueryResult, FrustumPlane, FrustumPlanes, LodPolicy, StreamingBvh,
    VisibleOccurrence,
};
pub use cache::{CacheError, DiskMeshCache, DiskMeshCacheStats, MeshCacheKey};
pub use codec::{
    CADM_HEADER_BYTES, CADM_MAGIC, CADM_VERSION, CodecError, ContentDigest, decode_definition_mesh,
    encode_definition_mesh, hash_definition_mesh, hash_scene_entity, mesh_resident_bytes,
};
