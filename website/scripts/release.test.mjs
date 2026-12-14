import assert from 'node:assert/strict'
import test from 'node:test'
import { betaRelease } from '../src/release.ts'

const version = '0.1.0-beta.20261214.1'
const repo = 'https://github.com/thinksmart-systems/cadio/releases'
const base = repo + '/download/v' + version + '/cadio-' + version + '-'
const mac = 'aarch64-apple-darwin'
const linux = 'x86_64-unknown-linux-gnu'
const sha256 = 'a'.repeat(64)
const apple = { url: base + mac + '.zip', signed: true, notarized: true, sha256 }
const gnu = { url: base + linux + '.tar.gz', sha256 }
const feed = {
  schema_version: 1, product: 'cadio', channel: 'beta', version,
  targets: { [mac]: apple, [linux]: gnu },
}

test('both packages and notes point to the same immutable beta', () => {
  assert.deepEqual(betaRelease(feed), {
    version, notes: repo + '/tag/v' + version, mac: apple.url, linux: gnu.url,
  })
})

test('wrong product, channel, version or schema leaves the releases fallback intact', () => {
  for (const change of [{ product: 'other' }, { channel: 'stable' }, { version: '0.1.0' },
    { version: [version] }, { schema_version: 2 }]) {
    assert.equal(betaRelease({ ...feed, ...change }), undefined)
  }
})

test('a malformed or unverified package does not hide the other platform', () => {
  for (const change of [{ signed: 'false' }, { notarized: false }, { url: 'https://example.org/app.zip' },
    { url: gnu.url }, { sha256: '' }]) {
    const result = betaRelease({ ...feed, targets: { [mac]: { ...apple, ...change }, [linux]: gnu } })
    assert.equal(result.mac, undefined)
    assert.equal(result.linux, gnu.url)
  }
  const partial = betaRelease({ ...feed, targets: { [mac]: apple } })
  assert.equal(partial.mac, apple.url)
  assert.equal(partial.linux, undefined)
})
