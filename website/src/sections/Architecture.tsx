import { For } from 'solid-js'
import { SectionIntro } from '../components/SectionIntro'
import { dict } from '../i18n'

/** Layer index of each crate in the dependency stack (top depends on everything below). */
const LAYER: Record<string, number> = {
  'cadio-app': 4,
  'cadio-design': 3,
  'cadio-exchange': 2,
  'cadio-viewer': 2,
  'cadio-kernel': 1,
  'cadio-model': 0,
}
const MAX_LOC = 100

type Crate = ReturnType<typeof dict>['architecture']['crates'][number]

export function Architecture() {
  const layers = () => {
    const rows: { layer: number; crates: Crate[] }[] = []
    for (const c of dict().architecture.crates) {
      const layer = LAYER[c.name]
      const row = rows.find((r) => r.layer === layer)
      if (row) row.crates.push(c)
      else rows.push({ layer, crates: [c] })
    }
    return rows
  }

  return (
    <section id="architecture" class="eng-section reveal-section">
      <div class="eng-container">
        <SectionIntro
          index="05"
          eyebrow={dict().architecture.eyebrow}
          heading={dict().architecture.heading}
          lead={dict().architecture.lead}
        />

        <ol class="crate-stack" aria-label={dict().architecture.heading}>
          <For each={layers()}>
            {(row) => (
              <li class="crate-layer">
                <span class="crate-layer-index tabular" aria-hidden="true">
                  L{row.layer}
                </span>
                <div class={`crate-layer-cells${row.crates.length > 1 ? ' is-split' : ''}`}>
                  <For each={row.crates}>
                    {(c) => (
                      <div class="crate-cell">
                        <div class="crate-cell-head">
                          <span class="crate-tier">{c.tier}</span>
                          <code class="crate-name">{c.name}</code>
                          <span class="crate-loc tabular">
                            ~{c.loc}k {dict().architecture.locLabel}
                          </span>
                        </div>
                        <p class="crate-role">{c.role}</p>
                        <span class="crate-bar" aria-hidden="true">
                          <span class="crate-bar-fill" style={{ width: `${(c.loc / MAX_LOC) * 100}%` }} />
                        </span>
                      </div>
                    )}
                  </For>
                </div>
              </li>
            )}
          </For>
        </ol>
        <p class="crate-note">
          <span class="crate-note-arrow" aria-hidden="true">
            ↓
          </span>
          {dict().architecture.note}
        </p>
      </div>
    </section>
  )
}
