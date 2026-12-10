const W = '\x1b[38;2;241;244;248m'
const B = '\x1b[1m'
const S = '\x1b[38;2;96;165;250m'
const E = '\x1b[38;2;52;211;153m'
const D = '\x1b[38;2;160;174;192m'
const M = '\x1b[38;2;107;114;130m'
const X = '\x1b[0m'

const REPO_URL = 'https://github.com/thinksmart-systems/cadio'
const LANG_COOKIE = 'cadio_lang'
const ROOT_VARY = 'Accept-Language, Cookie, User-Agent'

const ANSI_BANNER = `
  ${B}${W}C Λ D I O${X}  ${M}·${X}  ${S}Engineering, computed.${X}
  ${D}Deterministic pure-Rust B-Rep CAD stack. Zero binary black boxes.${X}
  ${M}确定性纯 Rust B-Rep 几何内核 · 实时双向 Rust DSL · 264 条强类型 MCP 命令${X}

  ${S}GET STARTED${X}
    git clone ${REPO_URL}.git
    cd cadio && cargo fetch --locked && just ui

  ${S}MCP SERVER${X}
    claude mcp add cadio -- cadio mcp --headless --allow "$PWD"

  ${E}VERIFIED BASELINE${X}
    · ~251k lines of pure safe Rust (unsafe_code = deny) · 1,887 tests
    · 264 typed commands across GPUI UI, Headless CLI, Unix Socket & MCP
    · Pure-Rust STEP AP214/AP242, 3MF, STL, DXF, SVG, glTF 2.0 & Vector PDF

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

function notFound() {
  return new Response('Not Found\n', {
    status: 404,
    headers: withSecurityHeaders(
      new Headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }),
      false,
    ),
  })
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

    if (isRoot && (ua.includes('curl') || ua.includes('wget') || ua.includes('httpie'))) {
      const headers = withSecurityHeaders(
        new Headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'public, max-age=300' }),
        true,
      )
      return new Response(request.method === 'HEAD' ? null : ANSI_BANNER, { status: 200, headers })
    }

    if (isRoot) {
      const lang = negotiateLocale(request)
      const target = new URL(lang === 'zh' ? '/_i18n/zh' : '/', url)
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
    return new Response(request.method === 'HEAD' ? null : res.body, {
      status: res.status,
      statusText: res.statusText,
      headers,
    })
  },
}
