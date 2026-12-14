import fs from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const root = path.resolve(__dirname, '..')
const assetsDir = path.join(root, '.cloudflare/output/v1/workers/default/assets')
const enHtmlPath = path.join(assetsDir, 'index.html')
const zhHtmlPath = path.join(assetsDir, '_i18n/zh.html')

const { renderPage, hydrationScript } = await import(
  pathToFileURL(path.join(root, '.ssr/entry-server.mjs')).href
)

const ZH_HEAD = {
  title: 'CADIO — 为人与智能体设计的三维 CAD',
  description: '用 Rust 写成的开源 CAD 内核：在代码里建模，在 Git 里评审，智能体用 CADIO CLI 验证设计。',
  ogDescription: '用图形界面或 Rust 建模，智能体修改 Rust 源码，用 CADIO CLI 验证结果，在 Git 中审阅变更。',
}

function replaceRequired(source, pattern, replacement, label) {
  const next = source.replace(pattern, replacement)
  if (next === source) throw new Error(`[prerender] failed to replace ${label}`)
  return next
}

function localizeHeadForZh(template) {
  let out = template
  out = replaceRequired(out, '<html lang="en">', '<html lang="zh-CN">', 'html lang')
  out = replaceRequired(out, /<title>[^<]*<\/title>/, `<title>${ZH_HEAD.title}</title>`, 'title')
  out = replaceRequired(out, /(<meta\s+name="description"\s+content=")[^"]*(")/, `$1${ZH_HEAD.description}$2`, 'description')
  out = replaceRequired(out, /(<meta\s+property="og:locale"\s+content=")en_US(")/, '$1zh_CN$2', 'og:locale')
  out = replaceRequired(out, /(<meta\s+property="og:title"\s+content=")[^"]*(")/, `$1${ZH_HEAD.title}$2`, 'og:title')
  out = replaceRequired(out, /(<meta\s+property="og:description"\s+content=")[^"]*(")/, `$1${ZH_HEAD.ogDescription}$2`, 'og:description')
  return out
}

const ROOT_PLACEHOLDER = '<div id="root"></div>'
const STYLESHEET_RE = /<link\s+rel="stylesheet"[^>]*href="(\/assets\/[^"]+\.css)"[^>]*>/

const rawHtml = await fs.readFile(enHtmlPath, 'utf8')
if (!rawHtml.includes(ROOT_PLACEHOLDER)) throw new Error(`[prerender] ${enHtmlPath} lacks ${ROOT_PLACEHOLDER}`)

const cssMatch = STYLESHEET_RE.exec(rawHtml)
if (!cssMatch) throw new Error(`[prerender] ${enHtmlPath} missing built stylesheet <link>`)
const cssPath = path.join(assetsDir, cssMatch[1].replace(/^\//, ''))
const inlineCss = (await fs.readFile(cssPath, 'utf8')).replaceAll('</style>', '<\\/style>')
const template = rawHtml
  .replace(cssMatch[0], `<style>${inlineCss}</style>`)
  .replace('</head>', `${hydrationScript()}</head>`)

const enHtml = template.replace(ROOT_PLACEHOLDER, `<div id="root">${renderPage('en')}</div>`)
const zhHtml = localizeHeadForZh(template).replace(ROOT_PLACEHOLDER, `<div id="root">${renderPage('zh')}</div>`)

await fs.writeFile(enHtmlPath, enHtml, 'utf8')
await fs.mkdir(path.dirname(zhHtmlPath), { recursive: true })
await fs.writeFile(zhHtmlPath, zhHtml, 'utf8')

console.log(
  `[prerender] inlined ${cssMatch[1]}; wrote ${path.relative(root, enHtmlPath)} (${enHtml.length} B) + ${path.relative(root, zhHtmlPath)} (${zhHtml.length} B)`,
)


for (const lang of ['en','zh']) {
  const title = lang === 'zh' ? '最后一笔 — CADIO' : 'The Last Stroke — CADIO'
  const description = lang === 'zh'
    ? '一块装不上的电机安装板。看智能体如何用 Rust 和 CADIO CLI 修改并验证设计，再亲手试试同款模型。'
    : 'A motor plate won’t fit. Watch an agent fix and test it with Rust and the CADIO CLI, then try the same model.'
  const page = (lang === 'zh' ? localizeHeadForZh(template) : template)
    .replace(/<title>[^<]*<\/title>/, `<title>${title}</title>`)
    .replace(/(og:title" content=")[^"]+/, '$1' + title)
    .replace(/(description" content=")[^"]+/g, '$1' + description)
    .replaceAll('https://usecad.io/"', 'https://usecad.io/film"')
    .replace('https://usecad.io/share.png', 'https://usecad.io/films/The-Last-Stroke.jpg')
    .replace(ROOT_PLACEHOLDER, `<div id="root">${renderPage(lang,true)}</div>`)
  await fs.writeFile(path.join(assetsDir, '_i18n', 'film-' + lang + '.html'), page)
}
