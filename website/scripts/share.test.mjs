import assert from 'node:assert/strict'
import test from 'node:test'
import { deflateRawSync } from 'node:zlib'
import {
  MAX_SHARE_DECOMPRESSED_BYTES,
  MAX_SHARE_PARAMS,
  MAX_SHARE_TOKEN_BYTES,
  SHARE_BASE_URL,
  ShareLinkError,
  base64UrlDecode,
  base64UrlEncode,
  buildExampleUrl,
  buildShareUrl,
  decodeShareToken,
  encodeShareToken,
  extractShareTokenFromHash,
  parseAppLaunchUrl,
} from '../public/app/share-link.js'

test('base64url encode/decode round-trips all padding remainders and rejects non-canonical inputs', () => {
  for (const sample of [
    new Uint8Array([0]),
    new Uint8Array([0, 255]),
    new Uint8Array([0, 255, 128]),
    new Uint8Array([1, 2, 3, 4, 5, 6, 7, 250, 251, 252, 253, 254, 255]),
  ]) {
    const encoded = base64UrlEncode(sample)
    assert.ok(!encoded.includes('=') && !encoded.includes('+') && !encoded.includes('/'))
    assert.deepEqual(base64UrlDecode(encoded), sample)
  }

  // Invalid length % 4 === 1, illegal chars, padding, and non-zero trailing bits must refuse.
  for (const bad of ['', 'a', 'ab==', 'ab+c', 'ab/c', 'AB']) {
    assert.throws(() => base64UrlDecode(bad), ShareLinkError)
  }
})

test('share token round-trips example, Rust DSL, and .cadio payloads deterministically', async () => {
  // 1. Compact example slug + overrides (canonical sorted parameter order).
  const exPayload = {
    k: 'example',
    e: 'motor_plate',
    p: { thickness: 8, bore: 22.4 },
  }
  const exToken1 = await encodeShareToken(exPayload)
  const exToken2 = await encodeShareToken({
    k: 'example',
    e: 'motor_plate',
    p: { bore: 22.4, thickness: 8 },
  })
  assert.equal(exToken1, exToken2, 'encoding must be strictly deterministic regardless of input key order')
  assert.ok(exToken1.startsWith('v1.r.') || exToken1.startsWith('v1.z.'))
  assert.deepEqual(await decodeShareToken(exToken1), {
    k: 'example',
    e: 'motor_plate',
    p: { bore: 22.4, thickness: 8 },
  })

  // 2. Parametric Rust DSL source with #[param(range)] overrides compresses via raw DEFLATE (`v1.z.`).
  const rsSource = `//! @cadio-feature
#[param(range = 10.0..=80.0)]
const outer_diameter: f64 = 24.0;
#[param(range = 3.0..=50.0)]
const bore_diameter: f64 = 8.4;
pub fn spacer() -> Part {
    Part::new("spacer")
        .cylinder("body", outer_diameter * 0.5, 14.0)
        .cylinder("bore", bore_diameter * 0.5, 18.0)
        .cut("spacer", "body", "bore")
}
`
  const rsUrl = await buildShareUrl({
    k: 'rs',
    n: 'spacer.rs',
    s: rsSource,
    p: { outer_diameter: 32.5, bore_diameter: 10.0 },
  })
  assert.ok(rsUrl.startsWith(`${SHARE_BASE_URL}#share=v1.z.`))
  const parsedUrl = new URL(rsUrl)
  const launch = parseAppLaunchUrl(parsedUrl.search, parsedUrl.hash)
  assert.equal(launch.mode, 'share')
  const decodedRs = await decodeShareToken(launch.token)
  assert.deepEqual(decodedRs, {
    k: 'rs',
    n: 'spacer.rs',
    s: rsSource,
    p: { bore_diameter: 10.0, outer_diameter: 32.5 },
  })

  // 3. `.cadio` document source round-trip.
  const cadioSource = '# cadio-document 2\n! id document\n! name Plate\n! units mm\n! param bore = 22.4\n'
  const cadioToken = await encodeShareToken({ k: 'cadio', n: 'plate.cadio', s: cadioSource })
  assert.deepEqual(await decodeShareToken(cadioToken), {
    k: 'cadio',
    n: 'plate.cadio',
    s: cadioSource,
  })
})

test('share decoder refuses malformed, oversized, unknown-version, unknown-field, and zip-bomb links', async () => {
  for (const bad of [
    '',
    'not-a-token',
    'v2.r.e30',
    'v1.x.e30',
    'v1.r.',
    'v1.r.!!!',
    'v1.z.AAAA',
    `v1.r.${'A'.repeat(MAX_SHARE_TOKEN_BYTES + 4)}`,
  ]) {
    await assert.rejects(() => decodeShareToken(bad), ShareLinkError, `must refuse: ${bad.slice(0, 32)}`)
  }

  // Unknown JSON key must be refused.
  const unknownKey = `v1.r.${base64UrlEncode(Buffer.from(JSON.stringify({ k: 'example', e: 'motor_plate', extra: 1 })))}`
  await assert.rejects(() => decodeShareToken(unknownKey), err => err instanceof ShareLinkError && err.code === 'invalid_schema')

  // Mismatched example + source must be refused.
  const mismatch = `v1.r.${base64UrlEncode(Buffer.from(JSON.stringify({ k: 'example', e: 'motor_plate', s: 'code' })))}`
  await assert.rejects(() => decodeShareToken(mismatch), err => err instanceof ShareLinkError && err.code === 'invalid_schema')

  // Too many parameters must be refused.
  const manyParams = {}
  for (let i = 0; i <= MAX_SHARE_PARAMS; i++) manyParams[`p_${i}`] = i
  await assert.rejects(
    () => encodeShareToken({ k: 'example', e: 'motor_plate', p: manyParams }),
    err => err instanceof ShareLinkError && err.code === 'too_many_params',
  )

  // Zip-bomb (tiny compressed stream expanding beyond 128 KiB) must be refused cleanly.
  const bombPayload = Buffer.from(JSON.stringify({ k: 'cadio', s: 'A'.repeat(MAX_SHARE_DECOMPRESSED_BYTES + 8192) }))
  const bombCompressed = deflateRawSync(bombPayload)
  assert.ok(bombCompressed.length < 1024, 'zip bomb fixture should compress very tightly')
  const bombToken = `v1.z.${base64UrlEncode(bombCompressed)}`
  await assert.rejects(
    () => decodeShareToken(bombToken),
    err => err instanceof ShareLinkError && err.code === 'payload_too_large',
  )
})

test('parseAppLaunchUrl handles ?example=, ?p.* overrides, #share= precedence, and invalid inputs honestly', async () => {
  assert.deepEqual(parseAppLaunchUrl('', ''), { mode: 'none' })

  const exUrl = buildExampleUrl('bearing_boss', { bore_diameter: 28, bolt_circle: false })
  const parsedEx = new URL(exUrl)
  assert.deepEqual(parseAppLaunchUrl(parsedEx.search, parsedEx.hash), {
    mode: 'example',
    id: 'bearing_boss',
    params: { bolt_circle: false, bore_diameter: 28 },
  })

  // `#share=` wins over `?example=` when both are present.
  const token = await encodeShareToken({ k: 'example', e: 'nema17_mount' })
  assert.deepEqual(parseAppLaunchUrl('?example=motor_plate', `#share=${token}`), {
    mode: 'share',
    token,
  })
  assert.equal(extractShareTokenFromHash(`#foo=1&share=${encodeURIComponent(token)}`), token)

  // Malformed `#share=` and invalid `?example=` / `?p.*` yield explicit error intents.
  assert.equal(parseAppLaunchUrl('', '#share=v9.r.abc').mode, 'error')
  assert.equal(parseAppLaunchUrl('', '#share=').mode, 'error')
  assert.equal(parseAppLaunchUrl('?example=../secret', '').mode, 'error')
  assert.equal(parseAppLaunchUrl('?example=motor_plate&p.bore=not_a_number', '').mode, 'error')
  assert.equal(parseAppLaunchUrl('?example=motor_plate&p.1bad=5', '').mode, 'error')
})
