import type { JSX } from '@solidjs/web'

/** Shared section heading: numbered mono eyebrow, display heading and lead paragraph. */
export function SectionIntro(props: {
  index: string
  eyebrow: string
  heading: string
  lead: JSX.Element
  id?: string
}) {
  return (
    <header class="section-intro">
      <p class="eyebrow">
        <span class="eyebrow-index tabular">{props.index}</span>
        <span class="eyebrow-rule" aria-hidden="true" />
        {props.eyebrow}
      </p>
      <h2 id={props.id}>{props.heading}</h2>
      <p class="section-lead">{props.lead}</p>
    </header>
  )
}
