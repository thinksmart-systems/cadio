import { generateHydrationScript, renderToString } from '@solidjs/web'

import { App } from './App'
import { type Locale, setServerLocale } from './i18n'

export function renderPage(locale: Locale): string {
  setServerLocale(locale)
  return renderToString(() => <App />)
}

export function hydrationScript(): string {
  return generateHydrationScript()
}
