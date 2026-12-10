import { For } from 'solid-js'
import { SectionIntro } from '../components/SectionIntro'
import { dict } from '../i18n'

export function TrustComparison() {
  return (
    <section id="local-first" class="eng-section eng-section-alt reveal-section">
      <div class="eng-container">
        <SectionIntro index="04" eyebrow={dict().trust.eyebrow} heading={dict().trust.heading} lead={dict().trust.lead} />

        <div class="trust-pillars">
          <For each={dict().trust.pillars}>
            {(pillar, i) => (
              <div class="trust-pillar">
                <span class="trust-index tabular" aria-hidden="true">
                  {`0${i() + 1}`}
                </span>
                <h3>{pillar.title}</h3>
                <p>{pillar.body}</p>
              </div>
            )}
          </For>
        </div>

        <div class="compare-table-wrap" tabindex="0" role="region" aria-label={dict().trust.compareCaption}>
          <table class="compare-table">
            <caption class="sr-only">{dict().trust.compareCaption}</caption>
            <thead>
              <tr>
                <For each={dict().trust.columns}>
                  {(col, i) => (
                    <th scope="col" class={i() === 1 ? 'col-cadio' : ''}>
                      {col}
                    </th>
                  )}
                </For>
              </tr>
            </thead>
            <tbody>
              <For each={dict().trust.rows}>
                {(row) => (
                  <tr>
                    <For each={row}>
                      {(cell, i) =>
                        i() === 0 ? (
                          <th scope="row">{cell}</th>
                        ) : (
                          <td class={i() === 1 ? 'col-cadio' : ''}>{cell}</td>
                        )
                      }
                    </For>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    </section>
  )
}
