import { createSignal } from 'solid-js'
import { dict, QUICKSTART_CMD, REPO_URL } from '../i18n'

export function QuickstartDialog(props: {
  ref: (el: HTMLDialogElement) => void
  onClose: () => void
}) {
  const [copied, setCopied] = createSignal(false)
  let dialogEl: HTMLDialogElement | undefined

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(QUICKSTART_CMD)
      setCopied(true)
      setTimeout(() => setCopied(false), 1600)
    } catch {
      // Clipboard may be unavailable
    }
  }

  const handleBackdropClick = (e: MouseEvent) => {
    if (!dialogEl || e.target !== dialogEl) return
    const rect = dialogEl.getBoundingClientRect()
    const inside =
      rect.top <= e.clientY &&
      e.clientY <= rect.top + rect.height &&
      rect.left <= e.clientX &&
      e.clientX <= rect.left + rect.width
    if (!inside) props.onClose()
  }

  return (
    <dialog
      ref={(el) => {
        dialogEl = el
        props.ref(el)
      }}
      class="cadio-dialog"
      {...({ closedby: 'any' } as Record<string, string>)}
      aria-labelledby="qs-dialog-title"
      onClick={handleBackdropClick}
    >
      <div class="dialog-head">
        <h2 id="qs-dialog-title">{dict().quickstart.heading}</h2>
        <button type="button" class="dialog-close" onClick={props.onClose}>
          {dict().quickstart.close}
        </button>
      </div>
      <div class="dialog-body">
        <p>{dict().quickstart.lead}</p>
        <div class="code-block">
          <button type="button" class="copy-btn" onClick={copy}>
            {copied() ? dict().quickstart.copied : dict().quickstart.copy}
          </button>
          <pre>
            <code>{QUICKSTART_CMD}</code>
          </pre>
        </div>
        <div class="qs-actions">
          <a class="cta-primary" href={REPO_URL} target="_blank" rel="noopener noreferrer">
            {dict().quickstart.viewGithub}
          </a>
        </div>
      </div>
    </dialog>
  )
}
