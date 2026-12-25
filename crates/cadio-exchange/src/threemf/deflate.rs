//! Pure-Rust zero-dependency RFC 1951 raw DEFLATE encoder and INFLATE decoder for 3MF ZIP entries.
//!
//! - Encoder: LZ77 hash-chain matcher (32 KiB sliding window, max match 258 bytes) emitted as a
//!   single RFC 1951 fixed-Huffman (`BTYPE = 01`) block — fast, compact on XML meshes (~85–90%
//!   reduction), and universally supported by every 3MF slicer and ZIP tool.
//! - Decoder: Full RFC 1951 raw INFLATE supporting `BTYPE = 00` (uncompressed), `BTYPE = 01`
//!   (fixed Huffman), and `BTYPE = 10` (dynamic Huffman), with strict output-length bounds so
//!   3MF archives produced by third-party slicers/CAD tools also read cleanly.

use super::ThreeMfError;

const WINDOW_SIZE: usize = 32_768;
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;
const HASH_BITS: usize = 12;
const HASH_SIZE: usize = 1 << HASH_BITS;
const HASH_MASK: usize = HASH_SIZE - 1;
const MAX_CHAIN: usize = 32;

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

struct BitWriter {
    out: Vec<u8>,
    buf: u64,
    bits: u32,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
            buf: 0,
            bits: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, value: u32, count: u32) {
        self.buf |= u64::from(value) << self.bits;
        self.bits += count;
        while self.bits >= 8 {
            self.out.push((self.buf & 0xFF) as u8);
            self.buf >>= 8;
            self.bits -= 8;
        }
    }

    #[inline]
    fn write_huffman(&mut self, code: u16, len: u8) {
        // RFC 1951 Huffman codes are written MSB-first into the LSB-first bitstream.
        let rev = (code.reverse_bits()) >> (16 - u32::from(len));
        self.write_bits(u32::from(rev), u32::from(len));
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.buf & 0xFF) as u8);
        }
        self.out
    }
}

#[inline]
fn fixed_litlen_code(sym: u16) -> (u16, u8) {
    if sym <= 143 {
        (0x30 + sym, 8)
    } else if sym <= 255 {
        (0x190 + (sym - 144), 9)
    } else if sym <= 279 {
        (sym - 256, 7)
    } else {
        (0xC0 + (sym - 280), 8)
    }
}

#[inline]
fn hash3(data: &[u8], pos: usize) -> usize {
    let a = usize::from(data[pos]);
    let b = usize::from(data[pos + 1]);
    let c = usize::from(data[pos + 2]);
    ((a << 8) ^ (b << 4) ^ c ^ (a >> 2)) & HASH_MASK
}

fn encode_length(length: usize) -> (u16, u8, u16) {
    let mut lo = 0usize;
    let mut hi = LEN_BASE.len();
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if usize::from(LEN_BASE[mid]) <= length {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let sym = 257 + lo as u16;
    let extra_bits = LEN_EXTRA[lo];
    let extra_val = (length - usize::from(LEN_BASE[lo])) as u16;
    (sym, extra_bits, extra_val)
}

fn encode_distance(dist: usize) -> (u16, u8, u16) {
    let mut lo = 0usize;
    let mut hi = DIST_BASE.len();
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if usize::from(DIST_BASE[mid]) <= dist {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let extra_bits = DIST_EXTRA[lo];
    let extra_val = (dist - usize::from(DIST_BASE[lo])) as u16;
    (lo as u16, extra_bits, extra_val)
}

/// Compress `input` into a raw RFC 1951 DEFLATE bitstream (suitable for ZIP method 8).
pub(super) fn deflate_raw(input: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::new(input.len() / 4 + 16);
    // BFINAL = 1, BTYPE = 01 (fixed Huffman) -> 3 bits: 0b011 = 3.
    w.write_bits(0b011, 3);

    let len = input.len();
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; WINDOW_SIZE];

    let mut pos = 0usize;
    while pos < len {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if pos + MIN_MATCH <= len {
            let h = hash3(input, pos);
            let mut cand = head[h];
            prev[pos & (WINDOW_SIZE - 1)] = cand;
            head[h] = pos as u32;

            let max_len = (len - pos).min(MAX_MATCH);
            let min_pos = pos.saturating_sub(WINDOW_SIZE - 1);
            let mut steps = 0usize;
            while cand != u32::MAX && (cand as usize) >= min_pos && steps < MAX_CHAIN {
                let c = cand as usize;
                if best_len < max_len
                    && input[c + best_len] == input[pos + best_len]
                    && input[c] == input[pos]
                    && input[c + 1] == input[pos + 1]
                    && input[c + 2] == input[pos + 2]
                {
                    let mut m = 3usize;
                    while m < max_len && input[c + m] == input[pos + m] {
                        m += 1;
                    }
                    if m > best_len {
                        best_len = m;
                        best_dist = pos - c;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
                let next = prev[c & (WINDOW_SIZE - 1)];
                if next >= cand {
                    break;
                }
                cand = next;
                steps += 1;
            }
        }

        if best_len >= MIN_MATCH {
            let (lsym, lextra_bits, lextra_val) = encode_length(best_len);
            let (lcode, llen) = fixed_litlen_code(lsym);
            w.write_huffman(lcode, llen);
            if lextra_bits > 0 {
                w.write_bits(u32::from(lextra_val), u32::from(lextra_bits));
            }
            let (dsym, dextra_bits, dextra_val) = encode_distance(best_dist);
            w.write_huffman(dsym, 5);
            if dextra_bits > 0 {
                w.write_bits(u32::from(dextra_val), u32::from(dextra_bits));
            }

            // Insert skipped positions into the hash chain.
            let end = (pos + best_len).min(len);
            let mut p = pos + 1;
            while p < end {
                if p + MIN_MATCH <= len {
                    let h = hash3(input, p);
                    prev[p & (WINDOW_SIZE - 1)] = head[h];
                    head[h] = p as u32;
                }
                p += 1;
            }
            pos = end;
        } else {
            let (code, clen) = fixed_litlen_code(u16::from(input[pos]));
            w.write_huffman(code, clen);
            pos += 1;
        }
    }

    // End-of-block symbol (256).
    let (eob_code, eob_len) = fixed_litlen_code(256);
    w.write_huffman(eob_code, eob_len);
    w.finish()
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    fn ensure(&mut self, count: u32) -> Result<(), String> {
        while self.bits < count {
            let Some(&byte) = self.data.get(self.pos) else {
                return Err("unexpected EOF in DEFLATE bitstream".to_owned());
            };
            self.pos += 1;
            self.buf |= u64::from(byte) << self.bits;
            self.bits += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, count: u32) -> Result<u32, String> {
        if count == 0 {
            return Ok(0);
        }
        self.ensure(count)?;
        let val = (self.buf & ((1u64 << count) - 1)) as u32;
        self.buf >>= count;
        self.bits -= count;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bits & 7;
        self.buf >>= drop;
        self.bits -= drop;
    }

    fn read_aligned_u16(&mut self) -> Result<u16, String> {
        let lo = self.read_bits(8)? as u8;
        let hi = self.read_bits(8)? as u8;
        Ok(u16::from_le_bytes([lo, hi]))
    }
}

struct HuffTable {
    max_bits: u32,
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        let mut max_bits = 0u32;
        for &len in lengths {
            if len > 15 {
                return Err(format!("Huffman code length {len} exceeds 15"));
            }
            if len > 0 {
                counts[usize::from(len)] = counts[usize::from(len)]
                    .checked_add(1)
                    .ok_or_else(|| "Huffman count overflow".to_owned())?;
                max_bits = max_bits.max(u32::from(len));
            }
        }
        if max_bits == 0 {
            return Ok(Self {
                max_bits: 0,
                counts,
                symbols: Vec::new(),
            });
        }
        let mut left = 1i32;
        for bits in 1..=15 {
            left = (left << 1) - i32::from(counts[bits]);
            if left < 0 {
                return Err("over-subscribed Huffman tree".to_owned());
            }
        }
        let mut offsets = [0usize; 16];
        for bits in 1..15 {
            offsets[bits + 1] = offsets[bits] + usize::from(counts[bits]);
        }
        let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[usize::from(len)];
                symbols[idx] = sym as u16;
                offsets[usize::from(len)] = idx + 1;
            }
        }
        Ok(Self {
            max_bits,
            counts,
            symbols,
        })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        if self.max_bits == 0 {
            return Err("empty Huffman tree".to_owned());
        }
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for bits in 1..=self.max_bits as usize {
            code |= reader.read_bits(1)? as i32;
            let count = i32::from(self.counts[bits]);
            if code - count < first {
                return Ok(self.symbols[index + (code - first) as usize]);
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid Huffman code in DEFLATE stream".to_owned())
    }
}

fn fixed_tables() -> Result<(HuffTable, HuffTable), String> {
    let mut litlen = [0u8; 288];
    for len in &mut litlen[0..=143] {
        *len = 8;
    }
    for len in &mut litlen[144..=255] {
        *len = 9;
    }
    for len in &mut litlen[256..=279] {
        *len = 7;
    }
    for len in &mut litlen[280..=287] {
        *len = 8;
    }
    let dist = [5u8; 32];
    Ok((
        HuffTable::from_lengths(&litlen)?,
        HuffTable::from_lengths(&dist)?,
    ))
}

fn dynamic_tables(reader: &mut BitReader<'_>) -> Result<(HuffTable, HuffTable), String> {
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("dynamic Huffman header counts out of range".to_owned());
    }
    let mut cl_lens = [0u8; 19];
    for &idx in CL_ORDER.iter().take(hclen) {
        cl_lens[idx] = reader.read_bits(3)? as u8;
    }
    let cl_table = HuffTable::from_lengths(&cl_lens)?;
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_table.decode(reader)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths
                    .last()
                    .ok_or_else(|| "repeat code 16 with no preceding length".to_owned())?;
                let repeat = reader.read_bits(2)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err("code length repeat exceeds header count".to_owned());
                }
                lengths.resize(lengths.len() + repeat, prev);
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err("zero repeat 17 exceeds header count".to_owned());
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;
                if lengths.len() + repeat > total {
                    return Err("zero repeat 18 exceeds header count".to_owned());
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            _ => return Err(format!("invalid code length symbol {sym}")),
        }
    }
    Ok((
        HuffTable::from_lengths(&lengths[..hlit])?,
        HuffTable::from_lengths(&lengths[hlit..])?,
    ))
}

/// Decompress a raw RFC 1951 DEFLATE bitstream into `expected_len` bytes, bounded by `max_bytes`.
pub(super) fn inflate_raw(
    input: &[u8],
    expected_len: usize,
    max_bytes: usize,
    entry: &str,
) -> Result<Vec<u8>, ThreeMfError> {
    if expected_len > max_bytes {
        return Err(ThreeMfError::Zip {
            entry: Some(entry.to_owned()),
            what: format!(
                "DEFLATE declared size {expected_len} exceeds remaining budget {max_bytes} bytes"
            ),
        });
    }
    inflate_inner(input, expected_len, max_bytes).map_err(|what| ThreeMfError::Zip {
        entry: Some(entry.to_owned()),
        what,
    })
}

fn inflate_inner(input: &[u8], expected_len: usize, max_bytes: usize) -> Result<Vec<u8>, String> {
    let limit = expected_len.min(max_bytes);
    let mut reader = BitReader::new(input);
    let mut out = Vec::with_capacity(limit.min(16 * 1024 * 1024));

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                let len = usize::from(reader.read_aligned_u16()?);
                let nlen = usize::from(reader.read_aligned_u16()?);
                if (len ^ 0xFFFF) != nlen {
                    return Err("corrupt stored DEFLATE block length".to_owned());
                }
                if out.len().checked_add(len).is_none_or(|n| n > limit) {
                    return Err("DEFLATE output exceeds declared uncompressed size".to_owned());
                }
                for _ in 0..len {
                    out.push(reader.read_bits(8)? as u8);
                }
            }
            1 | 2 => {
                let (litlen, dist) = if btype == 1 {
                    fixed_tables()?
                } else {
                    dynamic_tables(&mut reader)?
                };
                loop {
                    let sym = litlen.decode(&mut reader)?;
                    if sym < 256 {
                        if out.len() >= limit {
                            return Err(
                                "DEFLATE output exceeds declared uncompressed size".to_owned()
                            );
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let lidx = usize::from(sym - 257);
                        if lidx >= LEN_BASE.len() {
                            return Err(format!("invalid length symbol {sym}"));
                        }
                        let length = usize::from(LEN_BASE[lidx])
                            + reader.read_bits(u32::from(LEN_EXTRA[lidx]))? as usize;
                        let dsym = usize::from(dist.decode(&mut reader)?);
                        if dsym >= DIST_BASE.len() {
                            return Err(format!("invalid distance symbol {dsym}"));
                        }
                        let distance = usize::from(DIST_BASE[dsym])
                            + reader.read_bits(u32::from(DIST_EXTRA[dsym]))? as usize;
                        if distance == 0 || distance > out.len() {
                            return Err("DEFLATE back-reference precedes output start".to_owned());
                        }
                        if out.len().checked_add(length).is_none_or(|n| n > limit) {
                            return Err(
                                "DEFLATE output exceeds declared uncompressed size".to_owned()
                            );
                        }
                        let start = out.len() - distance;
                        for i in 0..length {
                            let b = out[start + i];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err(format!("reserved DEFLATE block type {btype}")),
        }
        if bfinal != 0 {
            break;
        }
    }

    if out.len() != expected_len {
        return Err(format!(
            "DEFLATE decompressed size {} disagrees with header size {expected_len}",
            out.len()
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deflate_inflate_round_trip_xml_mesh_payload() {
        let mut xml = String::from("<model><resources><object id=\"1\"><mesh><vertices>\n");
        for i in 0..400 {
            xml.push_str(&format!(
                "  <vertex x=\"{:.4}\" y=\"{:.4}\" z=\"{:.4}\"/>\n",
                f64::from(i) * 0.5,
                f64::from(i % 17) * 1.25,
                f64::from(i % 7) * 2.0
            ));
        }
        xml.push_str("</vertices></mesh></object></resources></model>\n");
        let raw = xml.as_bytes();
        let compressed = deflate_raw(raw);
        assert!(
            compressed.len() * 3 < raw.len(),
            "expected >3x compression on repetitive XML, got {} -> {}",
            raw.len(),
            compressed.len()
        );
        let restored = inflate_raw(&compressed, raw.len(), raw.len(), "test.xml").expect("inflate");
        assert_eq!(restored, raw);
    }

    #[test]
    fn deflate_inflate_handles_empty_and_long_runs() {
        let empty = deflate_raw(b"");
        assert_eq!(inflate_raw(&empty, 0, 1024, "empty").expect("empty"), b"");

        let repeated = vec![b'A'; 40_000];
        let comp = deflate_raw(&repeated);
        assert!(comp.len() < 1000, "long run should compress tightly");
        assert_eq!(
            inflate_raw(&comp, repeated.len(), repeated.len(), "run").expect("run"),
            repeated
        );
    }

    #[test]
    fn deflate_inflate_rejects_budget_exceeded_and_malformed_streams() {
        let bomb = vec![0u8; 64 * 1024];
        let comp = deflate_raw(&bomb);
        // Declared size exceeds remaining budget.
        let err = inflate_raw(&comp, bomb.len(), 1024, "bomb.xml")
            .expect_err("must reject declared size exceeding budget");
        assert!(err.to_string().contains("remaining budget"), "{err}");

        // Stream expands past declared size.
        let err = inflate_raw(&comp, 1024, 1024, "bomb.xml")
            .expect_err("must reject stream expanding past limit");
        assert!(err.to_string().contains("exceeds"), "{err}");

        // Reserved block type (btype = 3) rejected cleanly without panic.
        let err = inflate_raw(&[0b0000_0111], 16, 16, "bad.xml")
            .expect_err("reserved block type must fail");
        assert!(err.to_string().contains("reserved"), "{err}");
    }
}
