/**
 * Deterministic URL-safe parametric share codec for https://usecad.io/app/
 *
 * Wire format (`cadio-share-v1`):
 *   - Query example mode:  https://usecad.io/app/?example=<slug>[&p.<name>=<value>...]
 *   - Hash payload mode:   https://usecad.io/app/#share=v1.<codec>.<base64url_nopad>
 *     where <codec> is:
 *       - `r`: uncompressed canonical UTF-8 JSON
 *       - `z`: RFC 1951 raw DEFLATE compressed canonical UTF-8 JSON
 *
 * Matches `crates/cadio-app/src/web/share_link.rs` byte-for-byte.
 */

export const SHARE_BASE_URL = 'https://usecad.io/app/'
export const SHARE_VERSION = 'v1'
export const MAX_SHARE_TOKEN_BYTES = 32_768
export const MAX_SHARE_DECOMPRESSED_BYTES = 131_072
export const MAX_SHARE_PARAMS = 128

const SLUG_RE = /^[A-Za-z0-9][A-Za-z0-9_./-]{0,63}$/
const PARAM_NAME_RE = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/
const NAME_MAX_LEN = 96

const B64_ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_'
const B64_LUT = new Int16Array(128).fill(-1)
for (let i = 0; i < B64_ALPHABET.length; i++) {
  B64_LUT[B64_ALPHABET.charCodeAt(i)] = i
}

const textEncoder = new TextEncoder()
const textDecoder = new TextDecoder('utf-8', { fatal: true })

export class ShareLinkError extends Error {
  constructor(code, message) {
    super(message)
    this.name = 'ShareLinkError'
    this.code = code
  }
}

export function base64UrlEncode(bytes) {
  const src = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes)
  const out = []
  let i = 0
  for (; i + 2 < src.length; i += 3) {
    const triple = (src[i] << 16) | (src[i + 1] << 8) | src[i + 2]
    out.push(
      B64_ALPHABET[(triple >>> 18) & 63],
      B64_ALPHABET[(triple >>> 12) & 63],
      B64_ALPHABET[(triple >>> 6) & 63],
      B64_ALPHABET[triple & 63],
    )
  }
  const rem = src.length - i
  if (rem === 1) {
    const b0 = src[i]
    out.push(B64_ALPHABET[b0 >>> 2], B64_ALPHABET[(b0 & 0x03) << 4])
  } else if (rem === 2) {
    const b0 = src[i]
    const b1 = src[i + 1]
    out.push(
      B64_ALPHABET[b0 >>> 2],
      B64_ALPHABET[((b0 & 0x03) << 4) | (b1 >>> 4)],
      B64_ALPHABET[(b1 & 0x0f) << 2],
    )
  }
  return out.join('')
}

export function base64UrlDecode(text) {
  if (typeof text !== 'string' || text.length === 0) {
    throw new ShareLinkError('malformed_base64', 'Share payload body is empty.')
  }
  const rem = text.length & 3
  if (rem === 1) {
    throw new ShareLinkError('malformed_base64', 'Share payload has an invalid base64url length.')
  }
  const outLen = ((text.length >>> 2) * 3) + (rem === 2 ? 1 : rem === 3 ? 2 : 0)
  const out = new Uint8Array(outLen)
  let inIdx = 0
  let outIdx = 0

  const decodeChar = chCode => {
    if (chCode >= 128) return -1
    return B64_LUT[chCode]
  }

  const fullGroups = text.length - rem
  while (inIdx < fullGroups) {
    const a = decodeChar(text.charCodeAt(inIdx++))
    const b = decodeChar(text.charCodeAt(inIdx++))
    const c = decodeChar(text.charCodeAt(inIdx++))
    const d = decodeChar(text.charCodeAt(inIdx++))
    if ((a | b | c | d) < 0) {
      throw new ShareLinkError('malformed_base64', 'Share payload contains illegal base64url characters.')
    }
    const triple = (a << 18) | (b << 12) | (c << 6) | d
    out[outIdx++] = (triple >>> 16) & 0xff
    out[outIdx++] = (triple >>> 8) & 0xff
    out[outIdx++] = triple & 0xff
  }

  if (rem === 2) {
    const a = decodeChar(text.charCodeAt(inIdx++))
    const b = decodeChar(text.charCodeAt(inIdx++))
    if ((a | b) < 0) {
      throw new ShareLinkError('malformed_base64', 'Share payload contains illegal base64url characters.')
    }
    if ((b & 0x0f) !== 0) {
      throw new ShareLinkError('malformed_base64', 'Share payload has non-canonical trailing base64url bits.')
    }
    out[outIdx++] = (a << 2) | (b >>> 4)
  } else if (rem === 3) {
    const a = decodeChar(text.charCodeAt(inIdx++))
    const b = decodeChar(text.charCodeAt(inIdx++))
    const c = decodeChar(text.charCodeAt(inIdx++))
    if ((a | b | c) < 0) {
      throw new ShareLinkError('malformed_base64', 'Share payload contains illegal base64url characters.')
    }
    if ((c & 0x03) !== 0) {
      throw new ShareLinkError('malformed_base64', 'Share payload has non-canonical trailing base64url bits.')
    }
    out[outIdx++] = (a << 2) | (b >>> 4)
    out[outIdx++] = ((b & 0x0f) << 4) | (c >>> 2)
  }

  return out
}

export function validateSharePayload(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    throw new ShareLinkError('invalid_schema', 'Share payload must decode to a JSON object.')
  }
  const allowedKeys = new Set(['k', 'e', 'n', 's', 'p'])
  for (const key of Object.keys(raw)) {
    if (!allowedKeys.has(key)) {
      throw new ShareLinkError('invalid_schema', `Share payload contains unexpected field "${key}".`)
    }
  }

  const kind = raw.k
  if (kind !== 'example' && kind !== 'rs' && kind !== 'cadio') {
    throw new ShareLinkError('invalid_schema', `Unsupported share payload kind "${String(kind)}".`)
  }

  const canonical = { k: kind }

  if (kind === 'example') {
    if (typeof raw.e !== 'string' || !SLUG_RE.test(raw.e) || raw.e.includes('..')) {
      throw new ShareLinkError('invalid_schema', 'Example share payload requires a valid example slug.')
    }
    if (raw.s !== undefined) {
      throw new ShareLinkError('invalid_schema', 'Example share payload cannot also embed raw source text.')
    }
    canonical.e = raw.e
  } else {
    if (raw.e !== undefined) {
      throw new ShareLinkError('invalid_schema', 'Source share payload cannot specify an example slug.')
    }
    if (typeof raw.s !== 'string' || raw.s.trim().length === 0) {
      throw new ShareLinkError('invalid_schema', 'Source share payload requires non-empty source text.')
    }
    if (raw.n !== undefined) {
      if (typeof raw.n !== 'string' || raw.n.trim().length === 0 || raw.n.length > NAME_MAX_LEN) {
        throw new ShareLinkError('invalid_schema', 'Share payload name must be a non-empty string up to 96 characters.')
      }
      canonical.n = raw.n.trim()
    }
    canonical.s = raw.s
  }

  if (raw.p !== undefined) {
    if (!raw.p || typeof raw.p !== 'object' || Array.isArray(raw.p)) {
      throw new ShareLinkError('invalid_schema', 'Share payload parameters ("p") must be an object.')
    }
    const entries = Object.entries(raw.p)
    if (entries.length > MAX_SHARE_PARAMS) {
      throw new ShareLinkError(
        'too_many_params',
        `Share payload carries ${entries.length} parameters (max ${MAX_SHARE_PARAMS}).`,
      )
    }
    entries.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    if (entries.length > 0) {
      const sorted = {}
      for (const [name, value] of entries) {
        if (!PARAM_NAME_RE.test(name)) {
          throw new ShareLinkError('invalid_param', `Invalid share parameter name "${name}".`)
        }
        if (typeof value === 'number') {
          if (!Number.isFinite(value)) {
            throw new ShareLinkError('invalid_param', `Share parameter "${name}" must be finite.`)
          }
          sorted[name] = value
        } else if (typeof value === 'boolean') {
          sorted[name] = value
        } else {
          throw new ShareLinkError(
            'invalid_param',
            `Share parameter "${name}" must be a finite number or boolean.`,
          )
        }
      }
      canonical.p = sorted
    }
  }

  return canonical
}

async function deflateRaw(bytes) {
  const cs = new CompressionStream('deflate-raw')
  const writer = cs.writable.getWriter()
  const writePromise = writer.write(bytes).then(() => writer.close())
  const chunks = []
  const reader = cs.readable.getReader()
  let total = 0
  while (true) {
    const { done, value } = await reader.read()
    if (done) break
    chunks.push(value)
    total += value.byteLength
  }
  await writePromise
  const out = new Uint8Array(total)
  let off = 0
  for (const chunk of chunks) {
    out.set(chunk, off)
    off += chunk.byteLength
  }
  return out
}

async function inflateRawBounded(bytes, maxBytes) {
  const ds = new DecompressionStream('deflate-raw')
  const writer = ds.writable.getWriter()
  const writePromise = writer.write(bytes).then(() => writer.close()).catch(() => {})
  const reader = ds.readable.getReader()
  const chunks = []
  let total = 0
  try {
    while (true) {
      const { done, value } = await reader.read()
      if (done) break
      total += value.byteLength
      if (total > maxBytes) {
        await reader.cancel('decompressed payload exceeds size cap').catch(() => {})
        throw new ShareLinkError(
          'payload_too_large',
          `Decompressed share link exceeds the ${Math.round(maxBytes / 1024)} KiB limit.`,
        )
      }
      chunks.push(value)
    }
  } catch (err) {
    if (err instanceof ShareLinkError) throw err
    throw new ShareLinkError('corrupt_compression', 'Share link compressed payload is corrupted.')
  } finally {
    await writePromise
  }
  const out = new Uint8Array(total)
  let off = 0
  for (const chunk of chunks) {
    out.set(chunk, off)
    off += chunk.byteLength
  }
  return out
}

export async function encodeShareToken(payload) {
  const canonical = validateSharePayload(payload)
  const rawBytes = textEncoder.encode(JSON.stringify(canonical))
  if (rawBytes.byteLength > MAX_SHARE_DECOMPRESSED_BYTES) {
    throw new ShareLinkError(
      'payload_too_large',
      `Share payload (${rawBytes.byteLength} B) exceeds ${MAX_SHARE_DECOMPRESSED_BYTES} B limit.`,
    )
  }

  let codec = 'r'
  let bodyBytes = rawBytes
  if (rawBytes.byteLength >= 48) {
    const compressed = await deflateRaw(rawBytes)
    if (compressed.byteLength < rawBytes.byteLength) {
      codec = 'z'
      bodyBytes = compressed
    }
  }

  const token = `${SHARE_VERSION}.${codec}.${base64UrlEncode(bodyBytes)}`
  if (token.length > MAX_SHARE_TOKEN_BYTES) {
    throw new ShareLinkError(
      'token_too_large',
      `Encoded share link (${token.length} chars) exceeds ${MAX_SHARE_TOKEN_BYTES} char URL cap.`,
    )
  }
  return token
}

export function prevalidateShareToken(rawToken) {
  if (typeof rawToken !== 'string') {
    throw new ShareLinkError('empty_token', 'Missing share payload after #share=.')
  }
  const token = rawToken.trim()
  if (token.length === 0) {
    throw new ShareLinkError('empty_token', 'Share link is empty after #share=.')
  }
  if (token.length > MAX_SHARE_TOKEN_BYTES) {
    throw new ShareLinkError(
      'token_too_large',
      `Share link (${token.length} chars) exceeds the ${MAX_SHARE_TOKEN_BYTES} char limit.`,
    )
  }
  const firstDot = token.indexOf('.')
  const secondDot = firstDot === -1 ? -1 : token.indexOf('.', firstDot + 1)
  if (firstDot === -1 || secondDot === -1) {
    throw new ShareLinkError(
      'malformed_token',
      'Malformed share link: expected v1.<codec>.<payload>.',
    )
  }
  const version = token.slice(0, firstDot)
  const codec = token.slice(firstDot + 1, secondDot)
  const body = token.slice(secondDot + 1)
  if (version !== SHARE_VERSION) {
    throw new ShareLinkError(
      'unsupported_version',
      `Unsupported share link version "${version}" (expected "${SHARE_VERSION}").`,
    )
  }
  if (codec !== 'r' && codec !== 'z') {
    throw new ShareLinkError(
      'unsupported_codec',
      `Unsupported share link encoding "${codec}" (expected "r" or "z").`,
    )
  }
  if (body.length === 0 || body.includes('.')) {
    throw new ShareLinkError('malformed_token', 'Share link body is empty or malformed.')
  }
  return { token, version, codec, body }
}

export async function decodeShareToken(rawToken) {
  const { codec, body } = prevalidateShareToken(rawToken)
  const bytes = base64UrlDecode(body)
  let jsonBytes
  if (codec === 'r') {
    if (bytes.byteLength > MAX_SHARE_DECOMPRESSED_BYTES) {
      throw new ShareLinkError(
        'payload_too_large',
        `Share payload (${bytes.byteLength} B) exceeds ${MAX_SHARE_DECOMPRESSED_BYTES} B limit.`,
      )
    }
    jsonBytes = bytes
  } else {
    jsonBytes = await inflateRawBounded(bytes, MAX_SHARE_DECOMPRESSED_BYTES)
  }

  let text
  try {
    text = textDecoder.decode(jsonBytes)
  } catch {
    throw new ShareLinkError('invalid_utf8', 'Share payload is not valid UTF-8.')
  }

  let parsed
  try {
    parsed = JSON.parse(text)
  } catch {
    throw new ShareLinkError('invalid_json', 'Share payload is not valid JSON.')
  }

  return validateSharePayload(parsed)
}

export function extractShareTokenFromHash(hash) {
  if (typeof hash !== 'string' || hash.length === 0) return null
  const stripped = hash.startsWith('#') ? hash.slice(1) : hash
  if (!stripped) return null
  for (const part of stripped.split('&')) {
    if (part === 'share' || part.startsWith('share=')) {
      const raw = part.startsWith('share=') ? part.slice('share='.length) : ''
      try {
        return decodeURIComponent(raw)
      } catch {
        return raw
      }
    }
  }
  return null
}

function parseQueryParamOverrides(searchParams) {
  const overrides = {}
  let count = 0
  for (const [key, rawValue] of searchParams.entries()) {
    if (!key.startsWith('p.')) continue
    const name = key.slice(2)
    if (!PARAM_NAME_RE.test(name)) {
      throw new ShareLinkError('invalid_param', `Invalid query parameter name "${name}".`)
    }
    count += 1
    if (count > MAX_SHARE_PARAMS) {
      throw new ShareLinkError('too_many_params', `Too many parameter overrides (max ${MAX_SHARE_PARAMS}).`)
    }
    const trimmed = rawValue.trim()
    if (trimmed === 'true') {
      overrides[name] = true
    } else if (trimmed === 'false') {
      overrides[name] = false
    } else {
      const num = Number(trimmed)
      if (trimmed.length === 0 || !Number.isFinite(num)) {
        throw new ShareLinkError(
          'invalid_param',
          `Query parameter "p.${name}" must be a finite number or boolean (got "${rawValue}").`,
        )
      }
      overrides[name] = num
    }
  }
  return overrides
}

/**
 * Parse browser launch URL (`location.search`, `location.hash`) into a deterministic intent.
 * Hash `#share=` takes precedence over `?example=` when both are present.
 */
export function parseAppLaunchUrl(search, hash) {
  const shareToken = extractShareTokenFromHash(hash)
  if (shareToken !== null) {
    try {
      const { token } = prevalidateShareToken(shareToken)
      return { mode: 'share', token }
    } catch (err) {
      return {
        mode: 'error',
        code: err instanceof ShareLinkError ? err.code : 'malformed_token',
        message: err instanceof Error ? err.message : String(err),
      }
    }
  }

  const params = new URLSearchParams(search || '')
  const rawExample = params.get('example')
  if (rawExample !== null) {
    const slug = rawExample.trim()
    if (!SLUG_RE.test(slug) || slug.includes('..')) {
      return {
        mode: 'error',
        code: 'invalid_example',
        message: `Invalid example identifier "${rawExample}".`,
      }
    }
    try {
      const overrides = parseQueryParamOverrides(params)
      return { mode: 'example', id: slug, params: overrides }
    } catch (err) {
      return {
        mode: 'error',
        code: err instanceof ShareLinkError ? err.code : 'invalid_param',
        message: err instanceof Error ? err.message : String(err),
      }
    }
  }

  return { mode: 'none' }
}

export function buildExampleUrl(slug, params = {}, baseUrl = SHARE_BASE_URL) {
  if (typeof slug !== 'string' || !SLUG_RE.test(slug) || slug.includes('..')) {
    throw new ShareLinkError('invalid_example', `Invalid example slug "${String(slug)}".`)
  }
  const url = new URL(baseUrl)
  url.searchParams.set('example', slug)
  const entries = Object.entries(params).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
  if (entries.length > MAX_SHARE_PARAMS) {
    throw new ShareLinkError('too_many_params', `Too many parameters (max ${MAX_SHARE_PARAMS}).`)
  }
  for (const [name, value] of entries) {
    if (!PARAM_NAME_RE.test(name)) {
      throw new ShareLinkError('invalid_param', `Invalid parameter name "${name}".`)
    }
    if (typeof value === 'boolean') {
      url.searchParams.set(`p.${name}`, value ? 'true' : 'false')
    } else if (typeof value === 'number' && Number.isFinite(value)) {
      url.searchParams.set(`p.${name}`, String(value))
    } else {
      throw new ShareLinkError('invalid_param', `Parameter "${name}" must be finite number or boolean.`)
    }
  }
  return url.toString()
}

export async function buildShareUrl(payload, baseUrl = SHARE_BASE_URL) {
  const token = await encodeShareToken(payload)
  const url = new URL(baseUrl)
  url.hash = `share=${token}`
  return url.toString()
}
