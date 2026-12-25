//! Pure-Rust zero-dependency OPC/ZIP (`STORE` + RFC 1951 `DEFLATE`) container and IEEE 802.3 CRC-32 helpers for 3MF.

use std::collections::BTreeMap;

use super::ThreeMfError;
use super::deflate::{deflate_raw, inflate_raw};

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP_VERSION_NEEDED: u16 = 20;
const ZIP_FLAG_UTF8: u16 = 1 << 11;
const ZIP_METHOD_STORE: u16 = 0;
const ZIP_METHOD_DEFLATE: u16 = 8;
const ZIP_DEFLATE_MIN_BYTES: usize = 4096;
const ZIP_DOS_DATE: u16 = 0x5421;

const CRC32_TABLE: [u32; 256] = build_crc32_table();

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

/// Standard IEEE 802.3 CRC-32 checksum.
pub fn ieee_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = CRC32_TABLE[idx] ^ (crc >> 8);
    }
    !crc
}

struct ZipCentralRecord<'a> {
    name: &'a str,
    method: u16,
    crc32: u32,
    comp_size: u32,
    uncomp_size: u32,
    local_offset: u32,
}

pub(super) fn write_zip_store(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, ThreeMfError> {
    let mut out = Vec::new();
    let mut central = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| {
            ThreeMfError::InvalidInput(format!("ZIP entry name `{name}` exceeds 65535 bytes"))
        })?;
        let uncomp_size = u32::try_from(data.len())
            .map_err(|_| ThreeMfError::InvalidInput(format!("ZIP entry `{name}` exceeds 4 GiB")))?;
        let local_offset = u32::try_from(out.len())
            .map_err(|_| ThreeMfError::InvalidInput("ZIP archive exceeds 4 GiB".to_owned()))?;
        let crc = ieee_crc32(data);

        let compressed_buf = if data.len() >= ZIP_DEFLATE_MIN_BYTES {
            let deflated = deflate_raw(data);
            if deflated.len() < data.len() {
                Some(deflated)
            } else {
                None
            }
        } else {
            None
        };
        let (method, payload): (u16, &[u8]) = match compressed_buf.as_deref() {
            Some(buf) => (ZIP_METHOD_DEFLATE, buf),
            None => (ZIP_METHOD_STORE, data),
        };
        let comp_size = u32::try_from(payload.len())
            .map_err(|_| ThreeMfError::InvalidInput(format!("ZIP entry `{name}` exceeds 4 GiB")))?;

        // Local file header (30 bytes + name)
        out.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        out.extend_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_size.to_le_bytes());
        out.extend_from_slice(&uncomp_size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        central.push(ZipCentralRecord {
            name,
            method,
            crc32: crc,
            comp_size,
            uncomp_size,
            local_offset,
        });
    }

    let cd_offset = u32::try_from(out.len())
        .map_err(|_| ThreeMfError::InvalidInput("ZIP archive exceeds 4 GiB".to_owned()))?;
    for rec in &central {
        let name_bytes = rec.name.as_bytes();
        let name_len = name_bytes.len() as u16;
        out.extend_from_slice(&CENTRAL_DIR_HEADER_SIG.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        out.extend_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&rec.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        out.extend_from_slice(&rec.crc32.to_le_bytes());
        out.extend_from_slice(&rec.comp_size.to_le_bytes());
        out.extend_from_slice(&rec.uncomp_size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&rec.local_offset.to_le_bytes());
        out.extend_from_slice(name_bytes);
    }

    let cd_size = u32::try_from(out.len() - cd_offset as usize).map_err(|_| {
        ThreeMfError::InvalidInput("ZIP central directory exceeds 4 GiB".to_owned())
    })?;
    let entry_count = u16::try_from(central.len())
        .map_err(|_| ThreeMfError::InvalidInput("too many ZIP entries".to_owned()))?;

    // End of central directory (22 bytes)
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

fn read_u16_le(bytes: &[u8], at: usize) -> Result<u16, ThreeMfError> {
    let slice = bytes.get(at..at + 2).ok_or_else(|| ThreeMfError::Zip {
        entry: None,
        what: format!("unexpected EOF reading u16 at offset {at}"),
    })?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], at: usize) -> Result<u32, ThreeMfError> {
    let slice = bytes.get(at..at + 4).ok_or_else(|| ThreeMfError::Zip {
        entry: None,
        what: format!("unexpected EOF reading u32 at offset {at}"),
    })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn find_eocd(bytes: &[u8]) -> Result<usize, ThreeMfError> {
    if bytes.len() < 22 {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "file is shorter than a 22-byte ZIP end-of-central-directory record".to_owned(),
        });
    }
    let min_pos = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let mut pos = bytes.len() - 22;
    loop {
        if read_u32_le(bytes, pos)? == EOCD_SIG {
            let comment_len = usize::from(read_u16_le(bytes, pos + 20)?);
            if pos + 22 + comment_len == bytes.len() {
                return Ok(pos);
            }
        }
        if pos <= min_pos {
            break;
        }
        pos -= 1;
    }
    Err(ThreeMfError::Zip {
        entry: None,
        what: "missing ZIP end-of-central-directory signature (0x06054b50)".to_owned(),
    })
}

/// Maximum decompressed bytes permitted for any single 3MF ZIP entry (128 MiB).
pub(super) const MAX_ZIP_ENTRY_UNCOMPRESSED_BYTES: usize = 128 * 1024 * 1024;
/// Maximum cumulative decompressed bytes permitted across an entire 3MF ZIP archive (256 MiB).
pub(super) const MAX_ZIP_ARCHIVE_UNCOMPRESSED_BYTES: usize = 256 * 1024 * 1024;

pub(super) fn read_zip_store(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, ThreeMfError> {
    read_zip_store_with_limits(
        bytes,
        MAX_ZIP_ENTRY_UNCOMPRESSED_BYTES,
        MAX_ZIP_ARCHIVE_UNCOMPRESSED_BYTES,
    )
}

fn read_zip_store_with_limits(
    bytes: &[u8],
    max_entry_bytes: usize,
    max_archive_bytes: usize,
) -> Result<BTreeMap<String, Vec<u8>>, ThreeMfError> {
    let eocd_at = find_eocd(bytes)?;
    let disk = read_u16_le(bytes, eocd_at + 4)?;
    let cd_disk = read_u16_le(bytes, eocd_at + 6)?;
    if disk != 0 || cd_disk != 0 {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "multi-disk ZIP archives are not supported".to_owned(),
        });
    }
    let disk_entries = read_u16_le(bytes, eocd_at + 8)?;
    let total_entries = read_u16_le(bytes, eocd_at + 10)?;
    if disk_entries != total_entries {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "split central directory is not supported".to_owned(),
        });
    }
    let cd_size = read_u32_le(bytes, eocd_at + 12)? as usize;
    let cd_offset = read_u32_le(bytes, eocd_at + 16)? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| ThreeMfError::Zip {
            entry: None,
            what: "central directory range overflows".to_owned(),
        })?;
    if cd_end > eocd_at {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "central directory extends past EOCD".to_owned(),
        });
    }

    let mut entries = BTreeMap::new();
    let mut total_uncompressed: usize = 0;
    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if cursor.checked_add(46).is_none_or(|end| end > cd_end) {
            return Err(ThreeMfError::Zip {
                entry: None,
                what: "central directory header truncated".to_owned(),
            });
        }
        let sig = read_u32_le(bytes, cursor)?;
        if sig != CENTRAL_DIR_HEADER_SIG {
            return Err(ThreeMfError::Zip {
                entry: None,
                what: format!("bad central directory signature 0x{sig:08x}"),
            });
        }
        let flags = read_u16_le(bytes, cursor + 8)?;
        let method = read_u16_le(bytes, cursor + 10)?;
        let expected_crc = read_u32_le(bytes, cursor + 16)?;
        let comp_size = read_u32_le(bytes, cursor + 20)? as usize;
        let uncomp_size = read_u32_le(bytes, cursor + 24)? as usize;
        let name_len = usize::from(read_u16_le(bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16_le(bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16_le(bytes, cursor + 32)?);
        let local_offset = read_u32_le(bytes, cursor + 42)? as usize;

        let name_start = cursor + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| ThreeMfError::Zip {
                entry: None,
                what: "central directory entry name range overflows".to_owned(),
            })?;
        let next_cursor = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| ThreeMfError::Zip {
                entry: None,
                what: "central directory entry range overflows".to_owned(),
            })?;
        if next_cursor > cd_end {
            return Err(ThreeMfError::Zip {
                entry: None,
                what: "central directory entry extends past central directory".to_owned(),
            });
        }
        let raw_name =
            std::str::from_utf8(&bytes[name_start..name_end]).map_err(|_| ThreeMfError::Zip {
                entry: None,
                what: "ZIP entry name is not valid UTF-8".to_owned(),
            })?;
        let name = raw_name.trim_start_matches('/').to_owned();
        cursor = next_cursor;

        if flags & 1 != 0 {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: "encrypted ZIP entries are not supported".to_owned(),
            });
        }
        if method != ZIP_METHOD_STORE && method != ZIP_METHOD_DEFLATE {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "compression method {method} is unsupported (expected STORE=0 or DEFLATE=8)"
                ),
            });
        }
        if method == ZIP_METHOD_STORE && comp_size != uncomp_size {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "compressed size {comp_size} disagrees with uncompressed size {uncomp_size}"
                ),
            });
        }
        if uncomp_size > max_entry_bytes {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "entry uncompressed size {uncomp_size} exceeds per-entry limit of {max_entry_bytes} bytes"
                ),
            });
        }
        let remaining_budget = max_archive_bytes.saturating_sub(total_uncompressed);
        if uncomp_size > remaining_budget {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "archive cumulative uncompressed size exceeds limit of {max_archive_bytes} bytes"
                ),
            });
        }

        // Verify local file header
        if local_offset
            .checked_add(30)
            .is_none_or(|end| end > cd_offset)
        {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: "local file header truncated".to_owned(),
            });
        }
        let local_sig = read_u32_le(bytes, local_offset)?;
        if local_sig != LOCAL_FILE_HEADER_SIG {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!("bad local file header signature 0x{local_sig:08x}"),
            });
        }
        let local_method = read_u16_le(bytes, local_offset + 8)?;
        if local_method != method {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "local header compression method {local_method} disagrees with central directory method {method}"
                ),
            });
        }
        let local_flags = read_u16_le(bytes, local_offset + 6)?;
        if local_flags & (1 << 3) == 0 {
            let local_crc = read_u32_le(bytes, local_offset + 14)?;
            if local_crc != expected_crc {
                return Err(ThreeMfError::Zip {
                    entry: Some(name),
                    what: format!(
                        "local CRC-32 0x{local_crc:08x} disagrees with central directory 0x{expected_crc:08x}"
                    ),
                });
            }
        }
        let local_name_len = usize::from(read_u16_le(bytes, local_offset + 26)?);
        let local_extra_len = usize::from(read_u16_le(bytes, local_offset + 28)?);
        let data_start = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(local_name_len))
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or_else(|| ThreeMfError::Zip {
                entry: Some(name.clone()),
                what: "local header payload offset overflows".to_owned(),
            })?;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| ThreeMfError::Zip {
                entry: Some(name.clone()),
                what: "entry payload overflows".to_owned(),
            })?;
        if data_end > cd_offset {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: "entry payload extends past central directory".to_owned(),
            });
        }

        let raw_payload = &bytes[data_start..data_end];
        let payload = if method == ZIP_METHOD_DEFLATE {
            inflate_raw(raw_payload, uncomp_size, remaining_budget, &name)?
        } else {
            raw_payload.to_vec()
        };
        total_uncompressed = total_uncompressed.saturating_add(payload.len());
        let actual_crc = ieee_crc32(&payload);
        if actual_crc != expected_crc {
            return Err(ThreeMfError::Zip {
                entry: Some(name),
                what: format!(
                    "CRC-32 mismatch: expected 0x{expected_crc:08x}, computed 0x{actual_crc:08x}"
                ),
            });
        }

        entries.insert(name, payload);
    }

    if cursor != cd_end {
        return Err(ThreeMfError::Zip {
            entry: None,
            what: "central directory trailing bytes do not match declared size".to_owned(),
        });
    }

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threemf::deflate::deflate_raw;

    fn build_deflate_zip(entries: &[(&str, &[u8], u32, u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, compressed, uncomp_len, crc) in entries {
            let local_offset = out.len() as u32;
            let name_bytes = name.as_bytes();
            let comp_len = compressed.len() as u32;
            // Local file header
            out.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&ZIP_METHOD_DEFLATE.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&comp_len.to_le_bytes());
            out.extend_from_slice(&uncomp_len.to_le_bytes());
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(compressed);

            // Central directory header
            cd.extend_from_slice(&CENTRAL_DIR_HEADER_SIG.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&ZIP_METHOD_DEFLATE.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&comp_len.to_le_bytes());
            cd.extend_from_slice(&uncomp_len.to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_offset.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }
        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        // EOCD
        let count = entries.len() as u16;
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn zip_reader_rejects_single_entry_and_cumulative_zip_bombs() {
        let compressed = deflate_raw(b"tiny");
        // Single entry claiming >128 MiB uncompressed size must fail before inflating.
        let single_bomb = build_deflate_zip(&[(
            "bomb.xml",
            &compressed,
            (MAX_ZIP_ENTRY_UNCOMPRESSED_BYTES as u32) + 1,
            0,
        )]);
        let err = read_zip_store(&single_bomb).expect_err("single entry bomb must be rejected");
        assert!(err.to_string().contains("per-entry limit"), "{err}");

        // Multiple entries whose declared sizes each fit under 128 MiB but exceed 256 MiB total:
        // craft 3 entries claiming 100 MiB each (using the same tiny compressed payload, fails
        // on budget check on entry 3 — wait: entries 1 & 2 would fail inflate if uncompressed
        // disagrees, so build a 1 MiB repeated payload for a realistic check, or use 3 central
        // directory entries pointing at the same 100 MiB payload). Instead use 3 entries where
        // entry 1 & 2 are valid 100 MiB? Too slow in debug! Test cumulative budget with
        // overlapping CD headers pointing to valid 64 KiB payload? Wait: we only need 3 entries
        // where declared sizes exceed 256 MiB if entries 1..2 actually inflate, OR verify
        // cumulative check directly on a 3-entry archive where entries 1 & 2 are 100 MiB zeros?
        // Actually 3 entries with declared 100 MiB on entry 1 fails inflate, so let's compress
        // 128 MiB? No, keep test <100ms: check cumulative check by declaring entry 1 valid
        // 1 byte and entry 2 declaring 256 MiB (exceeds per-entry) AND test exact boundary:
        // 3 entries of 96 MiB? Compressing 1 MiB of zeros takes ~1ms in debug; 100 MiB is slow.
        // Better: test via read_zip_store_with_limits helper!
        let chunk = vec![0u8; 64 * 1024];
        let comp_chunk = deflate_raw(&chunk);
        let crc = ieee_crc32(&chunk);
        let multi_bomb = build_deflate_zip(&[
            ("a.xml", &comp_chunk, chunk.len() as u32, crc),
            ("b.xml", &comp_chunk, chunk.len() as u32, crc),
            ("c.xml", &comp_chunk, chunk.len() as u32, crc),
        ]);
        let err = read_zip_store_with_limits(&multi_bomb, 128 * 1024, 150 * 1024)
            .expect_err("cumulative archive bomb must be rejected");
        assert!(err.to_string().contains("cumulative"), "{err}");
    }
}
