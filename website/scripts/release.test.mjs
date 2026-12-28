import assert from 'node:assert/strict'
import test from 'node:test'
import { betaRelease, parseRelease, stableRelease } from '../src/release.ts'

const repo = 'https://github.com/thinksmart-systems/cadio/releases'
const mac = 'aarch64-apple-darwin'
const linux = 'x86_64-unknown-linux-gnu'
const windows = 'x86_64-pc-windows-msvc'
const sha256 = 'a'.repeat(64)

function makeFeed(channel, version) {
  const base = repo + '/download/v' + version + '/cadio-' + version + '-'
  return {
    schema_version: 1,
    product: 'cadio',
    channel,
    version,
    targets: {
      [mac]: { url: base + mac + '.zip', signed: true, notarized: true, sha256 },
      [linux]: { url: base + linux + '.tar.gz', sha256 },
      [windows]: { url: base + windows + '.zip', sha256, size: 33895582 },
    },
  }
}

const stableVersion = '0.1.0'
const stableFeed = makeFeed('stable', stableVersion)

const betaVersion = '0.1.1-beta.20261228.282'
const betaFeed = { ...makeFeed('beta', betaVersion), channel_neutral: true }

test('stable release parses macOS, Linux, Windows packages and notes', () => {
  assert.deepEqual(stableRelease(stableFeed), {
    channel: 'stable',
    version: stableVersion,
    notes: repo + '/tag/v' + stableVersion,
    mac: stableFeed.targets[mac].url,
    linux: stableFeed.targets[linux].url,
    windows: stableFeed.targets[windows].url,
  })
})

test('beta release parses macOS, Linux, Windows packages and notes (beta-v2 shape)', () => {
  assert.deepEqual(betaRelease(betaFeed), {
    channel: 'beta',
    version: betaVersion,
    notes: repo + '/tag/v' + betaVersion,
    mac: betaFeed.targets[mac].url,
    linux: betaFeed.targets[linux].url,
    windows: betaFeed.targets[windows].url,
  })
})

test('wrong product, channel, version or schema leaves the releases fallback intact', () => {
  for (const change of [
    { product: 'other' },
    { channel: 'beta' },
    { version: betaVersion },
    { version: [stableVersion] },
    { schema_version: 2 },
  ]) {
    assert.equal(stableRelease({ ...stableFeed, ...change }), undefined)
  }

  for (const change of [
    { product: 'other' },
    { channel: 'stable' },
    { version: stableVersion },
    { version: [betaVersion] },
    { schema_version: 2 },
  ]) {
    assert.equal(betaRelease({ ...betaFeed, ...change }), undefined)
  }

  assert.equal(parseRelease(null, 'stable'), undefined)
})

test('a malformed or unverified package does not hide the other platforms', () => {
  for (const change of [
    { signed: 'false' },
    { notarized: false },
    { url: 'https://example.org/app.zip' },
    { url: stableFeed.targets[linux].url },
    { sha256: '' },
  ]) {
    const result = stableRelease({
      ...stableFeed,
      targets: {
        [mac]: { ...stableFeed.targets[mac], ...change },
        [linux]: stableFeed.targets[linux],
        [windows]: stableFeed.targets[windows],
      },
    })
    assert.equal(result.mac, undefined)
    assert.equal(result.linux, stableFeed.targets[linux].url)
    assert.equal(result.windows, stableFeed.targets[windows].url)
  }

  const badWin = betaRelease({
    ...betaFeed,
    targets: {
      [mac]: betaFeed.targets[mac],
      [linux]: betaFeed.targets[linux],
      [windows]: { ...betaFeed.targets[windows], sha256: 'not-hex' },
    },
  })
  assert.equal(badWin.mac, betaFeed.targets[mac].url)
  assert.equal(badWin.linux, betaFeed.targets[linux].url)
  assert.equal(badWin.windows, undefined)

  const partial = betaRelease({ ...betaFeed, targets: { [mac]: betaFeed.targets[mac] } })
  assert.equal(partial.mac, betaFeed.targets[mac].url)
  assert.equal(partial.linux, undefined)
  assert.equal(partial.windows, undefined)
})
