const W = '\x1b[38;2;241;244;248m'
const B = '\x1b[1m'
const S = '\x1b[38;2;255;73;28m'
const E = '\x1b[38;2;52;211;153m'
const D = '\x1b[38;2;160;174;192m'
const M = '\x1b[38;2;107;114;130m'
const X = '\x1b[0m'

const REPO_URL = 'https://github.com/thinksmart-systems/cadio'
const LATEST_MANIFEST_UPSTREAM = `${REPO_URL}/releases/latest/download/latest.json`
const BETA_MANIFEST_UPSTREAM = `${REPO_URL}/releases/download/beta/beta.json`
const RELEASES_URL = `${REPO_URL}/releases`
const LANG_COOKIE = 'cadio_lang'
const ROOT_VARY = 'Accept-Language, Cookie, User-Agent'

const ANSI_BANNER = `
  ${B}${W}C Λ D I O${X}  ${M}·${X}  ${S}3D CAD for people and agents.${X}
  ${D}Deterministic pure-Rust B-Rep CAD stack. Zero binary black boxes.${X}
  ${M}确定性纯 Rust B-Rep 几何内核 · 实时双向 Rust DSL · CLI${X}

  ${S}INSTALL (macOS / Linux)${X}
    curl -fsSL https://usecad.io/install.sh | sh

  ${S}BETA CHANNEL${X}
    curl -fsSL https://usecad.io/install.sh | sh -s -- --channel beta

  ${S}MANIFESTS${X}
    https://usecad.io/latest.json · /beta.json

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

function jsonResponse(payload, status = 200, cacheControl = 'no-store') {
  const headers = withSecurityHeaders(
    new Headers({
      'content-type': 'application/json; charset=utf-8',
      'cache-control': cacheControl,
      'access-control-allow-origin': '*',
    }),
    false,
  )
  return new Response(JSON.stringify(payload, null, 2), { status, headers })
}

async function serveInstaller(request, env, url) {
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return new Response('Method Not Allowed\n', {
      status: 405,
      headers: withSecurityHeaders(
        new Headers({ allow: 'GET, HEAD', 'content-type': 'text/plain; charset=utf-8' }),
        false,
      ),
    })
  }

  const assetUrl = new URL('/install.sh', url.origin)
  const assetResponse = await env.ASSETS.fetch(
    new Request(assetUrl.toString(), { method: request.method, headers: request.headers }),
  )
  if (!assetResponse.ok && assetResponse.status !== 304) {
    return new Response('Installer script not found\n', {
      status: assetResponse.status === 404 ? 404 : 502,
      headers: withSecurityHeaders(
        new Headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }),
        false,
      ),
    })
  }

  const headers = withSecurityHeaders(new Headers(assetResponse.headers), false)
  headers.set('content-type', 'text/x-shellscript; charset=utf-8')
  headers.set('cache-control', 'public, max-age=300')
  return new Response(request.method === 'HEAD' ? null : assetResponse.body, {
    status: assetResponse.status,
    headers,
  })
}

async function serveManifest(request, upstreamUrl, cacheMaxAge) {
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return jsonResponse({ error: 'method_not_allowed', message: 'Use GET or HEAD.' }, 405)
  }

  let upstream
  try {
    upstream = await fetch(upstreamUrl, {
      method: request.method,
      headers: { 'user-agent': 'cadio-website-worker', accept: 'application/json' },
      redirect: 'follow',
    })
  } catch {
    return jsonResponse(
      {
        error: 'upstream_unavailable',
        message: 'Unable to reach GitHub Releases for manifest.',
        releases_url: RELEASES_URL,
      },
      502,
    )
  }

  if (upstream.status === 404) {
    return jsonResponse(
      {
        error: 'release_not_found',
        message: 'No published Cadio release manifest found on this channel yet.',
        releases_url: RELEASES_URL,
      },
      404,
      'public, max-age=60',
    )
  }

  if (!upstream.ok) {
    return jsonResponse(
      {
        error: 'upstream_error',
        message: 'GitHub Releases manifest fetch returned an unexpected status.',
        upstream_status: upstream.status,
        releases_url: RELEASES_URL,
      },
      502,
    )
  }

  const cacheControl = `public, max-age=${cacheMaxAge}`
  if (request.method === 'HEAD') {
    const headers = withSecurityHeaders(
      new Headers({
        'content-type': 'application/json; charset=utf-8',
        'cache-control': cacheControl,
        'access-control-allow-origin': '*',
      }),
      false,
    )
    return new Response(null, { status: 200, headers })
  }

  let bodyText
  try {
    bodyText = await upstream.text()
    JSON.parse(bodyText)
  } catch {
    return jsonResponse(
      {
        error: 'invalid_manifest',
        message: 'Upstream release manifest was not valid JSON.',
        releases_url: RELEASES_URL,
      },
      502,
    )
  }

  const headers = withSecurityHeaders(
    new Headers({
      'content-type': 'application/json; charset=utf-8',
      'cache-control': cacheControl,
      'access-control-allow-origin': '*',
    }),
    false,
  )
  return new Response(bodyText, { status: 200, headers })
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
  async fetch(request, env) {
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
    if (url.pathname === '/install' || url.pathname === '/install.sh') {
      return serveInstaller(request, env, url)
    }
    if (url.pathname === '/latest.json') {
      return serveManifest(request, LATEST_MANIFEST_UPSTREAM, 300)
    }
    if (url.pathname === '/beta.json') {
      return serveManifest(request, BETA_MANIFEST_UPSTREAM, 60)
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
