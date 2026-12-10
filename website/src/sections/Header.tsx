import { CadioWordmark } from '../components/CadioWordmark'
import { dict, toggleLocale } from '../i18n'

export function Header(props: {
  visible: boolean
  solid: boolean
  onOpenQuickstart: () => void
}) {
  const scrollToTop = (e: MouseEvent) => {
    e.preventDefault()
    window.scrollTo({
      top: 0,
      behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth',
    })
  }

  return (
    <header
      class={`site-header${props.visible ? ' is-visible' : ''}${props.solid ? ' is-solid' : ''}`}
      {...(!props.visible ? { inert: true } : {})}
    >
      <a href="#top" class="brand-wordmark" aria-label="CADIO Home" onClick={scrollToTop}>
        <CadioWordmark class="brand-svg" />
      </a>

      <nav class="site-nav" aria-label="Primary">
        <a href="#workbench">{dict().nav.dsl}</a>
        <a href="#mcp">{dict().nav.mcp}</a>
        <a href="#architecture">{dict().nav.architecture}</a>
        <a href="#roadmap">{dict().nav.roadmap}</a>
      </nav>

      <div class="header-actions">
        <button
          type="button"
          class="header-btn header-btn-ghost"
          aria-label="Switch language"
          onClick={toggleLocale}
        >
          {dict().nav.langToggle}
        </button>
        <button type="button" class="header-btn header-btn-solid" onClick={props.onOpenQuickstart}>
          {dict().nav.quickstart}
        </button>
      </div>
    </header>
  )
}
