import { createMemo, createSignal, Show } from 'solid-js'
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from '@ui-sdk/solid/segmented-control'
import { SectionIntro } from '../components/SectionIntro'
import { dict } from '../i18n'

type SourceMode = 'dsl' | 'diff' | 'program'

export function Workbench() {
  const [wallMm, setWallMm] = createSignal(2.4)
  const [mode, setMode] = createSignal<SourceMode>('dsl')

  const pass = createMemo(() => wallMm() >= 1.5)
  const solidVol = createMemo(() => {
    const w = wallMm()
    const outer = 140 * 95 * 32
    const inner = Math.max(0, (140 - 2 * w) * (95 - 2 * w) * (32 - w))
    return Math.round(outer - inner)
  })
  const massKg = createMemo(() => ((solidVol() * 0.0027) / 1000).toFixed(3))
  const pxWall = createMemo(() => Math.round(wallMm() * 9.5))

  const filename = createMemo(() => {
    if (mode() === 'dsl') return 'src/enclosure.rs'
    if (mode() === 'diff') return 'git diff main..feature/wall-tune'
    return 'enclosure.cadio (# cadio-document 2)'
  })

  return (
    <section id="workbench" class="eng-section reveal-section">
      <div class="eng-container">
        <SectionIntro
          index="01"
          eyebrow={dict().workbench.eyebrow}
          heading={dict().workbench.heading}
          lead={dict().workbench.lead}
        />

        <div class="workbench-controls">
          <div class="slider-control">
            <label for="wall-slider">
              <span>{dict().workbench.wallLabel}</span>
              <output for="wall-slider" class="tabular">
                {wallMm().toFixed(1)} mm
              </output>
            </label>
            <input
              id="wall-slider"
              aria-describedby="wall-hint"
              type="range"
              min="1.0"
              max="4.0"
              step="0.2"
              value={wallMm()}
              onInput={(e) => setWallMm(Number(e.currentTarget.value))}
              style={{ '--fill': `${((wallMm() - 1) / 3) * 100}%` }}
            />
            <span id="wall-hint" class={`slider-hint${pass() ? '' : ' is-fail'}`}>
              {pass() ? dict().workbench.wallHint : dict().workbench.metrics.statusFail}
            </span>
          </div>

          <SegmentedControl
            class="cadio-seg"
            aria-label="Source view mode"
            value={mode()}
            onValueChange={(next) => next && setMode(next as SourceMode)}
          >
            <SegmentedControlIndicator />
            <SegmentedControlItem value="dsl">{dict().workbench.modes.dsl}</SegmentedControlItem>
            <SegmentedControlItem value="diff">{dict().workbench.modes.diff}</SegmentedControlItem>
            <SegmentedControlItem value="program">{dict().workbench.modes.program}</SegmentedControlItem>
          </SegmentedControl>
        </div>

        <div class="workbench-grid">
          <div class="wb-code-pane">
            <div class="pane-bar">
              <span class="mono-label">{filename()}</span>
              <span class="mono-label">cadio-design</span>
            </div>
            <pre class="wb-pre">
              <Show when={mode() === 'dsl'}>
                <code>{`use cadio_design::prelude::*;

pub fn enclosure(wall_mm: f64) -> Design {
    let base = Box::new("housing_base", mm(140.0), mm(95.0), mm(32.0))
        .fillet_vertical("outer_corners", mm(4.0))
        .shell("main_cavity", mm(${wallMm().toFixed(1)}));

    Design::part("enclosure", base)
        .rules(rules![
            min_wall(mm(1.5), mm(0.005)),
            mass(kg(0.50))
        ])
}`}</code>
              </Show>
              <Show when={mode() === 'diff'}>
                <code>
                  {'@@ -3,6 +3,6 @@ src/enclosure.rs\n'}
                  {' pub fn enclosure() -> Design {\n'}
                  {'     let depth_mm = mm(32.0);\n'}
                  <span class="diff-del">{'-    let wall_mm = mm(1.2); // previous rev'}</span>
                  <span class="diff-add">
                    {`+    let wall_mm = mm(${wallMm().toFixed(1)}); // ${
                      pass() ? 'verified B-Rep' : 'fails MinWall rule'
                    }`}
                  </span>
                  {'     Box::new("housing_base", mm(140.0), mm(95.0), depth_mm)\n'}
                  {'         .shell("main_cavity", wall_mm)\n'}
                  {' }'}
                </code>
              </Show>
              <Show when={mode() === 'program'}>
                <code>{`# cadio-document 2
unit mm
! param wall_mm = ${wallMm().toFixed(1)}
box housing_base w:140 d:95 h:32 on:xy
fillet_vertical outer_corners on:housing_base r:4.0
shell main_cavity on:housing_base wall:!wall_mm
# report: closed_shell=true volume=${solidVol()}mm3 rule_min_wall=${pass() ? 'pass' : 'refused'}`}</code>
              </Show>
            </pre>
          </div>

          <div class="wb-visual-pane">
            <div class="pane-bar">
              <span class="mono-label">{dict().workbench.section}</span>
              <span class={`status-text ${pass() ? 'status-pass' : 'status-fail'}`}>
                {pass() ? dict().workbench.metrics.statusPass : dict().workbench.metrics.statusFail}
              </span>
            </div>

            <div class="svg-stage">
              <svg viewBox="0 0 520 300" role="img" aria-label="Parametric enclosure cross-section">
                <defs>
                  <pattern id="draft-grid" width="20" height="20" patternUnits="userSpaceOnUse">
                    <path
                      d="M 20 0 L 0 0 0 20"
                      fill="none"
                      stroke="currentColor"
                      stroke-opacity="0.08"
                      stroke-width="1"
                    />
                  </pattern>
                  <pattern
                    id="hatch-45"
                    width="8"
                    height="8"
                    patternUnits="userSpaceOnUse"
                    patternTransform="rotate(45)"
                  >
                    <line
                      x1="0"
                      y1="0"
                      x2="0"
                      y2="8"
                      stroke="currentColor"
                      stroke-opacity="0.32"
                      stroke-width="1.5"
                    />
                  </pattern>
                </defs>
                <rect width="520" height="300" fill="url(#draft-grid)" />
                <rect
                  x="90"
                  y="64"
                  width="340"
                  height="172"
                  rx="14"
                  fill="none"
                  stroke={pass() ? 'var(--semantic-pass)' : 'var(--semantic-fail)'}
                  stroke-opacity="0.18"
                  stroke-width="10"
                />
                <line
                  x1="260"
                  y1="24"
                  x2="260"
                  y2="276"
                  stroke="currentColor"
                  stroke-opacity="0.25"
                  stroke-dasharray="10 4 2 4"
                  stroke-width="1"
                />
                <line
                  x1="50"
                  y1="150"
                  x2="470"
                  y2="150"
                  stroke="currentColor"
                  stroke-opacity="0.25"
                  stroke-dasharray="10 4 2 4"
                  stroke-width="1"
                />
                <rect
                  x="90"
                  y="64"
                  width="340"
                  height="172"
                  rx="14"
                  fill="url(#hatch-45)"
                  stroke="currentColor"
                  stroke-width="2.2"
                />
                <rect
                  x={90 + pxWall()}
                  y={64 + pxWall()}
                  width={340 - 2 * pxWall()}
                  height={172 - 2 * pxWall()}
                  rx="7"
                  fill="var(--bg-surface)"
                  stroke="currentColor"
                  stroke-width="1.8"
                />
                <circle cx="107" cy="81" r="5" fill="var(--bg-page)" stroke="currentColor" stroke-width="1.5" />
                <circle cx="413" cy="81" r="5" fill="var(--bg-page)" stroke="currentColor" stroke-width="1.5" />
                <circle cx="107" cy="219" r="5" fill="var(--bg-page)" stroke="currentColor" stroke-width="1.5" />
                <circle cx="413" cy="219" r="5" fill="var(--bg-page)" stroke="currentColor" stroke-width="1.5" />
                <line x1="90" y1="42" x2="90" y2="62" stroke="var(--accent-primary)" stroke-width="1.4" />
                <line
                  x1={90 + pxWall()}
                  y1="42"
                  x2={90 + pxWall()}
                  y2="86"
                  stroke="var(--accent-primary)"
                  stroke-width="1.4"
                />
                <line
                  x1="90"
                  y1="48"
                  x2={90 + pxWall()}
                  y2="48"
                  stroke="var(--accent-primary)"
                  stroke-width="2"
                />
                <text
                  x={90 + pxWall() + 8}
                  y="52"
                  fill="var(--accent-primary)"
                  font-family="JetBrains Mono, monospace"
                  font-size="12"
                  font-weight="500"
                >
                  wall_mm: {wallMm().toFixed(1)} mm
                </text>
                <line x1="90" y1="256" x2="430" y2="256" stroke="currentColor" stroke-opacity="0.5" stroke-width="1" />
                <text
                  x="260"
                  y="273"
                  text-anchor="middle"
                  fill="currentColor"
                  fill-opacity="0.72"
                  font-family="JetBrains Mono, monospace"
                  font-size="11"
                >
                  140.00 mm · ±0.001 mm B-Rep
                </text>
              </svg>
            </div>

            <dl class="wb-metrics">
              <div>
                <dt>{dict().workbench.metrics.volume}</dt>
                <dd class="tabular">{solidVol().toLocaleString('en-US')} mm³</dd>
              </div>
              <div>
                <dt>{dict().workbench.metrics.mass}</dt>
                <dd class="tabular">{massKg()} kg</dd>
              </div>
              <div>
                <dt>{dict().workbench.metrics.minWall}</dt>
                <dd class="tabular">
                  <span class={pass() ? 'status-pass' : 'status-fail'}>
                    {pass() ? dict().workbench.metrics.statusPass : dict().workbench.metrics.statusFail.split(' · ')[0]}
                  </span>
                </dd>
              </div>
            </dl>
          </div>
        </div>
      </div>
    </section>
  )
}
