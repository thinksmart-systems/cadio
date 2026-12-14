import { createSignal } from 'solid-js'

export type Locale = 'en' | 'zh'

export const LANG_COOKIE = 'cadio_lang'
export const SITE_URL = 'https://usecad.io'
export const REPO_URL = 'https://github.com/thinksmart-systems/cadio'
export const MCP_SNIPPETS = {
  claude: `claude mcp add cadio -- cadio mcp --headless --allow "$PWD"`,
  cursor: `{
  "mcpServers": {
    "cadio": {
      "command": "cadio",
      "args": ["mcp", "--headless", "--allow", "\${workspaceFolder}"]
    }
  }
}`,
  codex: `codex mcp add cadio -- cadio mcp --headless --allow "$PWD"`,
  antigravity: `{
  "mcpServers": {
    "cadio": {
      "command": "cadio",
      "args": ["mcp", "--headless", "--allow", "/path/to/workspace"]
    }
  }
}`,
} as const

export const INSTALL_SNIPPETS = {
  stable: `# macOS (Apple Silicon) & Linux (x86_64)
curl -fsSL ${SITE_URL}/install.sh | sh

# Self-update anytime
cadio update`,
  beta: `# Beta channel — macOS (Apple Silicon) & Linux (x86_64)
curl -fsSL ${SITE_URL}/install.sh | sh -s -- --channel beta

# Switch channels or update
cadio update`,
  source: `git clone ${REPO_URL}.git
cd cadio
cargo fetch --locked
just ui          # desktop workbench
just agent-demo  # worked agent example`,
} as const

export const QUICKSTART_CMD = INSTALL_SNIPPETS.stable

export function detectInitialLocale(): Locale {
  if (typeof document === 'undefined') return 'en'
  const match = document.cookie.match(/(?:^|;\s*)cadio_lang=(en|zh)(?:;|$)/)
  if (match) return match[1] as Locale
  return document.documentElement.lang.startsWith('zh') ? 'zh' : 'en'
}

const [locale, setLocaleSignal] = createSignal<Locale>(detectInitialLocale())

export { locale }

export function setServerLocale(next: Locale) {
  setLocaleSignal(next)
}

export function setLocale(next: Locale) {
  if (typeof document !== 'undefined') {
    document.cookie = `${LANG_COOKIE}=${next}; Path=/; Max-Age=31536000; SameSite=Lax`
    document.documentElement.lang = next === 'zh' ? 'zh-CN' : 'en'
    document.title = document.querySelector('main.cinema')
      ? (next === 'zh' ? '最后一笔 — CADIO' : 'The Last Stroke — CADIO')
      : next === 'zh' ? 'CADIO — 为人与智能体设计的三维 CAD' : 'CADIO — 3D CAD for people and agents'
  }
  setLocaleSignal(next)
}

export function toggleLocale() {
  setLocale(locale() === 'en' ? 'zh' : 'en')
}

export const t = (en: string, zh: string) => locale() === 'zh' ? zh : en
