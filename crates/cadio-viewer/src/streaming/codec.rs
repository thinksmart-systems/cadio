//! Pure-`std`, zero-`unsafe` deterministic binary mesh codec (`CADM`) and SHA-256 content digest.
//!
//! `cadio-viewer` has zero workspace and zero third-party dependencies (`scripts/rust-dependency-baseline.txt`).
//! All binary serialization and integrity hashing here uses pure Rust standard library primitives.

use std::fmt;

use crate::frame::{SceneBand, SceneCurve, SceneEntity};
use crate::instancing::{DefinitionId, DefinitionMesh, LocalEdgeSegment, LocalFaceVertex, LodTier};
use crate::maths::{Bounds, Vec3};

/// Four-byte magic header for Cadio out-of-core mesh cache files.
pub const CADM_MAGIC: [u8; 4] = *b"CADM";
/// Current binary wire format version for `CADM` cache files.
pub const CADM_VERSION: u32 = 1;
/// Fixed header size in bytes: `magic(4) + version(4) + payload_len(4) + sha256(32)`.
pub const CADM_HEADER_BYTES: usize = 44;

/// 256-bit deterministic SHA-256 content digest used for content-addressed disk caching and
/// payload integrity verification.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentDigest(pub [u8; 32]);

impl ContentDigest {
    /// Compute the FIPS 180-4 SHA-256 digest of `data` using pure safe Rust.
    pub fn sha256(data: &[u8]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(data);
        Self(hasher.finalize())
    }

    /// Lowercase 64-character hexadecimal string representation.
    pub fn to_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for byte in self.0 {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
        out
    }

    /// Parse a 64-character hexadecimal string into a [`ContentDigest`].
    pub fn from_hex(hex: &str) -> Option<Self> {
        let bytes = hex.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, slot) in out.iter_mut().enumerate() {
            let hi = hex_nibble(bytes[i * 2])?;
            let lo = hex_nibble(bytes[i * 2 + 1])?;
            *slot = (hi << 4) | lo;
        }
        Some(Self(out))
    }
}

impl fmt::Debug for ContentDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContentDigest({})", self.to_hex())
    }
}

impl fmt::Display for ContentDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Errors produced when decoding a `CADM` binary mesh payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    Truncated,
    InvalidMagic([u8; 4]),
    UnsupportedVersion(u32),
    PayloadLengthMismatch { expected: usize, actual: usize },
    ChecksumMismatch,
    MalformedPayload(&'static str),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodecError::Truncated => write!(f, "CADM mesh payload is truncated"),
            CodecError::InvalidMagic(m) => {
                write!(f, "CADM invalid magic header: {:02x?}", m)
            }
            CodecError::UnsupportedVersion(v) => {
                write!(f, "CADM unsupported format version: {v}")
            }
            CodecError::PayloadLengthMismatch { expected, actual } => {
                write!(
                    f,
                    "CADM payload length mismatch (expected {expected} bytes, got {actual})"
                )
            }
            CodecError::ChecksumMismatch => {
                write!(f, "CADM SHA-256 payload checksum verification failed")
            }
            CodecError::MalformedPayload(reason) => {
                write!(f, "CADM malformed mesh payload: {reason}")
            }
        }
    }
}

impl std::error::Error for CodecError {}

/// Canonical byte representation of `f32`, collapsing `-0.0` into `+0.0` for K0 determinism.
#[inline]
fn canonical_f32_bits(v: f32) -> u32 {
    if v == 0.0 {
        0.0_f32.to_bits()
    } else {
        v.to_bits()
    }
}

/// Deterministic resident memory footprint estimate (in bytes) of one [`DefinitionMesh`].
pub fn mesh_resident_bytes(mesh: &DefinitionMesh) -> usize {
    std::mem::size_of::<DefinitionMesh>()
        + mesh.definition_id.as_str().len()
        + mesh.face_vertices.len() * std::mem::size_of::<LocalFaceVertex>()
        + mesh.edge_segments.len() * std::mem::size_of::<LocalEdgeSegment>()
}

/// Compute the deterministic content digest of an already-tessellated [`DefinitionMesh`].
pub fn hash_definition_mesh(mesh: &DefinitionMesh) -> ContentDigest {
    let payload = encode_payload(mesh);
    ContentDigest::sha256(&payload)
}

/// Compute a deterministic content digest for a local-space [`SceneEntity`] definition at `(def_id, lod)`.
///
/// Identical local geometry always yields the exact same digest across sessions and platforms.
pub fn hash_scene_entity(
    definition_id: &DefinitionId,
    lod: LodTier,
    entity: &SceneEntity,
) -> ContentDigest {
    let mut h = Sha256::new();
    h.update(b"CADIO_DEF_V1");
    h.update(&(definition_id.as_str().len() as u32).to_le_bytes());
    h.update(definition_id.as_str().as_bytes());
    h.update(&[lod_to_byte(lod), u8::from(entity.closed)]);

    h.update(&(entity.faces.len() as u32).to_le_bytes());
    for (idx, ring) in entity.faces.iter().enumerate() {
        let owner = entity.face_owners.get(idx).copied().unwrap_or(idx) as u32;
        h.update(&owner.to_le_bytes());
        h.update(&(ring.len() as u32).to_le_bytes());
        for p in ring {
            hash_vec3(&mut h, *p);
        }
        if let Some(Some((origin, dir))) = entity.face_axes.get(idx) {
            h.update(&[1]);
            hash_vec3(&mut h, *origin);
            hash_vec3(&mut h, *dir);
        } else {
            h.update(&[0]);
        }
    }

    h.update(&(entity.bands.len() as u32).to_le_bytes());
    for (idx, band) in entity.bands.iter().enumerate() {
        let owner = entity.band_owners.get(idx).copied().unwrap_or(idx) as u32;
        h.update(&owner.to_le_bytes());
        hash_band(&mut h, band);
    }

    h.update(&(entity.edges.len() as u32).to_le_bytes());
    for (idx, curve) in entity.edges.iter().enumerate() {
        let owner = entity.edge_owners.get(idx).copied().unwrap_or(0) as u32;
        h.update(&owner.to_le_bytes());
        hash_curve(&mut h, curve);
    }

    ContentDigest(h.finalize())
}

fn hash_vec3(h: &mut Sha256, v: Vec3) {
    h.update(&canonical_f32_bits(v.x).to_le_bytes());
    h.update(&canonical_f32_bits(v.y).to_le_bytes());
    h.update(&canonical_f32_bits(v.z).to_le_bytes());
}

fn hash_band(h: &mut Sha256, band: &SceneBand) {
    hash_vec3(h, band.low);
    h.update(&canonical_f32_bits(band.low_radius).to_le_bytes());
    hash_vec3(h, band.high);
    h.update(&canonical_f32_bits(band.high_radius).to_le_bytes());
    hash_vec3(h, band.normal);
    h.update(&canonical_f32_bits(band.start).to_le_bytes());
    h.update(&canonical_f32_bits(band.span).to_le_bytes());
    h.update(&[u8::from(band.outward)]);
}

fn hash_curve(h: &mut Sha256, curve: &SceneCurve) {
    match *curve {
        SceneCurve::Line { from, to } => {
            h.update(&[0]);
            hash_vec3(h, from);
            hash_vec3(h, to);
        }
        SceneCurve::Arc {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            h.update(&[1]);
            hash_vec3(h, centre);
            hash_vec3(h, normal);
            h.update(&canonical_f32_bits(radius).to_le_bytes());
            h.update(&canonical_f32_bits(start).to_le_bytes());
            h.update(&canonical_f32_bits(span).to_le_bytes());
        }
        SceneCurve::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            h.update(&[2]);
            hash_vec3(h, centre);
            hash_vec3(h, normal);
            hash_vec3(h, x_axis);
            h.update(&canonical_f32_bits(major).to_le_bytes());
            h.update(&canonical_f32_bits(minor).to_le_bytes());
            h.update(&canonical_f32_bits(start).to_le_bytes());
            h.update(&canonical_f32_bits(span).to_le_bytes());
        }
    }
}

fn lod_to_byte(lod: LodTier) -> u8 {
    match lod {
        LodTier::Coarse => 0,
        LodTier::Medium => 1,
        LodTier::Fine => 2,
    }
}

fn lod_from_byte(byte: u8) -> Result<LodTier, CodecError> {
    match byte {
        0 => Ok(LodTier::Coarse),
        1 => Ok(LodTier::Medium),
        2 => Ok(LodTier::Fine),
        _ => Err(CodecError::MalformedPayload("unknown LodTier tag")),
    }
}

fn encode_payload(mesh: &DefinitionMesh) -> Vec<u8> {
    let def_bytes = mesh.definition_id.as_str().as_bytes();
    let payload_cap = 4
        + def_bytes.len()
        + 2
        + 24
        + 4
        + mesh.face_vertices.len() * 28
        + 4
        + mesh.edge_segments.len() * 32;
    let mut payload = Vec::with_capacity(payload_cap);

    payload.extend_from_slice(&(def_bytes.len() as u32).to_le_bytes());
    payload.extend_from_slice(def_bytes);
    payload.push(lod_to_byte(mesh.lod));
    payload.push(u8::from(mesh.closed));

    for v in [
        mesh.local_bounds.min.x,
        mesh.local_bounds.min.y,
        mesh.local_bounds.min.z,
        mesh.local_bounds.max.x,
        mesh.local_bounds.max.y,
        mesh.local_bounds.max.z,
    ] {
        payload.extend_from_slice(&canonical_f32_bits(v).to_le_bytes());
    }

    payload.extend_from_slice(&(mesh.face_vertices.len() as u32).to_le_bytes());
    for v in &mesh.face_vertices {
        for c in v.position {
            payload.extend_from_slice(&canonical_f32_bits(c).to_le_bytes());
        }
        for c in v.normal {
            payload.extend_from_slice(&canonical_f32_bits(c).to_le_bytes());
        }
        payload.extend_from_slice(&v.face_owner.to_le_bytes());
    }

    payload.extend_from_slice(&(mesh.edge_segments.len() as u32).to_le_bytes());
    for seg in &mesh.edge_segments {
        for c in seg.start {
            payload.extend_from_slice(&canonical_f32_bits(c).to_le_bytes());
        }
        for c in seg.end {
            payload.extend_from_slice(&canonical_f32_bits(c).to_le_bytes());
        }
        payload.extend_from_slice(&seg.face_owner.to_le_bytes());
        payload.extend_from_slice(&seg.edge_owner.to_le_bytes());
    }

    payload
}

/// Encode a [`DefinitionMesh`] into deterministic little-endian `CADM` wire format with SHA-256 checksum.
pub fn encode_definition_mesh(mesh: &DefinitionMesh) -> Vec<u8> {
    let payload = encode_payload(mesh);
    let digest = ContentDigest::sha256(&payload);
    let mut out = Vec::with_capacity(CADM_HEADER_BYTES + payload.len());
    out.extend_from_slice(&CADM_MAGIC);
    out.extend_from_slice(&CADM_VERSION.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&digest.0);
    out.extend_from_slice(&payload);
    out
}

/// Decode and integrity-verify a `CADM` binary buffer back into a [`DefinitionMesh`].
pub fn decode_definition_mesh(bytes: &[u8]) -> Result<DefinitionMesh, CodecError> {
    if bytes.len() < CADM_HEADER_BYTES {
        return Err(CodecError::Truncated);
    }
    let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
    if magic != CADM_MAGIC {
        return Err(CodecError::InvalidMagic(magic));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != CADM_VERSION {
        return Err(CodecError::UnsupportedVersion(version));
    }
    let expected_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let payload = &bytes[CADM_HEADER_BYTES..];
    if payload.len() != expected_len {
        return Err(CodecError::PayloadLengthMismatch {
            expected: expected_len,
            actual: payload.len(),
        });
    }
    let stored_digest = &bytes[12..CADM_HEADER_BYTES];
    let computed_digest = ContentDigest::sha256(payload);
    if computed_digest.0.as_slice() != stored_digest {
        return Err(CodecError::ChecksumMismatch);
    }

    let mut cur = ByteCursor::new(payload);
    let def_len = cur.read_u32()? as usize;
    let def_slice = cur.read_bytes(def_len)?;
    let def_str = std::str::from_utf8(def_slice)
        .map_err(|_| CodecError::MalformedPayload("non-UTF-8 definition_id"))?;
    let lod = lod_from_byte(cur.read_u8()?)?;
    let closed_byte = cur.read_u8()?;
    let closed = match closed_byte {
        0 => false,
        1 => true,
        _ => return Err(CodecError::MalformedPayload("invalid closed flag byte")),
    };

    let min = Vec3::new(cur.read_f32()?, cur.read_f32()?, cur.read_f32()?);
    let max = Vec3::new(cur.read_f32()?, cur.read_f32()?, cur.read_f32()?);
    if !min.is_finite() || !max.is_finite() {
        return Err(CodecError::MalformedPayload("non-finite local_bounds"));
    }
    let local_bounds = Bounds::new(min, max);

    let face_count = cur.read_u32()? as usize;
    if cur.remaining() < face_count.saturating_mul(28) {
        return Err(CodecError::Truncated);
    }
    let mut face_vertices = Vec::with_capacity(face_count);
    for _ in 0..face_count {
        let position = [cur.read_f32()?, cur.read_f32()?, cur.read_f32()?];
        let normal = [cur.read_f32()?, cur.read_f32()?, cur.read_f32()?];
        let face_owner = cur.read_u32()?;
        if !position.iter().all(|c| c.is_finite()) || !normal.iter().all(|c| c.is_finite()) {
            return Err(CodecError::MalformedPayload("non-finite face vertex"));
        }
        face_vertices.push(LocalFaceVertex {
            position,
            normal,
            face_owner,
        });
    }

    let edge_count = cur.read_u32()? as usize;
    if cur.remaining() < edge_count.saturating_mul(32) {
        return Err(CodecError::Truncated);
    }
    let mut edge_segments = Vec::with_capacity(edge_count);
    for _ in 0..edge_count {
        let start = [cur.read_f32()?, cur.read_f32()?, cur.read_f32()?];
        let end = [cur.read_f32()?, cur.read_f32()?, cur.read_f32()?];
        let face_owner = cur.read_u32()?;
        let edge_owner = cur.read_u32()?;
        if !start.iter().all(|c| c.is_finite()) || !end.iter().all(|c| c.is_finite()) {
            return Err(CodecError::MalformedPayload("non-finite edge segment"));
        }
        edge_segments.push(LocalEdgeSegment {
            start,
            end,
            face_owner,
            edge_owner,
        });
    }

    if cur.remaining() != 0 {
        return Err(CodecError::MalformedPayload(
            "unexpected trailing bytes in payload",
        ));
    }

    Ok(DefinitionMesh {
        definition_id: DefinitionId::new(def_str),
        lod,
        face_vertices,
        edge_segments,
        local_bounds,
        closed,
    })
}

struct ByteCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], CodecError> {
        let end = self.pos.checked_add(n).ok_or(CodecError::Truncated)?;
        if end > self.buf.len() {
            return Err(CodecError::Truncated);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, CodecError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f32(&mut self) -> Result<f32, CodecError> {
        Ok(f32::from_bits(self.read_u32()?))
    }
}

/// Pure safe Rust FIPS 180-4 SHA-256 implementation (zero dependencies, zero `unsafe`).
struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    block_len: usize,
    total_len: u64,
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0u8; 64],
            block_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.block_len > 0 {
            let take = (64 - self.block_len).min(data.len());
            self.block[self.block_len..self.block_len + take].copy_from_slice(&data[..take]);
            self.block_len += take;
            data = &data[take..];
            if self.block_len == 64 {
                let block = self.block;
                self.compress(&block);
                self.block_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut chunk = [0u8; 64];
            chunk.copy_from_slice(&data[..64]);
            self.compress(&chunk);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.block[..data.len()].copy_from_slice(data);
            self.block_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.block[self.block_len] = 0x80;
        self.block_len += 1;
        if self.block_len > 56 {
            for b in &mut self.block[self.block_len..64] {
                *b = 0;
            }
            let block = self.block;
            self.compress(&block);
            self.block_len = 0;
        }
        for b in &mut self.block[self.block_len..56] {
            *b = 0;
        }
        self.block[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.block;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}
