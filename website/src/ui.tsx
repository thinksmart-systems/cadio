export function Arrow(props: { down?: boolean }) {
  return <svg class="arrow" viewBox="0 0 20 20" aria-hidden="true">
    <path d={props.down ? 'M10 2v16m-7-7 7 7 7-7' : 'M4 16 16 4M5 4h11v11'}/>
  </svg>
}
export function Wordmark() {
  return <img src="/cadio-wordmark.svg" alt="CADIO" width="139" height="28"/>
}
