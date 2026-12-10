import { For } from 'solid-js'
import { Tabs, TabsList, TabsPanel, TabsTab } from '@ui-sdk/solid/tabs'
import { SectionIntro } from '../components/SectionIntro'
import { dict } from '../i18n'

export function Roadmap() {
  return (
    <section id="roadmap" class="eng-section eng-section-alt reveal-section">
      <div class="eng-container">
        <SectionIntro
          index="06"
          eyebrow={dict().roadmap.eyebrow}
          heading={dict().roadmap.heading}
          lead={dict().roadmap.lead}
        />

        <Tabs defaultValue="stage1">
          <TabsList class="cadio-tabs-list roadmap-tabs" aria-label={dict().roadmap.eyebrow}>
            <For each={dict().roadmap.stages}>
              {(stage, i) => (
                <TabsTab value={stage.id}>
                  <span class={`rm-tab-dot tone-${stage.tone}`} aria-hidden="true" />
                  <span class="rm-tab-index tabular">{`0${i() + 1}`}</span>
                  {stage.tab}
                </TabsTab>
              )}
            </For>
          </TabsList>

          <For each={dict().roadmap.stages}>
            {(stage) => (
              <TabsPanel value={stage.id}>
                <div class="roadmap-panel">
                  <div class="rm-meta">
                    <p class={`rm-status tone-${stage.tone}`}>{stage.status}</p>
                    <h3>{stage.title}</h3>
                    <p class="rm-subtitle">{stage.subtitle}</p>
                    <p class="rm-boundary">{stage.boundary}</p>
                  </div>
                  <ol class="rm-list">
                    <For each={stage.items}>{(item) => <li>{item}</li>}</For>
                  </ol>
                </div>
              </TabsPanel>
            )}
          </For>
        </Tabs>
      </div>
    </section>
  )
}
