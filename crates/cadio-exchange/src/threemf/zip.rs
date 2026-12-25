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

pub(super) fn read_zip_store(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, ThreeMfError> {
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
    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if cursor + 46 > cd_end {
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
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > cd_end {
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
        cursor = name_end + extra_len + comment_len;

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

        // Verify local file header
        if local_offset + 30 > cd_offset {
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
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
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
            inflate_raw(raw_payload, uncomp_size, &name)?
        } else {
            raw_payload.to_vec()
        };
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
