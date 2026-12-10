import { createEffect } from 'solid-js'
import * as k from '../lib/iso-kit'
import { dict } from '../i18n'

/**
 * Anatomy Figure: Interactive Isometric B-Rep Clash Metrology Rig
 * (~50 solid parts, four-tone shading, painter's order, calm exponential easing)
 *
 * Step 0 (Inspect clash):   lid Z = -2.8 mm (interference), dial needle deflected into red zone
 * Step 1 (Propose patch):   lid Z = +5.0 mm (patch staged), dial needle easing toward zero
 * Step 2 (Verify B-Rep):    lid Z = +12.5 mm (verified mating clearance), needle settles at 0.00
 */

const WIDTH = 600
const HEIGHT = 370

const PLATE: k.Plan = { x: -130, y: -64, w: 266, d: 128, r: 8 }
const PLATE_H = 12
const FOOT_H = 5

const MAG: k.Plan = { x: -114, y: -22, w: 44, d: 44, r: 3 }
const MAG_H = 24
const POST: [number, number] = [-98, 0]
const POST_TOP = 112
const CLAMP_Z = 87

const DIAL: [number, number] = [38, 0]
const DIAL_R = 21
const DIAL_Z = 84
const DIAL_H = 10
const DIAL_TOP = DIAL_Z + DIAL_H

// Lower CNC housing base seated on fixture rails
const BASE_BOX: k.Plan = { x: 2, y: -32, w: 72, d: 64, r: 4 }
const BASE_Z = 3
const BASE_H = 24

// Upper CNC lid carriage (moves along +Z)
const LID_BOX: k.Plan = { x: 2, y: -32, w: 72, d: 64, r: 4 }
const LID_REST_Z = BASE_Z + BASE_H + 1.5
const LID_H = 9

const P = k.fitProjection(
  [
    ...k.boxCorners(PLATE, -PLATE_H - FOOT_H, 0),
    [POST[0], POST[1], POST_TOP + 4],
    [DIAL[0] + DIAL_R + 4, 0, DIAL_TOP + 6],
    [BASE_BOX.x + BASE_BOX.w + 14, BASE_BOX.y + BASE_BOX.d, LID_REST_Z + LID_H + 16],
  ],
  WIDTH,
  HEIGHT,
  { pad: 24, azimuth: 42, elevation: 30 },
)

const at = (pt: k.Point3) => k.iso(pt, P)
const S = (paths: k.SolidPaths, style?: Parameters<typeof k.solidSvg>[1]) => k.solidSvg(paths, style)
const L = (d: string, style?: Parameters<typeof k.lineSvg>[1]) => k.lineSvg(d, style)
const D = (pts: k.Flat[], style?: Parameters<typeof k.dotsSvg>[1]) => k.dotsSvg(pts, style)
const byDepth = (pts: [number, number][]) =>
  [...pts].sort((a, b) => k.depthOf([a[0], a[1], 0], P) - k.depthOf([b[0], b[1], 0], P))

function buildStaticBench(): string {
  const out: string[] = []

  // Ground soft halo & 4 two-tier cylindrical feet
  out.push(`<path class="iso-halo" d="${k.haloOf(PLATE, -PLATE_H - FOOT_H, PLATE_H, P)}"/>`)
  for (const [x, y] of byDepth(k.corners(PLATE, 20))) {
    out.push(S(k.cylinder(x, y, 7, -PLATE_H - FOOT_H, 1.8, P, 24), { tone: 'lo' }))
    out.push(S(k.cylinder(x, y, 5.2, -PLATE_H - FOOT_H + 1.8, FOOT_H - 1.8, P, 24), { tone: 'mid' }))
  }

  // Heavy machined base plate + inset perimeter groove + 4 corner socket cap screws
  out.push(S(k.slabOf(PLATE, -PLATE_H, PLATE_H, P, 8, 1.6), { tone: 'mid' }))
  out.push(L(k.planOutline(k.insetPlan(PLATE, 5), 0, P), { tone: 'lo' }))
  const screws = k.corners(PLATE, 10)
  out.push(L(screws.map(([x, y]) => k.ring(x, y, 2.2, 0, P, 16)).join(''), { tone: 'lo' }))
  out.push(D(screws.map(([x, y]) => at([x, y, 0])), { size: 0.5 }))

  // Engraved front metric ruler strip with minor/major ticks & end rivets
  const strip: k.Plan = { x: -112, y: PLATE.y + PLATE.d - 14, w: 230, d: 6.5, r: 1 }
  out.push(S(k.slabOf(strip, 0, 0.6, P, 3), { tone: 'lo', crease: 'none' }))
  const ticks = k.topTicks(strip.x + 4, strip.x + strip.w - 4, 4, 5, strip.y + 0.8, 0.6, [1.8, 3.4], P)
  out.push(L(ticks.minor, { tone: 'lo' }), L(ticks.major, { tone: 'mid' }))
  out.push(
    D([at([strip.x + 2, strip.y + 3.2, 0.6]), at([strip.x + strip.w - 2, strip.y + 3.2, 0.6])], {
      size: 0.45,
    }),
  )

  // Rear engraved datum label plate (3 rule lines)
  const label: k.Plan = { x: -112, y: PLATE.y + 7, w: 42, d: 11, r: 1 }
  out.push(S(k.slabOf(label, 0, 0.6, P, 3), { tone: 'lo', crease: 'none' }))
  out.push(
    L(
      [
        k.lineOnTop([label.x + 4, label.y + 3], [label.x + 24, label.y + 3], 0.6, P),
        k.lineOnTop([label.x + 4, label.y + 5.8], [label.x + 34, label.y + 5.8], 0.6, P),
        k.lineOnTop([label.x + 4, label.y + 8.4], [label.x + 19, label.y + 8.4], 0.6, P),
      ].join(''),
      { tone: 'mid' },
    ),
  )

  // Dual machined linear fixture rails + end stops
  for (const y of [-38, 33]) {
    out.push(S(k.slabOf({ x: -10, y, w: 100, d: 5, r: 1 }, 0, 3, P, 3, 0.4), { tone: 'mid' }))
    out.push(D([-4, 84].map((x) => at([x, y + 2.5, 3])), { size: 0.42 }))
  }
  for (const x of [-15, 90]) {
    out.push(S(k.slabOf({ x, y: -40, w: 5, d: 80, r: 1.2 }, 0, 7, P, 3, 0.5), { tone: 'mid' }))
    out.push(D([at([x + 2.5, -34, 7]), at([x + 2.5, 34, 7])], { size: 0.45 }))
  }

  // Magnetic indicator stand + knurled lock knob + vertical guide post + cantilever arm
  out.push(S(k.slabOf(MAG, 0, 11, P, 6, 0.8), { tone: 'mid' }))
  out.push(S(k.slabOf(k.insetPlan(MAG, 0.8), 11, MAG_H - 11, P, 6, 0.8), { tone: 'mid' }))
  out.push(L(k.planOutline(k.insetPlan(MAG, 3), MAG_H, P), { tone: 'faint' }))
  const knob: [number, number] = [MAG.x + 32, MAG.y + 30]
  out.push(S(k.cylinder(knob[0], knob[1], 5.6, MAG_H, 4, P, 28), { tone: 'mid' }))
  out.push(L(k.knurl(knob[0], knob[1], 5.6, MAG_H, MAG_H + 4, 30, P), { tone: 'lo' }))
  out.push(L(k.lineOnTop(knob, [knob[0] + 5.6, knob[1]], MAG_H + 4, P), { tone: 'hi' }))

  // Vertical guide post + clamp collar + thumbscrew
  out.push(S(k.cylinder(POST[0], POST[1], 5, MAG_H, 4, P, 24), { tone: 'mid' }))
  out.push(S(k.cylinder(POST[0], POST[1], 3.2, MAG_H + 4, CLAMP_Z - 4 - (MAG_H + 4), P, 24), { tone: 'mid', crease: 'none' }))
  out.push(L([54, 76].map((z) => k.sideArc(POST[0], POST[1], 3.2, z, P, 16)).join(''), { tone: 'faint' }))

  const clamp: k.Plan = { x: POST[0] - 7, y: POST[1] - 7, w: 14, d: 14, r: 2.5 }
  out.push(S(k.slabOf(clamp, CLAMP_Z - 4, 12, P, 4, 0.6), { tone: 'mid' }))
  out.push(S(k.cylinder(POST[0], POST[1], 3.2, CLAMP_Z + 8, POST_TOP - (CLAMP_Z + 8), P, 24), { tone: 'mid', crease: 'none' }))
  out.push(S(k.cylinder(POST[0], POST[1], 3.8, POST_TOP, 2, P, 24), { tone: 'mid' }))

  const arm: k.Plan = { x: POST[0] + 7, y: -3, w: DIAL[0] - DIAL_R - POST[0] - 5, d: 6, r: 2 }
  out.push(S(k.slabOf(arm, CLAMP_Z, 4, P, 4, 0.5), { tone: 'mid' }))
  out.push(D([at([arm.x + 4, 0, CLAMP_Z + 4]), at([arm.x + arm.w - 5, 0, CLAMP_Z + 4])], { size: 0.45 }))

  const thumb: [number, number] = [clamp.x + 7, clamp.y + clamp.d + 3]
  out.push(S(k.slabOf({ x: thumb[0] - 1.4, y: clamp.y + clamp.d, w: 2.8, d: 3, r: 0.8 }, CLAMP_Z + 1, 4, P, 2), { tone: 'mid', crease: 'none' }))
  out.push(S(k.cylinder(thumb[0], thumb[1] + 1.4, 2.6, CLAMP_Z, 6, P, 20), { tone: 'mid' }))
  out.push(L(k.knurl(thumb[0], thumb[1] + 1.4, 2.6, CLAMP_Z, CLAMP_Z + 6, 16, P), { tone: 'lo' }))

  // Lower CNC aluminum housing base (clamped on fixture rails)
  out.push(S(k.slabOf(BASE_BOX, BASE_Z, BASE_H, P, 6, 1.0), { tone: 'hi' }))
  out.push(L(k.planOutline(k.insetPlan(BASE_BOX, 7), BASE_Z + BASE_H, P), { tone: 'mid' }))
  out.push(L(k.planOutline(k.insetPlan(BASE_BOX, 10), BASE_Z + BASE_H, P), { tone: 'faint' }))
  const bossHoles = k.corners(BASE_BOX, 6)
  out.push(L(bossHoles.map(([x, y]) => k.ring(x, y, 2.0, BASE_Z + BASE_H, P, 14)).join(''), { tone: 'lo' }))
  out.push(D(bossHoles.map(([x, y]) => at([x, y, BASE_Z + BASE_H])), { size: 0.45, tone: 'mid' }))

  return out.join('')
}

function buildMovingLid(): string {
  const out: string[] = []
  // Upper CNC lid carriage — the one lit subject
  out.push(S(k.slabOf(LID_BOX, LID_REST_Z, LID_H, P, 6, 1.0), { tone: 'hi', lit: true }))
  out.push(L(k.planOutline(k.insetPlan(LID_BOX, 4.5), LID_REST_Z + LID_H, P), { tone: 'mid' }))
  const bolts = k.corners(LID_BOX, 6)
  out.push(L(bolts.map(([x, y]) => k.ring(x, y, 2.1, LID_REST_Z + LID_H, P, 14)).join(''), { tone: 'lo' }))
  out.push(D(bolts.map(([x, y]) => at([x, y, LID_REST_Z + LID_H])), { size: 0.5, tone: 'hi' }))
  // Plunger probe contact boss on top center of lid
  out.push(S(k.cylinder(DIAL[0], DIAL[1], 4.8, LID_REST_Z + LID_H, 2.4, P, 24), { tone: 'hi' }))
  out.push(S(k.cylinder(DIAL[0], DIAL[1], 1.8, LID_REST_Z + LID_H + 2.4, DIAL_Z - (LID_REST_Z + LID_H + 2.4) + 2, P, 18), { tone: 'mid', crease: 'none' }))
  return out.join('')
}

function buildDialGaugeStatic(): string {
  const out: string[] = []
  // Stem collar beneath dial housing
  out.push(S(k.cylinder(DIAL[0], DIAL[1], 5.2, DIAL_Z - 7, 7, P, 24), { tone: 'mid' }))
  // Main dial gauge cylindrical body
  out.push(S(k.cylinder(DIAL[0], DIAL[1], DIAL_R, DIAL_Z, DIAL_H, P, 40), { tone: 'hi' }))
  out.push(L(k.ring(DIAL[0], DIAL[1], DIAL_R - 2.4, DIAL_TOP, P, 36), { tone: 'lo' }))
  // Knurled zero-bezel crown on top-right
  out.push(S(k.cylinder(DIAL[0] + DIAL_R - 1, DIAL[1] - 6, 3.2, DIAL_Z + 2, 6, P, 18), { tone: 'mid' }))

  // Radial scale ticks on dial face
  const rad = k.radialTicks(DIAL[0], DIAL[1], DIAL_R - 3.6, 24, 6, DIAL_TOP, [2.2, 4.0], P)
  out.push(L(rad.minor, { tone: 'lo' }), L(rad.major, { tone: 'mid' }))
  // Zero reference tick (top / 12 o'clock in iso dial)
  const zeroOuter = at([DIAL[0] + Math.cos(-Math.PI / 2) * (DIAL_R - 3.6), DIAL[1] + Math.sin(-Math.PI / 2) * (DIAL_R - 3.6), DIAL_TOP])
  const zeroInner = at([DIAL[0] + Math.cos(-Math.PI / 2) * (DIAL_R - 8.4), DIAL[1] + Math.sin(-Math.PI / 2) * (DIAL_R - 8.4), DIAL_TOP])
  out.push(L(`M${zeroOuter[0].toFixed(1)},${zeroOuter[1].toFixed(1)}L${zeroInner[0].toFixed(1)},${zeroInner[1].toFixed(1)}`, { tone: 'green' }))
  return out.join('')
}

const STATIC_BENCH_SVG = buildStaticBench()
const MOVING_LID_SVG = buildMovingLid()
const STATIC_DIAL_SVG = buildDialGaugeStatic()
const DIAL_CENTER = at([DIAL[0], DIAL[1], DIAL_TOP])

const STEP_TARGETS = [
  { z: -3.2, angle: -1.15, readout: 'z = −3.20 mm · clash 3,526.6 mm³', tone: 'fail' as const },
  { z: 5.0, angle: -0.35, readout: 'z = +5.00 mm · patch staged', tone: 'neutral' as const },
  { z: 12.5, angle: 0.0, readout: 'z = +12.50 mm · 0 mm³ clash', tone: 'pass' as const },
]

export function BrepMetrologyRig(props: { step: number }) {
  let lidGroup: SVGGElement | undefined
  let needlePath: SVGPathElement | undefined
  let readoutEl: HTMLSpanElement | undefined

  let curZ = STEP_TARGETS[0].z
  let curAngle = STEP_TARGETS[0].angle
  let targetZ = STEP_TARGETS[0].z
  let targetAngle = STEP_TARGETS[0].angle

  const applyPose = (zVal: number, angleVal: number) => {
    if (lidGroup) {
      lidGroup.setAttribute('transform', k.translateAlong(P, [0, 0, zVal]))
    }
    if (needlePath) {
      const a = -Math.PI / 2 + angleVal
      const tip = at([DIAL[0] + Math.cos(a) * (DIAL_R - 5.5), DIAL[1] + Math.sin(a) * (DIAL_R - 5.5), DIAL_TOP])
      const tail = at([DIAL[0] - Math.cos(a) * 4.5, DIAL[1] - Math.sin(a) * 4.5, DIAL_TOP])
      needlePath.setAttribute('d', `M${tail[0].toFixed(1)},${tail[1].toFixed(1)}L${tip[0].toFixed(1)},${tip[1].toFixed(1)}`)
    }
  }

  createEffect(
    () => props.step,
    (stepIdx) => {
      const t = STEP_TARGETS[stepIdx] ?? STEP_TARGETS[0]
      targetZ = t.z
      targetAngle = t.angle
      if (readoutEl) {
        readoutEl.textContent = t.readout
        readoutEl.className = `rig-readout tabular status-${t.tone}`
      }
      if (typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
        curZ = targetZ
        curAngle = targetAngle
        applyPose(curZ, curAngle)
      }
    },
  )

  let wake: (() => void) | undefined

  createEffect(
    () => props.step,
    () => wake?.(),
  )

  createEffect(
    () => undefined,
    () => {
      if (typeof window === 'undefined') return
      applyPose(curZ, curAngle)

      let rafId = 0
      let last = 0
      const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches

      // Exponential follow that parks the loop once the lid and needle have settled.
      const loop = (now: number) => {
        rafId = 0
        const dt = last ? Math.min(0.05, (now - last) / 1000) : 1 / 60
        last = now
        const factor = 1 - Math.exp(-8.5 * dt)
        curZ += (targetZ - curZ) * factor
        curAngle += (targetAngle - curAngle) * factor
        const done = Math.abs(targetZ - curZ) < 0.01 && Math.abs(targetAngle - curAngle) < 0.0005
        if (done) {
          curZ = targetZ
          curAngle = targetAngle
        }
        applyPose(curZ, curAngle)
        if (!done) rafId = requestAnimationFrame(loop)
        else last = 0
      }

      wake = () => {
        if (!reduced && !rafId) rafId = requestAnimationFrame(loop)
      }

      return () => {
        if (rafId) cancelAnimationFrame(rafId)
        wake = undefined
      }
    },
  )

  return (
    <figure class="iso rig-card">
      <div class="rig-meta-top">
        <span class="rig-fig">{dict().mcp.rig.fig}</span>
        <span class="rig-title">{dict().mcp.rig.title}</span>
      </div>

      <svg
        class="iso-svg rig-svg"
        viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
        role="img"
        aria-label={dict().mcp.rig.title}
      >
        <g innerHTML={STATIC_BENCH_SVG} />
        <g ref={lidGroup} innerHTML={MOVING_LID_SVG} />
        <g innerHTML={STATIC_DIAL_SVG} />
        <path
          ref={needlePath}
          class="iso-line"
          data-tone={props.step === 0 ? 'red' : props.step === 2 ? 'green' : 'blue'}
          stroke-width="1.65"
          d={`M${DIAL_CENTER[0].toFixed(1)},${DIAL_CENTER[1].toFixed(1)}L${DIAL_CENTER[0].toFixed(1)},${(DIAL_CENTER[1] - 12).toFixed(1)}`}
        />
        <circle cx={DIAL_CENTER[0]} cy={DIAL_CENTER[1]} r="2.2" class="iso-dot" data-tone="hi" />
      </svg>

      <figcaption class="rig-meta-bottom">
        <span class="rig-hint">{dict().mcp.rig.hint}</span>
        <span ref={readoutEl} class="rig-readout tabular status-fail">
          {STEP_TARGETS[0].readout}
        </span>
      </figcaption>
    </figure>
  )
}
