import assert from 'node:assert/strict'
import { lstatSync, readFileSync } from 'node:fs'
import test from 'node:test'
import worker from '../worker/index.js'

const STABLE_UPSTREAM = 'https://github.com/thinksmart-systems/cadio/releases/latest/download/latest.json'
const BETA_V2_UPSTREAM = 'https://github.com/thinksmart-systems/cadio/releases/download/beta/beta-v2.json'
const BETA_V1_UPSTREAM = 'https://github.com/thinksmart-systems/cadio/releases/download/beta/beta.json'

const STABLE_JSON = JSON.stringify({
  schema_version: 1,
  product: 'cadio',
  channel: 'stable',
  version: '0.1.0',
  targets: {},
})

const BETA_V2_JSON = JSON.stringify({
  schema_version: 1,
  product: 'cadio',
  channel: 'beta',
  version: '0.1.1-beta.20261228.282',
  targets: {},
})

const BETA_V1_JSON = JSON.stringify({
  schema_version: 1,
  product: 'cadio',
  channel: 'beta',
  version: '0.1.0-beta.20261226.253',
  targets: {},
})

function createMemoryCache() {
  const entries = new Map()
  return {
    entries,
    async match(req) {
      const key = typeof req === 'string' ? req : req.url
      const saved = entries.get(key)
      if (!saved) return undefined
      return new Response(saved.body, { status: saved.status, headers: new Headers(saved.headers) })
    },
    async put(req, res) {
      const key = typeof req === 'string' ? req : req.url
      const body = await res.text()
      entries.set(key, { status: res.status, headers: [...res.headers.entries()], body })
    },
  }
}

function createWaitUntilCtx() {
  const pending = []
  return {
    waitUntil(promise) {
      pending.push(promise)
    },
    async flush() {
      await Promise.all(pending.splice(0))
    },
  }
}

async function withMockEnv({ fetchImpl, startNow = 1_700_000_000_000, assets = {} }, fn) {
  let now = startNow
  const cache = createMemoryCache()
  const ctx = createWaitUntilCtx()
  const env = {
    ASSETS: {
      async fetch(req) {
        const path = new URL(req.url).pathname
        if (Object.hasOwn(assets, path)) {
          return new Response(assets[path], { status: 200 })
        }
        return new Response('Not Found', { status: 404 })
      },
    },
  }

  const origFetch = globalThis.fetch
  const origDateNow = Date.now
  const origCaches = globalThis.caches

  globalThis.fetch = fetchImpl
  Date.now = () => now
  globalThis.caches = { default: cache }

  try {
    await fn({
      env,
      ctx,
      cache,
      advanceMs(ms) {
        now += ms
      },
    })
  } finally {
    globalThis.fetch = origFetch
    Date.now = origDateNow
    if (origCaches === undefined) {
      delete globalThis.caches
    } else {
      globalThis.caches = origCaches
    }
  }
}

test('/latest.json caches by canonical GET URL for 300s and handles GET + HEAD', async () => {
  const calls = []
  await withMockEnv(
    {
      fetchImpl: async (url, init) => {
        calls.push({ url, method: init?.method })
        assert.equal(url, STABLE_UPSTREAM)
        return new Response(STABLE_JSON, { status: 200 })
      },
    },
    async ({ env, ctx, cache, advanceMs }) => {
      // Cold HEAD populates canonical GET cache and returns empty body.
      const head1 = await worker.fetch(new Request('https://usecad.io/latest.json?probe=1', { method: 'HEAD' }), env, ctx)
      await ctx.flush()
      assert.equal(head1.status, 200)
      assert.equal(await head1.text(), '')
      assert.equal(head1.headers.get('cache-control'), 'public, max-age=300')
      assert.equal(head1.headers.get('x-cadio-cache'), 'miss')
      assert.equal(calls.length, 1)
      assert.equal(calls[0].method, 'GET')
      assert.ok(cache.entries.has('https://usecad.io/latest.json'))

      // Subsequent GET with different query hits canonical cache within 300s.
      advanceMs(299_000)
      const get1 = await worker.fetch(new Request('https://usecad.io/latest.json?foo=bar'), env, ctx)
      assert.equal(get1.status, 200)
      assert.equal(await get1.text(), STABLE_JSON)
      assert.equal(get1.headers.get('cache-control'), 'public, max-age=300')
      assert.equal(get1.headers.get('x-cadio-cache'), 'hit')
      assert.equal(get1.headers.get('x-cadio-cached-at'), null)
      assert.equal(calls.length, 1)

      // Subsequent HEAD also hits canonical cache without upstream fetch.
      const head2 = await worker.fetch(new Request('https://usecad.io/latest.json', { method: 'HEAD' }), env, ctx)
      assert.equal(head2.status, 200)
      assert.equal(await head2.text(), '')
      assert.equal(head2.headers.get('x-cadio-cache'), 'hit')
      assert.equal(calls.length, 1)

      // After 300s TTL expires, revalidates upstream.
      advanceMs(2_000)
      const get2 = await worker.fetch(new Request('https://usecad.io/latest.json'), env, ctx)
      await ctx.flush()
      assert.equal(get2.status, 200)
      assert.equal(get2.headers.get('x-cadio-cache'), 'miss')
      assert.equal(calls.length, 2)
    },
  )
})

test('/beta.json fetches beta-v2.json with 60s TTL and falls back to beta.json only on 404', async () => {
  const calls = []
  let v2Status = 200
  await withMockEnv(
    {
      fetchImpl: async url => {
        calls.push(url)
        if (url === BETA_V2_UPSTREAM) {
          return v2Status === 200
            ? new Response(BETA_V2_JSON, { status: 200 })
            : new Response('err', { status: v2Status })
        }
        if (url === BETA_V1_UPSTREAM) {
          return new Response(BETA_V1_JSON, { status: 200 })
        }
        throw new Error('unexpected url: ' + url)
      },
    },
    async ({ env, ctx, advanceMs }) => {
      // Primary beta-v2.json succeeds and caches for 60s.
      const res1 = await worker.fetch(new Request('https://usecad.io/beta.json'), env, ctx)
      await ctx.flush()
      assert.equal(res1.status, 200)
      assert.equal(await res1.text(), BETA_V2_JSON)
      assert.equal(res1.headers.get('cache-control'), 'public, max-age=60')
      assert.deepEqual(calls, [BETA_V2_UPSTREAM])

      // Within 60s, served from cache.
      advanceMs(59_000)
      const res2 = await worker.fetch(new Request('https://usecad.io/beta.json'), env, ctx)
      assert.equal(res2.status, 200)
      assert.equal(res2.headers.get('x-cadio-cache'), 'hit')
      assert.equal(calls.length, 1)

      // Past 60s, when beta-v2.json returns 404, falls back to beta.json.
      advanceMs(2_000)
      v2Status = 404
      const res3 = await worker.fetch(new Request('https://usecad.io/beta.json'), env, ctx)
      await ctx.flush()
      assert.equal(res3.status, 200)
      assert.equal(await res3.text(), BETA_V1_JSON)
      assert.deepEqual(calls, [BETA_V2_UPSTREAM, BETA_V2_UPSTREAM, BETA_V1_UPSTREAM])
    },
  )
})

test('/beta.json does NOT fall back to legacy beta.json on 429 or 5xx; serves stale cache instead', async () => {
  const calls = []
  let mode = 'ok'
  await withMockEnv(
    {
      fetchImpl: async url => {
        calls.push(url)
        assert.equal(url, BETA_V2_UPSTREAM, 'must never fall back to beta.json on 429/5xx/network error')
        if (mode === 'ok') return new Response(BETA_V2_JSON, { status: 200 })
        if (mode === '429') return new Response('rate limited', { status: 429 })
        if (mode === '503') return new Response('unavailable', { status: 503 })
        throw new Error('network down')
      },
    },
    async ({ env, ctx, advanceMs }) => {
      // Seed cache
      const seed = await worker.fetch(new Request('https://usecad.io/beta.json'), env, ctx)
      await ctx.flush()
      assert.equal(seed.status, 200)
      assert.equal(await seed.text(), BETA_V2_JSON)

      // Expire 60s fresh TTL, then trigger 429 -> stale fallback.
      advanceMs(65_000)
      mode = '429'
      const stale429 = await worker.fetch(new Request('https://usecad.io/beta.json'), env, ctx)
      assert.equal(stale429.status, 200)
      assert.equal(await stale429.text(), BETA_V2_JSON)
      assert.equal(stale429.headers.get('x-cadio-cache'), 'stale')

      // Trigger 503 on HEAD -> stale fallback with empty body.
      mode = '503'
      const stale503Head = await worker.fetch(new Request('https://usecad.io/beta.json', { method: 'HEAD' }), env, ctx)
      assert.equal(stale503Head.status, 200)
      assert.equal(await stale503Head.text(), '')
      assert.equal(stale503Head.headers.get('x-cadio-cache'), 'stale')

      // Trigger network failure -> stale fallback.
      mode = 'throw'
      const staleNet = await worker.fetch(new Request('https://usecad.io/beta.json'), env, ctx)
      assert.equal(staleNet.status, 200)
      assert.equal(await staleNet.text(), BETA_V2_JSON)
      assert.equal(staleNet.headers.get('x-cadio-cache'), 'stale')
      assert.equal(calls.length, 4)
    },
  )
})

test('cold cache returns 502 on upstream 429/5xx and 405 on unsupported method', async () => {
  await withMockEnv(
    {
      fetchImpl: async () => new Response('rate limited', { status: 429 }),
    },
    async ({ env, ctx }) => {
      const res = await worker.fetch(new Request('https://usecad.io/latest.json'), env, ctx)
      assert.equal(res.status, 502)
      const body = await res.json()
      assert.equal(body.error, 'upstream_error')
      assert.equal(body.upstream_status, 429)

      const headErr = await worker.fetch(new Request('https://usecad.io/latest.json', { method: 'HEAD' }), env, ctx)
      assert.equal(headErr.status, 502)
      assert.equal(await headErr.text(), '')

      const post = await worker.fetch(new Request('https://usecad.io/latest.json', { method: 'POST' }), env, ctx)
      assert.equal(post.status, 405)
      assert.equal(post.headers.get('allow'), 'GET, HEAD')
    },
  )
})

test('installer endpoints serve /install.sh and /install.ps1 cleanly for GET and HEAD', async () => {
  await withMockEnv(
    {
      fetchImpl: async () => {
        throw new Error('upstream fetch should not be called')
      },
      assets: {
        '/install.sh': '#!/bin/sh\necho ok\n',
        '/install.ps1': '#Requires -Version 5.1\nWrite-Host ok\n',
      },
    },
    async ({ env, ctx }) => {
      const sh = await worker.fetch(new Request('https://usecad.io/install.sh'), env, ctx)
      assert.equal(sh.status, 200)
      assert.equal(sh.headers.get('content-type'), 'text/x-shellscript; charset=utf-8')
      assert.equal(sh.headers.get('cache-control'), 'public, max-age=300')
      assert.match(await sh.text(), /^#!\/bin\/sh/)

      const ps1 = await worker.fetch(new Request('https://usecad.io/install.ps1'), env, ctx)
      assert.equal(ps1.status, 200)
      assert.equal(ps1.headers.get('content-type'), 'text/plain; charset=utf-8')
      assert.equal(ps1.headers.get('cache-control'), 'public, max-age=300')
      assert.match(await ps1.text(), /^#Requires -Version 5\.1/)

      const ps1Head = await worker.fetch(new Request('https://usecad.io/install.ps1', { method: 'HEAD' }), env, ctx)
      assert.equal(ps1Head.status, 200)
      assert.equal(ps1Head.headers.get('content-type'), 'text/plain; charset=utf-8')
      assert.equal(await ps1Head.text(), '')

      const ps1Post = await worker.fetch(new Request('https://usecad.io/install.ps1', { method: 'POST' }), env, ctx)
      assert.equal(ps1Post.status, 405)
      assert.equal(ps1Post.headers.get('allow'), 'GET, HEAD')
    },
  )
})

test('curl banner advertises stable + beta installers and manifests', async () => {
  await withMockEnv(
    {
      fetchImpl: async () => {
        throw new Error('upstream fetch should not be called')
      },
    },
    async ({ env, ctx }) => {
      const res = await worker.fetch(
        new Request('https://usecad.io/', { headers: { 'user-agent': 'curl/8.7.1' } }),
        env,
        ctx,
      )
      assert.equal(res.status, 200)
      const text = await res.text()
      assert.match(text, /usecad\.io\/install\.sh \| sh -s -- --channel stable/)
      assert.match(text, /usecad\.io\/install\.ps1.*--channel stable/)
      assert.match(text, /usecad\.io\/install\.sh \| sh -s -- --channel beta/)
      assert.match(text, /usecad\.io\/install\.ps1.*--channel beta/)
      assert.match(text, /usecad\.io\/latest\.json/)
      assert.match(text, /usecad\.io\/beta\.json/)
    },
  )
})

test('website/src/assets/model.png is a non-symlink byte-exact copy of docs/brand/model.png', () => {
  const websiteCopy = new URL('../src/assets/model.png', import.meta.url)
  const brandSource = new URL('../../docs/brand/model.png', import.meta.url)
  assert.equal(lstatSync(websiteCopy).isSymbolicLink(), false, 'model.png copy must not be a symlink')
  assert.equal(
    Buffer.compare(readFileSync(websiteCopy), readFileSync(brandSource)),
    0,
    'website/src/assets/model.png must match docs/brand/model.png byte-for-byte',
  )
})

test('/app canonical redirect, COOP/COEP headers, static serving, and upstream CDN fallback', async () => {
  const upstreamCalls = []
  await withMockEnv(
    {
      assets: {
        '/app/': '<!doctype html><html><body>CADIO App</body></html>',
        '/app/nsh.js': 'export function createPlayer() {}',
      },
      fetchImpl: async (url, init) => {
        upstreamCalls.push({ url, method: init?.method })
        if (url === 'https://github.com/thinksmart-systems/cadio/releases/download/web-app/cadio_app.wasm') {
          return new Response(new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]), {
            status: 200,
            headers: { 'content-type': 'application/octet-stream', 'content-length': '8', etag: '"wasm-v1"' },
          })
        }
        if (url === 'https://cdn.usecad.io/web-app/nsh-bindgen.js') {
          return new Response('export function __nsh_imports() {}', { status: 200 })
        }
        return new Response('Not Found', { status: 404 })
      },
    },
    async ({ env, ctx }) => {
      // Emulate Cloudflare Workers Static Assets `auto-trailing-slash` canonicalization:
      // explicit `/app/index.html` returns 307 -> `/app/`, while canonical `/app/` returns 200.
      const baseAssets = env.ASSETS
      const canonicalEnv = {
        ...env,
        ASSETS: {
          async fetch(req) {
            const path = new URL(req.url).pathname
            if (path === '/app/index.html') {
              return new Response(null, { status: 307, headers: { location: '/app/' } })
            }
            return baseAssets.fetch(req)
          },
        },
      }

      // /app redirects canonically to /app/ preserving query string.
      const redir = await worker.fetch(
        new Request('https://usecad.io/app?example=motor_plate'),
        canonicalEnv,
        ctx,
      )
      assert.equal(redir.status, 301)
      assert.equal(redir.headers.get('location'), 'https://usecad.io/app/?example=motor_plate')
      assert.equal(redir.headers.get('cross-origin-opener-policy'), 'same-origin')
      assert.equal(redir.headers.get('cross-origin-embedder-policy'), 'credentialless')

      // /app/ and /app/index.html both fetch canonical /app/ from ASSETS (never hitting 307).
      for (const reqUrl of ['https://usecad.io/app/', 'https://usecad.io/app/index.html']) {
        const html = await worker.fetch(new Request(reqUrl), canonicalEnv, ctx)
        assert.equal(html.status, 200)
        assert.equal(html.headers.get('content-type'), 'text/html; charset=utf-8')
        assert.equal(html.headers.get('cross-origin-opener-policy'), 'same-origin')
        assert.equal(html.headers.get('cross-origin-embedder-policy'), 'credentialless')
        assert.equal(html.headers.get('cross-origin-resource-policy'), 'same-origin')
        assert.equal(html.headers.get('x-cadio-web-origin'), 'static')
        assert.match(await html.text(), /CADIO App/)
      }

      // HEAD /app/ also returns 200 with empty body and isolation headers.
      const htmlHead = await worker.fetch(
        new Request('https://usecad.io/app/', { method: 'HEAD' }),
        canonicalEnv,
        ctx,
      )
      assert.equal(htmlHead.status, 200)
      assert.equal(htmlHead.headers.get('content-type'), 'text/html; charset=utf-8')
      assert.equal(await htmlHead.text(), '')

      // Staged local static bundle asset serves directly from env.ASSETS without hitting upstream.
      const nshJs = await worker.fetch(new Request('https://usecad.io/app/nsh.js'), canonicalEnv, ctx)
      assert.equal(nshJs.status, 200)
      assert.equal(nshJs.headers.get('content-type'), 'text/javascript; charset=utf-8')
      assert.equal(nshJs.headers.get('x-cadio-web-origin'), 'static')
      assert.equal(upstreamCalls.length, 0)

      // Missing static .wasm streams from upstream GitHub Releases and rewrites MIME to application/wasm.
      const wasm = await worker.fetch(new Request('https://usecad.io/app/cadio_app.wasm'), canonicalEnv, ctx)
      assert.equal(wasm.status, 200)
      assert.equal(wasm.headers.get('content-type'), 'application/wasm')
      assert.equal(wasm.headers.get('cache-control'), 'public, max-age=0, must-revalidate')
      assert.equal(wasm.headers.get('content-length'), '8')
      assert.equal(wasm.headers.get('etag'), '"wasm-v1"')
      assert.equal(wasm.headers.get('cross-origin-opener-policy'), 'same-origin')
      assert.equal(wasm.headers.get('cross-origin-embedder-policy'), 'credentialless')
      assert.equal(wasm.headers.get('x-cadio-web-origin'), 'upstream')
      const bytes = new Uint8Array(await wasm.arrayBuffer())
      assert.deepEqual([...bytes.slice(0, 4)], [0x00, 0x61, 0x73, 0x6d])

      // HEAD probe forwards HEAD and emits empty body with application/wasm.
      const wasmHead = await worker.fetch(
        new Request('https://usecad.io/app/cadio_app.wasm', { method: 'HEAD' }),
        canonicalEnv,
        ctx,
      )
      assert.equal(wasmHead.status, 200)
      assert.equal(wasmHead.headers.get('content-type'), 'application/wasm')
      assert.equal(await wasmHead.text(), '')
      assert.equal(upstreamCalls.at(-1).method, 'HEAD')

      // Optional CADIO_WEB_APP_ORIGIN env var overrides upstream CDN base cleanly.
      const customEnv = { ...canonicalEnv, CADIO_WEB_APP_ORIGIN: 'https://cdn.usecad.io/web-app/' }
      const glue = await worker.fetch(new Request('https://usecad.io/app/nsh-bindgen.js'), customEnv, ctx)
      assert.equal(glue.status, 200)
      assert.equal(glue.headers.get('content-type'), 'text/javascript; charset=utf-8')
      assert.equal(glue.headers.get('x-cadio-web-origin'), 'upstream')

      // Missing upstream asset returns clean 404 (not 500) so index.html shows fallback UX.
      const missingManifest = await worker.fetch(
        new Request('https://usecad.io/app/web-manifest.json'),
        canonicalEnv,
        ctx,
      )
      assert.equal(missingManifest.status, 404)
      assert.equal(missingManifest.headers.get('x-cadio-web-origin'), 'unavailable')

      // Disallowed path and path traversal return 404 without calling upstream.
      const callsBefore = upstreamCalls.length
      const secret = await worker.fetch(new Request('https://usecad.io/app/secret.txt'), canonicalEnv, ctx)
      assert.equal(secret.status, 404)
      const nested = await worker.fetch(
        new Request('https://usecad.io/app/sub/cadio_app.wasm'),
        canonicalEnv,
        ctx,
      )
      assert.equal(nested.status, 404)
      assert.equal(upstreamCalls.length, callsBefore)

      // Unsupported HTTP methods return 405 with Allow: GET, HEAD.
      const post = await worker.fetch(
        new Request('https://usecad.io/app/', { method: 'POST' }),
        canonicalEnv,
        ctx,
      )
      assert.equal(post.status, 405)
      assert.equal(post.headers.get('allow'), 'GET, HEAD')
    },
  )
})

test('/app/v/<bundle_tag>/<asset> streams immutable versioned releases with 1-year immutable cache and rejects invalid tags', async () => {
  const upstreamCalls = []
  const tag = 'web-app-dc18dae01234-a1b2c3d4'
  await withMockEnv(
    {
      assets: {
        '/app/cadio_app.wasm': 'stale-static-copy',
      },
      fetchImpl: async (url, init) => {
        upstreamCalls.push({ url, method: init?.method })
        if (url === `https://github.com/thinksmart-systems/cadio/releases/download/${tag}/cadio_app.wasm`) {
          return new Response(new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]), {
            status: 200,
            headers: { 'content-type': 'application/octet-stream', 'content-length': '8' },
          })
        }
        if (url === `https://github.com/thinksmart-systems/cadio/releases/download/${tag}/nsh-bindgen.js`) {
          return new Response('export function __nsh_imports() {}', { status: 200 })
        }
        if (url === `https://cdn.usecad.io/web-app/v/${tag}/nsh.js`) {
          return new Response('export async function createPlayer() {}', { status: 200 })
        }
        return new Response('Not Found', { status: 404 })
      },
    },
    async ({ env, ctx }) => {
      // Versioned /app/v/<bundle_tag>/ bypasses static unversioned fallback and streams immutable release.
      const wasm = await worker.fetch(
        new Request(`https://usecad.io/app/v/${tag}/cadio_app.wasm`),
        env,
        ctx,
      )
      assert.equal(wasm.status, 200)
      assert.equal(wasm.headers.get('content-type'), 'application/wasm')
      assert.equal(wasm.headers.get('cache-control'), 'public, max-age=31536000, immutable')
      assert.equal(wasm.headers.get('x-cadio-web-origin'), 'upstream')
      assert.equal(wasm.headers.get('x-cadio-web-bundle'), tag)
      assert.equal(wasm.headers.get('cross-origin-opener-policy'), 'same-origin')
      assert.equal(wasm.headers.get('cross-origin-embedder-policy'), 'credentialless')
      assert.equal(wasm.headers.get('cross-origin-resource-policy'), 'same-origin')

      const glue = await worker.fetch(
        new Request(`https://usecad.io/app/v/${tag}/nsh-bindgen.js`),
        env,
        ctx,
      )
      assert.equal(glue.status, 200)
      assert.equal(glue.headers.get('content-type'), 'text/javascript; charset=utf-8')
      assert.equal(glue.headers.get('cache-control'), 'public, max-age=31536000, immutable')
      assert.equal(glue.headers.get('x-cadio-web-bundle'), tag)

      // Custom CADIO_WEB_APP_ORIGIN resolves versioned bundles under /v/<bundle_tag>/<asset>.
      const customEnv = { ...env, CADIO_WEB_APP_ORIGIN: 'https://cdn.usecad.io/web-app/' }
      const nsh = await worker.fetch(
        new Request(`https://usecad.io/app/v/${tag}/nsh.js`),
        customEnv,
        ctx,
      )
      assert.equal(nsh.status, 200)
      assert.equal(nsh.headers.get('cache-control'), 'public, max-age=31536000, immutable')
      assert.equal(nsh.headers.get('x-cadio-web-bundle'), tag)

      // Reject non-web-app tags, traversal segments, extra nesting, and unlisted files with 404.
      const callsBefore = upstreamCalls.length
      for (const badPath of [
        '/app/v/v0.1.0/cadio_app.wasm',
        '/app/v/beta/cadio_app.wasm',
        '/app/v/web-app-NOTHEX/cadio_app.wasm',
        `/app/v/${tag}/secret.txt`,
        `/app/v/${tag}/nested/cadio_app.wasm`,
        '/app/v/web-app-dc18dae01234-a1b2c3d4',
      ]) {
        const res = await worker.fetch(new Request(`https://usecad.io${badPath}`), env, ctx)
        assert.equal(res.status, 404, `expected 404 for ${badPath}`)
      }
      assert.equal(upstreamCalls.length, callsBefore)
    },
  )
})

test('cloudflare.config.ts routes /app and /app/* through the Worker first', () => {
  const configText = readFileSync(new URL('../cloudflare.config.ts', import.meta.url), 'utf8')
  assert.match(configText, /'\/app'/)
  assert.match(configText, /'\/app\/\*'/)
})

test('favicon.ico exists with valid 16x16 + 32x32 ICO entries, HTML links it, and Worker serves /favicon.ico 200', async () => {
  const icoBytes = readFileSync(new URL('../public/favicon.ico', import.meta.url))
  assert.ok(icoBytes.length > 6 + 32, 'favicon.ico must contain ICO header, directory, and bitmap payloads')
  assert.equal(icoBytes.readUInt16LE(0), 0, 'ICO reserved header word must be 0')
  assert.equal(icoBytes.readUInt16LE(2), 1, 'ICO type word must be 1 (icon)')
  const count = icoBytes.readUInt16LE(4)
  assert.ok(count >= 2, `expected at least 2 icon sizes (16x16 + 32x32), got ${count}`)
  const sizes = new Set()
  for (let i = 0; i < count; i++) {
    const base = 6 + i * 16
    const w = icoBytes[base] || 256
    const h = icoBytes[base + 1] || 256
    const size = icoBytes.readUInt32LE(base + 8)
    const offset = icoBytes.readUInt32LE(base + 12)
    assert.ok(size > 0 && offset + size <= icoBytes.length, `entry ${i} bounds must fit in favicon.ico`)
    sizes.add(`${w}x${h}`)
  }
  assert.ok(sizes.has('16x16') && sizes.has('32x32'), `expected 16x16 and 32x32 entries, got ${[...sizes]}`)

  const rootHtml = readFileSync(new URL('../index.html', import.meta.url), 'utf8')
  const appHtml = readFileSync(new URL('../public/app/index.html', import.meta.url), 'utf8')
  for (const [name, html] of [
    ['website/index.html', rootHtml],
    ['website/public/app/index.html', appHtml],
  ]) {
    assert.match(html, /<link\s+rel="icon"\s+href="\/favicon\.ico"/, `${name} must link /favicon.ico`)
    assert.match(html, /<link\s+rel="icon"\s+type="image\/svg\+xml"/, `${name} must include SVG favicon`)
  }

  await withMockEnv(
    {
      assets: {
        '/favicon.ico': icoBytes,
      },
      fetchImpl: async () => {
        throw new Error('upstream fetch should not be called for /favicon.ico')
      },
    },
    async ({ env, ctx }) => {
      const res = await worker.fetch(new Request('https://usecad.io/favicon.ico'), env, ctx)
      assert.equal(res.status, 200)
      const body = new Uint8Array(await res.arrayBuffer())
      assert.equal(Buffer.compare(Buffer.from(body), icoBytes), 0)
      assert.equal(res.headers.get('x-content-type-options'), 'nosniff')
    },
  )
})

test('/app/share-link.js serves directly from static ASSETS with COOP/COEP headers and never hits upstream', async () => {
  const shareJs = readFileSync(new URL('../public/app/share-link.js', import.meta.url), 'utf8')
  await withMockEnv(
    {
      assets: {
        '/app/share-link.js': shareJs,
      },
      fetchImpl: async () => {
        throw new Error('upstream fetch must not be called for /app/share-link.js')
      },
    },
    async ({ env, ctx }) => {
      const res = await worker.fetch(new Request('https://usecad.io/app/share-link.js'), env, ctx)
      assert.equal(res.status, 200)
      assert.equal(res.headers.get('content-type'), 'text/javascript; charset=utf-8')
      assert.equal(res.headers.get('cross-origin-opener-policy'), 'same-origin')
      assert.equal(res.headers.get('cross-origin-embedder-policy'), 'credentialless')
      assert.equal(res.headers.get('x-cadio-web-origin'), 'static')
      assert.match(await res.text(), /parseAppLaunchUrl/)

      const head = await worker.fetch(
        new Request('https://usecad.io/app/share-link.js', { method: 'HEAD' }),
        env,
        ctx,
      )
      assert.equal(head.status, 200)
      assert.equal(await head.text(), '')
    },
  )
})
