//! Compact, deterministic, URL-safe parametric share codec for `https://usecad.io/app/`.
//!
//! Wire format (`cadio-share-v1`), byte-for-byte compatible with `website/public/app/share-link.js`:
//! - `#share=v1.r.<base64url_nopad>` — canonical uncompressed UTF-8 JSON
//! - `#share=v1.z.<base64url_nopad>` — RFC 1951 raw DEFLATE compressed canonical UTF-8 JSON
//! - `?example=<slug>[&p.<name>=<value>...]` — query-string launch for embedded examples &
//!   official `.rs` custom feature packages.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugins::validate_dsl_source_safety;
use crate::session::Session;

/// Production canonical web workbench origin for generated share links.
pub const SHARE_BASE_URL: &str = "https://usecad.io/app/";
/// Current share wire-format version prefix.
pub const SHARE_VERSION: &str = "v1";
/// Maximum encoded share token length (`32 KiB`).
pub const MAX_SHARE_TOKEN_BYTES: usize = 32_768;
/// Maximum decompressed UTF-8 JSON payload size (`128 KiB`, enforces zip-bomb ceiling).
pub const MAX_SHARE_DECOMPRESSED_BYTES: usize = 131_072;
/// Maximum number of parameter overrides permitted in one share link.
pub const MAX_SHARE_PARAMS: usize = 128;
/// Maximum filename/title label length in a share payload.
const MAX_SHARE_NAME_LEN: usize = 96;

/// Kind of parametric model embedded in a `#share=` payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SharePayloadKind {
    Example,
    Rs,
    Cadio,
}

/// Typed scalar override carried inside a share payload (`p` map) or `?p.<name>=<val>` query.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ShareParamValue {
    Bool(bool),
    Number(f64),
}

impl ShareParamValue {
    /// Parse a scalar override from a `serde_json::Value` (`Number` or `Bool`).
    pub fn from_json(value: &Value, name: &str) -> Result<Self, ShareLinkError> {
        match value {
            Value::Bool(b) => Ok(Self::Bool(*b)),
            Value::Number(n) => {
                let f = n.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                    ShareLinkError::InvalidParam(format!("parameter `{name}` must be finite"))
                })?;
                Ok(Self::Number(f))
            }
            _ => Err(ShareLinkError::InvalidParam(format!(
                "parameter `{name}` must be a finite number or boolean"
            ))),
        }
    }

    pub fn to_json(self) -> Value {
        match self {
            Self::Bool(b) => Value::Bool(b),
            Self::Number(v) => serde_json::json!(v),
        }
    }
}

/// Canonical validated share link payload.
#[derive(Clone, Debug, PartialEq)]
pub struct SharePayload {
    pub kind: SharePayloadKind,
    pub example: Option<String>,
    pub name: Option<String>,
    pub source: Option<String>,
    pub params: BTreeMap<String, ShareParamValue>,
}

/// Structured refusal reasons for encoding, decoding, and opening parametric share links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareLinkError {
    EmptyToken,
    TokenTooLarge { actual: usize, limit: usize },
    PayloadTooLarge { actual: usize, limit: usize },
    MalformedToken(String),
    UnsupportedVersion(String),
    UnsupportedCodec(String),
    MalformedBase64(String),
    CorruptCompression(String),
    InvalidUtf8,
    InvalidJson(String),
    InvalidSchema(String),
    InvalidParam(String),
    TooManyParams { actual: usize, limit: usize },
    UnsafeSource(String),
    LocalFileDependency(String),
    EmptyScene,
}

impl fmt::Display for ShareLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyToken => f.write_str("share link payload is empty"),
            Self::TokenTooLarge { actual, limit } => write!(
                f,
                "share link ({actual} chars) exceeds the {limit}-char URL limit; use Export → .cadio instead"
            ),
            Self::PayloadTooLarge { actual, limit } => write!(
                f,
                "share payload ({actual} bytes) exceeds the {limit}-byte limit"
            ),
            Self::MalformedToken(msg) => write!(f, "malformed share link: {msg}"),
            Self::UnsupportedVersion(v) => {
                write!(
                    f,
                    "unsupported share link version `{v}` (expected `{SHARE_VERSION}`)"
                )
            }
            Self::UnsupportedCodec(c) => {
                write!(
                    f,
                    "unsupported share link encoding `{c}` (expected `r` or `z`)"
                )
            }
            Self::MalformedBase64(msg) => write!(f, "malformed share base64url payload: {msg}"),
            Self::CorruptCompression(msg) => {
                write!(f, "corrupted compressed share link payload: {msg}")
            }
            Self::InvalidUtf8 => f.write_str("share link payload is not valid UTF-8"),
            Self::InvalidJson(msg) => write!(f, "share link payload is not valid JSON: {msg}"),
            Self::InvalidSchema(msg) => write!(f, "invalid share link schema: {msg}"),
            Self::InvalidParam(msg) => write!(f, "invalid share link parameter: {msg}"),
            Self::TooManyParams { actual, limit } => {
                write!(f, "share link carries {actual} parameters (max {limit})")
            }
            Self::UnsafeSource(msg) => write!(f, "unsafe Rust source refused in share link: {msg}"),
            Self::LocalFileDependency(detail) => write!(
                f,
                "cannot create a browser share link because this document depends on local files ({detail}); use Export → .cadio or .step instead"
            ),
            Self::EmptyScene => f.write_str("cannot create a share link for an empty document"),
        }
    }
}

impl std::error::Error for ShareLinkError {}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WirePayload {
    k: SharePayloadKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    e: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    n: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    s: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    p: BTreeMap<String, ShareParamValue>,
}

const B64_ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

const B64_DEC: [i8; 256] = {
    let mut table = [-1i8; 256];
    let mut i = 0usize;
    while i < 64 {
        table[B64_ENC[i] as usize] = i as i8;
        i += 1;
    }
    table
};

/// Fast single-pass RFC 4648 base64url encoder without padding (`A-Z`, `a-z`, `0-9`, `-`, `_`).
pub fn base64url_encode(bytes: &[u8]) -> String {
    let full = bytes.len() / 3;
    let rem = bytes.len() % 3;
    let out_len = full * 4
        + match rem {
            0 => 0,
            1 => 2,
            _ => 3,
        };
    let mut out = Vec::with_capacity(out_len);
    let (chunks, tail) = bytes.as_chunks::<3>();
    for c in chunks {
        let triple = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
        out.push(B64_ENC[((triple >> 18) & 0x3f) as usize]);
        out.push(B64_ENC[((triple >> 12) & 0x3f) as usize]);
        out.push(B64_ENC[((triple >> 6) & 0x3f) as usize]);
        out.push(B64_ENC[(triple & 0x3f) as usize]);
    }
    if tail.len() == 1 {
        let b0 = tail[0];
        out.push(B64_ENC[(b0 >> 2) as usize]);
        out.push(B64_ENC[((b0 & 0x03) << 4) as usize]);
    } else if tail.len() == 2 {
        let b0 = tail[0];
        let b1 = tail[1];
        out.push(B64_ENC[(b0 >> 2) as usize]);
        out.push(B64_ENC[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize]);
        out.push(B64_ENC[((b1 & 0x0f) << 2) as usize]);
    }
    // SAFETY: All emitted bytes come directly from the ASCII `B64_ENC` table.
    String::from_utf8(out).unwrap_or_default()
}

/// Fast single-pass strict RFC 4648 base64url decoder (no padding, canonical trailing bits).
pub fn base64url_decode(input: &str) -> Result<Vec<u8>, ShareLinkError> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Err(ShareLinkError::MalformedBase64(
            "payload body is empty".to_owned(),
        ));
    }
    let rem = bytes.len() & 3;
    if rem == 1 {
        return Err(ShareLinkError::MalformedBase64(
            "invalid base64url length (mod 4 == 1)".to_owned(),
        ));
    }
    let full_groups = bytes.len() - rem;
    let out_len = (bytes.len() >> 2) * 3 + usize::from(rem == 2) + usize::from(rem == 3) * 2;
    let mut out = Vec::with_capacity(out_len);

    let mut i = 0usize;
    while i < full_groups {
        let a = B64_DEC[bytes[i] as usize];
        let b = B64_DEC[bytes[i + 1] as usize];
        let c = B64_DEC[bytes[i + 2] as usize];
        let d = B64_DEC[bytes[i + 3] as usize];
        if (a | b | c | d) < 0 {
            return Err(ShareLinkError::MalformedBase64(
                "illegal character in base64url body".to_owned(),
            ));
        }
        let triple = ((a as u32) << 18) | ((b as u32) << 12) | ((c as u32) << 6) | (d as u32);
        out.push((triple >> 16) as u8);
        out.push((triple >> 8) as u8);
        out.push(triple as u8);
        i += 4;
    }

    if rem == 2 {
        let a = B64_DEC[bytes[i] as usize];
        let b = B64_DEC[bytes[i + 1] as usize];
        if (a | b) < 0 {
            return Err(ShareLinkError::MalformedBase64(
                "illegal character in base64url tail".to_owned(),
            ));
        }
        if (b & 0x0f) != 0 {
            return Err(ShareLinkError::MalformedBase64(
                "non-canonical trailing base64url bits".to_owned(),
            ));
        }
        out.push(((a as u8) << 2) | ((b as u8) >> 4));
    } else if rem == 3 {
        let a = B64_DEC[bytes[i] as usize];
        let b = B64_DEC[bytes[i + 1] as usize];
        let c = B64_DEC[bytes[i + 2] as usize];
        if (a | b | c) < 0 {
            return Err(ShareLinkError::MalformedBase64(
                "illegal character in base64url tail".to_owned(),
            ));
        }
        if (c & 0x03) != 0 {
            return Err(ShareLinkError::MalformedBase64(
                "non-canonical trailing base64url bits".to_owned(),
            ));
        }
        out.push(((a as u8) << 2) | ((b as u8) >> 4));
        out.push((((b as u8) & 0x0f) << 4) | ((c as u8) >> 2));
    }

    Ok(out)
}

fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && !slug.contains("..")
        && slug
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'/' | b'-'))
}

fn is_valid_param_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl SharePayload {
    /// Validate payload invariants, parameter names/values, and static safety for `.rs` sources.
    pub fn validate(&self) -> Result<(), ShareLinkError> {
        if self.params.len() > MAX_SHARE_PARAMS {
            return Err(ShareLinkError::TooManyParams {
                actual: self.params.len(),
                limit: MAX_SHARE_PARAMS,
            });
        }
        for (name, val) in &self.params {
            if !is_valid_param_name(name) {
                return Err(ShareLinkError::InvalidParam(format!(
                    "invalid parameter identifier `{name}`"
                )));
            }
            if let ShareParamValue::Number(v) = val
                && !v.is_finite()
            {
                return Err(ShareLinkError::InvalidParam(format!(
                    "parameter `{name}` must be finite"
                )));
            }
        }
        if let Some(name) = &self.name {
            let trimmed = name.trim();
            if trimmed.is_empty() || name.len() > MAX_SHARE_NAME_LEN {
                return Err(ShareLinkError::InvalidSchema(
                    "share payload name must be 1..=96 characters".to_owned(),
                ));
            }
        }
        match self.kind {
            SharePayloadKind::Example => {
                let slug = self.example.as_deref().ok_or_else(|| {
                    ShareLinkError::InvalidSchema(
                        "example share payload requires an example slug".to_owned(),
                    )
                })?;
                if !is_valid_slug(slug) {
                    return Err(ShareLinkError::InvalidSchema(format!(
                        "invalid example slug `{slug}`"
                    )));
                }
                if self.source.is_some() {
                    return Err(ShareLinkError::InvalidSchema(
                        "example share payload cannot embed raw source text".to_owned(),
                    ));
                }
            }
            SharePayloadKind::Rs | SharePayloadKind::Cadio => {
                if self.example.is_some() {
                    return Err(ShareLinkError::InvalidSchema(
                        "source share payload cannot also specify an example slug".to_owned(),
                    ));
                }
                let src = self.source.as_deref().ok_or_else(|| {
                    ShareLinkError::InvalidSchema(
                        "source share payload requires non-empty source text".to_owned(),
                    )
                })?;
                if src.trim().is_empty() {
                    return Err(ShareLinkError::InvalidSchema(
                        "source share payload cannot be blank".to_owned(),
                    ));
                }
                if self.kind == SharePayloadKind::Rs {
                    validate_dsl_source_safety(src)
                        .map_err(|err| ShareLinkError::UnsafeSource(err.to_string()))?;
                }
            }
        }
        Ok(())
    }
}

/// Encode a validated [`SharePayload`] into a deterministic `v1.(r|z).<base64url>` share token,
/// picking raw DEFLATE when strictly smaller than uncompressed JSON.
pub fn encode_share_token(payload: &SharePayload) -> Result<String, ShareLinkError> {
    payload.validate()?;
    let wire = WirePayload {
        k: payload.kind,
        e: payload.example.clone(),
        n: payload.name.as_deref().map(|s| s.trim().to_owned()),
        s: payload.source.clone(),
        p: payload.params.clone(),
    };
    let raw =
        serde_json::to_vec(&wire).map_err(|err| ShareLinkError::InvalidJson(err.to_string()))?;
    if raw.len() > MAX_SHARE_DECOMPRESSED_BYTES {
        return Err(ShareLinkError::PayloadTooLarge {
            actual: raw.len(),
            limit: MAX_SHARE_DECOMPRESSED_BYTES,
        });
    }

    let (codec, encoded_bytes) = if raw.len() >= 48 {
        let mut encoder =
            DeflateEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::default());
        encoder
            .write_all(&raw)
            .map_err(|err| ShareLinkError::CorruptCompression(err.to_string()))?;
        let compressed = encoder
            .finish()
            .map_err(|err| ShareLinkError::CorruptCompression(err.to_string()))?;
        if compressed.len() < raw.len() {
            ('z', compressed)
        } else {
            ('r', raw)
        }
    } else {
        ('r', raw)
    };

    let b64 = base64url_encode(&encoded_bytes);
    let mut token = String::with_capacity(5 + b64.len());
    token.push_str(SHARE_VERSION);
    token.push('.');
    token.push(codec);
    token.push('.');
    token.push_str(&b64);

    if token.len() > MAX_SHARE_TOKEN_BYTES {
        return Err(ShareLinkError::TokenTooLarge {
            actual: token.len(),
            limit: MAX_SHARE_TOKEN_BYTES,
        });
    }
    Ok(token)
}

/// Decode and strictly validate a `v1.(r|z).<base64url>` share token (enforcing URL cap,
/// canonical base64url, streaming zip-bomb cap, UTF-8, JSON schema, and `.rs` safety checks).
pub fn decode_share_token(raw_token: &str) -> Result<SharePayload, ShareLinkError> {
    let token = raw_token.trim();
    if token.is_empty() {
        return Err(ShareLinkError::EmptyToken);
    }
    if token.len() > MAX_SHARE_TOKEN_BYTES {
        return Err(ShareLinkError::TokenTooLarge {
            actual: token.len(),
            limit: MAX_SHARE_TOKEN_BYTES,
        });
    }

    let (version, rest) = token.split_once('.').ok_or_else(|| {
        ShareLinkError::MalformedToken("expected `v1.<codec>.<payload>`".to_owned())
    })?;
    if version != SHARE_VERSION {
        return Err(ShareLinkError::UnsupportedVersion(version.to_owned()));
    }
    let (codec, body) = rest.split_once('.').ok_or_else(|| {
        ShareLinkError::MalformedToken("expected `v1.<codec>.<payload>`".to_owned())
    })?;
    if body.is_empty() || body.contains('.') {
        return Err(ShareLinkError::MalformedToken(
            "share payload body is empty or contains extra `.` delimiters".to_owned(),
        ));
    }

    let raw_bytes = base64url_decode(body)?;
    let json_bytes = match codec {
        "r" => {
            if raw_bytes.len() > MAX_SHARE_DECOMPRESSED_BYTES {
                return Err(ShareLinkError::PayloadTooLarge {
                    actual: raw_bytes.len(),
                    limit: MAX_SHARE_DECOMPRESSED_BYTES,
                });
            }
            raw_bytes
        }
        "z" => {
            let mut decoder = DeflateDecoder::new(raw_bytes.as_slice());
            let mut out =
                Vec::with_capacity((raw_bytes.len() * 2).min(MAX_SHARE_DECOMPRESSED_BYTES));
            let limit = (MAX_SHARE_DECOMPRESSED_BYTES as u64) + 1;
            decoder
                .by_ref()
                .take(limit)
                .read_to_end(&mut out)
                .map_err(|err| ShareLinkError::CorruptCompression(err.to_string()))?;
            if out.len() > MAX_SHARE_DECOMPRESSED_BYTES {
                return Err(ShareLinkError::PayloadTooLarge {
                    actual: out.len(),
                    limit: MAX_SHARE_DECOMPRESSED_BYTES,
                });
            }
            out
        }
        other => return Err(ShareLinkError::UnsupportedCodec(other.to_owned())),
    };

    let text = std::str::from_utf8(&json_bytes).map_err(|_| ShareLinkError::InvalidUtf8)?;
    let wire: WirePayload =
        serde_json::from_str(text).map_err(|err| ShareLinkError::InvalidJson(err.to_string()))?;

    let payload = SharePayload {
        kind: wire.k,
        example: wire.e,
        name: wire.n,
        source: wire.s,
        params: wire.p,
    };
    payload.validate()?;
    Ok(payload)
}

/// Extract the `<token>` from a URL fragment (`#share=<token>` or `https://usecad.io/app/#share=<token>`).
pub fn parse_share_fragment(raw_url_or_fragment: &str) -> Result<String, ShareLinkError> {
    let trimmed = raw_url_or_fragment.trim();
    let hash_part = match trimmed.split_once('#') {
        Some((_, after)) => after,
        None => trimmed,
    };
    for part in hash_part.split('&') {
        if let Some(val) = part.strip_prefix("share=") {
            if val.trim().is_empty() {
                return Err(ShareLinkError::EmptyToken);
            }
            return Ok(val.trim().to_owned());
        }
    }
    Err(ShareLinkError::MalformedToken(
        "missing `#share=<payload>` fragment".to_owned(),
    ))
}

/// Build a canonical `https://usecad.io/app/#share=<token>` URL from a validated [`SharePayload`].
pub fn build_share_url(payload: &SharePayload) -> Result<(String, String), ShareLinkError> {
    let token = encode_share_token(payload)?;
    Ok((format!("{SHARE_BASE_URL}#share={token}"), token))
}

/// Build a canonical `https://usecad.io/app/?example=<slug>[&p.<name>=<value>...]` URL.
pub fn build_example_url(
    slug: &str,
    params: &BTreeMap<String, ShareParamValue>,
) -> Result<String, ShareLinkError> {
    if !is_valid_slug(slug) {
        return Err(ShareLinkError::InvalidSchema(format!(
            "invalid example slug `{slug}`"
        )));
    }
    if params.len() > MAX_SHARE_PARAMS {
        return Err(ShareLinkError::TooManyParams {
            actual: params.len(),
            limit: MAX_SHARE_PARAMS,
        });
    }
    let mut url = format!("{SHARE_BASE_URL}?example={slug}");
    for (name, val) in params {
        if !is_valid_param_name(name) {
            return Err(ShareLinkError::InvalidParam(format!(
                "invalid parameter identifier `{name}`"
            )));
        }
        url.push_str("&p.");
        url.push_str(name);
        url.push('=');
        match val {
            ShareParamValue::Bool(b) => url.push_str(if *b { "true" } else { "false" }),
            ShareParamValue::Number(v) => {
                if !v.is_finite() {
                    return Err(ShareLinkError::InvalidParam(format!(
                        "parameter `{name}` must be finite"
                    )));
                }
                use std::fmt::Write as _;
                let _ = write!(url, "{v}");
            }
        }
    }
    Ok(url)
}

/// Apply scalar and boolean parameter overrides to a `.rs` Rust DSL source in one linear pass
/// (falling back to `cadio_design::rewrite_param_literal` for multi-line declarations).
pub fn apply_rust_param_overrides(
    source: &str,
    overrides: &BTreeMap<String, ShareParamValue>,
) -> Result<String, String> {
    if overrides.is_empty() {
        return Ok(source.to_owned());
    }
    let mut current = source.to_owned();
    for (name, value) in overrides {
        match value {
            ShareParamValue::Number(num) => {
                if !num.is_finite() {
                    return Err(format!("parameter `{name}` must be finite"));
                }
                current = cadio_design::rewrite_param_literal(&current, name, *num)
                    .map_err(|err| format!("failed overriding `{name}`: {err}"))?;
            }
            ShareParamValue::Bool(flag) => {
                current = rewrite_bool_const_line(&current, name, *flag)?;
            }
        }
    }
    Ok(current)
}

fn rewrite_bool_const_line(source: &str, name: &str, value: bool) -> Result<String, String> {
    let mut out = String::with_capacity(source.len() + 16);
    let mut replaced = false;
    let literal = if value { "true" } else { "false" };
    let prefix = format!("const {name}");

    let mut lex = crate::plugins::dsl_package::RustLineLexState::default();
    for (idx, line) in source.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if !lex.advance_line_is_clean_top_level(line) {
            out.push_str(line);
            continue;
        }
        let code_only = line.split_once("//").map_or(line, |(head, _)| head).trim();
        let code_no_pub = code_only.strip_prefix("pub ").map_or(code_only, str::trim);
        if !replaced && code_no_pub.starts_with(&prefix) {
            let after = &code_no_pub[prefix.len()..];
            let valid_boundary = after
                .bytes()
                .next()
                .is_some_and(|b| b == b':' || b.is_ascii_whitespace());
            if valid_boundary && code_no_pub.contains("bool") && code_no_pub.ends_with(';') {
                let indent_len = line.len() - line.trim_start().len();
                let indent = &line[..indent_len];
                let vis = if code_only.starts_with("pub ") {
                    "pub "
                } else {
                    ""
                };
                out.push_str(indent);
                out.push_str(vis);
                out.push_str("const ");
                out.push_str(name);
                out.push_str(": bool = ");
                out.push_str(literal);
                out.push(';');
                replaced = true;
                continue;
            }
        }
        out.push_str(line);
    }
    if source.ends_with('\n') {
        out.push('\n');
    }
    if !replaced {
        return Err(format!(
            "boolean parameter `{name}` has no matching `const {name}: bool = ...;` declaration"
        ));
    }
    Ok(out)
}

/// Convert the active [`Session`] into the most compact lossless [`SharePayload`]:
/// 1. Lossless `.rs` Rust DSL source (preserving `#[param(range)]` sliders + current param values)
///    when authored as `.rs` and free of unrepresented metadata/material divergence.
/// 2. Otherwise the complete `# cadio-document 2` `.cadio` program text (preserving all
///    parameters, custom features, materials, configurations, and features).
pub fn session_to_share_payload(session: &Session) -> Result<SharePayload, ShareLinkError> {
    if session.features().is_empty() && session.authored_rust_source().is_none() {
        return Err(ShareLinkError::EmptyScene);
    }

    let document = crate::session::program::save(session);
    let stem = sanitize_share_name(session.name());

    let can_use_rust = document.units == cadio_model::Unit::Millimetre
        && document.configurations.is_empty()
        && document.active_configuration.is_none()
        && document.custom_features.is_empty()
        && find_local_file_dependency(&document).is_none();

    if can_use_rust
        && let Some(authored) = session.authored_rust_source()
        && validate_dsl_source_safety(authored).is_ok()
        && let Ok(ev) = cadio_design::eval_rust_dsl(authored)
        && ev.document.entity_materials == document.entity_materials
    {
        // Only emit overrides for writable declared `#[param]` constants whose document
        // parameter expression actually changed from the authored source (excluding derived
        // local `let` bindings such as `r_in`/`r_out` in `cable_clip.rs`). If any non-writable
        // or non-schema parameter was mutated, fall back losslessly to `.cadio`.
        let schema_ids: Option<BTreeSet<String>> = if authored.contains("//! @cadio-feature") {
            crate::plugins::DslFeaturePackage::from_bundled_source(authored)
                .ok()
                .map(|pkg| pkg.schema.params.iter().map(|p| p.id.clone()).collect())
        } else {
            None
        };
        let writable_declared: BTreeSet<&str> = session
            .declared_params()
            .iter()
            .filter(|p| p.ownership.is_writable())
            .map(|p| p.name.as_str())
            .collect();

        let mut params = BTreeMap::new();
        let mut lossless = true;
        for (k, live_expr) in session.parameters() {
            let base_expr = ev.document.parameters.get(k);
            if base_expr.is_some_and(|b| {
                let b = b.trim();
                let l = live_expr.trim();
                b == l
                    || match (b.parse::<f64>(), l.parse::<f64>()) {
                        (Ok(bv), Ok(lv)) if bv.is_finite() && lv.is_finite() => {
                            (bv - lv).abs() <= 1e-12
                        }
                        _ => false,
                    }
            }) {
                continue;
            }
            let allowed_in_schema = schema_ids.as_ref().is_none_or(|ids| ids.contains(k));
            let live_val = session.evaluated_parameters().get(k).copied();
            if let Some(v) = live_val
                && v.is_finite()
                && is_valid_param_name(k)
                && writable_declared.contains(k.as_str())
                && allowed_in_schema
                && params.len() < MAX_SHARE_PARAMS
            {
                params.insert(k.clone(), ShareParamValue::Number(v));
            } else {
                lossless = false;
                break;
            }
        }
        // Also ensure no baseline parameter was removed from the session.
        if lossless
            && ev
                .document
                .parameters
                .keys()
                .any(|k| !session.parameters().contains_key(k))
        {
            lossless = false;
        }
        if lossless {
            let payload = SharePayload {
                kind: SharePayloadKind::Rs,
                example: None,
                name: Some(format!("{stem}.rs")),
                source: Some(authored.to_owned()),
                params,
            };
            payload.validate()?;
            return Ok(payload);
        }
    }

    if let Some(detail) = find_local_file_dependency(&document) {
        return Err(ShareLinkError::LocalFileDependency(detail));
    }

    let mut portable_doc = document;
    portable_doc
        .program
        .retain(|record| !record.command.starts_with("doc.export_"));
    let cadio_text = portable_doc.to_text();
    let payload = SharePayload {
        kind: SharePayloadKind::Cadio,
        example: None,
        name: Some(format!("{stem}.cadio")),
        source: Some(cadio_text),
        params: BTreeMap::new(),
    };
    payload.validate()?;
    Ok(payload)
}

fn find_local_file_dependency(document: &cadio_model::Document) -> Option<String> {
    if !document.links.is_empty() {
        return Some(format!(
            "{} external document link(s)",
            document.links.len()
        ));
    }
    for record in &document.program {
        match record.command.as_str() {
            "doc.import_step" | "doc.import_assembly" => {
                if record.params.get("text").and_then(Value::as_str).is_none() {
                    let path = record
                        .params
                        .get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("<local path>");
                    return Some(format!("`{}` from `{path}`", record.command));
                }
            }
            cadio_model::commands::IMPORT_SUBASSEMBLY | "doc.import_dxf" | "doc.import_svg" => {
                let path = record
                    .params
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("<local path>");
                return Some(format!("`{}` from `{path}`", record.command));
            }
            _ => {}
        }
    }
    None
}

/// Encode the active [`Session`] directly into `(full_url, share_token)` ready for clipboard copy.
pub fn encode_session_share_url(session: &Session) -> Result<(String, String), ShareLinkError> {
    let payload = session_to_share_payload(session)?;
    build_share_url(&payload)
}

fn sanitize_share_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "cadio_model".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_round_trips_and_rejects_non_canonical_tails() {
        for bytes in [
            &[0u8][..],
            &[0u8, 255][..],
            &[1u8, 2, 3][..],
            &[0u8, 1, 2, 3, 4, 250, 251, 252, 253, 254, 255][..],
        ] {
            let enc = base64url_encode(bytes);
            assert!(!enc.contains('=') && !enc.contains('+') && !enc.contains('/'));
            assert_eq!(base64url_decode(&enc).expect("decode"), bytes);
        }

        for bad in ["", "a", "ab==", "ab+c", "ab/c", "AB"] {
            assert!(
                base64url_decode(bad).is_err(),
                "must refuse invalid base64url `{bad}`"
            );
        }
    }

    #[test]
    fn share_token_round_trips_and_rejects_malformed_and_zip_bomb_payloads() {
        let ex = SharePayload {
            kind: SharePayloadKind::Example,
            example: Some("motor_plate".to_owned()),
            name: None,
            source: None,
            params: BTreeMap::from([
                ("bore".to_owned(), ShareParamValue::Number(22.4)),
                ("thickness".to_owned(), ShareParamValue::Number(8.0)),
            ]),
        };
        let (url, token) = build_share_url(&ex).expect("build share url");
        assert!(url.starts_with("https://usecad.io/app/#share=v1."));
        assert_eq!(parse_share_fragment(&url).expect("extract token"), token);
        assert_eq!(decode_share_token(&token).expect("decode example"), ex);

        // Large Rust DSL payload compresses with `v1.z.`
        let rs_src = crate::plugins::EMBEDDED_BEARING_BOSS_DSL.to_owned();
        let rs_payload = SharePayload {
            kind: SharePayloadKind::Rs,
            example: None,
            name: Some("bearing_boss.rs".to_owned()),
            source: Some(rs_src.clone()),
            params: BTreeMap::from([
                ("bore_diameter".to_owned(), ShareParamValue::Number(28.0)),
                ("bolt_circle".to_owned(), ShareParamValue::Bool(false)),
            ]),
        };
        let rs_token = encode_share_token(&rs_payload).expect("encode rs");
        assert!(
            rs_token.starts_with("v1.z."),
            "expected deflate compression for .rs source"
        );
        assert!(
            rs_token.len() < rs_src.len() / 2,
            "compressed share token ({}) should beat 50% of raw .rs size ({})",
            rs_token.len(),
            rs_src.len()
        );
        assert_eq!(
            decode_share_token(&rs_token).expect("decode rs"),
            rs_payload
        );

        // Zip-bomb (tiny deflate expanding past 128 KiB) must refuse cleanly.
        let bomb_json = format!(
            r#"{{"k":"cadio","s":"{}"}}"#,
            "A".repeat(MAX_SHARE_DECOMPRESSED_BYTES + 4096)
        );
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
        enc.write_all(bomb_json.as_bytes()).expect("write bomb");
        let bomb_comp = enc.finish().expect("finish bomb");
        assert!(bomb_comp.len() < 1024);
        let bomb_token = format!("v1.z.{}", base64url_encode(&bomb_comp));
        assert!(matches!(
            decode_share_token(&bomb_token),
            Err(ShareLinkError::PayloadTooLarge { .. })
        ));

        // Unsafe Rust inside share link must be refused at decode time.
        let unsafe_json = br#"{"k":"rs","s":"pub fn p() -> Part { unsafe { Part::new(\"x\") } }"}"#;
        let unsafe_token = format!("v1.r.{}", base64url_encode(unsafe_json));
        assert!(matches!(
            decode_share_token(&unsafe_token),
            Err(ShareLinkError::UnsafeSource(_))
        ));
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn share_link_refuses_path_only_local_imports_allows_inline_step_and_strips_export_paths() {
        let reg = crate::session::Registry::new(crate::session::builtin());
        let ui = crate::session::UiSnapshot::default();

        // Build a valid minimal STEP file on disk from a clean box.
        let mut src_session = Session::new();
        reg.call(
            "doc.create_body",
            serde_json::json!({ "width": 12.0, "height": 8.0, "above": 5.0 }),
            &mut src_session,
            &ui,
        )
        .expect("create body");
        let tmp_step = std::env::temp_dir().join(format!(
            "cadio-share-local-import-{}.step",
            std::process::id()
        ));
        let tmp_step_str = tmp_step.to_string_lossy().into_owned();
        reg.call(
            "doc.export_step",
            serde_json::json!({ "path": tmp_step_str }),
            &mut src_session,
            &ui,
        )
        .expect("export step");

        // 1. Native `doc.export_step` record in history must not leak local filesystem paths into
        //    generated `#share=` `.cadio` payloads.
        let export_payload =
            session_to_share_payload(&src_session).expect("share body after export");
        assert_eq!(export_payload.kind, SharePayloadKind::Cadio);
        assert!(
            !export_payload
                .source
                .as_deref()
                .unwrap_or("")
                .contains(&tmp_step_str),
            "generated share link must strip doc.export_* local paths"
        );

        // 2. Native path-only `doc.import_step` (without inline `text`) must be refused honestly.
        let mut path_import = Session::new();
        reg.call(
            "doc.import_step",
            serde_json::json!({ "path": tmp_step_str }),
            &mut path_import,
            &ui,
        )
        .expect("import local step by path");
        let refused = session_to_share_payload(&path_import)
            .expect_err("path-only doc.import_step must refuse share link generation");
        assert!(
            matches!(refused, ShareLinkError::LocalFileDependency(_)),
            "expected LocalFileDependency, got {refused:?}"
        );

        // 3. In-memory STEP import WITH inline `text` stays portable and shareable.
        let step_text = std::fs::read_to_string(&tmp_step).expect("read step");
        let _ = std::fs::remove_file(&tmp_step);
        let mut inline_import = Session::new();
        reg.call(
            "doc.import_step",
            serde_json::json!({ "path": "part.step", "text": step_text }),
            &mut inline_import,
            &ui,
        )
        .expect("import inline step text");
        let inline_payload = session_to_share_payload(&inline_import)
            .expect("inline text doc.import_step remains shareable");
        assert_eq!(inline_payload.kind, SharePayloadKind::Cadio);

        // 4. Boolean override skips declarations inside multiline block comments.
        let commented_rs = "/*\nconst flag: bool = false;\n*/\nconst flag: bool = true;\n";
        let mut overrides = BTreeMap::new();
        overrides.insert("flag".to_owned(), ShareParamValue::Bool(false));
        let rewritten =
            apply_rust_param_overrides(commented_rs, &overrides).expect("rewrite real bool const");
        assert!(
            rewritten.contains("/*\nconst flag: bool = false;\n*/\nconst flag: bool = false;\n"),
            "commented bool must be untouched and real bool rewritten:\n{rewritten}"
        );
    }

    #[test]
    #[ignore]
    #[cfg(not(target_arch = "wasm32"))]
    fn measure_share_and_cold_boot_hot_paths() {
        use std::time::Instant;

        // 1. Cold plugin host init: eager (21 * from_source + eager wasmi compile) vs lazy bundled.
        let t_eager_start = Instant::now();
        let mut eager_count = 0usize;
        for &(_, src) in crate::plugins::BUNDLED_DSL_PACKAGES {
            let pkg = crate::plugins::DslFeaturePackage::from_source(src).expect("eager dsl");
            eager_count += pkg.schema.params.len();
        }
        let eager_wasm = crate::plugins::CompiledWasmPlugin::from_bytes(
            crate::plugins::EMBEDDED_FINNED_HEATSINK_WASM,
            crate::plugins::WasmSandboxLimits::default(),
        )
        .expect("eager wasm");
        let eager_ms = t_eager_start.elapsed().as_secs_f64() * 1000.0;

        let t_lazy_start = Instant::now();
        let mut lazy_count = 0usize;
        for &(_, src) in crate::plugins::BUNDLED_DSL_PACKAGES {
            let pkg =
                crate::plugins::DslFeaturePackage::from_bundled_source(src).expect("lazy dsl");
            lazy_count += pkg.schema.params.len();
        }
        let lazy_cold_ms = t_lazy_start.elapsed().as_secs_f64() * 1000.0;

        // Warm subsequent `CustomFeaturePluginHost::with_defaults()` clone latency.
        let _ = crate::plugins::CustomFeaturePluginHost::with_defaults();
        let warm_iters = 500usize;
        let t_warm = Instant::now();
        for _ in 0..warm_iters {
            let host = crate::plugins::CustomFeaturePluginHost::with_defaults();
            std::hint::black_box(host);
        }
        let warm_us = t_warm.elapsed().as_secs_f64() * 1e6 / (warm_iters as f64);

        // 2. Single-pass O(L) specialization vs multi-pass rewrite on 8-param `flange_collar.rs`.
        let fc_src = crate::plugins::EMBEDDED_FLANGE_COLLAR_DSL;
        let fc_pkg = crate::plugins::DslFeaturePackage::from_bundled_source(fc_src).expect("fc");
        let fc_json = serde_json::json!({
            "shaft_diameter": 14.0,
            "collar_od": 30.0,
            "collar_length": 22.0,
            "flange_od": 58.0,
            "flange_thickness": 7.0,
            "bolt_count": 6,
            "keyway": false,
            "set_screw": false
        });
        let fc_map = BTreeMap::from([
            ("shaft_diameter".to_owned(), ShareParamValue::Number(14.0)),
            ("collar_od".to_owned(), ShareParamValue::Number(30.0)),
            ("collar_length".to_owned(), ShareParamValue::Number(22.0)),
            ("flange_od".to_owned(), ShareParamValue::Number(58.0)),
            ("flange_thickness".to_owned(), ShareParamValue::Number(7.0)),
            ("bolt_count".to_owned(), ShareParamValue::Number(6.0)),
            ("keyway".to_owned(), ShareParamValue::Bool(false)),
            ("set_screw".to_owned(), ShareParamValue::Bool(false)),
        ]);
        let spec_iters = 500usize;
        let t_multi = Instant::now();
        for _ in 0..spec_iters {
            let out = apply_rust_param_overrides(fc_src, &fc_map).expect("multi");
            std::hint::black_box(out);
        }
        let multi_us = t_multi.elapsed().as_secs_f64() * 1e6 / (spec_iters as f64);

        let t_single = Instant::now();
        for _ in 0..spec_iters {
            let out = fc_pkg.validate_and_specialize(&fc_json).expect("single");
            std::hint::black_box(out);
        }
        let single_us = t_single.elapsed().as_secs_f64() * 1e6 / (spec_iters as f64);

        // 3. Share codec encode/decode throughput (`v1.z.` compressed `.rs` + `v1.r.` example).
        let rs_payload = SharePayload {
            kind: SharePayloadKind::Rs,
            example: None,
            name: Some("bearing_boss.rs".to_owned()),
            source: Some(crate::plugins::EMBEDDED_BEARING_BOSS_DSL.to_owned()),
            params: BTreeMap::from([
                ("bore_diameter".to_owned(), ShareParamValue::Number(28.0)),
                ("bolt_circle".to_owned(), ShareParamValue::Bool(false)),
            ]),
        };
        let rs_token = encode_share_token(&rs_payload).expect("encode rs");
        let codec_iters = 1000usize;
        let t_dec = Instant::now();
        for _ in 0..codec_iters {
            let dec = decode_share_token(&rs_token).expect("decode rs");
            std::hint::black_box(dec);
        }
        let dec_us = t_dec.elapsed().as_secs_f64() * 1e6 / (codec_iters as f64);
        let raw_bytes = crate::plugins::EMBEDDED_BEARING_BOSS_DSL.len();
        let dec_mibs = (raw_bytes as f64) / (dec_us * 1e-6) / (1024.0 * 1024.0);

        let t_enc = Instant::now();
        for _ in 0..codec_iters {
            let tok = encode_share_token(&rs_payload).expect("encode rs");
            std::hint::black_box(tok);
        }
        let enc_us = t_enc.elapsed().as_secs_f64() * 1e6 / (codec_iters as f64);

        // 4. 1-pass atomic `.cadio` override vs naive `open` + N × `doc.set_parameter`.
        let motor_src = include_str!("../../../../examples/gallery/motor_plate.cadio");
        let reg = crate::session::Registry::new(crate::session::builtin());
        let ui = crate::session::UiSnapshot::default();
        let rebuild_iters = 15usize;
        let t_naive = Instant::now();
        for _ in 0..rebuild_iters {
            let mut s = Session::new();
            reg.call(
                "doc.load_text",
                serde_json::json!({ "text": motor_src }),
                &mut s,
                &ui,
            )
            .expect("load");
            reg.call(
                "doc.set_parameter",
                serde_json::json!({ "name": "bore", "expr": "24" }),
                &mut s,
                &ui,
            )
            .expect("set bore");
            reg.call(
                "doc.set_parameter",
                serde_json::json!({ "name": "thickness", "expr": "8" }),
                &mut s,
                &ui,
            )
            .expect("set thickness");
            std::hint::black_box(s.revision());
        }
        let naive_ms = t_naive.elapsed().as_secs_f64() * 1000.0 / (rebuild_iters as f64);

        let t_onepass = Instant::now();
        for _ in 0..rebuild_iters {
            let mut doc = cadio_model::Document::parse(motor_src).expect("parse");
            doc.parameters.insert("bore".to_owned(), "24".to_owned());
            doc.parameters
                .insert("thickness".to_owned(), "8".to_owned());
            let mut s = Session::new();
            reg.call(
                "doc.load_text",
                serde_json::json!({ "text": doc.to_text() }),
                &mut s,
                &ui,
            )
            .expect("onepass load");
            std::hint::black_box(s.revision());
        }
        let onepass_ms = t_onepass.elapsed().as_secs_f64() * 1000.0 / (rebuild_iters as f64);

        eprintln!(
            "HOT_PATH_BENCH: eager_cold_init_ms={eager_ms:.2} (params={eager_count}, wasm_sha={}) lazy_cold_init_ms={lazy_cold_ms:.2} (params={lazy_count}) speedup={:.1}x warm_with_defaults_us={warm_us:.2}",
            &eager_wasm.sha256[..8],
            eager_ms / lazy_cold_ms.max(1e-6)
        );
        eprintln!(
            "HOT_PATH_BENCH: specialize_8param_multipass_us={multi_us:.1} singlepass_us={single_us:.1} speedup={:.1}x",
            multi_us / single_us.max(1e-6)
        );
        eprintln!(
            "HOT_PATH_BENCH: share_rs_raw_bytes={raw_bytes} token_chars={} ratio={:.2}x encode_us={enc_us:.1} decode_us={dec_us:.1} decode_MiB_s={dec_mibs:.1}",
            rs_token.len(),
            (raw_bytes as f64) / (rs_token.len() as f64)
        );
        eprintln!(
            "HOT_PATH_BENCH: url_open_2param_naive_ms={naive_ms:.2} onepass_atomic_ms={onepass_ms:.2} speedup={:.2}x",
            naive_ms / onepass_ms.max(1e-6)
        );
    }
}
