const W = '\x1b[38;2;241;244;248m'
const B = '\x1b[1m'
const S = '\x1b[38;2;255;73;28m'
const E = '\x1b[38;2;52;211;153m'
const D = '\x1b[38;2;160;174;192m'
const M = '\x1b[38;2;107;114;130m'
const X = '\x1b[0m'

const REPO_URL = 'https://github.com/thinksmart-systems/cadio'
const LATEST_MANIFEST_UPSTREAM = `${REPO_URL}/releases/latest/download/latest.json`
const BETA_MANIFEST_UPSTREAM = `${REPO_URL}/releases/download/beta/beta-v2.json`
const BETA_MANIFEST_FALLBACK_UPSTREAM = `${REPO_URL}/releases/download/beta/beta.json`
const WEB_APP_UPSTREAM_BASE = `${REPO_URL}/releases/download/web-app`
const WEB_APP_RELEASES_DOWNLOAD_BASE = `${REPO_URL}/releases/download`
const WEB_APP_BUNDLE_TAG_RE = /^web-app-[0-9a-f]{7,40}(?:-[0-9a-f]{8,16})?$/
const RELEASES_URL = `${REPO_URL}/releases`
const LANG_COOKIE = 'cadio_lang'
const ROOT_VARY = 'Accept-Language, Cookie, User-Agent'
const MANIFEST_STALE_RETENTION_SECONDS = 86400
const CACHED_AT_HEADER = 'x-cadio-cached-at'
const WEB_APP_IMMUTABLE_CACHE_CONTROL = 'public, max-age=31536000, immutable'
const WEB_APP_ASSETS = {
  'cadio_app.wasm': { contentType: 'application/wasm', cacheControl: 'public, max-age=0, must-revalidate' },
  'nsh.js': { contentType: 'text/javascript; charset=utf-8', cacheControl: 'public, max-age=0, must-revalidate' },
  'nsh-bindgen.js': {
    contentType: 'text/javascript; charset=utf-8',
    cacheControl: 'public, max-age=0, must-revalidate',
  },
  'web-manifest.json': {
    contentType: 'application/json; charset=utf-8',
    cacheControl: 'public, max-age=60, must-revalidate',
  },
}

const ANSI_BANNER = `
  ${B}${W}C Λ D I O${X}  ${M}·${X}  ${S}3D CAD for people and agents.${X}
  ${D}Deterministic pure-Rust B-Rep CAD stack. Zero binary black boxes.${X}
  ${M}确定性纯 Rust B-Rep 几何内核 · 实时双向 Rust DSL · CLI${X}

  ${S}INSTALL STABLE (macOS Apple Silicon / Linux x86_64 / Windows x86_64)${X}
    https://usecad.io/#download
    curl -fsSL https://usecad.io/install.sh | sh -s -- --channel stable
    & ([scriptblock]::Create((irm https://usecad.io/install.ps1))) --channel stable

  ${S}INSTALL BETA (rolling)${X}
    curl -fsSL https://usecad.io/install.sh | sh -s -- --channel beta
    & ([scriptblock]::Create((irm https://usecad.io/install.ps1))) --channel beta

  ${S}RELEASE MANIFESTS${X}
    Stable: https://usecad.io/latest.json
    Beta:   https://usecad.io/beta.json

  ${S}DESIGN AS CODE${X}
    ${REPO_URL}/tree/main/website/film
    https://usecad.io/film

  ${S}MCP SERVER${X}
    claude mcp add cadio -- cadio mcp --headless --allow "$PWD"

  ${E}MODEL AND REVIEW${X}
    · Desktop, CLI, Unix socket and MCP
    · Rust DSL and Git review

  ${M}Web: https://usecad.io · Repo: ${REPO_URL}${X}
  ${M}Apache-2.0 · ThinkSmart Systems${X}
`

function withSecurityHeaders(headers, isRoot) {
  headers.set('x-content-type-options', 'nosniff')
  headers.set('referrer-policy', 'strict-origin-when-cross-origin')
  headers.set('x-frame-options', 'DENY')
  if (isRoot) {
    headers.set('vary', ROOT_VARY)
  }
  return headers
}

function withWebAppHeaders(headers) {
  withSecurityHeaders(headers, false)
  headers.set('cross-origin-opener-policy', 'same-origin')
  headers.set('cross-origin-embedder-policy', 'credentialless')
  headers.set('cross-origin-resource-policy', 'same-origin')
  return headers
}

function resolveCustomWebAppOrigin(env) {
  const configured = typeof env?.CADIO_WEB_APP_ORIGIN === 'string' ? env.CADIO_WEB_APP_ORIGIN.trim() : ''
  if (configured) {
    try {
      const parsed = new URL(configured)
      if (parsed.protocol === 'https:') {
        return parsed.toString().replace(/\/+$/, '')
      }
    } catch {
      /* Ignore malformed override and use default GitHub Releases base. */
    }
  }
  return null
}

function resolveWebAppUpstreamUrl(env, assetName, bundleTag) {
  const customOrigin = resolveCustomWebAppOrigin(env)
  if (bundleTag) {
    return customOrigin
      ? `${customOrigin}/v/${bundleTag}/${assetName}`
      : `${WEB_APP_RELEASES_DOWNLOAD_BASE}/${bundleTag}/${assetName}`
  }
  return `${customOrigin ?? WEB_APP_UPSTREAM_BASE}/${assetName}`
}

async function serveWebApp(request, env, url) {
  const isHead = request.method === 'HEAD'
  if (request.method !== 'GET' && !isHead) {
    return new Response('Method Not Allowed\n', {
      status: 405,
      headers: withWebAppHeaders(
        new Headers({ allow: 'GET, HEAD', 'content-type': 'text/plain; charset=utf-8' }),
      ),
    })
  }

  if (url.pathname === '/app') {
    const canonical = new URL('/app/' + url.search, url.origin)
    return new Response(null, {
      status: 301,
      headers: withWebAppHeaders(
        new Headers({
          location: canonical.toString(),
          'cache-control': 'public, max-age=3600',
        }),
      ),
    })
  }

  if (url.pathname === '/app/' || url.pathname === '/app/index.html') {
    // Cloudflare Workers Static Assets (`auto-trailing-slash`) serves directory index HTML at
    // `/app/` and redirects explicit `/app/index.html` with 307; always fetch `/app/`.
    const htmlUrl = new URL('/app/', url.origin)
    const assetRes = await env.ASSETS.fetch(
      new Request(htmlUrl.toString(), { method: request.method, headers: request.headers }),
    )
    if (!assetRes.ok && assetRes.status !== 304) {
      assetRes.body?.cancel?.()
      return new Response(isHead ? null : 'Web workbench entry not found\n', {
        status: assetRes.status === 404 ? 404 : 502,
        headers: withWebAppHeaders(
          new Headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }),
        ),
      })
    }
    const headers = withWebAppHeaders(new Headers(assetRes.headers))
    headers.set('content-type', 'text/html; charset=utf-8')
    headers.set('cache-control', 'public, max-age=300')
    headers.set('x-cadio-web-origin', 'static')
    if (isHead || assetRes.status === 304) {
      assetRes.body?.cancel?.()
      return new Response(null, { status: assetRes.status, headers })
    }
    return new Response(assetRes.body, { status: assetRes.status, headers })
  }

  const rel = url.pathname.slice('/app/'.length)
  if (rel === 'share-link.js') {
    const assetUrl = new URL('/app/share-link.js', url.origin)
    const assetRes = await env.ASSETS.fetch(
      new Request(assetUrl.toString(), { method: request.method, headers: request.headers }),
    )
    if (!assetRes.ok && assetRes.status !== 304) {
      assetRes.body?.cancel?.()
      return notFound()
    }
    const headers = withWebAppHeaders(new Headers(assetRes.headers))
    headers.set('content-type', 'text/javascript; charset=utf-8')
    headers.set('cache-control', 'public, max-age=300')
    headers.set('x-cadio-web-origin', 'static')
    if (isHead || assetRes.status === 304) {
      assetRes.body?.cancel?.()
      return new Response(null, { status: assetRes.status, headers })
    }
    return new Response(assetRes.body, { status: assetRes.status, headers })
  }
  let bundleTag = null
  let assetName = rel
  if (rel.startsWith('v/')) {
    const parts = rel.slice('v/'.length).split('/')
    if (parts.length !== 2 || !WEB_APP_BUNDLE_TAG_RE.test(parts[0]) || !Object.hasOwn(WEB_APP_ASSETS, parts[1])) {
      return notFound()
    }
    bundleTag = parts[0]
    assetName = parts[1]
  } else if (!Object.hasOwn(WEB_APP_ASSETS, rel)) {
    return notFound()
  }
  const { contentType, cacheControl: rollingCacheControl } = WEB_APP_ASSETS[assetName]
  const cacheControl = bundleTag ? WEB_APP_IMMUTABLE_CACHE_CONTROL : rollingCacheControl

  if (!bundleTag) {
    const staticUrl = new URL(`/app/${assetName}`, url.origin)
    const assetRes = await env.ASSETS.fetch(
      new Request(staticUrl.toString(), { method: request.method, headers: request.headers }),
    )
    if (assetRes.ok || assetRes.status === 304) {
      const headers = withWebAppHeaders(new Headers(assetRes.headers))
      headers.set('content-type', contentType)
      headers.set('cache-control', cacheControl)
      headers.set('x-cadio-web-origin', 'static')
      if (isHead || assetRes.status === 304) {
        assetRes.body?.cancel?.()
        return new Response(null, { status: assetRes.status, headers })
      }
      return new Response(assetRes.body, { status: assetRes.status, headers })
    }
    assetRes.body?.cancel?.()
  }

  const upstreamUrl = resolveWebAppUpstreamUrl(env, assetName, bundleTag)
  let upstream
  try {
    upstream = await fetch(upstreamUrl, {
      method: request.method,
      headers: { 'user-agent': 'cadio-website-worker' },
      redirect: 'follow',
    })
  } catch {
    return new Response(isHead ? null : 'WebAssembly bundle upstream unavailable\n', {
      status: 502,
      headers: withWebAppHeaders(
        new Headers({
          'content-type': 'text/plain; charset=utf-8',
          'cache-control': 'no-store',
          'x-cadio-web-origin': 'upstream-error',
        }),
      ),
    })
  }

  if (upstream.status === 404) {
    upstream.body?.cancel?.()
    return new Response(isHead ? null : 'WebAssembly bundle asset not published yet\n', {
      status: 404,
      headers: withWebAppHeaders(
        new Headers({
          'content-type': 'text/plain; charset=utf-8',
          'cache-control': 'public, max-age=60',
          'x-cadio-web-origin': 'unavailable',
        }),
      ),
    })
  }

  if (!upstream.ok) {
    upstream.body?.cancel?.()
    return new Response(isHead ? null : 'WebAssembly bundle upstream error\n', {
      status: 502,
      headers: withWebAppHeaders(
        new Headers({
          'content-type': 'text/plain; charset=utf-8',
          'cache-control': 'no-store',
          'x-cadio-web-origin': 'upstream-error',
        }),
      ),
    })
  }

  const headers = withWebAppHeaders(new Headers())
  headers.set('content-type', contentType)
  headers.set('cache-control', cacheControl)
  headers.set('x-cadio-web-origin', 'upstream')
  if (bundleTag) headers.set('x-cadio-web-bundle', bundleTag)
  const etag = upstream.headers.get('etag')
  if (etag) headers.set('etag', etag)
  if (!upstream.headers.has('content-encoding')) {
    const contentLength = upstream.headers.get('content-length')
    if (contentLength) headers.set('content-length', contentLength)
  }
  if (isHead) {
    upstream.body?.cancel?.()
    return new Response(null, { status: 200, headers })
  }
  return new Response(upstream.body, { status: 200, headers })
}

function parseCookieLang(cookieHeader) {
  if (!cookieHeader) return null
  for (const part of cookieHeader.split(';')) {
    const eq = part.indexOf('=')
    if (eq === -1) continue
    if (part.slice(0, eq).trim() !== LANG_COOKIE) continue
    const val = part.slice(eq + 1).trim()
    if (val === 'en' || val === 'zh') return val
  }
  return null
}

function parseAcceptLanguage(header) {
  if (!header) return 'en'
  let bestEn = 0
  let bestZh = 0
  let firstEn = Infinity
  let firstZh = Infinity
  const parts = header.split(',')
  for (let i = 0; i < parts.length; i++) {
    const segments = parts[i].trim().split(';')
    const tag = (segments[0] || '').trim().toLowerCase()
    if (!tag) continue
    let q = 1
    for (let j = 1; j < segments.length; j++) {
      const param = segments[j].trim().toLowerCase()
      if (param.startsWith('q=')) {
        const parsed = Number.parseFloat(param.slice(2))
        if (!Number.isNaN(parsed)) q = parsed
      }
    }
    if (q <= 0) continue
    if (tag === 'en' || tag.startsWith('en-')) {
      if (q > bestEn) {
        bestEn = q
        firstEn = i
      }
    } else if (tag === 'zh' || tag.startsWith('zh-')) {
      if (q > bestZh) {
        bestZh = q
        firstZh = i
      }
    }
  }
  if (bestZh > bestEn) return 'zh'
  if (bestEn > bestZh) return 'en'
  if (bestZh > 0 && bestZh === bestEn) return firstZh < firstEn ? 'zh' : 'en'
  return 'en'
}

function negotiateLocale(request) {
  return (
    parseCookieLang(request.headers.get('cookie')) ??
    parseAcceptLanguage(request.headers.get('accept-language'))
  )
}

function jsonResponse(payload, status = 200, cacheControl = 'no-store', isHead = false, extraHeaders = {}) {
  const headers = withSecurityHeaders(
    new Headers({
      'content-type': 'application/json; charset=utf-8',
      'cache-control': cacheControl,
      'access-control-allow-origin': '*',
      ...extraHeaders,
    }),
    false,
  )
  return new Response(isHead ? null : JSON.stringify(payload, null, 2), { status, headers })
}

async function serveInstaller(request, env, url, assetPath, contentType) {
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return new Response('Method Not Allowed\n', {
      status: 405,
      headers: withSecurityHeaders(
        new Headers({ allow: 'GET, HEAD', 'content-type': 'text/plain; charset=utf-8' }),
        false,
      ),
    })
  }

  const assetUrl = new URL(assetPath, url.origin)
  const assetResponse = await env.ASSETS.fetch(
    new Request(assetUrl.toString(), { method: request.method, headers: request.headers }),
  )
  if (!assetResponse.ok && assetResponse.status !== 304) {
    assetResponse.body?.cancel?.()
    return new Response(request.method === 'HEAD' ? null : 'Installer script not found\n', {
      status: assetResponse.status === 404 ? 404 : 502,
      headers: withSecurityHeaders(
        new Headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }),
        false,
      ),
    })
  }

  const headers = withSecurityHeaders(new Headers(assetResponse.headers), false)
  headers.set('content-type', contentType)
  headers.set('cache-control', 'public, max-age=300')
  if (request.method === 'HEAD' || assetResponse.status === 304) {
    assetResponse.body?.cancel?.()
    return new Response(null, { status: assetResponse.status, headers })
  }
  return new Response(assetResponse.body, {
    status: assetResponse.status,
    headers,
  })
}

function buildManifestClientResponse(cached, cacheMaxAge, cacheState, isHead) {
  const headers = withSecurityHeaders(new Headers(cached.headers), false)
  headers.delete(CACHED_AT_HEADER)
  headers.set('content-type', 'application/json; charset=utf-8')
  headers.set('cache-control', `public, max-age=${cacheMaxAge}`)
  headers.set('access-control-allow-origin', '*')
  headers.set('x-cadio-cache', cacheState)
  if (isHead) {
    cached.body?.cancel?.()
    return new Response(null, { status: 200, headers })
  }
  return new Response(cached.body, { status: 200, headers })
}

async function fetchUpstreamManifest(primaryUrl, fallbackUrl) {
  let upstream
  try {
    upstream = await fetch(primaryUrl, {
      method: 'GET',
      headers: { 'user-agent': 'cadio-website-worker', accept: 'application/json' },
      redirect: 'follow',
    })
  } catch {
    return {
      kind: 'error',
      error: 'upstream_unavailable',
      message: 'Unable to reach GitHub Releases for manifest.',
    }
  }

  if (upstream.status === 404 && fallbackUrl) {
    upstream.body?.cancel?.()
    try {
      upstream = await fetch(fallbackUrl, {
        method: 'GET',
        headers: { 'user-agent': 'cadio-website-worker', accept: 'application/json' },
        redirect: 'follow',
      })
    } catch {
      return {
        kind: 'error',
        error: 'upstream_unavailable',
        message: 'Unable to reach GitHub Releases for manifest.',
      }
    }
  }

  if (upstream.status === 404) {
    upstream.body?.cancel?.()
    return { kind: 'not_found' }
  }

  if (!upstream.ok) {
    upstream.body?.cancel?.()
    return {
      kind: 'error',
      error: 'upstream_error',
      message: 'GitHub Releases manifest fetch returned an unexpected status.',
      upstreamStatus: upstream.status,
    }
  }

  let bodyText
  try {
    bodyText = await upstream.text()
    const parsed = JSON.parse(bodyText)
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      throw new Error('manifest must be a JSON object')
    }
  } catch {
    return {
      kind: 'error',
      error: 'invalid_manifest',
      message: 'Upstream release manifest was not valid JSON.',
    }
  }

  return { kind: 'ok', bodyText }
}

async function serveManifest(request, url, ctx, primaryUrl, cacheMaxAge, fallbackUrl = null) {
  const isHead = request.method === 'HEAD'
  if (request.method !== 'GET' && !isHead) {
    return jsonResponse(
      { error: 'method_not_allowed', message: 'Use GET or HEAD.' },
      405,
      'no-store',
      false,
      { allow: 'GET, HEAD' },
    )
  }

  const cache = typeof caches !== 'undefined' ? caches.default : null
  const cacheKey = new Request(new URL(url.pathname, url.origin).toString(), { method: 'GET' })
  let cached = null
  if (cache) {
    try {
      cached = await cache.match(cacheKey)
    } catch {
      cached = null
    }
  }

  const now = Date.now()
  if (cached) {
    const cachedAt = Number(cached.headers.get(CACHED_AT_HEADER))
    if (Number.isFinite(cachedAt) && now >= cachedAt && now - cachedAt < cacheMaxAge * 1000) {
      return buildManifestClientResponse(cached, cacheMaxAge, 'hit', isHead)
    }
  }

  const result = await fetchUpstreamManifest(primaryUrl, fallbackUrl)

  if (result.kind === 'not_found') {
    cached?.body?.cancel?.()
    return jsonResponse(
      {
        error: 'release_not_found',
        message: 'No published Cadio release manifest found on this channel yet.',
        releases_url: RELEASES_URL,
      },
      404,
      'public, max-age=60',
      isHead,
    )
  }

  if (result.kind === 'error') {
    if (cached) {
      return buildManifestClientResponse(cached, Math.min(cacheMaxAge, 60), 'stale', isHead)
    }
    const payload = {
      error: result.error,
      message: result.message,
      ...(result.upstreamStatus !== undefined ? { upstream_status: result.upstreamStatus } : {}),
      releases_url: RELEASES_URL,
    }
    return jsonResponse(payload, 502, 'no-store', isHead)
  }

  cached?.body?.cancel?.()

  if (cache) {
    const storeHeaders = withSecurityHeaders(
      new Headers({
        'content-type': 'application/json; charset=utf-8',
        'cache-control': `public, max-age=${MANIFEST_STALE_RETENTION_SECONDS}`,
        'access-control-allow-origin': '*',
        [CACHED_AT_HEADER]: String(Date.now()),
      }),
      false,
    )
    const putPromise = cache
      .put(cacheKey, new Response(result.bodyText, { status: 200, headers: storeHeaders }))
      .catch(() => { /* Ignore transient edge cache write errors. */ })
    if (ctx?.waitUntil) {
      ctx.waitUntil(putPromise)
    } else {
      await putPromise
    }
  }

  const headers = withSecurityHeaders(
    new Headers({
      'content-type': 'application/json; charset=utf-8',
      'cache-control': `public, max-age=${cacheMaxAge}`,
      'access-control-allow-origin': '*',
      'x-cadio-cache': 'miss',
    }),
    false,
  )
  return new Response(isHead ? null : result.bodyText, { status: 200, headers })
}

function notFound() {
  return new Response('Not Found\n', {
    status: 404,
    headers: withSecurityHeaders(
      new Headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }),
      false,
    ),
  })
}

// Some asset bindings return a full 200 even for the browser's byte probe.
// Forward native 206 responses unchanged. Stream the requested window otherwise.
function filmResponse(request, res, headers, path) {
  const size = Number(headers.get('content-length')) || __FILM_BYTES__[path]
  if (res.status !== 200 || !size || headers.has('content-encoding')) {
    return new Response(res.body, { status: res.status, headers })
  }
  headers.set('accept-ranges', 'bytes')
  const range = /^bytes=(\d*)-(\d*)$/.exec(request.headers.get('range') || '')
  const validator = request.headers.get('if-range')
  if (request.method !== 'GET' || !range || (!range[1] && !range[2]) ||
      (validator && validator !== headers.get('etag'))) {
    return new Response(res.body, { headers })
  }
  const start = range[1] ? Number(range[1]) : Math.max(0, size - Number(range[2]))
  const end = range[1] && range[2] ? Math.min(size - 1, Number(range[2])) : size - 1
  if (start > end) {
    res.body.cancel()
    return new Response(null, { status: 416, headers: { 'content-range': 'bytes */' + size } })
  }
  headers.set('content-range', `bytes ${start}-${end}/${size}`)
  const length = end - start + 1
  if (length === size) return new Response(res.body, { status: 206, headers })
  let offset = 0
  const window = new TransformStream({
    transform(chunk, controller) {
      const left = Math.max(0, start - offset)
      const right = Math.min(chunk.length, end + 1 - offset)
      if (right > left) controller.enqueue(chunk.subarray(left, right))
      offset += chunk.length
      if (offset > end) controller.terminate()
    },
  })
  const stream = new FixedLengthStream(length)
  res.body.pipeThrough(window).pipeTo(stream.writable).catch(() => { /* Browser cancelled a seek. */ })
  headers.set('content-length', String(length))
  return new Response(stream.readable, { status: 206, headers })
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url)

    // Canonical domain 301 redirect: www.usecad.io & cadio.thinksmart.systems -> usecad.io
    if (url.hostname === 'www.usecad.io' || url.hostname === 'cadio.thinksmart.systems') {
      const canonical = new URL(url.pathname + url.search, 'https://usecad.io')
      return new Response(null, {
        status: 301,
        headers: {
          location: canonical.toString(),
          'cache-control': 'public, max-age=3600',
        },
      })
    }

    const ua = (request.headers.get('user-agent') || '').toLowerCase()
    const isRoot = url.pathname === '/' || url.pathname === '' || url.pathname === '/index.html'

    if (url.pathname === '/_i18n' || url.pathname.startsWith('/_i18n/')) {
      return notFound()
    }
    if (url.pathname === '/app' || url.pathname.startsWith('/app/')) {
      return serveWebApp(request, env, url)
    }
    if (url.pathname === '/install' || url.pathname === '/install.sh') {
      return serveInstaller(request, env, url, '/install.sh', 'text/x-shellscript; charset=utf-8')
    }
    if (url.pathname === '/install.ps1') {
      return serveInstaller(request, env, url, '/install.ps1', 'text/plain; charset=utf-8')
    }
    if (url.pathname === '/latest.json') {
      return serveManifest(request, url, ctx, LATEST_MANIFEST_UPSTREAM, 300)
    }
    if (url.pathname === '/beta.json') {
      return serveManifest(
        request,
        url,
        ctx,
        BETA_MANIFEST_UPSTREAM,
        60,
        BETA_MANIFEST_FALLBACK_UPSTREAM,
      )
    }

    if (isRoot && (ua.includes('curl') || ua.includes('wget') || ua.includes('httpie'))) {
      const headers = withSecurityHeaders(
        new Headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'public, max-age=300' }),
        true,
      )
      return new Response(request.method === 'HEAD' ? null : ANSI_BANNER, { status: 200, headers })
    }

    const film = url.pathname === '/film' || url.pathname === '/film/'
    if (isRoot || film) {
      const lang = negotiateLocale(request)
      const target = new URL(film ? '/_i18n/film-' + lang : lang === 'zh' ? '/_i18n/zh' : '/', url)
      const res = await env.ASSETS.fetch(new Request(target, { method: request.method, headers: request.headers }))
      const headers = withSecurityHeaders(new Headers(res.headers), true)
      headers.set('vary', ROOT_VARY)
      headers.set('content-language', lang === 'zh' ? 'zh-CN' : 'en')
      headers.set('cache-control', 'private, no-cache')
      return new Response(request.method === 'HEAD' ? null : res.body, {
        status: res.status,
        statusText: res.statusText,
        headers,
      })
    }

    const res = await env.ASSETS.fetch(request)
    const headers = withSecurityHeaders(new Headers(res.headers), false)
    if (url.pathname.startsWith('/films/') && url.pathname.endsWith('.mp4')) {
      return filmResponse(request, res, headers, url.pathname)
    }
    return new Response(request.method === 'HEAD' ? null : res.body, {
      status: res.status,
      statusText: res.statusText,
      headers,
    })
  },
}
