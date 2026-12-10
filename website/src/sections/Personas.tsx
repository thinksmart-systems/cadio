import { createSignal, For } from 'solid-js'
import { ChannelPress } from '../components/ChannelPress'
import { SectionIntro } from '../components/SectionIntro'
import { dict } from '../i18n'

export function Personas() {
  const [copiedIdx, setCopiedIdx] = createSignal<number | null>(null)

  const copyCmd = async (cmd: string, idx: number) => {
    try {
      await navigator.clipboard.writeText(cmd)
      setCopiedIdx(idx)
      setTimeout(() => {
        if (copiedIdx() === idx) setCopiedIdx(null)
      }, 1600)
    } catch {
      // Clipboard unavailable
    }
  }

  return (
    <section id="channels" class="eng-section reveal-section">
      <div class="eng-container">
        <SectionIntro
          index="03"
          eyebrow={dict().channels.eyebrow}
          heading={dict().channels.heading}
          lead={dict().channels.lead}
        />

        <div class="channels-layout">
          <ChannelPress />

          <ul class="persona-list">
            <For each={dict().channels.items}>
              {(item, idx) => (
                <li class="persona-row">
                  <div class="persona-head">
                    <span class="persona-tag">{item.channel}</span>
                    <h3>{item.role}</h3>
                  </div>
                  <p class="persona-desc">{item.desc}</p>
                  <div class="cmd-line">
                    <span class="cmd-prompt" aria-hidden="true">
                      $
                    </span>
                    <code>{item.cmd}</code>
                    <button type="button" class="cmd-copy" onClick={() => copyCmd(item.cmd, idx())}>
                      {copiedIdx() === idx() ? dict().quickstart.copied : dict().quickstart.copy}
                    </button>
                  </div>
                </li>
              )}
            </For>
          </ul>
        </div>
      </div>
    </section>
  )
}
