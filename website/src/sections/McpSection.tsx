import { createMemo, createSignal } from 'solid-js'
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from '@ui-sdk/solid/segmented-control'
import { BrepMetrologyRig } from '../components/BrepMetrologyRig'
import { SectionIntro } from '../components/SectionIntro'
import { dict, MCP_SNIPPETS, type McpClient } from '../i18n'

export function McpSection() {
  const [stepIdx, setStepIdx] = createSignal('0')
  const [client, setClient] = createSignal<McpClient>('claude')
  const [copied, setCopied] = createSignal(false)

  const step = createMemo(() => dict().mcp.steps[Number(stepIdx())] ?? dict().mcp.steps[0])

  const copySnippet = async () => {
    try {
      await navigator.clipboard.writeText(MCP_SNIPPETS[client()])
      setCopied(true)
      setTimeout(() => setCopied(false), 1600)
    } catch {
      // Clipboard unavailable
    }
  }

  return (
    <section id="mcp" class="eng-section eng-section-alt reveal-section">
      <div class="eng-container">
        <SectionIntro index="02" eyebrow={dict().mcp.eyebrow} heading={dict().mcp.heading} lead={dict().mcp.lead} />

        <div class="mcp-grid">
          <div class="mcp-stepper-col">
            <SegmentedControl
              class="cadio-seg"
              aria-label="Agent verification step"
              value={stepIdx()}
              onValueChange={(next) => next && setStepIdx(next)}
            >
              <SegmentedControlIndicator />
              <SegmentedControlItem value="0">{dict().mcp.steps[0].label}</SegmentedControlItem>
              <SegmentedControlItem value="1">{dict().mcp.steps[1].label}</SegmentedControlItem>
              <SegmentedControlItem value="2">{dict().mcp.steps[2].label}</SegmentedControlItem>
            </SegmentedControl>

            <BrepMetrologyRig step={Number(stepIdx())} />
          </div>

          <div class="mcp-config-col">
            <div class="mcp-call">
              <div class="mcp-call-head">
                <span class="mono-label">agent → cadio mcp</span>
                <span class="mono-label tabular">{`0${Number(stepIdx()) + 1} / 03`}</span>
              </div>
              <pre class="mcp-call-cmd">
                <code>{step().cmd}</code>
              </pre>
              <div class={`mcp-call-result tone-${step().tone}`} aria-live="polite">
                <span class="mcp-call-label">{dict().mcp.responseLabel}</span>
                <p class="mcp-status">{step().status}</p>
                <p class="mcp-summary">{step().summary}</p>
              </div>
            </div>

            <div class="mcp-config-head">
              <h3>{dict().mcp.configTitle}</h3>
              <SegmentedControl
                class="cadio-seg"
                aria-label="MCP client"
                value={client()}
                onValueChange={(next) => next && setClient(next as McpClient)}
              >
                <SegmentedControlIndicator />
                <SegmentedControlItem value="claude">Claude Code</SegmentedControlItem>
                <SegmentedControlItem value="cursor">Cursor</SegmentedControlItem>
                <SegmentedControlItem value="codex">Codex CLI</SegmentedControlItem>
                <SegmentedControlItem value="antigravity">Antigravity</SegmentedControlItem>
              </SegmentedControl>
            </div>

            <div class="code-block">
              <button type="button" class="copy-btn" onClick={copySnippet}>
                {copied() ? dict().quickstart.copied : dict().quickstart.copy}
              </button>
              <pre>
                <code>{MCP_SNIPPETS[client()]}</code>
              </pre>
            </div>

            <p class="mcp-note">
              {dict().mcp.notePrefix}
              <code>cadio run</code>
              {dict().mcp.noteMid1}
              <code>cadio agent</code>
              {dict().mcp.noteMid2}
              <code>cadio mcp</code>
              {dict().mcp.noteSuffix}
            </p>
          </div>
        </div>
      </div>
    </section>
  )
}
