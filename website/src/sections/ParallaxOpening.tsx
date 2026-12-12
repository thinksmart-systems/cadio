import type { JSX } from '@solidjs/web'
import { createEffect, createSignal, For } from 'solid-js'
import { CadioWordmark } from '../components/CadioWordmark'
import { dict } from '../i18n'

/*
 * ACT I — pinned 2.5D story stage.
 *
 * Performance contract (what keeps it smooth):
 * - rAF runs only while something is still moving (scroll easing or pointer easing),
 *   then parks; scroll / pointer / resize events wake it.
 * - No layout reads per frame: the track length is cached on resize.
 * - Only `transform` (and rare `visibility`) is written; every write is diffed so an
 *   unchanged value never touches the style system.
 * - The scene wipe is two counter-translated wrappers (`.scene` + `.scene-inner`) with
 *   `overflow: hidden`, a pure compositor clip instead of a repainting `clip-path`.
 * - Layer images come from a srcset (1920 / 2560 / 3840) and phones are capped at 2560.
 * - Heights use `svh` / `lvh`, so a mobile URL bar collapsing never resizes the stage.
 */

const WIPES = [
  { from: 1, to: 2, start: 0.28, end: 0.38 },
  { from: 2, to: 3, start: 0.62, end: 0.72 },
] as const

/** Horizontal focus of each scene's subject in frame fractions, used to pan on portrait screens. */
const FOCUS_X: Record<number, number> = { 1: 0.5, 2: 0.72, 3: 0.7 }

const CHAPTER_P = [0, 0.5, 0.86] as const

const clamp01 = (v: number) => (v < 0 ? 0 : v > 1 ? 1 : v)
const lerp = (a: number, b: number, t: number) => a + (b - a) * t
const smooth = (t: number) => t * t * (3 - 2 * t)
const range = (p: number, a: number, b: number) => clamp01((p - a) / (b - a))
const f2 = (v: number) => v.toFixed(2)

/** One full-frame art layer with responsive sources. Phones never download the 3840 master. */
function Layer(props: {
  name: string
  class: string
  ref: (el: HTMLImageElement) => void
  alt?: string
  eager?: boolean
}): JSX.Element {
  const src = (w: number) => `/layers/${props.name}-${w}.webp`
  return (
    <picture class="layer-picture">
      <source
        media="(max-width: 900px)"
        type="image/webp"
        srcset={`${src(1920)} 1920w, ${src(2560)} 2560w`}
        sizes="(min-aspect-ratio: 16/9) 108vw, 192vh"
      />
      <img
        ref={props.ref}
        class={`layer ${props.class}`}
        src={src(2560)}
        srcset={`${src(1920)} 1920w, ${src(2560)} 2560w, ${src(3840)} 3840w`}
        sizes="(min-aspect-ratio: 16/9) 108vw, 192vh"
        alt={props.alt ?? ''}
        width="3840"
        height="2160"
        decoding="async"
        fetchpriority={props.eager ? 'high' : 'low'}
        draggable={false}
      />
    </picture>
  )
}

export function ParallaxOpening(props: {
  onHeaderState: (visible: boolean, solid: boolean) => void
}) {
  let wrapperEl: HTMLDivElement | undefined
  let progressEl: HTMLDivElement | undefined
  let cueEl: HTMLDivElement | undefined
  let wipeCol: HTMLImageElement | undefined

  const sceneEl: Record<number, HTMLElement | undefined> = {}
  const innerEl: Record<number, HTMLDivElement | undefined> = {}
  const panEl: Record<number, HTMLDivElement | undefined> = {}
  const lay: Record<string, HTMLElement | undefined> = {}

  const [activeScene, setActiveScene] = createSignal(1)

  const jumpToP = (targetP: number) => {
    if (!wrapperEl) return
    const track = Math.max(1, wrapperEl.offsetHeight - window.innerHeight)
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches
    window.scrollTo({
      top: wrapperEl.offsetTop + Math.round(track * targetP),
      behavior: reduced ? 'auto' : 'smooth',
    })
  }

  const jumpToWorkbench = () => {
    const el = document.getElementById('workbench')
    if (!el) return
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches
    document.getElementById('wall-slider')?.focus({ preventScroll: true })
    const target = window.innerHeight < 540 ? el.querySelector('.slider-control') ?? el : el
    target.scrollIntoView({ behavior: reduced ? 'auto' : 'smooth', block: target === el ? 'start' : 'center' })
  }

  createEffect(
    () => undefined,
    () => {
      if (typeof window === 'undefined' || !wrapperEl) return
      const wrapper = wrapperEl
      const reducedMq = window.matchMedia('(prefers-reduced-motion: reduce)')
      const fineMq = window.matchMedia('(hover: hover) and (pointer: fine)')

      // ---- cached geometry (refreshed on resize only) ----
      let trackTop = 0
      let trackLen = 1
      let viewH = window.innerHeight
      const measure = () => {
        viewH = window.innerHeight
        trackTop = wrapper.offsetTop
        trackLen = Math.max(1, wrapper.offsetHeight - viewH)
        // Portrait pan: keep each scene's subject in view when the 16:9 frame is cropped.
        const frame = wrapper.querySelector<HTMLElement>('.stage-frame')
        const frameW = frame?.offsetWidth ?? window.innerWidth
        const visible = Math.min(1, window.innerWidth / frameW)
        // Landscape keeps the art-directed framing; only portrait screens pan toward the subject.
        const portrait = window.innerWidth < viewH
        const maxPan = portrait ? ((1 - visible) / 2) * frameW : 0
        for (const id of [1, 2, 3]) {
          const want = (0.5 - FOCUS_X[id]) * frameW
          const pan = Math.max(-maxPan, Math.min(maxPan, want))
          const el = panEl[id]
          if (el) el.style.transform = `translate3d(${pan.toFixed(1)}px,0,0)`
        }
      }

      // ---- diffed style writes ----
      const last = new WeakMap<HTMLElement, Record<string, string>>()
      const put = (el: HTMLElement | undefined, prop: 'transform' | 'visibility', value: string) => {
        if (!el) return
        let rec = last.get(el)
        if (!rec) last.set(el, (rec = {}))
        if (rec[prop] === value) return
        rec[prop] = value
        el.style[prop] = value
      }
      const T = (el: HTMLElement | undefined, x: number, y: number, s = 1) =>
        put(el, 'transform', `translate3d(${f2(x)}%,${f2(y)}%,0) scale(${s.toFixed(4)})`)

      // ---- state ----
      let pTarget = 0
      let pCur = 0
      let px = 0
      let py = 0
      let tpx = 0
      let tpy = 0
      let rafId = 0
      let lastT = 0
      let lastCue = ''
      const inertState: Record<number, boolean | undefined> = {}

      const readScroll = () => {
        const y = window.scrollY
        pTarget = clamp01((y - trackTop) / trackLen)
        const pastStage = y >= trackTop + trackLen + viewH * 0.12
        props.onHeaderState(pTarget > 0.03 || pastStage, pastStage)
      }

      const render = () => {
        const reduced = reducedMq.matches
        const p = pCur

        let wipe: (typeof WIPES)[number] | null = null
        for (const w of WIPES) if (p >= w.start && p <= w.end) wipe = w
        const base = p > WIPES[1].end ? 3 : p > WIPES[0].end ? 2 : 1
        if (base !== activeScene()) setActiveScene(base)

        const show: Record<number, boolean> = { 1: false, 2: false, 3: false }
        if (wipe) {
          const wt = smooth(range(p, wipe.start, wipe.end))
          const colTx = lerp(72, -72, wt) // column sweeps right → left across the frame
          const seam = Math.max(0, Math.min(100, 50 + colTx)) // seam welded to column centre
          show[wipe.from] = true
          show[wipe.to] = true
          put(sceneEl[wipe.from], 'transform', 'none')
          put(innerEl[wipe.from], 'transform', 'none')
          put(sceneEl[wipe.to], 'transform', `translate3d(${f2(seam)}%,0,0)`)
          put(innerEl[wipe.to], 'transform', `translate3d(${f2(-seam)}%,0,0)`)
          put(wipeCol, 'visibility', 'visible')
          put(wipeCol, 'transform', `translate3d(${f2(colTx)}%,0,0) scale(1.06)`)
        } else {
          show[base] = true
          put(sceneEl[base], 'transform', 'none')
          put(innerEl[base], 'transform', 'none')
          put(wipeCol, 'visibility', 'hidden')
        }
        for (const id of [1, 2, 3]) {
          put(sceneEl[id], 'visibility', show[id] ? 'visible' : 'hidden')
          const inert = !show[id] || id !== base
          if (inertState[id] !== inert) {
            inertState[id] = inert
            sceneEl[id]?.toggleAttribute('inert', inert)
          }
        }

        if (progressEl) put(progressEl, 'transform', `scaleX(${p.toFixed(4)})`)
        const cue = p > 0.025 ? 'hidden' : 'visible'
        if (cue !== lastCue && cueEl) {
          cueEl.classList.toggle('is-hidden', cue === 'hidden')
          lastCue = cue
        }

        if (show[1]) {
          const m = reduced ? 0 : range(p, 0, 0.34)
          T(lay.s1Scene, -px * 0.6, m * -2 - py * 0.4, 1.04 + m * 0.05)
          T(lay.s1Title, -px * 0.9, m * -4.5 - py * 0.5, 1 + m * 0.03)
          T(lay.s1Mid, px * 1.3, 19 - m * 5 + py * 0.8, 0.84 + m * 0.12)
          T(lay.s1Near, Math.min(0, -m * 20 + px * 2), 5 + m * 8 + py * 1.2, 1.02 + m * 0.16)
        }
        if (show[2]) {
          const m = reduced ? 0 : range(p, 0.34, 0.68)
          T(lay.s2Scene, -px * 0.5 - m * 2, -py * 0.4, 1.05 + m * 0.05)
          T(lay.s2Mid, 2 + px * 1.1 - m * 3.5, 2 - m * 2.8 + py * 0.7, 0.95 + m * 0.07)
          T(lay.s2Copy, -px * 0.7 - m * 1.4, m * -6 - py * 1.2)
          T(lay.s2Near, Math.max(0, 6 - m * 4 + px * 2), Math.max(0, 5 + m * 8 + py * 1.2), 1.02 + m * 0.1)
        }
        if (show[3]) {
          const m = reduced ? 0 : range(p, 0.68, 1)
          T(lay.s3Scene, -px * 0.4, -m * 1.5 - py * 0.4, 1.04 + m * 0.04)
          T(lay.s3Mid, 2 + px * 1 - m * 2, 4 - m * 2.5 + py * 0.6, 0.94 + m * 0.06)
          T(lay.s3Copy, -px * 0.6, m * -5 - py * 1.2)
          T(lay.s3Near, Math.min(0, -6 - m * 4 + px * 1.5), Math.max(0, 8 + m * 4 + py), 1.02 + m * 0.06)
        }
      }

      const frame = (now: number) => {
        rafId = 0
        const dt = lastT ? Math.min(0.064, (now - lastT) / 1000) : 1 / 60
        lastT = now
        const reduced = reducedMq.matches
        // Critically damped follow: wheel steps glide instead of jumping (τ ≈ 70 ms).
        const k = reduced ? 1 : 1 - Math.exp(-dt / 0.07)
        pCur += (pTarget - pCur) * k
        if (Math.abs(pTarget - pCur) < 0.00005) pCur = pTarget
        const kp = 1 - Math.exp(-dt / 0.18)
        px += (tpx - px) * kp
        py += (tpy - py) * kp
        if (Math.abs(tpx - px) < 0.0005) px = tpx
        if (Math.abs(tpy - py) < 0.0005) py = tpy

        render()

        const settled = pCur === pTarget && px === tpx && py === tpy
        if (!settled) rafId = requestAnimationFrame(frame)
        else lastT = 0
      }

      const wake = () => {
        if (!rafId) rafId = requestAnimationFrame(frame)
      }

      const onScroll = () => {
        readScroll()
        // Only animate while the stage is on screen; past it, snap once and park.
        if (window.scrollY > trackTop + trackLen + viewH) {
          pCur = pTarget
          return
        }
        wake()
      }
      const onPointerMove = (e: PointerEvent) => {
        if (reducedMq.matches || window.scrollY > trackTop + trackLen + viewH) return
        tpx = (e.clientX / window.innerWidth - 0.5) * 2
        tpy = (e.clientY / window.innerHeight - 0.5) * 2
        wake()
      }
      const onResize = () => {
        measure()
        readScroll()
        pCur = pTarget
        wake()
      }

      measure()
      readScroll()
      pCur = pTarget
      render()

      window.addEventListener('scroll', onScroll, { passive: true })
      window.addEventListener('resize', onResize, { passive: true })
      if (fineMq.matches) window.addEventListener('pointermove', onPointerMove, { passive: true })
      const ro = new ResizeObserver(onResize)
      ro.observe(wrapper)

      // Decode later scenes off the critical path so the first wipe never hitches.
      const idle = (cb: () => void) => {
        const w = window as Window & { requestIdleCallback?: (cb: () => void) => number }
        if (w.requestIdleCallback) w.requestIdleCallback(cb)
        else window.setTimeout(cb, 300)
      }
      idle(() => {
        wrapper.querySelectorAll<HTMLImageElement>('img.layer').forEach((img) => {
          img.decode?.().catch(() => {})
        })
      })

      return () => {
        if (rafId) cancelAnimationFrame(rafId)
        window.removeEventListener('scroll', onScroll)
        window.removeEventListener('resize', onResize)
        window.removeEventListener('pointermove', onPointerMove)
        ro.disconnect()
      }
    },
  )

  const reg = (key: string) => (el: HTMLElement) => {
    lay[key] = el
  }

  const chapters = () => [
    { id: 1, label: dict().scenes.rail.s1 },
    { id: 2, label: dict().scenes.rail.s2 },
    { id: 3, label: dict().scenes.rail.s3 },
  ]

  return (
    <div id="top" ref={wrapperEl} class="parallax-wrapper">
      <div class="stage">
        <div class="stage-frame">
          {/* SCENE 1 — cover */}
          <section ref={(el) => (sceneEl[1] = el)} class="scene" style={{ visibility: 'visible' }} aria-label={dict().scenes.rail.s1}>
            <div ref={(el) => (innerEl[1] = el)} class="scene-inner">
              <div ref={(el) => (panEl[1] = el)} class="scene-pan">
                <Layer name="s1-scene" class="z-scene" ref={reg('s1Scene')} eager />
                <Layer
                  name="s1-mid"
                  class="z-mid"
                  ref={reg('s1Mid')}
                  eager
                  alt="Machined aluminium heatsink turning into its blue B-Rep wireframe"
                />
                <Layer name="s1-near" class="z-near" ref={reg('s1Near')} eager />
              </div>
              <div class="scene-copy-plane cover-hero-plane">
                <div ref={reg('s1Title')} class="copy-motion cover-stack">
                  <h1 class="cover-monument">
                    <span class="sr-only">CADIO</span>
                    <CadioWordmark class="cover-wordmark-svg" />
                  </h1>
                  <div class="cover-lockup">
                    <p class="cover-headline">{dict().scenes.s1.headline}</p>
                    <p class="cover-spec">{dict().scenes.s1.body}</p>
                  </div>
                </div>
              </div>
            </div>
          </section>

          {/* SCENE 2 — one model */}
          <section ref={(el) => (sceneEl[2] = el)} class="scene scene-has-copy" aria-label={dict().scenes.rail.s2}>
            <div ref={(el) => (innerEl[2] = el)} class="scene-inner">
              <div ref={(el) => (panEl[2] = el)} class="scene-pan">
                <Layer name="s2-scene" class="z-scene" ref={reg('s2Scene')} />
                <Layer name="s2-mid" class="z-mid" ref={reg('s2Mid')} alt="Exploded machined aluminium enclosure assembly" />
                <Layer name="s2-near" class="z-near" ref={reg('s2Near')} />
              </div>
              <div class="scene-scrim" aria-hidden="true" />
              <div class="scene-copy-plane scene-copy-left scene-copy-centered">
                <div ref={reg('s2Copy')} class="copy-motion datum-copy-block">
                  <p class="beat-kicker">{dict().scenes.s2.kicker}</p>
                  <h2 class="beat-heading">{dict().scenes.s2.headline}</h2>
                  <p class="beat-body">{dict().scenes.s2.body}</p>
                  <span class="datum-leader" aria-hidden="true" />
                </div>
              </div>
            </div>
          </section>

          {/* SCENE 3 — shop floor */}
          <section ref={(el) => (sceneEl[3] = el)} class="scene scene-has-copy" aria-label={dict().scenes.rail.s3}>
            <div ref={(el) => (innerEl[3] = el)} class="scene-inner">
              <div ref={(el) => (panEl[3] = el)} class="scene-pan">
                <Layer
                  name="s5-scene"
                  class="z-scene"
                  ref={reg('s3Scene')}
                  alt="Orthographic hidden-line drawing on a dark granite table"
                />
                <Layer name="s5-mid" class="z-mid" ref={reg('s3Mid')} alt="Finished machined aluminium flanged housing" />
                <Layer name="s5-near" class="z-near" ref={reg('s3Near')} />
              </div>
              <div class="scene-scrim" aria-hidden="true" />
              <div class="scene-copy-plane scene-copy-left scene-copy-upper">
                <div ref={reg('s3Copy')} class="copy-motion datum-copy-block">
                  <p class="beat-kicker">{dict().scenes.s3.kicker}</p>
                  <h2 class="beat-heading">{dict().scenes.s3.headline}</h2>
                  <p class="beat-body">{dict().scenes.s3.body}</p>
                  <div class="scene-cta-row">
                    <a href="#workbench" class="scene-cta-btn">
                      {dict().scenes.s3.cta}
                      <span aria-hidden="true">↓</span>
                    </a>
                  </div>
                </div>
              </div>
            </div>
          </section>

          {/* Anodised aluminium column that carries the wipe */}
          <img
            ref={wipeCol}
            class="layer z-wipe"
            src="/layers/wipe-vert-2560.webp"
            srcset="/layers/wipe-vert-1920.webp 1920w, /layers/wipe-vert-2560.webp 2560w, /layers/wipe-vert-3840.webp 3840w"
            sizes="(min-aspect-ratio: 16/9) 108vw, 192vh"
            alt=""
            width="3840"
            height="2160"
            decoding="async"
            draggable={false}
          />
        </div>

        {/* Scroll cue on the cover */}
        <div ref={cueEl} class="scroll-cue" aria-hidden="true">
          <span class="scroll-cue-label">{dict().scenes.scroll}</span>
          <span class="scroll-cue-line" />
        </div>

        {/* Chapter rail collapses to the workbench shortcut on touch screens */}
        <nav class="stage-rail" aria-label={dict().scenes.railLabel}>
          <For each={chapters()}>
            {(c) => (
              <button
                type="button"
                class={`rail-node${activeScene() === c.id ? ' is-active' : ''}`}
                aria-current={activeScene() === c.id ? 'step' : undefined}
                onClick={() => jumpToP(CHAPTER_P[c.id - 1])}
              >
                <span class="rail-label">{c.label}</span>
                <span class="rail-dot" aria-hidden="true" />
              </button>
            )}
          </For>
          <span class="rail-divider" aria-hidden="true" />
          <button type="button" class="rail-node rail-jump" onClick={jumpToWorkbench}>
            <span class="rail-label">{dict().scenes.rail.workbench} <span aria-hidden="true">↘</span></span>
            <span class="rail-dot" aria-hidden="true" />
          </button>
        </nav>

        {/* Bottom chapter meter (touch / narrow screens) */}
        <div class="stage-meter" aria-hidden="true">
          <span class="stage-meter-label tabular">
            0{activeScene()} <span class="stage-meter-sep">/</span> 03
            <span class="stage-meter-name">· {chapters()[activeScene() - 1].label}</span>
          </span>
          <span class="stage-meter-track">
            <span ref={progressEl} class="stage-meter-fill" />
          </span>
        </div>
      </div>
    </div>
  )
}
