import { createSignal } from 'solid-js'
import { CadioWordmark } from '../components/CadioWordmark'
import { SectionIntro } from '../components/SectionIntro'
import { ALAN_URL, dict, M3_URL, QUICKSTART_CMD, REPO_URL, SLOWPAGE_URL } from '../i18n'

export function QuickstartFooter() {
  const [copied, setCopied] = createSignal(false)

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(QUICKSTART_CMD)
      setCopied(true)
      setTimeout(() => setCopied(false), 1600)
    } catch {
      // Clipboard unavailable
    }
  }

  const ext = { target: '_blank', rel: 'noopener noreferrer' } as const

  return (
    <>
      <section id="quickstart" class="eng-section reveal-section">
        <div class="eng-container quickstart-layout">
          <div>
            <SectionIntro
              index="07"
              eyebrow={dict().quickstart.eyebrow}
              heading={dict().quickstart.heading}
              lead={dict().quickstart.lead}
            />
            <div class="qs-actions">
              <a class="cta-primary" href={REPO_URL} {...ext}>
                {dict().quickstart.viewGithub}
                <span aria-hidden="true">↗</span>
              </a>
              <a class="cta-ghost" href={`${REPO_URL}/blob/main/docs/architecture.md`} {...ext}>
                {dict().quickstart.readDocs}
              </a>
            </div>
          </div>

          <div class="terminal">
            <div class="terminal-bar">
              <span class="terminal-dots" aria-hidden="true">
                <span />
                <span />
                <span />
              </span>
              <span class="mono-label">~/cadio</span>
              <button type="button" class="cmd-copy" onClick={copy}>
                {copied() ? dict().quickstart.copied : dict().quickstart.copy}
              </button>
            </div>
            <pre class="terminal-body">
              <code>{QUICKSTART_CMD}</code>
            </pre>
          </div>
        </div>
      </section>

      <footer class="site-footer">
        <div class="eng-container footer-inner">
          <div class="footer-brand">
            <CadioWordmark class="footer-wordmark-svg" />
            <p>{dict().footer.license}</p>
          </div>
          <nav class="footer-links" aria-label="Footer">
            <a href={REPO_URL} {...ext}>
              {dict().footer.links.repo}
            </a>
            <a href={`${REPO_URL}/blob/main/docs/architecture.md`} {...ext}>
              {dict().footer.links.docs}
            </a>
            <a href={`${REPO_URL}/blob/main/docs/mcp-quickstart.md`} {...ext}>
              {dict().footer.links.mcp}
            </a>
          </nav>
          <div class="footer-family">
            <span class="footer-family-label">{dict().footer.family}</span>
            <a href={ALAN_URL} {...ext}>
              Alan
            </a>
            <a href={M3_URL} {...ext}>
              M3
            </a>
            <a href={SLOWPAGE_URL} {...ext}>
              Slowpage
            </a>
          </div>
        </div>
      </footer>
    </>
  )
}
